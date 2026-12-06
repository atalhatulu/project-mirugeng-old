//! Paralel başlangıç arazi üretimi ve texel-hizalı 2-kademeli CSM gölge matrisleri.

use std::collections::HashMap;
use std::thread;

use glam::{DMat4, DVec3, Mat4, Vec3};
use mirugeng_render::{ChunkDrawRecord, SHADOW_MAP_RES};
use mirugeng_voxel::chunk_streamer::MIN_WORLD_Y_M;
use mirugeng_voxel::{
    generate_landscape_chunk, greedy_mesh_chunk, lod_aligned_xz_range_q, lod_cy_range,
    sample_landscape_height_m, smooth_mesh_chunk, use_smooth_for_lod, ChunkKey, GreedyChunkMesh,
    PaddedChunk, VoxelVertex, GREEDY_CHUNK_SIZE, LANDSCAPE_WATER_Y_M, LOD_COUNT, LOD_VOXEL_M,
};

pub struct BuiltLandscape {
    pub vertices: Vec<VoxelVertex>,
    pub indices: Vec<u32>,
    pub chunks: Vec<ChunkDrawRecord>,
    pub initial_keys: Vec<ChunkKey>,
    pub near_chunks: HashMap<(i32, i32, i32), PaddedChunk>,
    pub total_naive_quads: u64,
    pub total_greedy_quads: u64,
}

/// Pencere anında (< 0.5 sn) açılsın diye başlangıçta yalnızca oyuncunun altındaki `LOD 0` (12.5 cm) senkron üretilir;
/// `LOD 1..=9` halkaları pencere açıldığı anda (ve harita açılış animasyonu oynarken) `InfiniteChunkStreamer` ile arka planda akar.
pub fn build_landscape_parallel(seed: u64, center: Vec3) -> BuiltLandscape {
    build_landscape_parallel_with_quality(seed, center, 1)
}

pub fn build_landscape_parallel_with_quality(
    seed: u64,
    center: Vec3,
    quality: u8,
) -> BuiltLandscape {
    // Başlangıç senkron yükünü seçili kaliteye hizala ama YUKSEK/ULTRA'da açılış < 0.5s kalsın diye 1'de tut
    // (dış halkalar arka planda asenkron akar).
    let init_q = quality.min(1);
    let ground_y =
        sample_landscape_height_m(center.x, center.z, seed).max(LANDSCAPE_WATER_Y_M);
    let anchor_y = center.y.min(ground_y + 18.0).max(MIN_WORLD_Y_M);
    let mut jobs: Vec<ChunkKey> = Vec::new();
    for lod in 0..=0usize.min(LOD_COUNT - 1) {
        let span = GREEDY_CHUNK_SIZE as f32 * LOD_VOXEL_M[lod];
        let min_cy = (MIN_WORLD_Y_M / span).floor() as i32;
        let ccx = (center.x / span).floor() as i32;
        let ccy = ((anchor_y / span).floor() as i32).max(min_cy);
        let ccz = (center.z / span).floor() as i32;
        let (x_min, x_max) = lod_aligned_xz_range_q(lod, ccx, init_q);
        let (z_min, z_max) = lod_aligned_xz_range_q(lod, ccz, init_q);
        let (cy_min, cy_max) = lod_cy_range(lod, ccy);
        for cz in z_min..=z_max {
            let wz_mid = (cz as f32 + 0.5) * span;
            for cx in x_min..=x_max {
                let wx_mid = (cx as f32 + 0.5) * span;
                let col_max_h = sample_landscape_height_m(wx_mid, wz_mid, seed).max(LANDSCAPE_WATER_Y_M);
                let col_cy_max = (((col_max_h + 48.0) / span).floor() as i32).min(cy_max);
                for cy in cy_min..=col_cy_max {
                    jobs.push((lod as u8, cx, cy, cz));
                }
            }
        }
    }

    let workers = thread::available_parallelism()
        .map(|n| n.get().clamp(2, 16))
        .unwrap_or(4);
    let chunk_size = jobs.len().div_ceil(workers);

    type WorkerOut = Vec<(ChunkKey, [f32; 3], f32, GreedyChunkMesh, Option<PaddedChunk>)>;
    let mut per_worker_results: Vec<WorkerOut> = Vec::with_capacity(workers);

    thread::scope(|s| {
        let mut handles = Vec::new();
        for slice in jobs.chunks(chunk_size) {
            handles.push(s.spawn(move || {
                let mut local = Vec::new();
                for &(lod, cx, cy, cz) in slice {
                    let vox_m = LOD_VOXEL_M[lod as usize];
                    let span = GREEDY_CHUNK_SIZE as f32 * vox_m;
                    let mut origin = [cx as f32 * span, cy as f32 * span, cz as f32 * span];
                    let (mesh, keep) = if use_smooth_for_lod(lod) {
                        let m = smooth_mesh_chunk(cx, cy, cz, vox_m, seed);
                        origin[1] = m.smooth_base_y;
                        (m, None)
                    } else {
                        let flora = lod == 0;
                        let padded = generate_landscape_chunk(cx, cy, cz, vox_m, seed, flora);
                        let mesh = greedy_mesh_chunk(&padded, origin[1], vox_m);
                        let keep = if flora && !mesh.is_empty() {
                            Some(padded)
                        } else {
                            None
                        };
                        (mesh, keep)
                    };
                    local.push(((lod, cx, cy, cz), origin, vox_m, mesh, keep));
                }
                local
            }));
        }
        for h in handles {
            per_worker_results.push(h.join().expect("Landscape worker panic"));
        }
    });

    let mut vertices = Vec::with_capacity(512_000);
    let mut indices = Vec::with_capacity(768_000);
    let mut chunks = Vec::with_capacity(1200);
    let mut initial_keys = Vec::with_capacity(jobs.len());
    let mut near_chunks = HashMap::with_capacity(512);
    let mut total_naive_quads = 0u64;
    let mut total_greedy_quads = 0u64;

    for batch in per_worker_results {
        for (key, origin, vox_m, mesh, maybe_padded) in batch {
            initial_keys.push(key);
            if let Some(p) = maybe_padded {
                near_chunks.insert((key.1, key.2, key.3), p);
            }
            if mesh.is_empty() {
                continue;
            }
            total_naive_quads += mesh.naive_quad_count as u64;
            total_greedy_quads += mesh.greedy_quad_count as u64;

            let span = GREEDY_CHUNK_SIZE as f32 * vox_m;
            let vertex_offset = vertices.len() as i32;
            let vertex_count = mesh.vertices.len() as u32;
            let index_offset = indices.len() as u32;
            let index_count = mesh.indices.len() as u32;
            vertices.extend_from_slice(&mesh.vertices);
            indices.extend_from_slice(&mesh.indices);

            let water_vertex_offset = vertices.len() as i32;
            let water_vertex_count = mesh.water_vertices.len() as u32;
            let water_index_offset = indices.len() as u32;
            let water_index_count = mesh.water_indices.len() as u32;
            vertices.extend_from_slice(&mesh.water_vertices);
            indices.extend_from_slice(&mesh.water_indices);

            let (aabb_min, aabb_max) = if use_smooth_for_lod(key.0) {
                ([origin[0], 0.0, origin[2]], [origin[0] + span, 3800.0, origin[2] + span])
            } else {
                (origin, [origin[0] + span, origin[1] + span, origin[2] + span])
            };
            chunks.push(ChunkDrawRecord {
                key,
                disabled: false,
                origin,
                voxel_m: vox_m,
                aabb_min,
                aabb_max,
                vertex_offset,
                vertex_count,
                index_offset,
                index_count,
                water_vertex_offset,
                water_vertex_count,
                water_index_offset,
                water_index_count,
                voxel_count: mesh.naive_quad_count / 6,
            });
        }
    }

    BuiltLandscape {
        vertices,
        indices,
        chunks,
        initial_keys,
        near_chunks,
        total_naive_quads,
        total_greedy_quads,
    }
}

/// Kamera-merkezli (RTE) + f64 texel-hizalı 2-kademeli CSM matrisleri (yüzlerce km uzakta bile 0 gölge titremesi!).
pub fn compute_csm_matrices(eye: DVec3, sun_dir: Vec3) -> [Mat4; 2] {
    let raw_light = if sun_dir.y >= 0.0 { sun_dir } else { -sun_dir };
    let light_dir = Vec3::new(raw_light.x, raw_light.y.max(0.10), raw_light.z).normalize();
    let up_ref = if light_dir.y.abs() > 0.97 {
        Vec3::Z
    } else {
        Vec3::Y
    };
    let light_dir_d = light_dir.as_dvec3();
    let up_ref_d = up_ref.as_dvec3();
    let make_cascade = |half_ext: f32, pullback: f32, depth: f32| -> Mat4 {
        let base_view_d = DMat4::look_to_rh(DVec3::ZERO, -light_dir_d, up_ref_d);
        let texel_m = (2.0 * half_ext as f64) / SHADOW_MAP_RES as f64;
        let c_ls = base_view_d.transform_point3(eye);
        let snapped_x = (c_ls.x / texel_m).floor() * texel_m;
        let snapped_y = (c_ls.y / texel_m).floor() * texel_m;
        // Kamera-merkezli (RTE) kayma: [-texel_m, 0] aralığında olduğundan f32 hassasiyeti %100 korunur!
        let delta_ls = DVec3::new(snapped_x - c_ls.x, snapped_y - c_ls.y, 0.0);
        let rel_center = base_view_d
            .inverse()
            .transform_vector3(delta_ls)
            .as_vec3();

        let light_pos_rel = rel_center + light_dir * pullback;
        let view = Mat4::look_to_rh(light_pos_rel, -light_dir, up_ref);
        let mut proj =
            Mat4::orthographic_rh(-half_ext, half_ext, -half_ext, half_ext, 1.0, depth);
        proj.y_axis.y *= -1.0; // Vulkan NDC Y-down
        proj * view
    };

    // Yakın kademe (56 m, keskin detay) + Uzak makro kademe (420 m, 3000m+ alp dağ gölgeleri için derin aralık)
    [
        make_cascade(56.0, 620.0, 1500.0),
        make_cascade(420.0, 1800.0, 4200.0),
    ]
}
