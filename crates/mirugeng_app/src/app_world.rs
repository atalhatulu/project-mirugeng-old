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
        let init_len = initial_keys.len();

        let world = EditableMicroWorld::new_from_chunks(new_seed, near_chunks);
        let safe_feet = ensure_safe_spawn_above_world(&world, scenic_feet);

        let mut streamer = InfiniteChunkStreamer::new(new_seed, initial_keys);
        streamer.set_lod_quality(self.lod_quality);
        streamer.set_forward_shift_ratio(self.forward_shift_ratio);

        self.seed = new_seed;
        self.world = world;
        self.streamer = streamer;
        self.reset_world_state(new_seed);
        self.stream_loaded = init_len;
        self.stream_pending = 0;
        self.stream_vis_loaded = init_len;
        self.stream_vis_pending = 0;
        self.stream_unseen_loaded = 0;
        self.stream_unseen_pending = 0;
        self.greedy_ratio =
            built.total_naive_quads as f32 / built.total_greedy_quads.max(1) as f32;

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
        self.coarse_remesh_timer = 0.0;
        self.gi_nearby_trees.clear();
        self.gi_trees_eye = None;
        self.gi_trees_count = 0;
        self.rt_pending_dirty = true;
        self.build.undo_stack.clear();
        self.build.paint_held = false;
        self.build.last_paint_pos = None;
        self.build.drag_start = None;
        self.build.last_placed_box = None;
    }

    /// Nişangahın baktığı araziyi 18 m menzilde tarar (statik ağaç, kaya ve bitki etkileşimi kapalıdır).
    pub(crate) fn raycast_break_target(
        &self,
    ) -> Option<(DVec3, Vec3, Option<(crate::flora_physics::FloraHitKind, usize)>)> {
        let eye = self.player.eye_position_f64();
        let (cy, sy) = (self.player.yaw.cos() as f64, self.player.yaw.sin() as f64);
        let (cp, sp) = (self.player.pitch.cos() as f64, self.player.pitch.sin() as f64);
        let fwd = DVec3::new(cy * cp, sp, sy * cp).normalize_or_zero();
        let max_dist = 18.0f64;

        self.world
            .raycast_solid_f64(eye, fwd, max_dist)
            .map(|(hp, hn)| (hp, hn, None))
    }

    /// Statik flora örneğini (ağaç, kaya/taş/kütük, bitki) dünyadan söküp fiziksel `DetachedCluster` haline getirir.
    fn extract_flora_as_cluster(
        &mut self,
        kind: crate::flora_physics::FloraHitKind,
        idx: usize,
    ) -> Option<(mirugeng_voxel::editable_world::DetachedCluster, crate::audio::SoundId)> {
        use crate::flora_physics::{build_plant_cluster, build_prop_cluster, FloraHitKind};
        let (cl, sfx, removed_slots, removed_pos_scale) = match kind {
            FloraHitKind::Tree(vi) => {
                let tree_base = mirugeng_render::flora::SPECIES_TREE_BASE;
                let lod_count = mirugeng_render::flora::TREE_LOD_COUNT;
                let base_slot = tree_base + vi * lod_count;
                let inst = self.flora_lists.get(base_slot).and_then(|l| l.get(idx)).copied()?;
                let mut slots = Vec::with_capacity(lod_count);
                for lod in 0..lod_count {
                    let sp = base_slot + lod;
                    if let Some(list) = self.flora_lists.get_mut(sp) {
                        if idx < list.len() {
                            list.swap_remove(idx);
                            slots.push(sp);
                        }
                    }
                }
                let pos = Vec3::new(inst.pos_scale[0], inst.pos_scale[1], inst.pos_scale[2]);
                let sc = inst.pos_scale[3];
                let yaw = inst.rot_color[0];
                let cl = crate::space_trees::voxelize_tree_cluster(vi, pos, sc, yaw)?;
                (cl, crate::audio::SoundId::HitWood, slots, inst.pos_scale)
            }
            FloraHitKind::Prop(sp) => {
                let inst = self.flora_lists.get(sp).and_then(|l| l.get(idx)).copied()?;
                if let Some(list) = self.flora_lists.get_mut(sp) {
                    if idx < list.len() {
                        list.swap_remove(idx);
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
                if let Some(list) = self.flora_lists.get_mut(sp) {
                    if idx < list.len() {
                        list.swap_remove(idx);
                    }
                }
                let pos = Vec3::new(inst.pos_scale[0], inst.pos_scale[1], inst.pos_scale[2]);
                let cl = build_plant_cluster(sp, pos, inst.pos_scale[3])?;
                (cl, crate::audio::SoundId::HitDirt, vec![sp], inst.pos_scale)
            }
        };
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
        Some((cl, sfx))
    }

    /// Sol tıkla hedef alınan duran bloğu, ağacı/objeyi/bitkiyi veya `carve_size_m` boyutunda arazi küpünü kırar.
    pub(crate) fn perform_box_break(&mut self) {
        let eye = self.player.eye_position_f64();
        let (cy, sy) = (self.player.yaw.cos() as f64, self.player.yaw.sin() as f64);
        let (cp, sp) = (self.player.pitch.cos() as f64, self.player.pitch.sin() as f64);
        let fwd = DVec3::new(cy * cp, sp, sy * cp).normalize_or_zero();
        let max_dist = 18.0f64;

        let world_hit = self.raycast_break_target();
        let world_t = world_hit
            .as_ref()
            .map(|(p, _, _)| (*p - eye).length())
            .unwrap_or(max_dist + 1.0);

        if let Some((body_id, body_hit_pos, body_normal, body_t)) =
            self.debris.raycast_resting_body(eye, fwd, max_dist)
        {
            if body_t < world_t {
                let size_m = self.carve_size_m();
                let inset = if size_m <= mirugeng_voxel::MICRO_VOXEL_M * 1.1 {
                    mirugeng_voxel::MICRO_VOXEL_M as f64 * 0.45
                } else {
                    size_m as f64 * 0.25
                };
                let center = body_hit_pos - body_normal.as_dvec3() * inset;
                if let Some(res) = self.debris.carve_resting_body(
                    body_id,
                    center.as_vec3(),
                    size_m,
                    self.carve_sphere_mode,
                ) {
                    if let Some(state) = self.render.as_mut() {
                        if !res.evict_keys.is_empty() {
                            state.pipeline.evict_chunks(&state.ctx, &res.evict_keys);
                        }
                        let p_slot = mirugeng_render::flora::SPECIES_PARTICLE_CUBE;
                        self.debris.write_instances(&mut self.flora_lists[p_slot]);
                        state
                            .pipeline
                            .update_dynamic_flora_instances(&self.flora_lists);
                    }
                    if !res.destroyed {
                        self.remesh_settled_body(res.body_id, res.new_origin, false);
                    }
                    for (s_orig, s_size, s_vox, fgen) in res.split_shards {
                        self.spawn_shatter_shard(
                            s_orig,
                            s_size,
                            s_vox,
                            Vec3::new(0.0, -0.35, 0.0),
                            fgen,
                        );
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
                    return;
                }
            }
        }

        let Some((hit_pos, hit_normal, flora_hit)) = world_hit else {
            return;
        };

        if let Some((kind, idx)) = flora_hit {
            if let Some((cl, sfx)) = self.extract_flora_as_cluster(kind, idx) {
                let (cl_origin, sub_chunks, sub_meta) =
                    self.register_cluster_body(cl, false, 0.0);
                let mut carved = false;
                if let Some(body_id) = self.debris.last_body_id() {
                    let size_m = self.carve_size_m();
                    if let Some(res) = self.debris.carve_resting_body(
                        body_id,
                        hit_pos.as_vec3(),
                        size_m,
                        self.carve_sphere_mode,
                    ) {
                        carved = true;
                        if let Some(state) = self.render.as_mut() {
                            let p_slot = mirugeng_render::flora::SPECIES_PARTICLE_CUBE;
                            self.debris.write_instances(&mut self.flora_lists[p_slot]);
                            state
                                .pipeline
                                .update_dynamic_flora_instances(&self.flora_lists);
                        }
                        if !res.destroyed {
                            self.remesh_settled_body(res.body_id, res.new_origin, false);
                            if matches!(kind, crate::flora_physics::FloraHitKind::Tree(_)) {
                                self.debris.apply_tree_tip_impulse(
                                    res.body_id,
                                    Vec3::new(fwd.x as f32, 0.0, fwd.z as f32),
                                );
                            }
                        }
                        for (s_orig, s_size, s_vox, fgen) in res.split_shards {
                            self.spawn_shatter_shard(
                                s_orig,
                                s_size,
                                s_vox,
                                Vec3::new(0.0, -0.35, 0.0),
                                fgen,
                            );
                        }
                    }
                }
                if !carved {
                    self.upload_cluster_sub_chunks(cl_origin, &sub_chunks, &sub_meta);
                }
                self.audio.play(sfx);
            }
            return;
        }

        let size_m = self.carve_size_m();
        // 1-voksellik (6.25 cm) kırmada tam isabetli bloğun içine, büyük boyutlarda yüzey içine hafifçe oturt
        let inset = if size_m <= mirugeng_voxel::MICRO_VOXEL_M * 1.1 {
            mirugeng_voxel::MICRO_VOXEL_M as f64 * 0.45
        } else {
            size_m as f64 * 0.25
        };
        let center = hit_pos - hit_normal.as_dvec3() * inset;
        let res = if self.carve_sphere_mode {
            self.world.carve_sphere_async_f64(center, size_m * 0.5, true)
        } else {
            self.world.carve_box_async_f64(center, size_m, true)
        };
        if res.carved_voxels == 0 {
            return;
        }
        self.apply_carve_result(res, center.as_vec3());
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
        let (hit_pos, hit_normal) = match self.raycast_break_target() {
            Some((_, _, Some((kind, idx)))) => {
                if let Some((cl, sfx)) = self.extract_flora_as_cluster(kind, idx) {
                    let hold_dist = (cl.span_m * 0.75 + 2.4).clamp(2.4, 9.5);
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
            let hold_dist = (p.span_m * 1.15 + 2.2).clamp(2.4, 7.5);
            let job_id = self.next_cluster_job_id;
            self.next_cluster_job_id = self.next_cluster_job_id.wrapping_add(1).max(1);
            let origin = p.origin;
            let voxels = p.voxels.clone();
            self.pending_cluster_extracts.insert(job_id, (p, hold_dist));
            self.world.enqueue_cluster_submesh(job_id, origin, voxels);
        }
    }

    /// Küme gövdesini fiziğe kaydeder ve taşma varsa eski gövdeleri GPU'dan siler; henüz GPU'ya yüklemez.
    fn register_cluster_body(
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
    fn upload_cluster_sub_chunks(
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
    pub(crate) fn remesh_settled_body(&mut self, body_id: i32, new_origin: Vec3, keep_held: bool) {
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
        init_vel: Vec3,
        fracture_gen: u8,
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
        );
        if let Some(state) = self.render.as_mut() {
            if !overflow_evict.is_empty() {
                state.pipeline.evict_chunks(&state.ctx, &overflow_evict);
            }
            let mut uploads = Vec::with_capacity(sub_meshes.len());
            for ((off, _, mesh), &(key, _, _)) in sub_meshes.iter().zip(&sub_meta) {
                if mesh.is_empty() {
                    continue;
                }
                let o = [origin.x + off[0], origin.y + off[1], origin.z + off[2]];
                uploads.push(DynamicChunkUpload {
                    key,
                    origin: o,
                    voxel_m: mirugeng_voxel::MICRO_VOXEL_M,
                    aabb_min: [
                        o[0] + mesh.local_aabb_min[0],
                        o[1] + mesh.local_aabb_min[1],
                        o[2] + mesh.local_aabb_min[2],
                    ],
                    aabb_max: [
                        o[0] + mesh.local_aabb_max[0],
                        o[1] + mesh.local_aabb_max[1],
                        o[2] + mesh.local_aabb_max[2],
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
                    eprintln!("[Mirugeng] Parcalanan blok parcasi yukleme hatasi: {e}");
                }
            }
        }
    }

    /// Taneli moloz yığılması (`deposit_granular_pile_f64`) sonrası kirlenen dünya chunk'larını GPU'ya yükler.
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
        }
        if let Some(state) = self.render.as_mut() {
            let mut uploads = Vec::with_capacity(dirty.len());
            for (key, origin, mesh) in &dirty {
                uploads.push(DynamicChunkUpload {
                    key: *key,
                    origin: *origin,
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
            if let Err(e) = state.pipeline.update_dynamic_chunks(&state.ctx, &uploads) {
                eprintln!("[Mirugeng] Moloz yigilmasi chunk yukleme hatasi: {e}");
            }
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
            self.stream_vis_pending = 0;
            self.stream_unseen_pending = 0;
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
        self.stream_loaded = tick.loaded_count;
        self.stream_pending = tick.pending_count;
        self.stream_vis_loaded = tick.visible_loaded_count;
        self.stream_vis_pending = tick.visible_pending_count;
        self.stream_unseen_loaded = tick.unseen_loaded_count;
        self.stream_unseen_pending = tick.unseen_pending_count;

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
