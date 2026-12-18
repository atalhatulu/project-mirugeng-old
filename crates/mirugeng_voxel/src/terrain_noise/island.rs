//! 2 km ölçekli ada haritası (`IslandBlueprint`) ve kıyı/sırt yüksekliği.

use std::cell::Cell;

use crate::greedy_mesher::LANDSCAPE_WATER_Y_M;

use super::{active_world_gen_config, fbm2, smoothstep_f32, vnoise2};

thread_local! {
    static CACHED_ISLAND_BP: Cell<Option<(u64, IslandBlueprint)>> = const { Cell::new(None) };
}

#[inline]
fn cached_island_blueprint(seed: u64) -> IslandBlueprint {
    CACHED_ISLAND_BP.with(|cell| {
        if let Some((cached_seed, bp)) = cell.get() {
            if cached_seed == seed {
                return bp;
            }
        }
        let bp = IslandBlueprint::from_seed(seed);
        cell.set(Some((seed, bp)));
        bp
    })
}

/// 2 km çapında (`R ≈ 1000 m`) denizle çevrili tek biyomlu ada üreteci:
/// Her seed için benzersiz 2 km ada yerleşim planı (yarımadalar, koylar, dağ zirveleri, iç göl, adacıklar).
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

/// Seed'e göre 2 km ada yerel koordinat dönüşümü (her seed'de farklı pusula yönü ve koy/dağ yerleşimi).
#[inline]
pub fn island_seed_basis(seed: u64) -> (f32, f32) {
    let bp = cached_island_blueprint(seed);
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
pub(super) fn sample_island_1km_m(wx: f32, wz: f32, seed: u64) -> (f32, f32, f32) {
    let cfg = active_world_gen_config();
    let r = (wx * wx + wz * wz).sqrt();

    // Hızlı çıkış: adanın dışındaki açık okyanus (tamamen düz 36 m derin taban -> Greedy Mesher chunk başına 2 üçgen!)
    if r > 1220.0 {
        return (LANDSCAPE_WATER_Y_M - 36.0, 0.0, LANDSCAPE_WATER_Y_M);
    }

    let bp = cached_island_blueprint(seed);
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

    // Temiz, pürüzsüz, derinleşen deniz tabanı (gereksiz kabartma yok; Greedy Mesher büyük quad'a sıkıştırır)
    let shoal_ring = smoothstep_f32(-0.26, 0.0, signed_land);
    let sea_floor = (LANDSCAPE_WATER_Y_M - 46.0) + shoal_ring * (34.0 + rolling * 3.0);

    let raw_meadow = rolling * 0.75 + detail * 0.25;
    let meadow_terraced = raw_meadow * 0.68 + smooth_terrace(raw_meadow, 4.0, 0.24) * 0.32;
    let mut land_h = (LANDSCAPE_WATER_Y_M + 1.4) + meadow_terraced * 21.0 + micro * 1.8 + inner_mask * 7.5;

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
            let pond_bed = (LANDSCAPE_WATER_Y_M - 22.0) + smoothstep_f32(0.19, 0.36, basin_n) * 14.0 + detail * 2.0;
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
        // Derin ve doğal tabanlı nehir/dere yatağı (~8-10 m derinlik)
        if river_field < 0.032 {
            let carve = smoothstep_f32(0.032, 0.005, river_field) * lowland;
            let bed = (LANDSCAPE_WATER_Y_M - 10.5) + detail * 1.6;
            h = h * (1.0 - carve) + bed * carve;
            river_factor = river_factor.max(carve);
        }
    }

    let sea_off = cfg.terrain_sea_offset_m();
    h += sea_off;

    (h.clamp(4.0, LANDSCAPE_WATER_Y_M + 220.0), river_factor, LANDSCAPE_WATER_Y_M)
}
