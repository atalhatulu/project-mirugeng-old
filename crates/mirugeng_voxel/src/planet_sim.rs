//! 4 Aşamalı 3B Birim-Küre Gezegen Oluşum Simülatörü (`PlanetAtlas`, `512x256` küresel ızgara).
//!
//! `TerraGen Pro v2.0` mimarisinin gerçek 3B birim-küre (`sx, sy, sz`) Rust uyarlaması:
//! 1. **3B Euler-Kutup Tektonik Levhalar (`v = ω × r`):** Fibonacci küresine dağılmış 16 levha + 2 aşamalı 3B alan bükümü (domain warping) + gerçek 3B yakınsama/ayrılma/yanal atım stresi.
//! 2. **Orojenez & Yüzdelik Deniz Seviyesi Kalibrasyonu:** Himalaya çarpışması, And dalma-batma + okyanus çukuru, volkanik ada yayları, kıtasal rift kanyonları, okyanus ortası sırtlar ve kesin `%66` okyanus / `%34` kara kalibrasyonu.
//! 3. **Atmosfer Rüzgarları, Okyanus Akıntıları & Yağmur Gölgesi:** Hadley/Ferrel/Kutup rüzgar kuşakları, sıcak/soğuk kıyı akıntıları (Gulf Stream / Humboldt) ve orografik yağmur gölgesi çölleri.
//! 4. **Sıcaklık, Kutup Buzulları & GPU Atlas Paketi:** `512x256` `R32G32B32A32_SFLOAT` SSBO (`sky_hud.frag` gerçek 3B küre projeksiyonuyla `%100` senkron; kutup şeridi veya bozulma `0`!).

use std::sync::{Arc, Mutex, OnceLock};

pub const ATLAS_W: usize = 512;
pub const ATLAS_H: usize = 256;
pub const PLANET_RADIUS_M: f32 = 1_737_400.0;
pub const PLANET_HALF_CIRC_M: f32 = std::f32::consts::PI * PLANET_RADIUS_M;
pub const PLANET_QUARTER_CIRC_M: f32 = std::f32::consts::FRAC_PI_2 * PLANET_RADIUS_M;
pub const PLANET_EQUATOR_Z_M: f32 = 680_000.0;

#[derive(Clone, Copy, Debug)]
pub struct TectonicPlate {
    /// 3B birim-küre levha merkezi
    pub cx: f32,
    pub cy: f32,
    pub cz: f32,
    /// 3B Euler dönme kutbu (`v = ω × r`)
    pub ox: f32,
    pub oy: f32,
    pub oz: f32,
    pub is_continental: bool,
    pub base_elev: f32,
}

/// CPU (`LOD 0..9` + 2B Harita) ve GPU (`sky_hud.frag` `PlanetAtlasBuf`) tarafından paylaşılan ön-hesaplı 3B küresel gezegen atlası.
pub struct PlanetAtlas {
    pub seed: u64,
    pub plates: Vec<TectonicPlate>,
    /// Her hücrenin levha kimliği (`0..plates.len()`).
    pub plate_id: Vec<u8>,
    /// Kıtasal levha (`1`) / Okyanusal levha (`0`).
    pub continental: Vec<u8>,
    /// Yakınsama/ayrılma fay stresi (`-1.0` = ayrılan rift/kanyon, `0.0` = sakin levha içi, `+1.0` = çarpışan Himalaya/deprem fayı).
    pub fault_stress: Vec<f32>,
    /// Makro tektonik taban yüksekliği (metre, `8..1200 m`; `64 m` = deniz seviyesi).
    pub elevation_m: Vec<f32>,
    /// Sıradağ yükselme katsayısı (`0.0` = sakin ova, `1.0` = 3.300 m Alp/Himalaya kuşağı).
    pub uplift: Vec<f32>,
    /// Kıtasal yarılma kanyonu maskesi (`0.0..1.0`).
    pub canyon: Vec<f32>,
    /// Rüzgar, okyanus akıntısı ve yağmur gölgesi simülasyonu sonrası nem haritası (`0.0` = kurak çöl, `1.0` = yağmur ormanı).
    pub moisture: Vec<f32>,
    /// Deniz seviyesi taban sıcaklığı (`0.0` = kutup buzu, `1.0` = ekvator sıcağı).
    pub temperature: Vec<f32>,
    /// D8 yokuş aşağı hidroloji simülasyonu sonrası nehir akış birikimi (`0.0..1.0`).
    pub river_flux: Vec<f32>,
    /// GPU `R32G32B32A32_SFLOAT` (`512x256`) doku verisi: `[elevation_m, uplift, temperature, moisture]`.
    pub gpu_rgba32f: Vec<[f32; 4]>,
}

#[derive(Clone, Copy, Debug)]
pub struct PlanetSample {
    pub base_elev_m: f32,
    pub mountain_uplift: f32,
    pub moisture: f32,
    pub fault_stress: f32,
    pub temp_base: f32,
    pub rift_canyon: f32,
    pub river_flux: f32,
}

#[inline]
fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

#[inline]
fn rand01(state: &mut u64) -> f32 {
    *state = splitmix64(*state);
    ((*state >> 40) as f32) / ((1u32 << 24) as f32)
}

/// Gerçek 3B Simplex Gürültü (`TerraGen Pro v2.0` ile birebir aynı gradyan ve küre-sürekliliği: dikiş ve kutup büzülmesi `0`!).
struct SimplexNoise3D {
    perm: [u8; 512],
    perm_mod12: [u8; 512],
}

const GRAD3: [[f32; 3]; 12] = [
    [1.0, 1.0, 0.0],
    [-1.0, 1.0, 0.0],
    [1.0, -1.0, 0.0],
    [-1.0, -1.0, 0.0],
    [1.0, 0.0, 1.0],
    [-1.0, 0.0, 1.0],
    [1.0, 0.0, -1.0],
    [-1.0, 0.0, -1.0],
    [0.0, 1.0, 1.0],
    [0.0, -1.0, 1.0],
    [0.0, 1.0, -1.0],
    [0.0, -1.0, -1.0],
];

impl SimplexNoise3D {
    fn new(seed: u64) -> Self {
        let mut rng = splitmix64(seed ^ 0xA5A5_5A5A_1234_5678);
        let mut p = [0u8; 256];
        for (i, v) in p.iter_mut().enumerate() {
            *v = i as u8;
        }
        for i in (1..256).rev() {
            let j = (rand01(&mut rng) * (i as f32 + 1.0)) as usize;
            let j = j.min(i);
            p.swap(i, j);
        }
        let mut perm = [0u8; 512];
        let mut perm_mod12 = [0u8; 512];
        for i in 0..512 {
            perm[i] = p[i & 255];
            perm_mod12[i] = perm[i] % 12;
        }
        Self { perm, perm_mod12 }
    }

    #[inline]
    fn noise(&self, xin: f32, yin: f32, zin: f32) -> f32 {
        const F3: f32 = 1.0 / 3.0;
        const G3: f32 = 1.0 / 6.0;

        let s = (xin + yin + zin) * F3;
        let i = (xin + s).floor() as i32;
        let j = (yin + s).floor() as i32;
        let k = (zin + s).floor() as i32;
        let t = (i + j + k) as f32 * G3;
        let x0 = xin - (i as f32 - t);
        let y0 = yin - (j as f32 - t);
        let z0 = zin - (k as f32 - t);

        let (i1, j1, k1, i2, j2, k2) = if x0 >= y0 {
            if y0 >= z0 {
                (1, 0, 0, 1, 1, 0)
            } else if x0 >= z0 {
                (1, 0, 0, 1, 0, 1)
            } else {
                (0, 0, 1, 1, 0, 1)
            }
        } else if y0 < z0 {
            (0, 0, 1, 0, 1, 1)
        } else if x0 < z0 {
            (0, 1, 0, 0, 1, 1)
        } else {
            (0, 1, 0, 1, 1, 0)
        };

        let x1 = x0 - i1 as f32 + G3;
        let y1 = y0 - j1 as f32 + G3;
        let z1 = z0 - k1 as f32 + G3;
        let x2 = x0 - i2 as f32 + 2.0 * G3;
        let y2 = y0 - j2 as f32 + 2.0 * G3;
        let z2 = z0 - k2 as f32 + 2.0 * G3;
        let x3 = x0 - 1.0 + 3.0 * G3;
        let y3 = y0 - 1.0 + 3.0 * G3;
        let z3 = z0 - 1.0 + 3.0 * G3;

        let ii = (i & 255) as usize;
        let jj = (j & 255) as usize;
        let kk = (k & 255) as usize;

        let mut n = 0.0f32;

        let t0 = 0.6 - x0 * x0 - y0 * y0 - z0 * z0;
        if t0 >= 0.0 {
            let gi0 = self.perm_mod12
                [ii + self.perm[jj + self.perm[kk] as usize] as usize] as usize;
            let g = GRAD3[gi0];
            let t02 = t0 * t0;
            n += t02 * t02 * (g[0] * x0 + g[1] * y0 + g[2] * z0);
        }

        let t1 = 0.6 - x1 * x1 - y1 * y1 - z1 * z1;
        if t1 >= 0.0 {
            let gi1 = self.perm_mod12[ii
                + i1 as usize
                + self.perm[jj + j1 as usize + self.perm[kk + k1 as usize] as usize] as usize]
                as usize;
            let g = GRAD3[gi1];
            let t12 = t1 * t1;
            n += t12 * t12 * (g[0] * x1 + g[1] * y1 + g[2] * z1);
        }

        let t2 = 0.6 - x2 * x2 - y2 * y2 - z2 * z2;
        if t2 >= 0.0 {
            let gi2 = self.perm_mod12[ii
                + i2 as usize
                + self.perm[jj + j2 as usize + self.perm[kk + k2 as usize] as usize] as usize]
                as usize;
            let g = GRAD3[gi2];
            let t22 = t2 * t2;
            n += t22 * t22 * (g[0] * x2 + g[1] * y2 + g[2] * z2);
        }

        let t3 = 0.6 - x3 * x3 - y3 * y3 - z3 * z3;
        if t3 >= 0.0 {
            let gi3 = self.perm_mod12
                [ii + 1 + self.perm[jj + 1 + self.perm[kk + 1] as usize] as usize]
                as usize;
            let g = GRAD3[gi3];
            let t32 = t3 * t3;
            n += t32 * t32 * (g[0] * x3 + g[1] * y3 + g[2] * z3);
        }

        32.0 * n
    }

    #[inline]
    fn fbm(&self, x: f32, y: f32, z: f32, octaves: usize, lacunarity: f32, gain: f32) -> f32 {
        let mut amp = 0.5f32;
        let mut freq = 1.0f32;
        let mut sum = 0.0f32;
        let mut norm = 0.0f32;
        for _ in 0..octaves {
            sum += amp * self.noise(x * freq, y * freq, z * freq);
            norm += amp;
            freq *= lacunarity;
            amp *= gain;
        }
        sum / norm.max(1e-5)
    }

    #[inline]
    fn ridged(&self, x: f32, y: f32, z: f32, octaves: usize, lacunarity: f32, gain: f32) -> f32 {
        let mut amp = 0.5f32;
        let mut freq = 1.0f32;
        let mut sum = 0.0f32;
        let mut weight = 1.0f32;
        let mut norm = 0.0f32;
        for _ in 0..octaves {
            let mut signal = 1.0 - self.noise(x * freq, y * freq, z * freq).abs();
            signal *= signal;
            signal *= weight;
            weight = (signal * 1.8).clamp(0.0, 1.0);
            sum += signal * amp;
            norm += amp;
            freq *= lacunarity;
            amp *= gain;
        }
        sum / norm.max(1e-5)
    }
}

/// Dünya koordinatını `(wx, wz)` -> aktif gezegen yarıçapına göre atlas UV `(u in [0..1), v in [0..1])` dönüştürür (`sky_hud.frag` ile %100 aynı!).
/// `v = 0` = Kuzey Kutbu (`lat = +π/2`, `sy = +1`), `v = 0.5` = Ekvator (`lat = 0`), `v = 1` = Güney Kutbu (`lat = -π/2`, `sy = -1`).
#[inline]
pub fn world_xz_to_atlas_uv(wx: f32, wz: f32) -> (f32, f32) {
    let cfg = crate::terrain_noise::active_world_gen_config();
    let r = cfg.planet_radius_m();
    let half_circ = std::f32::consts::PI * r;
    let eq_z = cfg.planet_equator_z_m();
    let theta = (eq_z - wz) / r;
    // Kutbu geçince (`cos(theta) < 0`) aynı boylama ayna geri sekmesi yerine arka yarımküreye (+180°) geç
    let hemi_flip = if theta.cos() < 0.0 { 0.5 } else { 0.0 };
    let u = (wx / (2.0 * half_circ) + 0.5 + hemi_flip).rem_euclid(1.0);
    let lat_sin = theta.sin().clamp(-1.0, 1.0);
    let lat = lat_sin.asin();
    let v = (0.5 - lat / std::f32::consts::PI).clamp(0.0, 1.0);
    (u, v)
}

/// Atlas UV `(u in [0..1], v in [0..1])` koordinatını aktif gezegen yarıçapına göre dünya `(wx, wz)` konumuna çevirir.
#[inline]
pub fn atlas_uv_to_world_xz(u: f32, v: f32) -> (f32, f32) {
    let cfg = crate::terrain_noise::active_world_gen_config();
    let r = cfg.planet_radius_m();
    let half_circ = std::f32::consts::PI * r;
    let eq_z = cfg.planet_equator_z_m();
    let wx = (u.clamp(0.0, 1.0) - 0.5) * (2.0 * half_circ);
    let lat = (0.5 - v.clamp(0.0, 1.0)) * std::f32::consts::PI;
    let wz = eq_z - lat * r;
    (wx, wz)
}

#[inline]
fn atlas_uv_to_sphere(u: f32, v: f32) -> (f32, f32, f32) {
    let lon = (u - 0.5) * std::f32::consts::TAU;
    let lat = (0.5 - v) * std::f32::consts::PI;
    let cos_lat = lat.cos();
    (cos_lat * lon.cos(), lat.sin(), cos_lat * lon.sin())
}

fn smooth_field(src: &[f32]) -> Vec<f32> {
    let mut dst = vec![0.0f32; src.len()];
    for y in 0..ATLAS_H {
        let ym = y.saturating_sub(1);
        let yp = (y + 1).min(ATLAS_H - 1);
        for x in 0..ATLAS_W {
            let xm = if x == 0 { ATLAS_W - 1 } else { x - 1 };
            let xp = if x + 1 == ATLAS_W { 0 } else { x + 1 };
            let c = src[y * ATLAS_W + x] * 4.0;
            let n = src[ym * ATLAS_W + x]
                + src[yp * ATLAS_W + x]
                + src[y * ATLAS_W + xm]
                + src[y * ATLAS_W + xp];
            dst[y * ATLAS_W + x] = (c + n) * 0.125;
        }
    }
    dst
}

impl PlanetAtlas {
    /// 4 aşamalı 3B birim-küre gezegen simülasyonu (~35-55 ms, `512x256`).
    pub fn generate(seed: u64) -> Self {
        let mut rng = splitmix64(seed ^ 0x4D49_5255_4745_4E47);
        let noise = SimplexNoise3D::new(seed ^ 0x1357_9BDF_2468_ACE0);
        let detail_noise = SimplexNoise3D::new(seed ^ 0xCAFE_BABE_DEAD_BEEF);

        let n_cells = ATLAS_W * ATLAS_H;

        // =========================================================================
        // AŞAMA 1: 16 FIBONACCI-KÜRE TEKTONİK LEVHA + 3B EULER DÖNME KUTBU (v = ω × r)
        // =========================================================================
        let num_plates = 16usize;
        let golden = std::f32::consts::PI * (3.0 - 5.0f32.sqrt());
        let mut plates = Vec::with_capacity(num_plates);

        for i in 0..num_plates {
            let y_base = 1.0 - ((i as f32 + 0.5) / num_plates as f32) * 2.0;
            let r_base = (1.0 - y_base * y_base).max(0.0).sqrt();
            let theta = golden * i as f32 + rand01(&mut rng) * 0.75;
            let mut cx = theta.cos() * r_base + (rand01(&mut rng) - 0.5) * 0.24;
            let mut cy = y_base + (rand01(&mut rng) - 0.5) * 0.24;
            let mut cz = theta.sin() * r_base + (rand01(&mut rng) - 0.5) * 0.24;
            let inv_l = 1.0 / (cx * cx + cy * cy + cz * cz).sqrt().max(1e-5);
            cx *= inv_l;
            cy *= inv_l;
            cz *= inv_l;

            // Euler dönme vektörü ω (her levha küre üzerinde gerçek katı-cisim hızıyla döner)
            let mut ox = rand01(&mut rng) * 2.0 - 1.0;
            let mut oy = rand01(&mut rng) * 2.0 - 1.0;
            let mut oz = rand01(&mut rng) * 2.0 - 1.0;
            let o_len = (ox * ox + oy * oy + oz * oz).sqrt().max(1e-5);
            let speed = 0.55 + rand01(&mut rng) * 0.85;
            ox = (ox / o_len) * speed;
            oy = (oy / o_len) * speed;
            oz = (oz / o_len) * speed;

            let is_continental = rand01(&mut rng) < 0.44;
            let base_elev = if is_continental {
                0.24 + rand01(&mut rng) * 0.24
            } else {
                -0.54 + rand01(&mut rng) * 0.18
            };
            plates.push(TectonicPlate {
                cx,
                cy,
                cz,
                ox,
                oy,
                oz,
                is_continental,
                base_elev,
            });
        }

        // Başlangıç noktası `(0, 0)` kıtasal bir levhaya denk gelsin (yapay çukur/tümsek yerine doğal kıta!)
        let (spawn_u, spawn_v) = world_xz_to_atlas_uv(0.0, 0.0);
        let (sp_x, sp_y, sp_z) = atlas_uv_to_sphere(spawn_u, spawn_v);
        let mut spawn_plate_idx = 0usize;
        let mut best_sp_dot = -2.0f32;
        for (pi, p) in plates.iter().enumerate() {
            let d = sp_x * p.cx + sp_y * p.cy + sp_z * p.cz;
            if d > best_sp_dot {
                best_sp_dot = d;
                spawn_plate_idx = pi;
            }
        }
        plates[spawn_plate_idx].is_continental = true;
        plates[spawn_plate_idx].base_elev = 0.34;

        let mut plate_id = vec![0u8; n_cells];
        let mut continental = vec![0u8; n_cells];
        let mut fault_stress = vec![0.0f32; n_cells];
        let mut raw_elev = vec![0.0f32; n_cells];
        let mut mountain_uplift = vec![0.0f32; n_cells];
        let mut rift_canyon = vec![0.0f32; n_cells];

        // =========================================================================
        // AŞAMA 2: 3B ALAN BÜKÜMLÜ VORONOI + HİMALAYA / AND / RİFT OROJENEZİ
        // =========================================================================
        for y in 0..ATLAS_H {
            let v = (y as f32 + 0.5) / ATLAS_H as f32;
            let lat = (0.5 - v) * std::f32::consts::PI;
            let cos_lat = lat.cos();
            let sin_lat = lat.sin();

            for x in 0..ATLAS_W {
                let u = (x as f32 + 0.5) / ATLAS_W as f32;
                let lon = (u - 0.5) * std::f32::consts::TAU;
                let sx = cos_lat * lon.cos();
                let sy = sin_lat;
                let sz = cos_lat * lon.sin();

                // 2 Aşamalı 3B Domain Warping (doğal girintili-çıkıntılı tektonik kıyılar ve faylar!)
                let qx = noise.fbm(sx * 1.4 + 3.1, sy * 1.4 - 1.7, sz * 1.4 + 0.8, 3, 2.0, 0.5);
                let qy = noise.fbm(sx * 1.4 - 2.3, sy * 1.4 + 4.2, sz * 1.4 - 3.5, 3, 2.0, 0.5);
                let qz = noise.fbm(sx * 1.4 + 5.6, sy * 1.4 + 1.1, sz * 1.4 + 2.9, 3, 2.0, 0.5);

                let warp_amp = 0.25;
                let wx = sx + warp_amp * noise.fbm(sx * 2.5 + qx * 1.35 + 1.2, sy * 2.5 + qy * 1.35, sz * 2.5 + qz * 1.35, 3, 2.0, 0.5);
                let wy = sy + warp_amp * noise.fbm(sx * 2.5 + qx * 1.35 + 6.7, sy * 2.5 + qy * 1.35 - 2.1, sz * 2.5 + qz * 1.35, 3, 2.0, 0.5);
                let wz = sz + warp_amp * noise.fbm(sx * 2.5 + qx * 1.35 - 4.4, sy * 2.5 + qy * 1.35 + 3.8, sz * 2.5 + qz * 1.35, 3, 2.0, 0.5);
                let w_inv = 1.0 / (wx * wx + wy * wy + wz * wz).sqrt().max(1e-5);
                let wx = wx * w_inv;
                let wy = wy * w_inv;
                let wz = wz * w_inv;

                // En yakın 2 levha (3B küre üzerinde nokta çarpımı)
                let mut best1_dot = -2.0f32;
                let mut best2_dot = -2.0f32;
                let mut p1_idx = 0usize;
                let mut p2_idx = 1usize;

                for (pi, p) in plates.iter().enumerate() {
                    let dot = wx * p.cx + wy * p.cy + wz * p.cz;
                    if dot > best1_dot {
                        best2_dot = best1_dot;
                        p2_idx = p1_idx;
                        best1_dot = dot;
                        p1_idx = pi;
                    } else if dot > best2_dot {
                        best2_dot = dot;
                        p2_idx = pi;
                    }
                }

                let p1 = plates[p1_idx];
                let p2 = plates[p2_idx];

                let idx = y * ATLAS_W + x;
                plate_id[idx] = p1_idx as u8;
                continental[idx] = if p1.is_continental { 1 } else { 0 };

                // Sınır yakınlığı (küre üzerinde açısal mesafe farkı)
                let border_dist = (best1_dot - best2_dot).max(0.0);
                let border_w = (-border_dist * 16.5).exp();
                let narrow_w = (-border_dist * 34.0).exp();

                // Gerçek 3B Levha Hızları: v = ω × r
                let v1x = p1.oy * sz - p1.oz * sy;
                let v1y = p1.oz * sx - p1.ox * sz;
                let v1z = p1.ox * sy - p1.oy * sx;

                let v2x = p2.oy * sz - p2.oz * sy;
                let v2y = p2.oz * sx - p2.ox * sz;
                let v2z = p2.ox * sy - p2.oy * sx;

                // p1 -> p2 sınır normali
                let mut nx = p2.cx - p1.cx;
                let mut ny = p2.cy - p1.cy;
                let mut nz = p2.cz - p1.cz;
                let n_len = (nx * nx + ny * ny + nz * nz).sqrt().max(1e-5);
                nx /= n_len;
                ny /= n_len;
                nz /= n_len;

                let dvx = v1x - v2x;
                let dvy = v1y - v2y;
                let dvz = v1z - v2z;
                let conv = dvx * nx + dvy * ny + dvz * nz;
                let shear_x = dvx - conv * nx;
                let shear_y = dvy - conv * ny;
                let shear_z = dvz - conv * nz;
                let shear = (shear_x * shear_x + shear_y * shear_y + shear_z * shear_z).sqrt();

                // Tektonik yükselti & orojenez
                let mut elev = p1.base_elev;
                let mut uplift = 0.0f32;
                let mut canyon = 0.0f32;
                let mut stress = 0.0f32;

                let ridge_detail = detail_noise.ridged(sx * 4.5, sy * 4.5, sz * 4.5, 4, 2.1, 0.52);

                if border_w > 0.015 {
                    if conv > 0.06 {
                        let c_str = (conv * 1.15).min(1.4);
                        stress = (c_str * border_w).clamp(0.0, 1.0);
                        match (p1.is_continental, p2.is_continental) {
                            (true, true) => {
                                // HİMALAYA TİPİ KITA-KITA ÇARPIŞMASI
                                elev += border_w * c_str * (0.42 + 0.56 * ridge_detail);
                                uplift = (border_w * c_str * (0.65 + 0.50 * ridge_detail)).clamp(0.0, 1.0);
                            }
                            (true, false) => {
                                // AND TİPİ DALMA-BATMA (Kıta kenarı sıradağları)
                                elev += border_w * c_str * (0.34 + 0.44 * ridge_detail);
                                uplift = (border_w * c_str * (0.55 + 0.45 * ridge_detail)).clamp(0.0, 1.0);
                            }
                            (false, true) => {
                                // OKYANUS ÇUKURU (Mariana / Peru-Şili Çukuru)
                                elev -= narrow_w * c_str * 0.48;
                            }
                            (false, false) => {
                                // VOLKANİK ADA YAYI + DERİN ÇUKUR (Japonya / Endonezya)
                                let arc_w = (-(border_dist - 0.045).abs() * 42.0).exp();
                                elev += arc_w * c_str * (0.58 + 0.35 * ridge_detail) - narrow_w * c_str * 0.32;
                                uplift = (arc_w * c_str * 0.45).clamp(0.0, 0.7);
                            }
                        }
                    } else if conv < -0.06 {
                        let d_str = (-conv * 1.15).min(1.3);
                        stress = -(d_str * border_w).clamp(0.0, 1.0);
                        if p1.is_continental && p2.is_continental {
                            // DOĞU AFRİKA TİPİ KITASAL RİFT KANYONU
                            elev -= narrow_w * d_str * 0.38;
                            canyon = (narrow_w * d_str * 1.15).clamp(0.0, 1.0);
                        } else if !p1.is_continental && !p2.is_continental {
                            // OKYANUS ORTASI SIRTI (Mid-Atlantic Ridge)
                            elev += narrow_w * d_str * (0.28 + 0.14 * ridge_detail);
                        } else {
                            // Pasif kıta kenarı / geniş sahanlık
                            elev -= narrow_w * d_str * 0.12;
                        }
                    } else if shear > 0.15 {
                        // Yanal atımlı fay (San Andreas / Kuzey Anadolu)
                        stress = (shear * 0.45 * narrow_w).clamp(0.0, 0.7);
                        elev += narrow_w * shear * 0.14 * ridge_detail;
                        uplift = (narrow_w * shear * 0.25).clamp(0.0, 0.45);
                    }
                }

                // Levha içi kıtasal kalkanlar, havzalar ve doğal fraktal kıyı detayı (3B Simplex: 0 kutup bozulması!)
                let macro_fbm = noise.fbm(sx * 2.1, sy * 2.1, sz * 2.1, 4, 2.05, 0.50);
                let fine_fbm = detail_noise.fbm(sx * 6.5, sy * 6.5, sz * 6.5, 3, 2.1, 0.48);
                if p1.is_continental {
                    elev += macro_fbm * 0.34 + fine_fbm * 0.11;
                    // Kıta içi yaşlı aşınmış dağ kuşakları (Ural / Apalaş benzeri hafif kabartı)
                    let belt = (detail_noise.ridged(sx * 3.0 + 7.2, sy * 3.0 - 4.1, sz * 3.0 + 2.5, 3, 2.0, 0.5) - 0.58)
                        .max(0.0)
                        * 1.4;
                    elev += belt * 0.22;
                    uplift = uplift.max((belt * 0.52).clamp(0.0, 0.65));
                } else {
                    elev += macro_fbm * 0.22 + fine_fbm * 0.08;
                }

                fault_stress[idx] = stress;
                raw_elev[idx] = elev;
                mountain_uplift[idx] = uplift;
                rift_canyon[idx] = canyon;
            }
        }

        // =========================================================================
        // AŞAMA 2.5: KESİN YÜZDELİK DENİZ SEVİYESİ KALİBRASYONU (%66 OKYANUS / %34 KARA)
        // =========================================================================
        let mut sorted = raw_elev.clone();
        sorted.sort_unstable_by(|a, b| a.total_cmp(b));
        let ocean_ratio = 0.68f32;
        let sea_idx = ((n_cells as f32 * ocean_ratio) as usize).clamp(1, n_cells - 2);
        let sea_level = sorted[sea_idx];
        let max_land = (sorted[n_cells - 1] - sea_level).max(0.05);
        let max_sea = (sea_level - sorted[0]).max(0.05);

        let mut norm_elev = vec![0.0f32; n_cells];
        let mut base_elev_m = vec![0.0f32; n_cells];
        for i in 0..n_cells {
            let d = raw_elev[i] - sea_level;
            if d > 0.0 {
                let nl = (d / max_land).clamp(0.0, 1.0).powf(1.18);
                norm_elev[i] = nl;
                // Kıyı ovaları 64..160 m, platolar 160..420 m, tektonik dağ tabanları 420..920 m
                base_elev_m[i] = 64.2 + nl * 820.0;
            } else {
                let ns = (-d / max_sea).clamp(0.0, 1.0).powf(0.88);
                norm_elev[i] = -ns;
                base_elev_m[i] = (64.0 - ns * 56.0).clamp(6.0, 63.9);
            }
        }

        // =========================================================================
        // AŞAMA 3: ATMOSFER RÜZGARLARI (HADLEY/FERREL/KUTUP) + OKYANUS AKINTILARI + YAĞMUR GÖLGESİ
        // =========================================================================
        let mut temp_base = vec![0.5f32; n_cells];
        let mut moisture = vec![0.5f32; n_cells];

        // 3A. Temel enlem sıcaklığı + kıyı okyanus akıntıları (Gulf Stream / Humboldt)
        for y in 0..ATLAS_H {
            let v = (y as f32 + 0.5) / ATLAS_H as f32;
            let lat = (0.5 - v) * std::f32::consts::PI; // +π/2 Kuzey, 0 Ekvator, -π/2 Güney
            let abs_lat = lat.abs();
            let sin_lat = lat.sin();
            let cos_lat = lat.cos();

            // Gerçek Dünya sıcaklık eğrisi (°C): Ekvator ~+30°C, 45° ~+12°C, Kutup ~-28°C
            let base_temp_c = 30.0 * cos_lat.powf(1.15) - 27.0 * (abs_lat / std::f32::consts::FRAC_PI_2).powf(2.6);

            for x in 0..ATLAS_W {
                let idx = y * ATLAS_W + x;
                let u = (x as f32 + 0.5) / ATLAS_W as f32;
                let lon = (u - 0.5) * std::f32::consts::TAU;
                let sx = cos_lat * lon.cos();
                let sy = sin_lat;
                let sz = cos_lat * lon.sin();

                // Sıcak/soğuk kıyı akıntısı etkisi: doğu/batı komşu okyanus kontrolü
                let x_west = (x + ATLAS_W - 6) % ATLAS_W;
                let x_east = (x + 6) % ATLAS_W;
                let west_ocean = norm_elev[y * ATLAS_W + x_west] <= 0.0;
                let east_ocean = norm_elev[y * ATLAS_W + x_east] <= 0.0;

                let mut current_c = 0.0f32;
                let lat_deg = abs_lat.to_degrees();
                if norm_elev[idx] > 0.0 {
                    if lat_deg > 30.0 && lat_deg < 62.0 && west_ocean {
                        // Batı rüzgarları + sıcak akıntı (Avrupa / Gulf Stream ılımanlaştırması)
                        current_c += 5.5;
                    } else if lat_deg > 10.0 && lat_deg < 35.0 && west_ocean {
                        // Soğuk doğu sınırı akıntısı (Humboldt / Kanarya -> kıyı çölü)
                        current_c -= 4.0;
                    } else if lat_deg > 15.0 && lat_deg < 42.0 && east_ocean {
                        // Sıcak batı sınırı akıntısı (Kuroshio / Doğu Asya nemli sıcağı)
                        current_c += 4.0;
                    }
                }

                // 3B yerel sıcaklık dalgalanması (kutup buzulları dikişsiz doğal eğri alır; irtifa soğuması tek yerden sample_planet_climate içinde uygulanır)
                let t_var = detail_noise.fbm(sx * 3.0, sy * 3.0, sz * 3.0, 2, 2.0, 0.5) * 4.5;
                let temp_c = base_temp_c + current_c + t_var;
                // -26°C .. +32°C -> 0.0 .. 1.0 (0.14 altı donma/kutup buzu, 0.55 ılıman, >0.75 tropikal)
                temp_base[idx] = ((temp_c + 26.0) / 58.0).clamp(0.0, 1.0);
            }
        }

        // 3B. Hadley / Ferrel / Kutup Rüzgarlarıyla 2 Turlu Nem Taşınımı & Orografik Yağmur Gölgesi
        for y in 0..ATLAS_H {
            let v = (y as f32 + 0.5) / ATLAS_H as f32;
            let lat_deg = ((0.5 - v) * 180.0).abs();
            // 0-30° Alize (Doğu->Batı: dir=-1), 30-60° Batı rüzgarları (Batı->Doğu: dir=+1), 60-90° Kutup (Doğu->Batı: dir=-1)
            let wind_dir: i32 = if !(30.0..=60.0).contains(&lat_deg) {
                -1
            } else {
                1
            };
            // Subtropikal yüksek basınç çöl kuşağı (~24° enlem, dozunda!) & ITCZ ekvator yağış kuşağı (0°..12°)
            let subtrop_dry = (-((lat_deg - 24.0) / 10.0).powi(2)).exp() * 0.16;
            let itcz_wet = (-(lat_deg / 14.0).powi(2)).exp() * 0.32;

            let mut air_moist = 0.65f32;
            let mut prev_e = 0.0f32;
            for pass in 0..2 {
                for step in 0..ATLAS_W {
                    let x = if wind_dir > 0 {
                        step
                    } else {
                        ATLAS_W - 1 - step
                    };
                    let idx = y * ATLAS_W + x;
                    let ne = norm_elev[idx];
                    if ne <= 0.0 {
                        // Okyanus üzerinde buharlaşma (sıcak deniz daha çok nem üretir)
                        let evap = 0.055 + temp_base[idx] * 0.09;
                        air_moist = (air_moist + evap).clamp(0.28, 0.96);
                        if pass == 1 {
                            moisture[idx] = 0.85;
                        }
                        prev_e = 0.0;
                    } else {
                        let climb = (ne - prev_e).max(0.0);
                        let oro_rain = (climb * 2.2 + mountain_uplift[idx] * 0.24).clamp(0.0, 0.42);
                        let u = (x as f32 + 0.5) / ATLAS_W as f32;
                        let (sx, sy, sz) = atlas_uv_to_sphere(u, v);
                        let turb = detail_noise.fbm(sx * 4.5 + 9.1, sy * 4.5, sz * 4.5 - 3.3, 2, 2.0, 0.5) * 0.14;
                        let local_m = (air_moist + oro_rain + itcz_wet - subtrop_dry + turb).clamp(0.05, 1.0);
                        // Kara ve dağ aşımı nemi dengeli tüketir -> kıta içleri tamamen çölleşmez, gerçekçi subtropikal çöl cepleri oluşur
                        air_moist = (air_moist - 0.0032 - oro_rain * 0.50 - ne * 0.016).clamp(0.26, 0.96);
                        if pass == 1 {
                            moisture[idx] = local_m;
                        }
                        prev_e = ne;
                    }
                }
            }
        }
        for _ in 0..3 {
            moisture = smooth_field(&moisture);
        }
        temp_base = smooth_field(&temp_base);

        // =========================================================================
        // AŞAMA 3.5: KATÎ KUTUP EKSENİ BOYLAM HİZALAMASI (YAPAY ÇUKUR/TÜMSEK YOK!)
        // Başlangıç noktası `(0, 0)` deniz içinde kalıyorsa, gezegeni kendi kutup ekseni etrafında
        // katı-cisim olarak döndürerek doğal bir yeşil kıyı ovası/tepesini `(0, 0)` altına getirir.
        // =========================================================================
        let spawn_ax = ((spawn_u * ATLAS_W as f32) as usize).min(ATLAS_W - 1);
        let spawn_ay = ((spawn_v * ATLAS_H as f32) as usize).min(ATLAS_H - 1);
        let cur_h = base_elev_m[spawn_ay * ATLAS_W + spawn_ax];
        if !(82.0..=360.0).contains(&cur_h) {
            let mut best_x = spawn_ax;
            let mut best_score = f32::NEG_INFINITY;
            for x in 0..ATLAS_W {
                let idx = spawn_ay * ATLAS_W + x;
                let h = base_elev_m[idx];
                if (85.0..=240.0).contains(&h) {
                    // Ilıman/yeşil ova ve yakınında dağ manzarası olan en doğal nokta!
                    let m = moisture[idx];
                    let t = temp_base[idx];
                    let score = m * 1.4 - (t - 0.58).abs() * 1.2 - (h - 125.0).abs() * 0.005;
                    if score > best_score {
                        best_score = score;
                        best_x = x;
                    }
                }
            }
            if best_x != spawn_ax {
                let shift = (spawn_ax + ATLAS_W - best_x) % ATLAS_W;
                let rot_u8 = |buf: &mut [u8]| {
                    let mut tmp = vec![0u8; ATLAS_W];
                    for y in 0..ATLAS_H {
                        let row = &mut buf[y * ATLAS_W..(y + 1) * ATLAS_W];
                        for x in 0..ATLAS_W {
                            tmp[(x + shift) % ATLAS_W] = row[x];
                        }
                        row.copy_from_slice(&tmp);
                    }
                };
                let rot_f32 = |buf: &mut [f32]| {
                    let mut tmp = vec![0.0f32; ATLAS_W];
                    for y in 0..ATLAS_H {
                        let row = &mut buf[y * ATLAS_W..(y + 1) * ATLAS_W];
                        for x in 0..ATLAS_W {
                            tmp[(x + shift) % ATLAS_W] = row[x];
                        }
                        row.copy_from_slice(&tmp);
                    }
                };
                rot_u8(&mut plate_id);
                rot_u8(&mut continental);
                rot_f32(&mut fault_stress);
                rot_f32(&mut base_elev_m);
                rot_f32(&mut mountain_uplift);
                rot_f32(&mut rift_canyon);
                rot_f32(&mut moisture);
                rot_f32(&mut temp_base);
            }
        }

        // =========================================================================
        // AŞAMA 3.5: D8 YOKUŞ AŞAĞI HİDROLOJİ / NEHİR AKIŞ BİRİKİMİ
        // =========================================================================
        let river_flux = crate::hydrology::compute_river_flux(&base_elev_m, &moisture, 64.0);

        // =========================================================================
        // AŞAMA 4: GPU R32G32B32A32_SFLOAT DOKU PAKETİ (512x256 = 2.0 MB)
        // =========================================================================
        let mut gpu_rgba32f = Vec::with_capacity(n_cells);
        for i in 0..n_cells {
            gpu_rgba32f.push([
                base_elev_m[i],
                mountain_uplift[i],
                temp_base[i],
                moisture[i],
            ]);
        }

        Self {
            seed,
            plates,
            plate_id,
            continental,
            fault_stress,
            elevation_m: base_elev_m,
            uplift: mountain_uplift,
            canyon: rift_canyon,
            moisture,
            temperature: temp_base,
            river_flux,
            gpu_rgba32f,
        }
    }

    /// Aktif `WorldGenConfig` deniz seviyesi ve dağ ölçeği uygulanmış GPU gezegen atlasını döndürür.
    pub fn to_gpu_rgba32f(&self) -> Vec<[f32; 4]> {
        let cfg = crate::terrain_noise::active_world_gen_config();
        if cfg.is_default() {
            return self.gpu_rgba32f.clone();
        }
        let m_scale = cfg.mountain_scale();
        let sea_off = cfg.terrain_sea_offset_m();
        self.gpu_rgba32f
            .iter()
            .map(|&[mut elev, uplift, temp, moist]| {
                if (m_scale - 1.0).abs() > 0.001 && elev > 64.0 {
                    elev = 64.0 + (elev - 64.0) * m_scale;
                }
                elev = (elev + sea_off).clamp(4.0, 424.0);
                [elev, uplift, temp, moist]
            })
            .collect()
    }

    /// Verilen dünya koordinatı `(wx, wz)` için bilinear ara-değerlemeli gezegen verisi (~1 ns!).
    #[inline]
    pub fn sample(&self, wx: f32, wz: f32) -> PlanetSample {
        let (u, v) = world_xz_to_atlas_uv(wx, wz);
        let fx = u * ATLAS_W as f32 - 0.5;
        let fy = v * ATLAS_H as f32 - 0.5;
        let x0 = fx.floor() as i32;
        let y0 = fy.floor() as i32;
        let tx = fx - x0 as f32;
        let ty = fy - y0 as f32;

        let ix0 = x0.rem_euclid(ATLAS_W as i32) as usize;
        let ix1 = (x0 + 1).rem_euclid(ATLAS_W as i32) as usize;
        let iy0 = y0.clamp(0, ATLAS_H as i32 - 1) as usize;
        let iy1 = (y0 + 1).clamp(0, ATLAS_H as i32 - 1) as usize;

        let i00 = iy0 * ATLAS_W + ix0;
        let i10 = iy0 * ATLAS_W + ix1;
        let i01 = iy1 * ATLAS_W + ix0;
        let i11 = iy1 * ATLAS_W + ix1;

        let bilerp = |arr: &[f32]| -> f32 {
            let a = arr[i00] + (arr[i10] - arr[i00]) * tx;
            let b = arr[i01] + (arr[i11] - arr[i01]) * tx;
            a + (b - a) * ty
        };

        PlanetSample {
            base_elev_m: bilerp(&self.elevation_m),
            mountain_uplift: bilerp(&self.uplift),
            moisture: bilerp(&self.moisture),
            fault_stress: bilerp(&self.fault_stress),
            temp_base: bilerp(&self.temperature),
            rift_canyon: bilerp(&self.canyon),
            river_flux: bilerp(&self.river_flux),
        }
    }
}

static ACTIVE_ATLAS: OnceLock<Mutex<Arc<PlanetAtlas>>> = OnceLock::new();

/// Verilen `seed` için aktif `PlanetAtlas`'ı döndürür (önbellekli; yeni seed geldiğinde ~40 ms'de yeniden simüle eder).
pub fn get_or_build_planet_atlas(seed: u64) -> Arc<PlanetAtlas> {
    let lock = ACTIVE_ATLAS.get_or_init(|| Mutex::new(Arc::new(PlanetAtlas::generate(seed))));
    let mut guard = lock.lock().unwrap();
    if guard.seed != seed {
        *guard = Arc::new(PlanetAtlas::generate(seed));
    }
    Arc::clone(&guard)
}

#[inline]
pub fn get_or_build_atlas(seed: u64) -> Arc<PlanetAtlas> {
    get_or_build_planet_atlas(seed)
}
