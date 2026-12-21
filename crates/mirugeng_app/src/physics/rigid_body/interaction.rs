use glam::{DVec3, Quat, Vec3};
use mirugeng_voxel::editable_world::normalize_cluster_voxels;
use mirugeng_voxel::{material, MICRO_VOXEL_M};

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

    /// Şu an hareket eden/uyanık (resting olmayan, anchored olmayan) fizik gövdelerinin chunk anahtarları.
    pub fn active_chunk_keys(&self) -> Vec<(u8, i32, i32, i32)> {
        let mut out = Vec::new();
        for b in &self.falling_bodies {
            if b.resting || b.anchored {
                continue;
            }
            for &(k, _, _) in &b.sub_chunks {
                out.push(k);
            }
        }
        out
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

    /// Şu anda hareket halinde (uyumayan) düşen gövde sayısı.
    pub fn active_moving_body_count(&self) -> usize {
        self.falling_bodies
            .iter()
            .filter(|b| !b.resting && !b.held && b.crumble_stage == 0)
            .count()
    }

    /// Gravity Gun ile tutulan kütlenin oyuncudan uzaklığını (`2.0..=9.5` m) ayarlar.
    pub fn adjust_hold_dist(&mut self, delta: f64) {
        if let Some(b) = self.falling_bodies.iter_mut().find(|b| b.held) {
            b.hold_dist = (b.hold_dist + delta as f32).clamp(2.0, 9.5);
        }
    }

    /// Elde tutulan bloğu dünya/kamera eksenine göre 3B döndürür (`Q` + fare veya ok tuşları).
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
        let mut removed_samples: Vec<([f32; 3], u8)> = Vec::with_capacity(72);
        let mut removed_count = 0usize;

        {
            let b = &mut self.falling_bodies[idx];
            let orig = b.origin;
            let com = b.com_local;
            let rot = b.rot;
            let local_center = rot.inverse() * (center - (orig + com)) + com;
            b.voxels.retain(|&([lx, ly, lz], mat)| {
                let lp = Vec3::new(
                    (lx as f32 + 0.5) * MICRO_VOXEL_M,
                    (ly as f32 + 0.5) * MICRO_VOXEL_M,
                    (lz as f32 + 0.5) * MICRO_VOXEL_M,
                );
                let dx = lp.x - local_center.x;
                let dy = lp.y - local_center.y;
                let dz = lp.z - local_center.z;
                let hit = if sphere_mode {
                    dx * dx + dy * dy + dz * dz <= rad2
                } else {
                    dx.abs() <= half && dy.abs() <= half && dz.abs() <= half
                };
                if hit {
                    removed_count += 1;
                    if removed_samples.len() < 72 {
                        let wp = orig + com + rot * (lp - com);
                        removed_samples.push((wp.to_array(), mat));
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
            let world_pivot = body.origin + body.com_local;
            for &([lx, ly, lz], mat) in &body.voxels {
                if removed_samples.len() < 72 {
                    let lp = Vec3::new(
                        (lx as f32 + 0.5) * MICRO_VOXEL_M,
                        (ly as f32 + 0.5) * MICRO_VOXEL_M,
                        (lz as f32 + 0.5) * MICRO_VOXEL_M,
                    );
                    let wp = world_pivot + body.rot * (lp - body.com_local);
                    removed_samples.push((wp.to_array(), mat));
                }
            }
            let total_removed = removed_count + body.voxels.len();
            self.spawn_carve_debris(&removed_samples, center);
            return Some(CarveBodyResult {
                body_id: body.id,
                evict_keys: body.sub_chunks.into_iter().map(|(k, _, _)| k).collect(),
                new_origin: body.origin,
                destroyed: true,
                dominant_material: body.dominant_material,
                removed_voxels: total_removed,
                split_shards: Vec::new(),
            });
        }

        // Bağlı bileşen ayrıştırması: oyma sonrası havada kopan üst/yan parçaları bağımsız düşen bloklara ayır!
        let mut split_shards: Vec<(Vec3, Vec3, Vec<([u16; 3], u8)>, Quat, u8)> = Vec::new();
        let (evict_keys, new_origin, dom_mat, destroyed_now) = {
            let b = &mut self.falling_bodies[idx];
            let orig = b.origin;
            let com = b.com_local;
            let rot = b.rot;
            let world_pivot = orig + com;
            let frac_gen = b.fracture_gen;
            // Ağaçlarda bütünlüğü koru: gövdeyi bağlı bileşenlere/dilimlere bölüp ayrı
            // düşen parçalara ayırma. Yalnızca tek parça gövde kalır; dal/yaprak dökülmesi
            // çarpma anında kontrollü düşme animasyonuyla yapılır.
            let is_tree_body = b.anchored
                || material::is_tree_part(b.dominant_material)
                || b.voxels
                    .iter()
                    .step_by((b.voxels.len() / 256).max(1))
                    .any(|&(_, m)| material::is_tree_part(m));
            // Her fiziksel gövde tek bağlı voxel bileşeni olmalı; aksi halde birbirinden kopuk
            // parçalar tek gövde gibi birlikte taşınır/devrilir.
            // - Dikili (anchored) ağaç: kopan kısımlar ayrı gövde olmaz, kırıntıya dönüşür;
            //   yalnızca ana gövde kalır (erken parçalanma yok).
            // - Devrilmiş/yerdeki ağaç veya kütük: kesince kopan parçalar AYRI fizik gövdelerine ayrılır.
            let anchored_tree = b.anchored && is_tree_body;
            if !anchored_tree {
                let mut comps = split_connected_components(&b.voxels);
                if comps.len() > 1 {
                    // En büyük (eşitlikte daha üstteki) bileşen ana gövdede kalır.
                    comps.sort_by_key(|c| {
                        let max_y = c.iter().map(|&(p, _)| p[1]).max().unwrap_or(0);
                        std::cmp::Reverse((c.len(), max_y))
                    });
                    let main_comp = comps.remove(0);
                    for mut other in comps {
                        if other.len() < 24 {
                            for &([lx, ly, lz], mat) in other.iter().take(16) {
                                if removed_samples.len() < 72 {
                                    let lp = Vec3::new(
                                        (lx as f32 + 0.5) * MICRO_VOXEL_M,
                                        (ly as f32 + 0.5) * MICRO_VOXEL_M,
                                        (lz as f32 + 0.5) * MICRO_VOXEL_M,
                                    );
                                    let wp = world_pivot + rot * (lp - com);
                                    removed_samples.push((wp.to_array(), mat));
                                }
                            }
                        } else {
                            // Bileşeni kendi yerel sıfırına normalize et ve dönüşü koruyarak dünya
                            // konumunu eş; normalize_cluster_voxels(sıfır) bize yerel kaymayı verir.
                            let (shift_local, s_size) =
                                normalize_cluster_voxels(Vec3::ZERO, &mut other);
                            let fallback = other.first().map(|v| v.1).unwrap_or(b.dominant_material);
                            let (_, _, _, _, new_com) =
                                compute_voxel_material_stats(&other, fallback);
                            let s_orig = world_pivot + rot * (shift_local - com + new_com) - new_com;
                            split_shards.push((s_orig, s_size, other, rot, frac_gen));
                        }
                    }
                    b.voxels = main_comp;
                }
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
        let mut total_removed = removed_count;
        if destroyed_now {
            let body = self.falling_bodies.swap_remove(idx);
            total_removed += body.voxels.len();
            let world_pivot = body.origin + body.com_local;
            for &([lx, ly, lz], mat) in &body.voxels {
                if removed_samples.len() < 72 {
                    let lp = Vec3::new(
                        (lx as f32 + 0.5) * MICRO_VOXEL_M,
                        (ly as f32 + 0.5) * MICRO_VOXEL_M,
                        (lz as f32 + 0.5) * MICRO_VOXEL_M,
                    );
                    let wp = world_pivot + body.rot * (lp - body.com_local);
                    removed_samples.push((wp.to_array(), mat));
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
            removed_voxels: total_removed,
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
            b.held_unearth_s = 0.0;
            b.resting = false;
            b.anchored = false;
            b.ground_contact_prev = false;
            b.vel = Vec3::ZERO;
            b.age = 0.0;
            let span = b.size_m.x.max(b.size_m.y).max(b.size_m.z);
            let desired = (span * 1.15 + 2.2).clamp(2.4, 7.5);
            b.hold_dist = desired.min(((best_t as f32) - span * 0.45).max(1.5));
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
            // İleri yuvarlanma (rolling) ekseni: +Z'ye fırlatılan gövde +X etrafında döner;
            // böylece zemine değdiğinde kaymak yerine doğal yuvarlanmaya devam eder.
            let roll_axis = Vec3::Y.cross(fwd).normalize_or_zero();
            let spin = (4.2 * weight_factor).clamp(1.4, 5.0);
            let mut ang = roll_axis * spin;
            ang += Vec3::Y * (spin * 0.20);
            if ang.length_squared() < 1e-4 {
                // Dikey aşağı/yukarı fırlatmada yan eksen etrafında hafif takla.
                let side = fwd.cross(Vec3::X).normalize_or_zero();
                ang = side * spin;
            }
            b.ang_vel = ang.clamp_length_max(5.5);
            b.scrape_dist = 0.0;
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

    /// Kesilip devrilmiş ağaç gövdesini işaretler (tekrar oyulup odun vermemesi + ağır devrilme fiziği).
    pub fn mark_felled_tree(&mut self, body_id: i32) {
        if let Some(b) = self.falling_bodies.iter_mut().find(|b| b.id == body_id) {
            b.is_felled_tree = true;
        }
    }

    pub fn is_felled_tree(&self, body_id: i32) -> bool {
        self.falling_bodies
            .iter()
            .find(|b| b.id == body_id)
            .is_some_and(|b| b.is_felled_tree)
    }

    /// Kesilip devrilmiş ağaç/parça gövdesinin kırılınca düşüreceği eşya adedini ayarlar.
    pub fn set_break_drop_items(&mut self, body_id: i32, items: u16) {
        if let Some(b) = self.falling_bodies.iter_mut().find(|b| b.id == body_id) {
            b.break_drop_items = items;
        }
    }

    pub fn break_drop_items(&self, body_id: i32) -> u16 {
        self.falling_bodies
            .iter()
            .find(|b| b.id == body_id)
            .map(|b| b.break_drop_items)
            .unwrap_or(0)
    }

    /// Gövdeyi fizik listesinden çıkarır ve GPU'dan temizlenmesi için alt-chunk anahtarlarını döndürür.
    pub fn remove_body_by_id(&mut self, body_id: i32) -> Vec<(u8, i32, i32, i32)> {
        if let Some(pos) = self.falling_bodies.iter().position(|b| b.id == body_id) {
            let body = self.falling_bodies.remove(pos);
            body.sub_chunks.into_iter().map(|(k, _, _)| k).collect()
        } else {
            Vec::new()
        }
    }

    /// Kesilen bir ağaca kök tabanı etrafında hafif doğal devrilme başlangıcı verir.
    /// Dönüş ağırlık merkezi (CoM) yerine taban pivotu etrafında yapılır; böylece gövde
    /// zemine gömülüp yukarı itilmez ve ağır hissi korur.
    pub fn apply_tree_tip_impulse(&mut self, body_id: i32, dir_xz: Vec3) {
        if let Some(b) = self.falling_bodies.iter_mut().find(|b| b.id == body_id) {
            let d = Vec3::new(dir_xz.x, 0.0, dir_xz.z).normalize_or_zero();
            let fall_dir = if d.length_squared() > 0.01 { d } else { Vec3::X };
            let tip_axis = Vec3::Y.cross(fall_dir).normalize_or_zero();
            if tip_axis.length_squared() > 0.01 {
                // Gövde taban merkezini (alt katman voxellerinin x/z ortası) sabit tutarak
                // organik taç ağırlığından bağımsız doğal bir ön eğim uygula.
                let mut min_y = u16::MAX;
                for &(c, _) in &b.voxels {
                    min_y = min_y.min(c[1]);
                }
                let mut pivot_local = Vec3::new(b.com_local.x, 0.0, b.com_local.z);
                if min_y != u16::MAX {
                    let mut sx = 0.0f32;
                    let mut sz = 0.0f32;
                    let mut n = 0.0f32;
                    for &([lx, ly, lz], _) in &b.voxels {
                        if ly == min_y {
                            sx += (lx as f32 + 0.5) * MICRO_VOXEL_M;
                            sz += (lz as f32 + 0.5) * MICRO_VOXEL_M;
                            n += 1.0;
                        }
                    }
                    if n > 0.0 {
                        pivot_local = Vec3::new(sx / n, 0.0, sz / n);
                    }
                }
                let world_pivot = b.origin + b.com_local + b.rot * (pivot_local - b.com_local);
                let q = Quat::from_axis_angle(tip_axis, 0.045);
                let new_rot = (q * b.rot).normalize();
                b.origin = world_pivot - b.com_local - new_rot * (pivot_local - b.com_local);
                b.rot = new_rot;
                b.vel = Vec3::ZERO;
                b.ang_vel += tip_axis * 0.95;
                b.resting = false;
                b.anchored = false;
                b.ground_contact_prev = false;
                b.age = 0.0;
                b.sleep_timer = 0.0;
            }
        }
    }

    /// Gövdenin baskın malzeme türü.
    pub fn body_dominant_material(&self, body_id: i32) -> u8 {
        self.falling_bodies
            .iter()
            .find(|b| b.id == body_id)
            .map(|b| b.dominant_material)
            .unwrap_or(mirugeng_voxel::material::AIR)
    }

    /// Dik duran ağaç/statik kütleyi fiziksel olarak dondurur (vurulana kadar yerinde kalır).
    pub fn freeze_body_standing(&mut self, body_id: i32) {
        if let Some(b) = self.falling_bodies.iter_mut().find(|b| b.id == body_id) {
            b.resting = true;
            b.anchored = true;
            b.ground_contact_prev = true;
            b.held = false;
            b.vel = Vec3::ZERO;
            b.ang_vel = Vec3::ZERO;
            b.age = 0.0;
            b.sleep_timer = 0.0;
        }
    }

    /// Devrilen ağaçtan tüm yaprakları ve ince dalları ayırır; yalnızca merkezi kalın gövde kalır.
    /// Dönen liste: `(dünya_konumu, malzeme)` düşen yaprak/dal voksel örnekleri.
    #[allow(dead_code)]
    pub fn shed_tree_leaves_and_twigs(&mut self, body_id: i32) -> Vec<([f32; 3], u8)> {
        let Some(idx) = self.falling_bodies.iter().position(|b| b.id == body_id) else {
            return Vec::new();
        };
        let b = &mut self.falling_bodies[idx];
        let old_voxels = std::mem::take(&mut b.voxels);
        let pivot = b.origin + b.com_local;
        let com = b.com_local;
        let rot = b.rot;
        let mut kept = Vec::with_capacity(old_voxels.len() / 4);
        let mut removed = Vec::new();
        for &(c, mat) in &old_voxels {
            let drop = material::is_leaves(mat) || material::is_tree_branch(mat);
            if drop {
                let lp = Vec3::new(
                    (c[0] as f32 + 0.5) * MICRO_VOXEL_M,
                    (c[1] as f32 + 0.5) * MICRO_VOXEL_M,
                    (c[2] as f32 + 0.5) * MICRO_VOXEL_M,
                );
                let wp = pivot + rot * (lp - com);
                if removed.len() < 512 {
                    removed.push((wp.to_array(), mat));
                }
            } else {
                kept.push((c, mat));
            }
        }
        if kept.is_empty() {
            b.voxels = old_voxels;
            return Vec::new();
        }
        b.voxels = kept;
        b.normalize_and_rebuild_occupancy();
        removed
    }

    /// Gövdenin dünya uzayındaki en alçak voksel merkezinin Y değeri (kökten kopma tespiti için).
    pub fn body_lowest_world_y(&self, body_id: i32) -> Option<f32> {
        let b = self.falling_bodies.iter().find(|b| b.id == body_id)?;
        let pivot = b.origin + b.com_local;
        let mut min_y = f32::INFINITY;
        for &([lx, ly, lz], _) in &b.voxels {
            let lp = Vec3::new(
                (lx as f32 + 0.5) * MICRO_VOXEL_M,
                (ly as f32 + 0.5) * MICRO_VOXEL_M,
                (lz as f32 + 0.5) * MICRO_VOXEL_M,
            );
            let wp = pivot + b.rot * (lp - b.com_local);
            min_y = min_y.min(wp.y);
        }
        if min_y.is_finite() {
            Some(min_y)
        } else {
            None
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
            Quat::IDENTITY,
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
        rot: Quat,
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
            held_unearth_s: if held { 0.35 } else { 0.0 },
            resting: false,
            anchored: false,
            is_felled_tree: false,
            break_drop_items: 0,
            ground_contact_prev: false,
            hold_dist,
            voxel_count,
            dominant_material: dom_mat,
            mass_kg,
            avg_hardness,
            avg_toughness,
            com_local,
            rot,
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
            // Remesh sonrası gövdeyi dondurma: hız/dönüş korunur, fizik destek ve devrilme
            // kontrolünü yeniden yapar. (Eskiden resting=true + vel=0 gövdeyi havada/kenarda kilitliyordu.)
            b.resting = false;
            b.anchored = false;
            b.age = 0.0;
            b.sleep_timer = 0.0;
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use mirugeng_voxel::material;
    use crate::physics::rigid_body::body::{
        compute_hull_samples, compute_inv_inertia_local, compute_voxel_material_stats,
        FallingClusterBody, VoxelOccupancy,
    };

    fn make_rotated_body(voxels: Vec<([u16; 3], u8)>, size_vox: [u16; 3], rot: Quat) -> FallingClusterBody {
        let (mass_kg, avg_h, avg_t, dom, com_local) =
            compute_voxel_material_stats(&voxels, material::STONE);
        let occ = Arc::new(VoxelOccupancy::from_voxels(&voxels));
        let hull_samples = compute_hull_samples(&voxels, &occ);
        let size_m = Vec3::new(
            size_vox[0] as f32 * MICRO_VOXEL_M,
            size_vox[1] as f32 * MICRO_VOXEL_M,
            size_vox[2] as f32 * MICRO_VOXEL_M,
        );
        FallingClusterBody {
            id: 77,
            sub_chunks: Vec::new(),
            origin: Vec3::new(10.0, 20.0, -5.0),
            size_m,
            vel: Vec3::ZERO,
            held: false,
            held_unearth_s: 0.0,
            resting: true,
            anchored: false,
            is_felled_tree: false,
            break_drop_items: 0,
            ground_contact_prev: false,
            hold_dist: 3.0,
            voxel_count: voxels.len(),
            dominant_material: dom,
            mass_kg,
            avg_hardness: avg_h,
            avg_toughness: avg_t,
            com_local,
            rot,
            ang_vel: Vec3::ZERO,
            tex_shift_vox: [0, 0, 0],
            occupancy: occ,
            hull_samples,
            inv_inertia_local: compute_inv_inertia_local(mass_kg, size_m),
            sleep_timer: 0.0,
            voxels,
            sample_offsets: Vec::new(),
            age: 0.0,
            scrape_dist: 0.0,
            scrape_cd: 0.0,
            side_scrape_cd: 0.0,
            crumble_stage: 0,
            fracture_gen: 0,
            lod: 0,
            scrape_contact_world: None,
        }
    }

    fn voxel_local_center([lx, ly, lz]: [u16; 3]) -> Vec3 {
        Vec3::new(
            (lx as f32 + 0.5) * MICRO_VOXEL_M,
            (ly as f32 + 0.5) * MICRO_VOXEL_M,
            (lz as f32 + 0.5) * MICRO_VOXEL_M,
        )
    }

    #[test]
    fn test_carve_rotated_resting_body_removes_world_local_voxels() {
        let mut voxels = Vec::new();
        for x in 0u16..8 {
            for y in 0u16..8 {
                for z in 0u16..8 {
                    voxels.push(([x, y, z], material::STONE));
                }
            }
        }
        let rot = Quat::from_euler(glam::EulerRot::YXZ, 0.63, 0.41, -0.37).normalize();
        let body = make_rotated_body(voxels.clone(), [8, 8, 8], rot);
        let center_local = voxel_local_center([6, 5, 4]);
        let center_world = body.local_to_world(center_local);
        let size_m = 0.5f32;
        let half = (size_m * 0.5).max(MICRO_VOXEL_M * 0.65);
        let expected_removed = voxels
            .iter()
            .filter(|&&(c, _)| (body.local_to_world(voxel_local_center(c)) - center_world).length() <= half)
            .count();
        assert!(expected_removed > 0 && expected_removed < voxels.len() - 24);

        let mut sys = DebrisSystem::new(12);
        sys.falling_bodies.push(body);
        let res = sys
            .carve_resting_body(77, center_world, size_m, true)
            .expect("Dondurulmus govde oyulabilmeli");
        assert!(!res.destroyed);
        let after = &sys.falling_bodies[0];
        assert_eq!(
            after.voxels.len(),
            voxels.len() - expected_removed,
            "Donmus govdede oyulan voksel sayisi gercek dunya-kuresiyle eslesmeli"
        );
        for &(c, _) in &after.voxels {
            let wp = after.local_to_world(voxel_local_center(c));
            let d = (wp - center_world).length();
            assert!(
                d > half - 1e-3,
                "Oyulma yaricapi disindaki voksel korunmali (d={d}, half={half})"
            );
        }
    }

    #[test]
    fn test_carve_rotated_body_split_shard_preserves_world_shape_and_rotation() {
        let mut voxels = Vec::new();
        for x in 0u16..16 {
            for y in 0u16..2 {
                for z in 0u16..2 {
                    voxels.push(([x, y, z], material::STONE));
                }
            }
        }
        let rot = Quat::from_euler(glam::EulerRot::YXZ, 0.55, -0.31, 0.22).normalize();
        let body = make_rotated_body(voxels.clone(), [16, 2, 2], rot);
        let original: Vec<Vec3> = voxels
            .iter()
            .map(|&(c, _)| body.local_to_world(voxel_local_center(c)))
            .collect();
        // Orta iki voksel katmanını tam kes: iki bağlı parça da >= 24 voksel kalır.
        let cut_world = body.local_to_world(Vec3::new(8.0 * MICRO_VOXEL_M, 1.0 * MICRO_VOXEL_M, 1.0 * MICRO_VOXEL_M));
        let mut sys = DebrisSystem::new(13);
        sys.falling_bodies.push(body);
        let res = sys
            .carve_resting_body(77, cut_world, 0.125, false)
            .expect("Donmus govde kesilebilmeli");
        assert_eq!(res.split_shards.len(), 1, "Kopan parca ayri shard olmali");
        let (s_orig, _s_size, s_vox, s_rot, _fgen) = &res.split_shards[0];
        assert!((*s_rot).angle_between(rot) < 1e-4, "Shard donusu korunmali");
        let (_, _, _, _, com) = compute_voxel_material_stats(s_vox, material::STONE);
        let pivot = *s_orig + com;
        for &(c, _) in s_vox {
            let wp = pivot + *s_rot * (voxel_local_center(c) - com);
            assert!(
                original.iter().any(|&p| (p - wp).length() < 1e-3),
                "Kopan shard vokselleri dunyada ayni yerde kalmali (wp={wp:?})"
            );
        }
    }

    #[test]
    fn test_carve_tree_keeps_trunk_coherent_without_split_shards() {
        let mut voxels = Vec::new();
        for y in 0u16..24 {
            for x in 0u16..3 {
                for z in 0u16..3 {
                    voxels.push(([x, y, z], material::WOOD));
                }
            }
        }
        let mut body = make_rotated_body(voxels.clone(), [3, 24, 3], Quat::IDENTITY);
        body.anchored = true;
        let cut_world = body.local_to_world(Vec3::new(
            1.5 * MICRO_VOXEL_M,
            12.0 * MICRO_VOXEL_M,
            1.5 * MICRO_VOXEL_M,
        ));
        let mut sys = DebrisSystem::new(14);
        sys.falling_bodies.push(body);
        let res = sys
            .carve_resting_body(77, cut_world, 0.25, true)
            .expect("Agac govdesi oyulabilmeli");
        assert!(
            res.split_shards.is_empty(),
            "Agac oyulurken ayri parcalara/dilimlere bolunmemeli"
        );
        assert_eq!(sys.falling_bodies.len(), 1, "Govde tek fiziksel parca kalmali");
        assert!(
            sys.falling_bodies[0].voxels.len() < voxels.len()
                && sys.falling_bodies[0].voxels.len() > 150,
            "Ana govde tek parca ve buyuk kismi korumali"
        );
    }

    #[test]
    fn test_carve_fallen_tree_log_splits_disconnected_pieces_into_separate_bodies() {
        let mut voxels = Vec::new();
        for y in 0u16..24 {
            for x in 0u16..3 {
                for z in 0u16..3 {
                    voxels.push(([x, y, z], material::WOOD));
                }
            }
        }
        let body = make_rotated_body(voxels.clone(), [3, 24, 3], Quat::IDENTITY);
        assert!(!body.anchored);
        let cut_world = body.local_to_world(Vec3::new(
            1.5 * MICRO_VOXEL_M,
            12.0 * MICRO_VOXEL_M,
            1.5 * MICRO_VOXEL_M,
        ));
        let mut sys = DebrisSystem::new(15);
        sys.falling_bodies.push(body);
        let res = sys
            .carve_resting_body(77, cut_world, 0.25, true)
            .expect("Yerdeki kütük kesilebilmeli");
        assert!(
            !res.split_shards.is_empty(),
            "Kesilen kütüğün kopan parçası ayrı fizik gövdesi olmalı"
        );
        let main = &sys.falling_bodies[0];
        assert_eq!(
            split_connected_components(&main.voxels).len(),
            1,
            "Ana gövdede kopuk ikinci parça kalmamalı"
        );
        for (_, _, shard, _, _) in &res.split_shards {
            assert_eq!(
                split_connected_components(shard).len(),
                1,
                "Kopan parça da tek bağlı bileşen olmalı"
            );
        }
    }

    #[test]
    fn test_throw_sets_forward_roll_spin_and_velocity() {
        let mut voxels = Vec::new();
        for x in 0u16..4 {
            for y in 0u16..4 {
                for z in 0u16..4 {
                    voxels.push(([x, y, z], material::STONE));
                }
            }
        }
        let mut body = make_rotated_body(voxels, [4, 4, 4], Quat::IDENTITY);
        body.held = true;
        body.resting = false;
        let mut sys = DebrisSystem::new(21);
        sys.falling_bodies.push(body);
        assert!(sys.throw_held_body(Vec3::Z));
        let b = &sys.falling_bodies[0];
        assert!(!b.held, "Firlatilan govde artik tutulmuyor olmali");
        assert!(b.vel.z > 5.0, "Ileri hiz verilmeli: {:?}", b.vel);
        assert!(b.vel.y > 0.5, "Hafif yukari yay verilmeli: {:?}", b.vel);
        assert!(b.ang_vel.x > 0.5, "+Z ileri atista +X yuvarlanma spini olmali: {:?}", b.ang_vel);
        assert!(
            b.ang_vel.length() <= 5.5 + 1e-3,
            "Asiri spin sinirlanmali: {:?}",
            b.ang_vel
        );
    }


    #[test]
    fn test_apply_remeshed_body_preserves_motion_and_does_not_freeze() {
        let mut voxels = Vec::new();
        for x in 0u16..4 {
            for y in 0u16..4 {
                for z in 0u16..4 {
                    voxels.push(([x, y, z], material::STONE));
                }
            }
        }
        let mut body = make_rotated_body(voxels, [4, 4, 4], Quat::IDENTITY);
        body.resting = false;
        body.vel = Vec3::new(6.0, -1.0, 0.0);
        body.ang_vel = Vec3::new(0.0, 0.0, -2.0);
        let mut sys = DebrisSystem::new(33);
        sys.falling_bodies.push(body);
        sys.apply_remeshed_body(77, Vec3::new(1.0, 2.0, 3.0), Vec::new(), false);
        let b = &sys.falling_bodies[0];
        assert!(!b.resting, "Remesh sonrasi govde uykuya kilitlenmemeli");
        assert_eq!(b.vel, Vec3::new(6.0, -1.0, 0.0), "Hiz korunmali");
        assert_eq!(b.ang_vel, Vec3::new(0.0, 0.0, -2.0), "Acisal hiz korunmali");
        assert_eq!(b.age, 0.0);
    }

    #[test]
    fn test_shed_tree_leaves_and_twigs_keeps_solid_trunk() {
        let mut voxels = Vec::new();
        for y in 0u16..8 {
            for x in 0u16..4 {
                for z in 0u16..4 {
                    voxels.push(([x, y, z], material::WOOD));
                }
            }
        }
        // İnce dal (x=4..7)
        for x in 4u16..8 {
            voxels.push(([x, 4, 1], material::TREE_OAK_BRANCH));
        }
        // Yapraklar
        for y in 5u16..8 {
            for x in 4u16..7 {
                for z in 0u16..3 {
                    voxels.push(([x, y, z], material::TREE_OAK_LEAF_A));
                }
            }
        }
        let mut sys = DebrisSystem::new(21);
        let body = make_rotated_body(voxels, [8, 8, 4], Quat::IDENTITY);
        sys.falling_bodies.push(body);
        let removed = sys.shed_tree_leaves_and_twigs(77);
        assert!(!removed.is_empty());
        assert!(removed.iter().any(|&(_, m)| material::is_leaves(m)));
        assert!(removed.iter().any(|&(_, m)| material::is_wood(m)));
        let kept = &sys.falling_bodies[0].voxels;
        assert!(kept.iter().all(|&(_, m)| material::is_wood(m)));
        assert!(kept.len() >= 4 * 4 * 8, "Katı gövde korunmalı: {}", kept.len());
    }

}
