//! 64×64 Kesintisiz Periyodik (Toroidal) Blok Doku Atlası (`sampler2DArray`, 32 katman, 7 mipmap, `R8G8B8A8_SRGB`).
//!
//! Her katman deterministik olarak CPU'da üretilir ve tek seferde VRAM'e yüklenir.
//! RGB kanalları sRGB renk bilgisini, alfa (`A`) kanalı ise doğrusal yükseklik/kabartma (`height`)
//! haritasını taşır (`voxel_mesh.frag` mikro-bump üretiminde kullanır).
//! Uzaktan titremeyi önlemek için doğrusal uzayda 2×2 kutu filtreli mipmap zinciri hesaplanır.

use ash::vk;
use gpu_allocator::vulkan::{Allocation, AllocationCreateDesc, AllocationScheme};
use gpu_allocator::MemoryLocation;

use crate::context::VulkanContext;

/// Temel doku piksel çözünürlüğü (64×64 texel / makro karo).
pub const BLOCK_TEX_SIZE: u32 = 64;
/// Mipmap seviye sayısı: 64, 32, 16, 8, 4, 2, 1.
pub const BLOCK_TEX_MIPS: u32 = 7;
/// Atlas katman sayısı (`voxel_mesh.frag` `block_tex_layer` eşlemesi ile birebir uyumlu).
pub const BLOCK_TEX_LAYERS: u32 = 32;

const TEX_DIM_I32: i32 = BLOCK_TEX_SIZE as i32;
const TEX_PIXELS: usize = (BLOCK_TEX_SIZE * BLOCK_TEX_SIZE) as usize;

pub struct BlockTextureArray {
    pub image: vk::Image,
    pub view: vk::ImageView,
    pub sampler: vk::Sampler,
    allocation: Option<Allocation>,
}

#[inline]
fn hash2d(x: i32, y: i32, seed: u32) -> f32 {
    let mut h = (x as u32)
        .wrapping_mul(374_761_393)
        .wrapping_add((y as u32).wrapping_mul(668_265_263))
        .wrapping_add(seed.wrapping_mul(1_274_126_177));
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    h ^= h >> 16;
    (h & 0xFFFF) as f32 / 65535.0
}

#[inline]
fn hash2d_periodic(x: i32, y: i32, period_x: i32, period_y: i32, seed: u32) -> f32 {
    let wx = x.rem_euclid(period_x.max(1));
    let wy = y.rem_euclid(period_y.max(1));
    hash2d(wx, wy, seed)
}

#[inline]
fn smoothstep01(t: f32) -> f32 {
    let u = t.clamp(0.0, 1.0);
    u * u * (3.0 - 2.0 * u)
}

/// Toroidal (dikişsiz) 2B değer gürültüsü: `[0, 32)` aralığında hem X hem Y ekseninde tam periyodik.
#[inline]
fn value_noise_periodic(x: f32, y: f32, freq_x: i32, freq_y: i32, seed: u32) -> f32 {
    let fx = x * (freq_x as f32 / BLOCK_TEX_SIZE as f32);
    let fy = y * (freq_y as f32 / BLOCK_TEX_SIZE as f32);
    let ix = fx.floor() as i32;
    let iy = fy.floor() as i32;
    let tx = smoothstep01(fx - ix as f32);
    let ty = smoothstep01(fy - iy as f32);
    let n00 = hash2d_periodic(ix, iy, freq_x, freq_y, seed);
    let n10 = hash2d_periodic(ix + 1, iy, freq_x, freq_y, seed);
    let n01 = hash2d_periodic(ix, iy + 1, freq_x, freq_y, seed);
    let n11 = hash2d_periodic(ix + 1, iy + 1, freq_x, freq_y, seed);
    let nx0 = n00 + (n10 - n00) * tx;
    let nx1 = n01 + (n11 - n01) * tx;
    nx0 + (nx1 - nx0) * ty
}

/// 3 oktavlı toroidal fBm gürültüsü (0..1).
#[inline]
fn fbm_periodic(x: i32, y: i32, base_fx: i32, base_fy: i32, seed: u32) -> f32 {
    let xf = x as f32 + 0.5;
    let yf = y as f32 + 0.5;
    let o0 = value_noise_periodic(xf, yf, base_fx, base_fy, seed);
    let o1 = value_noise_periodic(xf, yf, base_fx * 2, base_fy * 2, seed + 37);
    let o2 = value_noise_periodic(xf, yf, base_fx * 4, base_fy * 4, seed + 89);
    o0 * 0.55 + o1 * 0.30 + o2 * 0.15
}

/// Toroidal Worley hücresel mesafe: `(f1, f2 - f1, cell_rnd)` döndürür.
/// `f2 - f1` kenar/çatlak tespiti, `f1` yuvarlak çakıl/benek, `cell_rnd` hücre tonu için kullanılır.
fn worley_periodic(x: i32, y: i32, cells_x: i32, cells_y: i32, seed: u32) -> (f32, f32, f32) {
    let px = (x as f32 + 0.5) * (cells_x as f32 / BLOCK_TEX_SIZE as f32);
    let py = (y as f32 + 0.5) * (cells_y as f32 / BLOCK_TEX_SIZE as f32);
    let cx = px.floor() as i32;
    let cy = py.floor() as i32;
    let mut f1 = 1e9f32;
    let mut f2 = 1e9f32;
    let mut best_rnd = 0.5f32;
    for dy in -1..=1 {
        for dx in -1..=1 {
            let nx = cx + dx;
            let ny = cy + dy;
            let jx = 0.14 + 0.72 * hash2d_periodic(nx, ny, cells_x, cells_y, seed);
            let jy = 0.14 + 0.72 * hash2d_periodic(nx, ny, cells_x, cells_y, seed + 53);
            let rx = (nx as f32 + jx) - px;
            let ry = (ny as f32 + jy) - py;
            let d = (rx * rx + ry * ry).sqrt();
            if d < f1 {
                f2 = f1;
                f1 = d;
                best_rnd = hash2d_periodic(nx, ny, cells_x, cells_y, seed + 131);
            } else if d < f2 {
                f2 = d;
            }
        }
    }
    (f1, (f2 - f1).max(0.0), best_rnd)
}

#[inline]
fn rgba_u8(r: f32, g: f32, b: f32, height: f32) -> [u8; 4] {
    [
        r.clamp(0.0, 255.0).round() as u8,
        g.clamp(0.0, 255.0).round() as u8,
        b.clamp(0.0, 255.0).round() as u8,
        (height.clamp(0.0, 1.0) * 255.0).round() as u8,
    ]
}

#[inline]
fn tint_rgb_h(base: [u8; 3], k: f32, height: f32) -> [u8; 4] {
    rgba_u8(base[0] as f32 * k, base[1] as f32 * k, base[2] as f32 * k, height)
}

#[inline]
fn mix_rgb_h(a: [u8; 3], b: [u8; 3], t: f32, height: f32) -> [u8; 4] {
    let u = t.clamp(0.0, 1.0);
    rgba_u8(
        a[0] as f32 + (b[0] as f32 - a[0] as f32) * u,
        a[1] as f32 + (b[1] as f32 - a[1] as f32) * u,
        a[2] as f32 + (b[2] as f32 - a[2] as f32) * u,
        height,
    )
}

#[inline]
fn srgb_to_linear(u: u8) -> f32 {
    let c = u as f32 / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

#[inline]
fn linear_to_srgb(l: f32) -> u8 {
    let c = l.clamp(0.0, 1.0);
    let s = if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    };
    (s * 255.0 + 0.5).clamp(0.0, 255.0) as u8
}

/// Temel piksel katmanından bir sonraki yarı-çözünürlüklü mipmap'i doğrusal uzayda üretir.
/// RGB kanalları sRGB->linear->sRGB ortalama ile, alfa (height) kanalı doğrudan doğrusal ortalama ile korunur.
fn downsample_mip_linear(src: &[u8], src_dim: u32) -> Vec<u8> {
    let dst_dim = (src_dim / 2).max(1);
    let mut dst = Vec::with_capacity((dst_dim * dst_dim * 4) as usize);
    for y in 0..dst_dim {
        for x in 0..dst_dim {
            let sx = x * 2;
            let sy = y * 2;
            let idx = [
                ((sy * src_dim + sx) * 4) as usize,
                ((sy * src_dim + sx + 1) * 4) as usize,
                (((sy + 1) * src_dim + sx) * 4) as usize,
                (((sy + 1) * src_dim + sx + 1) * 4) as usize,
            ];
            let mut lr = 0.0f32;
            let mut lg = 0.0f32;
            let mut lb = 0.0f32;
            let mut la = 0u32;
            for i in idx {
                lr += srgb_to_linear(src[i]);
                lg += srgb_to_linear(src[i + 1]);
                lb += srgb_to_linear(src[i + 2]);
                la += src[i + 3] as u32;
            }
            dst.push(linear_to_srgb(lr * 0.25));
            dst.push(linear_to_srgb(lg * 0.25));
            dst.push(linear_to_srgb(lb * 0.25));
            dst.push(((la + 2) / 4).min(255) as u8);
        }
    }
    dst
}

fn gen_grass_top(base: [u8; 3], light: [u8; 3], dark: [u8; 3], seed: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity(TEX_PIXELS * 4);
    for y in 0..TEX_DIM_I32 {
        for x in 0..TEX_DIM_I32 {
            // Toroidal çim tutamları + yönlü ince bıçak dokusu
            let clump = fbm_periodic(x, y, 4, 4, seed);
            let blade = value_noise_periodic(x as f32 + 0.5, y as f32 + 0.5, 16, 8, seed + 29);
            let micro = hash2d_periodic(x, y, TEX_DIM_I32, TEX_DIM_I32, seed + 71);
            let h_raw = (clump * 0.50 + blade * 0.35 + micro * 0.15).clamp(0.0, 1.0);
            let px = if blade > 0.68 || (clump > 0.62 && micro > 0.55) {
                mix_rgb_h(base, light, 0.38 + 0.52 * blade, 0.66 + 0.30 * h_raw)
            } else if clump < 0.34 || blade < 0.24 {
                mix_rgb_h(base, dark, 0.42 + 0.45 * (1.0 - clump), 0.24 + 0.26 * h_raw)
            } else {
                tint_rgb_h(base, 0.90 + 0.18 * h_raw, 0.44 + 0.28 * h_raw)
            };
            out.extend_from_slice(&px);
        }
    }
    out
}

fn gen_dirt(base: [u8; 3], pebble: [u8; 3], seed: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity(TEX_PIXELS * 4);
    for y in 0..TEX_DIM_I32 {
        for x in 0..TEX_DIM_I32 {
            let soil = fbm_periodic(x, y, 4, 4, seed);
            let (f1, _edge, cell_rnd) = worley_periodic(x, y, 6, 6, seed + 17);
            let micro = hash2d_periodic(x, y, TEX_DIM_I32, TEX_DIM_I32, seed + 43);
            // Seyrek yuvarlak çakıl taşları (toroidal)
            let is_pebble = f1 < 0.24 && cell_rnd > 0.62;
            let px = if is_pebble {
                let dome = (1.0 - f1 / 0.24).clamp(0.0, 1.0);
                tint_rgb_h(pebble, 0.86 + 0.22 * dome, 0.72 + 0.24 * dome)
            } else if soil < 0.34 {
                tint_rgb_h(base, 0.72 + 0.18 * micro, 0.22 + 0.22 * soil)
            } else {
                let k = 0.84 + 0.28 * soil + (micro - 0.5) * 0.08;
                tint_rgb_h(base, k, 0.38 + 0.34 * soil)
            };
            out.extend_from_slice(&px);
        }
    }
    out
}

fn gen_gravel(base: [u8; 3], pebble: [u8; 3], seed: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity(TEX_PIXELS * 4);
    for y in 0..TEX_DIM_I32 {
        for x in 0..TEX_DIM_I32 {
            let (f1, edge, cell_rnd) = worley_periodic(x, y, 8, 8, seed);
            let micro = hash2d_periodic(x, y, TEX_DIM_I32, TEX_DIM_I32, seed + 61);
            let crevice = edge < 0.085;
            let px = if crevice {
                tint_rgb_h(base, 0.54 + 0.14 * micro, 0.16 + 0.12 * micro)
            } else {
                let dome = (1.0 - (f1 / 0.65).clamp(0.0, 1.0)).powf(0.75);
                let col = if cell_rnd > 0.55 { pebble } else { base };
                tint_rgb_h(col, 0.80 + 0.28 * dome + (cell_rnd - 0.5) * 0.16, 0.42 + 0.52 * dome)
            };
            out.extend_from_slice(&px);
        }
    }
    out
}

fn gen_grass_side(
    grass_top: [u8; 3],
    grass_dark: [u8; 3],
    dirt_base: [u8; 3],
    dirt_pebble: [u8; 3],
    seed: u32,
) -> Vec<u8> {
    // y=0 en üst kenar (voxel_mesh.frag yan yüz V eksenini 1.0 - fract(...) olarak çevirir);
    // 32 sütunluk periyodik çim saçağı (x=31 -> x=0 dikişsiz bağlanır).
    const FRINGE_HEIGHT: [i32; 32] = [
        8, 9, 11, 10, 8, 7, 9, 12, 11, 9, 8, 10, 12, 10, 8, 7,
        9, 11, 12, 10, 8, 9, 11, 10, 8, 7, 10, 12, 11, 9, 8, 9,
    ];
    let dirt = gen_dirt(dirt_base, dirt_pebble, seed + 55);
    let mut out = Vec::with_capacity(TEX_PIXELS * 4);
    let scale_f = BLOCK_TEX_SIZE as f32 / 32.0;
    let shadow_rows = (scale_f.round() as i32).max(1);
    for y in 0..TEX_DIM_I32 {
        for x in 0..TEX_DIM_I32 {
            // 32 sütunluk periyodik saçağı mevcut çözünürlüğe yumuşak (lineer) ölçekle
            let sx = x as f32 / scale_f;
            let i0 = (sx.floor() as usize) % FRINGE_HEIGHT.len();
            let i1 = (i0 + 1) % FRINGE_HEIGHT.len();
            let frac = sx - sx.floor();
            let h_f = (FRINGE_HEIGHT[i0] as f32 * (1.0 - frac) + FRINGE_HEIGHT[i1] as f32 * frac) * scale_f;
            let h = h_f.round() as i32;
            let blade = value_noise_periodic(x as f32 + 0.5, y as f32 + 0.5, 16, 8, seed + 13);
            let micro = hash2d_periodic(x, y, TEX_DIM_I32, TEX_DIM_I32, seed);
            if y < h - shadow_rows {
                let px = if blade > 0.66 {
                    tint_rgb_h(grass_top, 1.06 + 0.08 * micro, 0.72 + 0.22 * blade)
                } else if blade < 0.28 {
                    tint_rgb_h(grass_dark, 0.92 + 0.10 * micro, 0.52 + 0.16 * blade)
                } else {
                    tint_rgb_h(grass_top, 0.94 + 0.12 * blade, 0.62 + 0.18 * blade)
                };
                out.extend_from_slice(&px);
            } else if y < h {
                // Organik koyu sarkan çim ucu (hafif kabartmalı çıkıntı)
                let px = mix_rgb_h(grass_dark, grass_top, blade * 0.40, 0.80);
                out.extend_from_slice(&px);
            } else {
                let idx = ((y * TEX_DIM_I32 + x) * 4) as usize;
                if y < h + shadow_rows * 2 {
                    // Çim saçaklarının hemen altında temas gölgesi ve girinti
                    let d = [dirt[idx], dirt[idx + 1], dirt[idx + 2]];
                    let shade = if y < h + shadow_rows { 0.72 } else { 0.86 };
                    let h_in = if y < h + shadow_rows { 0.24 } else { 0.34 };
                    out.extend_from_slice(&tint_rgb_h(d, shade, h_in));
                } else {
                    out.extend_from_slice(&dirt[idx..idx + 4]);
                }
            }
        }
    }
    out
}

fn gen_stone(base: [u8; 3], dark: [u8; 3], light: [u8; 3], moss: bool, seed: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity(TEX_PIXELS * 4);
    for y in 0..TEX_DIM_I32 {
        for x in 0..TEX_DIM_I32 {
            // Toroidal Worley kaya blokları (yatay tabakalı: 4×6 hücre) + organik taş pürüzü
            let (f1, edge, cell_rnd) = worley_periodic(x, y, 4, 6, seed + 19);
            let grain = fbm_periodic(x, y, 8, 8, seed);
            let micro = hash2d_periodic(x, y, TEX_DIM_I32, TEX_DIM_I32, seed + 73);
            let crack_w = 0.075 + 0.035 * grain;
            let is_crack = edge < crack_w;
            let slab_tint = 0.88 + 0.20 * cell_rnd + (grain - 0.5) * 0.14;
            let mut px = if is_crack {
                let depth = (edge / crack_w).clamp(0.0, 1.0);
                mix_rgb_h(dark, base, 0.25 + 0.35 * depth, 0.14 + 0.20 * depth)
            } else if grain > 0.68 || (f1 < 0.22 && cell_rnd > 0.60) {
                mix_rgb_h(base, light, 0.35 + 0.42 * grain, 0.64 + 0.26 * grain)
            } else if grain < 0.28 {
                mix_rgb_h(base, dark, 0.42, 0.36 + 0.18 * grain)
            } else {
                tint_rgb_h(base, slab_tint + (micro - 0.5) * 0.06, 0.48 + 0.28 * grain)
            };
            if moss {
                let moss_n = fbm_periodic(x, y, 4, 4, seed + 101);
                let in_moss = (is_crack && moss_n > 0.44) || moss_n > 0.60;
                if in_moss {
                    let t = ((moss_n - 0.42) / 0.35).clamp(0.35, 0.92);
                    let moss_col = if micro > 0.62 {
                        [106, 162, 62]
                    } else {
                        [74, 130, 44]
                    };
                    let moss_h = 0.72 + 0.22 * moss_n;
                    px = mix_rgb_h([px[0], px[1], px[2]], moss_col, t, moss_h);
                }
            }
            out.extend_from_slice(&px);
        }
    }
    out
}

fn gen_sand(base: [u8; 3], light: [u8; 3], dark: [u8; 3], seed: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity(TEX_PIXELS * 4);
    for y in 0..TEX_DIM_I32 {
        for x in 0..TEX_DIM_I32 {
            // Tam periyodik sinüs rüzgar dalgası (mod 32 dikişsiz) + organik warp
            let warp = fbm_periodic(x, y, 4, 4, seed + 11) * 1.4;
            let phase = ((x as f32 + y as f32 * 2.0) / BLOCK_TEX_SIZE as f32) * std::f32::consts::TAU * 2.0
                + warp;
            let ripple = phase.sin() * 0.5 + 0.5;
            let fine = value_noise_periodic(x as f32 + 0.5, y as f32 + 0.5, 16, 16, seed + 29);
            let micro = hash2d_periodic(x, y, TEX_DIM_I32, TEX_DIM_I32, seed);
            let h = (0.36 + 0.38 * ripple + 0.14 * fine + 0.08 * micro).clamp(0.0, 1.0);
            let px = if ripple > 0.72 {
                mix_rgb_h(base, light, 0.35 + 0.35 * (ripple - 0.72) / 0.28, h)
            } else if ripple < 0.24 {
                mix_rgb_h(base, dark, 0.32 + 0.28 * (0.24 - ripple) / 0.24, h)
            } else {
                tint_rgb_h(base, 0.93 + 0.12 * fine + (micro - 0.5) * 0.05, h)
            };
            out.extend_from_slice(&px);
        }
    }
    out
}

fn gen_red_sandstone() -> Vec<u8> {
    // 8 bant × 4 satır = 32 satır (tam bölünür -> kenarda sıfır kalınlaşma/dikiş)
    const BANDS: [[u8; 3]; 8] = [
        [176, 92, 54],
        [194, 110, 66],
        [154, 74, 44],
        [184, 100, 58],
        [164, 82, 48],
        [190, 104, 62],
        [148, 70, 42],
        [172, 88, 52],
    ];
    let mut out = Vec::with_capacity(TEX_PIXELS * 4);
    let band_h = BLOCK_TEX_SIZE as f32 / BANDS.len() as f32;
    let wave_amp = 3.0 * (BLOCK_TEX_SIZE as f32 / 32.0);
    for y in 0..TEX_DIM_I32 {
        for x in 0..TEX_DIM_I32 {
            // Toroidal yatay tortul bükülmesi (çözünürlükle orantılı)
            let wave = (fbm_periodic(x, y, 4, 2, 701) - 0.5) * wave_amp;
            let wy = (y as f32 + wave).rem_euclid(BLOCK_TEX_SIZE as f32);
            let band_idx = ((wy / band_h).floor() as usize) % BANDS.len();
            let seam_dist = ((wy % band_h) - band_h * 0.5).abs() / (band_h * 0.5); // 1.0 bant sınırında
            let grain = fbm_periodic(x, y, 8, 8, 709);
            let micro = hash2d_periodic(x, y, TEX_DIM_I32, TEX_DIM_I32, 719);
            let is_erosion = seam_dist > 0.86 && grain < 0.62;
            let b = BANDS[band_idx];
            let px = if is_erosion {
                tint_rgb_h(b, 0.74 + 0.10 * micro, 0.24 + 0.12 * micro)
            } else {
                let h = 0.48 + 0.32 * (1.0 - seam_dist * 0.5) + 0.14 * grain;
                tint_rgb_h(b, 0.88 + 0.22 * grain + (micro - 0.5) * 0.06, h)
            };
            out.extend_from_slice(&px);
        }
    }
    out
}

fn gen_wood_bark(base: [u8; 3], dark: [u8; 3], ridge: [u8; 3], seed: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity(TEX_PIXELS * 4);
    for y in 0..TEX_DIM_I32 {
        for x in 0..TEX_DIM_I32 {
            // Dikey uzatılmış anizotropik toroidal kabuk lifleri (mekanik x&3 şeridi yok)
            let furrow = fbm_periodic(x, y, 8, 2, seed);
            let detail = value_noise_periodic(x as f32 + 0.5, y as f32 + 0.5, 16, 4, seed + 17);
            let micro = hash2d_periodic(x, y, TEX_DIM_I32, TEX_DIM_I32, seed + 41);
            let v = furrow * 0.68 + detail * 0.24 + micro * 0.08;
            let px = if v < 0.34 {
                mix_rgb_h(base, dark, 0.55 + 0.35 * (0.34 - v) / 0.34, 0.16 + 0.28 * (v / 0.34))
            } else if v > 0.66 {
                mix_rgb_h(base, ridge, 0.38 + 0.45 * (v - 0.66) / 0.34, 0.68 + 0.28 * ((v - 0.66) / 0.34))
            } else {
                tint_rgb_h(base, 0.86 + 0.24 * v, 0.38 + 0.36 * v)
            };
            out.extend_from_slice(&px);
        }
    }
    out
}

fn gen_wood_rings(bark: [u8; 3], heart: [u8; 3], ring: [u8; 3]) -> Vec<u8> {
    let mut out = Vec::with_capacity(TEX_PIXELS * 4);
    let center = (BLOCK_TEX_SIZE as f32 - 1.0) * 0.5;
    let scale_f = BLOCK_TEX_SIZE as f32 / 32.0;
    for y in 0..TEX_DIM_I32 {
        for x in 0..TEX_DIM_I32 {
            let dx = x as f32 - center;
            let dy = y as f32 - center;
            let wobble = (fbm_periodic(x, y, 4, 4, 809) - 0.5) * 1.4 * scale_f;
            let d_sq = dx.abs().max(dy.abs());
            let d_rad = (dx * dx + dy * dy).sqrt() + wobble;
            let grain = hash2d_periodic(x, y, TEX_DIM_I32, TEX_DIM_I32, 811);
            let px = if d_sq >= center - 1.6 * scale_f {
                tint_rgb_h(bark, 0.86 + 0.22 * grain, 0.68 + 0.20 * grain)
            } else {
                let wave = ((d_rad / scale_f) * 1.15).sin() * 0.5 + 0.5;
                if wave < 0.36 {
                    mix_rgb_h(heart, ring, 0.62, 0.34 + 0.18 * wave)
                } else {
                    tint_rgb_h(heart, 0.92 + 0.14 * wave + (grain - 0.5) * 0.06, 0.52 + 0.28 * wave)
                }
            };
            out.extend_from_slice(&px);
        }
    }
    out
}

fn gen_birch_bark() -> Vec<u8> {
    let mut out = Vec::with_capacity(TEX_PIXELS * 4);
    for y in 0..TEX_DIM_I32 {
        for x in 0..TEX_DIM_I32 {
            // Yatay uzatılmış toroidal lentisel yarıkları (sabit 4 koordinatlı ızgara yok)
            let lent = value_noise_periodic(x as f32 + 0.5, y as f32 + 0.5, 4, 16, 907);
            let mask = value_noise_periodic(x as f32 + 0.5, y as f32 + 0.5, 2, 8, 919);
            let paper = fbm_periodic(x, y, 4, 8, 929);
            let micro = hash2d_periodic(x, y, TEX_DIM_I32, TEX_DIM_I32, 937);
            let is_lenticel = lent < 0.19 && mask < 0.62;
            let is_edge = !is_lenticel && lent < 0.24 && mask < 0.62;
            let px = if is_lenticel {
                tint_rgb_h([44, 42, 40], 0.82 + 0.28 * micro, 0.20 + 0.12 * micro)
            } else if is_edge {
                tint_rgb_h([162, 156, 146], 0.90 + 0.14 * micro, 0.44 + 0.10 * micro)
            } else {
                tint_rgb_h([226, 224, 214], 0.90 + 0.10 * paper + (micro - 0.5) * 0.04, 0.66 + 0.22 * paper)
            };
            out.extend_from_slice(&px);
        }
    }
    out
}

fn gen_leaves(base: [u8; 3], light: [u8; 3], dark: [u8; 3], seed: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity(TEX_PIXELS * 4);
    for y in 0..TEX_DIM_I32 {
        for x in 0..TEX_DIM_I32 {
            // Toroidal yaprak kümeleri: derin gölge boşlukları + parlak yaprak uçları
            let (f1, edge, cell_rnd) = worley_periodic(x, y, 8, 8, seed);
            let canopy = fbm_periodic(x, y, 4, 4, seed + 31);
            let micro = hash2d_periodic(x, y, TEX_DIM_I32, TEX_DIM_I32, seed + 67);
            let leaf_h = ((1.0 - (f1 / 0.68).clamp(0.0, 1.0)) * 0.60 + canopy * 0.40).clamp(0.0, 1.0);
            let px = if edge < 0.08 || leaf_h < 0.26 {
                tint_rgb_h(dark, 0.68 + 0.22 * micro, 0.16 + 0.18 * leaf_h)
            } else if leaf_h > 0.68 || cell_rnd > 0.74 {
                mix_rgb_h(base, light, 0.42 + 0.48 * leaf_h, 0.72 + 0.26 * leaf_h)
            } else {
                tint_rgb_h(base, 0.86 + 0.24 * leaf_h, 0.44 + 0.30 * leaf_h)
            };
            out.extend_from_slice(&px);
        }
    }
    out
}

fn gen_autumn_leaves() -> Vec<u8> {
    let mut out = Vec::with_capacity(TEX_PIXELS * 4);
    for y in 0..TEX_DIM_I32 {
        for x in 0..TEX_DIM_I32 {
            let (f1, edge, cell_rnd) = worley_periodic(x, y, 8, 8, 1021);
            let canopy = fbm_periodic(x, y, 4, 4, 1033);
            let micro = hash2d_periodic(x, y, TEX_DIM_I32, TEX_DIM_I32, 1049);
            let palette = if cell_rnd < 0.34 {
                [194, 72, 34] // Koyu kızıl-turuncu
            } else if cell_rnd < 0.68 {
                [218, 126, 36] // Sonbahar kehribarı
            } else {
                [228, 178, 54] // Altın sarısı
            };
            let leaf_h = ((1.0 - (f1 / 0.68).clamp(0.0, 1.0)) * 0.60 + canopy * 0.40).clamp(0.0, 1.0);
            let (k, h) = if edge < 0.08 || leaf_h < 0.26 {
                (0.58 + 0.14 * micro, 0.18 + 0.16 * leaf_h)
            } else {
                (0.84 + 0.26 * leaf_h, 0.48 + 0.46 * leaf_h)
            };
            out.extend_from_slice(&tint_rgb_h(palette, k, h));
        }
    }
    out
}

fn gen_snow() -> Vec<u8> {
    let mut out = Vec::with_capacity(TEX_PIXELS * 4);
    for y in 0..TEX_DIM_I32 {
        for x in 0..TEX_DIM_I32 {
            // Rüzgarlı yumuşak kar yığınları + soğuk mavi çukur gölgesi + kristal parıltı
            let drift = fbm_periodic(x, y, 4, 2, 1103);
            let micro = hash2d_periodic(x, y, TEX_DIM_I32, TEX_DIM_I32, 1109);
            let px = if drift < 0.32 {
                mix_rgb_h([202, 218, 240], [222, 234, 248], drift / 0.32, 0.28 + 0.24 * drift)
            } else if micro > 0.88 && drift > 0.52 {
                rgba_u8(252.0, 254.0, 255.0, 0.92)
            } else {
                mix_rgb_h([226, 236, 248], [248, 251, 255], (drift - 0.32) / 0.68, 0.46 + 0.40 * drift)
            };
            out.extend_from_slice(&px);
        }
    }
    out
}

fn gen_ice() -> Vec<u8> {
    let mut out = Vec::with_capacity(TEX_PIXELS * 4);
    let scale = (TEX_DIM_I32 / 32).max(1);
    for y in 0..TEX_DIM_I32 {
        for x in 0..TEX_DIM_I32 {
            // Toroidal buzul çatlakları + çözünürlükle ölçekli diyagonal parlama şeridi
            let (_f1, edge, cell_rnd) = worley_periodic(x, y, 4, 4, 1201);
            let glint_n = fbm_periodic(x, y, 4, 4, 1217);
            let d_band = ((x + y) / scale) & 15;
            let diag = d_band == 3 || (d_band == 4 && glint_n > 0.55);
            let is_fracture = edge < 0.065;
            let px = if is_fracture {
                rgba_u8(226.0, 246.0, 255.0, 0.22)
            } else if diag {
                rgba_u8(204.0, 236.0, 255.0, 0.88)
            } else {
                mix_rgb_h(
                    [134, 192, 236],
                    [172, 220, 248],
                    (cell_rnd * 0.55 + glint_n * 0.45).clamp(0.0, 1.0),
                    0.56 + 0.28 * cell_rnd,
                )
            };
            out.extend_from_slice(&px);
        }
    }
    out
}

fn gen_cactus_side() -> Vec<u8> {
    let mut out = Vec::with_capacity(TEX_PIXELS * 4);
    let rib_period = BLOCK_TEX_SIZE as f32 / 4.0;
    let scale = (TEX_DIM_I32 / 32).max(1);
    for y in 0..TEX_DIM_I32 {
        for x in 0..TEX_DIM_I32 {
            // Karo boyunca 4 tam sinüs kaburgası (dikişsiz)
            let rib = (((x as f32 + 0.5) / rib_period) * std::f32::consts::TAU).sin() * 0.5 + 0.5;
            let grain = fbm_periodic(x, y, 8, 8, 1301);
            let spine = ((x / scale) & 7) == 2 && ((y / scale) & 7) == 3 && (x % scale == 0) && (y % scale == 0);
            let px = if spine {
                rgba_u8(224.0, 226.0, 186.0, 0.98)
            } else if rib < 0.26 {
                tint_rgb_h([46, 98, 40], 0.88 + 0.16 * grain, 0.22 + 0.18 * rib)
            } else if rib > 0.72 {
                tint_rgb_h([86, 154, 68], 0.92 + 0.12 * grain, 0.72 + 0.20 * rib)
            } else {
                tint_rgb_h([66, 128, 54], 0.90 + 0.16 * grain, 0.42 + 0.34 * rib)
            };
            out.extend_from_slice(&px);
        }
    }
    out
}

fn gen_cactus_top() -> Vec<u8> {
    let mut out = Vec::with_capacity(TEX_PIXELS * 4);
    let center = (BLOCK_TEX_SIZE as f32 - 1.0) * 0.5;
    let scale_f = BLOCK_TEX_SIZE as f32 / 32.0;
    for y in 0..TEX_DIM_I32 {
        for x in 0..TEX_DIM_I32 {
            let dx = x as f32 - center;
            let dy = y as f32 - center;
            let d = dx.abs().max(dy.abs());
            let angle = dy.atan2(dx);
            let star = (angle * 8.0).cos() * 0.5 + 0.5;
            let grain = fbm_periodic(x, y, 8, 8, 1327);
            let px = if d < 4.0 * scale_f {
                rgba_u8(120.0, 178.0, 88.0, 0.90)
            } else if d > center - 2.2 * scale_f {
                tint_rgb_h([46, 98, 40], 0.92 + 0.12 * grain, 0.30)
            } else {
                tint_rgb_h([68, 132, 56], 0.86 + 0.20 * star + (grain - 0.5) * 0.08, 0.44 + 0.36 * star)
            };
            out.extend_from_slice(&px);
        }
    }
    out
}

fn gen_mushroom_cap() -> Vec<u8> {
    let mut out = Vec::with_capacity(TEX_PIXELS * 4);
    for y in 0..TEX_DIM_I32 {
        for x in 0..TEX_DIM_I32 {
            // Toroidal Worley krem benekleri (kenarlarda dikişsiz sarar)
            let (f1, _edge, cell_rnd) = worley_periodic(x, y, 4, 4, 1409);
            let grain = fbm_periodic(x, y, 8, 8, 1423);
            let radius = 0.22 + 0.12 * cell_rnd;
            let px = if f1 < radius {
                let dome = (1.0 - f1 / radius).clamp(0.0, 1.0);
                tint_rgb_h([240, 230, 212], 0.92 + 0.10 * dome, 0.74 + 0.22 * dome)
            } else {
                tint_rgb_h([178, 42, 38], 0.86 + 0.22 * grain, 0.44 + 0.22 * grain)
            };
            out.extend_from_slice(&px);
        }
    }
    out
}

fn gen_crystal() -> Vec<u8> {
    let mut out = Vec::with_capacity(TEX_PIXELS * 4);
    for y in 0..TEX_DIM_I32 {
        for x in 0..TEX_DIM_I32 {
            // Toroidal Voronoi kristal fasetleri (32×32 tam periyodik, keskin faset sırtları)
            let (f1, edge, cell_rnd) = worley_periodic(x, y, 5, 5, 1511);
            let is_ridge = edge < 0.08;
            let px = if is_ridge {
                rgba_u8(218.0, 250.0, 255.0, 0.96)
            } else {
                let facet = (cell_rnd * 0.65 + (1.0 - f1.min(1.0)) * 0.35).clamp(0.0, 1.0);
                mix_rgb_h([62, 184, 232], [156, 236, 252], facet, 0.32 + 0.56 * facet)
            };
            out.extend_from_slice(&px);
        }
    }
    out
}

fn gen_ember() -> Vec<u8> {
    let mut out = Vec::with_capacity(TEX_PIXELS * 4);
    for y in 0..TEX_DIM_I32 {
        for x in 0..TEX_DIM_I32 {
            // Soğumuş bazalt kabuk plakaları arasında parlayan magma damarları (toroidal, '+' ızgarasız)
            let (_f1, edge, cell_rnd) = worley_periodic(x, y, 4, 4, 1601);
            let heat = fbm_periodic(x, y, 8, 8, 1613);
            let vein_w = 0.13 + 0.06 * heat;
            let px = if edge < vein_w {
                let core = (1.0 - edge / vein_w).clamp(0.0, 1.0);
                mix_rgb_h([236, 94, 18], [255, 214, 76], core, 0.14 + 0.24 * (1.0 - core))
            } else {
                tint_rgb_h([44, 34, 30], 0.78 + 0.28 * cell_rnd, 0.72 + 0.22 * heat)
            };
            out.extend_from_slice(&px);
        }
    }
    out
}

fn gen_layer_mip0(layer: u32) -> Vec<u8> {
    match layer {
        // 0..2: Standart Çimen / Çayır + Toprak
        0 => gen_grass_top([76, 138, 52], [104, 168, 68], [54, 106, 36], 101),
        1 => gen_grass_side([76, 138, 52], [54, 106, 36], [116, 82, 54], [138, 106, 78], 102),
        2 => gen_dirt([116, 82, 54], [142, 110, 82], 201),
        // 3..4: Taş & Bazalt
        3 => gen_stone([126, 128, 132], [88, 90, 94], [156, 158, 162], false, 301),
        4 => gen_stone([62, 64, 70], [40, 42, 46], [84, 88, 94], false, 401),
        // 5: Altın Kum
        5 => gen_sand([214, 190, 132], [232, 212, 158], [188, 162, 108], 501),
        // 6..8: Meşe Gövde Yan / Halka Üst / Meşe Yaprağı
        6 => gen_wood_bark([108, 74, 46], [68, 44, 26], [134, 96, 62], 601),
        7 => gen_wood_rings([92, 62, 38], [166, 126, 82], [134, 96, 58]),
        8 => gen_leaves([62, 118, 44], [92, 150, 62], [38, 78, 28], 801),
        // 9..12: Kristal, Kar, Volkanik Kum, Islak Çakıl
        9 => gen_crystal(),
        10 => gen_snow(),
        11 => gen_sand([52, 52, 56], [72, 74, 80], [34, 34, 38], 1111),
        12 => gen_gravel([86, 86, 88], [114, 116, 118], 1212),
        // 13..15: Huş Kabuğu, Huş Yaprağı, Sonbahar Yaprağı
        13 => gen_birch_bark(),
        14 => gen_leaves([86, 148, 56], [122, 180, 78], [54, 102, 36], 1414),
        15 => gen_autumn_leaves(),
        // 16..18: Yosunlu Kaya, Mantar Şapkası, Kamp Ateşi Közü
        16 => gen_stone([116, 118, 120], [82, 84, 86], [148, 150, 152], true, 1616),
        17 => gen_mushroom_cap(),
        18 => gen_ember(),
        // 19..20: Savan Çimeni (Üst / Yan)
        19 => gen_grass_top([148, 144, 62], [178, 168, 82], [116, 112, 46], 1919),
        20 => gen_grass_side([148, 144, 62], [116, 112, 46], [130, 88, 56], [154, 112, 78], 2020),
        // 21..22: Tayga Çimeni (Üst / Yan)
        21 => gen_grass_top([58, 108, 64], [78, 134, 84], [40, 78, 46], 2121),
        22 => gen_grass_side([58, 108, 64], [40, 78, 46], [96, 72, 52], [122, 96, 74], 2222),
        // 23: Tundra Zemini
        23 => gen_dirt([106, 98, 84], [134, 128, 108], 2323),
        // 24..25: Tropik Orman Çimeni (Üst / Yan)
        24 => gen_grass_top([54, 148, 48], [82, 184, 68], [36, 106, 32], 2424),
        25 => gen_grass_side([54, 148, 48], [36, 106, 32], [104, 72, 46], [130, 96, 66], 2525),
        // 26..31: Kızıl Kumtaşı, Kaktüs (Yan/Üst), Buz, Yosun Halısı, Çiçek/Bitki
        26 => gen_red_sandstone(),
        27 => gen_cactus_side(),
        28 => gen_cactus_top(),
        29 => gen_ice(),
        30 => gen_grass_top([62, 120, 44], [84, 146, 58], [42, 86, 30], 3030),
        _ => gen_leaves([136, 164, 92], [198, 212, 142], [92, 118, 62], 3131),
    }
}

/// 32 katman × 6 mipmap piksel verisini (`[layer][mip]`) üretir.
fn build_all_layer_mips() -> Vec<Vec<Vec<u8>>> {
    let mut layers = Vec::with_capacity(BLOCK_TEX_LAYERS as usize);
    for layer in 0..BLOCK_TEX_LAYERS {
        let mut mips = Vec::with_capacity(BLOCK_TEX_MIPS as usize);
        let mut current = gen_layer_mip0(layer);
        let mut dim = BLOCK_TEX_SIZE;
        mips.push(current.clone());
        for _ in 1..BLOCK_TEX_MIPS {
            current = downsample_mip_linear(&current, dim);
            dim = (dim / 2).max(1);
            mips.push(current.clone());
        }
        layers.push(mips);
    }
    layers
}

impl BlockTextureArray {
    pub fn create(ctx: &VulkanContext) -> Result<Self, String> {
        let format = vk::Format::R8G8B8A8_SRGB;
        let layer_mips = build_all_layer_mips();

        let per_layer_bytes = ((BLOCK_TEX_SIZE * BLOCK_TEX_SIZE * 4) as usize * 4) / 3 + 64;
        let mut staging_bytes: Vec<u8> =
            Vec::with_capacity(BLOCK_TEX_LAYERS as usize * per_layer_bytes);
        let mut regions: Vec<vk::BufferImageCopy> =
            Vec::with_capacity((BLOCK_TEX_LAYERS * BLOCK_TEX_MIPS) as usize);

        for (layer_idx, mips) in layer_mips.iter().enumerate() {
            let mut dim = BLOCK_TEX_SIZE;
            for (mip_idx, pixels) in mips.iter().enumerate() {
                let offset = staging_bytes.len() as u64;
                staging_bytes.extend_from_slice(pixels);
                regions.push(vk::BufferImageCopy {
                    buffer_offset: offset,
                    buffer_row_length: 0,
                    buffer_image_height: 0,
                    image_subresource: vk::ImageSubresourceLayers {
                        aspect_mask: vk::ImageAspectFlags::COLOR,
                        mip_level: mip_idx as u32,
                        base_array_layer: layer_idx as u32,
                        layer_count: 1,
                    },
                    image_offset: vk::Offset3D { x: 0, y: 0, z: 0 },
                    image_extent: vk::Extent3D {
                        width: dim,
                        height: dim,
                        depth: 1,
                    },
                });
                dim = (dim / 2).max(1);
            }
        }

        let staging_info = vk::BufferCreateInfo::default()
            .size(staging_bytes.len() as u64)
            .usage(vk::BufferUsageFlags::TRANSFER_SRC)
            .sharing_mode(vk::SharingMode::EXCLUSIVE);
        let stg_buf = unsafe {
            ctx.device
                .create_buffer(&staging_info, None)
                .map_err(|e| format!("BlockTexture staging buffer hatasi: {e}"))?
        };
        let stg_req = unsafe { ctx.device.get_buffer_memory_requirements(stg_buf) };
        let mut stg_alloc = ctx
            .allocator
            .lock()
            .map_err(|_| "Allocator kilitlenemedi".to_string())?
            .allocate(&AllocationCreateDesc {
                name: "block_tex_staging",
                requirements: stg_req,
                location: MemoryLocation::CpuToGpu,
                linear: true,
                allocation_scheme: AllocationScheme::GpuAllocatorManaged,
            })
            .map_err(|e| format!("BlockTexture staging bellegi ayrilamadi: {e}"))?;
        if let Some(mapped) = stg_alloc.mapped_slice_mut() {
            mapped[..staging_bytes.len()].copy_from_slice(&staging_bytes);
        }
        unsafe {
            ctx.device
                .bind_buffer_memory(stg_buf, stg_alloc.memory(), stg_alloc.offset())
                .map_err(|e| format!("BlockTexture staging baglanamadi: {e}"))?;
        }

        let img_info = vk::ImageCreateInfo::default()
            .image_type(vk::ImageType::TYPE_2D)
            .format(format)
            .extent(vk::Extent3D {
                width: BLOCK_TEX_SIZE,
                height: BLOCK_TEX_SIZE,
                depth: 1,
            })
            .mip_levels(BLOCK_TEX_MIPS)
            .array_layers(BLOCK_TEX_LAYERS)
            .samples(vk::SampleCountFlags::TYPE_1)
            .tiling(vk::ImageTiling::OPTIMAL)
            .usage(vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST)
            .sharing_mode(vk::SharingMode::EXCLUSIVE)
            .initial_layout(vk::ImageLayout::UNDEFINED);
        let image = unsafe {
            ctx.device
                .create_image(&img_info, None)
                .map_err(|e| format!("BlockTexture image hatasi: {e}"))?
        };
        let img_req = unsafe { ctx.device.get_image_memory_requirements(image) };
        let allocation = ctx
            .allocator
            .lock()
            .map_err(|_| "Allocator kilitlenemedi".to_string())?
            .allocate(&AllocationCreateDesc {
                name: "block_texture_array",
                requirements: img_req,
                location: MemoryLocation::GpuOnly,
                linear: false,
                allocation_scheme: AllocationScheme::GpuAllocatorManaged,
            })
            .map_err(|e| format!("BlockTexture image bellegi ayrilamadi: {e}"))?;
        unsafe {
            ctx.device
                .bind_image_memory(image, allocation.memory(), allocation.offset())
                .map_err(|e| format!("BlockTexture image baglanamadi: {e}"))?;
        }

        let subresource = vk::ImageSubresourceRange {
            aspect_mask: vk::ImageAspectFlags::COLOR,
            base_mip_level: 0,
            level_count: BLOCK_TEX_MIPS,
            base_array_layer: 0,
            layer_count: BLOCK_TEX_LAYERS,
        };
        let upload_res = ctx.execute_immediate(|cmd| unsafe {
            let to_dst = vk::ImageMemoryBarrier::default()
                .old_layout(vk::ImageLayout::UNDEFINED)
                .new_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                .src_access_mask(vk::AccessFlags::empty())
                .dst_access_mask(vk::AccessFlags::TRANSFER_WRITE)
                .image(image)
                .subresource_range(subresource);
            ctx.device.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::TOP_OF_PIPE,
                vk::PipelineStageFlags::TRANSFER,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[to_dst],
            );
            ctx.device.cmd_copy_buffer_to_image(
                cmd,
                stg_buf,
                image,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                &regions,
            );
            let to_read = vk::ImageMemoryBarrier::default()
                .old_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
                .src_access_mask(vk::AccessFlags::TRANSFER_WRITE)
                .dst_access_mask(vk::AccessFlags::SHADER_READ)
                .image(image)
                .subresource_range(subresource);
            ctx.device.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::TRANSFER,
                vk::PipelineStageFlags::FRAGMENT_SHADER,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[to_read],
            );
        });

        if let Ok(mut alloc) = ctx.allocator.lock() {
            let _ = alloc.free(stg_alloc);
        }
        unsafe {
            ctx.device.destroy_buffer(stg_buf, None);
        }
        upload_res?;

        let view = unsafe {
            ctx.device
                .create_image_view(
                    &vk::ImageViewCreateInfo::default()
                        .image(image)
                        .view_type(vk::ImageViewType::TYPE_2D_ARRAY)
                        .format(format)
                        .subresource_range(subresource),
                    None,
                )
                .map_err(|e| format!("BlockTexture view hatasi: {e}"))?
        };
        // Aygıt destekliyorsa gerçek 8× anizotropik filtrelemeyi etkinleştir (eğik açılarda keskinlik);
        // desteklemiyorsa VUID-01070 güvenliği için kapalı bırakıp hafif mip_lod_bias kullan.
        let mip_bias = if ctx.sampler_anisotropy_enabled { -0.15 } else { -0.35 };
        let sampler = unsafe {
            ctx.device
                .create_sampler(
                    &vk::SamplerCreateInfo::default()
                        .mag_filter(vk::Filter::NEAREST)
                        .min_filter(vk::Filter::LINEAR)
                        .mipmap_mode(vk::SamplerMipmapMode::LINEAR)
                        .address_mode_u(vk::SamplerAddressMode::REPEAT)
                        .address_mode_v(vk::SamplerAddressMode::REPEAT)
                        .address_mode_w(vk::SamplerAddressMode::REPEAT)
                        .mip_lod_bias(mip_bias)
                        .min_lod(0.0)
                        .max_lod((BLOCK_TEX_MIPS - 1) as f32)
                        .anisotropy_enable(ctx.sampler_anisotropy_enabled)
                        .max_anisotropy(ctx.max_sampler_anisotropy),
                    None,
                )
                .map_err(|e| format!("BlockTexture sampler hatasi: {e}"))?
        };

        Ok(Self {
            image,
            view,
            sampler,
            allocation: Some(allocation),
        })
    }

    pub fn destroy(&mut self, ctx: &VulkanContext) {
        unsafe {
            if self.sampler != vk::Sampler::null() {
                ctx.device.destroy_sampler(self.sampler, None);
                self.sampler = vk::Sampler::null();
            }
            if self.view != vk::ImageView::null() {
                ctx.device.destroy_image_view(self.view, None);
                self.view = vk::ImageView::null();
            }
        }
        if let Some(alloc) = self.allocation.take() {
            if let Ok(mut allocator) = ctx.allocator.lock() {
                let _ = allocator.free(alloc);
            }
        }
        if self.image != vk::Image::null() {
            unsafe {
                ctx.device.destroy_image(self.image, None);
            }
            self.image = vk::Image::null();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_block_texture_atlas_layers_and_mips() {
        let layers = build_all_layer_mips();
        assert_eq!(layers.len(), BLOCK_TEX_LAYERS as usize);
        for (li, mips) in layers.iter().enumerate() {
            assert_eq!(mips.len(), BLOCK_TEX_MIPS as usize, "layer {li} mip sayisi");
            assert_eq!(mips[0].len(), (64 * 64 * 4) as usize);
            assert_eq!(mips[1].len(), (32 * 32 * 4) as usize);
            assert_eq!(mips[2].len(), (16 * 16 * 4) as usize);
            assert_eq!(mips[3].len(), (8 * 8 * 4) as usize);
            assert_eq!(mips[4].len(), (4 * 4 * 4) as usize);
            assert_eq!(mips[5].len(), (2 * 2 * 4) as usize);
            assert_eq!(mips[6].len(), 4 as usize);
        }

        // Çimen üst, çimen yan, taş, meşe kabuğu, huş, yaprak, kızıl kumtaşı, kristal ve közün
        // hem RGB çeşitliliği hem alfa (height) çeşitliliği taşıdığını doğrula
        for check_layer in [0usize, 1, 2, 3, 6, 8, 9, 10, 12, 13, 16, 18, 26, 29] {
            let p0 = &layers[check_layer][0];
            let first_rgb = &p0[0..3];
            let first_a = p0[3];
            let rgb_differs = p0.chunks_exact(4).any(|c| &c[0..3] != first_rgb);
            let height_differs = p0.chunks_exact(4).any(|c| c[3] != first_a);
            assert!(
                rgb_differs,
                "Katman {check_layer} tek renk olmamalı, piksel çeşitliliği içermeli"
            );
            assert!(
                height_differs,
                "Katman {check_layer} alfa (height) kanalında kabartma çeşitliliği içermeli"
            );
            // Mipmap'te alfa kanalı 255'e sabitlenmemiş olmalı (ortalama korunmalı)
            let last_a = layers[check_layer][(BLOCK_TEX_MIPS - 1) as usize][3];
            assert!(
                last_a > 10 && last_a < 250,
                "Katman {check_layer} son mip ortalama yüksekliği makul aralıkta olmalı (A={last_a})"
            );
        }

        // Çimen yan yüzü (layer 1): üst sıra yeşil ağırlıklı, alt sıra kahverengi toprak ağırlıklı olmalı
        let grass_side = &layers[1][0];
        let top_g = grass_side[1] as i32;
        let top_r = grass_side[0] as i32;
        assert!(
            top_g > top_r,
            "Çimen yan yüzü üst kenarı yeşil olmalı (R={top_r}, G={top_g})"
        );
        let bot_idx = (((BLOCK_TEX_SIZE - 4) * BLOCK_TEX_SIZE + 3) * 4) as usize;
        let bot_r = grass_side[bot_idx] as i32;
        let bot_g = grass_side[bot_idx + 1] as i32;
        assert!(
            bot_r > bot_g,
            "Çimen yan yüzü alt kısmı toprak (kırmızı>yeşil) olmalı (R={bot_r}, G={bot_g})"
        );
    }
}
