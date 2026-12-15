//! 2 km Prosedürel Ada için Lithium-ilhamlı Boyut Sınıflı (Fidan/Genç/Olgun/Anıt) ve
//! Tür Korulu GPU-instanced orman yerleşimi (10 Space Colonization varyasyonu × 3 LOD).

use glam::Vec3;
use mirugeng_render::flora::{
    FloraInstance, FLORA_SPECIES_COUNT, SPECIES_TREE_BASE, TREE_LOD_COUNT,
};
use mirugeng_voxel::{sample_landscape_height_m, IslandBlueprint, LANDSCAPE_WATER_Y_M};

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

/// Lithium-ilhamlı 4 boyut sınıfı: Fidan (%12), Genç (%24), Olgun (%46), Anıt (%18).
#[inline]
fn pick_size_class_scale(r_class: f32, r_fine: f32) -> f32 {
    if r_class < 0.12 {
        0.50 + r_fine * 0.14 // Fidan (sapling)
    } else if r_class < 0.36 {
        0.72 + r_fine * 0.16 // Genç (young)
    } else if r_class < 0.82 {
        0.95 + r_fine * 0.18 // Olgun (mature)
    } else {
        1.18 + r_fine * 0.22 // Anıt / Yaşlı (veteran)
    }
}

/// 2 km ada üzerindeki tüm statik ağaç örneklerini (`FLORA_SPECIES_COUNT` slot) tek seferde üretir.
/// Space Colonization atlasındaki 10 benzersiz varyasyonu kullanır:
/// - `0..=2`: Meşe (3 varyasyon)
/// - `3..=5`: Çam (3 varyasyon)
/// - `6..=7`: Huş (2 varyasyon)
/// - `8..=9`: Söğüt (2 varyasyon)
pub fn generate_island_trees(
    seed: u64,
    spawn_clear: Vec3,
) -> ([Vec<FloraInstance>; FLORA_SPECIES_COUNT], usize) {
    let mut lists: [Vec<FloraInstance>; FLORA_SPECIES_COUNT] =
        std::array::from_fn(|_| Vec::new());
    let bp = IslandBlueprint::from_seed(seed);

    const CELL_M: f32 = 9.2;
    const HALF_CELLS: i32 = 122;
    // Yarıçap-tabanlı çarpışma ızgarası: komşu ağaçların taçları ve gövdeleri asla iç içe girmez!
    const SPATIAL_CELL_M: f32 = 12.0;
    let mut placed_grid: std::collections::HashMap<(i32, i32), Vec<(f32, f32, f32)>> =
        std::collections::HashMap::with_capacity(4096);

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
            // Kıyıdan +2.2 m yukarıdan karlı Alp yamaçlarına (158 m) kadar; çıplak kayalıkta ağaç dikilmez!
            if !(LANDSCAPE_WATER_Y_M + 2.2..=158.0).contains(&h) {
                continue;
            }

            let hx1 = sample_landscape_height_m(wx + 2.5, wz, seed);
            let hx0 = sample_landscape_height_m(wx - 2.5, wz, seed);
            let hz1 = sample_landscape_height_m(wx, wz + 2.5, seed);
            let hz0 = sample_landscape_height_m(wx, wz - 2.5, seed);
            let min_nb_h = hx1.min(hx0).min(hz1).min(hz0);
            if min_nb_h < LANDSCAPE_WATER_Y_M + 1.0 {
                continue;
            }
            let slope = ((hx1 - hx0).abs() + (hz1 - hz0).abs()) / 5.0;
            // Çimenli yamaçlarda (<= 132 m) eğim < 0.54, karlı yüksek sırtlarda (138..158 m) yalnızca düzce (< 0.42) alanlar;
            // aradaki çıplak kayalık kuşakta (132..138 m veya dik kayada) ağaç olmaz!
            let max_tree_slope = if h > 132.0 { 0.42 } else { 0.54 };
            if slope > max_tree_slope || (h > 132.0 && h < 138.0) {
                continue;
            }

            // Doğal sık orman koruları + açık çayır boşlukları (her yerde tekdüze değil!)
            let forest_n = fbm2(wx * 0.0036 + 4.3, wz * 0.0036 - 6.1, seed ^ 0xF0AE);
            let grove_n = smooth_noise2(wx * 0.014 - 2.1, wz * 0.014 + 8.4, seed ^ 0x6A0E);
            let density_v = forest_n * 0.76 + grove_n * 0.24;

            let (lx, lz) = bp.to_local(wx, wz);
            let d_lake = ((lx - bp.lake.0).powi(2) + (lz - bp.lake.1).powi(2)).sqrt();
            let near_lake = d_lake < bp.lake.2 + 52.0 && h < LANDSCAPE_WATER_Y_M + 7.5;

            let min_density = if near_lake {
                0.42
            } else if h < LANDSCAPE_WATER_Y_M + 3.0 {
                0.62
            } else if h > 118.0 {
                0.46 + ((h - 118.0) / 52.0) * 0.30
            } else {
                0.49
            };
            if density_v < min_density {
                continue;
            }

            // 10 benzersiz prosedürel Alp Ladini/Çamı varyasyonu (0..2 derin ladin, 3..5 sıcak Alp çamı, 6..7 mavi ladin, 8..9 dev ladin)
            let blue_grove = smooth_noise2(wx * 0.0058 + 19.2, wz * 0.0058 - 11.4, seed ^ 0xB1AC);
            let tall_grove = smooth_noise2(wx * 0.0052 - 14.7, wz * 0.0052 + 7.9, seed ^ 0x91AE);

            let r_kind = (((h0 >> 32) & 0xFFFF) as f32) / 65535.0;
            let r_var = ((h0 >> 48) as usize) % 6;
            let h1 = hash2_u64(gx.wrapping_add(131), gz.wrapping_sub(97), seed ^ 0xC010);
            let yaw = ((h1 & 0xFFFF) as f32 / 65535.0) * std::f32::consts::TAU;
            let r_class = (((h1 >> 16) & 0xFFFF) as f32) / 65535.0;
            let r_fine = (((h1 >> 32) & 0xFF) as f32) / 255.0;
            let tint_r = 0.90 + (((h1 >> 40) & 0xFF) as f32 / 255.0) * 0.18;
            let tint_g = 0.92 + (((h1 >> 48) & 0xFF) as f32 / 255.0) * 0.16;
            let tint_b = 0.88 + (((h1 >> 56) & 0xFF) as f32 / 255.0) * 0.18;

            let variant_idx = if blue_grove > 0.60 && r_kind < 0.55 {
                6 + (r_var % 2) // Mavi Ladin (2 varyasyon)
            } else if (tall_grove > 0.58 || near_lake) && r_kind < 0.36 {
                8 + (r_var % 2) // Uzun Yaşlı Ladin (2 varyasyon)
            } else if r_kind < 0.55 {
                r_var % 3 // Derin Orman Ladini (3 varyasyon)
            } else {
                3 + (r_var % 3) // Sıcak Alp Çamı (3 varyasyon)
            };

            let scale = pick_size_class_scale(r_class, r_fine);
            let base_crown_r = match variant_idx {
                8..=9 => 2.75f32,
                6..=7 => 2.25,
                3..=5 => 2.45,
                _ => 2.35,
            };
            let my_r = base_crown_r * scale;
            let sx = (wx / SPATIAL_CELL_M).floor() as i32;
            let sz = (wz / SPATIAL_CELL_M).floor() as i32;
            let mut overlaps = false;
            'check_nb: for dz in -1..=1 {
                for dx in -1..=1 {
                    if let Some(bucket) = placed_grid.get(&(sx + dx, sz + dz)) {
                        for &(ox, oz, orad) in bucket {
                            let min_d = ((my_r + orad) * 0.84).max(3.8);
                            let ddx = wx - ox;
                            let ddz = wz - oz;
                            if ddx * ddx + ddz * ddz < min_d * min_d {
                                overlaps = true;
                                break 'check_nb;
                            }
                        }
                    }
                }
            }
            if overlaps {
                continue;
            }
            placed_grid.entry((sx, sz)).or_default().push((wx, wz, my_r));

            let kind_base = SPECIES_TREE_BASE + variant_idx * TREE_LOD_COUNT;
            let base_y = h.min(min_nb_h) - 0.55;
            let inst = FloraInstance {
                pos_scale: [wx, base_y, wz, scale],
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
    fn test_generate_island_trees_counts_and_grounding() {
        let (lists, total) = generate_island_trees(DEFAULT_WORLD_SEED, Vec3::ZERO);
        assert!(
            (1500..=7500).contains(&total),
            "2 km ada agac sayisi dengeli aralikta olmali: total={total}"
        );
        for (sp, v) in lists.iter().enumerate() {
            if sp < SPECIES_TREE_BASE {
                assert!(v.is_empty(), "Sadece agac slotlari dolmali");
            }
            for inst in v.iter().take(64) {
                let [wx, wy, wz, sc] = inst.pos_scale;
                assert!(wy >= LANDSCAPE_WATER_Y_M + 0.5, "Agac su altinda olmamali");
                assert!(sc >= 0.45 && sc <= 1.50, "Boyut sinifi olcegi dogal olmali: {sc}");
                let surf = sample_landscape_height_m(wx, wz, DEFAULT_WORLD_SEED);
                assert!((wy - (surf - 0.35)).abs() < 0.05);
            }
        }
    }
}
