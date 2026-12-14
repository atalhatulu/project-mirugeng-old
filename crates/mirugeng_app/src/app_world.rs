//! Sonsuz chunk akışı (`pump_infinite_streaming`).

use glam::Vec3;
use mirugeng_render::DynamicChunkUpload;
use mirugeng_voxel::{
    sample_landscape_height_m, ChunkKey, GreedyChunkMesh, LANDSCAPE_WATER_Y_M,
};

use crate::MirugengApp;

impl MirugengApp {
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
