//! Gecikmeli voxel hasarı: vurulan noktadaki voxel parçaları önce çatlar/toz saçar,
//! kısa süre sonra kırılıp yok olur. Dik duran ağaç gövdesi kökünden koparsa
//! (ana parça havada kalırsa) kırıldığı yerden kopup fiziksel olarak devrilir.

use glam::{DVec3, Vec3};
use crate::MirugengApp;

#[derive(Debug, Clone, Copy)]
pub enum DamageTarget {
    Terrain {
        center: DVec3,
        size_m: f32,
        sphere: bool,
    },
    Body {
        body_id: i32,
        center: Vec3,
        size_m: f32,
        sphere: bool,
        standing_tree: bool,
        hit_dir: Vec3,
    },
}

#[derive(Debug, Clone, Copy)]
pub struct PendingVoxelDamage {
    pub target: DamageTarget,
    pub timer: f32,
    #[allow(dead_code)]
    pub dir: Vec3,
}

#[derive(Debug, Clone, Copy)]
pub struct TreeChopState {
    pub key: (usize, u32, u32, u32),
    pub variant: usize,
    pub slot: usize,
    pub tree_pos: Vec3,
    pub fall_dir: Vec3,
    pub hit_point: Vec3,
    pub progress: f32,
    pub beats_done: u8,
}

#[derive(Debug, Clone, Copy)]
pub struct LogChopState {
    pub body_id: i32,
    pub hit_point: Vec3,
    pub progress: f32,
    pub beats_done: u8,
}

pub(crate) fn tree_chop_key(variant: usize, tree_pos: Vec3) -> (usize, u32, u32, u32) {
    (
        variant,
        tree_pos.x.to_bits(),
        tree_pos.y.to_bits(),
        tree_pos.z.to_bits(),
    )
}

impl MirugengApp {
    /// Ağaç kesim vuruşu geri bildirimi: kademeli kıymık patlaması + yükselen HitWood sesi.
    pub(crate) fn trigger_tree_chop_beat(&mut self, state: &TreeChopState, beat: u8) {
        let counts = [6usize, 10, 14, 18];
        let count = counts[(beat.saturating_sub(1) as usize).min(counts.len() - 1)];
        self.debris.spawn_mining_burst(
            state.hit_point,
            mirugeng_voxel::material::WOOD,
            count,
            state.fall_dir,
        );
        let gain = 0.78 + 0.08 * beat as f32;
        self.audio
            .play_scaled(crate::audio::SoundId::HitWood, gain, 0.0);
    }

    /// Minecraft tarzı süre dolunca dikili ağacı bütün halde fiziksel gövdeye çevirip devirir.
    /// Başarılıysa `true` döner.
    pub(crate) fn fell_tree_now(&mut self, state: TreeChopState) -> bool {
        let Some((idx, inst)) = self.flora_lists.get(state.slot).and_then(|list| {
            list.iter().enumerate().find_map(|(i, inst)| {
                let dx = inst.pos_scale[0] - state.tree_pos.x;
                let dy = inst.pos_scale[1] - state.tree_pos.y;
                let dz = inst.pos_scale[2] - state.tree_pos.z;
                (dx * dx + dy * dy + dz * dz < 0.04).then_some((i, *inst))
            })
        }) else {
            return false;
        };
        let (_, tree_height_m) =
            crate::space_trees::tree_collider_dims(state.variant, inst.pos_scale[3]);
        let drop_items: usize = if tree_height_m < 12.0 {
            4
        } else if tree_height_m < 18.0 {
            6
        } else {
            8
        };
        let Some((cl, _sfx, stump_cl)) = self.extract_flora_as_cluster(
            crate::flora_physics::FloraHitKind::Tree(state.variant),
            idx,
            true,
            true,
        ) else {
            return false;
        };
        // Düşüş başlar başlamaz yapraklar/dallar yok olur: taç bölgesinden kısa ömürlü
        // yaprak/dal kıymığı patlaması saç, dinamik gövde yalnızca katı gövde olarak düşsün.
        {
            let leaf_mat = match state.variant {
                0..=2 => mirugeng_voxel::material::TREE_OAK_LEAF_A,
                3..=5 => mirugeng_voxel::material::TREE_PINE_LEAF_A,
                6..=7 => mirugeng_voxel::material::TREE_BIRCH_LEAF_A,
                _ => mirugeng_voxel::material::TREE_WILLOW_LEAF_A,
            };
            let branch_mat = match state.variant {
                0..=2 => mirugeng_voxel::material::TREE_OAK_BRANCH,
                3..=5 => mirugeng_voxel::material::TREE_PINE_BRANCH,
                6..=7 => mirugeng_voxel::material::TREE_BIRCH_BRANCH,
                _ => mirugeng_voxel::material::TREE_WILLOW_BRANCH,
            };
            let base = state.tree_pos;
            let h = tree_height_m.max(1.0);
            let crown_r = (h * 0.22).clamp(0.8, 4.5);
            let mut puff = Vec::with_capacity(110);
            for i in 0..110usize {
                let t = (i as f32 + 0.5) / 110.0;
                let y = base.y + h * (0.28 + 0.68 * t);
                let ang = i as f32 * 2.399_963_2;
                let rad = crown_r * (1.0 - t * 0.78) * (0.45 + 0.55 * ((i * 7) % 5) as f32 / 4.0);
                let pos = Vec3::new(
                    base.x + ang.cos() * rad,
                    y,
                    base.z + ang.sin() * rad,
                );
                let mat = if i % 11 == 0 { branch_mat } else { leaf_mat };
                puff.push((pos.to_array(), mat, Vec3::new(0.0, -0.15, 0.0)));
            }
            self.debris.spawn_tree_shed_debris(&puff);
        }
        // Kök kütüğü ağacın doğal tabanına pasif statik dünya vokseli olarak işlenir;
        // fiziksel bir gövde değildir (uyanmaz, titremez, temas döngüsüne girmez).
        if let Some(stump_cl) = stump_cl {
            self.stamp_stump_into_world(stump_cl);
        }
        let (cl_origin, sub_chunks, sub_meta) = self.register_cluster_body(cl, false, 0.0);
        let Some(body_id) = self.debris.last_body_id() else {
            return false;
        };
        self.debris.mark_felled_tree(body_id);
        self.debris.set_break_drop_items(body_id, drop_items as u16);
        self.upload_cluster_sub_chunks(cl_origin, &sub_chunks, &sub_meta);
        let fall_dir = if state.fall_dir.length_squared() > 0.01 {
            state.fall_dir
        } else {
            Vec3::X
        };
        self.debris.apply_tree_tip_impulse(body_id, fall_dir);
        let base_center = state.tree_pos + Vec3::new(0.0, 0.5, 0.0);
        self.debris
            .spawn_mining_burst(base_center, mirugeng_voxel::material::WOOD, 18, fall_dir);
        self.audio.play(crate::audio::SoundId::TreeFall);
        true
    }

    pub(crate) fn trigger_log_chop_beat(&mut self, state: &LogChopState, beat: u8) {
        let counts = [5usize, 9, 13];
        let n = counts[(beat.saturating_sub(1) as usize).min(counts.len() - 1)];
        self.debris.spawn_mining_burst(
            state.hit_point,
            mirugeng_voxel::material::WOOD,
            n,
            Vec3::ZERO,
        );
        let gain = 0.80 + 0.10 * beat as f32;
        self.audio
            .play_scaled(crate::audio::SoundId::HitWood, gain, 0.0);
    }
}

#[derive(Debug, Clone, Copy)]
pub struct StandingTreeInfo {
    pub base_y: f32,
    pub variant: usize,
    pub tree_pos: Vec3,
    pub pos_scale: [f32; 4],
    /// Dikili ağaca yapılan başarılı gövde oymaları; birkaç kesimden sonra ağaç devrilir.
    pub trunk_hits: u8,
}

#[allow(dead_code)]
const REPEAT_HIT_ACCEL_S: f32 = 0.16;
#[allow(dead_code)]
const MIN_DAMAGE_TIMER_S: f32 = 0.035;
const TREE_DETACH_EPS_M: f32 = 0.28;
/// Dikili ağacın devrilmesi için gereken başarılı gövde kesimi sayısı.
const TREE_CHOPS_TO_FELL: u8 = 4;

impl MirugengApp {
    #[allow(dead_code)]
    pub(crate) fn schedule_terrain_damage(
        &mut self,
        center: DVec3,
        size_m: f32,
        sphere: bool,
        mat: u8,
        dir: Vec3,
    ) {
        let pos = center.as_vec3();
        let mut accelerated = false;
        for d in self.pending_voxel_damages.iter_mut() {
            if let DamageTarget::Terrain {
                center: c,
                size_m: s,
                ..
            } = d.target
            {
                let radius = (s.max(size_m) * 0.34).max(0.12);
                if (c.as_vec3() - pos).length_squared() <= radius * radius {
                    d.timer = (d.timer - REPEAT_HIT_ACCEL_S).max(MIN_DAMAGE_TIMER_S);
                    accelerated = true;
                    break;
                }
            }
        }
        if !accelerated {
            self.pending_voxel_damages.push(PendingVoxelDamage {
                target: DamageTarget::Terrain {
                    center,
                    size_m,
                    sphere,
                },
                timer: crate::mining::damage_delay_s(mat),
                dir,
            });
        }
        self.emit_damage_crack(pos, mat, dir);
    }

    #[allow(dead_code, clippy::too_many_arguments)]
    pub(crate) fn schedule_body_damage(
        &mut self,
        body_id: i32,
        center: Vec3,
        size_m: f32,
        sphere: bool,
        mat: u8,
        dir: Vec3,
        standing_tree: bool,
        _tree_base_y: f32,
    ) {
        let mut accelerated = false;
        for d in self.pending_voxel_damages.iter_mut() {
            if let DamageTarget::Body {
                body_id: id,
                center: c,
                size_m: s,
                ..
            } = d.target
            {
                let radius = (s.max(size_m) * 0.30).max(0.10);
                if id == body_id && (c - center).length_squared() <= radius * radius {
                    d.timer = (d.timer - REPEAT_HIT_ACCEL_S).max(MIN_DAMAGE_TIMER_S);
                    accelerated = true;
                    break;
                }
            }
        }
        if !accelerated {
            self.pending_voxel_damages.push(PendingVoxelDamage {
                target: DamageTarget::Body {
                    body_id,
                    center,
                    size_m,
                    sphere,
                    standing_tree,
                    hit_dir: dir,
                },
                timer: crate::mining::damage_delay_s(mat),
                dir,
            });
        }
        self.emit_damage_crack(center, mat, dir);
    }

    pub(crate) fn emit_damage_crack(&mut self, center: Vec3, mat: u8, dir: Vec3) {
        let count = if self.mining_carve_size_m() <= mirugeng_voxel::MICRO_VOXEL_M * 2.1 {
            1
        } else {
            2
        };
        if mat != mirugeng_voxel::material::AIR && mat != mirugeng_voxel::material::WATER {
            self.debris.spawn_mining_burst(center, mat, count, dir);
        }
        let sfx = self.material_hit_sfx(mat);
        self.audio.play(sfx);
    }

    /// Arazi hedefini gecikmesiz olarak anında kırar; parçacıklar yalnızca `res.debris_samples`
    /// üzerinden gerçek kırılan voksel sayısı ve maddesiyle üretilir.
    pub(crate) fn break_terrain_now(
        &mut self,
        center: DVec3,
        size_m: f32,
        sphere: bool,
        dir: Vec3,
    ) -> bool {
        self.resolve_pending_voxel_damage(PendingVoxelDamage {
            target: DamageTarget::Terrain {
                center,
                size_m,
                sphere,
            },
            timer: 0.0,
            dir,
        });
        true
    }

    /// Fiziksel gövdeyi gecikmesiz olarak anında oyar; parçacıklar `carve_resting_body`
    /// içindeki gerçek silinen voksellerden (`removed_samples`) üretilir.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn break_body_now(
        &mut self,
        body_id: i32,
        center: Vec3,
        size_m: f32,
        sphere: bool,
        standing_tree: bool,
        dir: Vec3,
    ) -> bool {
        self.resolve_pending_voxel_damage(PendingVoxelDamage {
            target: DamageTarget::Body {
                body_id,
                center,
                size_m,
                sphere,
                standing_tree,
                hit_dir: dir,
            },
            timer: 0.0,
            dir,
        });
        true
    }

    pub(crate) fn update_pending_voxel_damages(&mut self, dt: f32) {
        let mut i = 0usize;
        while i < self.pending_voxel_damages.len() {
            self.pending_voxel_damages[i].timer -= dt;
            if self.pending_voxel_damages[i].timer > 0.0 {
                i += 1;
                continue;
            }
            let p = self.pending_voxel_damages.swap_remove(i);
            self.resolve_pending_voxel_damage(p);
        }
    }

    fn resolve_pending_voxel_damage(&mut self, p: PendingVoxelDamage) {
        match p.target {
            DamageTarget::Terrain {
                center,
                size_m,
                sphere,
            } => {
                let res = if sphere {
                    self.world.carve_sphere_async_f64(center, size_m * 0.5, true)
                } else {
                    self.world.carve_box_async_f64(center, size_m, true)
                };
                if res.carved_voxels == 0 {
                    return;
                }
                let mat = res.dominant_material;
                let voxels = res.carved_voxels;
                let pos = center.as_vec3();
                self.grant_break_drops(mat, voxels);
                self.mining.last_mat = mat;
                self.mining.interval = crate::mining::break_duration_s(
                    mat,
                    size_m,
                    self.active_hotbar_item_idx(),
                );
                // Not: `apply_carve_result` içindeki `spawn_carve_debris(&res.debris_samples, pos)`
                // gerçekten kırılan her vokselin kendi konumu ve kendi maddesiyle tam sayıda parçacık üretir.
                self.apply_carve_result(res, pos);
            }
            DamageTarget::Body {
                body_id,
                center,
                size_m,
                sphere,
                standing_tree,
                hit_dir,
            } => {
                // Daha önce çözülen gecikmeli bir vuruş ağacı zaten devirdiyse eski hedefi atla.
                if standing_tree && !self.standing_tree_bodies.contains_key(&body_id) {
                    return;
                }
                let tree_info = if standing_tree {
                    self.standing_tree_bodies.get(&body_id).copied()
                } else {
                    None
                };
                let Some(res) =
                    self.debris
                        .carve_resting_body(body_id, center, size_m, sphere)
                else {
                    return;
                };
                let result_body_id = res.body_id;
                debug_assert_eq!(result_body_id, body_id);
                let body_id = result_body_id;
                let mat = res.dominant_material;
                let new_origin = res.new_origin;
                let destroyed = res.destroyed;
                let split_shards = res.split_shards;
                let evict_keys = res.evict_keys;
                let voxels = res.removed_voxels;
                self.grant_break_drops(mat, voxels);
                self.mining.last_mat = mat;
                self.mining.interval = crate::mining::break_duration_s(
                    mat,
                    size_m,
                    self.active_hotbar_item_idx(),
                );
                // Not: `carve_resting_body` gerçek silinen vokseller için `spawn_carve_debris` üretir.
                let sfx = self.material_hit_sfx(mat);
                self.audio.play(sfx);

                if let Some(state) = self.render.as_mut() {
                    if !evict_keys.is_empty() {
                        state.pipeline.evict_chunks(&state.ctx, &evict_keys);
                    }
                    let p_slot = mirugeng_render::flora::SPECIES_PARTICLE_CUBE;
                    self.debris.write_instances(&mut self.flora_lists[p_slot]);
                    state
                        .pipeline
                        .update_dynamic_flora_instances(&self.flora_lists);
                }

                if !destroyed {
                    // Gecikmeli hasar hedefi ağaç zaten kopmuşsa eski "dikili" akışını tekrar
                    // tetikleme; kalan gövdeyi normal serbest fiziksel gövde gibi güncelle.
                    let still_standing = standing_tree && tree_info.is_some();
                    if still_standing {
                        // Başarılı her gövde oyması ağacı biraz daha zayıflatır; birkaç kesim
                        // sonra kök bağlantısı kopmuş gibi bütün ağaç devrilir.
                        if let Some(info) = self.standing_tree_bodies.get_mut(&body_id) {
                            info.trunk_hits = info.trunk_hits.saturating_add(1);
                        }
                        let Some(info) = self.standing_tree_bodies.get(&body_id).copied() else {
                            self.remesh_settled_body(body_id, new_origin, false, true);
                            return;
                        };
                        let base = info.base_y;
                        let lowest = self
                            .debris
                            .body_lowest_world_y(body_id)
                            .unwrap_or(base);
                        let fell = lowest > base + TREE_DETACH_EPS_M || info.trunk_hits >= TREE_CHOPS_TO_FELL;
                        if fell {
                            // Kök bağlantısı koptu: ağaç BÜTÜN halde (gövde+dallar+yapraklar)
                            // tabanından kopup ağır ağır devrilir; oyulmuş dinamik gövde zaten sahnede.
                            self.remove_static_tree_instances(info.variant, info.pos_scale);
                            self.standing_tree_bodies.remove(&body_id);
                            let origin = self
                                .debris
                                .body_voxels(body_id)
                                .map(|(o, _)| o)
                                .unwrap_or(new_origin);
                            self.remesh_settled_body(body_id, origin, false, true);
                            self.debris.apply_tree_tip_impulse(body_id, hit_dir);
                        } else {
                            // Hâlâ kökünde duruyor ama oyulan voxeller görünmeli: dinamik
                            // gövdeyi GPU'ya hemen yükle, statik atlas zaten ilk vuruşta kalktı.
                            self.remesh_settled_body(body_id, new_origin, false, true);
                            self.debris.freeze_body_standing(body_id);
                        }
                    } else {
                        self.remesh_settled_body(body_id, new_origin, false, true);
                    }
                } else {
                    if let Some(info) = tree_info {
                        self.remove_static_tree_instances(info.variant, info.pos_scale);
                    }
                    self.standing_tree_bodies.remove(&body_id);
                }

                for (s_orig, s_size, s_vox, s_rot, fgen) in split_shards {
                    self.spawn_shatter_shard(
                        s_orig,
                        s_size,
                        s_vox,
                        s_rot,
                        Vec3::new(hit_dir.x * 0.45, -0.35, hit_dir.z * 0.45),
                        fgen,
                        0,
                    );
                }
                let sfx = self.material_hit_sfx(mat);
                self.audio.play(sfx);
            }
        }
    }
}

