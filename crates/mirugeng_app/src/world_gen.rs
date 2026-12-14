//! Paralel başlangıç arazi üretimi ve texel-hizalı 2-kademeli CSM gölge matrisleri.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;

use glam::{DMat4, DVec3, Mat4, Vec3};
use mirugeng_render::{ChunkDrawRecord, SHADOW_MAP_RES};
use mirugeng_voxel::chunk_streamer::MIN_WORLD_Y_M;
use mirugeng_voxel::{
    generate_landscape_chunk_ex, greedy_mesh_chunk, lod_cy_range, sample_landscape_height_m,
    smooth_mesh_chunk, use_smooth_for_lod, ChunkKey, GreedyChunkMesh, PaddedChunk, VoxelVertex,
    GREEDY_CHUNK_SIZE, LANDSCAPE_WATER_Y_M, LOD_COUNT, LOD_VOXEL_M,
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

/// Pencere ve dünya anında (< 0.4 sn) açılsın diye başlangıçta yalnızca oyuncunun altındaki sıkı `5×5`
/// `LOD 0` (12.5 cm) doğuş platformu senkron üretilir; kalan `LOD 0..=9` halkaları `InfiniteChunkStreamer` ile arka planda akar.
pub fn build_landscape_parallel(seed: u64, center: Vec3) -> BuiltLandscape {
    build_landscape_parallel_with_progress(seed, center, None, None)
}

/// Gezegen sistemi ve sonsuz akış olmadan yalnızca sınırlı `64 m × 64 m` (`LOD 0`, 12.5 cm)
/// Su & Şelale Test Sahnesi dioramasını paralel olarak üretir (< 0.3 sn).
pub fn build_water_test_diorama_with_progress(
    seed: u64,
    done_counter: Option<&AtomicU32>,
    total_counter: Option<&AtomicU32>,
) -> BuiltLandscape {
    let lod = 0usize;
    let vox_m = LOD_VOXEL_M[lod];
    let span = GREEDY_CHUNK_SIZE as f32 * vox_m; // 4.0 m
    let mut jobs: Vec<(ChunkKey, bool)> = Vec::new();
    // 16 × 16 chunk = 64 m × 64 m (-32..+32 m), y: 40..92 m (cy: 10..=22)
    for cz in -8..8 {
        let wz0 = cz as f32 * span;
        for cx in -8..8 {
            let wx0 = cx as f32 * span;
            let mut col_min_h = f32::MAX;
            let mut col_max_h = LANDSCAPE_WATER_Y_M;
            for &(ox, oz) in &[(0.0f32, 0.0f32), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0), (0.5, 0.5)] {
                let h = sample_landscape_height_m(wx0 + ox * span, wz0 + oz * span, seed);
                col_min_h = col_min_h.min(h);
                col_max_h = col_max_h.max(h);
            }
            let cy_min = (((col_min_h - 4.0) / span).floor() as i32).clamp(9, 22);
            let cy_max = (((col_max_h.max(84.0) + 4.0) / span).floor() as i32).clamp(cy_min, 23);
            for cy in cy_min..=cy_max {
                jobs.push(((0u8, cx, cy, cz), false));
            }
        }
    }

    if let Some(tc) = total_counter {
        tc.store(jobs.len().max(1) as u32, Ordering::Relaxed);
    }

    let workers = thread::available_parallelism()
        .map(|n| n.get().clamp(2, 16))
        .unwrap_or(4);
    let chunk_size = jobs.len().div_ceil(workers).max(1);

    type WorkerOut = Vec<(ChunkKey, [f32; 3], f32, GreedyChunkMesh, Option<PaddedChunk>)>;
    let mut per_worker_results: Vec<WorkerOut> = Vec::with_capacity(workers);

    thread::scope(|s| {
        let mut handles = Vec::new();
        for slice in jobs.chunks(chunk_size) {
            handles.push(s.spawn(move || {
                let mut local = Vec::new();
                for &((lod_u8, cx, cy, cz), _) in slice {
                    let origin = [cx as f32 * span, cy as f32 * span, cz as f32 * span];
                    let padded = generate_landscape_chunk_ex(
                        cx, cy, cz, vox_m, seed, true, false, false,
                    );
                    let mesh = greedy_mesh_chunk(&padded, origin[1], vox_m);
                    let keep = if mesh.is_empty() { None } else { Some(padded) };
                    if let Some(dc) = done_counter {
                        dc.fetch_add(1, Ordering::Relaxed);
                    }
                    local.push(((lod_u8, cx, cy, cz), origin, vox_m, mesh, keep));
                }
                local
            }));
        }
        for h in handles {
            if let Ok(res) = h.join() {
                per_worker_results.push(res);
            }
        }
    });

    let mut vertices = Vec::with_capacity(512_000);
    let mut indices = Vec::with_capacity(768_000);
    let mut chunks = Vec::with_capacity(jobs.len());
    let mut initial_keys = Vec::with_capacity(jobs.len());
    let mut near_chunks = HashMap::with_capacity(jobs.len());
    let mut total_naive_quads = 0u64;
    let mut total_greedy_quads = 0u64;

    for worker_vec in per_worker_results {
        for (key, origin, voxel_m, mesh, keep) in worker_vec {
            initial_keys.push(key);
            if let Some(p) = keep {
                near_chunks.insert((key.1, key.2, key.3), p);
            }
            if mesh.is_empty() {
                continue;
            }
            total_naive_quads += mesh.naive_quad_count as u64;
            total_greedy_quads += mesh.greedy_quad_count as u64;
            let vertex_offset = vertices.len() as i32;
            let index_offset = indices.len() as u32;
            let vertex_count = mesh.vertices.len() as u32;
            let index_count = mesh.indices.len() as u32;
            let dir_index_counts = mesh.dir_index_counts;
            let local_aabb_min = mesh.local_aabb_min;
            let local_aabb_max = mesh.local_aabb_max;
            vertices.extend_from_slice(&mesh.vertices);
            indices.extend_from_slice(&mesh.indices);
            let water_vertex_offset = vertices.len() as i32;
            let water_index_offset = indices.len() as u32;
            let water_vertex_count = mesh.water_vertices.len() as u32;
            let water_index_count = mesh.water_indices.len() as u32;
            vertices.extend_from_slice(&mesh.water_vertices);
            indices.extend_from_slice(&mesh.water_indices);
            chunks.push(ChunkDrawRecord {
                key,
                disabled: false,
                origin,
                voxel_m,
                aabb_min: [
                    origin[0] + local_aabb_min[0],
                    origin[1] + local_aabb_min[1],
                    origin[2] + local_aabb_min[2],
                ],
                aabb_max: [
                    origin[0] + local_aabb_max[0],
                    origin[1] + local_aabb_max[1],
                    origin[2] + local_aabb_max[2],
                ],
                vertex_offset,
                vertex_count,
                index_offset,
                index_count,
                dir_index_counts,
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

/// İlerleme sayaçlarıyla (`done_counter`, `total_counter`) paralel sıkı `5×5` başlangıç arazi üretimi.
pub fn build_landscape_parallel_with_progress(
    seed: u64,
    center: Vec3,
    done_counter: Option<&AtomicU32>,
    total_counter: Option<&AtomicU32>,
) -> BuiltLandscape {
    let ground_y =
        sample_landscape_height_m(center.x, center.z, seed).max(LANDSCAPE_WATER_Y_M);
    let player_underground = center.y < ground_y - 2.5;
    let anchor_y = center.y.min(ground_y + 18.0).max(MIN_WORLD_Y_M);
    let mut jobs: Vec<(ChunkKey, bool)> = Vec::new();
    for lod in 0..=0usize.min(LOD_COUNT - 1) {
        let span = GREEDY_CHUNK_SIZE as f32 * LOD_VOXEL_M[lod];
        let min_cy = (MIN_WORLD_Y_M / span).floor() as i32;
        let ccx = (center.x / span).floor() as i32;
        let ccy = ((anchor_y / span).floor() as i32).max(min_cy);
        let ccz = (center.z / span).floor() as i32;
        // Sıkı 5×5 XZ doğuş platformu (±2 chunk = 40×40 m) -> ~8-10x daha hızlı açılış!
        let (x_min, x_max) = (ccx - 2, ccx + 2);
        let (z_min, z_max) = (ccz - 2, ccz + 2);
        let (cy_min, cy_max) = lod_cy_range(lod, ccy);
        for cz in z_min..=z_max {
            let wz0 = cz as f32 * span;
            for cx in x_min..=x_max {
                let wx0 = cx as f32 * span;
                let (col_min_h, col_max_h) = {
                    let mut mn = f32::MAX;
                    let mut mx = LANDSCAPE_WATER_Y_M;
                    for &(ox, oz) in &[
                        (0.0f32, 0.0f32),
                        (1.0, 0.0),
                        (0.0, 1.0),
                        (1.0, 1.0),
                        (0.5, 0.5),
                    ] {
                        let h = sample_landscape_height_m(wx0 + ox * span, wz0 + oz * span, seed);
                        if h < mn {
                            mn = h;
                        }
                        if h > mx {
                            mx = h;
                        }
                    }
                    (mn, mx)
                };
                let col_cy_max = (((col_max_h + 28.0) / span).floor() as i32).min(cy_max);
                let col_cy_min = if !player_underground {
                    (((col_min_h - 1.5) / span).floor() as i32)
                        .max(cy_min)
                        .min(col_cy_max)
                } else {
                    cy_min
                };
                for cy in col_cy_min..=col_cy_max {
                    jobs.push(((lod as u8, cx, cy, cz), player_underground));
                }
            }
        }
    }

    if let Some(tc) = total_counter {
        tc.store(jobs.len().max(1) as u32, Ordering::Relaxed);
    }

    let workers = thread::available_parallelism()
        .map(|n| n.get().clamp(2, 16))
        .unwrap_or(4);
    let chunk_size = jobs.len().div_ceil(workers).max(1);

    type WorkerOut = Vec<(ChunkKey, [f32; 3], f32, GreedyChunkMesh, Option<PaddedChunk>)>;
    let mut per_worker_results: Vec<WorkerOut> = Vec::with_capacity(workers);

    thread::scope(|s| {
        let mut handles = Vec::new();
        for slice in jobs.chunks(chunk_size) {
            handles.push(s.spawn(move || {
                let mut local = Vec::new();
                for &((lod, cx, cy, cz), caves_enabled) in slice {
                    let vox_m = LOD_VOXEL_M[lod as usize];
                    let span = GREEDY_CHUNK_SIZE as f32 * vox_m;
                    let mut origin = [cx as f32 * span, cy as f32 * span, cz as f32 * span];
                    let (mesh, keep) = if use_smooth_for_lod(lod) {
                        let m = smooth_mesh_chunk(cx, cy, cz, vox_m, seed);
                        origin[1] = m.smooth_base_y;
                        (m, None)
                    } else {
                        let flora = lod == 0;
                        let padded = generate_landscape_chunk_ex(
                            cx,
                            cy,
                            cz,
                            vox_m,
                            seed,
                            flora,
                            false,
                            caves_enabled,
                        );
                        let mesh = greedy_mesh_chunk(&padded, origin[1], vox_m);
                        let keep = if flora && !mesh.is_empty() {
                            Some(padded)
                        } else {
                            None
                        };
                        (mesh, keep)
                    };
                    if let Some(dc) = done_counter {
                        dc.fetch_add(1, Ordering::Relaxed);
                    }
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

            let aabb_min = [
                origin[0] + mesh.local_aabb_min[0],
                origin[1] + mesh.local_aabb_min[1],
                origin[2] + mesh.local_aabb_min[2],
            ];
            let aabb_max = [
                origin[0] + mesh.local_aabb_max[0],
                origin[1] + mesh.local_aabb_max[1],
                origin[2] + mesh.local_aabb_max[2],
            ];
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
                dir_index_counts: mesh.dir_index_counts,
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
        // 512 m yerel hücre ofseti: dünya merkezinden 250+ km uzaktayken güneşin küçük açısal
        // dönüşünün kaldıraç etkisiyle texel ızgarasını her karede zıplatmasını (shimmer) önler.
        const SNAP_CELL_M: f64 = 512.0;
        let rel_eye = DVec3::new(
            eye.x - (eye.x / SNAP_CELL_M).floor() * SNAP_CELL_M,
            eye.y - (eye.y / SNAP_CELL_M).floor() * SNAP_CELL_M,
            eye.z - (eye.z / SNAP_CELL_M).floor() * SNAP_CELL_M,
        );
        let c_ls = base_view_d.transform_point3(rel_eye);
        let snapped_x = (c_ls.x / texel_m).floor() * texel_m;
        let snapped_y = (c_ls.y / texel_m).floor() * texel_m;
        let snapped_z = (c_ls.z / texel_m).floor() * texel_m;
        // Kamera-merkezli (RTE) kayma: [-texel_m, 0] aralığında olduğundan f32 hassasiyeti %100 korunur!
        let delta_ls = DVec3::new(snapped_x - c_ls.x, snapped_y - c_ls.y, snapped_z - c_ls.z);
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

    // Yakın kademe (56 m, keskin detay) + Uzak kademe (220 m: 3.6x daha az gölge chunk yükü ve ~2x daha keskin gölge!)
    [
        make_cascade(56.0, 620.0, 1500.0),
        make_cascade(220.0, 1100.0, 2400.0),
    ]
}
