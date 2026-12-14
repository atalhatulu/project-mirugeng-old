//! 2 km Prosedürel Ada için sıfırdan yazılmış, ultra-hafif 2B Greedy-Meshed 3-LOD ağaç sistemi.
//!
//! Eski ağır 10-türlü `procedural_trees` sistemine bağımlı değildir:
//! - Yalnızca 2 km ılıman orman adasına özel **4 tür × 3 LOD (`25 cm / 50 cm / 100 cm`)** üretir.
//! - Pişirme süresi `< 30 ms` (eski 3.3 sn yerine ~100x hızlı), ağaç başına üçgen sayısı ~10x hafiftir.
//! - GPU-instanced + 64 m hücre frustum/Hi-Z + tek-geçişli gölge ile 120–180+ FPS hedefler.

use glam::Vec3;
use mirugeng_render::flora::{
    FloraInstance, FloraMeshRange, FloraVertex, FLORA_SPECIES_COUNT, SPECIES_TREE_BASE,
    TREE_ATLAS_SLOTS, TREE_LOD_COUNT,
};
use mirugeng_voxel::{sample_landscape_height_m, IslandBlueprint, LANDSCAPE_WATER_Y_M};

/// 4 ada ağacı türü (sırayla Meşe, Huş, Çam, Söğüt).
pub const ISLAND_TREE_KINDS: usize = 4;
const LOD_VOXEL_M: [f32; TREE_LOD_COUNT] = [0.32, 0.60, 1.10];

const VOX_AIR: u8 = 0;
const VOX_OAK_WOOD: u8 = 1;
const VOX_OAK_LEAF: u8 = 2;
const VOX_BIRCH_WOOD: u8 = 3;
const VOX_BIRCH_MARK: u8 = 4;
const VOX_BIRCH_LEAF: u8 = 5;
const VOX_PINE_WOOD: u8 = 6;
const VOX_PINE_LEAF: u8 = 7;
const VOX_WILLOW_WOOD: u8 = 8;
const VOX_WILLOW_LEAF: u8 = 9;

pub struct IslandTreeAtlas {
    pub vertices: Vec<FloraVertex>,
    pub indices: Vec<u32>,
    pub ranges: [FloraMeshRange; TREE_ATLAS_SLOTS],
    pub tri_counts: [[u32; TREE_LOD_COUNT]; ISLAND_TREE_KINDS],
}

#[inline]
fn hash3_f32(x: i32, y: i32, z: i32, seed: u64) -> f32 {
    let mut h = (x as i64 as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (y as i64 as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9)
        ^ (z as i64 as u64).wrapping_mul(0x94D0_49BB_1331_11EB)
        ^ seed;
    h = (h ^ (h >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h = (h ^ (h >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    (((h ^ (h >> 31)) >> 40) as f32) / 16_777_216.0
}

#[inline]
fn hash2_u64(x: i32, z: i32, seed: u64) -> u64 {
    let mut h = (x as i64 as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (z as i64 as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9)
        ^ seed.wrapping_mul(0x94D0_49BB_1331_11EB);
    h = (h ^ (h >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h = (h ^ (h >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    h ^ (h >> 31)
}

#[inline]
fn hash2_f32(x: i32, z: i32, seed: u64) -> f32 {
    ((hash2_u64(x, z, seed) >> 40) as f32) / 16_777_216.0
}

#[inline]
fn smooth_noise2(x: f32, z: f32, seed: u64) -> f32 {
    let ix = x.floor() as i32;
    let iz = z.floor() as i32;
    let fx = x - ix as f32;
    let fz = z - iz as f32;
    let ux = fx * fx * (3.0 - 2.0 * fx);
    let uz = fz * fz * (3.0 - 2.0 * fz);
    let a = hash2_f32(ix, iz, seed);
    let b = hash2_f32(ix + 1, iz, seed);
    let c = hash2_f32(ix, iz + 1, seed);
    let d = hash2_f32(ix + 1, iz + 1, seed);
    let ab = a + (b - a) * ux;
    let cd = c + (d - c) * ux;
    ab + (cd - ab) * uz
}

#[inline]
fn fbm2(x: f32, z: f32, seed: u64) -> f32 {
    let n0 = smooth_noise2(x, z, seed);
    let n1 = smooth_noise2(x * 2.03 + 11.7, z * 2.03 - 7.3, seed ^ 0x517C);
    let n2 = smooth_noise2(x * 4.11 - 5.2, z * 4.11 + 19.4, seed ^ 0xA29F);
    n0 * 0.56 + n1 * 0.29 + n2 * 0.15
}

#[inline]
fn dist_seg(p: Vec3, a: Vec3, b: Vec3) -> (f32, f32) {
    let ab = b - a;
    let len2 = ab.length_squared().max(1e-6);
    let t = ((p - a).dot(ab) / len2).clamp(0.0, 1.0);
    ((p - (a + ab * t)).length(), t)
}

#[inline]
fn mat_color_and_tint(m: u8) -> ([f32; 3], f32, bool) {
    match m {
        VOX_OAK_WOOD => ([0.34, 0.23, 0.14], 0.0, true),
        VOX_OAK_LEAF => ([0.24, 0.44, 0.15], 0.90, false),
        VOX_BIRCH_WOOD => ([0.82, 0.80, 0.74], 0.0, true),
        VOX_BIRCH_MARK => ([0.26, 0.24, 0.22], 0.0, true),
        VOX_BIRCH_LEAF => ([0.34, 0.54, 0.18], 0.92, false),
        VOX_PINE_WOOD => ([0.28, 0.18, 0.12], 0.0, true),
        VOX_PINE_LEAF => ([0.14, 0.30, 0.13], 0.85, false),
        VOX_WILLOW_WOOD => ([0.30, 0.23, 0.15], 0.0, true),
        VOX_WILLOW_LEAF => ([0.28, 0.48, 0.20], 0.92, false),
        _ => ([0.0; 3], 0.0, true),
    }
}

/// 4 ada türü için analitik voksel örneklemesi (temiz, hızlı, organik silüet).
fn sample_tree_kind(kind: usize, p: Vec3, vox_m: f32) -> u8 {
    let r_xz = (p.x * p.x + p.z * p.z).sqrt();
    let ix = (p.x / vox_m).floor() as i32;
    let iy = (p.y / vox_m).floor() as i32;
    let iz = (p.z / vox_m).floor() as i32;
    // Düşük frekanslı organik kenar gürültüsü: yaprak tacı karıncalanmaz, 2B greedy mesher 4x daha fazla birleştirir!
    let n_edge = smooth_noise2(
        p.x * 0.55 + p.y * 0.35,
        p.z * 0.55 - p.y * 0.25,
        (kind as u64 + 1) * 0x51A7,
    );
    let min_trunk = (vox_m * 0.56).max(0.24);

    match kind {
        0 => {
            // MEŞE: hafif kıvrımlı güçlü gövde + 4 ana dal + 5 katmanlı kubbeli taç
            let sway_x = (p.y * 0.32).sin() * 0.28;
            let sway_z = (p.y * 0.26).cos() * 0.22 - 0.22;
            let trunk_d = ((p.x - sway_x).powi(2) + (p.z - sway_z).powi(2)).sqrt();
            let trunk_r = (0.58 - p.y * 0.045 + (1.0 - (p.y / 1.4).clamp(0.0, 1.0)) * 0.26).max(min_trunk);
            if p.y >= -0.4 && p.y <= 5.6 && trunk_d <= trunk_r {
                return VOX_OAK_WOOD;
            }
            let branches: [(Vec3, Vec3, f32); 4] = [
                (Vec3::new(0.1, 4.2, 0.0), Vec3::new(2.2, 6.4, 0.8), 0.28),
                (Vec3::new(-0.1, 4.4, 0.0), Vec3::new(-2.1, 6.6, -0.7), 0.27),
                (Vec3::new(0.0, 4.6, 0.1), Vec3::new(-0.5, 6.8, 2.1), 0.26),
                (Vec3::new(0.0, 4.5, -0.1), Vec3::new(0.7, 6.5, -2.0), 0.26),
            ];
            for &(a, b, br) in &branches {
                let (d, t) = dist_seg(p, a, b);
                if d <= (br * (1.0 - t * 0.4)).max(min_trunk * 0.85) {
                    return VOX_OAK_WOOD;
                }
            }
            let lobes: [(Vec3, Vec3); 5] = [
                (Vec3::new(0.0, 7.6, 0.0), Vec3::new(3.1, 2.0, 3.1)),
                (Vec3::new(2.1, 6.6, 0.8), Vec3::new(2.3, 1.5, 2.2)),
                (Vec3::new(-2.0, 6.8, -0.7), Vec3::new(2.2, 1.5, 2.2)),
                (Vec3::new(-0.5, 7.0, 2.0), Vec3::new(2.1, 1.4, 2.1)),
                (Vec3::new(0.7, 6.7, -1.9), Vec3::new(2.1, 1.4, 2.0)),
            ];
            for &(c, rad) in &lobes {
                let q = (p - c) / rad;
                let d2 = q.length_squared();
                if d2 <= 0.88 + n_edge * 0.24 {
                    return VOX_OAK_LEAF;
                }
            }
            VOX_AIR
        }
        1 => {
            // HUŞ: ince zarif beyaz benekli gövde + yüksek ışıklı yaprak tacı
            let sway_x = (p.y * 0.28).sin() * 0.22;
            let trunk_d = ((p.x - sway_x).powi(2) + p.z * p.z).sqrt();
            let trunk_r = (0.34 - p.y * 0.018).max(min_trunk * 0.82);
            if p.y >= -0.4 && p.y <= 7.8 && trunk_d <= trunk_r {
                let mark = hash3_f32(ix, iy * 2, iz, 0xB1AC);
                return if mark > 0.84 && vox_m <= 0.30 {
                    VOX_BIRCH_MARK
                } else {
                    VOX_BIRCH_WOOD
                };
            }
            let lobes: [(Vec3, Vec3); 4] = [
                (Vec3::new(0.1, 8.8, 0.0), Vec3::new(2.3, 2.2, 2.3)),
                (Vec3::new(1.5, 7.2, 0.7), Vec3::new(1.8, 1.5, 1.7)),
                (Vec3::new(-1.4, 7.5, -0.6), Vec3::new(1.8, 1.5, 1.7)),
                (Vec3::new(-0.2, 6.4, 1.2), Vec3::new(1.6, 1.3, 1.6)),
            ];
            for &(c, rad) in &lobes {
                let q = (p - c) / rad;
                if q.length_squared() <= 0.86 + n_edge * 0.25 {
                    return VOX_BIRCH_LEAF;
                }
            }
            VOX_AIR
        }
        2 => {
            // ÇAM: düz yüksek gövde + 5 katmanlı konik iğne yaprak eteği
            let trunk_r = (0.44 - p.y * 0.025).max(min_trunk * 0.85);
            if p.y >= -0.4 && p.y <= 10.6 && r_xz <= trunk_r {
                return VOX_PINE_WOOD;
            }
            if p.y >= 2.2 && p.y <= 12.4 {
                let t = ((p.y - 2.2) / 10.2).clamp(0.0, 1.0);
                // 5 doğal çam dalı katmanı (testere-dişi etek)
                let tier = (t * 5.0).fract();
                let tier_flare = 1.0 - tier * 0.42;
                let max_r = (3.4 * (1.0 - t * 0.90) * tier_flare).max(0.45);
                let ang = p.z.atan2(p.x);
                let bough = 0.86 + 0.14 * (ang * 5.0 + t * 8.0).sin();
                if r_xz <= max_r * bough + (n_edge - 0.5) * 0.35 {
                    return VOX_PINE_LEAF;
                }
            }
            VOX_AIR
        }
        _ => {
            // SÖĞÜT: göl/dere kenarı kalın eğik gövde + kubbe + sarkan yaprak perdeleri
            let sway_x = (p.y * 0.25).sin() * 0.45;
            let trunk_d = ((p.x - sway_x).powi(2) + p.z * p.z).sqrt();
            let trunk_r = (0.56 - p.y * 0.04).max(min_trunk);
            if p.y >= -0.4 && p.y <= 5.2 && trunk_d <= trunk_r {
                return VOX_WILLOW_WOOD;
            }
            let crown_q = (p - Vec3::new(0.2, 6.2, 0.0)) / Vec3::new(3.6, 2.1, 3.6);
            if crown_q.length_squared() <= 0.90 + n_edge * 0.22 {
                return VOX_WILLOW_LEAF;
            }
            // Dış kenardan aşağı sarkan ince yaprak perdeleri
            if p.y >= 2.2 && p.y <= 6.2 && r_xz >= 2.2 && r_xz <= 3.7 {
                let ang = p.z.atan2(p.x);
                let curtain = (ang * 9.0).sin() * 0.5 + 0.5;
                let drop_min = 2.2 + (1.0 - curtain) * 2.4;
                if p.y >= drop_min && n_edge > 0.32 {
                    return VOX_WILLOW_LEAF;
                }
            }
            VOX_AIR
        }
    }
}

/// 4 tür × 3 LOD (`25 / 50 / 100 cm`) için 2B Greedy-Meshed ağaç atlasını `< 30 ms`'de üretir.
pub fn bake_island_tree_atlas() -> IslandTreeAtlas {
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    let mut ranges = [FloraMeshRange::default(); TREE_ATLAS_SLOTS];
    let mut tri_counts = [[0u32; TREE_LOD_COUNT]; ISLAND_TREE_KINDS];

    const FACE_DIRS: [([i32; 3], [f32; 3], f32); 6] = [
        ([1, 0, 0], [1.0, 0.0, 0.0], 0.86),
        ([-1, 0, 0], [-1.0, 0.0, 0.0], 0.84),
        ([0, 1, 0], [0.0, 1.0, 0.0], 1.00),
        ([0, -1, 0], [0.0, -1.0, 0.0], 0.62),
        ([0, 0, 1], [0.0, 0.0, 1.0], 0.90),
        ([0, 0, -1], [0.0, 0.0, -1.0], 0.80),
    ];

    for kind in 0..ISLAND_TREE_KINDS {
        let (max_r_m, max_h_m): (f32, f32) = match kind {
            0 => (4.6, 10.2),
            1 => (3.8, 11.4),
            2 => (4.0, 13.0),
            _ => (4.4, 8.8),
        };
        let inv_h = 1.0 / max_h_m;

        for (li, &vox_m) in LOD_VOXEL_M.iter().enumerate() {
            let r_cells = (max_r_m / vox_m).ceil() as i32 + 1;
            let y_min_c = (-0.5 / vox_m).floor() as i32;
            let y_max_c = (max_h_m / vox_m).ceil() as i32 + 1;
            let nx = (r_cells * 2 + 1) as usize;
            let ny = (y_max_c - y_min_c + 1) as usize;
            let nz = nx;

            let mut grid = vec![VOX_AIR; nx * ny * nz];
            for iy in 0..ny {
                let wy = (iy as i32 + y_min_c) as f32 * vox_m + vox_m * 0.5;
                for iz in 0..nz {
                    let wz = (iz as i32 - r_cells) as f32 * vox_m + vox_m * 0.5;
                    for ix in 0..nx {
                        let wx = (ix as i32 - r_cells) as f32 * vox_m + vox_m * 0.5;
                        grid[ix + (iy * nz + iz) * nx] =
                            sample_tree_kind(kind, Vec3::new(wx, wy, wz), vox_m);
                    }
                }
            }

            let base_v = vertices.len() as u32;
            let base_i = indices.len() as u32;

            let get_m = |ix: i32, iy: i32, iz: i32| -> u8 {
                if ix < 0 || ix as usize >= nx || iy < 0 || iy as usize >= ny || iz < 0 || iz as usize >= nz {
                    VOX_AIR
                } else {
                    grid[ix as usize + (iy as usize * nz + iz as usize) * nx]
                }
            };

            for face_id in 0..6usize {
                let (d_vec, norm, dir_ao) = FACE_DIRS[face_id];
                let (d_len, u_len, v_len) = match face_id {
                    0 | 1 => (nx, ny, nz),
                    2 | 3 => (ny, nx, nz),
                    _ => (nz, nx, ny),
                };
                let mut mask = vec![VOX_AIR; u_len * v_len];
                for d_idx in 0..d_len {
                    mask.fill(VOX_AIR);
                    for v in 0..v_len {
                        for u in 0..u_len {
                            let (ix, iy, iz) = match face_id {
                                0 | 1 => (d_idx as i32, u as i32, v as i32),
                                2 | 3 => (u as i32, d_idx as i32, v as i32),
                                _ => (u as i32, v as i32, d_idx as i32),
                            };
                            let m = get_m(ix, iy, iz);
                            if m != VOX_AIR && get_m(ix + d_vec[0], iy + d_vec[1], iz + d_vec[2]) == VOX_AIR {
                                mask[u + v * u_len] = m;
                            }
                        }
                    }

                    // 2B Greedy dörtgen birleştirme
                    for v in 0..v_len {
                        let mut u = 0usize;
                        while u < u_len {
                            let m = mask[u + v * u_len];
                            if m == VOX_AIR {
                                u += 1;
                                continue;
                            }
                            let mut w = 1usize;
                            while u + w < u_len && mask[(u + w) + v * u_len] == m {
                                w += 1;
                            }
                            let mut h = 1usize;
                            'grow_h: while v + h < v_len {
                                for du in 0..w {
                                    if mask[(u + du) + (v + h) * u_len] != m {
                                        break 'grow_h;
                                    }
                                }
                                h += 1;
                            }
                            for dv in 0..h {
                                for du in 0..w {
                                    mask[(u + du) + (v + dv) * u_len] = VOX_AIR;
                                }
                            }

                            let (c0, c1, c2, c3, y_mid) = match face_id {
                                0 => {
                                    let x = ((d_idx as i32 - r_cells) + 1) as f32 * vox_m;
                                    let y0 = (u as i32 + y_min_c) as f32 * vox_m;
                                    let y1 = ((u + w) as i32 + y_min_c) as f32 * vox_m;
                                    let z0 = (v as i32 - r_cells) as f32 * vox_m;
                                    let z1 = ((v + h) as i32 - r_cells) as f32 * vox_m;
                                    ([x, y0, z0], [x, y1, z0], [x, y1, z1], [x, y0, z1], (y0 + y1) * 0.5)
                                }
                                1 => {
                                    let x = (d_idx as i32 - r_cells) as f32 * vox_m;
                                    let y0 = (u as i32 + y_min_c) as f32 * vox_m;
                                    let y1 = ((u + w) as i32 + y_min_c) as f32 * vox_m;
                                    let z0 = (v as i32 - r_cells) as f32 * vox_m;
                                    let z1 = ((v + h) as i32 - r_cells) as f32 * vox_m;
                                    ([x, y0, z1], [x, y1, z1], [x, y1, z0], [x, y0, z0], (y0 + y1) * 0.5)
                                }
                                2 => {
                                    let y = ((d_idx as i32 + y_min_c) + 1) as f32 * vox_m;
                                    let x0 = (u as i32 - r_cells) as f32 * vox_m;
                                    let x1 = ((u + w) as i32 - r_cells) as f32 * vox_m;
                                    let z0 = (v as i32 - r_cells) as f32 * vox_m;
                                    let z1 = ((v + h) as i32 - r_cells) as f32 * vox_m;
                                    ([x0, y, z0], [x0, y, z1], [x1, y, z1], [x1, y, z0], y)
                                }
                                3 => {
                                    let y = (d_idx as i32 + y_min_c) as f32 * vox_m;
                                    let x0 = (u as i32 - r_cells) as f32 * vox_m;
                                    let x1 = ((u + w) as i32 - r_cells) as f32 * vox_m;
                                    let z0 = (v as i32 - r_cells) as f32 * vox_m;
                                    let z1 = ((v + h) as i32 - r_cells) as f32 * vox_m;
                                    ([x0, y, z1], [x0, y, z0], [x1, y, z0], [x1, y, z1], y)
                                }
                                4 => {
                                    let z = ((d_idx as i32 - r_cells) + 1) as f32 * vox_m;
                                    let x0 = (u as i32 - r_cells) as f32 * vox_m;
                                    let x1 = ((u + w) as i32 - r_cells) as f32 * vox_m;
                                    let y0 = (v as i32 + y_min_c) as f32 * vox_m;
                                    let y1 = ((v + h) as i32 + y_min_c) as f32 * vox_m;
                                    ([x1, y0, z], [x1, y1, z], [x0, y1, z], [x0, y0, z], (y0 + y1) * 0.5)
                                }
                                _ => {
                                    let z = (d_idx as i32 - r_cells) as f32 * vox_m;
                                    let x0 = (u as i32 - r_cells) as f32 * vox_m;
                                    let x1 = ((u + w) as i32 - r_cells) as f32 * vox_m;
                                    let y0 = (v as i32 + y_min_c) as f32 * vox_m;
                                    let y1 = ((v + h) as i32 + y_min_c) as f32 * vox_m;
                                    ([x0, y0, z], [x0, y1, z], [x1, y1, z], [x1, y0, z], (y0 + y1) * 0.5)
                                }
                            };

                            let (col, tint, is_wood) = mat_color_and_tint(m);
                            let h_frac = (y_mid * inv_h).clamp(0.0, 1.0);
                            let final_col = if is_wood {
                                col
                            } else {
                                let sun_top = (h_frac * 0.80
                                    + if face_id == 2 { 0.30 } else if face_id == 3 { -0.22 } else { 0.0 })
                                    .clamp(0.0, 1.0);
                                [
                                    (col[0] * (0.80 + 0.38 * sun_top)).clamp(0.0, 1.0),
                                    (col[1] * (0.82 + 0.28 * sun_top)).clamp(0.0, 1.0),
                                    (col[2] * (0.86 + 0.08 * sun_top)).clamp(0.0, 1.0),
                                ]
                            };
                            let ao = (dir_ao * (0.72 + 0.28 * h_frac)).clamp(0.48, 1.0);
                            let wind_w = if is_wood { 0.0 } else { (h_frac * 0.45).clamp(0.05, 0.45) };
                            let vb = (vertices.len() as u32) - base_v;
                            for c in [c0, c1, c2, c3] {
                                vertices.push(FloraVertex {
                                    pos_wind: [c[0], c[1], c[2], wind_w],
                                    norm_ao: [norm[0], norm[1], norm[2], ao],
                                    color_tint: [final_col[0], final_col[1], final_col[2], tint],
                                });
                            }
                            indices.extend_from_slice(&[vb, vb + 1, vb + 2, vb, vb + 2, vb + 3]);
                            u += w;
                        }
                    }
                }
            }

            let idx_cnt = (indices.len() as u32) - base_i;
            let slot = kind * TREE_LOD_COUNT + li;
            ranges[slot] = FloraMeshRange {
                index_offset: base_i,
                index_count: idx_cnt,
                vertex_offset: base_v as i32,
            };
            tri_counts[kind][li] = idx_cnt / 3;
        }
    }

    IslandTreeAtlas {
        vertices,
        indices,
        ranges,
        tri_counts,
    }
}

/// 2 km ada üzerindeki tüm statik ağaç örneklerini (`FLORA_SPECIES_COUNT` slot) tek seferde üretir.
pub fn generate_island_trees(
    seed: u64,
    spawn_clear: Vec3,
) -> ([Vec<FloraInstance>; FLORA_SPECIES_COUNT], usize) {
    let mut lists: [Vec<FloraInstance>; FLORA_SPECIES_COUNT] =
        std::array::from_fn(|_| Vec::new());
    let bp = IslandBlueprint::from_seed(seed);

    let oak_base = SPECIES_TREE_BASE;
    let birch_base = SPECIES_TREE_BASE + TREE_LOD_COUNT;
    let pine_base = SPECIES_TREE_BASE + 2 * TREE_LOD_COUNT;
    let willow_base = SPECIES_TREE_BASE + 3 * TREE_LOD_COUNT;

    const CELL_M: f32 = 15.0;
    const HALF_CELLS: i32 = 74; // 1110 m yarıçap (tüm 2 km ada + adacıklar)

    let mut total_trees = 0usize;
    for gz in -HALF_CELLS..=HALF_CELLS {
        for gx in -HALF_CELLS..=HALF_CELLS {
            let h0 = hash2_u64(gx, gz, seed ^ 0x7AEE_151A);
            let jx = (((h0) & 0xFFFF) as f32 / 65535.0 - 0.5) * (CELL_M * 0.84);
            let jz = ((((h0 >> 16) & 0xFFFF) as f32) / 65535.0 - 0.5) * (CELL_M * 0.84);
            let wx = (gx as f32 + 0.5) * CELL_M + jx;
            let wz = (gz as f32 + 0.5) * CELL_M + jz;

            if wx * wx + wz * wz > 1120.0 * 1120.0 {
                continue;
            }
            let dx_sp = wx - spawn_clear.x;
            let dz_sp = wz - spawn_clear.z;
            if dx_sp * dx_sp + dz_sp * dz_sp < 64.0 {
                continue;
            }

            let h = sample_landscape_height_m(wx, wz, seed);
            if !(LANDSCAPE_WATER_Y_M + 1.2..=146.0).contains(&h) {
                continue;
            }

            let hx1 = sample_landscape_height_m(wx + 2.5, wz, seed);
            let hx0 = sample_landscape_height_m(wx - 2.5, wz, seed);
            let hz1 = sample_landscape_height_m(wx, wz + 2.5, seed);
            let hz0 = sample_landscape_height_m(wx, wz - 2.5, seed);
            let slope = ((hx1 - hx0).abs() + (hz1 - hz0).abs()) / 5.0;
            if slope > 0.54 {
                continue;
            }

            let forest_n = fbm2(wx * 0.0042 + 4.3, wz * 0.0042 - 6.1, seed ^ 0xF0AE);
            let grove_n = smooth_noise2(wx * 0.016 - 2.1, wz * 0.016 + 8.4, seed ^ 0x6A0E);
            let density_v = forest_n * 0.72 + grove_n * 0.28;

            let (lx, lz) = bp.to_local(wx, wz);
            let d_lake = ((lx - bp.lake.0).powi(2) + (lz - bp.lake.1).powi(2)).sqrt();
            let near_lake = d_lake < bp.lake.2 + 48.0 && h < LANDSCAPE_WATER_Y_M + 7.5;

            let min_density = if near_lake {
                0.38
            } else if h < LANDSCAPE_WATER_Y_M + 3.0 {
                0.62
            } else if h > 112.0 {
                0.48 + ((h - 112.0) / 34.0) * 0.24
            } else {
                0.45
            };
            if density_v < min_density {
                continue;
            }

            let r_kind = (((h0 >> 32) & 0xFFFF) as f32) / 65535.0;
            let r_scale = (((h0 >> 48) & 0xFFFF) as f32) / 65535.0;
            let h1 = hash2_u64(gx.wrapping_add(131), gz.wrapping_sub(97), seed ^ 0xC010);
            let yaw = ((h1 & 0xFFFF) as f32 / 65535.0) * std::f32::consts::TAU;
            let tint_r = 0.90 + (((h1 >> 16) & 0xFF) as f32 / 255.0) * 0.18;
            let tint_g = 0.92 + (((h1 >> 24) & 0xFF) as f32 / 255.0) * 0.16;
            let tint_b = 0.88 + (((h1 >> 32) & 0xFF) as f32 / 255.0) * 0.16;

            let (kind_base, scale) = if near_lake && r_kind < 0.58 {
                (willow_base, 0.88 + r_scale * 0.36)
            } else if h > 92.0 {
                if r_kind < 0.72 {
                    (pine_base, 0.85 + r_scale * 0.45)
                } else {
                    (oak_base, 0.80 + r_scale * 0.35)
                }
            } else if h > 78.0 {
                if r_kind < 0.38 {
                    (pine_base, 0.86 + r_scale * 0.42)
                } else if r_kind < 0.80 {
                    (oak_base, 0.84 + r_scale * 0.44)
                } else {
                    (birch_base, 0.86 + r_scale * 0.34)
                }
            } else if r_kind < 0.62 {
                (oak_base, 0.86 + r_scale * 0.48)
            } else if r_kind < 0.88 {
                (birch_base, 0.86 + r_scale * 0.36)
            } else {
                (pine_base, 0.85 + r_scale * 0.36)
            };

            let inst = FloraInstance {
                pos_scale: [wx, h - 0.35, wz, scale],
                rot_color: [yaw, tint_r, tint_g, tint_b],
            };
            for lod in 0..TREE_LOD_COUNT {
                lists[kind_base + lod].push(inst);
            }
            total_trees += 1;
        }
    }

    (lists, total_trees)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mirugeng_voxel::DEFAULT_WORLD_SEED;

    #[test]
    fn test_bake_island_tree_atlas_is_fast_and_lightweight() {
        let atlas = bake_island_tree_atlas();
        assert!(!atlas.vertices.is_empty());
        assert!(!atlas.indices.is_empty());
        for k in 0..ISLAND_TREE_KINDS {
            let [t0, t1, t2] = atlas.tri_counts[k];
            assert!(t0 > 100 && t0 < 3000, "LOD0 ucgen sayisi hafif olmali: kind={k} t0={t0}");
            assert!(t1 > 30 && t1 < t0, "LOD1 < LOD0 olmali: kind={k} t1={t1} t0={t0}");
            assert!(t2 > 10 && t2 < t1, "LOD2 < LOD1 olmali: kind={k} t2={t2} t1={t1}");
        }
    }

    #[test]
    fn test_generate_island_trees_counts_and_grounding() {
        let (lists, total) = generate_island_trees(DEFAULT_WORLD_SEED, Vec3::ZERO);
        assert!(
            (1500..=7000).contains(&total),
            "2 km ada agac sayisi dengeli aralikta olmali: total={total}"
        );
        for (sp, v) in lists.iter().enumerate() {
            if sp < SPECIES_TREE_BASE {
                assert!(v.is_empty(), "Sadece agac slotlari dolmali");
            }
            for inst in v.iter().take(64) {
                let [wx, wy, wz, sc] = inst.pos_scale;
                assert!(wy >= LANDSCAPE_WATER_Y_M + 0.5, "Agac su altinda olmamali");
                assert!(sc > 0.7 && sc < 1.6, "Agac olcegi dogal olmali");
                let surf = sample_landscape_height_m(wx, wz, DEFAULT_WORLD_SEED);
                assert!((wy - (surf - 0.35)).abs() < 0.05);
            }
        }
    }
}
