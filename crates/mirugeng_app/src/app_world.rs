//! Sonsuz chunk akışı (`pump_infinite_streaming`) ve seed bazlı dünya yeniden inşası.

use std::time::Instant;

use glam::Vec3;
use mirugeng_render::{DynamicChunkUpload, VoxelMeshPipeline};
use mirugeng_voxel::{
    get_or_build_atlas, sample_landscape_height_m, ChunkKey, EditableMicroWorld, GreedyChunkMesh,
    InfiniteChunkStreamer, VoxelVertex, LANDSCAPE_WATER_Y_M,
};

use crate::spawn::{ensure_safe_spawn_above_world, find_scenic_spawn};
use crate::world_gen::build_landscape_parallel_with_quality;
use crate::world_save::{sanitize_slug, save_world, SavedWorld};
use crate::MirugengApp;

impl MirugengApp {
    pub(crate) fn save_current_world(&self) {
        if self.start_screen.is_some() {
            return;
        }
        let save = SavedWorld {
            slug: self.world_slug.clone(),
            name: self.world_name.clone(),
            seed: self.seed,
            pos_x: self.player.feet_pos.x,
            pos_y: self.player.feet_pos.y,
            pos_z: self.player.feet_pos.z,
            yaw: self.player.yaw,
            pitch: self.player.pitch,
            fly_mode: self.player.fly_mode,
            updated_epoch: SavedWorld::now_epoch(),
        };
        if let Err(e) = save_world(&save) {
            eprintln!("[Mirugeng] Dunya kayit hatasi: {e}");
        }
    }

    pub(crate) fn land_at_selected_spot(&mut self) {
        let (wx, wz) = self.landing_target_xz;
        let surf_y =
            sample_landscape_height_m(wx, wz, self.seed).max(LANDSCAPE_WATER_Y_M + 1.5);
        self.player.feet_pos = glam::DVec3::new(wx as f64, surf_y as f64 + 1.5, wz as f64);
        self.player.vel_y = 0.0;
        self.player.glide_vel = Vec3::ZERO;
        self.player.grounded = false;
        self.player.glide_mode = false;
        self.player.fly_mode = false;
        self.player.pitch = -0.08;
        let trimmed = self.new_name_buf.trim();
        self.world_name = if trimmed.is_empty() {
            "MIRUGENG-1".to_string()
        } else {
            trimmed.to_string()
        };
        self.world_slug = sanitize_slug(&self.world_name);
        self.start_screen = None;
        self.hovered_menu_idx = None;
        self.hovered_landing = None;
        self.rebuild_world_keeping_player(self.seed);
        self.save_current_world();
        self.set_cursor_lock(true);
    }

    pub(crate) fn load_saved_world(&mut self, w: SavedWorld) {
        self.world_name = w.name;
        self.world_slug = w.slug;
        self.player.feet_pos = glam::DVec3::new(w.pos_x, w.pos_y, w.pos_z);
        self.player.yaw = w.yaw;
        self.player.pitch = w.pitch;
        self.player.vel_y = 0.0;
        self.player.glide_vel = Vec3::ZERO;
        self.player.glide_mode = false;
        self.player.fly_mode = w.fly_mode;
        self.start_screen = None;
        self.hovered_menu_idx = None;
        self.rebuild_world_keeping_player(w.seed);
        self.set_cursor_lock(true);
    }

    pub(crate) fn rebuild_world_keeping_player(&mut self, new_seed: u64) {
        self.seed = new_seed;
        self.pending_world_rebuild = false;
        let t0 = Instant::now();
        let center = self.player.feet_position_f32();
        let built = build_landscape_parallel_with_quality(new_seed, center, self.lod_quality);
        let init_len = built.initial_keys.len();
        self.world = EditableMicroWorld::new_from_chunks(new_seed, built.near_chunks);
        if !self.player.fly_mode && !self.player.glide_mode {
            let safe = ensure_safe_spawn_above_world(&self.world, self.player.feet_position_f32());
            self.player.feet_pos = safe.as_dvec3();
        }
        self.streamer = InfiniteChunkStreamer::new(new_seed, built.initial_keys);
        self.streamer.set_lod_quality(self.lod_quality);
        self.covered_parents.clear();
        self.stream_loaded = init_len;
        self.stream_pending = 0;
        self.total_naive_quads = built.total_naive_quads;
        self.total_greedy_quads = built.total_greedy_quads;
        let vram_bytes = built.vertices.len() * std::mem::size_of::<VoxelVertex>()
            + built.indices.len() * std::mem::size_of::<u32>();
        self.vram_mb = vram_bytes as f32 / (1024.0 * 1024.0);
        self.greedy_ratio =
            built.total_naive_quads as f32 / built.total_greedy_quads.max(1) as f32;

        if let Some(state) = self.render.as_mut() {
            unsafe {
                let _ = state.ctx.device.device_wait_idle();
            }
            state.pipeline.destroy(&state.ctx);
            state.pipeline = VoxelMeshPipeline::new(
                &state.ctx,
                bytemuck::cast_slice(&built.vertices),
                bytemuck::cast_slice(&built.indices),
                built.chunks,
            )
            .expect("Dunya icin VoxelMeshPipeline olusturulamadi");
            let atlas = get_or_build_atlas(new_seed);
            state.pipeline.update_planet_atlas(&atlas.to_gpu_rgba32f());
        }
        self.menu_dirty = true;
        self.map_dirty = true;
        println!(
            "[Mirugeng] Dunya hazir '{}' (SEED: {}, {:.0} ms).",
            self.world_name,
            new_seed,
            t0.elapsed().as_secs_f32() * 1000.0
        );
    }

    pub(crate) fn pump_infinite_streaming(&mut self) {
        if self.start_screen.is_some() {
            self.stream_pending = 0;
            return;
        }
        let (forward, _, _) = self.player.basis();
        let feet_p = self.player.feet_position_f32();
        let surf_here =
            sample_landscape_height_m(feet_p.x, feet_p.z, self.seed).max(LANDSCAPE_WATER_Y_M);
        let zoom_focus = if self.player.zoom_factor() > 1.6 {
            let eye_f = self.player.eye_position_f64().as_vec3();
            let mut hit_p = None;
            for step in 1..=10 {
                let t = step as f32 * 48.0;
                let p = eye_f + forward * t;
                let gh = sample_landscape_height_m(p.x, p.z, self.seed).max(LANDSCAPE_WATER_Y_M);
                if p.y <= gh + 2.0 {
                    // Kaba adımda isabet: orta noktada 1 ek hassaslaştırma
                    let t_mid = (t - 24.0).max(16.0);
                    let p_mid = eye_f + forward * t_mid;
                    let gh_mid =
                        sample_landscape_height_m(p_mid.x, p_mid.z, self.seed).max(LANDSCAPE_WATER_Y_M);
                    if p_mid.y <= gh_mid + 2.0 {
                        hit_p = Some(Vec3::new(p_mid.x, gh_mid, p_mid.z));
                    } else {
                        hit_p = Some(Vec3::new(p.x, gh, p.z));
                    }
                    break;
                }
            }
            Some(hit_p.unwrap_or_else(|| eye_f + forward * 320.0))
        } else if feet_p.y < surf_here - 10.0 {
            Some(Vec3::new(feet_p.x, surf_here, feet_p.z))
        } else {
            None
        };
        let tick = self.streamer.update(feet_p, forward, zoom_focus, 16);
        if let Some(cp) = tick.covered_parents {
            self.covered_parents = cp;
        }
        self.stream_loaded = tick.loaded_count;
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
            let (_lod, cx, cy, cz) = res.key;
            if !res.mesh.is_empty() {
                if let Some(padded) = res.padded_lod0 {
                    self.world.insert_streamed_lod0((cx, cy, cz), padded);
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

    pub(crate) fn rebuild_world_for_seed(&mut self, new_seed: u64) {
        self.seed = new_seed;
        self.pending_world_rebuild = false;
        let t0 = Instant::now();

        if !self.player.fly_mode && !self.player.glide_mode {
            let (scenic_feet, scenic_target) = find_scenic_spawn(new_seed);
            let dir = (scenic_target - (scenic_feet + Vec3::Y * 1.75)).normalize_or_zero();
            self.player.feet_pos = scenic_feet.as_dvec3();
            self.player.pitch = dir.y.clamp(-0.99, 0.99).asin();
            self.player.yaw = dir.z.atan2(dir.x);
            self.player.vel_y = 0.0;
        } else {
            let cur = self.player.feet_position_f32();
            let surf_y = sample_landscape_height_m(cur.x, cur.z, new_seed);
            if cur.y < surf_y + 2.0 {
                self.player.feet_pos.y = (surf_y + 4.0) as f64;
            }
        }
        let center = self.player.feet_position_f32();

        let built = build_landscape_parallel_with_quality(new_seed, center, self.lod_quality);
        let init_len = built.initial_keys.len();
        self.world = EditableMicroWorld::new_from_chunks(new_seed, built.near_chunks);
        if !self.player.fly_mode && !self.player.glide_mode {
            let safe = ensure_safe_spawn_above_world(&self.world, self.player.feet_position_f32());
            self.player.feet_pos = safe.as_dvec3();
        }
        self.streamer = InfiniteChunkStreamer::new(new_seed, built.initial_keys);
        self.streamer.set_lod_quality(self.lod_quality);
        self.covered_parents.clear();
        self.stream_loaded = init_len;
        self.stream_pending = 0;
        self.total_naive_quads = built.total_naive_quads;
        self.total_greedy_quads = built.total_greedy_quads;
        let vram_bytes = built.vertices.len() * std::mem::size_of::<VoxelVertex>()
            + built.indices.len() * std::mem::size_of::<u32>();
        self.vram_mb = vram_bytes as f32 / (1024.0 * 1024.0);
        self.greedy_ratio =
            built.total_naive_quads as f32 / built.total_greedy_quads.max(1) as f32;

        if let Some(state) = self.render.as_mut() {
            unsafe {
                let _ = state.ctx.device.device_wait_idle();
            }
            state.pipeline.destroy(&state.ctx);
            state.pipeline = VoxelMeshPipeline::new(
                &state.ctx,
                bytemuck::cast_slice(&built.vertices),
                bytemuck::cast_slice(&built.indices),
                built.chunks,
            )
            .expect("Yeni seed icin VoxelMeshPipeline olusturulamadi");
            let atlas = get_or_build_atlas(new_seed);
            state.pipeline.update_planet_atlas(&atlas.to_gpu_rgba32f());
        }
        self.menu_dirty = true;
        self.map_dirty = true;
        println!(
            "[Mirugeng] Yeni dunya olusturuldu (SEED: {}, {:.0} ms).",
            new_seed,
            t0.elapsed().as_secs_f32() * 1000.0
        );
    }
}
