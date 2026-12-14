//! 2 km Prosedürel Ada için performanslı, doğal orman kümelenmeli GPU-instanced ağaç yerleşimi.
//!
//! Tek biyomlu ılıman orman adası (Lay of the Land standardı) için 4 uyumlu tür:
//! - Meşe (`Oak`): ana orman dokusu, geniş organik taç
//! - Huş (`Birch`): çayır ve açıklık kenarları, aydınlık gövde
//! - Çam (`Pine`): yüksek yamaçlar ve dağ etekleri (`y > 82 m`)
//! - Söğüt (`WeepingWillow`): iç göl ve dere kıyıları (`y = 64.6..70.5 m`)

use glam::Vec3;
use mirugeng_render::flora::{
    FloraInstance, FLORA_SPECIES_COUNT, SPECIES_TREE_BASE, TREE_LOD_COUNT,
};
use mirugeng_voxel::{
    procedural_trees::{tree_kind_index, ProcTreeKind},
    sample_landscape_height_m, IslandBlueprint, LANDSCAPE_WATER_Y_M,
};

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

/// 2 km ada üzerindeki tüm statik ağaç örneklerini (`FLORA_SPECIES_COUNT` slot) tek seferde üretir.
/// Her ağaç kendi türünün 3 LOD slotuna (`LOD0`, `LOD1`, `LOD2`) yerleştirilir; GPU/hücre mesafesi
/// her ağacı tam olarak 1 LOD kademesinde çizer (oyun sırasında 0 CPU yeniden yüklemesi!).
pub fn generate_island_trees(
    seed: u64,
    spawn_clear: Vec3,
) -> ([Vec<FloraInstance>; FLORA_SPECIES_COUNT], usize) {
    let mut lists: [Vec<FloraInstance>; FLORA_SPECIES_COUNT] =
        std::array::from_fn(|_| Vec::new());
    let bp = IslandBlueprint::from_seed(seed);

    let oak_base = SPECIES_TREE_BASE + tree_kind_index(ProcTreeKind::Oak) * TREE_LOD_COUNT;
    let birch_base = SPECIES_TREE_BASE + tree_kind_index(ProcTreeKind::Birch) * TREE_LOD_COUNT;
    let pine_base = SPECIES_TREE_BASE + tree_kind_index(ProcTreeKind::Pine) * TREE_LOD_COUNT;
    let willow_base =
        SPECIES_TREE_BASE + tree_kind_index(ProcTreeKind::WeepingWillow) * TREE_LOD_COUNT;

    // 14.5 m jittered ızgara -> 2 km adada ~2.800–4.500 ağaç (gür orman koruları + doğal çayır açıklıkları)
    const CELL_M: f32 = 14.5;
    const HALF_CELLS: i32 = 76; // 76 * 14.5 = 1102 m (tüm 2 km ada + adacıklar)

    let mut total_trees = 0usize;
    for gz in -HALF_CELLS..=HALF_CELLS {
        for gx in -HALF_CELLS..=HALF_CELLS {
            let h0 = hash2_u64(gx, gz, seed ^ 0x7AEE_151A);
            let jx = (((h0) & 0xFFFF) as f32 / 65535.0 - 0.5) * (CELL_M * 0.84);
            let jz = ((((h0 >> 16) & 0xFFFF) as f32) / 65535.0 - 0.5) * (CELL_M * 0.84);
            let wx = (gx as f32 + 0.5) * CELL_M + jx;
            let wz = (gz as f32 + 0.5) * CELL_M + jz;

            // Adanın dış okyanus alanını anında atla
            if wx * wx + wz * wz > 1120.0 * 1120.0 {
                continue;
            }
            // Doğuş noktasının tam üstünde/dibinde ağaç çıkmasın
            let dx_sp = wx - spawn_clear.x;
            let dz_sp = wz - spawn_clear.z;
            if dx_sp * dx_sp + dz_sp * dz_sp < 64.0 {
                continue;
            }

            let h = sample_landscape_height_m(wx, wz, seed);
            // Kumsal sınırı ve yüksek çıplak dağ zirvesi sınırı
            if !(LANDSCAPE_WATER_Y_M + 1.2..=146.0).contains(&h) {
                continue;
            }

            // Eğim testi: dik kayalık falezlerde ve uçurumlarda ağaç büyümez
            let hx1 = sample_landscape_height_m(wx + 2.5, wz, seed);
            let hx0 = sample_landscape_height_m(wx - 2.5, wz, seed);
            let hz1 = sample_landscape_height_m(wx, wz + 2.5, seed);
            let hz0 = sample_landscape_height_m(wx, wz - 2.5, seed);
            let slope = ((hx1 - hx0).abs() + (hz1 - hz0).abs()) / 5.0;
            if slope > 0.54 {
                continue;
            }

            // Doğal koru + çayır açıklığı gürültüsü
            let forest_n = fbm2(wx * 0.0042 + 4.3, wz * 0.0042 - 6.1, seed ^ 0xF0AE);
            let grove_n = smooth_noise2(wx * 0.016 - 2.1, wz * 0.016 + 8.4, seed ^ 0x6A0E);
            let density_v = forest_n * 0.72 + grove_n * 0.28;

            let (lx, lz) = bp.to_local(wx, wz);
            let d_lake = ((lx - bp.lake.0).powi(2) + (lz - bp.lake.1).powi(2)).sqrt();
            let near_lake = d_lake < bp.lake.2 + 48.0 && h < LANDSCAPE_WATER_Y_M + 7.5;

            // Kumsal bandı (`65.2..67.2 m`) sadece seyrek söğüt/kıyı ağacı; içeride koru eşiği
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
                // Yüksek yamaçlarda ve dağ eteklerinde çam hakimiyeti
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

            // Gövde köklerini eğimli zemine hafifçe göm ki hiçbir ağaç havada asılı kalmasın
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
                assert!(sc > 0.7 && sc < 1.6, "Agac olcegi dogal olmali");
                let surf = sample_landscape_height_m(wx, wz, DEFAULT_WORLD_SEED);
                assert!((wy - (surf - 0.35)).abs() < 0.05);
            }
        }
    }
}
