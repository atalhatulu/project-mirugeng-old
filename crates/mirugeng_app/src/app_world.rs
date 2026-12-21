//! Sonsuz chunk akışı (`pump_infinite_streaming`) ve anlık seed yenileme (`regenerate_random_island`).

use glam::{DVec3, Vec3};
use mirugeng_render::DynamicChunkUpload;
use mirugeng_voxel::{
    sample_landscape_height_m, ChunkKey, EditableMicroWorld, GreedyChunkMesh,
    InfiniteChunkStreamer, LANDSCAPE_WATER_Y_M,
};

use crate::spawn::{ensure_safe_spawn_above_world, find_scenic_spawn};
use crate::world_gen::build_landscape_parallel;
use crate::MirugengApp;

#[allow(dead_code)]
pub(crate) fn approx_carve_voxels(size_m: f32, sphere: bool) -> usize {
    let cells = (size_m / mirugeng_voxel::MICRO_VOXEL_M).max(1.0);
    if sphere {
        (4.18879 * (cells * 0.5).powi(3)).max(1.0) as usize
    } else {
        (cells * cells * cells).max(1.0) as usize
    }
}

impl MirugengApp {
    /// `R` tuşuna basıldığında oyunu kapatmadan anlık yeni rastgele 1 km Ada üretir (~15-30 ms).
    pub(crate) fn regenerate_random_island(&mut self) {
        let mut z = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(self.seed.wrapping_add(1))
            ^ self.seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^= z >> 31;
        let new_seed = 100_000_000 + (z % 900_000_000);

        let t0 = std::time::Instant::now();
        let (scenic_feet, scenic_target) = find_scenic_spawn(new_seed);
        let mut built = build_landscape_parallel(new_seed, scenic_feet);
        let near_chunks = std::mem::take(&mut built.near_chunks);
        let initial_keys = std::mem::take(&mut built.initial_keys);

        let world = EditableMicroWorld::new_from_chunks(new_seed, near_chunks);
        let safe_feet = ensure_safe_spawn_above_world(&world, scenic_feet);

        let mut streamer = InfiniteChunkStreamer::new(new_seed, initial_keys);
        streamer.set_lod_quality(self.lod_quality);
        streamer.set_forward_shift_ratio(self.forward_shift_ratio);

        self.seed = new_seed;
        self.world = world;
        self.streamer = streamer;
        self.reset_world_state(new_seed);
        // Yeni dünya: temiz başlangıç envanteri ve inşa hızlı seçimi.
        self.inventory = crate::inventory::InventoryState::default();
        self.apply_active_hotbar_item();
        self.tool_mode = crate::build_mode::ToolMode::DestroyPhysics;
        self.stream_pending = 0;

        let dir = (scenic_target - (safe_feet + Vec3::Y * 1.75)).normalize_or_zero();
        self.player.feet_pos = safe_feet.as_dvec3();
        self.player.yaw = dir.z.atan2(dir.x);
        self.player.pitch = dir.y.clamp(-0.99, 0.99).asin();
        self.player.vel_y = 0.0;
        self.player.glide_vel = Vec3::ZERO;
        self.player.grounded = false;
        self.player.glide_mode = false;
        self.frozen_cull_vp = None;

        if let Some(state) = self.render.as_mut() {
            if let Err(e) = state.pipeline.replace_world_buffers(
                &state.ctx,
                bytemuck::cast_slice(&built.vertices),
                bytemuck::cast_slice(&built.indices),
                built.chunks,
            ) {
                eprintln!("[Mirugeng] GPU yeni seed sifirlama hatasi: {e}");
            }
            if self.trees_enabled {
                let (tree_lists, tree_count) =
                    crate::island_trees::generate_island_trees(new_seed, safe_feet);
                state
                    .pipeline
                    .update_static_flora_instances(DVec3::ZERO, &tree_lists);
                *self.flora_lists = tree_lists;
                self.static_flora_colliders
                    .rebuild(self.flora_lists.as_slice());
                println!("[Mirugeng] Yeni 2 km Ada ormani: {} agac.", tree_count);
            }
        }
        self.menu_dirty = true;
        println!(
            "[Mirugeng] Yeni 2 km Ada hazir (SEED: {}, {:.0} ms).",
            new_seed,
            t0.elapsed().as_secs_f32() * 1000.0
        );
    }

    /// Yeni ada üretildiğinde (`R`) önceki dünyaya ait fizik gövdelerini, kuyrukları ve inşa geçmişini sıfırlar.
    pub(crate) fn reset_world_state(&mut self, new_seed: u64) {
        self.covered_parents = std::sync::Arc::new(std::collections::HashSet::new());
        self.debris = crate::physics::DebrisSystem::new(new_seed);
        self.pending_coarse_lod0.clear();
        self.pending_coarse_tasks.clear();
        self.pending_cluster_extracts.clear();
        self.pending_gpu_chunk_uploads.clear();
        self.static_flora_colliders = crate::flora_physics::StaticFloraColliders::new();
        self.coarse_remesh_timer = 0.0;
        self.gi_nearby_trees.clear();
        self.gi_trees_eye = None;
        self.gi_trees_count = 0;
        self.rt_pending_dirty = true;
        self.build.undo_stack.clear();
        self.build.redo_stack.clear();
        self.build.drag_extra_y = 0;
        self.build.paint_held = false;
        self.mining.held = false;
        self.mining.timer = 0.0;
        self.mining.target_center = None;
        self.tree_chop = None;
        self.log_chop = None;
        self.vitals.reset(self.sun_angle);
        self.toasts.clear();
        self.placed_torches.clear();
        self.minimap.invalidate();
        self.pending_voxel_damages.clear();
        self.standing_tree_bodies.clear();
        if self.game_mode == crate::chat::GameMode::Survival {
            self.inventory.clear();
            self.inventory.cursor_stack = None;
            self.inventory.active_slot = 0;
        }
        self.build.last_paint_pos = None;
        self.build.drag_start = None;
        self.build.drag_start_normal = None;
        self.build.last_placed_box = None;
        self.build.locked_preview = None;
        self.build.blueprint = None;
        self.build.blueprint_active = false;
    }

    /// Nişangahın baktığı araziyi ve statik flora örneklerini (ağaç, kaya/kütük, bitki) 18 m menzilde tarar.
    /// Flora dünya katı yüzeyinden daha yakınsa onun fiziksel küme hedefi döndürülür.
    pub(crate) fn raycast_break_target(
        &self,
    ) -> Option<(DVec3, Vec3, Option<(crate::flora_physics::FloraHitKind, usize)>)> {
        let reach = if self.tool_mode == crate::build_mode::ToolMode::Build {
            18.0
        } else {
            crate::PLAYER_HIT_REACH_M
        };
        self.raycast_break_target_with_reach(reach)
    }

    pub(crate) fn raycast_break_target_with_reach(
        &self,
        max_dist: f64,
    ) -> Option<(DVec3, Vec3, Option<(crate::flora_physics::FloraHitKind, usize)>)> {
        let eye = self.player.eye_position_f64();
        let (cy, sy) = (self.player.yaw.cos() as f64, self.player.yaw.sin() as f64);
        let (cp, sp) = (self.player.pitch.cos() as f64, self.player.pitch.sin() as f64);
        let fwd = DVec3::new(cy * cp, sp, sy * cp).normalize_or_zero();

        let world_hit = self.world.raycast_solid_f64(eye, fwd, max_dist);
        let world_t = world_hit
            .as_ref()
            .map(|(p, _)| (*p - eye).length())
            .unwrap_or(max_dist + 1.0);

        if let Some(fh) = crate::flora_physics::raycast_flora(
            &self.flora_lists[..],
            eye,
            fwd,
            max_dist,
        ) {
            // Fiziksel gövdeye dönüşmüş (kökünden kesilmiş/oyulmuş) ağacın eski statik silindiri
            // ışını gölgelemesin: vuruşlar gerçek dinamik gövde yüzeyine gitmeli.
            let converted_standing_tree = match fh.kind {
                crate::flora_physics::FloraHitKind::Tree(variant) => {
                    let slot = mirugeng_render::flora::SPECIES_TREE_BASE
                        + variant * mirugeng_render::flora::TREE_LOD_COUNT;
                    self.flora_lists
                        .get(slot)
                        .and_then(|list| list.get(fh.inst_idx))
                        .copied()
                        .is_some_and(|inst| {
                            let tp = Vec3::new(inst.pos_scale[0], inst.pos_scale[1], inst.pos_scale[2]);
                            self.standing_tree_bodies.values().any(|info| {
                                info.variant == variant
                                    && (info.tree_pos - tp).length_squared() < 0.04
                            })
                        })
                }
                _ => false,
            };
            let enabled = match fh.kind {
                crate::flora_physics::FloraHitKind::Tree(_) => self.trees_enabled,
                crate::flora_physics::FloraHitKind::Prop(_) => self.props_enabled,
                crate::flora_physics::FloraHitKind::Plant(_) => self.plants_enabled,
            };
            if !converted_standing_tree && enabled && fh.t <= world_t + 0.02 {
                return Some((fh.pos, fh.normal, Some((fh.kind, fh.inst_idx))));
            }
        }
        world_hit.map(|(hp, hn)| (hp, hn, None))
    }

    /// Statik flora örneğini (ağaç, kaya/taş/kütük, bitki) dünyadan söküp fiziksel `DetachedCluster` haline getirir.
    /// Dikili ağacın statik atlas örneklerini (3 LOD) sahneden kaldırır.
    pub(crate) fn remove_static_tree_instances(&mut self, variant: usize, pos_scale: [f32; 4]) {
        let base_slot = mirugeng_render::flora::SPECIES_TREE_BASE
            + variant * mirugeng_render::flora::TREE_LOD_COUNT;
        let mut removed_slots = Vec::with_capacity(mirugeng_render::flora::TREE_LOD_COUNT);
        for lod in 0..mirugeng_render::flora::TREE_LOD_COUNT {
            let sp = base_slot + lod;
            if let Some(list) = self.flora_lists.get_mut(sp) {
                if let Some(pos) = list.iter().position(|inst| inst.pos_scale == pos_scale) {
                    list.remove(pos);
                    removed_slots.push(sp);
                }
            }
        }
        if removed_slots.is_empty() {
            return;
        }
        self.static_flora_colliders.remove_at(pos_scale);
        if let Some(state) = self.render.as_mut() {
            let mut all_removed = true;
            for sp in removed_slots {
                if !state
                    .pipeline
                    .remove_static_flora_instance(sp, pos_scale)
                {
                    all_removed = false;
                }
            }
            if !all_removed {
                state
                    .pipeline
                    .update_static_flora_instances(DVec3::ZERO, &self.flora_lists);
            }
        }
    }

    pub(crate) fn extract_flora_as_cluster(
        &mut self,
        kind: crate::flora_physics::FloraHitKind,
        idx: usize,
        remove_static: bool,
        trunk_only: bool,
    ) -> Option<(
        mirugeng_voxel::editable_world::DetachedCluster,
        crate::audio::SoundId,
        Option<mirugeng_voxel::editable_world::DetachedCluster>,
    )> {
        use crate::flora_physics::{build_plant_cluster, build_prop_cluster, FloraHitKind};
        let mut stump_cluster: Option<mirugeng_voxel::editable_world::DetachedCluster> = None;
        let (cl, sfx, removed_slots, removed_pos_scale) = match kind {
            FloraHitKind::Tree(vi) => {
                let tree_base = mirugeng_render::flora::SPECIES_TREE_BASE;
                let lod_count = mirugeng_render::flora::TREE_LOD_COUNT;
                let base_slot = tree_base + vi * lod_count;
                let inst = self.flora_lists.get(base_slot).and_then(|l| l.get(idx)).copied()?;
                let pos = Vec3::new(inst.pos_scale[0], inst.pos_scale[1], inst.pos_scale[2]);
                let sc = inst.pos_scale[3];
                let yaw = inst.rot_color[0];
                // Önce voxelle; başarısız olursa CPU listesi/GPU/collider'a dokunma (atomik).
                let cl = if trunk_only {
                    // Doğal tabandaki 8 voksel (0.5 m) kök kütüğü olarak ayrılır; üst gövde devrilir.
                    let (stump, upper) = crate::space_trees::voxelize_tree_trunk_with_stump(
                        vi, pos, sc, yaw, 8,
                    )?;
                    stump_cluster = stump;
                    upper
                } else {
                    crate::space_trees::voxelize_tree_cluster(vi, pos, sc, yaw)?
                };
                let mut slots = Vec::with_capacity(lod_count);
                if remove_static {
                    for lod in 0..lod_count {
                        let sp = base_slot + lod;
                        if let Some(list) = self.flora_lists.get_mut(sp) {
                            if let Some(pos_idx) = list.iter().position(|x| {
                                x.pos_scale[0] == inst.pos_scale[0]
                                    && x.pos_scale[1] == inst.pos_scale[1]
                                    && x.pos_scale[2] == inst.pos_scale[2]
                            }) {
                                list.swap_remove(pos_idx);
                                slots.push(sp);
                            }
                        }
                    }
                }
                (cl, crate::audio::SoundId::HitWood, slots, inst.pos_scale)
            }
            FloraHitKind::Prop(sp) => {
                let inst = self.flora_lists.get(sp).and_then(|l| l.get(idx)).copied()?;
                if remove_static {
                    if let Some(list) = self.flora_lists.get_mut(sp) {
                        if idx < list.len() {
                            list.swap_remove(idx);
                        }
                    }
                }
                let pos = Vec3::new(inst.pos_scale[0], inst.pos_scale[1], inst.pos_scale[2]);
                let sc = inst.pos_scale[3];
                let yaw = inst.rot_color[0];
                let cl = build_prop_cluster(sp, pos, sc, yaw)?;
                let sfx = if sp >= mirugeng_render::flora::SPECIES_PROP_LOG_BASE {
                    crate::audio::SoundId::HitWood
                } else if (mirugeng_render::flora::SPECIES_PROP_ROCK_BASE
                    ..mirugeng_render::flora::SPECIES_PROP_MUSHROOM_BASE)
                    .contains(&sp)
                {
                    crate::audio::SoundId::HitStone
                } else {
                    crate::audio::SoundId::HitDirt
                };
                (cl, sfx, vec![sp], inst.pos_scale)
            }
            FloraHitKind::Plant(sp) => {
                let inst = self.flora_lists.get(sp).and_then(|l| l.get(idx)).copied()?;
                if remove_static {
                    if let Some(list) = self.flora_lists.get_mut(sp) {
                        if idx < list.len() {
                            list.swap_remove(idx);
                        }
                    }
                }
                let pos = Vec3::new(inst.pos_scale[0], inst.pos_scale[1], inst.pos_scale[2]);
                let cl = build_plant_cluster(sp, pos, inst.pos_scale[3])?;
                (cl, crate::audio::SoundId::HitDirt, vec![sp], inst.pos_scale)
            }
        };
        if remove_static {
            self.static_flora_colliders.remove_at(removed_pos_scale);
        }
        if remove_static && !removed_slots.is_empty() {
            if let Some(state) = self.render.as_mut() {
            let mut all_removed = !removed_slots.is_empty();
            for sp in removed_slots {
                if !state
                    .pipeline
                    .remove_static_flora_instance(sp, removed_pos_scale)
                {
                    all_removed = false;
                }
            }
            if !all_removed {
                state
                    .pipeline
                    .update_static_flora_instances(DVec3::ZERO, &self.flora_lists);
            }
            }
        }
        Some((cl, sfx, stump_cluster))
    }

    #[inline]
    pub(crate) fn active_hotbar_item_idx(&self) -> Option<usize> {
        self.inventory.active_stack().map(|s| s.item)
    }

    /// Kırma temas noktasından (`hit_pos`, `hit_normal`) oyulacak/vurgulanacak kutu/küre merkezini hesaplar.
    pub(crate) fn compute_mining_center(
        hit_pos: DVec3,
        hit_normal: Vec3,
        sz: f32,
        is_tree: bool,
    ) -> DVec3 {
        if is_tree {
            return hit_pos;
        }
        let inset = if sz <= mirugeng_voxel::MICRO_VOXEL_M * 1.1 {
            mirugeng_voxel::MICRO_VOXEL_M as f64 * 0.45
        } else {
            sz as f64 * 0.25
        };
        hit_pos - hit_normal.as_dvec3() * inset
    }

    /// Mevcut nişangâhın menzil içinde vurduğu arazi veya düşmüş blok temasını döndürür.
    fn current_mining_aim_hit(&self) -> Option<(DVec3, Vec3, bool)> {
        let eye = self.player.eye_position_f64();
        let (fwd, _, _) = self.player.basis();
        let fwd_d = fwd.as_dvec3();
        let max_dist = crate::PLAYER_HIT_REACH_M;
        let world_hit = self.raycast_break_target_with_reach(max_dist);
        let world_t = world_hit
            .as_ref()
            .map(|(p, _, _)| (*p - eye).length())
            .unwrap_or(max_dist + 1.0);
        if let Some((_, bp, bn, bt)) = self.debris.raycast_resting_body(eye, fwd_d, max_dist) {
            if bt < world_t {
                return Some((bp, bn, false));
            }
        }
        world_hit.map(|(wp, wn, fh)| (wp, wn, fh.is_some()))
    }

    fn lock_mining_target_from_hit(&mut self, hit_pos: DVec3, hit_normal: Vec3, is_tree: bool) {
        let sz = self.mining_carve_size_m();
        self.mining.target_center =
            Some(Self::compute_mining_center(hit_pos, hit_normal, sz, is_tree));
        self.mining.target_half_m = sz * 0.5;
        self.mining.target_sphere = self.carve_sphere_mode;
    }

    /// Sol tuş basılı tutularak kazma başlar:
    /// - Creative modda anında ilk parçayı kırar.
    /// - Survival modda tek tıkla gecikmeli kırma yapmaz; basılı tutulan süre seçili alana (`size_m`)
    ///   ve malzeme sertliğine göre dolduğunda kırar (ağaç/kütük kesimi basılı tutarak anında başlar).
    pub(crate) fn begin_hold_mining(&mut self) {
        if self.debris.has_held_body() || !self.cursor_locked {
            return;
        }
        self.mining.held = true;
        self.mining.timer = 0.0;
        self.mining.hit_fx_timer = 0.0;
        self.mining.target_center = None;
        self.log_chop = None;
        self.mining.last_mat = self.aim_material_hint();
        let size_m = self.mining_carve_size_m();
        if self.game_mode == crate::chat::GameMode::Creative {
            self.mining.interval = crate::mining::effective_hardness_interval(
                self.mining.last_mat,
                self.active_hotbar_item_idx(),
            );
            self.perform_mining_chip();
            self.mining.timer = 0.0;
        } else {
            self.mining.interval = crate::mining::break_duration_s(
                self.mining.last_mat,
                size_m,
                self.active_hotbar_item_idx(),
            );
            // Dikili ağaç veya yerdeki kütüğe bakıyorsa kesim akışını hemen başlat;
            // normal arazi/blokta hedef alanı kilitle ve hafif temas geri bildirimi ver, basılı tutunca kır!
            if !self.try_begin_tree_or_log_chop() {
                if let Some((hp, hn, is_tree)) = self.current_mining_aim_hit() {
                    if !is_tree {
                        self.lock_mining_target_from_hit(hp, hn, false);
                    }
                }
                self.emit_aim_hit_feedback();
            }
        }
    }

    pub(crate) fn stop_hold_mining(&mut self) {
        self.mining.held = false;
        self.mining.timer = 0.0;
        self.mining.hit_fx_timer = 0.0;
        self.mining.target_center = None;
        self.log_chop = None;
        // `tree_chop` bilerek korunur: sol tık bırakılınca yarım kalan ağaç yavaşça iyileşir.
    }

    /// Nişangâhın baktığı arazi/blok noktasında kendi gerçek malzemesiyle hafif vuruş geri bildirimi verir.
    fn emit_aim_hit_feedback(&mut self) {
        let eye = self.player.eye_position_f64();
        let (fwd, _, _) = self.player.basis();
        let fwd_d = fwd.as_dvec3();
        let forward_xz = Vec3::new(fwd.x, 0.0, fwd.z).normalize_or_zero();
        let max_dist = crate::PLAYER_HIT_REACH_M;
        let world_hit = self.raycast_break_target_with_reach(max_dist);
        let world_t = world_hit
            .as_ref()
            .map(|(p, _, _)| (*p - eye).length())
            .unwrap_or(max_dist + 1.0);
        if let Some((body_id, body_hit_pos, _, body_t)) =
            self.debris.raycast_resting_body(eye, fwd_d, max_dist)
        {
            if body_t < world_t {
                let mat = self.debris.body_dominant_material(body_id);
                if mat != mirugeng_voxel::material::AIR {
                    self.emit_damage_crack(body_hit_pos.as_vec3(), mat, forward_xz);
                }
                return;
            }
        }
        if let Some((hit_pos, hit_normal, None)) = world_hit {
            let probe = hit_pos - hit_normal.as_dvec3() * (mirugeng_voxel::MICRO_VOXEL_M as f64 * 0.5);
            let mat = self.world.sample_contact_material_f64(probe.x, probe.y, probe.z);
            if mat != mirugeng_voxel::material::AIR && mat != mirugeng_voxel::material::WATER {
                self.emit_damage_crack(hit_pos.as_vec3(), mat, forward_xz);
            }
        }
    }

    /// Survival ilk sol tıkta hedef dikili ağaç veya yerdeki kütükse kesimi başlatır (`true` döner).
    fn try_begin_tree_or_log_chop(&mut self) -> bool {
        let eye = self.player.eye_position_f64();
        let (fwd, _, _) = self.player.basis();
        let fwd_d = fwd.as_dvec3();
        let max_dist = crate::PLAYER_HIT_REACH_M;
        let world_hit = self.raycast_break_target_with_reach(max_dist);
        let world_t = world_hit
            .as_ref()
            .map(|(p, _, _)| (*p - eye).length())
            .unwrap_or(max_dist + 1.0);
        if let Some((body_id, _, _, body_t)) =
            self.debris.raycast_resting_body(eye, fwd_d, max_dist)
        {
            if body_t < world_t && self.debris.break_drop_items(body_id) > 0 {
                return self.perform_mining_chip();
            }
        }
        if let Some((_, _, Some((crate::flora_physics::FloraHitKind::Tree(_), _)))) = world_hit {
            return self.perform_mining_chip();
        }
        false
    }

    fn tree_chop_still_exists(&self) -> bool {
        let Some(chop) = self.tree_chop else {
            return false;
        };
        self.flora_lists
            .get(chop.slot)
            .is_some_and(|list| {
                list.iter().any(|inst| {
                    let dx = inst.pos_scale[0] - chop.tree_pos.x;
                    let dy = inst.pos_scale[1] - chop.tree_pos.y;
                    let dz = inst.pos_scale[2] - chop.tree_pos.z;
                    dx * dx + dy * dy + dz * dz < 0.04
                })
            })
    }

    /// Sol tık bırakıldığında yarım kalan ağaç kesimini yavaşça geri sarar.
    fn heal_tree_chop(&mut self, dt: f32) {
        let Some(chop) = self.tree_chop.as_mut() else {
            return;
        };
        let heal_rate = crate::mining::TREE_CHOP_TIME_S / crate::mining::TREE_HEAL_TIME_S;
        chop.progress = (chop.progress - dt * heal_rate).max(0.0);
        let beat_s = crate::mining::TREE_CHOP_TIME_S / crate::mining::TREE_CHOP_STEPS as f32;
        let target_beat = (((chop.progress / beat_s).floor() as u8) + 1)
            .min(crate::mining::TREE_CHOP_STEPS);
        chop.beats_done = chop.beats_done.min(target_beat);
        if chop.progress <= 0.0001 {
            self.tree_chop = None;
        }
    }

    /// Sol tuş basılı kaldıkça malzeme sertliğine göre sırayla küçük voxel parçaları koparır.
    pub(crate) fn update_hold_mining(&mut self, dt: f32) {
        // Ağaç iyileşmesi el boşta olsa bile devam eder.
        if self.tree_chop.is_some() {
            if !self.tree_chop_still_exists() {
                self.tree_chop = None;
            } else if !self.mining.held {
                self.heal_tree_chop(dt);
            }
        }
        if !self.mining.held {
            return;
        }
        if !self.cursor_locked
            || self.menu_open
            || self.inventory.open
            || self.tool_mode != crate::build_mode::ToolMode::DestroyPhysics
            || self.debris.has_held_body()
        {
            self.stop_hold_mining();
            return;
        }
        // Dikili ağaç kesimi: aktif balta varsa 3.0x hızla %10'luk vuruşlarla ilerler.
        if self.tree_chop.is_some() {
            if self.tree_chop_target_valid() {
                let wood_mul = crate::mining::tool_speed_multiplier(
                    self.active_hotbar_item_idx(),
                    mirugeng_voxel::material::WOOD,
                );
                let mut beat_ev: Option<(crate::damage::TreeChopState, u8)> = None;
                let mut fall_state: Option<crate::damage::TreeChopState> = None;
                if let Some(chop) = self.tree_chop.as_mut() {
                    chop.progress += dt * wood_mul;
                    let beat_s = crate::mining::TREE_CHOP_TIME_S
                        / crate::mining::TREE_CHOP_STEPS as f32;
                    let target_beat = (((chop.progress / beat_s).floor() as u8) + 1)
                        .min(crate::mining::TREE_CHOP_STEPS);
                    if target_beat > chop.beats_done {
                        chop.beats_done = target_beat;
                        beat_ev = Some((*chop, target_beat));
                    }
                    if chop.progress >= crate::mining::TREE_CHOP_TIME_S {
                        fall_state = Some(*chop);
                    }
                }
                if let Some((state, beat)) = beat_ev {
                    self.trigger_tree_chop_beat(&state, beat);
                }
                if let Some(state) = fall_state {
                    self.tree_chop = None;
                    let _ = self.fell_tree_now(state);
                    self.mining.held = false;
                    self.mining.timer = 0.0;
                    return;
                }
                return;
            } else {
                // Başka yere nişan alındı: eski ağaç iyileşmeye başlar, normal kazma devam eder.
                self.heal_tree_chop(dt);
            }
        }
        // Yere düşen kütük parçalarında MC tarzı kırma: her parça ayrı süreyle kırılır.
        if self.log_chop.is_some() {
            if !self.log_chop_target_valid() {
                self.log_chop = None;
            } else {
                let wood_mul = crate::mining::tool_speed_multiplier(
                    self.active_hotbar_item_idx(),
                    mirugeng_voxel::material::WOOD,
                );
                let mut beat_ev: Option<(crate::damage::LogChopState, u8)> = None;
                let mut break_state: Option<crate::damage::LogChopState> = None;
                if let Some(chop) = self.log_chop.as_mut() {
                    chop.progress += dt * wood_mul;
                    let beat_s = crate::mining::LOG_CHOP_TIME_S
                        / crate::mining::LOG_CHOP_STEPS as f32;
                    let target_beat = (((chop.progress / beat_s).floor() as u8) + 1)
                        .min(crate::mining::LOG_CHOP_STEPS);
                    if target_beat > chop.beats_done {
                        chop.beats_done = target_beat;
                        beat_ev = Some((*chop, target_beat));
                    }
                    if chop.progress >= crate::mining::LOG_CHOP_TIME_S {
                        break_state = Some(*chop);
                    }
                }
                if let Some((state, beat)) = beat_ev {
                    self.trigger_log_chop_beat(&state, beat);
                }
                if let Some(state) = break_state {
                    self.log_chop = None;
                    self.break_log_piece(state);
                    self.mining.held = false;
                    self.mining.timer = 0.0;
                    return;
                }
                return;
            }
        }
        let cur_mat = self.aim_material_hint();
        let size_m = self.mining_carve_size_m();
        if self.game_mode == crate::chat::GameMode::Survival {
            let Some((hit_pos, hit_normal, is_tree)) = self.current_mining_aim_hit() else {
                // Nişangâh havaya veya menzil dışına çıktı: mevcut kırma ilerlemesini iptal et.
                self.mining.timer = 0.0;
                self.mining.hit_fx_timer = 0.0;
                self.mining.target_center = None;
                return;
            };
            if is_tree {
                self.mining.timer = 0.0;
                self.mining.target_center = None;
                let _ = self.try_begin_tree_or_log_chop();
                return;
            }
            let size_changed = (self.mining.target_half_m - size_m * 0.5).abs() > 0.005
                || self.mining.target_sphere != self.carve_sphere_mode;
            if self.mining.target_center.is_none() {
                self.lock_mining_target_from_hit(hit_pos, hit_normal, false);
                self.mining.timer = 0.0;
                self.mining.hit_fx_timer = 0.0;
            } else if size_changed || !self.mining.is_point_inside_target(hit_pos) {
                // Nişangâh kilitli kırılma sınırının (outline) dışına çıktıysa iptal edip yeni hedefi kilitle.
                self.mining.timer = 0.0;
                self.mining.hit_fx_timer = 0.0;
                self.lock_mining_target_from_hit(hit_pos, hit_normal, false);
            }
        }
        self.mining.interval = if self.game_mode == crate::chat::GameMode::Creative {
            crate::mining::effective_hardness_interval(cur_mat, self.active_hotbar_item_idx())
        } else {
            crate::mining::break_duration_s(cur_mat, size_m, self.active_hotbar_item_idx())
        };
        self.mining.timer += dt;
        self.mining.hit_fx_timer += dt;
        if self.mining.timer >= self.mining.interval {
            self.mining.timer = 0.0;
            self.mining.hit_fx_timer = 0.0;
            self.mining.target_center = None;
            self.perform_mining_chip();
        } else if self.game_mode == crate::chat::GameMode::Survival
            && self.mining.hit_fx_timer >= 0.22
        {
            self.mining.hit_fx_timer = 0.0;
            self.emit_aim_hit_feedback();
        }
    }

    fn log_chop_target_valid(&self) -> bool {
        let Some(chop) = self.log_chop else {
            return false;
        };
        let eye = self.player.eye_position_f64();
        let (cy, sy) = (self.player.yaw.cos() as f64, self.player.yaw.sin() as f64);
        let (cp, sp) = (self.player.pitch.cos() as f64, self.player.pitch.sin() as f64);
        let fwd = DVec3::new(cy * cp, sp, sy * cp).normalize_or_zero();
        let Some((body_id, _, _, _)) =
            self.debris.raycast_resting_body(eye, fwd, crate::PLAYER_HIT_REACH_M)
        else {
            return false;
        };
        body_id == chop.body_id && self.debris.break_drop_items(body_id) > 0
    }

    fn break_log_piece(&mut self, state: crate::damage::LogChopState) {
        let drop_items = self.debris.break_drop_items(state.body_id);
        if drop_items == 0 {
            return;
        }
        let evict_keys = self.debris.remove_body_by_id(state.body_id);
        if let Some(render) = self.render.as_mut() {
            if !evict_keys.is_empty() {
                render.pipeline.evict_chunks(&render.ctx, &evict_keys);
            }
        }
        self.debris.spawn_mining_burst(
            state.hit_point,
            mirugeng_voxel::material::WOOD,
            18,
            Vec3::ZERO,
        );
        let item_idx =
            crate::inventory::item_for_material(mirugeng_voxel::material::WOOD).unwrap_or(2);
        for _ in 0..drop_items {
            self.debris.spawn_item_drop(
                state.hit_point,
                mirugeng_voxel::material::WOOD,
                item_idx,
                1,
            );
        }
        if drop_items >= 2 {
            self.debris.spawn_item_drop(
                state.hit_point,
                mirugeng_voxel::material::RED_FLOWER,
                crate::catalog::ITEM_BERRY,
                1,
            );
        }
        self.audio.play(crate::audio::SoundId::BlockBreak);
        self.menu_dirty = true;
    }

    /// Kesim sırasında nişangâhın hâlâ aynı ağaca (gövdesine/tacına) baktığını doğrular.
    fn tree_chop_target_valid(&self) -> bool {
        let Some(chop) = self.tree_chop else {
            return false;
        };
        let eye = self.player.eye_position_f64();
        let (cy, sy) = (self.player.yaw.cos() as f64, self.player.yaw.sin() as f64);
        let (cp, sp) = (self.player.pitch.cos() as f64, self.player.pitch.sin() as f64);
        let fwd = DVec3::new(cy * cp, sp, sy * cp).normalize_or_zero();
        let Some((_, _, Some((crate::flora_physics::FloraHitKind::Tree(variant), idx)))) =
            self.raycast_break_target_with_reach(crate::PLAYER_HIT_REACH_M)
        else {
            return false;
        };
        if variant != chop.variant {
            return false;
        }
        let slot = mirugeng_render::flora::SPECIES_TREE_BASE
            + variant * mirugeng_render::flora::TREE_LOD_COUNT;
        let Some(inst) = self.flora_lists.get(slot).and_then(|l| l.get(idx)).copied() else {
            return false;
        };
        let dx = inst.pos_scale[0] - chop.tree_pos.x;
        let dy = inst.pos_scale[1] - chop.tree_pos.y;
        let dz = inst.pos_scale[2] - chop.tree_pos.z;
        let d2 = dx * dx + dy * dy + dz * dz;
        if d2 >= 0.04 {
            return false;
        }
        // İlk nişan gövdedeydi; aynı ağacın tacına küçük kayma affedilir (yapışkan hedef).
        let _ = (eye, fwd);
        true
    }

    /// Nişan alınan yüzeyin/kütlenin kaba malzeme türünü döndürür (ilk parça boyutu ve aralığı için).
    fn aim_material_hint(&self) -> u8 {
        let eye = self.player.eye_position_f64();
        let (fwd, _, _) = self.player.basis();
        let fwd_d = fwd.as_dvec3();
        let world_hit = self.raycast_break_target_with_reach(crate::PLAYER_HIT_REACH_M);
        let world_t = world_hit
            .as_ref()
            .map(|(p, _, _)| (*p - eye).length())
            .unwrap_or(99.0);
        if let Some((_, _, Some((kind, _)))) = &world_hit {
            return match kind {
                crate::flora_physics::FloraHitKind::Tree(_) => mirugeng_voxel::material::WOOD,
                crate::flora_physics::FloraHitKind::Prop(_) => mirugeng_voxel::material::STONE,
                crate::flora_physics::FloraHitKind::Plant(_) => mirugeng_voxel::material::LEAVES,
            };
        }
        if let Some((_, _, mat, _, bt)) = self.debris.inspect_body_ray(eye, fwd_d, crate::PLAYER_HIT_REACH_M) {
            if bt <= world_t + 0.05 && mat != mirugeng_voxel::material::AIR {
                return mat;
            }
        }
        if let Some((p, n, _)) = world_hit {
            let probe = p - n.as_dvec3() * (mirugeng_voxel::MICRO_VOXEL_M as f64 * 0.5);
            let m = self.world.sample_contact_material_f64(probe.x, probe.y, probe.z);
            if m != mirugeng_voxel::material::AIR && m != mirugeng_voxel::material::WATER {
                return m;
            }
        }
        mirugeng_voxel::material::DIRT
    }

    /// Tek parça kazma tıkı: hedefteki voxel parçalarına hasar verir; parçalar kısa süre sonra
    /// kırılıp yok olur. Dik ağaç gövdesi vurulunca sabit kalır, kökten koparsa fiziksel devrilir.
    fn perform_mining_chip(&mut self) -> bool {
        let eye = self.player.eye_position_f64();
        let (cy, sy) = (self.player.yaw.cos() as f64, self.player.yaw.sin() as f64);
        let (cp, sp) = (self.player.pitch.cos() as f64, self.player.pitch.sin() as f64);
        let fwd = DVec3::new(cy * cp, sp, sy * cp).normalize_or_zero();
        let forward_xz = Vec3::new(fwd.x as f32, 0.0, fwd.z as f32).normalize_or_zero();
        let max_dist = crate::PLAYER_HIT_REACH_M;
        // Aynı ağaçta ilerleme korunur; farklı hedefte eski ağaç iyileşmeye bırakılır.
        let prev_tree_chop = self.tree_chop;
        let prev_log_chop = self.log_chop.take();

        let world_hit = self.raycast_break_target_with_reach(max_dist);
        let world_t = world_hit
            .as_ref()
            .map(|(p, _, _)| (*p - eye).length())
            .unwrap_or(max_dist + 1.0);
        let body_size_m = self.mining_carve_size_m();

        if let Some((body_id, body_hit_pos, body_normal, body_t)) =
            self.debris.raycast_resting_body(eye, fwd, max_dist)
        {
            if body_t < world_t {
                // Kesilip parçalara ayrılmış kütük gövdeleri MC tarzı süreli vuruşla kırılır;
                // kırılınca eşyalar yere düşer. Eski voxel oyma akışına girmez.
                let break_drop = self.debris.break_drop_items(body_id);
                if break_drop > 0 {
                    let hit_point = body_hit_pos.as_vec3();
                    let (mut state, is_new) = match prev_log_chop {
                        Some(mut s) if s.body_id == body_id => {
                            s.hit_point = hit_point;
                            (s, false)
                        }
                        _ => (
                            crate::damage::LogChopState {
                                body_id,
                                hit_point,
                                progress: 0.0,
                                beats_done: 0,
                            },
                            true,
                        ),
                    };
                    if is_new || state.beats_done == 0 {
                        state.progress = 0.0;
                        state.beats_done = 1;
                        self.log_chop = Some(state);
                        self.trigger_log_chop_beat(&state, 1);
                    } else {
                        self.log_chop = Some(state);
                    }
                    let mat = mirugeng_voxel::material::WOOD;
                    self.mining.last_mat = mat;
                    self.mining.interval = crate::mining::effective_hardness_interval(
                        mat,
                        self.active_hotbar_item_idx(),
                    );
                    self.mining.chip_count = self.mining.chip_count.wrapping_add(1);
                    return true;
                }
                if self.debris.is_felled_tree(body_id) {
                    return false;
                }
                let inset = if body_size_m <= mirugeng_voxel::MICRO_VOXEL_M * 1.1 {
                    mirugeng_voxel::MICRO_VOXEL_M as f64 * 0.45
                } else {
                    body_size_m as f64 * 0.25
                };
                let center = body_hit_pos - body_normal.as_dvec3() * inset;
                let mat = {
                    let m = self.debris.body_dominant_material(body_id);
                    if m != mirugeng_voxel::material::AIR {
                        m
                    } else {
                        self.mining.last_mat
                    }
                };
                let standing = self.standing_tree_bodies.contains_key(&body_id);
                self.break_body_now(
                    body_id,
                    center.as_vec3(),
                    body_size_m,
                    self.carve_sphere_mode,
                    standing,
                    forward_xz,
                );
                self.mining.last_mat = mat;
                self.mining.chip_count = self.mining.chip_count.wrapping_add(1);
                return true;
            }
        }

        let Some((hit_pos, hit_normal, flora_hit)) = world_hit else {
            return false;
        };

        if let Some((kind, idx)) = flora_hit {
            if let crate::flora_physics::FloraHitKind::Tree(variant) = kind {
                let slot = mirugeng_render::flora::SPECIES_TREE_BASE
                    + variant * mirugeng_render::flora::TREE_LOD_COUNT;
                let Some(inst) = self.flora_lists.get(slot).and_then(|l| l.get(idx)).copied()
                else {
                    return false;
                };
                let tree_pos = Vec3::new(inst.pos_scale[0], inst.pos_scale[1], inst.pos_scale[2]);
                // Yalnızca gövdeye nişan alınınca kesim başlar; taç/yaprak hedef değildir.
                let crown_start =
                    crate::space_trees::tree_crown_start_y(variant, inst.pos_scale[3]);
                if hit_pos.y - tree_pos.y as f64 > crown_start as f64 {
                    return false;
                }
                let key = crate::damage::tree_chop_key(variant, tree_pos);
                let mat = mirugeng_voxel::material::WOOD;
                let size_m = body_size_m;
                let inset = if size_m <= mirugeng_voxel::MICRO_VOXEL_M * 1.1 {
                    mirugeng_voxel::MICRO_VOXEL_M as f64 * 0.45
                } else {
                    size_m as f64 * 0.25
                };
                let hit_center = (hit_pos - hit_normal.as_dvec3() * inset).as_vec3();
                // Devrilme yönü ilk vuruşta oyuncudan ağaca giden yönün tersi olarak kilitlenir.
                let feet = self.player.feet_position_f32();
                let away = Vec3::new(tree_pos.x - feet.x, 0.0, tree_pos.z - feet.z);
                let fall_dir = if away.length_squared() > 0.04 {
                    away.normalize()
                } else if forward_xz.length_squared() > 0.01 {
                    forward_xz
                } else {
                    Vec3::X
                };
                let (mut state, is_new) = match prev_tree_chop {
                    Some(mut s) if s.key == key => {
                        s.slot = slot;
                        s.tree_pos = tree_pos;
                        s.hit_point = hit_center;
                        (s, false)
                    }
                    _ => (
                        crate::damage::TreeChopState {
                            key,
                            variant,
                            slot,
                            tree_pos,
                            fall_dir,
                            hit_point: hit_center,
                            progress: 0.0,
                            beats_done: 0,
                        },
                        true,
                    ),
                };
                if is_new || state.beats_done == 0 {
                    // İlk yumruk küçük bir ilerleme verir (hızlı tıklama spam'i ilerleme kazandırmaz).
                    let beat_s = crate::mining::TREE_CHOP_TIME_S
                        / crate::mining::TREE_CHOP_STEPS as f32;
                    state.progress = beat_s * 0.20;
                    state.beats_done = 1;
                    self.tree_chop = Some(state);
                    self.trigger_tree_chop_beat(&state, 1);
                } else {
                    self.tree_chop = Some(state);
                }
                self.mining.last_mat = mat;
                self.mining.interval = crate::mining::effective_hardness_interval(
                    mat,
                    self.active_hotbar_item_idx(),
                );
                self.mining.chip_count = self.mining.chip_count.wrapping_add(1);
                return true;
            }
            if let Some((cl, sfx, _)) = self.extract_flora_as_cluster(kind, idx, true, false) {
                let (cl_origin, sub_chunks, sub_meta) =
                    self.register_cluster_body(cl, false, 0.0);
                let Some(body_id) = self.debris.last_body_id() else {
                    return false;
                };
                // İlk vuruşta ağaç pat diye devrilmez: dik ve sabit bir fiziksel gövdeye dönüşür.
                self.debris.freeze_body_standing(body_id);
                let is_tree = matches!(kind, crate::flora_physics::FloraHitKind::Tree(_));
                let _base_y = if is_tree {
                    let low = self
                        .debris
                        .body_lowest_world_y(body_id)
                        .unwrap_or(cl_origin[1]);
                    low
                } else {
                    cl_origin[1]
                };
                self.upload_cluster_sub_chunks(cl_origin, &sub_chunks, &sub_meta);
                let size_m = body_size_m;
                let inset = if size_m <= mirugeng_voxel::MICRO_VOXEL_M * 1.1 {
                    mirugeng_voxel::MICRO_VOXEL_M as f64 * 0.45
                } else {
                    size_m as f64 * 0.25
                };
                let carve_center = hit_pos - hit_normal.as_dvec3() * inset;
                let mat = {
                    let m = self.debris.body_dominant_material(body_id);
                    if m != mirugeng_voxel::material::AIR {
                        m
                    } else {
                        self.mining.last_mat
                    }
                };
                self.break_body_now(
                    body_id,
                    carve_center.as_vec3(),
                    size_m,
                    self.carve_sphere_mode,
                    is_tree,
                    forward_xz,
                );
                self.mining.last_mat = mat;
                self.mining.chip_count = self.mining.chip_count.wrapping_add(1);
                self.audio.play(sfx);
                return true;
            }
            return false;
        }

        // Arazi: nişan alınan güncel malzemenin sertliğine göre küçük bir voxel parçası hasar alır.
        let probe = hit_pos - hit_normal.as_dvec3() * (mirugeng_voxel::MICRO_VOXEL_M as f64 * 0.5);
        let target_mat = self
            .world
            .sample_contact_material_f64(probe.x, probe.y, probe.z);
        let size_mat = if target_mat != mirugeng_voxel::material::AIR
            && target_mat != mirugeng_voxel::material::WATER
        {
            target_mat
        } else {
            self.mining.last_mat
        };
        let size_m = self.mining_carve_size_m();
        let inset = if size_m <= mirugeng_voxel::MICRO_VOXEL_M * 1.1 {
            mirugeng_voxel::MICRO_VOXEL_M as f64 * 0.45
        } else {
            size_m as f64 * 0.25
        };
        let center = hit_pos - hit_normal.as_dvec3() * inset;
        self.break_terrain_now(center, size_m, self.carve_sphere_mode, forward_xz);
        self.mining.last_mat = size_mat;
        self.mining.interval = crate::mining::effective_hardness_interval(
            size_mat,
            self.active_hotbar_item_idx(),
        );
        self.mining.chip_count = self.mining.chip_count.wrapping_add(1);
        true
    }

    pub(crate) fn material_hit_sfx(&self, mat: u8) -> crate::audio::SoundId {
        if mirugeng_voxel::material::is_wood(mat) {
            crate::audio::SoundId::HitWood
        } else if matches!(
            mat,
            mirugeng_voxel::material::STONE
                | mirugeng_voxel::material::MOSS_STONE
                | mirugeng_voxel::material::BASALT
                | mirugeng_voxel::material::RED_SANDSTONE
                | mirugeng_voxel::material::PACKED_ICE
                | mirugeng_voxel::material::CRYSTAL
                | mirugeng_voxel::material::PRISM
        ) {
            crate::audio::SoundId::HitStone
        } else {
            crate::audio::SoundId::HitDirt
        }
    }

    /// Sağ tık Gravity Gun:
    /// 1) Elde blok varsa bırakır.
    /// 2) Yere düşmüş/bırakılmış bir bloğa bakıyorsa o bloğu BÜTÜN halde tekrar alır.
    /// 3) Ağaç, taş/kaya/kütük veya bitkiye bakıyorsa fiziksel voksele çevirip bütün halde alır.
    /// 4) Aksi halde seçili küre/kutu boyutunu araziden koparıp önünde taşır!
    pub(crate) fn perform_gravity_grab_or_drop(&mut self) {
        if self.debris.release_held_body() {
            return;
        }
        let eye_f64 = self.player.eye_position_f64();
        let eye_f32 = eye_f64.as_vec3();
        let (forward, _, _) = self.player.basis();
        if self.debris.grab_resting_body(eye_f32, forward, 18.0) {
            self.audio.play(crate::audio::SoundId::HitStone);
            return;
        }
        let (hit_pos, hit_normal) = match self.raycast_break_target_with_reach(18.0) {
            Some((hp, _, Some((kind, idx)))) => {
                if self.game_mode == crate::chat::GameMode::Survival
                    && matches!(kind, crate::flora_physics::FloraHitKind::Tree(_))
                {
                    self.chat.push_line(
                        "DIKILI AGAC GRAVITY ILE SOKULMEZ - SOL TIKLA KES",
                        crate::chat::ChatLineKind::Info,
                    );
                    self.chat.show_timer = self.chat.show_timer.max(2.0);
                    return;
                }
                if let Some((cl, sfx, _)) = self.extract_flora_as_cluster(kind, idx, true, false) {
                    let hit_dist = (hp - eye_f64).length() as f32;
                    let desired = (cl.span_m * 0.75 + 2.4).clamp(2.4, 9.5);
                    let hold_dist = desired.min((hit_dist - cl.span_m * 0.45).max(1.5));
                    self.spawn_rigid_cluster_on_gpu(cl, true, hold_dist);
                    self.audio.play(sfx);
                    return;
                }
                let Some((hp, hn)) =
                    self.world
                        .raycast_solid_f64(eye_f64, forward.as_dvec3(), 18.0)
                else {
                    return;
                };
                (hp, hn)
            }
            Some((hp, hn, None)) => (hp, hn),
            None => return,
        };
        // Survival'da Gravity Gun nesneleri taşır; arazi parçası sökmez.
        if self.game_mode == crate::chat::GameMode::Survival {
            return;
        }
        let size_m = self.carve_size_m();
        let inset = if size_m <= mirugeng_voxel::MICRO_VOXEL_M * 1.1 {
            mirugeng_voxel::MICRO_VOXEL_M as f64 * 0.45
        } else {
            size_m as f64 * 0.35
        };
        let center = hit_pos - hit_normal.as_dvec3() * inset;
        let (res, pending_grab) =
            self.world
                .extract_cluster_async_f64(center, size_m, self.carve_sphere_mode);
        if res.carved_voxels == 0 {
            return;
        }
        self.apply_carve_result(res, center.as_vec3());
        if let Some(p) = pending_grab {
            let hit_dist = (hit_pos - eye_f64).length() as f32;
            let desired = (p.span_m * 1.15 + 2.2).clamp(2.4, 7.5);
            let hold_dist = desired.min((hit_dist - p.span_m * 0.55).max(1.5));
            let job_id = self.next_cluster_job_id;
            self.next_cluster_job_id = self.next_cluster_job_id.wrapping_add(1).max(1);
            let origin = p.origin;
            let voxels = p.voxels.clone();
            self.pending_cluster_extracts.insert(job_id, (p, hold_dist));
            self.world.enqueue_cluster_submesh(job_id, origin, voxels);
        }
    }

    /// Küme gövdesini fiziğe kaydeder ve taşma varsa eski gövdeleri GPU'dan siler; henüz GPU'ya yüklemez.
    pub(crate) fn register_cluster_body(
        &mut self,
        cl: mirugeng_voxel::editable_world::DetachedCluster,
        held: bool,
        hold_dist: f32,
    ) -> (
        [f32; 3],
        Vec<([f32; 3], f32, mirugeng_voxel::GreedyChunkMesh)>,
        Vec<((u8, i32, i32, i32), Vec3, f32)>,
    ) {
        let mut sub_meta = Vec::with_capacity(cl.sub_chunks.len());
        for &(off, sp, _) in &cl.sub_chunks {
            let k = self.debris.alloc_sub_key();
            sub_meta.push((k, Vec3::from_array(off), sp));
        }
        let overflow_evict = self.debris.register_falling_body(
            cl.origin,
            cl.size_m,
            sub_meta.clone(),
            cl.voxel_count,
            cl.dominant_material,
            cl.voxels,
            cl.sample_offsets,
            held,
            hold_dist,
        );
        if !overflow_evict.is_empty() {
            if let Some(state) = self.render.as_mut() {
                state.pipeline.evict_chunks(&state.ctx, &overflow_evict);
            }
        }
        (cl.origin, cl.sub_chunks, sub_meta)
    }

    /// Kayıtlı kümenin alt-chunk meshlerini GPU dinamik havuzuna yükler.
    pub(crate) fn upload_cluster_sub_chunks(
        &mut self,
        cl_origin: [f32; 3],
        sub_chunks: &[([f32; 3], f32, mirugeng_voxel::GreedyChunkMesh)],
        sub_meta: &[((u8, i32, i32, i32), Vec3, f32)],
    ) {
        let Some(state) = self.render.as_mut() else {
            return;
        };
        let mut uploads = Vec::with_capacity(sub_chunks.len());
        for ((off, _, mesh), &(key, _, _)) in sub_chunks.iter().zip(sub_meta) {
            if mesh.is_empty() {
                continue;
            }
            let origin = [
                cl_origin[0] + off[0],
                cl_origin[1] + off[1],
                cl_origin[2] + off[2],
            ];
            uploads.push(DynamicChunkUpload {
                key,
                origin,
                voxel_m: mirugeng_voxel::MICRO_VOXEL_M,
                aabb_min: [
                    origin[0] + mesh.local_aabb_min[0],
                    origin[1] + mesh.local_aabb_min[1],
                    origin[2] + mesh.local_aabb_min[2],
                ],
                aabb_max: [
                    origin[0] + mesh.local_aabb_max[0],
                    origin[1] + mesh.local_aabb_max[1],
                    origin[2] + mesh.local_aabb_max[2],
                ],
                vertex_bytes: bytemuck::cast_slice(&mesh.vertices),
                index_bytes: bytemuck::cast_slice(&mesh.indices),
                index_count: mesh.indices.len() as u32,
                dir_index_counts: mesh.dir_index_counts,
                water_vertex_bytes: bytemuck::cast_slice(&mesh.water_vertices),
                water_index_bytes: bytemuck::cast_slice(&mesh.water_indices),
                water_index_count: mesh.water_indices.len() as u32,
                voxel_count: (mesh.naive_quad_count / 6).max(1),
            });
        }
        if !uploads.is_empty() {
            if let Err(e) = state.pipeline.update_dynamic_chunks(&state.ctx, &uploads) {
                eprintln!("[Mirugeng] Kati kutle chunk yukleme hatasi: {e}");
            }
        }
    }

    /// Çoklu alt-chunk destekli katı voksel kütlesini GPU dinamik havuzuna yükler ve fiziğe kaydeder.
    fn spawn_rigid_cluster_on_gpu(
        &mut self,
        cl: mirugeng_voxel::editable_world::DetachedCluster,
        held: bool,
        hold_dist: f32,
    ) {
        let (cl_origin, sub_chunks, sub_meta) = self.register_cluster_body(cl, held, hold_dist);
        self.upload_cluster_sub_chunks(cl_origin, &sub_chunks, &sub_meta);
    }

    /// Çarpma veya sürtünme sonrası kendini aşındıran bloğu yeni konumuyla yeniden greedy-mesh edip GPU'ya yükler.
    pub(crate) fn remesh_settled_body(
        &mut self,
        body_id: i32,
        new_origin: Vec3,
        keep_held: bool,
        upload_gpu: bool,
    ) {
        let Some((_, vox_slice)) = self.debris.body_voxels(body_id) else {
            return;
        };
        let tex_shift = self.debris.body_tex_shift(body_id);
        let (rot_quat, com_local) = self.debris.body_rot_and_com(body_id);
        let sub_meshes =
            mirugeng_voxel::editable_world::build_cluster_sub_meshes(vox_slice, new_origin.y);
        let mut new_meta = Vec::with_capacity(sub_meshes.len());
        for &(off, sp, _) in &sub_meshes {
            let k = self.debris.alloc_sub_key();
            new_meta.push((k, Vec3::from_array(off), sp));
        }
        self.debris
            .apply_remeshed_body(body_id, new_origin, new_meta.clone(), keep_held);
        if upload_gpu {
            self.upload_body_sub_meshes(
                new_origin,
                mirugeng_voxel::MICRO_VOXEL_M,
                tex_shift,
                rot_quat,
                com_local,
                &sub_meshes,
                &new_meta,
            );
        }
    }

    /// Uzaktaki durgun fizik parçalarını kare başına en fazla 1 adet olmak üzere LOD1/LOD2'ye düşürür (veya yaklaşınca LOD0'a döndürür).
    pub(crate) fn update_distant_phys_lod(&mut self, eye: Vec3) {
        let Some((body_id, target_lod, origin, old_keys)) =
            self.debris.take_distant_lod_update(eye)
        else {
            return;
        };
        let Some((_, vox_slice)) = self.debris.body_voxels(body_id) else {
            return;
        };
        let tex_shift = self.debris.body_tex_shift(body_id);
        let (rot_quat, com_local) = self.debris.body_rot_and_com(body_id);
        let sub_meshes = mirugeng_voxel::editable_world::build_cluster_sub_meshes_lod(
            vox_slice,
            origin.y,
            target_lod,
        );
        let mut new_meta = Vec::with_capacity(sub_meshes.len());
        for &(off, sp, _) in &sub_meshes {
            let base_k = self.debris.alloc_sub_key();
            let k = (target_lod, base_k.1, base_k.2, base_k.3);
            new_meta.push((k, Vec3::from_array(off), sp));
        }
        if let Some(state) = self.render.as_mut() {
            if !old_keys.is_empty() {
                state.pipeline.evict_chunks(&state.ctx, &old_keys);
            }
        }
        self.debris
            .apply_remeshed_body_lod(body_id, target_lod, new_meta.clone());
        let vox_m = mirugeng_voxel::MICRO_VOXEL_M * ((1u16 << target_lod.min(2)) as f32);
        self.upload_body_sub_meshes(
            origin,
            vox_m,
            tex_shift,
            rot_quat,
            com_local,
            &sub_meshes,
            &new_meta,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn upload_body_sub_meshes(
        &mut self,
        origin_base: Vec3,
        voxel_m: f32,
        tex_shift: [u16; 3],
        rot_quat: [f32; 4],
        com_local: Vec3,
        sub_meshes: &[([f32; 3], f32, GreedyChunkMesh)],
        new_meta: &[((u8, i32, i32, i32), Vec3, f32)],
    ) {
        if let Some(state) = self.render.as_mut() {
            let rot = glam::Quat::from_array(rot_quat);
            let mut uploads = Vec::with_capacity(sub_meshes.len());
            for ((off, _, mesh), &(key, _, _)) in sub_meshes.iter().zip(new_meta) {
                if mesh.is_empty() {
                    continue;
                }
                let origin = [
                    origin_base.x + off[0],
                    origin_base.y + off[1],
                    origin_base.z + off[2],
                ];
                let pivot = [
                    com_local.x - off[0],
                    com_local.y - off[1],
                    com_local.z - off[2],
                ];
                let origin_v = Vec3::from_array(origin);
                let pivot_v = Vec3::from_array(pivot);
                let lmin = Vec3::from_array(mesh.local_aabb_min);
                let lmax = Vec3::from_array(mesh.local_aabb_max);
                let mut wmin = Vec3::splat(f32::MAX);
                let mut wmax = Vec3::splat(f32::MIN);
                for sx in [lmin.x, lmax.x] {
                    for sy in [lmin.y, lmax.y] {
                        for sz in [lmin.z, lmax.z] {
                            let wp = origin_v + pivot_v + rot * (Vec3::new(sx, sy, sz) - pivot_v);
                            wmin = wmin.min(wp);
                            wmax = wmax.max(wp);
                        }
                    }
                }
                uploads.push(DynamicChunkUpload {
                    key,
                    origin,
                    voxel_m,
                    aabb_min: wmin.to_array(),
                    aabb_max: wmax.to_array(),
                    vertex_bytes: bytemuck::cast_slice(&mesh.vertices),
                    index_bytes: bytemuck::cast_slice(&mesh.indices),
                    index_count: mesh.indices.len() as u32,
                    dir_index_counts: mesh.dir_index_counts,
                    water_vertex_bytes: bytemuck::cast_slice(&mesh.water_vertices),
                    water_index_bytes: bytemuck::cast_slice(&mesh.water_indices),
                    water_index_count: mesh.water_indices.len() as u32,
                    voxel_count: (mesh.naive_quad_count / 6).max(1),
                });
                state.pipeline.set_dynamic_chunk_tex_shift(key, tex_shift);
                state.pipeline.set_dynamic_chunk_transform(
                    key,
                    origin,
                    wmin.to_array(),
                    wmax.to_array(),
                    rot_quat,
                    pivot,
                );
            }
            if !uploads.is_empty() {
                if let Err(e) = state.pipeline.update_dynamic_chunks(&state.ctx, &uploads) {
                    eprintln!("[Mirugeng] Asinmis kutle yeniden yukleme hatasi: {e}");
                }
            }
        }
    }

    /// Yüksek hızda çarpma sonrası 2..3 parçaya bölünen katı alt-kütleyi GPU'ya yükler ve fizikle fırlatır.
    pub(crate) fn spawn_shatter_shard(
        &mut self,
        origin: Vec3,
        size_m: Vec3,
        voxels: Vec<([u16; 3], u8)>,
        rot: glam::Quat,
        init_vel: Vec3,
        fracture_gen: u8,
        drop_items: u16,
    ) {
        if voxels.len() < 24 {
            return;
        }
        let sub_meshes =
            mirugeng_voxel::editable_world::build_cluster_sub_meshes(&voxels, origin.y);
        let mut sub_meta = Vec::with_capacity(sub_meshes.len());
        for &(off, sp, _) in &sub_meshes {
            let k = self.debris.alloc_sub_key();
            sub_meta.push((k, Vec3::from_array(off), sp));
        }
        let vox_len = voxels.len();
        let dom_mat = voxels.first().map(|v| v.1).unwrap_or(mirugeng_voxel::material::DIRT);
        let overflow_evict = self.debris.register_falling_body_with_vel(
            origin.to_array(),
            size_m.to_array(),
            sub_meta.clone(),
            vox_len,
            dom_mat,
            voxels,
            Vec::new(),
            false,
            3.0,
            init_vel,
            fracture_gen,
            rot,
        );
        let new_body_id = self.debris.last_body_id();
        if drop_items > 0 {
            if let Some(id) = new_body_id {
                self.debris.set_break_drop_items(id, drop_items);
            }
        }
        let new_com = new_body_id
            .map(|id| self.debris.body_rot_and_com(id).1)
            .unwrap_or(Vec3::ZERO);
        if let Some(state) = self.render.as_mut() {
            if !overflow_evict.is_empty() {
                state.pipeline.evict_chunks(&state.ctx, &overflow_evict);
            }
            let rot_quat = rot.to_array();
            let mut uploads = Vec::with_capacity(sub_meshes.len());
            for ((off, _, mesh), &(key, _, _)) in sub_meshes.iter().zip(&sub_meta) {
                if mesh.is_empty() {
                    continue;
                }
                let o = [origin.x + off[0], origin.y + off[1], origin.z + off[2]];
                let origin_v = Vec3::from_array(o);
                let pivot_v = new_com - Vec3::from_array(*off);
                let lmin = Vec3::from_array(mesh.local_aabb_min);
                let lmax = Vec3::from_array(mesh.local_aabb_max);
                let mut wmin = Vec3::splat(f32::MAX);
                let mut wmax = Vec3::splat(f32::MIN);
                for sx in [lmin.x, lmax.x] {
                    for sy in [lmin.y, lmax.y] {
                        for sz in [lmin.z, lmax.z] {
                            let wp = origin_v + pivot_v + rot * (Vec3::new(sx, sy, sz) - pivot_v);
                            wmin = wmin.min(wp);
                            wmax = wmax.max(wp);
                        }
                    }
                }
                uploads.push(DynamicChunkUpload {
                    key,
                    origin: o,
                    voxel_m: mirugeng_voxel::MICRO_VOXEL_M,
                    aabb_min: wmin.to_array(),
                    aabb_max: wmax.to_array(),
                    vertex_bytes: bytemuck::cast_slice(&mesh.vertices),
                    index_bytes: bytemuck::cast_slice(&mesh.indices),
                    index_count: mesh.indices.len() as u32,
                    dir_index_counts: mesh.dir_index_counts,
                    water_vertex_bytes: bytemuck::cast_slice(&mesh.water_vertices),
                    water_index_bytes: bytemuck::cast_slice(&mesh.water_indices),
                    water_index_count: mesh.water_indices.len() as u32,
                    voxel_count: (mesh.naive_quad_count / 6).max(1),
                });
                state.pipeline.set_dynamic_chunk_tex_shift(key, [0, 0, 0]);
                state.pipeline.set_dynamic_chunk_transform(
                    key,
                    o,
                    wmin.to_array(),
                    wmax.to_array(),
                    rot_quat,
                    pivot_v.to_array(),
                );
            }
            if !uploads.is_empty() {
                if let Err(e) = state.pipeline.update_dynamic_chunks(&state.ctx, &uploads) {
                    eprintln!("[Mirugeng] Parcalanan blok parcasi yukleme hatasi: {e}");
                }
            }
        }
    }

    /// Taneli moloz yığılması (`deposit_granular_pile_f64`) sonrası kirlenen dünya chunk'larını
    /// tekilleştirilmiş GPU yükleme kuyruğuna ve kaba LOD / GI senkronuna aktarır.
    pub(crate) fn upload_dirty_world_chunks(
        &mut self,
        dirty: Vec<((u8, i32, i32, i32), [f32; 3], mirugeng_voxel::GreedyChunkMesh)>,
    ) {
        if dirty.is_empty() {
            return;
        }
        let dirty_lod0: Vec<(i32, i32, i32)> = dirty
            .iter()
            .filter(|(k, _, _)| k.0 == 0)
            .map(|(k, _, _)| (k.1, k.2, k.3))
            .collect();
        if !dirty_lod0.is_empty() {
            self.streamer.invalidate_mesh_cache_for_lod0(&dirty_lod0);
            self.streamer.mark_edited_lod0_loaded(&dirty_lod0);
            for ckey in dirty_lod0 {
                self.pending_coarse_lod0.insert(ckey);
            }
            if self.coarse_remesh_timer <= 0.0 {
                self.coarse_remesh_timer = 0.45;
            }
        }
        self.gi_dirty = true;
        for (key, origin, mesh) in dirty {
            self.queue_gpu_upload(key, origin, mirugeng_voxel::MICRO_VOXEL_M, mesh);
        }
    }

    /// Sol tık (elde kütle varken): Gravity Gun ile tutulan kütleyi ileri fırlatır!
    pub(crate) fn perform_gravity_throw(&mut self) {
        let (forward, _, _) = self.player.basis();
        if self.debris.throw_held_body(forward) {
            self.audio.play(crate::audio::SoundId::HitStone);
        }
    }

    /// Kazı veya düşen kütle çarpması sonucunu GPU chunk'larına, 6.25 cm enkaz parçacıklarına
    /// ve katı düşen voksel gövdelerine aktarır.
    pub(crate) fn apply_carve_result(
        &mut self,
        res: mirugeng_voxel::editable_world::CarveResult,
        center: Vec3,
    ) {
        self.gi_dirty = true;
        self.debris.spawn_carve_debris(&res.debris_samples, center);
        if !res.detached_voxels.is_empty() {
            self.debris.spawn_falling_cluster(&res.detached_voxels);
        }
        if !res.dirty_chunks.is_empty() {
            let mut dirty_lod0: Vec<(i32, i32, i32)> = Vec::new();
            for (key, origin, mesh) in res.dirty_chunks {
                if key.0 == 0 {
                    self.pending_coarse_lod0.insert((key.1, key.2, key.3));
                    dirty_lod0.push((key.1, key.2, key.3));
                }
                self.queue_gpu_upload(key, origin, mirugeng_voxel::MICRO_VOXEL_M, mesh);
            }
            if !dirty_lod0.is_empty() {
                self.streamer.invalidate_mesh_cache_for_lod0(&dirty_lod0);
                self.streamer.mark_edited_lod0_loaded(&dirty_lod0);
            }
            if !self.pending_coarse_lod0.is_empty() {
                self.coarse_remesh_timer = 0.45;
            }
        }
        for cl in res.detached_clusters {
            self.spawn_rigid_cluster_on_gpu(cl, false, 3.5);
        }
        let sfx = if matches!(
            res.dominant_material,
            mirugeng_voxel::material::STONE
                | mirugeng_voxel::material::MOSS_STONE
                | mirugeng_voxel::material::BASALT
        ) {
            crate::audio::SoundId::HitStone
        } else {
            crate::audio::SoundId::HitDirt
        };
        self.audio.play(sfx);
    }

    /// Kesilen ağacın kök kütüğünü statik dünya voksellerine işler (fizik gövdesi oluşturmaz).
    pub(crate) fn stamp_stump_into_world(
        &mut self,
        cluster: mirugeng_voxel::editable_world::DetachedCluster,
    ) {
        let origin = Vec3::from_array(cluster.origin);
        let (dirty_chunks, _chipped) =
            self.world.stamp_cluster_f64(origin, &cluster.voxels, 0.0);
        self.gi_dirty = true;
        if dirty_chunks.is_empty() {
            return;
        }
        let mut dirty_lod0: Vec<(i32, i32, i32)> = Vec::new();
        for (key, origin, mesh) in dirty_chunks {
            if key.0 == 0 {
                self.pending_coarse_lod0.insert((key.1, key.2, key.3));
                dirty_lod0.push((key.1, key.2, key.3));
            }
            self.queue_gpu_upload(key, origin, mirugeng_voxel::MICRO_VOXEL_M, mesh);
        }
        if !dirty_lod0.is_empty() {
            self.streamer.invalidate_mesh_cache_for_lod0(&dirty_lod0);
            self.streamer.mark_edited_lod0_loaded(&dirty_lod0);
        }
        if !self.pending_coarse_lod0.is_empty() {
            self.coarse_remesh_timer = 0.45;
        }
    }

    /// `ChunkKey` başına yalnızca en güncel mesh'i tutarak GPU yükleme kuyruğuna ekler.
    fn queue_gpu_upload(
        &mut self,
        key: ChunkKey,
        origin: [f32; 3],
        vox_m: f32,
        mesh: mirugeng_voxel::GreedyChunkMesh,
    ) {
        self.pending_gpu_chunk_uploads.retain(|e| e.0 != key);
        self.pending_gpu_chunk_uploads
            .push_back((key, origin, vox_m, mesh));
    }

    /// Arka plan `WorldWorkerPool` çıktılarından hazır olan mesh'leri toplar ve kare başına
    /// bütçeli (`MAX_GPU_UPLOADS_PER_FRAME`) şekilde GPU'ya yükler.
    pub(crate) fn poll_async_world_jobs(&mut self) {
        use mirugeng_voxel::editable_world::WorldJobResult;
        let results = self.world.poll_worker_results(32);
        let mut added_lod0 = false;
        for item in results {
            match item {
                WorldJobResult::Lod0Mesh((key, origin, mesh)) => {
                    self.pending_coarse_lod0.insert((key.1, key.2, key.3));
                    added_lod0 = true;
                    self.streamer
                        .invalidate_mesh_cache_for_lod0(&[(key.1, key.2, key.3)]);
                    self.queue_gpu_upload(key, origin, mirugeng_voxel::MICRO_VOXEL_M, mesh);
                }
                WorldJobResult::CoarseLod((key, origin, vox_m, mesh)) => {
                    // Boş mesh de kuyruğa girer: oyulmuş kaba chunk GPU'dan temiz biçimde atılır.
                    if self.streamer.is_loaded(key) {
                        self.queue_gpu_upload(key, origin, vox_m, mesh);
                    }
                }
                WorldJobResult::ClusterSubMesh {
                    job_id,
                    origin: _,
                    sub_chunks,
                } => {
                    if let Some((p, hold_dist)) = self.pending_cluster_extracts.remove(&job_id) {
                        if !sub_chunks.is_empty() {
                            let cl = mirugeng_voxel::editable_world::DetachedCluster {
                                origin: p.origin,
                                size_m: p.size_m,
                                span_m: p.span_m,
                                voxel_count: p.voxel_count,
                                dominant_material: p.dominant_material,
                                sub_chunks,
                                voxels: p.voxels,
                                sample_offsets: p.sample_offsets,
                            };
                            self.spawn_rigid_cluster_on_gpu(cl, true, hold_dist);
                        }
                    }
                }
            }
        }
        if added_lod0 && self.coarse_remesh_timer <= 0.0 {
            self.coarse_remesh_timer = 0.45;
        }
        if self.pending_gpu_chunk_uploads.is_empty() {
            return;
        }
        // Lod0 (kullanıcıya en yakın / düzenlenen) önce; CoarseLod sonra. Kararlı sıralama.
        self.pending_gpu_chunk_uploads
            .make_contiguous()
            .sort_by_key(|e| e.0 .0 != 0);
        const MAX_GPU_UPLOADS_PER_FRAME: usize = 12;
        if let Some(state) = self.render.as_mut() {
            let mut batch: Vec<(ChunkKey, [f32; 3], f32, mirugeng_voxel::GreedyChunkMesh)> =
                Vec::with_capacity(MAX_GPU_UPLOADS_PER_FRAME);
            let mut evicts = Vec::new();
            while batch.len() < MAX_GPU_UPLOADS_PER_FRAME {
                let Some((key, origin, vox_m, mesh)) = self.pending_gpu_chunk_uploads.pop_front()
                else {
                    break;
                };
                if mesh.is_empty() {
                    evicts.push(key);
                } else if (key.0 as usize) < mirugeng_voxel::LOD_COUNT
                    && key.1 > -900_000
                    && !self.streamer.is_loaded(key)
                {
                    // Bu arada akıştan atılmış arazi chunk'ı: yükleme VRAM sızıntısı olur.
                    continue;
                } else {
                    batch.push((key, origin, vox_m, mesh));
                }
            }
            if !evicts.is_empty() {
                state.pipeline.evict_chunks(&state.ctx, &evicts);
            }
            if !batch.is_empty() {
                let mut uploads = Vec::with_capacity(batch.len());
                for (key, origin, vox_m, mesh) in &batch {
                    uploads.push(DynamicChunkUpload {
                        key: *key,
                        origin: *origin,
                        voxel_m: *vox_m,
                        aabb_min: [
                            origin[0] + mesh.local_aabb_min[0],
                            origin[1] + mesh.local_aabb_min[1],
                            origin[2] + mesh.local_aabb_min[2],
                        ],
                        aabb_max: [
                            origin[0] + mesh.local_aabb_max[0],
                            origin[1] + mesh.local_aabb_max[1],
                            origin[2] + mesh.local_aabb_max[2],
                        ],
                        vertex_bytes: bytemuck::cast_slice(&mesh.vertices),
                        index_bytes: bytemuck::cast_slice(&mesh.indices),
                        index_count: mesh.indices.len() as u32,
                        dir_index_counts: mesh.dir_index_counts,
                        water_vertex_bytes: bytemuck::cast_slice(&mesh.water_vertices),
                        water_index_bytes: bytemuck::cast_slice(&mesh.water_indices),
                        water_index_count: mesh.water_indices.len() as u32,
                        voxel_count: (mesh.naive_quad_count / 6).max(1),
                    });
                }
                if let Err(e) = state.pipeline.update_dynamic_chunks(&state.ctx, &uploads) {
                    eprintln!("[Mirugeng] Asenkron chunk yukleme hatasi: {e}");
                }
            }
        }
    }

    /// Kazı/sürtme durduktan 0.45 sn sonra biriken tüm üst LOD (1..4) ebeveyn chunk'larını
    /// ana thread'i bloklamadan arka plan `WorldWorkerPool` kuyruğuna gönderir.
    pub(crate) fn flush_pending_coarse_lod_remesh(&mut self) {
        if !self.pending_coarse_lod0.is_empty() {
            let dirty_lod0: Vec<(i32, i32, i32)> = self.pending_coarse_lod0.drain().collect();
            let new_tasks = self
                .world
                .collect_coarse_parents_filtered(&dirty_lod0, |k| self.streamer.is_loaded(k));
            if !new_tasks.is_empty() {
                self.pending_coarse_tasks.extend(new_tasks);
            }
        }
        self.pending_coarse_tasks.sort_unstable();
        self.pending_coarse_tasks.dedup();
        if self.pending_coarse_tasks.is_empty() {
            return;
        }
        let tasks: Vec<(u8, i32, i32, i32)> = self.pending_coarse_tasks.drain(..).collect();
        self.world.enqueue_coarse_tasks(&tasks);
    }

    pub(crate) fn pump_infinite_streaming(&mut self) {
        if self.frozen_cull_vp.is_some() {
            self.stream_pending = 0;
            return;
        }
        let (forward, _, _) = self.player.basis();
        let feet_p = self.player.feet_position_f32();
        let zoom_focus = if self.player.zoom_factor() > 1.6 {
            let eye_f = self.player.eye_position_f64().as_vec3();
            let mut hit_p = None;
            for step in 1..=10 {
                let t = step as f32 * 48.0;
                let p = eye_f + forward * t;
                let gh = sample_landscape_height_m(p.x, p.z, self.seed).max(LANDSCAPE_WATER_Y_M);
                if p.y <= gh + 2.0 {
                    let t_mid = (t - 24.0).max(16.0);
                    let p_mid = eye_f + forward * t_mid;
                    let gh_mid = sample_landscape_height_m(p_mid.x, p_mid.z, self.seed)
                        .max(LANDSCAPE_WATER_Y_M);
                    if p_mid.y <= gh_mid + 2.0 {
                        hit_p = Some(Vec3::new(p_mid.x, gh_mid, p_mid.z));
                    } else {
                        hit_p = Some(Vec3::new(p.x, gh, p.z));
                    }
                    break;
                }
            }
            Some(hit_p.unwrap_or_else(|| eye_f + forward * 320.0))
        } else {
            None
        };
        let overhead_cover = self
            .world
            .has_overhead_cover(self.player.eye_position(), 28.0);
        let tick = self.streamer.update_with_cover(
            feet_p,
            forward,
            zoom_focus,
            self.chunk_drain_per_frame,
            overhead_cover,
        );
        if let Some(cp) = tick.covered_parents {
            self.covered_parents = cp;
        }
        self.stream_pending = tick.pending_count;

        if !tick.evicted.is_empty() {
            let mut gpu_evict = Vec::with_capacity(tick.evicted.len());
            for &(lod, cx, cy, cz) in &tick.evicted {
                if lod == 0 {
                    self.world.evict_lod0((cx, cy, cz));
                }
                gpu_evict.push((lod, cx, cy, cz));
            }
            if !gpu_evict.is_empty() {
                let ev: std::collections::HashSet<ChunkKey> = gpu_evict.iter().copied().collect();
                self.pending_gpu_chunk_uploads.retain(|e| !ev.contains(&e.0));
                self.pending_coarse_tasks.retain(|t| !ev.contains(t));
            }
            if !gpu_evict.is_empty() {
                if let Some(state) = self.render.as_mut() {
                    state.pipeline.evict_chunks(&state.ctx, &gpu_evict);
                }
            }
        }

        if tick.added.is_empty() {
            return;
        }

        let mut meshes_to_upload: Vec<(ChunkKey, [f32; 3], f32, GreedyChunkMesh)> =
            Vec::with_capacity(tick.added.len());
        for res in tick.added {
            let (lod, cx, cy, cz) = res.key;
            if lod == 0 && self.world.is_edited_lod0((cx, cy, cz)) {
                if let Some((origin, mesh)) = self.world.remesh_lod0((cx, cy, cz)) {
                    if !mesh.is_empty() {
                        meshes_to_upload.push((res.key, origin, res.voxel_m, mesh));
                    }
                }
                continue;
            }
            if lod == 0
                && res.padded_lod0.is_none()
                && self.world.has_voxel_deltas((cx, cy, cz))
            {
                if let Some((origin, mesh)) =
                    self.world.ensure_streamed_lod0_from_deltas((cx, cy, cz))
                {
                    if !mesh.is_empty() {
                        meshes_to_upload.push((res.key, origin, res.voxel_m, mesh));
                    }
                }
                continue;
            }
            if lod >= 1 && self.world.has_coarse_deltas(res.key) {
                if !self.pending_coarse_tasks.contains(&res.key) {
                    self.pending_coarse_tasks.push(res.key);
                }
                if self.coarse_remesh_timer <= 0.0 {
                    self.coarse_remesh_timer = 0.05;
                }
            }
            // Boş mesh olsa bile RAM'deki LOD 0 verisi (kazı/halo için) kaydedilmeli.
            if let Some(padded) = res.padded_lod0 {
                if self.world.insert_streamed_lod0((cx, cy, cz), padded) {
                    if let Some((origin, mesh)) = self.world.remesh_lod0((cx, cy, cz)) {
                        if !mesh.is_empty() {
                            meshes_to_upload.push((res.key, origin, res.voxel_m, mesh));
                        }
                    }
                    continue;
                }
            }
            if !res.mesh.is_empty() {
                meshes_to_upload.push((res.key, res.origin, res.voxel_m, res.mesh));
            }
        }

        if meshes_to_upload.is_empty() {
            return;
        }
        let uploads: Vec<DynamicChunkUpload<'_>> = meshes_to_upload
            .iter()
            .map(|(key, origin, vox_m, mesh)| DynamicChunkUpload {
                key: *key,
                origin: *origin,
                voxel_m: *vox_m,
                aabb_min: [
                    origin[0] + mesh.local_aabb_min[0],
                    origin[1] + mesh.local_aabb_min[1],
                    origin[2] + mesh.local_aabb_min[2],
                ],
                aabb_max: [
                    origin[0] + mesh.local_aabb_max[0],
                    origin[1] + mesh.local_aabb_max[1],
                    origin[2] + mesh.local_aabb_max[2],
                ],
                vertex_bytes: bytemuck::cast_slice(&mesh.vertices),
                index_bytes: bytemuck::cast_slice(&mesh.indices),
                index_count: mesh.indices.len() as u32,
                dir_index_counts: mesh.dir_index_counts,
                water_vertex_bytes: bytemuck::cast_slice(&mesh.water_vertices),
                water_index_bytes: bytemuck::cast_slice(&mesh.water_indices),
                water_index_count: mesh.water_indices.len() as u32,
                voxel_count: mesh.naive_quad_count / 6,
            })
            .collect();
        if let Some(state) = self.render.as_mut() {
            if let Err(e) = state.pipeline.update_dynamic_chunks(&state.ctx, &uploads) {
                eprintln!("[Mirugeng] Akis chunk GPU hatasi: {e}");
            }
        }
    }
}
