use glam::{DVec3, Quat, Vec3};
use mirugeng_voxel::editable_world::normalize_cluster_voxels;
use mirugeng_voxel::MICRO_VOXEL_M;

use super::body::{
    compute_hull_samples, compute_inv_inertia_local, compute_voxel_material_stats,
    split_connected_components, CarveBodyResult, FallingClusterBody, VoxelOccupancy,
};
use super::collision::ray_aabb_interval;
use crate::physics::DebrisSystem;

/// AABB içindeki `[t_enter, t_exit]` aralığında `0.04 m` adımla yürüyerek gerçek dolu voksele çarpan ilk mesafeyi döndürür.
fn ray_hit_body_voxels(b: &FallingClusterBody, eye: DVec3, dir: DVec3, max_t: f64) -> Option<f64> {
    let (wmin, wmax) = b.world_aabb();
    let (t_enter, t_exit, _) =
        ray_aabb_interval(eye.as_vec3(), dir.as_vec3(), wmin, wmax, max_t as f32)?;
    let t0 = t_enter.max(0.0) as f64;
    let t1 = (t_exit as f64).min(max_t);
    if t0 > t1 {
        return None;
    }
    let step = 0.04f64;
    let mut t = t0;
    while t <= t1 + 1e-4 {
        let p = eye + dir * t;
        if b.contains_world_point(p.x, p.y, p.z) {
            return Some(t);
        }
        t += step;
    }
    None
}

impl DebrisSystem {
    pub fn held_voxel_count(&self) -> Option<usize> {
        self.falling_bodies
            .iter()
            .find(|b| b.held)
            .map(|b| b.voxel_count)
    }

    pub fn held_mass_kg(&self) -> Option<f32> {
        self.falling_bodies
            .iter()
            .find(|b| b.held)
            .map(|b| b.mass_kg)
    }

    pub fn held_dominant_material(&self) -> Option<u8> {
        self.falling_bodies
            .iter()
            .find(|b| b.held)
            .map(|b| b.dominant_material)
    }

    /// Normal bakışta (raycast) imlecin baktığı fiziksel bloğun bilgisini ve silüet anahtarlarını döndürür.
    pub fn inspect_body_ray(
        &self,
        eye: DVec3,
        forward: DVec3,
        max_dist: f64,
    ) -> Option<(usize, f32, u8, Vec<(u8, i32, i32, i32)>, f64)> {
        let dir = forward.normalize_or_zero();
        if dir.length_squared() < 0.5 {
            return None;
        }
        let mut best_t = max_dist;
        let mut best_idx: Option<usize> = None;
        for (idx, b) in self.falling_bodies.iter().enumerate() {
            if b.held || b.crumble_stage > 0 || b.voxels.is_empty() {
                continue;
            }
            if let Some(t) = ray_hit_body_voxels(b, eye, dir, best_t) {
                best_t = t;
                best_idx = Some(idx);
            }
        }
        let idx = best_idx?;
        let b = &self.falling_bodies[idx];
        let keys = b.sub_chunks.iter().map(|&(k, _, _)| k).collect();
        Some((b.voxel_count, b.mass_kg, b.dominant_material, keys, best_t))
    }

    pub fn held_chunk_keys(&self) -> Vec<(u8, i32, i32, i32)> {
        self.falling_bodies
            .iter()
            .find(|b| b.held)
            .map(|b| b.sub_chunks.iter().map(|&(k, _, _)| k).collect())
            .unwrap_or_default()
    }

    pub fn body_tex_shift(&self, body_id: i32) -> [u16; 3] {
        self.falling_bodies
            .iter()
            .find(|b| b.id == body_id)
            .map(|b| b.tex_shift_vox)
            .unwrap_or([0, 0, 0])
    }

    pub fn body_rot_and_com(&self, body_id: i32) -> ([f32; 4], Vec3) {
        self.falling_bodies
            .iter()
            .find(|b| b.id == body_id)
            .map(|b| (b.rot.to_array(), b.com_local))
            .unwrap_or(([0.0, 0.0, 0.0, 1.0], Vec3::ZERO))
    }

    pub fn has_held_body(&self) -> bool {
        self.falling_bodies.iter().any(|b| b.held)
    }

    /// Gravity Gun ile tutulan kütlenin oyuncudan uzaklığını (`2.0..=9.5` m) ayarlar.
    pub fn adjust_hold_dist(&mut self, delta: f64) {
        if let Some(b) = self.falling_bodies.iter_mut().find(|b| b.held) {
            b.hold_dist = (b.hold_dist + delta as f32).clamp(2.0, 9.5);
        }
    }

    /// Elde tutulan bloğu dünya/kamera eksenine göre 3B döndürür (`E` + fare veya ok tuşları / `Q`).
    pub fn rotate_held_body(&mut self, delta_rot: Quat) {
        if let Some(b) = self.falling_bodies.iter_mut().find(|b| b.held) {
            b.rot = (delta_rot * b.rot).normalize();
            if b.scrape_contact_world.is_some_and(|(_, _, t)| t) {
                let angle = (2.0 * delta_rot.w.clamp(-1.0, 1.0).acos()).abs();
                b.scrape_dist += angle * (b.size_m.x.max(b.size_m.z) * 0.35);
            }
            b.ang_vel = Vec3::ZERO;
        }
    }

    /// Elde tutulan bloğun dönüşünü sıfırlayıp dik konuma getirir (`X`).
    pub fn reset_held_rotation(&mut self) {
        if let Some(b) = self.falling_bodies.iter_mut().find(|b| b.held) {
            b.rot = Quat::IDENTITY;
            b.ang_vel = Vec3::ZERO;
        }
    }

    /// `F` tuşu: Elde tutulan bloğu dünyaya kaynatmadan önce verisini kopyalar (hedef boşsa kaybolmaması için).
    pub fn held_body_for_stamp(&self) -> Option<(Vec3, Vec3, Quat, Vec<([u16; 3], u8)>)> {
        let b = self.falling_bodies.iter().find(|b| b.held)?;
        Some((b.origin, b.com_local, b.rot, b.voxels.clone()))
    }

    /// `F` tuşu: Elde tutulan bloğu dünyaya kalıcı yapı olarak kaynatmak için listeden çıkarıp verisini döndürür.
    #[allow(clippy::type_complexity)]
    pub fn take_held_body_for_stamp(
        &mut self,
    ) -> Option<(Vec3, Vec3, Quat, Vec<([u16; 3], u8)>, Vec<(u8, i32, i32, i32)>)> {
        let idx = self.falling_bodies.iter().position(|b| b.held)?;
        let body = self.falling_bodies.swap_remove(idx);
        let evict_keys = body.sub_chunks.into_iter().map(|(k, _, _)| k).collect();
        Some((body.origin, body.com_local, body.rot, body.voxels, evict_keys))
    }

    /// Oyuncu fiziği için: verilen dünya noktası elde tutulmayan herhangi bir katı bloğun içinde mi?
    pub fn is_point_in_resting_body(&self, x: f64, y: f64, z: f64) -> bool {
        self.falling_bodies.iter().any(|b| {
            !b.held && b.crumble_stage == 0 && b.contains_world_point_for_player(x, y, z)
        })
    }

    /// Duran bir bloğa ışın atar -> `Some((body_id, hit_world, hit_normal, hit_t))`.
    pub fn raycast_resting_body(
        &self,
        eye: DVec3,
        forward: DVec3,
        max_dist: f64,
    ) -> Option<(i32, DVec3, Vec3, f64)> {
        let dir = forward.normalize_or_zero();
        if dir.length_squared() < 0.5 {
            return None;
        }
        let eye_f32 = eye.as_vec3();
        let dir_f32 = dir.as_vec3();
        let mut best: Option<(i32, DVec3, Vec3, f64)> = None;
        let mut best_t = max_dist;

        for b in &self.falling_bodies {
            if b.held || !b.resting || b.crumble_stage > 0 || b.voxels.is_empty() {
                continue;
            }
            let (wmin, wmax) = b.world_aabb();
            let Some((t_enter, t_exit, enter_normal)) =
                ray_aabb_interval(eye_f32, dir_f32, wmin, wmax, best_t as f32)
            else {
                continue;
            };
            let t0 = (t_enter.max(0.0)) as f64;
            let t1 = (t_exit as f64).min(best_t);
            if t0 > t1 {
                continue;
            }
            let step = 0.02f64;
            let mut t = t0;
            let mut prev_p = eye + dir * (t0 - step).max(0.0);
            while t <= t1 + 1e-4 {
                let p = eye + dir * t;
                if b.contains_world_point(p.x, p.y, p.z) {
                    let normal = if (t - t0).abs() < 1e-4 {
                        enter_normal
                    } else {
                        let inv_vox = 1.0 / (MICRO_VOXEL_M as f64);
                        let ox = b.origin.x as f64;
                        let oy = b.origin.y as f64;
                        let oz = b.origin.z as f64;
                        let cur_v = [
                            ((p.x - ox) * inv_vox).floor() as i32,
                            ((p.y - oy) * inv_vox).floor() as i32,
                            ((p.z - oz) * inv_vox).floor() as i32,
                        ];
                        let prv_v = [
                            ((prev_p.x - ox) * inv_vox).floor() as i32,
                            ((prev_p.y - oy) * inv_vox).floor() as i32,
                            ((prev_p.z - oz) * inv_vox).floor() as i32,
                        ];
                        let diff = Vec3::new(
                            (prv_v[0] - cur_v[0]) as f32,
                            (prv_v[1] - cur_v[1]) as f32,
                            (prv_v[2] - cur_v[2]) as f32,
                        );
                        if diff.length_squared() > 0.1 {
                            diff.normalize()
                        } else {
                            (-dir_f32).normalize_or_zero()
                        }
                    };
                    best_t = t;
                    best = Some((b.id, p, normal, t));
                    break;
                }
                prev_p = p;
                t += step;
            }
        }
        best
    }

    /// Sol-tık ile duran bir bloğun seçili fırça boyut/şekline göre voksellerini oyar.
    /// `< 8` voksel kalırsa bloğu tamamen parçacığa çevirip siler.
    pub fn carve_resting_body(
        &mut self,
        body_id: i32,
        center: Vec3,
        size_m: f32,
        sphere_mode: bool,
    ) -> Option<CarveBodyResult> {
        let idx = self
            .falling_bodies
            .iter()
            .position(|b| b.id == body_id && !b.held && b.crumble_stage == 0)?;
        let half = (size_m * 0.5).max(MICRO_VOXEL_M * 0.65);
        let rad2 = half * half;
        let mut removed_samples: Vec<([f32; 3], u8)> = Vec::with_capacity(32);
        let mut removed_count = 0usize;

        {
            let b = &mut self.falling_bodies[idx];
            let orig = b.origin;
            b.voxels.retain(|&([lx, ly, lz], mat)| {
                let wx = orig.x + (lx as f32 + 0.5) * MICRO_VOXEL_M;
                let wy = orig.y + (ly as f32 + 0.5) * MICRO_VOXEL_M;
                let wz = orig.z + (lz as f32 + 0.5) * MICRO_VOXEL_M;
                let dx = wx - center.x;
                let dy = wy - center.y;
                let dz = wz - center.z;
                let hit = if sphere_mode {
                    dx * dx + dy * dy + dz * dz <= rad2
                } else {
                    dx.abs() <= half && dy.abs() <= half && dz.abs() <= half
                };
                if hit {
                    removed_count += 1;
                    if removed_samples.len() < 32 {
                        removed_samples.push(([wx, wy, wz], mat));
                    }
                    false
                } else {
                    true
                }
            });
        }

        if removed_count == 0 {
            return None;
        }

        if self.falling_bodies[idx].voxels.len() < 24 {
            let body = self.falling_bodies.swap_remove(idx);
            for &([lx, ly, lz], mat) in &body.voxels {
                if removed_samples.len() < 48 {
                    removed_samples.push((
                        [
                            body.origin.x + (lx as f32 + 0.5) * MICRO_VOXEL_M,
                            body.origin.y + (ly as f32 + 0.5) * MICRO_VOXEL_M,
                            body.origin.z + (lz as f32 + 0.5) * MICRO_VOXEL_M,
                        ],
                        mat,
                    ));
                }
            }
            self.spawn_carve_debris(&removed_samples, center);
            return Some(CarveBodyResult {
                body_id: body.id,
                evict_keys: body.sub_chunks.into_iter().map(|(k, _, _)| k).collect(),
                new_origin: body.origin,
                destroyed: true,
                dominant_material: body.dominant_material,
                split_shards: Vec::new(),
            });
        }

        // Bağlı bileşen ayrıştırması: oyma sonrası havada kopan üst/yan parçaları bağımsız düşen bloklara ayır!
        let mut split_shards: Vec<(Vec3, Vec3, Vec<([u16; 3], u8)>, u8)> = Vec::new();
        let (evict_keys, new_origin, dom_mat, destroyed_now) = {
            let b = &mut self.falling_bodies[idx];
            let base_origin = b.origin;
            let frac_gen = b.fracture_gen;
            let mut comps = split_connected_components(&b.voxels);
            if comps.len() > 1 {
                // En büyük bileşen ana gövdede kalır; diğer kopuk parçalar bağımsız düşen bloğa veya kırıntıya dönüşür
                comps.sort_by_key(|c| std::cmp::Reverse(c.len()));
                let main_comp = comps.remove(0);
                for mut other in comps {
                    if other.len() < 24 {
                        for &([lx, ly, lz], mat) in other.iter().take(16) {
                            if removed_samples.len() < 48 {
                                removed_samples.push((
                                    [
                                        base_origin.x + (lx as f32 + 0.5) * MICRO_VOXEL_M,
                                        base_origin.y + (ly as f32 + 0.5) * MICRO_VOXEL_M,
                                        base_origin.z + (lz as f32 + 0.5) * MICRO_VOXEL_M,
                                    ],
                                    mat,
                                ));
                            }
                        }
                    } else {
                        let (s_orig, s_size) = normalize_cluster_voxels(base_origin, &mut other);
                        split_shards.push((s_orig, s_size, other, frac_gen));
                    }
                }
                b.voxels = main_comp;
            }
            if b.voxels.len() < 24 {
                let evict_keys = b.sub_chunks.iter().map(|&(k, _, _)| k).collect();
                (evict_keys, b.origin, b.dominant_material, true)
            } else {
                b.normalize_and_rebuild_occupancy();
                b.resting = false;
                let evict_keys = b.sub_chunks.iter().map(|&(k, _, _)| k).collect();
                (evict_keys, b.origin, b.dominant_material, false)
            }
        };
        if destroyed_now {
            let body = self.falling_bodies.swap_remove(idx);
            for &([lx, ly, lz], mat) in &body.voxels {
                if removed_samples.len() < 48 {
                    removed_samples.push((
                        [
                            body.origin.x + (lx as f32 + 0.5) * MICRO_VOXEL_M,
                            body.origin.y + (ly as f32 + 0.5) * MICRO_VOXEL_M,
                            body.origin.z + (lz as f32 + 0.5) * MICRO_VOXEL_M,
                        ],
                        mat,
                    ));
                }
            }
        }
        self.spawn_carve_debris(&removed_samples, center);
        Some(CarveBodyResult {
            body_id,
            evict_keys,
            new_origin,
            destroyed: destroyed_now,
            dominant_material: dom_mat,
            split_shards,
        })
    }

    /// Yere bırakılmış / düşmüş herhangi bir kütleye bakıyorsak şekilden bağımsız olarak BÜTÜN halde tekrar yakalar!
    pub fn grab_resting_body(&mut self, eye: Vec3, forward: Vec3, max_dist: f32) -> bool {
        let dir = forward.normalize_or_zero();
        if dir.length_squared() < 0.5 {
            return false;
        }
        let mut best_idx: Option<usize> = None;
        let eye_d = eye.as_dvec3();
        let dir_d = dir.as_dvec3();
        let mut best_t = max_dist as f64;
        for (idx, b) in self.falling_bodies.iter().enumerate() {
            if b.held || b.crumble_stage > 0 || b.voxels.is_empty() {
                continue;
            }
            if let Some(t) = ray_hit_body_voxels(b, eye_d, dir_d, best_t) {
                best_t = t;
                best_idx = Some(idx);
            }
        }
        if let Some(idx) = best_idx {
            let b = &mut self.falling_bodies[idx];
            b.held = true;
            b.resting = false;
            b.vel = Vec3::ZERO;
            b.age = 0.0;
            let span = b.size_m.x.max(b.size_m.y).max(b.size_m.z);
            b.hold_dist = (span * 1.15 + 2.2).clamp(2.4, 7.5);
            true
        } else {
            false
        }
    }

    /// Gravity Gun ile tutulan kütleyi serbest bırakır (hafif mevcut hızıyla düşer).
    pub fn release_held_body(&mut self) -> bool {
        if let Some(b) = self.falling_bodies.iter_mut().find(|b| b.held) {
            b.held = false;
            b.resting = false;
            b.age = 0.0;
            b.vel = b.vel.clamp_length_max(5.5);
            true
        } else {
            false
        }
    }

    /// Gravity Gun ile tutulan kütleyi kameranın baktığı yöne kütlesine (`mass_kg`) uygun hızla ve doğal ileri takla spiniyle fırlatır!
    pub fn throw_held_body(&mut self, forward: Vec3) -> bool {
        if let Some(b) = self.falling_bodies.iter_mut().find(|b| b.held) {
            b.held = false;
            b.resting = false;
            b.age = 0.0;
            // Ağır taş daha tok, hafif toprak/odun daha seri fırlatılır (oynanışı kilitlemeyen yumuşak eğri)
            let weight_factor = (1.0 / (1.0 + (b.mass_kg / 950.0).powf(0.42))).clamp(0.54, 1.15);
            let fwd = forward.normalize_or_zero();
            b.vel = fwd * (22.5 * weight_factor) + Vec3::new(0.0, 3.2 * weight_factor, 0.0);
            // Fırlatma yönüne dik doğal ileri takla + hafif yan dönme
            let right = fwd.cross(Vec3::Y).normalize_or_zero();
            let spin = (3.4 * weight_factor).clamp(1.2, 4.5);
            b.ang_vel = right * spin + Vec3::Y * (spin * 0.35);
            true
        } else {
            false
        }
    }

    /// Yeni bir alt-chunk GPU anahtarı üretir (`key.1 <= -900_000 -> is_phys = 1`).
    pub fn alloc_sub_key(&mut self) -> (u8, i32, i32, i32) {
        let sid = self.next_sub_id;
        self.next_sub_id = self.next_sub_id.wrapping_add(1).max(1);
        (0u8, -950_000 - sid, 0, 0)
    }

    pub fn last_body_id(&self) -> Option<i32> {
        self.falling_bodies.last().map(|b| b.id)
    }

    /// Kesilen bir ağaca doğal devrilme başlangıç eğimi ve açısal hızı verir.
    pub fn apply_tree_tip_impulse(&mut self, body_id: i32, dir_xz: Vec3) {
        if let Some(b) = self.falling_bodies.iter_mut().find(|b| b.id == body_id) {
            let d = Vec3::new(dir_xz.x, 0.0, dir_xz.z).normalize_or_zero();
            let fall_dir = if d.length_squared() > 0.01 { d } else { Vec3::X };
            let tip_axis = Vec3::Y.cross(fall_dir).normalize_or_zero();
            if tip_axis.length_squared() > 0.01 {
                b.rot = (Quat::from_axis_angle(tip_axis, 0.085) * b.rot).normalize();
                b.ang_vel += tip_axis * 0.42;
                b.resting = false;
                b.age = 0.0;
            }
        }
    }

    /// Kopan veya Gravity Gun ile tutulan çoklu alt-chunk'lı katı voksel kütlesini kaydeder.
    /// Aktif uyuyan gövde sayısı 24'ü aşarsa en eski uyuyan gövdenin GPU anahtarlarını temizlik için döndürür.
    #[allow(clippy::too_many_arguments)]
    pub fn register_falling_body(
        &mut self,
        origin: [f32; 3],
        size_m: [f32; 3],
        sub_chunks: Vec<((u8, i32, i32, i32), Vec3, f32)>,
        voxel_count: usize,
        dominant_material: u8,
        voxels: Vec<([u16; 3], u8)>,
        sample_offsets: Vec<([f32; 3], u8)>,
        held: bool,
        hold_dist: f32,
    ) -> Vec<(u8, i32, i32, i32)> {
        let init_vel = if held {
            Vec3::ZERO
        } else {
            Vec3::new(0.0, -0.4, 0.0)
        };
        self.register_falling_body_with_vel(
            origin,
            size_m,
            sub_chunks,
            voxel_count,
            dominant_material,
            voxels,
            sample_offsets,
            held,
            hold_dist,
            init_vel,
            0,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn register_falling_body_with_vel(
        &mut self,
        origin: [f32; 3],
        size_m: [f32; 3],
        sub_chunks: Vec<((u8, i32, i32, i32), Vec3, f32)>,
        voxel_count: usize,
        dominant_material: u8,
        voxels: Vec<([u16; 3], u8)>,
        sample_offsets: Vec<([f32; 3], u8)>,
        held: bool,
        hold_dist: f32,
        init_vel: Vec3,
        fracture_gen: u8,
    ) -> Vec<(u8, i32, i32, i32)> {
        let mut overflow_evict = Vec::new();
        if self.falling_bodies.len() >= 24 {
            if let Some(pos) = self
                .falling_bodies
                .iter()
                .position(|b| b.resting && !b.held)
            {
                let old = self.falling_bodies.remove(pos);
                overflow_evict.extend(old.sub_chunks.into_iter().map(|(k, _, _)| k));
            }
        }
        let id = self.next_body_id;
        self.next_body_id = self.next_body_id.wrapping_add(1).max(1);
        let occupancy = std::sync::Arc::new(VoxelOccupancy::from_voxels(&voxels));
        let (mass_kg, avg_hardness, avg_toughness, dom_mat, com_local) =
            compute_voxel_material_stats(&voxels, dominant_material);
        let init_ang_vel = if !held && (init_vel.x * init_vel.x + init_vel.z * init_vel.z) > 1.0 {
            let axis = Vec3::new(-init_vel.z, 0.4, init_vel.x).normalize_or_zero();
            axis * (init_vel.length() * 0.45).clamp(0.8, 4.2)
        } else {
            Vec3::ZERO
        };
        let hull_samples = compute_hull_samples(&voxels, &occupancy);
        let sz_v = Vec3::from_array(size_m);
        let inv_inertia_local = compute_inv_inertia_local(mass_kg, sz_v);
        self.falling_bodies.push(FallingClusterBody {
            id,
            sub_chunks,
            origin: Vec3::from_array(origin),
            size_m: Vec3::from_array(size_m),
            vel: init_vel,
            held,
            resting: false,
            hold_dist,
            voxel_count,
            dominant_material: dom_mat,
            mass_kg,
            avg_hardness,
            avg_toughness,
            com_local,
            rot: Quat::IDENTITY,
            ang_vel: init_ang_vel,
            tex_shift_vox: [0, 0, 0],
            voxels,
            sample_offsets,
            age: 0.0,
            scrape_dist: 0.0,
            scrape_cd: 0.0,
            side_scrape_cd: 0.0,
            crumble_stage: 0,
            fracture_gen,
            lod: 0,
            scrape_contact_world: None,
            occupancy,
            hull_samples,
            inv_inertia_local,
            sleep_timer: 0.0,
        });
        overflow_evict
    }

    /// Çarpma, sürtünme veya yontma sonrası kendini aşındırmış bir gövdenin yeni alt-chunk anahtarlarını günceller.
    pub fn apply_remeshed_body(
        &mut self,
        body_id: i32,
        new_origin: Vec3,
        new_sub_chunks: Vec<((u8, i32, i32, i32), Vec3, f32)>,
        keep_held: bool,
    ) {
        if let Some(b) = self.falling_bodies.iter_mut().find(|b| b.id == body_id) {
            b.origin = new_origin;
            b.sub_chunks = new_sub_chunks;
            b.held = keep_held;
            b.lod = 0;
            b.resting = !keep_held && b.crumble_stage == 0;
            if !keep_held && b.crumble_stage == 0 {
                b.vel = Vec3::ZERO;
            }
        }
    }

    /// Uzaklığa göre seçilen yeni LOD seviyesini (konum/fizik durumunu bozmadan) gövdeye uygular.
    pub fn apply_remeshed_body_lod(
        &mut self,
        body_id: i32,
        lod: u8,
        new_sub_chunks: Vec<((u8, i32, i32, i32), Vec3, f32)>,
    ) {
        if let Some(b) = self.falling_bodies.iter_mut().find(|b| b.id == body_id) {
            b.sub_chunks = new_sub_chunks;
            b.lod = lod;
        }
    }

    /// Uzaklaşan durgun (veya elde yakalanmış ama hâlâ kaba LOD'daki) ilk uygun gövdeyi seçer
    /// ve eski GPU alt-chunk anahtarlarını döndürür (kare başına en fazla 1 gövde -> 0 FPS drop).
    pub fn take_distant_lod_update(
        &mut self,
        eye: Vec3,
    ) -> Option<(i32, u8, Vec3, Vec<(u8, i32, i32, i32)>)> {
        for b in &self.falling_bodies {
            if b.crumble_stage > 0 || b.voxels.len() <= 64 {
                continue;
            }
            if b.held {
                if b.lod != 0 {
                    let old_keys = b.sub_chunks.iter().map(|&(k, _, _)| k).collect();
                    return Some((b.id, 0, b.origin, old_keys));
                }
                continue;
            }
            if !b.resting {
                continue;
            }
            let dist = (b.world_com() - eye).length();
            let target_lod = match b.lod {
                0 => {
                    if dist > 86.0 {
                        2
                    } else if dist > 42.0 {
                        1
                    } else {
                        0
                    }
                }
                1 => {
                    if dist < 34.0 {
                        0
                    } else if dist > 86.0 {
                        2
                    } else {
                        1
                    }
                }
                _ => {
                    if dist < 34.0 {
                        0
                    } else if dist < 74.0 {
                        1
                    } else {
                        2
                    }
                }
            };
            if target_lod != b.lod {
                let old_keys = b.sub_chunks.iter().map(|&(k, _, _)| k).collect();
                return Some((b.id, target_lod, b.origin, old_keys));
            }
        }
        None
    }

    /// Gövdenin güncel voksel listesini ve konumunu okur (çarpma sonrası yeniden örüm için).
    pub fn body_voxels(&self, body_id: i32) -> Option<(Vec3, &[([u16; 3], u8)])> {
        self.falling_bodies
            .iter()
            .find(|b| b.id == body_id)
            .map(|b| (b.origin, b.voxels.as_slice()))
    }

}
