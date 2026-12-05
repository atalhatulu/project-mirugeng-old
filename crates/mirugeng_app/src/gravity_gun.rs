//! Half-Life tarzı Gravity Gun taşıma/fırlatma ve serbest düşen voksel kümeleri fiziği.

use glam::Vec3;
use mirugeng_render::{DynamicChunkUpload, VoxelMeshPipeline};
use mirugeng_voxel::{
    detach_floating_islands, grab_world_cluster, EditableMicroWorld, FallingVoxelCluster,
    GreedyChunkMesh, GREEDY_CHUNK_SIZE, MICRO_VOXEL_M,
};

pub struct GravityGunController {
    pub clusters: Vec<FallingVoxelCluster>,
    pub held_idx: Option<usize>,
    pub next_id: i32,
}

impl GravityGunController {
    pub fn new() -> Self {
        Self {
            clusters: Vec::with_capacity(32),
            held_idx: None,
            next_id: 1,
        }
    }

    /// Kazı sonrası havada kalan desteksiz voksel kümelerini (örneğin altı kesilmiş ağaç) ayırır ve fiziğe geçirir.
    pub fn on_carve(
        &mut self,
        world: &mut EditableMicroWorld,
        seed: u64,
        center_vox: [i32; 3],
        pipeline: Option<&mut VoxelMeshPipeline>,
        ctx: Option<&mirugeng_render::VulkanContext>,
    ) -> Vec<((i32, i32, i32), [f32; 3], GreedyChunkMesh)> {
        let (new_clusters, mut dirty_meshes) =
            detach_floating_islands(world, seed, center_vox, &mut self.next_id);
        for c in new_clusters {
            if self.clusters.len() >= 48 {
                if let (Some(pipe), Some(c_ctx)) = (pipeline.as_deref(), ctx) {
                    let _ = pipe;
                    let _ = c_ctx;
                }
                self.clusters.remove(0);
                if let Some(hi) = self.held_idx {
                    self.held_idx = hi.checked_sub(1);
                }
            }
            let (origin, mesh) = c.build_mesh();
            if !mesh.is_empty() {
                let key = c.chunk_key();
                dirty_meshes.push(((key.1, key.2, key.3), origin, mesh));
                self.clusters.push(c);
            }
        }
        dirty_meshes
    }

    /// Sağ Tık: Havadaki/yerdeki fizik parçasını veya nişangahtaki bloğu yakala / bırak.
    pub fn handle_right_mouse(
        &mut self,
        pressed: bool,
        world: &mut EditableMicroWorld,
        seed: u64,
        eye: Vec3,
        forward: Vec3,
        grab_radius_vox: i32,
    ) -> Vec<((i32, i32, i32), [f32; 3], GreedyChunkMesh)> {
        if !pressed {
            if let Some(idx) = self.held_idx.take() {
                if let Some(c) = self.clusters.get_mut(idx) {
                    c.held = false;
                    c.grounded = false;
                }
            }
            return Vec::new();
        }

        if self.held_idx.is_some() {
            return Vec::new();
        }

        // 1. Önce mevcut düşen/yerdeki fizik kümelerinden bakış ışınına yakın olanı yakala
        let mut best: Option<(usize, f32)> = None;
        for (i, c) in self.clusters.iter().enumerate() {
            let to_c = c.pos - eye;
            let proj = to_c.dot(forward);
            if proj > 0.5 && proj < 12.0 {
                let perp = (to_c - forward * proj).length();
                if perp < 2.2 && best.map_or(true, |b| proj < b.1) {
                    best = Some((i, proj));
                }
            }
        }
        if let Some((idx, _)) = best {
            self.clusters[idx].held = true;
            self.clusters[idx].grounded = false;
            self.held_idx = Some(idx);
            return Vec::new();
        }

        // 2. Yoksa dünyadan nişangahın baktığı küçük bir parçayı koparıp Gravity Gun'a al
        if let Some(hit) = world.raycast(eye, forward, 10.0) {
            if let Some((mut c, mut dirty)) =
                grab_world_cluster(world, hit.voxel, grab_radius_vox.clamp(1, 10), &mut self.next_id)
            {
                let (origin, mesh) = c.build_mesh();
                if !mesh.is_empty() {
                    let pull = (eye - c.pos).normalize_or_zero();
                    c.pos += pull * 0.45 + Vec3::Y * 0.25;
                    let key = c.chunk_key();
                    dirty.push(((key.1, key.2, key.3), origin, mesh));
                    self.clusters.push(c);
                    self.held_idx = Some(self.clusters.len() - 1);
                }
                // Koparılan yerin üstünde desteksiz parça kaldıysa onları da düşür
                let (extra, extra_dirty) =
                    detach_floating_islands(world, seed, hit.voxel, &mut self.next_id);
                dirty.extend(extra_dirty);
                for ec in extra {
                    let (eo, em) = ec.build_mesh();
                    if !em.is_empty() {
                        let ek = ec.chunk_key();
                        dirty.push(((ek.1, ek.2, ek.3), eo, em));
                        self.clusters.push(ec);
                    }
                }
                return dirty;
            }
        }
        Vec::new()
    }

    /// Sol Tık ile tutulan nesneyi ileri fırlatır (true dönerse fırlatıldı, normal kazı yapılmasın).
    pub fn try_launch_held(&mut self, forward: Vec3) -> bool {
        if let Some(idx) = self.held_idx.take() {
            if let Some(c) = self.clusters.get_mut(idx) {
                c.held = false;
                c.grounded = false;
                c.vel = forward.normalize_or_zero() * 22.0 + Vec3::Y * 3.5;
                return true;
            }
        }
        false
    }

    /// Her karede yerçekimi + Gravity Gun yaylı taşıma + alt-adımlı 3B çarpışma fiziği + GPU origin güncellemesi.
    pub fn step(
        &mut self,
        dt: f32,
        world: &EditableMicroWorld,
        eye: Vec3,
        forward: Vec3,
        pipeline: Option<&mut VoxelMeshPipeline>,
    ) {
        let hold_target = eye + forward.normalize_or_zero() * 3.2;
        let sub_dt = dt.min(0.033);
        let mut pipe = pipeline;

        let collides = |p: Vec3, min_ox: f32, max_ox: f32, min_oy: f32, max_oy: f32, min_oz: f32, max_oz: f32| -> bool {
            let cx = p.x + (min_ox + max_ox) * 0.5;
            let cz = p.z + (min_oz + max_oz) * 0.5;
            let hx = ((max_ox - min_ox) * 0.45).max(0.08);
            let hz = ((max_oz - min_oz) * 0.45).max(0.08);
            let y_bot = p.y + min_oy + 0.02;
            let y_mid = p.y + (min_oy + max_oy) * 0.5;
            for y in [y_bot, y_mid] {
                if world.is_solid_at(Vec3::new(cx, y, cz))
                    || world.is_solid_at(Vec3::new(cx - hx, y, cz - hz))
                    || world.is_solid_at(Vec3::new(cx + hx, y, cz - hz))
                    || world.is_solid_at(Vec3::new(cx - hx, y, cz + hz))
                    || world.is_solid_at(Vec3::new(cx + hx, y, cz + hz))
                {
                    return true;
                }
            }
            false
        };

        for c in &mut self.clusters {
            let mut min_v = [i32::MAX; 3];
            let mut max_v = [i32::MIN; 3];
            for &(v, _) in &c.voxels {
                min_v[0] = min_v[0].min(v[0]);
                min_v[1] = min_v[1].min(v[1]);
                min_v[2] = min_v[2].min(v[2]);
                max_v[0] = max_v[0].max(v[0]);
                max_v[1] = max_v[1].max(v[1]);
                max_v[2] = max_v[2].max(v[2]);
            }
            let min_ox = min_v[0] as f32 * MICRO_VOXEL_M;
            let min_oy = min_v[1] as f32 * MICRO_VOXEL_M;
            let min_oz = min_v[2] as f32 * MICRO_VOXEL_M;
            let max_ox = (max_v[0] + 1) as f32 * MICRO_VOXEL_M;
            let max_oy = (max_v[1] + 1) as f32 * MICRO_VOXEL_M;
            let max_oz = (max_v[2] + 1) as f32 * MICRO_VOXEL_M;

            if c.held {
                let diff = hold_target - c.pos;
                c.vel = diff * 14.0;
                c.pos += c.vel * sub_dt;
                c.grounded = false;
            } else if !c.grounded {
                let cluster_h = (max_oy - min_oy).max(MICRO_VOXEL_M);
                let feet = Vec3::new(
                    c.pos.x + (min_ox + max_ox) * 0.5,
                    c.pos.y + min_oy,
                    c.pos.z + (min_oz + max_oz) * 0.5,
                );
                let submersion = world.water_submersion_ratio(feet, cluster_h);
                if submersion > 0.01 {
                    let rel_density = c.average_relative_density().max(0.25);
                    // Arşimet kaldırma kuvveti: F_net = g * (1 - submersion / rel_density)
                    let buoy_accel = 20.0 * (submersion / rel_density - 1.0);
                    c.vel.y = (c.vel.y + buoy_accel * sub_dt).clamp(-14.0, 12.0);
                    // Su sürüklenme direnci (drag)
                    let drag = (-3.6 * submersion * sub_dt).exp();
                    c.vel.x *= drag;
                    c.vel.z *= drag;
                    c.vel.y *= (-2.4 * submersion * sub_dt).exp();
                } else {
                    c.vel.y = (c.vel.y - 20.0 * sub_dt).max(-38.0);
                }
                let disp = c.vel * sub_dt;
                let steps = (disp.length() / 0.06).ceil().clamp(1.0, 24.0) as usize;
                let step_d = disp / steps as f32;
                for _ in 0..steps {
                    let tx = Vec3::new(c.pos.x + step_d.x, c.pos.y, c.pos.z);
                    if !collides(tx, min_ox, max_ox, min_oy, max_oy, min_oz, max_oz) {
                        c.pos.x = tx.x;
                    } else {
                        c.vel.x = -c.vel.x * 0.25;
                    }
                    let tz = Vec3::new(c.pos.x, c.pos.y, c.pos.z + step_d.z);
                    if !collides(tz, min_ox, max_ox, min_oy, max_oy, min_oz, max_oz) {
                        c.pos.z = tz.z;
                    } else {
                        c.vel.z = -c.vel.z * 0.25;
                    }
                    let ty = Vec3::new(c.pos.x, c.pos.y + step_d.y, c.pos.z);
                    if !collides(ty, min_ox, max_ox, min_oy, max_oy, min_oz, max_oz) {
                        c.pos.y = ty.y;
                    } else if c.vel.y < -5.0 {
                        c.vel.y = -c.vel.y * 0.24;
                        c.vel.x *= 0.6;
                        c.vel.z *= 0.6;
                    } else if c.vel.y <= 0.0 {
                        c.vel = Vec3::ZERO;
                        c.grounded = true;
                        break;
                    } else {
                        c.vel.y = 0.0;
                    }
                }
            }

            if let Some(p) = pipe.as_deref_mut() {
                let origin = [c.pos.x + min_ox, c.pos.y + min_oy, c.pos.z + min_oz];
                p.move_dynamic_chunk_origin(
                    c.chunk_key(),
                    origin,
                    GREEDY_CHUNK_SIZE as f32 * MICRO_VOXEL_M,
                );
            }
        }
    }

    pub fn upload_dirty(
        dirty: &[((i32, i32, i32), [f32; 3], GreedyChunkMesh)],
        ctx: &mirugeng_render::VulkanContext,
        pipeline: &mut VoxelMeshPipeline,
    ) {
        if dirty.is_empty() {
            return;
        }
        let span_m = GREEDY_CHUNK_SIZE as f32 * MICRO_VOXEL_M;
        let uploads: Vec<DynamicChunkUpload<'_>> = dirty
            .iter()
            .map(|(k, origin, mesh)| DynamicChunkUpload {
                key: (0, k.0, k.1, k.2),
                origin: *origin,
                voxel_m: MICRO_VOXEL_M,
                span_m,
                vertex_bytes: bytemuck::cast_slice(&mesh.vertices),
                index_bytes: bytemuck::cast_slice(&mesh.indices),
                index_count: mesh.indices.len() as u32,
                water_vertex_bytes: bytemuck::cast_slice(&mesh.water_vertices),
                water_index_bytes: bytemuck::cast_slice(&mesh.water_indices),
                water_index_count: mesh.water_indices.len() as u32,
                voxel_count: mesh.naive_quad_count / 6,
            })
            .collect();
        let _ = pipeline.update_dynamic_chunks(ctx, &uploads);
    }
}
