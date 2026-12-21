//! Prosedürel gürültü, 2 km Ada iklimi, yükseklik haritası ve yeraltı mağara/kristal alanı.

mod caves;
mod config;
mod island;
#[cfg(test)]
pub(crate) static TEST_CFG_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
#[cfg(test)]
mod tests;

pub(crate) use caves::{chunk_has_potential_cave, sample_cave_override_with_water};
#[cfg(test)]
pub(crate) use caves::sample_cave_override;
pub use config::{active_world_gen_config, set_active_world_gen_config, WorldGenConfig};
pub use island::{island_seed_basis, IslandBlueprint};
use island::sample_island_1km_m;

use crate::hash3_f32;

#[inline]
pub(super) fn smooth2(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

#[inline]
pub(crate) fn hash2_seed(ix: i32, iz: i32, seed: u64) -> f32 {
    let s = (seed as i32).wrapping_mul(1_664_525);
    hash3_f32(ix.wrapping_add(s), 137, iz.wrapping_sub(s))
}

pub(crate) fn vnoise2(x: f32, z: f32, seed: u64) -> f32 {
    let ix = x.floor() as i32;
    let iz = z.floor() as i32;
    let fx = smooth2(x - ix as f32);
    let fz = smooth2(z - iz as f32);
    let c00 = hash2_seed(ix, iz, seed);
    let c10 = hash2_seed(ix + 1, iz, seed);
    let c01 = hash2_seed(ix, iz + 1, seed);
    let c11 = hash2_seed(ix + 1, iz + 1, seed);
    let x0 = c00 + (c10 - c00) * fx;
    let x1 = c01 + (c11 - c01) * fx;
    x0 + (x1 - x0) * fz
}

pub(super) fn fbm2(mut x: f32, mut z: f32, seed: u64, octaves: usize) -> f32 {
    let mut sum = 0.0f32;
    let mut amp = 0.5f32;
    let mut norm = 0.0f32;
    for i in 0..octaves {
        sum += vnoise2(x, z, seed.wrapping_add(i as u64 * 1013)) * amp;
        norm += amp;
        x *= 2.03;
        z *= 2.03;
        amp *= 0.5;
    }
    sum / norm
}

#[inline]
pub(super) fn smoothstep_f32(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// 2 km ada iklim modeli: ılıman yeşil çayır ve orman kuşağı.
/// Dönen değerler: `(abs_lat, temp, moisture, raw_lat)`.
#[inline]
pub fn sample_planet_climate(wx: f32, wz: f32, _h_m: f32, seed: u64) -> (f32, f32, f32, f32) {
    let m_var = fbm2(wx * 0.0045 + 3.1, wz * 0.0045 - 2.7, seed ^ 0x151A, 2);
    let moisture = (0.46 + m_var * 0.20).clamp(0.42, 0.68);
    (0.34, 0.56, moisture, 0.34)
}

/// Verilen `(wx, wz)` konumundaki ada arazi yüksekliğini (metre) döndürür.
pub fn sample_landscape_height_m(wx: f32, wz: f32, seed: u64) -> f32 {
    sample_landscape_full_m(wx, wz, seed).0
}

/// Verilen `(wx, wz)` konumundaki yerel su yüzeyi yüksekliğini (metre) döndürür.
pub fn sample_local_water_y_m(wx: f32, wz: f32, seed: u64) -> f32 {
    sample_landscape_full_m(wx, wz, seed).2
}

/// Verilen `(wx, wz)` konumundaki biyom kimliğini döndürür.
pub fn sample_biome_at(wx: f32, wz: f32, seed: u64) -> crate::biome_gen::BiomeId {
    let (abs_lat, temp, moisture, _) = sample_planet_climate(wx, wz, 0.0, seed);
    crate::biome_gen::classify_biome_dithered(abs_lat, temp, moisture, wx, wz, seed)
}

#[inline]
pub(crate) fn sample_landscape_full_m(wx: f32, wz: f32, seed: u64) -> (f32, f32, f32) {
    sample_island_1km_m(wx, wz, seed)
}
