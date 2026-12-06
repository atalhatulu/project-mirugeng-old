//! Pürüzsüz (smooth) sürekli yükseklik ağı mesher'ı (`MIRUGENG_SMOOTH=1`).

use std::sync::OnceLock;

use crate::greedy_mesher::{
    compute_local_aabb, material_color_rgba, smooth_y_step, GreedyChunkMesh, VoxelVertex,
    GREEDY_CHUNK_SIZE, LANDSCAPE_WATER_Y_M,
};
use crate::material;
use crate::terrain_noise::{biome_surface_rgba, sample_landscape_height_m};

static SMOOTH_ENABLED: OnceLock<bool> = OnceLock::new();

#[inline]
pub fn use_smooth_for_lod(_lod: u8) -> bool {
    *SMOOTH_ENABLED.get_or_init(|| std::env::var("MIRUGENG_SMOOTH").is_ok())
}

/// Geriye dönük uyumluluk yardımcısı (`MIRUGENG_SMOOTH=1`).
#[inline]
pub fn smooth_terrain_enabled() -> bool {
    *SMOOTH_ENABLED.get_or_init(|| std::env::var("MIRUGENG_SMOOTH").is_ok())
}

/// Kare bloklar yerine tam pürüzsüz sürekli yükseklik ağı + yumuşak normalli dağ/vadi/su üretir.
/// Not: Her `(cx, cz)` sütunu için yalnızca `cy == 0` üzerinde tek parça tam yükseklik yüzeyi üretir (sıfır dikey kesik!).
pub fn smooth_mesh_chunk(
    cx: i32,
    cy: i32,
    cz: i32,
    voxel_m: f32,
    seed: u64,
) -> GreedyChunkMesh {
    let mut out = GreedyChunkMesh::default();
    if cy != 0 {
        return out;
    }
    let chunk_m = GREEDY_CHUNK_SIZE as f32 * voxel_m;
    let base_x = cx as f32 * chunk_m;
    let base_z = cz as f32 * chunk_m;

    const G: usize = GREEDY_CHUNK_SIZE + 1; // 33x33 köşe ızgarası
    let mut heights = [0.0f32; G * G];
    let mut min_h = f32::MAX;
    for gz in 0..G {
        let wz = base_z + gz as f32 * voxel_m;
        for gx in 0..G {
            let wx = base_x + gx as f32 * voxel_m;
            let h = sample_landscape_height_m(wx, wz, seed);
            heights[gx + gz * G] = h;
            if h < min_h {
                min_h = h;
            }
        }
    }

    // İnce LOD sınır eteği + LOD-uyarlı dikey adım (`smooth_y_step`)
    let y_step = smooth_y_step(voxel_m);
    let skirt_drop = (voxel_m * 0.85).clamp(0.5, 4.0);
    let smooth_base_y = (min_h - skirt_drop).floor().max(0.0);
    out.smooth_base_y = smooth_base_y;

    out.vertices.reserve(G * G + 4 * G);
    out.indices.reserve(GREEDY_CHUNK_SIZE * GREEDY_CHUNK_SIZE * 6 + 4 * GREEDY_CHUNK_SIZE * 6);

    let step_n = voxel_m.max(0.25);
    for gz in 0..G {
        let wz = base_z + gz as f32 * voxel_m;
        for gx in 0..G {
            let wx = base_x + gx as f32 * voxel_m;
            let h = heights[gx + gz * G];
            let hx_l = if gx > 0 {
                heights[(gx - 1) + gz * G]
            } else {
                sample_landscape_height_m(wx - step_n, wz, seed)
            };
            let hx_r = if gx + 1 < G {
                heights[(gx + 1) + gz * G]
            } else {
                sample_landscape_height_m(wx + step_n, wz, seed)
            };
            let hz_d = if gz > 0 {
                heights[gx + (gz - 1) * G]
            } else {
                sample_landscape_height_m(wx, wz - step_n, seed)
            };
            let hz_u = if gz + 1 < G {
                heights[gx + (gz + 1) * G]
            } else {
                sample_landscape_height_m(wx, wz + step_n, seed)
            };
            let dhx = (hx_r - hx_l) / (2.0 * step_n);
            let dhz = (hz_u - hz_d) / (2.0 * step_n);
            let inv_len = 1.0 / (dhx * dhx + 1.0 + dhz * dhz).sqrt();
            let nx = -dhx * inv_len;
            let nz = -dhz * inv_len;
            let slope = dhx.abs() + dhz.abs();

            // Dünya iklim ve biyom haritasına göre renk (kutup, tundra, tayga, ılıman, savan, çöl, yağmur ormanı, Alp!)
            let rgba = biome_surface_rgba(wx, wz, h, slope, seed);
            let ao_high = slope < 1.25;
            out.vertices.push(VoxelVertex::pack_smooth(
                gx as u32,
                gz as u32,
                h - smooth_base_y,
                y_step,
                nx,
                nz,
                ao_high,
                rgba,
            ));
        }
    }

    for gz in 0..GREEDY_CHUNK_SIZE {
        for gx in 0..GREEDY_CHUNK_SIZE {
            let v00 = (gz * G + gx) as u32;
            let v10 = v00 + 1;
            let v01 = ((gz + 1) * G + gx) as u32;
            let v11 = v01 + 1;
            out.indices.extend_from_slice(&[v00, v11, v10, v00, v01, v11]);
        }
    }

    // İnce LOD sınır eteği (dev dikey duvar değil, yalnızca kademe çatlağını kapatan ince etek!)
    let mut add_skirt = |edge_coords: &[(usize, usize)]| {
        let base_skirt = out.vertices.len() as u32;
        for &(gx, gz) in edge_coords {
            let top = out.vertices[gz * G + gx];
            let h = (heights[gx + gz * G] - skirt_drop).max(0.0);
            let rgba = top.color_rgba.to_le_bytes();
            out.vertices.push(VoxelVertex::pack_smooth(
                gx as u32,
                gz as u32,
                h - smooth_base_y,
                y_step,
                0.0,
                0.0,
                false,
                rgba,
            ));
        }
        for i in 0..GREEDY_CHUNK_SIZE {
            let (gx0, gz0) = edge_coords[i];
            let (gx1, gz1) = edge_coords[i + 1];
            let t0 = (gz0 * G + gx0) as u32;
            let t1 = (gz1 * G + gx1) as u32;
            let b0 = base_skirt + i as u32;
            let b1 = base_skirt + i as u32 + 1;
            // Dışa bakan CCW sargılama -> LOD 1 <-> LOD 2 sınırındaki beyaz gökyüzü noktalarını %100 kapatır!
            out.indices.extend_from_slice(&[t0, t1, b1, t0, b1, b0]);
        }
    };
    let e_north: Vec<(usize, usize)> = (0..G).map(|x| (x, 0)).collect();
    let e_south: Vec<(usize, usize)> = (0..G).rev().map(|x| (x, G - 1)).collect();
    let e_west: Vec<(usize, usize)> = (0..G).rev().map(|z| (0, z)).collect();
    let e_east: Vec<(usize, usize)> = (0..G).map(|z| (G - 1, z)).collect();
    add_skirt(&e_north);
    add_skirt(&e_south);
    add_skirt(&e_west);
    add_skirt(&e_east);

    // Su yüzeyi: yalnızca gerçekten su altında kalan hücrelere çiz (tepeden gri su üçgeni taşmaz!)
    if min_h < LANDSCAPE_WATER_Y_M {
        let mut wrgba = material_color_rgba(material::WATER, LANDSCAPE_WATER_Y_M, 2);
        wrgba[3] |= crate::greedy_mesher::smooth_mat_code(material::WATER) << 4;
        for gz in 0..GREEDY_CHUNK_SIZE {
            for gx in 0..GREEDY_CHUNK_SIZE {
                let h00 = heights[gx + gz * G];
                let h10 = heights[(gx + 1) + gz * G];
                let h01 = heights[gx + (gz + 1) * G];
                let h11 = heights[(gx + 1) + (gz + 1) * G];
                if h00 < LANDSCAPE_WATER_Y_M
                    || h10 < LANDSCAPE_WATER_Y_M
                    || h01 < LANDSCAPE_WATER_Y_M
                    || h11 < LANDSCAPE_WATER_Y_M
                {
                    let base = out.water_vertices.len() as u32;
                    let x0 = gx as u32;
                    let z0 = gz as u32;
                    let water_local_y = (LANDSCAPE_WATER_Y_M - smooth_base_y).max(0.0);
                    out.water_vertices.push(VoxelVertex::pack_smooth(
                        x0,
                        z0,
                        water_local_y,
                        y_step,
                        0.0,
                        0.0,
                        true,
                        wrgba,
                    ));
                    out.water_vertices.push(VoxelVertex::pack_smooth(
                        x0 + 1,
                        z0,
                        water_local_y,
                        y_step,
                        0.0,
                        0.0,
                        true,
                        wrgba,
                    ));
                    out.water_vertices.push(VoxelVertex::pack_smooth(
                        x0 + 1,
                        z0 + 1,
                        water_local_y,
                        y_step,
                        0.0,
                        0.0,
                        true,
                        wrgba,
                    ));
                    out.water_vertices.push(VoxelVertex::pack_smooth(
                        x0,
                        z0 + 1,
                        water_local_y,
                        y_step,
                        0.0,
                        0.0,
                        true,
                        wrgba,
                    ));
                    out.water_indices.extend_from_slice(&[
                        base,
                        base + 2,
                        base + 1,
                        base,
                        base + 3,
                        base + 2,
                    ]);
                }
            }
        }
    }

    out.naive_quad_count = (GREEDY_CHUNK_SIZE * GREEDY_CHUNK_SIZE) as u32;
    out.greedy_quad_count = (GREEDY_CHUNK_SIZE * GREEDY_CHUNK_SIZE) as u32;
    let (bmin, bmax) = compute_local_aabb(&out.vertices, &out.water_vertices, voxel_m);
    out.local_aabb_min = bmin;
    out.local_aabb_max = bmax;
    out
}
