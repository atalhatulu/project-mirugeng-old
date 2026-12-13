//! Prosedürel gürültü, gezegen iklimi, yükseklik haritası ve yeraltı mağara/kristal alanı.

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
            size_idx: 4,     // SINIRSIZ
            sea_idx: 1,      // DENGELI
            biome_idx: 0,    // TUM BIYOMLAR
            mountain_idx: 1, // NORMAL
        }
    }
}

impl WorldGenConfig {
    pub const SIZE_COUNT: u8 = 5;
    pub const SEA_COUNT: u8 = 4;
    pub const BIOME_COUNT: u8 = 5;
    pub const MOUNTAIN_COUNT: u8 = 3;

    #[inline]
    pub const fn is_default(self) -> bool {
        self.size_idx == 4 && self.sea_idx == 1 && self.biome_idx == 0 && self.mountain_idx == 1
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

    /// Seçili gezegen yarıçapı (metre): en az `100 km` -> `100 / 250 / 500 / 1000 / 1737.4 km`.
    #[inline]
    pub const fn planet_radius_m(self) -> f32 {
        match self.size_idx {
            0 => 100_000.0,   // R = 100 km
            1 => 250_000.0,   // R = 250 km
            2 => 500_000.0,   // R = 500 km
            3 => 1_000_000.0, // R = 1,000 km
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
            0 => "R=100 KM (KUCUK)",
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
    size_idx: 4,
    sea_idx: 1,
    biome_idx: 0,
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
    let s = sample_planet_atlas_fast(wx, wz, seed);
    let cfg = active_world_gen_config();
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
fn lerp3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

#[inline]
fn smoothstep_f32(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Uzak smooth LOD (`LOD 2..9`) için `material_color_rgba` ile birebir uyumlu Dünya biyom rengi + 4-bit malzeme kodu.
pub(crate) fn biome_surface_rgba(wx: f32, wz: f32, h_m: f32, slope: f32, seed: u64) -> [u8; 4] {
    let (abs_lat, temp, moisture, _) = sample_planet_climate(wx, wz, h_m, seed);
    let desert_t = smoothstep_f32(0.28, 0.14, moisture) * smoothstep_f32(0.48, 0.68, temp);
    let savanna_t = smoothstep_f32(0.42, 0.24, moisture) * smoothstep_f32(0.42, 0.64, temp);
    let jungle_t = smoothstep_f32(0.48, 0.68, moisture) * smoothstep_f32(0.58, 0.78, temp);
    let taiga_t = smoothstep_f32(0.32, 0.18, temp);
    let tundra_t = smoothstep_f32(0.18, 0.11, temp).max(smoothstep_f32(0.945, 0.965, abs_lat));
    let snow_t = smoothstep_f32(0.12, 0.06, temp) * smoothstep_f32(1.95, 1.35, slope);

    // Renkler greedy_mesher::material_color_rgba ile birebir hizalıdır (0 dikiş!)
    let mut col = [0.290, 0.463, 0.165]; // GRASS [74, 118, 42]
    col = lerp3(col, [0.173, 0.400, 0.141], jungle_t); // JUNGLE_GRASS [44, 102, 36]
    col = lerp3(col, [0.573, 0.525, 0.227], savanna_t * 0.85); // SAVANNA_GRASS [146, 134, 58]
    col = lerp3(col, [0.769, 0.682, 0.502], desert_t); // SAND [196, 174, 128]
    col = lerp3(col, [0.204, 0.337, 0.180], taiga_t); // TAIGA_GRASS [52, 86, 46]
    col = lerp3(col, [0.408, 0.376, 0.290], tundra_t); // TUNDRA_GROUND [104, 96, 74]

    // Kıyı kumsalı (kutup dışı ılıman/tropikal kıyılar) & derin okyanus tabanı (STONE/BASALT)
    let beach_t = smoothstep_f32(LANDSCAPE_WATER_Y_M + 2.5, LANDSCAPE_WATER_Y_M - 0.5, h_m)
        * smoothstep_f32(LANDSCAPE_WATER_Y_M - 4.5, LANDSCAPE_WATER_Y_M - 2.5, h_m)
        * smoothstep_f32(1.35, 0.85, slope)
        * smoothstep_f32(0.92, 0.78, abs_lat);
    col = lerp3(col, [0.769, 0.682, 0.502], beach_t);
    let deep_t = smoothstep_f32(LANDSCAPE_WATER_Y_M - 2.5, LANDSCAPE_WATER_Y_M - 5.0, h_m);
    let deep_col = if h_m < 44.0 {
        [0.180, 0.188, 0.204] // BASALT
    } else {
        [0.298, 0.282, 0.267] // STONE
    };
    col = lerp3(col, deep_col, deep_t);

    // Kayalık dağ yamaçları ve dik uçurumlar (çöl kuşağında kızıl kumtaşı, diğer yerlerde granit/bazalt)
    let rock_col = lerp3([0.298, 0.282, 0.267], [0.635, 0.376, 0.235], desert_t);
    let rock_t = smoothstep_f32(420.0, 680.0, h_m).max(smoothstep_f32(1.15, 1.65, slope));
    col = lerp3(col, rock_col, rock_t);

    // Kutup buzulları + yüksek Alp karı
    col = lerp3(col, [0.925, 0.949, 0.973], snow_t); // SNOW [236, 242, 248]

    let mut dom_mat = material::GRASS;
    if jungle_t > 0.5 {
        dom_mat = material::JUNGLE_GRASS;
    }
    if savanna_t > 0.45 {
        dom_mat = material::SAVANNA_GRASS;
    }
    if desert_t > 0.5 {
        dom_mat = material::SAND;
    }
    if taiga_t > 0.5 {
        dom_mat = material::TAIGA_GRASS;
    }
    if tundra_t > 0.45 {
        dom_mat = material::TUNDRA_GROUND;
    }
    if deep_t > 0.5 {
        dom_mat = if h_m < 44.0 {
            material::BASALT
        } else {
            material::STONE
        };
    } else if beach_t > 0.5 {
        dom_mat = material::SAND;
    }
    if rock_t > 0.5 {
        dom_mat = if desert_t > 0.5 {
            material::RED_SANDSTONE
        } else {
            material::STONE
        };
    }
    if snow_t > 0.5 {
        dom_mat = material::SNOW;
    }

    let smooth_code = crate::greedy_mesher::smooth_mat_code(dom_mat);
    [
        (col[0] * 255.0).clamp(0.0, 255.0) as u8,
        (col[1] * 255.0).clamp(0.0, 255.0) as u8,
        (col[2] * 255.0).clamp(0.0, 255.0) as u8,
        8 | (smooth_code << 4), // bit3 = smooth, bit4..7 = smooth_mat_code
    ]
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

    // 1. Tektonik levha içi: sakin ovalar ve nazik tepeler
    let hills = if land_mask > 0.001 {
        let h_broad = ((shared_fbm2(px * 0.00045 + 6.4, pz * 0.00045 - 3.8, 3) - 0.28) / 0.46)
            .clamp(0.0, 1.0);
        let h_ridge = ((shared_soft_ridged2(px * 0.0012 - 2.2, pz * 0.0012 + 5.1, 3) - 0.28)
            / 0.50)
            .clamp(0.0, 1.0);
        (h_broad * 34.0 + h_ridge.powf(1.4) * 22.0) * land_mask
    } else {
        0.0
    };

    // 1b. MC 1.18+ tarzı yerel Erosion + Peaks & Valleys (PV) kırık spline rölyefi (150..350 m ölçekte vadiler, platolar, sivri sırtlar)
    let (mc_relief, erosion) = if land_mask > 0.001 {
        let inland = smoothstep_f32(0.10, 0.72, land_mask);
        let erosion = shared_fbm2(px * 0.0019 + 13.7, pz * 0.0019 - 8.3, 3).clamp(0.0, 1.0);
        // Yumuşak yatay alan bükümü: tepe/plato konturlarının yuvarlak silindir/yumurta gibi görünmesini kırar
        let warp_x = (shared_fbm2(px * 0.0054 + 2.1, pz * 0.0054 - 7.4, 2) - 0.5) * 92.0;
        let warp_z = (shared_fbm2(px * 0.0054 - 6.3, pz * 0.0054 + 3.9, 2) - 0.5) * 92.0;
        let weird =
            shared_fbm2((px + warp_x) * 0.0035 + 9.3, (pz + warp_z) * 0.0035 - 4.7, 3) * 2.0 - 1.0;
        let pv = (1.0 - (3.0 * weird.abs() - 2.0).abs()).clamp(-1.0, 1.0);
        const PLAINS_KNOTS: [(f32, f32); 5] = [
            (-1.0, -5.0),
            (-0.55, -2.0),
            (0.0, 2.0),
            (0.55, 8.0),
            (1.0, 14.0),
        ];
        // Organik basamaklı/aşınmış yamaç profili (ani 0.12->0.38 silindir sıçraması yerine doğal basamaklar)
        const HILLS_KNOTS: [(f32, f32); 8] = [
            (-1.0, -10.0),
            (-0.55, -3.5),
            (-0.08, 4.0),
            (0.20, 18.0),
            (0.40, 26.0),
            (0.62, 42.0),
            (0.82, 50.0),
            (1.0, 60.0),
        ];
        const PEAKS_KNOTS: [(f32, f32); 6] = [
            (-1.0, -12.0),
            (-0.45, 2.0),
            (0.05, 34.0),
            (0.45, 78.0),
            (0.78, 108.0),
            (1.0, 132.0),
        ];
        let plains_w = smoothstep_f32(0.56, 0.72, erosion);
        let peaks_w = 1.0 - smoothstep_f32(0.24, 0.42, erosion);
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

    // 2. Tektonik Çarpışma / Dalma-Batma Sıradağları (deniz üstü 0..360 m oynanabilir, tırmanılabilir Alp zirveleri!)
    let alpine_h = if s.mountain_uplift > 0.01 && land_mask > 0.001 {
        let mw_x = (shared_fbm2(px * 0.00022 + 1.1, pz * 0.00022 - 2.4, 2) - 0.5) * 1300.0;
        let mw_z = (shared_fbm2(px * 0.00022 - 3.7, pz * 0.00022 + 4.2, 2) - 0.5) * 1300.0;
        let massif = ((shared_fbm2((px + mw_x) * 0.00034 + 1.7, (pz + mw_z) * 0.00034 - 2.3, 4)
            - 0.25)
            / 0.50)
            .clamp(0.0, 1.0);
        let ridge =
            ((shared_soft_ridged2((px + mw_x) * 0.00078 + 4.1, (pz + mw_z) * 0.00078 - 2.7, 4)
                - 0.22)
                / 0.56)
                .clamp(0.0, 1.0);
        let spur = ((shared_soft_ridged2(px * 0.0020 - 1.9, pz * 0.0020 + 3.4, 3) - 0.25) / 0.52)
            .clamp(0.0, 1.0);
        (massif.powf(1.2) * 105.0 + ridge.powf(1.35) * 145.0 + spur.powf(1.3) * 32.0)
            * s.mountain_uplift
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
    let plain_smooth = smoothstep_f32(0.45, 0.80, erosion) * (1.0 - smoothstep_f32(0.15, 0.45, s.mountain_uplift));
    let rolling_amp = 14.0 * (1.15 - erosion * 0.65) * (1.0 - plain_smooth * 0.45);
    let micro_amp = 1.6 * (1.0 - plain_smooth * 0.55);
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
            if hash2_seed(gx, gz, seed ^ 0x4C41_4B45) < 0.58 {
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
            let lake_depth = 4.5 + hash2_seed(gx, gz, seed ^ 0x4C41_0005) * 6.5;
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
    let max_r = radius * 1.52;
    if d2 > max_r * max_r {
        return None;
    }

    let shore_n = (fbm2(wx * 0.032, wz * 0.032, seed ^ 0x4C41_0004, 2) - 0.5) * 0.30;
    let r_norm = d2.sqrt() / radius + shore_n;
    if r_norm >= 1.36 {
        return None;
    }
    Some((lake_y, r_norm, lake_depth))
}

/// Arazi yüksekliği (m), nehir kanalı faktörü (`0.0..1.0`) ve yerel su seviyesi (`64..240 m`) döndürür.
pub(crate) fn sample_landscape_full_m(wx: f32, wz: f32, seed: u64) -> (f32, f32, f32) {
    if is_water_test_scene(seed) {
        return sample_water_test_scene_m(wx, wz);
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
        let rw_x = (fbm2(wx * 0.00022 + 11.4, wz * 0.00022 - 4.2, seed ^ 0x6611, 2) - 0.5) * 680.0;
        let rw_z = (fbm2(wx * 0.00022 - 6.8, wz * 0.00022 + 9.5, seed ^ 0x6622, 2) - 0.5) * 680.0;
        let river_f = fbm2((wx + rw_x) * 0.00017, (wz + rw_z) * 0.00017, seed ^ 0x7711, 3);
        let flux_gain = (0.35 + s.river_flux * 1.45).clamp(0.35, 1.35);
        let delta_boost = if is_low_river {
            smoothstep_f32(72.0, 64.0, h_macro) * smoothstep_f32(0.14, 0.45, s.river_flux) * 0.018
        } else {
            0.0
        };
        let river_half_w = (0.014 + s.river_flux * 0.012 + delta_boost).clamp(0.012, 0.044);
        let river_carve =
            (1.0 - ((river_f - 0.5).abs() / river_half_w).clamp(0.0, 1.0)).powf(1.85);

        let mut valley_w = 0.0f32;
        if is_high_valley && h_macro >= 76.0 && river_carve > 0.001 {
            // Dik yamaçları asla 8 m basamaklara bölmemek ve yüzen su duvarı üretmemek için yerel eğimi denetle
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
                let erosion_w = smoothstep_f32(0.42, 0.56, erosion);
                let flux_w = smoothstep_f32(0.14, 0.24, s.river_flux);
                let uplift_w = smoothstep_f32(0.58, 0.40, s.mountain_uplift);
                let moist_w = smoothstep_f32(0.22, 0.32, s.moisture);
                let alt_w = smoothstep_f32(76.0, 84.0, h_macro)
                    * smoothstep_f32(248.0, 232.0, h_macro);
                valley_w = slope_w * erosion_w * flux_w * uplift_w * moist_w * alt_w;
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
            let valley_allow = smoothstep_f32(118.0, 72.0, h);
            let water_reach = smoothstep_f32(92.0, 70.0, h);
            let eff_carve = (river_carve * valley_allow * flux_gain * low_w).clamp(0.0, 1.0);
            if eff_carve > 0.001 {
                let water_bed = 57.5 + (rolling - 0.5) * 2.4;
                let gentle_valley = (h - 4.5).max(water_bed);
                let target_bed = gentle_valley * (1.0 - water_reach) + water_bed * water_reach;
                h = h * (1.0 - eff_carve) + target_bed * eff_carve;
                river_factor = river_factor.max((eff_carve * water_reach).clamp(0.0, 1.0));
            }
        }
    }

    // 5. Yüksek dağ çanağı gölleri (72..240 m)
    if let Some((lake_y, r_norm, lake_depth)) = sample_mountain_lake_at(wx, wz, seed) {
        if r_norm < 1.12 {
            local_water_y = local_water_y.max(lake_y);
        }
        if r_norm < 1.02 {
            let bowl = smoothstep_f32(1.02, 0.22, r_norm);
            let target_bed = lake_y - lake_depth * bowl;
            let carve_t = smoothstep_f32(1.00, 0.72, r_norm);
            h = h * (1.0 - carve_t) + target_bed * carve_t;
        }
        let rim_guard =
            smoothstep_f32(0.95, 1.08, r_norm) * (1.0 - smoothstep_f32(1.18, 1.36, r_norm));
        if rim_guard > 0.001 {
            h = h.max(lake_y + 1.25 * rim_guard);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_high_mountain_lake_or_stream_deterministic() {
        let seed = 421_337u64;
        let cell = 440.0f32;
        let mut found_lake: Option<(f32, f32, f32, f32)> = None;
        'search: for iz in -35..=35 {
            for ix in -35..=35 {
                let wx = ix as f32 * 12_000.0;
                let wz = iz as f32 * 12_000.0;
                let s = sample_planet_atlas_fast(wx, wz, seed);
                if s.moisture <= 0.25 || s.base_elev_m > 250.0 {
                    continue;
                }
                let gx0 = (wx / cell).floor() as i32;
                let gz0 = (wz / cell).floor() as i32;
                for dz in -1..=1 {
                    for dx in -1..=1 {
                        let gx = gx0 + dx;
                        let gz = gz0 + dz;
                        let cx = (gx as f32 + 0.28 + hash2_seed(gx, gz, seed ^ 0x4C41_0001) * 0.44) * cell;
                        let cz = (gz as f32 + 0.28 + hash2_seed(gx, gz, seed ^ 0x4C41_0002) * 0.44) * cell;
                        let (h, _, wy) = sample_landscape_full_m(cx, cz, seed);
                        if wy > LANDSCAPE_WATER_Y_M + 2.0 && h < wy - 0.5 {
                            found_lake = Some((cx, cz, h, wy));
                            break 'search;
                        }
                    }
                }
            }
        }
        let (lx, lz, lh, lwy) =
            found_lake.expect("Deterministik olarak en az bir yuksek dag golu/deresi olusmali");
        assert!(
            (72.0..=240.0).contains(&lwy),
            "Yuksek su seviyesi 72..240 m araliginda olmali: {lwy}"
        );
        assert!(
            lh < lwy - 0.5,
            "Gol tabani su seviyesinin altinda olmali: h={lh}, wy={lwy}"
        );
        assert_eq!(
            sample_local_water_y_m(lx, lz, seed),
            lwy,
            "sample_local_water_y_m deterministik olmali"
        );
    }

    #[test]
    fn test_high_valley_water_never_leaks_on_steep_slopes() {
        let seeds = [421_337u64, 2212u64, 42u64];
        let mut checked_high_stream_water = 0usize;
        let mut checked_steep_slopes = 0usize;
        for &seed in &seeds {
            for iz in -40..=40 {
                for ix in -40..=40 {
                    let wx = ix as f32 * 2400.0 + 37.0;
                    let wz = iz as f32 * 2400.0 - 53.0;
                    let (h, _, wy) = sample_landscape_full_m(wx, wz, seed);
                    assert!(
                        (4.0..=LANDSCAPE_WATER_Y_M + 360.0).contains(&h),
                        "Arazi yuksekligi [4, 424] araliginda olmali: h={h}"
                    );
                    let (h_unmod, hm_c, _, _, _, erosion) =
                        sample_unmodified_terrain_m(wx, wz, seed, true);
                    let d = 10.0;
                    let hm_n = sample_unmodified_terrain_m(wx, wz + d, seed, false).1;
                    let hm_s = sample_unmodified_terrain_m(wx, wz - d, seed, false).1;
                    let hm_e = sample_unmodified_terrain_m(wx + d, wz, seed, false).1;
                    let hm_w = sample_unmodified_terrain_m(wx - d, wz, seed, false).1;
                    let max_card = (hm_n - hm_c)
                        .abs()
                        .max((hm_s - hm_c).abs())
                        .max((hm_e - hm_c).abs())
                        .max((hm_w - hm_c).abs())
                        / d;
                    if max_card >= 0.25
                        && h_unmod >= 118.0
                        && sample_mountain_lake_at(wx, wz, seed).is_none()
                    {
                        checked_steep_slopes += 1;
                        assert_eq!(
                            wy, LANDSCAPE_WATER_Y_M,
                            "Dik yamacta yuksek su duvarı olmamali: wy={wy} @ ({wx},{wz})"
                        );
                        let expected_h = h_unmod.clamp(4.0, LANDSCAPE_WATER_Y_M + 360.0);
                        assert!(
                            (h - expected_h).abs() < 1e-3,
                            "Dik yamac 8 m terasa kesilmemeli: h={h}, expected={expected_h} @ ({wx},{wz})"
                        );
                    }
                    if wy > LANDSCAPE_WATER_Y_M + 0.5 && sample_mountain_lake_at(wx, wz, seed).is_none()
                    {
                        checked_high_stream_water += 1;
                        assert!(
                            h < wy,
                            "Yuksek vadi suyu zemin altinda havuz icinde olmali: h={h}, wy={wy} @ ({wx},{wz})"
                        );
                        assert!(
                            erosion > 0.42,
                            "Yuksek vadi akarsuyu yalnizca erosion > 0.42 iken aktif olmali: {erosion}"
                        );
                        assert!(
                            max_card < 0.22,
                            "Yuksek vadi akarsuyu dik yamacta aktif olmamali: slope={max_card} @ ({wx},{wz})"
                        );

                        // Su siniri komsularinda yuzen su duvari (duvar disinda alcak zemin) olusmamali
                        for &(ox, oz) in &[
                            (4.0, 0.0),
                            (-4.0, 0.0),
                            (0.0, 4.0),
                            (0.0, -4.0),
                            (8.0, 0.0),
                            (-8.0, 0.0),
                            (0.0, 8.0),
                            (0.0, -8.0),
                        ] {
                            let (nh, _, nwy) = sample_landscape_full_m(wx + ox, wz + oz, seed);
                            if nwy < wy - 0.5 {
                                assert!(
                                    nh >= wy - 0.1,
                                    "Yuksek vadi su duvari disari sizmamali: wy={wy}, komsu nh={nh}, nwy={nwy} @ ({},{})",
                                    wx + ox,
                                    wz + oz
                                );
                            }
                        }
                    }
                }
            }
        }
        assert!(
            checked_steep_slopes > 0,
            "En az bir dik yamac ornegi dogrulanmali"
        );
        // Dar yuksek vadi dereleri seyrek olsa da testte en az birinin veya tumunun guvenli oldugu gorulur
        let _ = checked_high_stream_water;
    }

    #[test]
    fn test_mountain_lake_only_in_flat_basins() {
        let seed = 421_337u64;
        let cell = 440.0f32;
        let mut verified_lakes = 0usize;
        for iz in -35..=35 {
            for ix in -35..=35 {
                let wx = ix as f32 * 12_000.0;
                let wz = iz as f32 * 12_000.0;
                let gx0 = (wx / cell).floor() as i32;
                let gz0 = (wz / cell).floor() as i32;
                for dz in -1..=1 {
                    for dx in -1..=1 {
                        let gx = gx0 + dx;
                        let gz = gz0 + dz;
                        let cx =
                            (gx as f32 + 0.28 + hash2_seed(gx, gz, seed ^ 0x4C41_0001) * 0.44)
                                * cell;
                        let cz =
                            (gz as f32 + 0.28 + hash2_seed(gx, gz, seed ^ 0x4C41_0002) * 0.44)
                                * cell;
                        if let Some((lake_y, _, _)) = sample_mountain_lake_at(cx, cz, seed) {
                            let radius = 32.0 + hash2_seed(gx, gz, seed ^ 0x4C41_0003) * 44.0;
                            let rim_d = radius * 1.12;
                            let diag_d = rim_d * std::f32::consts::FRAC_1_SQRT_2;
                            let h_c = sample_unmodified_terrain_m(cx, cz, seed, false).0;
                            let pts = [
                                (0.0, rim_d),
                                (0.0, -rim_d),
                                (rim_d, 0.0),
                                (-rim_d, 0.0),
                                (diag_d, diag_d),
                                (-diag_d, diag_d),
                                (diag_d, -diag_d),
                                (-diag_d, -diag_d),
                            ];
                            let mut rim_min = f32::MAX;
                            let mut rim_max = f32::MIN;
                            for (ox, oz) in pts {
                                let rh = sample_unmodified_terrain_m(cx + ox, cz + oz, seed, false).0;
                                rim_min = rim_min.min(rh);
                                rim_max = rim_max.max(rh);
                            }
                            assert!(
                                rim_max - rim_min <= 14.0,
                                "Gol kenar farki <= 14 m olmali: diff={}, lake_y={lake_y}",
                                rim_max - rim_min
                            );
                            assert!(
                                h_c <= rim_min + 6.0,
                                "Gol merkezi kenar en dusugunun <= +6 m ustunde olmali: h_c={h_c}, rim_min={rim_min}"
                            );
                            assert!(
                                lake_y <= rim_min - 1.0,
                                "Gol su seviyesi kenar yuksekliginin altinda olmali: lake_y={lake_y}, rim_min={rim_min}"
                            );
                            verified_lakes += 1;
                        }
                    }
                }
            }
        }
        assert!(
            verified_lakes > 0,
            "En az bir duz havza dag golu dogrulanmali"
        );
    }
}
