//! Prosedürel gürültü, gezegen iklimi, yükseklik haritası ve yeraltı mağara/kristal alanı.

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

use crate::greedy_mesher::LANDSCAPE_WATER_Y_M;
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

/// Rust ve GLSL (`sky_hud.frag`) arasında %100 birebir aynı kıta/okyanus/dağ üreten tek ortak hash!
#[inline]
pub(crate) fn shared_hash2(ix: i32, iz: i32) -> f32 {
    let px = (ix as f32 * 0.1031).fract();
    let py = (iz as f32 * 0.1031).fract();
    let pz = px;
    let px = if px < 0.0 { px + 1.0 } else { px };
    let py = if py < 0.0 { py + 1.0 } else { py };
    let pz = if pz < 0.0 { pz + 1.0 } else { pz };
    let d = px * (py + 33.33) + py * (pz + 33.33) + pz * (px + 33.33);
    let qx = px + d;
    let qy = py + d;
    let qz = pz + d;
    let v = ((qx + qy) * qz).fract();
    if v < 0.0 { v + 1.0 } else { v }
}

fn shared_noise2(x: f32, z: f32) -> f32 {
    let ix = x.floor() as i32;
    let iz = z.floor() as i32;
    let fx = smooth2(x - ix as f32);
    let fz = smooth2(z - iz as f32);
    let c00 = shared_hash2(ix, iz);
    let c10 = shared_hash2(ix + 1, iz);
    let c01 = shared_hash2(ix, iz + 1);
    let c11 = shared_hash2(ix + 1, iz + 1);
    let x0 = c00 + (c10 - c00) * fx;
    let x1 = c01 + (c11 - c01) * fx;
    x0 + (x1 - x0) * fz
}

pub(crate) fn shared_fbm2(mut x: f32, mut z: f32, octaves: usize) -> f32 {
    let mut sum = 0.0f32;
    let mut amp = 0.5f32;
    let mut norm = 0.0f32;
    for _ in 0..octaves {
        sum += shared_noise2(x, z) * amp;
        norm += amp;
        x = x * 2.03 + 13.7;
        z = z * 2.03 - 9.4;
        amp *= 0.5;
    }
    sum / norm
}

fn shared_soft_ridged2(mut x: f32, mut z: f32, octaves: usize) -> f32 {
    let mut sum = 0.0f32;
    let mut amp = 0.5f32;
    let mut norm = 0.0f32;
    for _ in 0..octaves {
        let v = shared_noise2(x, z) * 2.0 - 1.0;
        let n = (1.0 - (v * v + 0.05).sqrt()).clamp(0.0, 1.0);
        sum += n * amp;
        norm += amp;
        x = x * 2.04 - 7.3;
        z = z * 2.04 + 11.9;
        amp *= 0.48;
    }
    sum / norm
}

/// Her dünya seed'i için deterministik kıta/iklim ofseti üretir (`sky_hud.frag` ile %100 senkron!).
#[inline]
pub fn seed_planet_offset(seed: u64) -> (f32, f32) {
    if seed == 2212 {
        return (118_000.0, -62_000.0);
    }
    let mut h1 = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    h1 = (h1 ^ (h1 >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    let mut h2 = (seed ^ 0xA5A5_5A5A_F00D_CAFE).wrapping_mul(0x94D0_49BB_1331_11EB);
    h2 = (h2 ^ (h2 >> 27)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    let u1 = ((h1 >> 40) as f32) / ((1u32 << 24) as f32) - 0.5;
    let u2 = ((h2 >> 40) as f32) / ((1u32 << 24) as f32) - 0.5;
    (u1 * 3_600_000.0, u2 * 3_600_000.0)
}

#[derive(Clone, Copy)]
struct MacroTerrainSample {
    base_elev_m: f32,
    mountain_uplift: f32,
    rift_canyon: f32,
    temp_base: f32,
    moisture: f32,
    river_flux: f32,
}

#[inline]
fn sample_macro_terrain(wx: f32, wz: f32, seed: u64) -> MacroTerrainSample {
    let cfg = active_world_gen_config();
    let (ox, oz) = seed_planet_offset(seed);
    let px = wx + ox;
    let pz = wz + oz;
    let cont = shared_fbm2(px * 0.00018 + 2.1, pz * 0.00018 - 3.7, 3);
    let base_elev_m = LANDSCAPE_WATER_Y_M - 34.0 + cont * 76.0 + cfg.terrain_sea_offset_m();
    let ridge = shared_soft_ridged2(px * 0.00034 - 5.1, pz * 0.00034 + 1.9, 2);
    let mountain_uplift = ((ridge - 0.38) / 0.50).clamp(0.0, 1.0) * cfg.mountain_scale();
    let rift_n = shared_fbm2(px * 0.00014 + 8.3, pz * 0.00014 - 4.4, 2);
    let rift_canyon = ((0.18 - (rift_n - 0.5).abs()) / 0.18).clamp(0.0, 1.0) * 0.65;
    let eq_z = cfg.planet_equator_z_m();
    let lat = ((eq_z - wz) / cfg.planet_radius_m()).sin().abs().clamp(0.0, 1.0);
    let temp_var = (shared_fbm2(px * 0.00022 - 1.4, pz * 0.00022 + 6.2, 2) - 0.5) * 0.22;
    let temp_base = (1.0 - lat * 0.88 + temp_var).clamp(0.0, 1.0);
    let moisture = shared_fbm2(px * 0.00028 + 4.9, pz * 0.00028 - 2.3, 3).clamp(0.05, 0.98);
    let flux_n = shared_fbm2(px * 0.00007 - 3.1, pz * 0.00007 + 7.4, 2);
    let river_flux = (((flux_n - 0.56) * 2.2).clamp(0.0, 1.0) * moisture).clamp(0.0, 1.0);
    MacroTerrainSample {
        base_elev_m,
        mountain_uplift,
        rift_canyon,
        temp_base,
        moisture,
        river_flux,
    }
}

/// 4 Aşamalı 3B Küre `PlanetAtlas` tabanlı Dünya iklim modeli (Kuzey/Güney kutbu + rüzgar yağmur gölgesi + irtifa soğuması).
/// Dönen değerler: `(abs_lat, temp, moisture, raw_lat)` — `raw_lat = +1` Kuzey Kutbu, `0` Ekvator, `-1` Güney Kutbu.
/// Gerçek motor boru hattıyla (mesher, shader, akış fiziği, su altı) çalışan hazır "Su & Şelale Test Sahnesi" tohumu.
pub const WATER_TEST_SCENE_SEED: u64 = 0x5741_5445_5200_0001;

#[inline]
pub fn is_water_test_scene(seed: u64) -> bool {
    seed == WATER_TEST_SCENE_SEED
}

/// Sınırlı `64 m × 64 m` (`[-32..+32]`) kompakt Su & Su Altı Test Sahnesi (şelalesiz, tek su seviyesi `64.0 m`):
/// - Kuzey ve Batı: doğal kayalık koy duvarları ve tepeler (`66..78 m`)
/// - Merkez: cam gibi sığ turkuaz lagün + ortada kıyı köpüğü testi için doğal kaya adası
/// - Doğu / Güney-doğu: yumuşak eğimli kumlu plaj rampası (sığ-derin Beer-Lambert geçişi + kıyı köpüğü)
/// - Güney-batı: 22 m derinlikte su altı dalış havuzu (Snell penceresi, god-rays, kabarcıklar, kostikler)
fn sample_water_test_scene_m(wx: f32, wz: f32) -> (f32, f32, f32) {
    let rough = (shared_fbm2(wx * 0.075 + 1.3, wz * 0.075 - 2.1, 3) - 0.5) * 2.4;
    let fine = (shared_fbm2(wx * 0.20 - 4.7, wz * 0.20 + 3.2, 2) - 0.5) * 0.65;

    // 1. Ortadaki küçük kaya adası (-6, -4) -> 360° kıyı köpüğü ve sığ turkuaz halka testi
    let d_rock = ((wx + 6.0).powi(2) + (wz + 4.0).powi(2)).sqrt();
    if d_rock < 6.5 {
        let rt = (1.0 - d_rock / 6.5).clamp(0.0, 1.0);
        let rs = rt * rt * (3.0 - 2.0 * rt);
        let rock_h = 60.5 + rs * 8.5 + fine * 0.5;
        return (rock_h, 0.25, LANDSCAPE_WATER_Y_M);
    }

    // 2. Kuzey ve Batı doğal kanyon/koy tepeleri (yarım ay şeklinde koyu sarar)
    let north_wall = ((-wz - 14.0) / 14.0).clamp(0.0, 1.0);
    let west_wall = ((-wx - 16.0) / 14.0).clamp(0.0, 1.0);
    let wall_m = north_wall.max(west_wall);
    let wall_s = wall_m * wall_m * (3.0 - 2.0 * wall_m);

    // 3. Doğu / Güney-doğu kademeli kumlu plaj ve seyir terası
    let beach_t = ((wx - 6.0) / 22.0).clamp(0.0, 1.0);
    let beach_s = beach_t * beach_t * (3.0 - 2.0 * beach_t);

    // 4. Güney-batı 22 m derin dalış havuzu (y ~ 42 m -> su altı testi)
    let d_dive = ((wx + 6.0).powi(2) + (wz - 14.0).powi(2)).sqrt();
    let dive_t = (1.0 - (d_dive / 18.0).clamp(0.0, 1.0)).powf(1.2);

    let base_bed = 60.8 - dive_t * 18.8 + beach_s * 8.2 + wall_s * 14.5 + rough * 0.8 + fine * 0.35;
    (base_bed, 0.2, LANDSCAPE_WATER_Y_M)
}

#[inline]
pub fn sample_planet_climate(wx: f32, wz: f32, h_m: f32, seed: u64) -> (f32, f32, f32, f32) {
    if is_water_test_scene(seed) {
        let alt_above = (h_m - LANDSCAPE_WATER_Y_M).max(0.0);
        let temp = (0.76 - alt_above / 2600.0).clamp(0.0, 1.0);
        return (0.20, temp, 0.55, 0.20);
    }
    let cfg = active_world_gen_config();
    if cfg.is_island_mode() {
        // Tek biyomlu 1 km ada: ılıman yeşil çayır + orman kuşağı (çöl/volkan/tundra yok)
        let m_var = fbm2(wx * 0.0045 + 3.1, wz * 0.0045 - 2.7, seed ^ 0x151A, 2);
        let moisture = (0.46 + m_var * 0.20).clamp(0.42, 0.68);
        return (0.34, 0.56, moisture, 0.34);
    }
    let s = sample_macro_terrain(wx, wz, seed);
    let planet_r = cfg.planet_radius_m();
    let eq_z = cfg.planet_equator_z_m();
    let raw_lat = ((eq_z - wz) / planet_r).sin();
    let abs_lat = raw_lat.abs().clamp(0.0, 1.0);
    // Lokal zirve irtifa soğumasını atlas sıcaklığına ekle (2400 m yüksek zirvelerde kar!)
    let alt_above = (h_m - LANDSCAPE_WATER_Y_M).max(0.0);
    let temp = (s.temp_base - alt_above / 2600.0).clamp(0.0, 1.0);
    (abs_lat, temp, s.moisture, raw_lat)
}

#[inline]
pub(super) fn smoothstep_f32(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// 4 Aşamalı Tektonik `PlanetAtlas` + 3B Yerel Dağ/Kanyon/Nehir Detayı (`sky_hud.frag` ile %100 senkron!).
pub fn sample_landscape_height_m(wx: f32, wz: f32, seed: u64) -> f32 {
    sample_landscape_full_m(wx, wz, seed).0
}

/// Verilen `(wx, wz)` konumundaki yerel su yüzeyi yüksekliğini (metre) döndürür.
///
/// Temel deniz seviyesi `LANDSCAPE_WATER_Y_M (64.0)` olup yüksek dağ çanaklarında ve
/// hidrolojik akışlı yüksek vadilerde (`river_flux > 0.14`) kademeli yerel su seviyesi (`72..240 m`) üretir.
pub fn sample_local_water_y_m(wx: f32, wz: f32, seed: u64) -> f32 {
    sample_landscape_full_m(wx, wz, seed).2
}

/// Verilen `(wx, wz)` konumundaki makro biyom kimliğini döndürür.
pub fn sample_biome_at(wx: f32, wz: f32, seed: u64) -> crate::biome_gen::BiomeId {
    let s = sample_macro_terrain(wx, wz, seed);
    let abs_lat = (1.0 - s.temp_base).clamp(0.0, 1.0);
    crate::biome_gen::classify_biome_dithered(abs_lat, s.temp_base, s.moisture, wx, wz, seed)
}

#[inline]
fn mc_spline(x: f32, knots: &[(f32, f32)]) -> f32 {
    if x <= knots[0].0 {
        return knots[0].1;
    }
    for w in knots.windows(2) {
        let (x0, y0) = w[0];
        let (x1, y1) = w[1];
        if x <= x1 {
            let t = ((x - x0) / (x1 - x0).max(1e-6)).clamp(0.0, 1.0);
            let s = t * t * (3.0 - 2.0 * t);
            return y0 + (y1 - y0) * s;
        }
    }
    knots[knots.len() - 1].1
}

#[inline]
fn sample_unmodified_terrain_m(
    wx: f32,
    wz: f32,
    seed: u64,
    with_micro: bool,
) -> (f32, f32, MacroTerrainSample, f32, f32, f32) {
    let s = sample_macro_terrain(wx, wz, seed);
    let (ox, oz) = seed_planet_offset(seed);
    let px = wx + ox;
    let pz = wz + oz;
    // `sky_hud.frag` ile %100 aynı fraktal kıyı şeridi kırılımı!
    let coast_break = (shared_fbm2(px * 0.000014 + 3.1, pz * 0.000014 - 5.7, 3) - 0.5) * 32.0;
    let base_e = s.base_elev_m + coast_break;

    let land_mask = ((base_e - (LANDSCAPE_WATER_Y_M - 2.0)) / 18.0).clamp(0.0, 1.0);

    // 1. Kara içi orta-ölçekli tepeler ve sırtlar (300..900 m ölçek — tektonik sınıra bağlı kalmadan her yerde doğal engebe)
    let hills = if land_mask > 0.001 {
        let h_broad = ((shared_fbm2(px * 0.0011 + 6.4, pz * 0.0011 - 3.8, 3) - 0.28) / 0.48)
            .clamp(0.0, 1.0);
        let h_ridge = ((shared_soft_ridged2(px * 0.0020 - 2.2, pz * 0.0020 + 5.1, 3) - 0.26)
            / 0.52)
            .clamp(0.0, 1.0);
        (h_broad * 40.0 + h_ridge.powf(1.35) * 36.0) * land_mask
    } else {
        0.0
    };

    // 1b. MC 1.18+ tarzı yerel Erosion + Peaks & Valleys (PV) kırık spline rölyefi (vadiler, tepeler, platolar, sivri dağlar)
    let (mc_relief, erosion) = if land_mask > 0.001 {
        let inland = smoothstep_f32(0.08, 0.65, land_mask);
        let erosion = shared_fbm2(px * 0.0026 + 13.7, pz * 0.0026 - 8.3, 3).clamp(0.0, 1.0);
        // Yumuşak yatay alan bükümü: tepe/plato konturlarının yuvarlak silindir/yumurta gibi görünmesini kırar
        let warp_x = (shared_fbm2(px * 0.0054 + 2.1, pz * 0.0054 - 7.4, 2) - 0.5) * 92.0;
        let warp_z = (shared_fbm2(px * 0.0054 - 6.3, pz * 0.0054 + 3.9, 2) - 0.5) * 92.0;
        let weird =
            shared_fbm2((px + warp_x) * 0.0036 + 9.3, (pz + warp_z) * 0.0036 - 4.7, 3) * 2.0 - 1.0;
        let pv = (1.0 - (3.0 * weird.abs() - 2.0).abs()).clamp(-1.0, 1.0);
        const PLAINS_KNOTS: [(f32, f32); 5] = [
            (-1.0, -6.0),
            (-0.55, -2.0),
            (0.0, 4.0),
            (0.55, 13.0),
            (1.0, 22.0),
        ];
        // Organik basamaklı/aşınmış yamaç profili
        const HILLS_KNOTS: [(f32, f32); 8] = [
            (-1.0, -12.0),
            (-0.55, -3.5),
            (-0.08, 6.0),
            (0.20, 22.0),
            (0.40, 34.0),
            (0.62, 52.0),
            (0.82, 64.0),
            (1.0, 76.0),
        ];
        const PEAKS_KNOTS: [(f32, f32); 6] = [
            (-1.0, -14.0),
            (-0.45, 4.0),
            (0.05, 42.0),
            (0.45, 92.0),
            (0.78, 128.0),
            (1.0, 156.0),
        ];
        let plains_w = smoothstep_f32(0.64, 0.80, erosion);
        let peaks_w = 1.0 - smoothstep_f32(0.32, 0.50, erosion);
        let hills_w = (1.0 - plains_w - peaks_w).max(0.0);
        let crag = shared_soft_ridged2(
            (px + warp_x * 0.45) * 0.0072 - 5.4,
            (pz + warp_z * 0.45) * 0.0072 + 2.9,
            3,
        );
        let crag_fine = shared_soft_ridged2(px * 0.0155 - 1.8, pz * 0.0155 + 7.3, 2);
        let crag_signed = (crag - 0.40) * 0.72 + (crag_fine - 0.42) * 0.28;
        let hill_slope_mask =
            smoothstep_f32(-0.15, 0.22, pv) * (0.45 + 0.55 * smoothstep_f32(0.85, 0.28, pv));
        let peak_slope_mask = smoothstep_f32(-0.12, 0.45, pv);
        let h_plains = mc_spline(pv, &PLAINS_KNOTS);
        let h_hills = mc_spline(pv, &HILLS_KNOTS)
            + crag_signed * 18.0 * hill_slope_mask
            + crag * 5.0 * smoothstep_f32(0.45, 0.90, pv);
        let h_peaks = mc_spline(pv, &PEAKS_KNOTS)
            + crag * 18.0 * smoothstep_f32(0.0, 0.85, pv)
            + crag_signed * 11.0 * peak_slope_mask;
        let raw = (h_plains * plains_w + h_hills * hills_w + h_peaks * peaks_w) * inland;
        (raw, erosion)
    } else {
        (0.0, 0.5)
    };

    // 2. Sıradağlar: tektonik sınırlarda ekstra büyük, ama levha içinde de düşük erosion bölgelerinde yerel dağ sırtları!
    let eff_uplift = s
        .mountain_uplift
        .max(0.30 * (1.0 - smoothstep_f32(0.30, 0.54, erosion)));
    let alpine_h = if eff_uplift > 0.01 && land_mask > 0.001 {
        let mw_x = (shared_fbm2(px * 0.00032 + 1.1, pz * 0.00032 - 2.4, 2) - 0.5) * 950.0;
        let mw_z = (shared_fbm2(px * 0.00032 - 3.7, pz * 0.00032 + 4.2, 2) - 0.5) * 950.0;
        let massif = ((shared_fbm2((px + mw_x) * 0.00048 + 1.7, (pz + mw_z) * 0.00048 - 2.3, 4)
            - 0.25)
            / 0.50)
            .clamp(0.0, 1.0);
        let ridge =
            ((shared_soft_ridged2((px + mw_x) * 0.00105 + 4.1, (pz + mw_z) * 0.00105 - 2.7, 4)
                - 0.22)
                / 0.56)
                .clamp(0.0, 1.0);
        let spur = ((shared_soft_ridged2(px * 0.0024 - 1.9, pz * 0.0024 + 3.4, 3) - 0.25) / 0.52)
            .clamp(0.0, 1.0);
        (massif.powf(1.2) * 105.0 + ridge.powf(1.35) * 145.0 + spur.powf(1.3) * 36.0)
            * eff_uplift
            * land_mask
    } else {
        0.0
    };

    // 3. Tektonik Rift / Ayrılma Kanyonları
    let canyon_h = if s.rift_canyon > 0.02 && land_mask > 0.001 {
        let cw2_x = (shared_fbm2(px * 0.00020 + 5.1, pz * 0.00020 - 3.3, 2) - 0.5) * 1100.0;
        let cw2_z = (shared_fbm2(px * 0.00020 - 7.4, pz * 0.00020 + 2.8, 2) - 0.5) * 1100.0;
        let pv_f = shared_fbm2((px + cw2_x) * 0.00022 + 3.1, (pz + cw2_z) * 0.00022 - 6.7, 3);
        let gorge_carve = (1.0 - ((pv_f - 0.50).abs() / 0.068).clamp(0.0, 1.0)).powf(1.4);
        let raw_mesa = 95.0 * (1.0 - gorge_carve * 0.88);
        let strata = (raw_mesa / 24.0).floor() * 24.0
            + smoothstep_f32(0.18, 0.82, (raw_mesa / 24.0).fract()) * 24.0;
        (raw_mesa * 0.45 + strata * 0.55) * s.rift_canyon * land_mask
    } else {
        0.0
    };

    let rolling = fbm2(wx * 0.0052, wz * 0.0052, seed ^ 0x2222, 3);
    let plain_smooth = smoothstep_f32(0.58, 0.86, erosion) * (1.0 - smoothstep_f32(0.15, 0.45, eff_uplift));
    let rolling_amp = 18.0 * (1.15 - erosion * 0.55) * (1.0 - plain_smooth * 0.25);
    let micro_amp = 1.8 * (1.0 - plain_smooth * 0.35);
    let micro = if with_micro {
        fbm2(wx * 0.036, wz * 0.036, seed ^ 0x3333, 2)
    } else {
        0.5
    };
    let base_macro = base_e + hills + alpine_h + canyon_h;
    let h_macro = if mc_relief < 0.0 && base_macro > LANDSCAPE_WATER_Y_M + 1.5 {
        (base_macro + mc_relief).max(LANDSCAPE_WATER_Y_M + 1.5)
    } else {
        base_macro + mc_relief
    };
    let h_unmod =
        h_macro + (rolling - 0.5) * rolling_amp * land_mask + (micro - 0.5) * micro_amp * land_mask;
    (h_unmod, h_macro, s, land_mask, rolling, erosion)
}

#[derive(Clone, Copy)]
struct CachedLakeCell {
    seed: u64,
    wgen_pack: u64,
    gx: i32,
    gz: i32,
    info: Option<(f32, f32, f32, f32, f32)>, // (cx, cz, radius, lake_y, lake_depth)
}

#[derive(Clone, Copy)]
struct LakeCacheRing {
    slots: [CachedLakeCell; 4],
    next_evict: usize,
}

impl LakeCacheRing {
    const fn empty() -> Self {
        const EMPTY_SLOT: CachedLakeCell = CachedLakeCell {
            seed: u64::MAX,
            wgen_pack: u64::MAX,
            gx: i32::MAX,
            gz: i32::MAX,
            info: None,
        };
        Self {
            slots: [EMPTY_SLOT; 4],
            next_evict: 0,
        }
    }
}

std::thread_local! {
    static TL_LAKE_CELL: std::cell::RefCell<LakeCacheRing> = const {
        std::cell::RefCell::new(LakeCacheRing::empty())
    };
}

#[inline]
fn sample_mountain_lake_at(wx: f32, wz: f32, seed: u64) -> Option<(f32, f32, f32)> {
    const LAKE_CELL_M: f32 = 440.0;
    let gx = (wx / LAKE_CELL_M).floor() as i32;
    let gz = (wz / LAKE_CELL_M).floor() as i32;
    let wgen_pack = active_world_gen_config().pack();

    let cell_info = TL_LAKE_CELL.with(|cell| {
        let mut ring = cell.borrow_mut();
        if let Some(slot) = ring
            .slots
            .iter()
            .find(|c| c.seed == seed && c.wgen_pack == wgen_pack && c.gx == gx && c.gz == gz)
        {
            return slot.info;
        }
        let computed = (|| {
            if hash2_seed(gx, gz, seed ^ 0x4C41_4B45) < 0.44 {
                return None;
            }
            let cx =
                (gx as f32 + 0.28 + hash2_seed(gx, gz, seed ^ 0x4C41_0001) * 0.44) * LAKE_CELL_M;
            let cz =
                (gz as f32 + 0.28 + hash2_seed(gx, gz, seed ^ 0x4C41_0002) * 0.44) * LAKE_CELL_M;
            let radius = 32.0 + hash2_seed(gx, gz, seed ^ 0x4C41_0003) * 44.0;
            let s_c = sample_macro_terrain(cx, cz, seed);
            if s_c.moisture <= 0.22 {
                return None;
            }
            let rim_d = radius * 1.12;
            let diag_d = rim_d * std::f32::consts::FRAC_1_SQRT_2;
            let h_c = sample_unmodified_terrain_m(cx, cz, seed, false).0;
            let h_n = sample_unmodified_terrain_m(cx, cz + rim_d, seed, false).0;
            let h_s = sample_unmodified_terrain_m(cx, cz - rim_d, seed, false).0;
            let h_e = sample_unmodified_terrain_m(cx + rim_d, cz, seed, false).0;
            let h_w = sample_unmodified_terrain_m(cx - rim_d, cz, seed, false).0;
            let h_ne = sample_unmodified_terrain_m(cx + diag_d, cz + diag_d, seed, false).0;
            let h_nw = sample_unmodified_terrain_m(cx - diag_d, cz + diag_d, seed, false).0;
            let h_se = sample_unmodified_terrain_m(cx + diag_d, cz - diag_d, seed, false).0;
            let h_sw = sample_unmodified_terrain_m(cx - diag_d, cz - diag_d, seed, false).0;
            let rim_min = h_n
                .min(h_s)
                .min(h_e)
                .min(h_w)
                .min(h_ne)
                .min(h_nw)
                .min(h_se)
                .min(h_sw);
            let rim_max = h_n
                .max(h_s)
                .max(h_e)
                .max(h_w)
                .max(h_ne)
                .max(h_nw)
                .max(h_se)
                .max(h_sw);
            if !(73.5..=246.0).contains(&rim_min) || (rim_max - rim_min) > 14.0 {
                return None;
            }
            if h_c > rim_min + 6.0 {
                return None;
            }
            let lake_y = ((rim_min - 1.5).clamp(72.0, 240.0) * 2.0).floor() * 0.5;
            // Prosedürel maksimum derinlik: 3.5 m (sığ vadi gölü) .. 16.5 m (derin krater/buzul gölü)
            let lake_depth = 3.5 + hash2_seed(gx, gz, seed ^ 0x4C41_0005).powf(1.35) * 13.0;
            Some((cx, cz, radius, lake_y, lake_depth))
        })();
        let idx = ring.next_evict;
        ring.next_evict = (idx + 1) % ring.slots.len();
        ring.slots[idx] = CachedLakeCell {
            seed,
            wgen_pack,
            gx,
            gz,
            info: computed,
        };
        computed
    });

    let (cx, cz, radius, lake_y, lake_depth) = cell_info?;
    let dx = wx - cx;
    let dz = wz - cz;
    let d2 = dx * dx + dz * dz;
    let max_r = radius * 2.05;
    if d2 > max_r * max_r {
        return None;
    }

    // Daire yerine uzatılmış + güçlü domain-warped organik doğal göl formu (koylar, burunlar, kıvrımlı kıyı!)
    let rot = hash2_seed(gx, gz, seed ^ 0x4C41_0006) * std::f32::consts::TAU;
    let (sr, cr) = rot.sin_cos();
    let aspect = 1.25 + hash2_seed(gx, gz, seed ^ 0x4C41_0007) * 0.85;
    let lx = dx * cr - dz * sr;
    let lz = (dx * sr + dz * cr) * aspect;
    let warp_amp = radius * 0.52;
    let wpx = (fbm2(wx * 0.014 + 3.1, wz * 0.014 - 7.4, seed ^ 0x4C41_0008, 3) - 0.5) * warp_amp;
    let wpz = (fbm2(wx * 0.014 - 5.2, wz * 0.014 + 4.9, seed ^ 0x4C41_0009, 3) - 0.5) * warp_amp;
    let warped_r = ((lx + wpx) * (lx + wpx) + (lz + wpz) * (lz + wpz)).sqrt() / radius;
    let cove_n = (fbm2(wx * 0.036, wz * 0.036, seed ^ 0x4C41_0004, 2) - 0.5) * 0.36;
    let r_norm = warped_r + cove_n;
    if r_norm >= 1.36 {
        return None;
    }
    // Göl tabanında prosedürel derinlik varyasyonu (sığ kumsallar + derin çukurlar + taşlık sırtlar)
    let bed_var = 0.55 + fbm2(wx * 0.022, wz * 0.022, seed ^ 0x4C41_000A, 3) * 0.75;
    Some((lake_y, r_norm, (lake_depth * bed_var).clamp(1.8, 18.5)))
}

/// 2B Worley hücresel kaya çıkıntısı üreteci: `(f1, f2 - f1, cell_rnd)`.
/// Düz Perlin konisi yerine üst üste binmiş, girintili çıkıntılı, kümeli taşlık dağ kütleleri üretir.
#[allow(dead_code)]
#[inline]

pub(crate) fn sample_landscape_full_m(wx: f32, wz: f32, seed: u64) -> (f32, f32, f32) {
    if is_water_test_scene(seed) {
        return sample_water_test_scene_m(wx, wz);
    }
    if active_world_gen_config().is_island_mode() {
        return sample_island_1km_m(wx, wz, seed);
    }
    let (mut h, h_macro, s, land_mask, rolling, erosion) =
        sample_unmodified_terrain_m(wx, wz, seed, true);
    let mut local_water_y = LANDSCAPE_WATER_Y_M;
    let mut river_factor = 0.0f32;

    // 4. Deniz seviyesi ova nehirleri ve D8 akışlı kademeli yüksek vadi akarsuları (`72..240 m`)
    let is_low_river = land_mask > 0.10 && h < 118.0 && s.mountain_uplift < 0.25 && s.moisture > 0.22;
    let is_high_valley = land_mask > 0.10
        && (76.0..=248.0).contains(&h_macro)
        && s.river_flux > 0.14
        && s.mountain_uplift < 0.58
        && s.moisture > 0.22
        && erosion > 0.42;

    if is_low_river || is_high_valley {
        let rw_x = (fbm2(wx * 0.00032 + 11.4, wz * 0.00032 - 4.2, seed ^ 0x6611, 2) - 0.5) * 440.0;
        let rw_z = (fbm2(wx * 0.00032 - 6.8, wz * 0.00032 + 9.5, seed ^ 0x6622, 2) - 0.5) * 440.0;
        let river_f = fbm2((wx + rw_x) * 0.00028, (wz + rw_z) * 0.00028, seed ^ 0x7711, 3);
        let flux_gain = (0.72 + s.river_flux * 1.30).clamp(0.72, 1.48);
        // Nehir boyunca bazı düz ovalarda genişleyerek doğal nehir gölü / menderes cebi oluşturur
        let lake_swell = if is_low_river {
            smoothstep_f32(0.58, 0.84, fbm2(wx * 0.0013 + 7.1, wz * 0.0013 - 2.9, seed ^ 0x7744, 2))
                * smoothstep_f32(84.0, 68.0, h_macro)
                * 0.028
        } else {
            0.0
        };
        let delta_boost = if is_low_river {
            smoothstep_f32(74.0, 64.0, h_macro) * smoothstep_f32(0.10, 0.40, s.river_flux) * 0.020
        } else {
            0.0
        };
        let river_half_w =
            (0.018 + s.river_flux * 0.015 + delta_boost + lake_swell).clamp(0.015, 0.068);
        let river_carve =
            (1.0 - ((river_f - 0.5).abs() / river_half_w).clamp(0.0, 1.0)).powf(1.55);

        let mut valley_w = 0.0f32;
        if is_high_valley && h_macro >= 76.0 && river_carve > 0.02 {
            let erosion_w = smoothstep_f32(0.42, 0.56, erosion);
            let flux_w = smoothstep_f32(0.14, 0.24, s.river_flux);
            let uplift_w = smoothstep_f32(0.58, 0.40, s.mountain_uplift);
            let moist_w = smoothstep_f32(0.22, 0.32, s.moisture);
            let alt_w = smoothstep_f32(76.0, 84.0, h_macro)
                * smoothstep_f32(248.0, 232.0, h_macro);
            let pre_w = erosion_w * flux_w * uplift_w * moist_w * alt_w;
            if pre_w > 0.01 {
                // Dik yamaçları asla 8 m basamaklara bölmemek için 4-yönlü yerel eğimi denetle (yalnızca pre_w > 0.01 nadir kanallarda)
                const SLOPE_D: f32 = 10.0;
                let hm_n = sample_unmodified_terrain_m(wx, wz + SLOPE_D, seed, false).1;
                let hm_s = sample_unmodified_terrain_m(wx, wz - SLOPE_D, seed, false).1;
                let hm_e = sample_unmodified_terrain_m(wx + SLOPE_D, wz, seed, false).1;
                let hm_w = sample_unmodified_terrain_m(wx - SLOPE_D, wz, seed, false).1;
                let grad_x = (hm_e - hm_w) / (2.0 * SLOPE_D);
                let grad_z = (hm_n - hm_s) / (2.0 * SLOPE_D);
                let grad_slope = (grad_x * grad_x + grad_z * grad_z).sqrt();
                let card_slope = (hm_n - h_macro)
                    .abs()
                    .max((hm_s - h_macro).abs())
                    .max((hm_e - h_macro).abs())
                    .max((hm_w - h_macro).abs())
                    / SLOPE_D;
                let local_slope = grad_slope.max(card_slope);
                if local_slope < 0.22 {
                    let slope_w = smoothstep_f32(0.22, 0.09, local_slope);
                    valley_w = slope_w * pre_w;
                }
            }
        }

        if valley_w > 0.001 {
            const STEP_M: f32 = 8.0;
            let terrace_f = (h_macro - 4.0) / STEP_M;
            let terrace_idx = terrace_f.floor();
            let terrace_frac = terrace_f - terrace_idx;
            let terrace_y = (terrace_idx * STEP_M).clamp(LANDSCAPE_WATER_Y_M, 240.0);
            let pool_mask = smoothstep_f32(0.08, 0.22, terrace_frac)
                * smoothstep_f32(0.92, 0.78, terrace_frac);
            if terrace_y > LANDSCAPE_WATER_Y_M + 2.0 && pool_mask > 0.001 {
                let lat_bank = smoothstep_f32(0.04, 0.16, river_carve)
                    * (1.0 - smoothstep_f32(0.26, 0.38, river_carve))
                    * smoothstep_f32(0.06, 0.24, pool_mask);
                let end_bank = smoothstep_f32(0.04, 0.16, pool_mask)
                    * (1.0 - smoothstep_f32(0.30, 0.44, pool_mask))
                    * smoothstep_f32(0.14, 0.28, river_carve);
                let edge_bank = smoothstep_f32(0.08, 0.22, valley_w)
                    * (1.0 - smoothstep_f32(0.38, 0.52, valley_w))
                    * smoothstep_f32(0.14, 0.28, river_carve)
                    * smoothstep_f32(0.14, 0.30, pool_mask);
                let bank_guard =
                    (lat_bank.max(end_bank) * smoothstep_f32(0.08, 0.34, valley_w)).max(edge_bank);
                if bank_guard > 0.001 {
                    let bank_target = terrace_y + 1.15;
                    if h < bank_target {
                        h += (bank_target - h) * bank_guard;
                    }
                }
                if river_carve > 0.14 && pool_mask > 0.04 {
                    let chan_t = smoothstep_f32(0.14, 0.48, river_carve) * pool_mask * valley_w;
                    let pool_bed = terrace_y - 2.8 + (rolling - 0.5) * 1.2;
                    h = h * (1.0 - chan_t) + pool_bed * chan_t;
                    river_factor = (river_carve * flux_gain * pool_mask * valley_w).clamp(0.0, 1.0);
                    if chan_t > 0.24
                        && pool_mask > 0.32
                        && valley_w > 0.42
                        && river_carve > 0.30
                        && h < terrace_y - 0.15
                    {
                        local_water_y = local_water_y.max(terrace_y);
                    }
                }
            }
        }
        let low_w = 1.0 - valley_w;
        if is_low_river && low_w > 0.001 {
            let valley_allow = smoothstep_f32(118.0, 74.0, h);
            let water_reach = smoothstep_f32(96.0, 74.0, h);
            let eff_carve = (river_carve * valley_allow * flux_gain * low_w).clamp(0.0, 1.0);
            if eff_carve > 0.001 {
                // Prosedürel değişken nehir/göl derinliği: sığ geçişler (1.8 m) -> derin menderes/göl çukurları (12.5 m)
                let depth_n = fbm2(wx * 0.0065 - 3.3, wz * 0.0065 + 5.1, seed ^ 0x7788, 3);
                let proc_depth = 1.8 + depth_n * 8.2 + (lake_swell / 0.028) * 3.5 + (rolling - 0.5) * 1.8;
                let water_bed = (LANDSCAPE_WATER_Y_M - proc_depth).clamp(48.0, LANDSCAPE_WATER_Y_M - 1.4);
                let gentle_valley = (h - 4.5).max(water_bed);
                let target_bed = gentle_valley * (1.0 - water_reach) + water_bed * water_reach;
                h = h * (1.0 - eff_carve) + target_bed * eff_carve;
                river_factor = river_factor.max((eff_carve * water_reach).clamp(0.0, 1.0));
            }
        }
    }

    // 5. Organik yüksek dağ & vadi gölleri (72..240 m, yumuşak doğal kıyı eğimli + prosedürel derinlikli)
    if let Some((lake_y, r_norm, lake_depth)) = sample_mountain_lake_at(wx, wz, seed) {
        if r_norm < 1.12 {
            local_water_y = local_water_y.max(lake_y);
        }
        if r_norm < 1.34 {
            // Yumuşak kıyı: dik çanak duvarı yerine geniş, kademeli eğim (shore_t) ve
            // suya doğru üstel olmayan, kıyıdan derine uzanan kaşık profili.
            let bowl = smoothstep_f32(1.08, 0.12, r_norm);
            let target_bed = lake_y - lake_depth * bowl * bowl.sqrt();
            let shore_h = lake_y + 1.15 * smoothstep_f32(1.34, 1.0, r_norm);
            let target = if r_norm < 1.08 { target_bed } else { shore_h };
            let carve_t = smoothstep_f32(1.34, 0.62, r_norm);
            h = h * (1.0 - carve_t) + target * carve_t;
        }
    }

    let cfg = active_world_gen_config();
    if !cfg.is_default() {
        let m_scale = cfg.mountain_scale();
        let sea_off = cfg.terrain_sea_offset_m();
        if (m_scale - 1.0).abs() > 0.001 {
            if h > LANDSCAPE_WATER_Y_M {
                h = LANDSCAPE_WATER_Y_M + (h - LANDSCAPE_WATER_Y_M) * m_scale;
            }
            if local_water_y > LANDSCAPE_WATER_Y_M {
                local_water_y = LANDSCAPE_WATER_Y_M + (local_water_y - LANDSCAPE_WATER_Y_M) * m_scale;
            }
        }
        h += sea_off;
        local_water_y = (local_water_y + sea_off).max(LANDSCAPE_WATER_Y_M);
    }

    (h.clamp(4.0, LANDSCAPE_WATER_Y_M + 360.0), river_factor, local_water_y)
}
