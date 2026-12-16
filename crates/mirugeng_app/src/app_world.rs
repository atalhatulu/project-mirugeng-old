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
        self.covered_parents.clear();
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

    /// Nişangahın baktığı arazi veya ağacı 18 m menzilde tarar -> `(hit_world, hit_normal, Option<(tree_variant, inst_idx)>)`.
    pub(crate) fn raycast_break_target(&self) -> Option<(DVec3, Vec3, Option<(usize, usize)>)> {
        let eye = self.player.eye_position_f64();
        let (cy, sy) = (self.player.yaw.cos() as f64, self.player.yaw.sin() as f64);
        let (cp, sp) = (self.player.pitch.cos() as f64, self.player.pitch.sin() as f64);
        let fwd = DVec3::new(cy * cp, sp, sy * cp).normalize_or_zero();
        let max_dist = 18.0f64;

        let terrain_hit = self.world.raycast_solid_f64(eye, fwd, max_dist);
        let mut best_t = terrain_hit
            .map(|(p, _)| (p - eye).length())
            .unwrap_or(max_dist + 1.0);
        let mut best_tree: Option<(DVec3, Vec3, usize, usize)> = None;

        // Yakındaki ağaçları (gövde + taç silindiri) ışınla kontrol et
        let tree_base = mirugeng_render::flora::SPECIES_TREE_BASE;
        let lod_count = mirugeng_render::flora::TREE_LOD_COUNT;
        let kind_count = mirugeng_render::flora::TREE_KIND_COUNT;
        if self.flora_lists.len() >= tree_base + kind_count * lod_count {
            for vi in 0..kind_count {
                let list = &self.flora_lists[tree_base + vi * lod_count];
                for (idx, inst) in list.iter().enumerate() {
                    let tx = inst.pos_scale[0] as f64;
                    let ty = inst.pos_scale[1] as f64;
                    let tz = inst.pos_scale[2] as f64;
                    let sc = (inst.pos_scale[3] as f64).clamp(0.5, 1.8);
                    let dx = tx - eye.x;
                    let dz = tz - eye.z;
                    if dx * dx + dz * dz > (max_dist + 3.0) * (max_dist + 3.0) {
                        continue;
                    }
                    // Işının (tx, tz) eksenine en yakın t noktası (XZ projeksiyonu)
                    let f_xz2 = fwd.x * fwd.x + fwd.z * fwd.z;
                    if f_xz2 < 1e-6 {
                        continue;
                    }
                    let t_axis = (dx * fwd.x + dz * fwd.z) / f_xz2;
                    if t_axis < 0.4 || t_axis >= best_t {
                        continue;
                    }
                    let hit_p = eye + fwd * t_axis;
                    let h_rel = hit_p.y - ty;
                    if h_rel < -0.2 || h_rel > 18.0 * sc {
                        continue;
                    }
                    let rad = if h_rel < 3.2 * sc { 0.55 * sc } else { 1.45 * sc };
                    let rx = hit_p.x - tx;
                    let rz = hit_p.z - tz;
                    if rx * rx + rz * rz <= rad * rad {
                        best_t = t_axis;
                        let n = Vec3::new(rx as f32, 0.0, rz as f32).normalize_or_zero();
                        best_tree = Some((hit_p, if n.length_squared() > 0.1 { n } else { Vec3::Y }, vi, idx));
                    }
                }
            }
        }

        if let Some((hp, hn, vi, idx)) = best_tree {
            return Some((hp, hn, Some((vi, idx))));
        }
        terrain_hit.map(|(hp, hn)| (hp, hn, None))
    }

    /// Sol tıkla hedef alınan duran bloğu, ağacı veya `carve_size_m` boyutunda (varsayılan 1 m) arazi küpünü kırar.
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

        let Some((hit_pos, hit_normal, tree_hit)) = world_hit else {
            return;
        };

        if let Some((vi, idx)) = tree_hit {
            let tree_base = mirugeng_render::flora::SPECIES_TREE_BASE;
            let lod_count = mirugeng_render::flora::TREE_LOD_COUNT;
            let base_slot = tree_base + vi * lod_count;
            if let Some(inst) = self.flora_lists.get(base_slot).and_then(|l| l.get(idx)) {
                self.debris.spawn_tree_debris(
                    Vec3::new(inst.pos_scale[0], inst.pos_scale[1], inst.pos_scale[2]),
                    inst.pos_scale[3],
                );
            }
            for lod in 0..lod_count {
                if let Some(list) = self.flora_lists.get_mut(base_slot + lod) {
                    if idx < list.len() {
                        list.swap_remove(idx);
                    }
                }
            }
            if let Some(state) = self.render.as_mut() {
                state
                    .pipeline
                    .update_static_flora_instances(DVec3::ZERO, &self.flora_lists);
            }
            self.audio.play(crate::audio::SoundId::HitWood);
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
            self.world.carve_sphere_f64(center, size_m * 0.5, true)
        } else {
            self.world.carve_box_f64(center, size_m, true)
        };
        if res.carved_voxels == 0 {
            return;
        }
        self.apply_carve_result(res, center.as_vec3());
    }

    /// Sağ tık Gravity Gun:
    /// 1) Elde blok varsa bırakır.
    /// 2) Yere düşmüş/bırakılmış bir bloğa bakıyorsa (küre/kare fark etmeksizin) o bloğu BÜTÜN halde tekrar alır.
    /// 3) Aksi halde seçili küre/kutu boyutunu (`5 m`'ye kadar) araziden koparıp önünde taşır!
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
        let Some((hit_pos, hit_normal)) = self
            .world
            .raycast_solid_f64(eye_f64, forward.as_dvec3(), 18.0)
        else {
            return;
        };
        let size_m = self.carve_size_m();
        let inset = if size_m <= mirugeng_voxel::MICRO_VOXEL_M * 1.1 {
            mirugeng_voxel::MICRO_VOXEL_M as f64 * 0.45
        } else {
            size_m as f64 * 0.35
        };
        let center = hit_pos - hit_normal.as_dvec3() * inset;
        let (res, grabbed) =
            self.world
                .extract_cluster_f64(center, size_m, self.carve_sphere_mode);
        if res.carved_voxels == 0 {
            return;
        }
        self.apply_carve_result(res, center.as_vec3());
        if let Some(cl) = grabbed {
            let hold_dist = (cl.span_m * 1.15 + 2.2).clamp(2.4, 7.5);
            self.spawn_rigid_cluster_on_gpu(cl, true, hold_dist);
        }
    }

    /// Çoklu alt-chunk destekli katı voksel kütlesini GPU dinamik havuzuna yükler ve fiziğe kaydeder.
    fn spawn_rigid_cluster_on_gpu(
        &mut self,
        cl: mirugeng_voxel::editable_world::DetachedCluster,
        held: bool,
        hold_dist: f32,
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
        if let Some(state) = self.render.as_mut() {
            if !overflow_evict.is_empty() {
                state.pipeline.evict_chunks(&state.ctx, &overflow_evict);
            }
            let mut uploads = Vec::with_capacity(cl.sub_chunks.len());
            for ((off, _, mesh), &(key, _, _)) in cl.sub_chunks.iter().zip(&sub_meta) {
                if mesh.is_empty() {
                    continue;
                }
                let origin = [
                    cl.origin[0] + off[0],
                    cl.origin[1] + off[1],
                    cl.origin[2] + off[2],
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
        if let Some(state) = self.render.as_mut() {
            let mut uploads = Vec::with_capacity(sub_meshes.len());
            for ((off, _, mesh), &(key, _, _)) in sub_meshes.iter().zip(&new_meta) {
                if mesh.is_empty() {
                    continue;
                }
                let origin = [
                    new_origin.x + off[0],
                    new_origin.y + off[1],
                    new_origin.z + off[2],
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
                state.pipeline.set_dynamic_chunk_tex_shift(key, tex_shift);
                let pivot = [
                    com_local.x - off[0],
                    com_local.y - off[1],
                    com_local.z - off[2],
                ];
                state.pipeline.set_dynamic_chunk_transform(
                    key,
                    origin,
                    [
                        origin[0] + mesh.local_aabb_min[0],
                        origin[1] + mesh.local_aabb_min[1],
                        origin[2] + mesh.local_aabb_min[2],
                    ],
                    [
                        origin[0] + mesh.local_aabb_max[0],
                        origin[1] + mesh.local_aabb_max[1],
                        origin[2] + mesh.local_aabb_max[2],
                    ],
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
        if let Some(state) = self.render.as_mut() {
            let mut uploads = Vec::with_capacity(res.dirty_chunks.len());
            let mut evicts = Vec::new();
            for (key, origin, mesh) in &res.dirty_chunks {
                if mesh.is_empty() {
                    evicts.push(*key);
                } else {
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
                        voxel_count: mesh.naive_quad_count / 6,
                    });
                }
            }
            if !evicts.is_empty() {
                state.pipeline.evict_chunks(&state.ctx, &evicts);
            }
            if !uploads.is_empty() {
                if let Err(e) = state.pipeline.update_dynamic_chunks(&state.ctx, &uploads) {
                    eprintln!("[Mirugeng] Kirma chunk yukleme hatasi: {e}");
                }
            }
        }
        // Yakın bölgede halihazırda `covered_parents` içinde gizli duran ebeveyn LOD 1 & LOD 2 chunk'larını
        // güncelle (daha önce var olmayan yeni bir LOD 1 chunk'ını LOD 0'ın üstüne bindirip Z-fighting yaratma!).
        let dirty_lod0: Vec<(i32, i32, i32)> = res
            .dirty_chunks
            .iter()
            .filter_map(|((lod, cx, cy, cz), _, _)| (*lod == 0).then_some((*cx, *cy, *cz)))
            .collect();
        let coarse_updates = self.world.remesh_coarse_parents_for_lod0(&dirty_lod0);
        if !coarse_updates.is_empty() {
            if let Some(state) = self.render.as_mut() {
                let mut cuploads = Vec::with_capacity(coarse_updates.len());
                for (key, origin, vox_m, mesh) in &coarse_updates {
                    if mesh.is_empty() || !self.covered_parents.contains(key) {
                        continue;
                    }
                    cuploads.push(DynamicChunkUpload {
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
                if !cuploads.is_empty() {
                    let _ = state.pipeline.update_dynamic_chunks(&state.ctx, &cuploads);
                }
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
                    if self.world.is_edited_lod0((cx, cy, cz)) {
                        // Kazılmış yer altı / yüzey chunk'ları oyuncu yakınındayken (<= 192 m) VRAM'den silinmez
                        let ch_span = mirugeng_voxel::GREEDY_CHUNK_SIZE as f32
                            * mirugeng_voxel::MICRO_VOXEL_M;
                        let dx = (cx as f32 + 0.5) * ch_span - feet_p.x;
                        let dz = (cz as f32 + 0.5) * ch_span - feet_p.z;
                        if dx * dx + dz * dz <= 192.0 * 192.0 {
                            continue;
                        }
                    }
                    self.world.evict_lod0((cx, cy, cz));
                }
                gpu_evict.push((lod, cx, cy, cz));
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
            if lod >= 1 {
                if let Some((origin, mesh)) = self.world.remesh_coarse_if_edited(lod, cx, cy, cz) {
                    if !mesh.is_empty() {
                        meshes_to_upload.push((res.key, origin, res.voxel_m, mesh));
                    }
                    continue;
                }
            }
            if !res.mesh.is_empty() {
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
