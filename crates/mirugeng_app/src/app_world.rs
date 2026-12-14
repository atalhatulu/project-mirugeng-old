//! Sonsuz chunk akışı (`pump_infinite_streaming`) ve seed bazlı dünya yeniden inşası.

use std::sync::atomic::{AtomicU32, AtomicU8, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::Instant;

use glam::Vec3;
use mirugeng_render::DynamicChunkUpload;
use mirugeng_voxel::{
    sample_landscape_height_m, ChunkKey, EditableMicroWorld, GreedyChunkMesh,
    InfiniteChunkStreamer, VoxelVertex, LANDSCAPE_WATER_Y_M,
};

use crate::spawn::{ensure_safe_spawn_above_world, find_scenic_spawn};
use crate::world_gen::build_landscape_parallel_with_progress;
use crate::world_save::{
    load_settings, load_world_voxel_deltas, save_settings, save_world,
    save_world_voxel_deltas, AppSettings, SavedObject, SavedWorld,
};
use crate::{MirugengApp, PendingWorldLoad, WorldBuildResult};

impl MirugengApp {
    pub(crate) fn save_current_world(&self) {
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
            survival_mode: self.inventory.survival_mode,
            hotbar: self
                .inventory
                .hotbar
                .iter()
                .map(|slot| slot.map_or(-1, |k| k.index() as i32))
                .collect(),
            counts: self.inventory.counts.to_vec(),
            objects: self
                .inventory
                .objects
                .iter()
                .map(|o| SavedObject {
                    kind_idx: o.kind.index(),
                    x: o.pos.x,
                    y: o.pos.y,
                    z: o.pos.z,
                    yaw: o.yaw,
                    scale: o.scale,
                })
                .collect(),
            chopped_trees: {
                let mut v: Vec<(i32, i32)> = self.trees.chopped.iter().copied().collect();
                v.sort_unstable();
                v
            },
            world_gen_cfg: mirugeng_voxel::active_world_gen_config(),
            health: self.inventory.vitals.health,
            hunger: self.inventory.vitals.hunger,
            energy: self.inventory.vitals.energy,
            sun_time: self.sun_angle,
        };
        if let Err(e) = save_world(&save) {
            eprintln!("[Mirugeng] Dunya kayit hatasi: {e}");
        }
        let deltas = self.world.export_deltas();
        if let Err(e) = save_world_voxel_deltas(&self.world_slug, &deltas) {
            eprintln!("[Mirugeng] Voksel delta kayit hatasi: {e}");
        }
    }

    pub(crate) fn current_settings(&self) -> AppSettings {
        AppSettings {
            lod_quality: self.lod_quality,
            render_chunks: self.render_chunks,
            cloud_mode: self.cloud_mode,
            shadows_enabled: self.shadows_enabled,
            fog_density_mult: self.fog_density_mult,
            forest_mist_mult: self.forest_mist_mult,
            fps_cap: self.fps_cap,
            master_volume: self.audio.master_volume,
            sfx_volume: self.audio.sfx_volume,
            ambience_volume: self.audio.ambience_volume,
        }
    }

    pub(crate) fn save_current_settings(&self) {
        if let Err(e) = save_settings(&self.current_settings()) {
            eprintln!("[Mirugeng] Ayar kayit hatasi: {e}");
        }
    }

    /// `saves/settings.cfg` dosyasındaki kalıcı kullanıcı ayarlarını uygular (`main.rs` başlangıcında çağrılır).
    #[allow(dead_code)]
    pub(crate) fn apply_saved_settings(&mut self) {
        let s = load_settings();
        self.lod_quality = s.lod_quality.min(3);
        self.render_chunks = s.render_chunks.clamp(64, 2048);
        self.streamer.set_render_chunks(self.render_chunks);
        self.cloud_mode = s.cloud_mode.min(3);
        self.shadows_enabled = s.shadows_enabled;
        self.fog_density_mult = s.fog_density_mult.clamp(0.0, 4.0);
        self.forest_mist_mult = s.forest_mist_mult.clamp(0.0, 3.0);
        self.fps_cap = s.fps_cap;
        let dm = s.master_volume.clamp(0.0, 1.0) - self.audio.master_volume;
        let ds = s.sfx_volume.clamp(0.0, 1.0) - self.audio.sfx_volume;
        let da = s.ambience_volume.clamp(0.0, 1.0) - self.audio.ambience_volume;
        self.audio.adjust_master(dm);
        self.audio.adjust_sfx(ds);
        self.audio.adjust_ambience(da);
    }

    /// Minecraft tarzı asenkron dünya oluşturma/yükleme başlatır; ana pencere asla donmaz.
    pub(crate) fn start_async_world_load(
        &mut self,
        new_seed: u64,
        keep_player: bool,
        save_after_load: bool,
    ) {
        self.trees.clear();
        self.inventory.reset_for_new_world();
        self.begin_async_chunk_load(new_seed, keep_player, save_after_load);
    }

    pub(crate) fn reload_world_at_player(&mut self) {
        self.begin_async_chunk_load(self.seed, true, false);
    }

    fn begin_async_chunk_load(
        &mut self,
        new_seed: u64,
        keep_player: bool,
        save_after_load: bool,
    ) {
        self.seed = new_seed;
        self.menu_open = false;
        self.menu_dirty = true;
        self.last_flora_key = None;
        self.flora_rx = None;
        self.cached_flora_anchor = glam::DVec3::ZERO;
        self.cached_base_flora = std::array::from_fn(|_| Vec::new());
        self.creatures.clear(new_seed);
        self.effects.clear();
        self.last_vm_state = (None, false);
        self.set_cursor_lock(false);

        let cur_pos = self.player.feet_position_f32();
        let fly_or_glide = self.player.fly_mode || self.player.glide_mode;
        let stage = Arc::new(AtomicU8::new(0));
        let done_chunks = Arc::new(AtomicU32::new(0));
        let total_chunks = Arc::new(AtomicU32::new(25));
        let (tx, rx) = mpsc::channel();

        let st_bg = Arc::clone(&stage);
        let done_bg = Arc::clone(&done_chunks);
        let tot_bg = Arc::clone(&total_chunks);
        thread::spawn(move || {
            let t0 = Instant::now();
            let is_test = mirugeng_voxel::is_water_test_scene(new_seed);
            st_bg.store(0, Ordering::Relaxed);
            let atlas_gpu: Vec<[f32; 4]> = Vec::new();

            st_bg.store(1, Ordering::Relaxed);
            let (center, spawn_override) = if is_test || (!keep_player && !fly_or_glide) {
                let (scenic_feet, scenic_target) = find_scenic_spawn(new_seed);
                let dir = (scenic_target - (scenic_feet + Vec3::Y * 1.75)).normalize_or_zero();
                let pitch = dir.y.clamp(-0.99, 0.99).asin();
                let yaw = dir.z.atan2(dir.x);
                (scenic_feet, Some((scenic_feet, yaw, pitch)))
            } else if !keep_player {
                let surf_y = sample_landscape_height_m(cur_pos.x, cur_pos.z, new_seed);
                let p = if cur_pos.y < surf_y + 2.0 {
                    Vec3::new(cur_pos.x, surf_y + 4.0, cur_pos.z)
                } else {
                    cur_pos
                };
                (p, None)
            } else {
                (cur_pos, None)
            };

            st_bg.store(2, Ordering::Relaxed);
            let built = if is_test {
                crate::world_gen::build_water_test_diorama_with_progress(
                    new_seed,
                    Some(&done_bg),
                    Some(&tot_bg),
                )
            } else {
                build_landscape_parallel_with_progress(
                    new_seed,
                    center,
                    Some(&done_bg),
                    Some(&tot_bg),
                )
            };
            let elapsed_ms = t0.elapsed().as_secs_f32() * 1000.0;
            let _ = tx.send(WorldBuildResult {
                seed: new_seed,
                built,
                atlas_gpu,
                spawn_override,
                elapsed_ms,
            });
        });

        self.pending_world_load = Some(PendingWorldLoad {
            seed: new_seed,
            save_after_load,
            stage,
            done_chunks,
            total_chunks,
            rx,
        });
    }

    /// Arka plandaki dünya oluşturma bittiğinde GPU tamponlarını sıfır-beklemeyle değiştirir ve oyuna geçer.
    pub(crate) fn poll_async_world_load(&mut self) {
        let Some(pending) = self.pending_world_load.as_ref() else {
            return;
        };
        let Ok(res) = pending.rx.try_recv() else {
            return;
        };
        let save_after = pending.save_after_load;
        self.pending_world_load = None;

        self.seed = res.seed;
        if let Some((feet, yaw, pitch)) = res.spawn_override {
            self.player.feet_pos = feet.as_dvec3();
            self.player.yaw = yaw;
            self.player.pitch = pitch;
            self.player.vel_y = 0.0;
        }
        let built = res.built;
        let init_len = built.initial_keys.len();
        self.world = EditableMicroWorld::new_from_chunks(res.seed, built.near_chunks);
        let saved_deltas = if save_after {
            Vec::new()
        } else {
            load_world_voxel_deltas(&self.world_slug)
        };
        let restored_dirty = if saved_deltas.is_empty() {
            Vec::new()
        } else {
            self.world.import_deltas(saved_deltas)
        };
        if !self.player.fly_mode && !self.player.glide_mode {
            let safe = ensure_safe_spawn_above_world(&self.world, self.player.feet_position_f32());
            self.player.feet_pos = safe.as_dvec3();
        }
        self.streamer = InfiniteChunkStreamer::new(res.seed, built.initial_keys);
        self.streamer.set_render_chunks(self.render_chunks);
        self.streamer
            .set_forward_shift_ratio(self.forward_shift_ratio);
        self.covered_parents.clear();
        self.stream_loaded = init_len;
        self.stream_pending = 0;
        self.stream_vis_loaded = init_len;
        self.stream_vis_pending = 0;
        self.stream_unseen_loaded = 0;
        self.stream_unseen_pending = 0;
        self.total_naive_quads = built.total_naive_quads;
        self.total_greedy_quads = built.total_greedy_quads;
        let vram_bytes = built.vertices.len() * std::mem::size_of::<VoxelVertex>()
            + built.indices.len() * std::mem::size_of::<u32>();
        self.vram_mb = vram_bytes as f32 / (1024.0 * 1024.0);
        self.greedy_ratio =
            built.total_naive_quads as f32 / built.total_greedy_quads.max(1) as f32;

        if let Some(state) = self.render.as_mut() {
            if let Err(e) = state.pipeline.replace_world_buffers(
                &state.ctx,
                bytemuck::cast_slice(&built.vertices),
                bytemuck::cast_slice(&built.indices),
                built.chunks,
            ) {
                eprintln!("[Mirugeng] GPU dunya tampon sifirlama hatasi: {e}");
            }
            if !res.atlas_gpu.is_empty() {
                state.pipeline.update_planet_atlas(&res.atlas_gpu);
            }
            if mirugeng_voxel::is_water_test_scene(res.seed) {
                let empty_flora: [Vec<mirugeng_render::flora::FloraInstance>;
                    mirugeng_render::flora::FLORA_SPECIES_COUNT] =
                    std::array::from_fn(|_| Vec::new());
                state
                    .pipeline
                    .update_flora_instances(glam::DVec3::ZERO, &empty_flora);
            }
        }
        if !restored_dirty.is_empty() {
            self.upload_carved_chunks(&restored_dirty);
        }

        self.menu_dirty = true;
        if save_after {
            self.save_current_world();
        }
        self.set_cursor_lock(true);
        println!(
            "[Mirugeng] Dunya hazir '{}' (SEED: {}, {:.0} ms, {} baslangic chunk).",
            self.world_name, res.seed, res.elapsed_ms, init_len
        );
    }

    pub(crate) fn rebuild_world_for_seed(&mut self, new_seed: u64) {
        self.start_async_world_load(new_seed, false, false);
    }

    pub(crate) fn pump_infinite_streaming(&mut self) {
        if self.frozen_cull_vp.is_some()
            || mirugeng_voxel::is_water_test_scene(self.seed)
        {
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
                // Oyuncunun kazdığı/düzenlediği chunk'ı taze akış verisiyle ASLA ezme!
                if let Some((origin, mesh)) = self.world.remesh_lod0((cx, cy, cz)) {
                    if !mesh.is_empty() {
                        meshes_to_upload.push((res.key, origin, res.voxel_m, mesh));
                    }
                }
                continue;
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

    /// Küre kazma (`carve_sphere`) sonrası kirlenen LOD 0 chunk'larını sıfır takılma ile GPU'ya yükler.
    pub(crate) fn upload_carved_chunks(
        &mut self,
        dirty: &[(ChunkKey, [f32; 3], GreedyChunkMesh)],
    ) {
        if dirty.is_empty() {
            return;
        }
        let vox_m = mirugeng_voxel::MICRO_VOXEL_M;
        let uploads: Vec<DynamicChunkUpload<'_>> = dirty
            .iter()
            .map(|(key, origin, mesh)| DynamicChunkUpload {
                key: *key,
                origin: *origin,
                voxel_m: vox_m,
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
                eprintln!("[Mirugeng] Kazma chunk GPU hatasi: {e}");
            }
        }
    }
}
