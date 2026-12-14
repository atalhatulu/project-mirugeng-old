//! Tam `1 km` (`R = 500 m`) denizle çevrili tek biyomlu ada üreteci:
//! - Yeşil çayır ve yumuşak tepeler + kıvrımlı berrak dere
//! - Kuzey-merkez sırtta 2-ölçekli Worley kaya kuleleri ve kademeli teraslı taşlık dağ
//! - Kıyı kayalık burunları ve etrafında sakin açık turkuaz deniz

use crate::{material, CHUNK_SIZE, WATER_Y_M};

pub const PADDED_SIZE: usize = CHUNK_SIZE + 2;

/// 1 voksel komşu kenarlıklı `34 × 34 × 34` chunk tamponu.
#[derive(Clone)]
pub struct PaddedChunk {
    pub voxels: Box<[u8; PADDED_SIZE * PADDED_SIZE * PADDED_SIZE]>,
}

impl PaddedChunk {
    #[inline]
    pub fn empty() -> Self {
        Self {
            voxels: vec![material::AIR; PADDED_SIZE * PADDED_SIZE * PADDED_SIZE]
                .into_boxed_slice()
                .try_into()
                .unwrap(),
        }
    }

    #[inline]
    pub fn idx(x: usize, y: usize, z: usize) -> usize {
        (y * PADDED_SIZE + z) * PADDED_SIZE + x
    }

    #[inline]
    pub fn get(&self, x: usize, y: usize, z: usize) -> u8 {
        self.voxels[Self::idx(x, y, z)]
    }

    #[inline]
    pub fn set(&mut self, x: usize, y: usize, z: usize, v: u8) {
        self.voxels[Self::idx(x, y, z)] = v;
    }
}

#[inline]
fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn hash2(ix: i32, iz: i32, seed: u64) -> f32 {
    let mut h = (ix as i64 as u64)
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (iz as i64 as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9)
        ^ seed;
    h = (h ^ (h >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h = (h ^ (h >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    (((h ^ (h >> 31)) >> 40) as f32) / ((1u32 << 24) as f32)
}

#[inline]
fn vnoise2(x: f32, z: f32, seed: u64) -> f32 {
    let fx = x.floor();
    let fz = z.floor();
    let ix = fx as i32;
    let iz = fz as i32;
    let ux = x - fx;
    let uz = z - fz;
    let sx = ux * ux * (3.0 - 2.0 * ux);
    let sz = uz * uz * (3.0 - 2.0 * uz);
    let a = hash2(ix, iz, seed);
    let b = hash2(ix + 1, iz, seed);
    let c = hash2(ix, iz + 1, seed);
    let d = hash2(ix + 1, iz + 1, seed);
    let ab = a + (b - a) * sx;
    let cd = c + (d - c) * sx;
    ab + (cd - ab) * sz
}

#[inline]
fn fbm2(mut x: f32, mut z: f32, seed: u64, octaves: u32) -> f32 {
    let mut sum = 0.0f32;
    let mut amp = 0.5f32;
    let mut norm = 0.0f32;
    for o in 0..octaves {
        sum += vnoise2(x, z, seed.wrapping_add(o as u64 * 997)) * amp;
        norm += amp;
        x = x * 2.03 + 17.3;
        z = z * 2.03 - 11.7;
        amp *= 0.5;
    }
    sum / norm.max(1e-5)
}

/// 2B Worley hücresel kaya çıkıntısı: `(f1, f2 - f1, cell_rnd)`.
#[inline]
fn worley_crag_2d(wx: f32, wz: f32, cell_m: f32, seed: u64) -> (f32, f32, f32) {
    let px = wx / cell_m;
    let pz = wz / cell_m;
    let cx = px.floor() as i32;
    let cz = pz.floor() as i32;
    let mut f1 = 1e9f32;
    let mut f2 = 1e9f32;
    let mut best_rnd = 0.5f32;
    for dz in -1..=1 {
        for dx in -1..=1 {
            let nx = cx + dx;
            let nz = cz + dz;
            let jx = 0.16 + 0.68 * hash2(nx, nz, seed ^ 0xC4A9_0001);
            let jz = 0.16 + 0.68 * hash2(nx, nz, seed ^ 0xC4A9_0002);
            let rx = (nx as f32 + jx) - px;
            let rz = (nz as f32 + jz) - pz;
            let d = (rx * rx + rz * rz).sqrt();
            if d < f1 {
                f2 = f1;
                f1 = d;
                best_rnd = hash2(nx, nz, seed ^ 0xC4A9_0003);
            } else if d < f2 {
                f2 = d;
            }
        }
    }
    (f1, (f2 - f1).max(0.0), best_rnd)
}

/// `(y_m, river_factor)` döndürür: `1 km` çaplı (`R = 500 m`) ada yüksekliği.
#[inline]
pub fn sample_island_full(wx: f32, wz: f32, seed: u64) -> (f32, f32) {
    let r = (wx * wx + wz * wz).sqrt();
    if r > 590.0 {
        let deep_n = vnoise2(wx * 0.012, wz * 0.012, seed ^ 0x0CEA);
        return (48.0 + deep_n * 3.0, 0.0);
    }

    // 1. Organik kıyı şeridi (koylar ve burunlar, ~1 km çap)
    let coast_n = fbm2(wx * 0.0029 + 4.2, wz * 0.0029 - 6.1, seed ^ 0xA1D4, 3);
    let coast_r = 468.0 + (coast_n - 0.5) * 108.0;
    let island_mask = smoothstep(coast_r + 44.0, coast_r - 52.0, r);
    let inner_mask = smoothstep(coast_r - 12.0, coast_r - 120.0, r);

    // 2. Yeşil çayır & tepeler + kıyı kayalık burunları
    let rolling = fbm2(wx * 0.0052 + 1.7, wz * 0.0052 - 3.3, seed ^ 0x1510, 3);
    let detail = fbm2(wx * 0.016 - 5.4, wz * 0.016 + 2.8, seed ^ 0x1511, 2);
    let sea_floor = 48.0 + detail * 4.5;
    let mut land_h = 66.2 + rolling * 16.5 + detail * 6.5 + inner_mask * 5.0;

    let d_west = ((wx + 265.0).powi(2) + (wz - 25.0).powi(2)).sqrt();
    let d_east = ((wx - 255.0).powi(2) + (wz - 65.0).powi(2)).sqrt();
    let coastal_hill = smoothstep(145.0, 20.0, d_west) * 19.0
        + smoothstep(135.0, 20.0, d_east) * 17.0;
    if coastal_hill > 0.1 {
        let (f1_c, _, rnd_c) = worley_crag_2d(wx, wz, 16.0, seed ^ 0xC0A5);
        let crag_c = smoothstep(0.85, 0.22, f1_c) * (0.60 + 0.40 * rnd_c);
        land_h += coastal_hill * (0.55 + 0.55 * crag_c);
    }

    // 3. Kuzey-merkez çıkıntılı, kümeli, basamaklı taşlık dağ kütlesi
    let m_warp_x = (fbm2(wx * 0.006, wz * 0.006, seed ^ 0xD461, 2) - 0.5) * 62.0;
    let m_warp_z = (fbm2(wx * 0.006 + 9.3, wz * 0.006 - 4.7, seed ^ 0xD462, 2) - 0.5) * 62.0;
    let mx = wx + m_warp_x;
    let mz = wz + m_warp_z;
    let d_main = ((mx - 20.0).powi(2) * 0.78 + (mz + 155.0).powi(2) * 1.15).sqrt();
    let d_shoulder = ((mx + 125.0).powi(2) + (mz + 110.0).powi(2)).sqrt();
    let mtn_env = (smoothstep(235.0, 28.0, d_main)
        .max(smoothstep(145.0, 22.0, d_shoulder) * 0.68))
        * smoothstep(coast_r - 10.0, coast_r - 95.0, r);

    if mtn_env > 0.002 {
        let (f1_big, edge_big, rnd_big) = worley_crag_2d(wx, wz, 22.0, seed ^ 0xA0C1);
        let (f1_med, edge_med, rnd_med) = worley_crag_2d(wx, wz, 9.5, seed ^ 0xA0C2);

        let tower_big = smoothstep(0.90, 0.16, f1_big) * (0.48 + 0.52 * rnd_big);
        let tower_med = smoothstep(0.84, 0.18, f1_med) * (0.42 + 0.58 * rnd_med);
        let crevice = smoothstep(0.14, 0.0, edge_big) * 0.72
            + smoothstep(0.11, 0.0, edge_med) * 0.28;

        let raw_profile = (mtn_env * 0.68 + mtn_env * tower_big * 0.52).clamp(0.0, 1.35);
        let stepped = (raw_profile * 5.0).floor() / 5.0;
        let tiered = raw_profile * 0.58 + stepped * 0.42;

        let mtn_lift = (tiered * 72.0
            + mtn_env * (tower_big * 32.0 + tower_med * 15.0 - crevice * 11.0))
            .max(0.0);
        land_h += mtn_lift;
    }

    let mut h = sea_floor * (1.0 - island_mask) + land_h * island_mask;

    // 4. Dağ eteğinden güney-batı koyuna inen kıvrımlı berrak dere
    let mut river_factor = 0.0f32;
    if wz > -75.0 && island_mask > 0.08 && mtn_env < 0.22 {
        let phase = (seed & 0xFF) as f32 * 0.024;
        let stream_cx = -32.0
            + (wz * 0.0105 + phase).sin() * 68.0
            + (fbm2(wx * 0.008, wz * 0.008, seed ^ 0x57AE, 2) - 0.5) * 34.0;
        let dist_s = (wx - stream_cx).abs();
        let half_w = 10.5 + smoothstep(120.0, 380.0, wz) * 9.0;
        if dist_s < half_w * 1.45 {
            let carve = smoothstep(half_w * 1.45, half_w * 0.25, dist_s)
                * smoothstep(-75.0, 10.0, wz)
                * smoothstep(0.22, 0.05, mtn_env);
            let bed = 60.2 + detail * 1.6;
            h = h * (1.0 - carve) + bed * carve;
            river_factor = carve.clamp(0.0, 1.0);
        }
    }

    (h.clamp(4.0, WATER_Y_M + 200.0), river_factor)
}

#[inline]
pub fn sample_island_height_m(wx: f32, wz: f32, seed: u64) -> f32 {
    sample_island_full(wx, wz, seed).0
}

/// Verilen chunk koordinatı `(cx, cy, cz)` ve `voxel_m` için `34×34×34` voksel tamponu üretir.
pub fn generate_island_chunk(cx: i32, cy: i32, cz: i32, voxel_m: f32, seed: u64) -> PaddedChunk {
    let mut chunk = PaddedChunk::empty();
    let span = CHUNK_SIZE as f32 * voxel_m;
    let base_x = cx as f32 * span;
    let base_y = cy as f32 * span;
    let base_z = cz as f32 * span;

    // 34×34 sütun yükseklik ve eğim önbelleği
    let mut heights = [0.0f32; PADDED_SIZE * PADDED_SIZE];
    let mut rivers = [0.0f32; PADDED_SIZE * PADDED_SIZE];
    let mut min_col_h = f32::MAX;
    let mut max_col_h = WATER_Y_M;

    for lz in 0..PADDED_SIZE {
        let wz = base_z + (lz as f32 - 0.5) * voxel_m;
        for lx in 0..PADDED_SIZE {
            let wx = base_x + (lx as f32 - 0.5) * voxel_m;
            let (h, rf) = sample_island_full(wx, wz, seed);
            let idx = lz * PADDED_SIZE + lx;
            heights[idx] = h;
            rivers[idx] = rf;
            min_col_h = min_col_h.min(h);
            max_col_h = max_col_h.max(h);
        }
    }

    // Tamamen gökyüzü ise hemen boş dön
    if base_y - voxel_m > max_col_h + 1.0 {
        return chunk;
    }

    let surf_thick = (voxel_m * 1.6).max(0.9);
    for lz in 0..PADDED_SIZE {
        let wz = base_z + (lz as f32 - 0.5) * voxel_m;
        for lx in 0..PADDED_SIZE {
            let wx = base_x + (lx as f32 - 0.5) * voxel_m;
            let idx = lz * PADDED_SIZE + lx;
            let surf_h = heights[idx];
            let river_f = rivers[idx];

            // Komşu sütunlardan hızlı yerel eğim
            let hx0 = heights[lz * PADDED_SIZE + lx.saturating_sub(1)];
            let hx1 = heights[lz * PADDED_SIZE + (lx + 1).min(PADDED_SIZE - 1)];
            let hz0 = heights[lz.saturating_sub(1) * PADDED_SIZE + lx];
            let hz1 = heights[(lz + 1).min(PADDED_SIZE - 1) * PADDED_SIZE + lx];
            let dx = if lx == 0 || lx + 1 == PADDED_SIZE {
                voxel_m
            } else {
                2.0 * voxel_m
            };
            let dz = if lz == 0 || lz + 1 == PADDED_SIZE {
                voxel_m
            } else {
                2.0 * voxel_m
            };
            let slope = ((hx1 - hx0).abs() / dx).hypot((hz1 - hz0).abs() / dz);
            let patch = (wx * 0.045).sin() * (wz * 0.045).cos();

            for ly in 0..PADDED_SIZE {
                let wy = base_y + (ly as f32 - 0.5) * voxel_m;
                let mat = if wy <= surf_h {
                    let depth = surf_h - wy;
                    if river_f > 0.35 && depth < 1.6 {
                        if patch > 0.15 {
                            material::MOSS_STONE
                        } else {
                            material::WET_GRAVEL
                        }
                    } else if surf_h < WATER_Y_M - 3.2 {
                        if depth < 1.5 && surf_h > WATER_Y_M - 10.0 {
                            if patch > 0.15 {
                                material::SAND
                            } else {
                                material::WET_GRAVEL
                            }
                        } else {
                            material::STONE
                        }
                    } else if surf_h <= WATER_Y_M + 2.4 && slope < 0.72 && depth < 1.8 {
                        material::SAND
                    } else if slope > 0.78 || surf_h > 102.0 || depth > surf_thick + 1.4 {
                        let strata = (wy * 0.20 + (wx + wz) * 0.015).sin();
                        if (surf_h > 110.0 || slope > 1.30) && strata > 0.04 {
                            material::BASALT
                        } else if depth < 1.0 && surf_h < 118.0 && patch > 0.12 {
                            material::MOSS_STONE
                        } else {
                            material::STONE
                        }
                    } else if depth < surf_thick {
                        if patch > 0.05 {
                            material::LIGHT_GRASS
                        } else {
                            material::GRASS
                        }
                    } else {
                        material::DIRT
                    }
                } else if wy <= WATER_Y_M {
                    material::WATER
                } else {
                    material::AIR
                };

                if mat != material::AIR {
                    chunk.set(lx, ly, lz, mat);
                }
            }
        }
    }

    chunk
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DEFAULT_SEED;

    #[test]
    fn test_1km_island_shape_and_crag_mountain() {
        let center_h = sample_island_height_m(0.0, 120.0, DEFAULT_SEED);
        assert!(center_h > WATER_Y_M + 2.0, "ada içi su üstünde olmalı: {center_h}");

        let mut max_mtn = 0.0f32;
        for iz in (-220..=-80).step_by(10) {
            for ix in (-80..=100).step_by(10) {
                max_mtn = max_mtn.max(sample_island_height_m(ix as f32, iz as f32, DEFAULT_SEED));
            }
        }
        assert!(max_mtn > 120.0, "taşlık dağ 120 m üstüne çıkmalı: {max_mtn}");

        for &(ox, oz) in &[(620.0, 0.0), (-620.0, 0.0), (0.0, 620.0), (0.0, -620.0)] {
            let h = sample_island_height_m(ox, oz, DEFAULT_SEED);
            assert!(h < WATER_Y_M - 4.0, "ada dışı deniz olmalı ({ox},{oz}): {h}");
        }
    }
}
