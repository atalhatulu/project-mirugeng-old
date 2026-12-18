//! 3B yeraltı mağara, galeri, sarkıt ve kristal damarı alanı.

use crate::greedy_mesher::LANDSCAPE_WATER_Y_M;
use crate::material;

use super::{smooth2, vnoise2};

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
    if slope > 0.68 && depth > 0.8 && depth < 8.0 && surf_h > local_water_y + 8.0 {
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

    let mut grotto_cache: Option<bool> = None;
    let mut check_grotto = || -> bool {
        *grotto_cache.get_or_insert_with(|| {
            vnoise3(wx * 0.014, wy * 0.020, wz * 0.014, seed ^ 0xC715) > 0.61
        })
    };

    if field > 0.0 {
        // Mağara içi: tabandan uca sivrilen konik sarkıtlar, dikitler ve ince kristal uçları
        if field < 0.12 && depth > 3.2 {
            let taper = (field / 0.12).clamp(0.0, 1.0);
            let col = vnoise2(wx * 0.42, wz * 0.42, seed ^ 0x57A1);
            if col > 0.74 + taper * 0.14 {
                let near_ceil =
                    faded_cave_field(wx, wy + 1.8, wz, surf_h, slope, seed, allow_sealed_caves)
                        <= 0.0;
                let near_floor = !near_ceil
                    && faded_cave_field(wx, wy - 1.8, wz, surf_h, slope, seed, allow_sealed_caves)
                        <= 0.0;
                if near_ceil || near_floor {
                    let tip_crystal = (col > 0.83 || (taper > 0.55 && col > 0.81)) && check_grotto();
                    return Some(if tip_crystal {
                        material::CRYSTAL
                    } else {
                        material::STONE
                    });
                }
            }
        }

        // Grotto duvar/tavan birleşimlerinde 2-3 voksellik kristal kümeleri
        if field < 0.09 && depth > 5.0 {
            let c_noise = vnoise3(wx * 0.48, wy * 0.48, wz * 0.48, seed ^ 0xE317);
            if c_noise > 0.74 && check_grotto() {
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

        return Some(material::AIR);
    }

    // Mağara kabuğu: kristal grottoların duvar/zeminlerinde koyu bazalt, yosunlu taş ve kristal damarları
    if field > -0.09 && check_grotto() {
        let wall_tex = vnoise3(wx * 0.16, wy * 0.16, wz * 0.16, seed ^ 0xBA5A);
        if depth > 5.0 && wall_tex > 0.86 {
            return Some(material::CRYSTAL);
        } else if wall_tex > 0.64 {
            return Some(material::MOSS_STONE);
        } else if wall_tex < 0.46 {
            return Some(material::BASALT);
        }
    }

    None
}

/// Chunk tamamen yeraltında olsa bile içinde mağara/grotto veya dik yamaç çıkıntısı bulunup bulunmadığını hızlıca kontrol eder.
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
    if base_y + chunk_m < 10.0 || max_h <= min_water_y + 5.0 || base_y > max_h - 0.5 {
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
            let slope_fade = if max_h > min_water_y + 8.0 {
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

