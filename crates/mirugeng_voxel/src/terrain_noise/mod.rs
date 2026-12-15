//! Prosedürel gürültü, gezegen iklimi, yükseklik haritası ve yeraltı mağara/kristal alanı.

#[cfg(test)]
mod tests;

use std::sync::atomic::{AtomicU64, Ordering};

use crate::greedy_mesher::LANDSCAPE_WATER_Y_M;

/// Dünya oluşturma parametreleri (Boyut km, Deniz Oranı, Biyom Modu, Dağ Şiddeti).
/// Tüm arka plan chunk işçileri ve shader-uyumlu yükseklik sorguları lock-free `AtomicU64` üzerinden okur.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorldGenConfig {
    /// `0=2 KM`, `1=8 KM`, `2=32 KM`, `3=128 KM`, `4=SINIRSIZ`
    pub size_idx: u8,
    /// `0=AZ DENIZ`, `1=DENGELI`, `2=TAKIMADA`, `3=OKYANUS`
    pub sea_idx: u8,
    /// `0=TUM BIYOMLAR`, `1=ORMAN`, `2=TAYGA / KAR`, `3=COL / SAVAN`, `4=YAGMUR ORMANI`
    pub biome_idx: u8,
    /// `0=DUZ (0.55x)`, `1=NORMAL (1.0x)`, `2=DIK DAGLAR (1.45x)`
    pub mountain_idx: u8,
}

impl Default for WorldGenConfig {
    fn default() -> Self {
        Self {
            size_idx: 0,     // 2 KM ADA (R=1000 m, varsayılan odaklı oyun alanı)
            sea_idx: 1,      // DENGELI
            biome_idx: 1,    // ORMAN (Tek biyom: yeşil çayır + orman + taşlık dağ)
            mountain_idx: 1, // NORMAL
        }
    }
}

impl WorldGenConfig {
    pub const SIZE_COUNT: u8 = 5;
    pub const SEA_COUNT: u8 = 4;
    pub const BIOME_COUNT: u8 = 5;
    pub const MOUNTAIN_COUNT: u8 = 3;

    /// `size_idx == 0` seçiliyse tam 1 km çapında (`R = 500 m`) denizle çevrili tek biyomlu ada modu aktiftir.
    #[inline]
    pub const fn is_island_mode(self) -> bool {
        self.size_idx == 0
    }

    #[inline]
    pub const fn is_default(self) -> bool {
        self.size_idx == 0 && self.sea_idx == 1 && self.biome_idx == 1 && self.mountain_idx == 1
    }

    #[inline]
    pub const fn pack(self) -> u64 {
        (self.size_idx as u64)
            | ((self.sea_idx as u64) << 8)
            | ((self.biome_idx as u64) << 16)
            | ((self.mountain_idx as u64) << 24)
    }

    #[inline]
    pub const fn unpack(bits: u64) -> Self {
        Self {
            size_idx: ((bits & 0xFF) as u8) % Self::SIZE_COUNT,
            sea_idx: (((bits >> 8) & 0xFF) as u8) % Self::SEA_COUNT,
            biome_idx: (((bits >> 16) & 0xFF) as u8) % Self::BIOME_COUNT,
            mountain_idx: (((bits >> 24) & 0xFF) as u8) % Self::MOUNTAIN_COUNT,
        }
    }

    /// Seçili gezegen yarıçapı (metre): ada modunda düz doğal ufuk için standart Ay yarıçapı kullanılır.
    #[inline]
    pub const fn planet_radius_m(self) -> f32 {
        match self.size_idx {
            0 => crate::planet_sim::PLANET_RADIUS_M, // 1 KM ADA (düzgün ufuk eğriliği)
            1 => 250_000.0,                          // R = 250 km
            2 => 500_000.0,                          // R = 500 km
            3 => 1_000_000.0,                        // R = 1,000 km
            _ => crate::planet_sim::PLANET_RADIUS_M, // R = 1,737.4 km (Ay)
        }
    }

    #[inline]
    pub const fn planet_equator_z_m(self) -> f32 {
        self.planet_radius_m()
            * (crate::planet_sim::PLANET_EQUATOR_Z_M / crate::planet_sim::PLANET_RADIUS_M)
    }

    #[inline]
    pub const fn terrain_sea_offset_m(self) -> f32 {
        match self.sea_idx {
            0 => 28.0,  // AZ DENIZ (arazi +28 m yukarı)
            1 => 0.0,   // DENGELI
            2 => -24.0, // TAKIMADA
            _ => -46.0, // OKYANUS
        }
    }

    #[inline]
    pub const fn mountain_scale(self) -> f32 {
        match self.mountain_idx {
            0 => 0.55,
            1 => 1.0,
            _ => 1.45,
        }
    }

    #[inline]
    pub const fn size_label(self) -> &'static str {
        match self.size_idx {
            0 => "2 KM ADA (R=1000M)",
            1 => "R=250 KM (ORTA)",
            2 => "R=500 KM (GENIS)",
            3 => "R=1000 KM (DEV)",
            _ => "R=1737 KM (AY)",
        }
    }

    #[inline]
    pub const fn sea_label(self) -> &'static str {
        match self.sea_idx {
            0 => "AZ DENIZ",
            1 => "DENGELI",
            2 => "TAKIMADA",
            _ => "OKYANUS",
        }
    }

    #[inline]
    pub const fn biome_label(self) -> &'static str {
        match self.biome_idx {
            0 => "TUM BIYOMLAR",
            1 => "ORMAN",
            2 => "TAYGA / KAR",
            3 => "COL / SAVAN",
            _ => "YAGMUR ORMANI",
        }
    }

    #[inline]
    pub const fn mountain_label(self) -> &'static str {
        match self.mountain_idx {
            0 => "DUZ (0.55X)",
            1 => "NORMAL (1.0X)",
            _ => "DIK (1.45X)",
        }
    }
}

static ACTIVE_WORLD_GEN_CONFIG: AtomicU64 = AtomicU64::new(WorldGenConfig {
    size_idx: 0,
    sea_idx: 1,
    biome_idx: 1,
    mountain_idx: 1,
}
.pack());

#[inline]
pub fn set_active_world_gen_config(cfg: WorldGenConfig) {
    ACTIVE_WORLD_GEN_CONFIG.store(cfg.pack(), Ordering::Relaxed);
}

#[inline]
pub fn active_world_gen_config() -> WorldGenConfig {
    WorldGenConfig::unpack(ACTIVE_WORLD_GEN_CONFIG.load(Ordering::Relaxed))
}
use crate::{hash3_f32, material};

#[inline]
fn smooth2(t: f32) -> f32 {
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

fn fbm2(mut x: f32, mut z: f32, seed: u64, octaves: usize) -> f32 {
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

std::thread_local! {
    static TL_PLANET_ATLAS: std::cell::RefCell<Option<std::sync::Arc<crate::planet_sim::PlanetAtlas>>> =
        const { std::cell::RefCell::new(None) };
}

#[inline]
fn sample_planet_atlas_fast(wx: f32, wz: f32, seed: u64) -> crate::planet_sim::PlanetSample {
    TL_PLANET_ATLAS.with(|cell| {
        let mut opt = cell.borrow_mut();
        let needs_refresh = match opt.as_ref() {
            Some(a) => a.seed != seed,
            None => true,
        };
        if needs_refresh {
            *opt = Some(crate::planet_sim::get_or_build_planet_atlas(seed));
        }
        opt.as_ref().unwrap().sample(wx, wz)
    })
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
    let s = sample_planet_atlas_fast(wx, wz, seed);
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
fn smoothstep_f32(edge0: f32, edge1: f32, x: f32) -> f32 {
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
) -> (f32, f32, crate::planet_sim::PlanetSample, f32, f32, f32) {
    let s = sample_planet_atlas_fast(wx, wz, seed);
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
            let s_c = sample_planet_atlas_fast(cx, cz, seed);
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
            let jx = 0.16 + 0.68 * hash2_seed(nx, nz, seed ^ 0xC4A9_0001);
            let jz = 0.16 + 0.68 * hash2_seed(nx, nz, seed ^ 0xC4A9_0002);
            let rx = (nx as f32 + jx) - px;
            let rz = (nz as f32 + jz) - pz;
            let d = (rx * rx + rz * rz).sqrt();
            if d < f1 {
                f2 = f1;
                f1 = d;
                best_rnd = hash2_seed(nx, nz, seed ^ 0xC4A9_0003);
            } else if d < f2 {
                f2 = d;
            }
        }
    }
    (f1, (f2 - f1).max(0.0), best_rnd)
}

/// Tam 1 km çapında (`R = 500 m`) denizle çevrili tek biyomlu ada üreteci:
/// Her seed için benzersiz 1 km ada yerleşim planı (yarımadalar, koylar, dağ zirveleri, iç göl, adacıklar).
#[derive(Clone, Copy, Debug)]
pub struct IslandBlueprint {
    pub cos_a: f32,
    pub sin_a: f32,
    pub core_sx: f32,
    pub core_sz: f32,
    pub pen1: (f32, f32, f32), // (lx, lz, radius)
    pub pen2: (f32, f32, f32),
    pub bay1: (f32, f32, f32, f32), // (lx, lz, radius, depth)
    pub bay2: (f32, f32, f32, f32),
    pub islet1: (f32, f32, f32),
    pub islet2: (f32, f32, f32),
    pub mtn_main: (f32, f32, f32, f32), // (lx, lz, radius, height_mult)
    pub mtn_sub1: (f32, f32, f32, f32),
    pub mtn_sub2: (f32, f32, f32, f32),
    pub lake: (f32, f32, f32), // (lx, lz, radius)
    pub stream_phase: f32,
    pub stream_amp: f32,
}

impl IslandBlueprint {
    #[inline]
    pub fn from_seed(seed: u64) -> Self {
        let mut s = seed ^ 0x9E37_79B9_7F4A_7C15;
        let mut next = || -> f32 {
            s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (((s >> 40) & 0xFFFFFF) as f32) / 16_777_216.0
        };
        let range = |u: f32, lo: f32, hi: f32| lo + u * (hi - lo);

        let angle = next() * std::f32::consts::TAU;
        let core_sx = range(next(), 0.84, 1.12);
        let core_sz = range(next(), 0.86, 1.14);

        let pen1 = (
            range(next(), 310.0, 530.0),
            range(next(), -140.0, 290.0),
            range(next(), 390.0, 530.0),
        );
        let pen2 = (
            -range(next(), 300.0, 520.0),
            range(next(), -250.0, 230.0),
            range(next(), 370.0, 510.0),
        );

        let bay1 = (
            range(next(), -230.0, 190.0),
            range(next(), 590.0, 730.0),
            range(next(), 310.0, 440.0),
            range(next(), 0.34, 0.50),
        );
        let bay2_side = if next() > 0.5 { 1.0 } else { -1.0 };
        let bay2 = (
            bay2_side * range(next(), 550.0, 710.0),
            range(next(), -390.0, 90.0),
            range(next(), 220.0, 330.0),
            range(next(), 0.22, 0.36),
        );

        let i1_ang = range(next(), -0.9, 0.8);
        let i1_r = range(next(), 750.0, 870.0);
        let islet1 = (i1_ang.cos() * i1_r, i1_ang.sin() * i1_r, range(next(), 96.0, 144.0));
        let i2_ang = i1_ang + range(next(), 2.2, 4.1);
        let i2_r = range(next(), 740.0, 860.0);
        let islet2 = (i2_ang.cos() * i2_r, i2_ang.sin() * i2_r, range(next(), 84.0, 128.0));

        let mtn_main = (
            range(next(), -190.0, 210.0),
            -range(next(), 230.0, 390.0),
            range(next(), 430.0, 550.0),
            range(next(), 0.88, 1.18),
        );
        let mtn_sub1 = (
            mtn_main.0 - range(next(), 210.0, 370.0),
            mtn_main.1 + range(next(), -70.0, 170.0),
            range(next(), 270.0, 370.0),
            range(next(), 0.62, 0.86),
        );
        let mtn_sub2 = (
            mtn_main.0 + range(next(), 200.0, 360.0),
            mtn_main.1 + range(next(), -50.0, 190.0),
            range(next(), 250.0, 350.0),
            range(next(), 0.52, 0.78),
        );

        let lake = (
            range(next(), -190.0, 170.0),
            range(next(), 90.0, 230.0),
            range(next(), 105.0, 165.0),
        );
        let stream_phase = next() * std::f32::consts::TAU;
        let stream_amp = range(next(), 64.0, 130.0);

        Self {
            cos_a: angle.cos(),
            sin_a: angle.sin(),
            core_sx,
            core_sz,
            pen1,
            pen2,
            bay1,
            bay2,
            islet1,
            islet2,
            mtn_main,
            mtn_sub1,
            mtn_sub2,
            lake,
            stream_phase,
            stream_amp,
        }
    }

    #[inline]
    pub fn to_world(&self, lx: f32, lz: f32) -> (f32, f32) {
        (lx * self.cos_a + lz * self.sin_a, -lx * self.sin_a + lz * self.cos_a)
    }

    #[inline]
    pub fn to_local(&self, wx: f32, wz: f32) -> (f32, f32) {
        (wx * self.cos_a - wz * self.sin_a, wx * self.sin_a + wz * self.cos_a)
    }
}

/// Seed'e göre 1 km ada yerel koordinat dönüşümü (her seed'de farklı pusula yönü ve koy/dağ yerleşimi).
#[inline]
pub fn island_seed_basis(seed: u64) -> (f32, f32) {
    let bp = IslandBlueprint::from_seed(seed);
    (bp.cos_a, bp.sin_a)
}

/// Yumuşak kenarlı jeolojik teras fonksiyonu (keskin yapay merdiven yerine doğal kaya katmanı).
#[inline]
fn smooth_terrace(val: f32, steps: f32, sharpness: f32) -> f32 {
    let s = val * steps;
    let fl = s.floor();
    let fr = s - fl;
    let smooth_fr = smoothstep_f32(0.5 - sharpness, 0.5 + sharpness, fr);
    (fl + smooth_fr) / steps
}

/// Ridged multifractal 2B gürültü (`0.0..1.0`) — keskin dağ sırtları ve erozyon vadileri.
#[inline]
fn ridged_fbm2(x: f32, z: f32, seed: u64, octaves: u32) -> f32 {
    let mut sum = 0.0f32;
    let mut amp = 0.54f32;
    let mut freq = 1.0f32;
    let mut norm = 0.0f32;
    let mut weight = 1.0f32;
    for o in 0..octaves {
        let n = vnoise2(x * freq, z * freq, seed.wrapping_add(o as u64 * 173));
        let mut ridge = 1.0 - (n * 2.0 - 1.0).abs();
        ridge = ridge * ridge * weight;
        weight = (ridge * 1.85).clamp(0.15, 1.0);
        sum += ridge * amp;
        norm += amp;
        freq *= 2.05;
        amp *= 0.48;
    }
    if norm > 0.0 {
        (sum / norm).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// 2 km Çapında (`R ≈ 1000 m`) Prosedürel Ada v2 (Lay of the Land standardı):
/// - Her seed için `IslandBlueprint` ile farklı yarımada, 2 koy, 2 adacık, dağ yerleşimi ve iç göl
/// - Sığ koylarda doğal kum bankaları (sandbar) ve su altı kayalık resif kümeleri
/// - Ridged erozyonlu + Worley kayalık çıkıntılı + yumuşak teraslı taşlık dağ ve plato sırtı (`y = 155..235 m`)
#[inline]
fn sample_island_1km_m(wx: f32, wz: f32, seed: u64) -> (f32, f32, f32) {
    let cfg = active_world_gen_config();
    let r = (wx * wx + wz * wz).sqrt();

    // Hızlı çıkış: adanın dışındaki açık okyanus (tamamen düz 36 m derin taban -> Greedy Mesher chunk başına 2 üçgen!)
    if r > 1220.0 {
        return (28.0, 0.0, LANDSCAPE_WATER_Y_M);
    }

    let bp = IslandBlueprint::from_seed(seed);
    let (lx, lz) = bp.to_local(wx, wz);

    // 1. Seed'e özel organik çok-loblu ada silüeti + 2 koy + 2 kıyı adacığı (2 km çap)
    let warp_x = (fbm2(wx * 0.0019 + 3.1, wz * 0.0019 - 5.2, seed ^ 0xA1D1, 3) - 0.5) * 230.0;
    let warp_z = (fbm2(wx * 0.0019 - 7.4, wz * 0.0019 + 4.8, seed ^ 0xA1D2, 3) - 0.5) * 230.0;
    let bx = lx + warp_x;
    let bz = lz + warp_z;

    let d_core = ((bx * bp.core_sx).powi(2) + (bz * bp.core_sz).powi(2)).sqrt() / 870.0;
    let d_pen1 = (((bx - bp.pen1.0) * 1.06).powi(2) + ((bz - bp.pen1.1) * 1.24).powi(2)).sqrt()
        / bp.pen1.2;
    let d_pen2 = (((bx - bp.pen2.0) * 1.10).powi(2) + ((bz - bp.pen2.1) * 1.20).powi(2)).sqrt()
        / bp.pen2.2;
    let lobe_d = d_core.min(d_pen1).min(d_pen2);

    let d_bay1 = (((bx - bp.bay1.0) * 1.12).powi(2) + ((bz - bp.bay1.1) * 0.95).powi(2)).sqrt();
    let d_bay2 = (((bx - bp.bay2.0) * 1.05).powi(2) + ((bz - bp.bay2.1) * 1.05).powi(2)).sqrt();
    let bay_cut = smoothstep_f32(bp.bay1.2, 84.0, d_bay1) * bp.bay1.3
        + smoothstep_f32(bp.bay2.2, 68.0, d_bay2) * bp.bay2.3;

    let cliff_n = fbm2(wx * 0.0032 + 11.2, wz * 0.0032 - 8.7, seed ^ 0xC11F, 2);
    let bay_soft = smoothstep_f32(bp.bay1.2 + 110.0, 190.0, d_bay1)
        .max(smoothstep_f32(bp.bay2.2 + 90.0, 160.0, d_bay2) * 0.85);
    let cliff_strength =
        (smoothstep_f32(0.46, 0.72, cliff_n) * (1.0 - bay_soft * 0.92)).clamp(0.0, 1.0);

    // Dış sınır yumuşak çöküşü: çarpma değil çıkarma (negatif denizi 0'a çekip 1.1 km'de halka ada yapmaz!)
    let outer_falloff = smoothstep_f32(860.0, 1120.0, r) * 1.25;
    let signed_land = (1.0 - lobe_d - bay_cut - outer_falloff).clamp(-0.6, 1.0);
    let edge_lo = -0.06 - (1.0 - cliff_strength) * 0.11;
    let edge_hi = 0.09 + (1.0 - cliff_strength) * 0.14;
    let island_mask = smoothstep_f32(edge_lo, edge_hi, signed_land);
    let inner_mask = smoothstep_f32(0.08, 0.42, signed_land);

    // 2. Zengin deniz tabanı (sığ kum bankaları + resif kayalıkları) + dalgalı çayır platosu + falezler
    let rolling = fbm2(wx * 0.0048 + 1.7, wz * 0.0048 - 3.3, seed ^ 0x1510, 3);
    let detail = fbm2(wx * 0.0155 - 5.4, wz * 0.0155 + 2.8, seed ^ 0x1511, 2);
    let micro = vnoise2(wx * 0.042, wz * 0.042, seed ^ 0x1512);

    // Temiz, pürüzsüz, düz/yumuşak eğimli deniz tabanı (gereksiz Worley tümsekleri/kabartmaları yok!):
    // Kıyıdan açıldıkça yumuşakça 36 m derinliğe iner; Greedy Mesher düz tabanı tek quad'a (2 üçgen) sıkıştırır.
    let shoal_ring = smoothstep_f32(-0.32, 0.0, signed_land);
    let sea_floor = 28.0 + shoal_ring * (28.5 + rolling * 3.5);

    let raw_meadow = rolling * 0.75 + detail * 0.25;
    let meadow_terraced = raw_meadow * 0.68 + smooth_terrace(raw_meadow, 4.0, 0.24) * 0.32;
    let mut land_h = 65.4 + meadow_terraced * 21.0 + micro * 1.8 + inner_mask * 7.5;

    let coast_rim = smoothstep_f32(0.02, 0.14, signed_land) * smoothstep_f32(0.45, 0.12, signed_land);
    if cliff_strength > 0.05 && coast_rim > 0.02 {
        // Yapay yuvarlak Worley tepecikleri yerine yumuşak organik kıyı kayalığı
        let crag_cl = fbm2(wx * 0.014, wz * 0.014, seed ^ 0xC0A5, 3);
        land_h += cliff_strength * coast_rim * (7.5 + crag_cl * 9.0);
    }

    // 3. Keskin, kayalık ve erozyonlu Alp zirve sırtları (çok ölçekli alan-bükümlü Ridged Multifractal + buzul olukları + kaya basamakları)
    let m_warp_x = (fbm2(wx * 0.0024, wz * 0.0024, seed ^ 0xD461, 2) - 0.5) * 145.0;
    let m_warp_z = (fbm2(wx * 0.0024 + 9.3, wz * 0.0024 - 4.7, seed ^ 0xD462, 2) - 0.5) * 145.0;
    let mx = lx + m_warp_x;
    let mz = lz + m_warp_z;

    let d_main = (((mx - bp.mtn_main.0) * 0.80).powi(2) + ((mz - bp.mtn_main.1) * 1.12).powi(2)).sqrt();
    let d_sub1 = (((mx - bp.mtn_sub1.0) * 0.92).powi(2) + ((mz - bp.mtn_sub1.1) * 1.15).powi(2)).sqrt();
    let d_sub2 = (((mx - bp.mtn_sub2.0) * 1.04).powi(2) + ((mz - bp.mtn_sub2.1) * 0.94).powi(2)).sqrt();
    let mtn_env = (smoothstep_f32(bp.mtn_main.2, 28.0, d_main) * bp.mtn_main.3)
        .max(smoothstep_f32(bp.mtn_sub1.2, 24.0, d_sub1) * bp.mtn_sub1.3)
        .max(smoothstep_f32(bp.mtn_sub2.2, 26.0, d_sub2) * bp.mtn_sub2.3)
        .min(1.20)
        * smoothstep_f32(0.06, 0.36, signed_land);

    if mtn_env > 0.002 {
        // İkinci aşama yüksek frekanslı alan bükümü: sırtların ızgara hizalı değil organik kırık hatlar çizmesini sağlar
        let crag_wx = (fbm2(wx * 0.0095 + 4.3, wz * 0.0095 - 7.1, seed ^ 0xA1DC, 2) - 0.5) * 44.0;
        let crag_wz = (fbm2(wx * 0.0095 - 8.2, wz * 0.0095 + 3.6, seed ^ 0xA1DD, 2) - 0.5) * 44.0;
        let rw_x = wx + m_warp_x * 0.55 + crag_wx;
        let rw_z = wz + m_warp_z * 0.55 + crag_wz;
        // Yan payandalar ve buzul olukları için döndürülmüş koordinat ekseni (doğal çapraz dallanma)
        let rot_x = rw_x * 0.80 - rw_z * 0.60;
        let rot_z = rw_x * 0.60 + rw_z * 0.80;

        // 1) Ana bıçak sırtı Alp arête hatları (5 oktav keskin sırt)
        let ridge_macro = ridged_fbm2(rw_x * 0.0030 + 2.3, rw_z * 0.0030 - 4.1, seed ^ 0xA1D9, 5);
        let spine_sharp = ridge_macro.powf(1.45);
        // 2) Çapraz kaya payandaları / çıkıntılı yan sırtlar (buttresses)
        let ridge_spur = ridged_fbm2(rot_x * 0.0068 - 6.1, rot_z * 0.0068 + 1.9, seed ^ 0xA1DA, 4);
        let buttress = ridge_spur.powf(1.55);
        // 3) Üst zirve dişleri ve sarp kaya kuleleri (spires & crags)
        let ridge_crag = ridged_fbm2(
            (wx + crag_wx * 0.5) * 0.0155 + 3.7,
            (wz + crag_wz * 0.5) * 0.0155 - 5.2,
            seed ^ 0xA1DE,
            3,
        );
        // 4) Aşınmış yamaç olukları / çığ kulvarları (couloirs & gullies)
        let gully_n = ridged_fbm2(rot_x * 0.0115 + 11.2, rot_z * 0.0115 - 8.4, seed ^ 0xA1DF, 3);
        let gully_cut = smoothstep_f32(0.46, 0.08, gully_n).powf(1.5);
        let rock_chisel = (fbm2(wx * 0.028 + 1.7, wz * 0.028 - 3.3, seed ^ 0xA1DB, 2) - 0.5) * 7.5;

        // Zarf profili: eteklerde çayırdan yumuşak yükselir, yukarıda keskin sırtlara ve sarp sivri zirvelere dönüşür
        let peak_curve = mtn_env.powf(1.28);
        let high_env = smoothstep_f32(0.20, 0.92, mtn_env);
        let spire_env = smoothstep_f32(0.48, 1.12, mtn_env);
        let flank_mask =
            smoothstep_f32(0.14, 0.45, mtn_env) * (1.0 - smoothstep_f32(0.85, 1.18, mtn_env) * 0.55);

        let spine = 0.24 + 0.76 * spine_sharp;
        let main_mass = peak_curve * spine * 148.0;
        let spurs = buttress * 36.0 * mtn_env.powf(0.95);
        let crag_spires = ridge_crag.powf(1.6) * (16.0 * high_env + 24.0 * spire_env);
        let gully_carve = gully_cut * 22.0 * flank_mask;
        let raw_lift = (main_mass + spurs + crag_spires - gully_carve).max(0.0);

        // Eğimli, kırık jeolojik kaya rafları (karın tutunabileceği doğal Alp çıkıntıları, yatay halka yok)
        let ledge_warp = (fbm2(wx * 0.014 - 2.1, wz * 0.014 + 6.4, seed ^ 0xA1E0, 2) - 0.5) * 9.0;
        let ledge_base = (raw_lift + ledge_warp).max(0.0);
        let terraced_lift = smooth_terrace(ledge_base / 180.0, 11.0, 0.22) * 180.0;
        let ledge_mask = smoothstep_f32(0.24, 0.72, mtn_env) * (0.28 + 0.34 * ridge_crag);
        let sculpted_lift = raw_lift + (terraced_lift - ledge_base) * ledge_mask * 0.38;

        let chisel_mask = smoothstep_f32(0.18, 0.75, mtn_env);
        let mtn_lift = (sculpted_lift + rock_chisel * chisel_mask).max(0.0) * cfg.mountain_scale();
        land_h += mtn_lift;
    }

    let mut h = sea_floor * (1.0 - island_mask) + land_h * island_mask;

    // 4. Doğal arazi çöküntüleri ve kıvrımlı vadi/dere ağı (sabit zorunlu göl yok!):
    // Seed'e göre 0, 1 veya daha fazla organik gölet/lagün ve doğal vadi deresi kendiliğinden oluşur.
    let mut river_factor = 0.0f32;
    if island_mask > 0.08 && mtn_env < 0.34 {
        let lowland = smoothstep_f32(0.34, 0.06, mtn_env) * smoothstep_f32(0.08, 0.30, island_mask);

        // A) Doğal çöküntü göletleri / iç lagünler (organik alan-bükümlü havza gürültüsü)
        let bx_w = wx + (fbm2(wx * 0.0045 + 2.1, wz * 0.0045 - 6.3, seed ^ 0xB451, 2) - 0.5) * 75.0;
        let bz_w = wz + (fbm2(wx * 0.0045 - 5.9, wz * 0.0045 + 3.7, seed ^ 0xB452, 2) - 0.5) * 75.0;
        let basin_n = fbm2(bx_w * 0.0023 + 11.4, bz_w * 0.0023 - 8.2, seed ^ 0xB453, 3);
        if basin_n < 0.36 && inner_mask > 0.14 {
            let basin_t = smoothstep_f32(0.36, 0.19, basin_n) * lowland * smoothstep_f32(0.14, 0.38, inner_mask);
            let pond_bed = 49.0 + smoothstep_f32(0.19, 0.36, basin_n) * 12.5 + detail * 2.0;
            h = h * (1.0 - basin_t) + pond_bed * basin_t;
            river_factor = river_factor.max(basin_t * 0.85);
        }

        // B) Doğal sıfır-geçişli (zero-crossing) kıvrımlı vadi & dere ağı
        let rx_w = wx + (fbm2(wx * 0.0030 - 3.3, wz * 0.0030 + 7.1, seed ^ 0x57A1, 2) - 0.5) * 140.0;
        let rz_w = wz + (fbm2(wx * 0.0030 + 8.4, wz * 0.0030 - 2.9, seed ^ 0x57A2, 2) - 0.5) * 140.0;
        let river_field = (fbm2(rx_w * 0.00145, rz_w * 0.00145, seed ^ 0x57A3, 3) - 0.5).abs();
        // Geniş yumuşak vadi eğimi (kıyı şevleri dik kesilmez)
        if river_field < 0.095 {
            let valley_t = smoothstep_f32(0.095, 0.022, river_field) * lowland;
            let bank_target = LANDSCAPE_WATER_Y_M + 1.6 + smoothstep_f32(0.022, 0.095, river_field) * 6.5 + detail * 1.2;
            if h > bank_target {
                h = h * (1.0 - valley_t * 0.82) + bank_target * (valley_t * 0.82);
            }
        }
        // Yumuşak tabanlı doğal dere yatağı
        if river_field < 0.028 {
            let carve = smoothstep_f32(0.028, 0.005, river_field) * lowland;
            let bed = 59.8 + detail * 1.4;
            h = h * (1.0 - carve) + bed * carve;
            river_factor = river_factor.max(carve);
        }
    }

    let sea_off = cfg.terrain_sea_offset_m();
    h += sea_off;

    (h.clamp(4.0, LANDSCAPE_WATER_Y_M + 220.0), river_factor, LANDSCAPE_WATER_Y_M)
}

/// Arazi yüksekliği (m), nehir kanalı faktörü (`0.0..1.0`) ve yerel su seviyesi (`64..240 m`) döndürür.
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

#[inline]
fn hash3_seed(ix: i32, iy: i32, iz: i32, seed: u64) -> f32 {
    let mut h = (ix as i64 as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (iy as i64 as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9)
        ^ (iz as i64 as u64).wrapping_mul(0x94D0_49BB_1331_11EB)
        ^ seed;
    h = (h ^ (h >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h = (h ^ (h >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    (((h ^ (h >> 31)) >> 40) as f32) / ((1u32 << 24) as f32)
}

#[inline]
fn vnoise3(x: f32, y: f32, z: f32, seed: u64) -> f32 {
    let fx = x.floor();
    let fy = y.floor();
    let fz = z.floor();
    let ix = fx as i32;
    let iy = fy as i32;
    let iz = fz as i32;
    let ux = smooth2(x - fx);
    let uy = smooth2(y - fy);
    let uz = smooth2(z - fz);

    let c000 = hash3_seed(ix, iy, iz, seed);
    let c100 = hash3_seed(ix + 1, iy, iz, seed);
    let c010 = hash3_seed(ix, iy + 1, iz, seed);
    let c110 = hash3_seed(ix + 1, iy + 1, iz, seed);
    let c001 = hash3_seed(ix, iy, iz + 1, seed);
    let c101 = hash3_seed(ix + 1, iy, iz + 1, seed);
    let c011 = hash3_seed(ix, iy + 1, iz + 1, seed);
    let c111 = hash3_seed(ix + 1, iy + 1, iz + 1, seed);

    let x00 = c000 + (c100 - c000) * ux;
    let x10 = c010 + (c110 - c010) * ux;
    let x01 = c001 + (c101 - c001) * ux;
    let x11 = c011 + (c111 - c011) * ux;

    let y0 = x00 + (x10 - x00) * uy;
    let y1 = x01 + (x11 - x01) * uy;
    y0 + (y1 - y0) * uz
}

/// Ham 3B mağara boşluk skoru (> 0.0 ise mağara boşluğu).
#[inline]
fn raw_cave_field(wx: f32, wy: f32, wz: f32, seed: u64) -> f32 {
    let chamber = vnoise3(wx * 0.022, wy * 0.036, wz * 0.022, seed ^ 0xCA02);
    let t1 = (vnoise3(wx * 0.034, wy * 0.048, wz * 0.034, seed ^ 0xCA03) - 0.5).abs();
    let t2 = (vnoise3(
        wx * 0.034 + 19.3,
        wy * 0.048 - 7.1,
        wz * 0.034 + 11.7,
        seed ^ 0xCA04,
    ) - 0.5)
        .abs();
    let tunnel_score = 0.28 - (t1 + t2);
    (chamber - 0.72).max(tunnel_score * 1.15)
}

/// `floor_fade * depth_fade` ile ağırlıklandırılmış mağara boşluk skoru (tavan/taban sarkıt tutarlılığı için).
#[inline]
fn faded_cave_field(
    wx: f32,
    wy: f32,
    wz: f32,
    surf_h: f32,
    slope: f32,
    seed: u64,
    allow_sealed: bool,
) -> f32 {
    if wy < 10.0 || wy >= surf_h {
        return -1.0;
    }
    let depth = surf_h - wy;
    let floor_fade = ((wy - 10.0) / 5.0).clamp(0.0, 1.0);
    let deep_fade = if allow_sealed {
        ((depth - 3.8) / 4.2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let entrance_depth_fade = if allow_sealed {
        1.0
    } else {
        ((14.0 - depth) / 4.0).clamp(0.0, 1.0)
    };
    let slope_entrance = ((slope - 0.35) / 0.45).clamp(0.0, 1.0)
        * ((depth - 0.5) / 2.2).clamp(0.0, 1.0)
        * entrance_depth_fade
        * if surf_h > LANDSCAPE_WATER_Y_M + 8.0 {
            1.0
        } else {
            0.0
        };
    let depth_fade = deep_fade.max(slope_entrance);
    if floor_fade <= 0.001 || depth_fade <= 0.001 {
        return -1.0;
    }
    raw_cave_field(wx, wy, wz, seed) * floor_fade * depth_fade
}

/// Verilen dünya koordinatında mağara, çıkıntı (overhang) veya kristal mağarası (grotto)
/// malzemesini döndürür; `None` ise normal arazi katmanı korunur.
#[cfg(test)]
#[inline]
pub(crate) fn sample_cave_override(
    wx: f32,
    wy: f32,
    wz: f32,
    surf_h: f32,
    slope: f32,
    seed: u64,
) -> Option<u8> {
    sample_cave_override_with_water(wx, wy, wz, surf_h, LANDSCAPE_WATER_Y_M, slope, seed, true)
}

#[inline]
pub(crate) fn sample_cave_override_with_water(
    wx: f32,
    wy: f32,
    wz: f32,
    surf_h: f32,
    local_water_y: f32,
    slope: f32,
    seed: u64,
    allow_sealed_caves: bool,
) -> Option<u8> {
    if wy < 10.0 || surf_h <= local_water_y + 5.0 {
        return None;
    }
    // Su seviyesinin altında yalnızca kalın kaya tavanı varsa oy (kıyı/göl tabanından su sızmasını önle)
    if wy < local_water_y + 3.0 && surf_h <= local_water_y + 10.0 + slope * 6.0 {
        return None;
    }
    // Doğuş alanı (0, 0) çevresinde yüzeye yakın çöküntü açma
    let r2 = wx * wx + wz * wz;
    if r2 < 24.0 * 24.0 && wy > surf_h - 14.0 {
        return None;
    }

    let depth = surf_h - wy;

    // 1. Dik yamaçlarda ve sırtlarda kontrollü 3B uçurum çıkıntıları (kağıt inceliğinde delik açmadan!)
    if slope > 0.68 && depth > 0.8 && depth < 8.0 && surf_h > LANDSCAPE_WATER_Y_M + 8.0 {
        let ov = vnoise3(wx * 0.045, wy * 0.065, wz * 0.045, seed ^ 0xCA01);
        let cliff_mask = ((slope - 0.68) / 0.55).clamp(0.0, 1.0);
        if ov * cliff_mask > 0.64 {
            return Some(material::AIR);
        }
    }

    let field = faded_cave_field(wx, wy, wz, surf_h, slope, seed, allow_sealed_caves);
    if field <= -0.09 || (!allow_sealed_caves && field <= 0.0) {
        return None;
    }

    if field > 0.0 {
        // Mağara içi: sarkıtlar, dikitler ve ince kristal uçları
        if field < 0.12 && depth > 3.2 {
            let col = vnoise2(wx * 0.42, wz * 0.42, seed ^ 0x57A1);
            if col > 0.74 {
                let near_ceil =
                    faded_cave_field(wx, wy + 1.8, wz, surf_h, slope, seed, allow_sealed_caves)
                        <= 0.0;
                let near_floor =
                    faded_cave_field(wx, wy - 1.8, wz, surf_h, slope, seed, allow_sealed_caves)
                        <= 0.0;
                if near_ceil || near_floor {
                    let is_grotto =
                        vnoise3(wx * 0.014, wy * 0.020, wz * 0.014, seed ^ 0xC715) > 0.61;
                    let tip_crystal = is_grotto && col > 0.83;
                    return Some(if tip_crystal {
                        material::CRYSTAL
                    } else {
                        material::STONE
                    });
                }
            }
        }

        if field < 0.08 && depth > 6.0 {
            let c_noise = vnoise3(wx * 0.72, wy * 0.72, wz * 0.72, seed ^ 0xE317);
            if c_noise > 0.78 {
                let is_grotto =
                    vnoise3(wx * 0.014, wy * 0.020, wz * 0.014, seed ^ 0xC715) > 0.61;
                if is_grotto {
                    let near_wall = faded_cave_field(
                        wx,
                        wy - 1.0,
                        wz,
                        surf_h,
                        slope,
                        seed,
                        allow_sealed_caves,
                    ) <= 0.0
                        || faded_cave_field(
                            wx,
                            wy + 1.0,
                            wz,
                            surf_h,
                            slope,
                            seed,
                            allow_sealed_caves,
                        ) <= 0.0;
                    if near_wall {
                        return Some(material::CRYSTAL);
                    }
                }
            }
        }

        return Some(material::AIR);
    }

    let is_grotto = vnoise3(wx * 0.014, wy * 0.020, wz * 0.014, seed ^ 0xC715) > 0.61;
    // Mağara kabuğu: kristal grottoların duvar/zeminlerinde bazalt & yosunlu taş dokusu
    if is_grotto && field > -0.09 {
        let wall_tex = vnoise3(wx * 0.16, wy * 0.16, wz * 0.16, seed ^ 0xBA5A);
        if wall_tex > 0.64 {
            return Some(material::MOSS_STONE);
        } else if wall_tex < 0.38 {
            return Some(material::BASALT);
        }
    }

    None
}

/// Chunk tamamen yeraltında olsa bile içinde mağara/grotto bulunup bulunmadığını hızlıca kontrol eder.
#[inline]
pub(crate) fn chunk_has_potential_cave(
    base_x: f32,
    base_y: f32,
    base_z: f32,
    chunk_m: f32,
    max_h: f32,
    min_water_y: f32,
    seed: u64,
) -> bool {
    if base_y + chunk_m < 10.0 || max_h <= min_water_y + 5.0 || base_y > max_h - 3.5 {
        return false;
    }
    if base_y + chunk_m < min_water_y + 3.0 && max_h <= min_water_y + 10.0 {
        return false;
    }
    let max_cx = base_x.abs().max((base_x + chunk_m).abs());
    let max_cz = base_z.abs().max((base_z + chunk_m).abs());
    if max_cx * max_cx + max_cz * max_cz < 24.0 * 24.0 && base_y > max_h - 14.0 {
        return false;
    }
    let thresh = if chunk_m >= 16.0 { -0.26 } else { -0.18 };
    let pad_m = (chunk_m * 0.08).clamp(0.5, 4.0);
    for iz in 0..4 {
        let fz = iz as f32 / 3.0;
        let wz = (base_z - pad_m) + fz * (chunk_m + pad_m * 2.0);
        for iy in 0..4 {
            let fy = iy as f32 / 3.0;
            let wy = (base_y - pad_m) + fy * (chunk_m + pad_m * 2.0);
            let wy_hi = wy + chunk_m * 0.25;
            if wy_hi < 10.0 || wy - chunk_m * 0.25 >= max_h {
                continue;
            }
            let floor_fade = ((wy_hi - 10.0) / 5.0).clamp(0.0, 1.0);
            let depth_hi = (max_h - (wy - chunk_m * 0.25)).max(0.0);
            let deep_fade = ((depth_hi - 3.8) / 4.2).clamp(0.0, 1.0);
            let slope_fade = if max_h > LANDSCAPE_WATER_Y_M + 8.0 {
                ((depth_hi - 0.5) / 2.2).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let depth_fade = deep_fade.max(slope_fade);
            if floor_fade <= 0.001 || depth_fade <= 0.001 {
                continue;
            }
            for ix in 0..4 {
                let fx = ix as f32 / 3.0;
                let wx = (base_x - pad_m) + fx * (chunk_m + pad_m * 2.0);
                if raw_cave_field(wx, wy, wz, seed) > thresh {
                    return true;
                }
            }
        }
    }
    false
}

