//! 2B piksel sanatını (PNG veya yerleşik piksel ızgarası) 1 voksel kalınlığında 3B kabartmalı
//! (extruded) `FloraVertex` örgüsüne dönüştüren modül.
//!
//! `assets/sprites/<ad>.png` dosyaları bırakıldığında otomatik olarak 3B elde tutulan ve
//! yere düşen eşya modellerine dönüştürülür:
//! - Ön ve arka yüzler her opak piksel (`alpha >= 128`) için üretilir.
//! - 4 yan kenar yüzü yalnızca komşu piksel şeffafsa veya sınır dışındaysa üretilir (0 iç yüz).
//! - İç köşelerde yumuşak çevre tıkanması (AO) uygulanır; böylece 2B çizim gerçek 3B hacim kazanır.

use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use crate::flora::FloraVertex;

/// RGBA8 bellek içi 2B piksel görseli (satır 0 = en üst satır).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpriteImage {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<[u8; 4]>,
}

impl SpriteImage {
    #[inline]
    pub fn get(&self, x: i32, y: i32) -> [u8; 4] {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            return [0, 0, 0, 0];
        }
        self.pixels[(y as u32 * self.width + x as u32) as usize]
    }

    #[inline]
    pub fn is_opaque(&self, x: i32, y: i32) -> bool {
        self.get(x, y)[3] >= 128
    }
}

/// 2B piksel düzleminin 3B model uzayındaki yönelimi.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExtrudePlane {
    /// Piksel X -> model Z, piksel Y -> model Y, kabartma kalınlığı -> model X.
    /// Birinci şahıs el/alet tutuş açısıyla (`SPECIES_VM_AXE` vb.) birebir hizalıdır.
    Zy,
    /// Piksel X -> model X, piksel Y -> model Y, kabartma kalınlığı -> model Z.
    Xy,
}

#[derive(Clone, Copy, Debug)]
pub struct SpriteExtrudeConfig {
    /// Tek bir pikselin 3B model uzayındaki genişlik/yükseklik ölçüsü (m).
    pub pixel_size: f32,
    /// Kabartma derinliği / kalınlığı (m). Varsayılan: `pixel_size` ile aynı (1 voksel küp).
    pub thickness: f32,
    /// Kabartma düzlemi.
    pub plane: ExtrudePlane,
    /// `true`: Y ekseni merkezlenir (`[-H/2, +H/2]`); `false`: taban `y = 0` olur.
    pub center_y: bool,
    /// `0.0`: pikselin kendi RGB rengi korunur; `1.0`: örnek rengiyle (`inst_rot_color.yzw`) tonlanır.
    pub tint_mask: f32,
}

impl Default for SpriteExtrudeConfig {
    fn default() -> Self {
        Self {
            pixel_size: 0.042,
            thickness: 0.042,
            plane: ExtrudePlane::Zy,
            center_y: false,
            tint_mask: 0.0,
        }
    }
}

/// Diskteki bir PNG dosyasını (RGBA, RGB, Paletli veya Gri tonlamalı) `SpriteImage` olarak yükler.
pub fn load_png_sprite(path: &Path) -> Result<SpriteImage, String> {
    let file = File::open(path).map_err(|e| format!("PNG acilamadi ({}): {e}", path.display()))?;
    let mut decoder = png::Decoder::new(BufReader::new(file));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder
        .read_info()
        .map_err(|e| format!("PNG baslik hatasi ({}): {e}", path.display()))?;
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let info = reader
        .next_frame(&mut buf)
        .map_err(|e| format!("PNG kare hatasi ({}): {e}", path.display()))?;
    let raw = &buf[..info.buffer_size()];
    let w = info.width;
    let h = info.height;
    let count = (w as usize).saturating_mul(h as usize);
    let mut pixels = Vec::with_capacity(count);

    match info.color_type {
        png::ColorType::Rgba => {
            for chunk in raw.chunks_exact(4).take(count) {
                pixels.push([chunk[0], chunk[1], chunk[2], chunk[3]]);
            }
        }
        png::ColorType::Rgb => {
            for chunk in raw.chunks_exact(3).take(count) {
                pixels.push([chunk[0], chunk[1], chunk[2], 255]);
            }
        }
        png::ColorType::GrayscaleAlpha => {
            for chunk in raw.chunks_exact(2).take(count) {
                pixels.push([chunk[0], chunk[0], chunk[0], chunk[1]]);
            }
        }
        png::ColorType::Grayscale => {
            for &g in raw.iter().take(count) {
                pixels.push([g, g, g, 255]);
            }
        }
        other => {
            return Err(format!("desteklenmeyen PNG renk bicimi: {other:?}"));
        }
    }

    if pixels.len() != count {
        return Err(format!(
            "PNG piksel sayisi uyusmadi ({} != {})",
            pixels.len(),
            count
        ));
    }
    Ok(SpriteImage {
        width: w,
        height: h,
        pixels,
    })
}

/// ASCII piksel haritasından yerleşik 2B sprite oluşturur (`.`, `' '` şeffaf sayılır).
pub fn parse_ascii_sprite(rows: &[&str], palette: &[(char, [u8; 4])]) -> SpriteImage {
    let height = rows.len() as u32;
    let width = rows.iter().map(|r| r.chars().count()).max().unwrap_or(0) as u32;
    let mut pixels = vec![[0u8; 4]; (width * height) as usize];
    for (y, row) in rows.iter().enumerate() {
        for (x, ch) in row.chars().enumerate() {
            if ch == '.' || ch == ' ' {
                continue;
            }
            if let Some(&(_, rgba)) = palette.iter().find(|&&(k, _)| k == ch) {
                pixels[y * width as usize + x] = rgba;
            }
        }
    }
    SpriteImage {
        width,
        height,
        pixels,
    }
}

#[inline]
fn srgb_u8_to_linear(v: u8) -> f32 {
    // `flora.frag` zaten `pow(v_color, 2.15)` uyguladığı için burada sRGB 0..1 olarak bırakılır (çift gamma önleme).
    v as f32 / 255.0
}

/// 2B `SpriteImage` görselini 3B kabartmalı voksel örgüsüne çevirip `verts`/`idxs` listelerine ekler.
pub fn mesh_sprite_to_flora(
    sprite: &SpriteImage,
    cfg: SpriteExtrudeConfig,
    verts: &mut Vec<FloraVertex>,
    idxs: &mut Vec<u32>,
    base_v: u32,
) {
    let w = sprite.width as i32;
    let h = sprite.height as i32;
    if w <= 0 || h <= 0 {
        return;
    }

    // Dolu piksellerin dikey tabanını bul ki `center_y == false` iken eşya tam y=0'a otursun.
    let mut min_py = h;
    let mut max_py = -1;
    for py in 0..h {
        for px in 0..w {
            if sprite.is_opaque(px, py) {
                min_py = min_py.min(py);
                max_py = max_py.max(py);
            }
        }
    }
    if max_py < min_py {
        return;
    }

    let ps = cfg.pixel_size.max(0.002);
    let half_t = (cfg.thickness.max(0.002)) * 0.5;
    let half_u = (w as f32) * 0.5 * ps;
    let y_origin = if cfg.center_y {
        -((h as f32) * 0.5 * ps)
    } else {
        // En alt dolu piksel satırı `y = 0` olsun (satır `max_py` en alt satır).
        -((h - 1 - max_py) as f32) * ps
    };

    let map_pt = |u: f32, v: f32, d: f32| -> [f32; 3] {
        match cfg.plane {
            ExtrudePlane::Zy => [d, v, u],
            ExtrudePlane::Xy => [u, v, d],
        }
    };
    let map_n = |nu: f32, nv: f32, nd: f32| -> [f32; 3] {
        match cfg.plane {
            ExtrudePlane::Zy => [nd, nv, nu],
            ExtrudePlane::Xy => [nu, nv, nd],
        }
    };

    let mut push_quad = |p: [[f32; 3]; 4], n: [f32; 3], ao: [f32; 4], col: [f32; 4]| {
        let i0 = (verts.len() as u32) - base_v;
        for k in 0..4 {
            verts.push(FloraVertex {
                pos_wind: [p[k][0], p[k][1], p[k][2], 0.0],
                norm_ao: [n[0], n[1], n[2], ao[k]],
                color_tint: col,
            });
        }
        idxs.extend_from_slice(&[i0, i0 + 1, i0 + 2, i0, i0 + 2, i0 + 3]);
    };

    for py in 0..h {
        for px in 0..w {
            let rgba = sprite.get(px, py);
            if rgba[3] < 128 {
                continue;
            }
            let r = srgb_u8_to_linear(rgba[0]);
            let g = srgb_u8_to_linear(rgba[1]);
            let b = srgb_u8_to_linear(rgba[2]);
            let col = [r, g, b, cfg.tint_mask];

            let u0 = (px as f32) * ps - half_u;
            let u1 = u0 + ps;
            // PNG satır 0 en üstte -> 3B Y yukarı doğru artar.
            let v0 = ((h - 1 - py) as f32) * ps + y_origin;
            let v1 = v0 + ps;

            // Köşe AO (dış kenarlara komşu piksel yoksa hafifçe daha parlak, iç köşede gölgeli)
            let corner_ao = |du: i32, dv: i32| -> f32 {
                let s1 = sprite.is_opaque(px + du, py) as u8;
                let s2 = sprite.is_opaque(px, py - dv) as u8;
                let c = sprite.is_opaque(px + du, py - dv) as u8;
                let occ = s1 + s2 + c;
                match occ {
                    3 => 0.98,
                    2 => 0.94,
                    1 => 0.90,
                    _ => 0.87,
                }
            };
            let ao_bl = corner_ao(-1, -1);
            let ao_br = corner_ao(1, -1);
            let ao_tr = corner_ao(1, 1);
            let ao_tl = corner_ao(-1, 1);

            // 1. Ön yüz (+thickness/2)
            let (p_front, n_front, ao_front) = match cfg.plane {
                ExtrudePlane::Zy => (
                    [
                        map_pt(u0, v0, half_t),
                        map_pt(u0, v1, half_t),
                        map_pt(u1, v1, half_t),
                        map_pt(u1, v0, half_t),
                    ],
                    map_n(0.0, 0.0, 1.0),
                    [ao_bl, ao_tl, ao_tr, ao_br],
                ),
                ExtrudePlane::Xy => (
                    [
                        map_pt(u0, v0, half_t),
                        map_pt(u1, v0, half_t),
                        map_pt(u1, v1, half_t),
                        map_pt(u0, v1, half_t),
                    ],
                    map_n(0.0, 0.0, 1.0),
                    [ao_bl, ao_br, ao_tr, ao_tl],
                ),
            };
            push_quad(p_front, n_front, ao_front, col);

            // 2. Arka yüz (-thickness/2)
            let (p_back, n_back, ao_back) = match cfg.plane {
                ExtrudePlane::Zy => (
                    [
                        map_pt(u1, v0, -half_t),
                        map_pt(u1, v1, -half_t),
                        map_pt(u0, v1, -half_t),
                        map_pt(u0, v0, -half_t),
                    ],
                    map_n(0.0, 0.0, -1.0),
                    [ao_br, ao_tr, ao_tl, ao_bl],
                ),
                ExtrudePlane::Xy => (
                    [
                        map_pt(u1, v0, -half_t),
                        map_pt(u0, v0, -half_t),
                        map_pt(u0, v1, -half_t),
                        map_pt(u1, v1, -half_t),
                    ],
                    map_n(0.0, 0.0, -1.0),
                    [ao_br, ao_bl, ao_tl, ao_tr],
                ),
            };
            push_quad(p_back, n_back, ao_back, col);

            // Yan kenar renkleri hafifçe derinlik kazanması için %94 AO ile çizilir.
            let edge_ao = [0.92; 4];

            // 3. Üst kenar (+Y, py - 1 şeffafsa)
            if !sprite.is_opaque(px, py - 1) {
                let p = match cfg.plane {
                    ExtrudePlane::Zy => [
                        map_pt(u0, v1, -half_t),
                        map_pt(u1, v1, -half_t),
                        map_pt(u1, v1, half_t),
                        map_pt(u0, v1, half_t),
                    ],
                    ExtrudePlane::Xy => [
                        map_pt(u0, v1, half_t),
                        map_pt(u1, v1, half_t),
                        map_pt(u1, v1, -half_t),
                        map_pt(u0, v1, -half_t),
                    ],
                };
                push_quad(p, map_n(0.0, 1.0, 0.0), [0.98; 4], col);
            }

            // 4. Alt kenar (-Y, py + 1 şeffafsa)
            if !sprite.is_opaque(px, py + 1) {
                let p = match cfg.plane {
                    ExtrudePlane::Zy => [
                        map_pt(u0, v0, half_t),
                        map_pt(u1, v0, half_t),
                        map_pt(u1, v0, -half_t),
                        map_pt(u0, v0, -half_t),
                    ],
                    ExtrudePlane::Xy => [
                        map_pt(u0, v0, -half_t),
                        map_pt(u1, v0, -half_t),
                        map_pt(u1, v0, half_t),
                        map_pt(u0, v0, half_t),
                    ],
                };
                push_quad(p, map_n(0.0, -1.0, 0.0), [0.82; 4], col);
            }

            // 5. Sol kenar (-U, px - 1 şeffafsa)
            if !sprite.is_opaque(px - 1, py) {
                let p = match cfg.plane {
                    ExtrudePlane::Zy => [
                        map_pt(u0, v0, -half_t),
                        map_pt(u0, v1, -half_t),
                        map_pt(u0, v1, half_t),
                        map_pt(u0, v0, half_t),
                    ],
                    ExtrudePlane::Xy => [
                        map_pt(u0, v0, -half_t),
                        map_pt(u0, v0, half_t),
                        map_pt(u0, v1, half_t),
                        map_pt(u0, v1, -half_t),
                    ],
                };
                push_quad(p, map_n(-1.0, 0.0, 0.0), edge_ao, col);
            }

            // 6. Sağ kenar (+U, px + 1 şeffafsa)
            if !sprite.is_opaque(px + 1, py) {
                let p = match cfg.plane {
                    ExtrudePlane::Zy => [
                        map_pt(u1, v0, half_t),
                        map_pt(u1, v1, half_t),
                        map_pt(u1, v1, -half_t),
                        map_pt(u1, v0, -half_t),
                    ],
                    ExtrudePlane::Xy => [
                        map_pt(u1, v0, half_t),
                        map_pt(u1, v0, -half_t),
                        map_pt(u1, v1, -half_t),
                        map_pt(u1, v1, half_t),
                    ],
                };
                push_quad(p, map_n(1.0, 0.0, 0.0), edge_ao, col);
            }
        }
    }
}

/// Yerleşik 16x16 Çiğ Et piksel çizimi (kemikli, yağ çizgili taze pirzola).
pub fn builtin_raw_meat_sprite() -> SpriteImage {
    #[rustfmt::skip]
    let rows = [
        "................",
        "......oooo......",
        "....ooFFFFoo....",
        "...oFFrrrrFFo...",
        "..oFrrRRRRrrFo..",
        "..oFrRRBBrrRFo..",
        ".oFrRRBbbBRrRFo.",
        ".oFrRRBBBBrrRFo.",
        ".oFrrRRRRRRrRFo.",
        "..oFrrrRRrrrFo..",
        "..oFFrrrrrrFFo..",
        "...ooFFrrFFoo...",
        ".....ooFFoo.....",
        ".......oo.......",
        "................",
        "................",
    ];
    parse_ascii_sprite(
        &rows,
        &[
            ('o', [95, 28, 28, 255]),
            ('F', [242, 214, 204, 255]),
            ('r', [206, 68, 64, 255]),
            ('R', [176, 46, 44, 255]),
            ('B', [236, 224, 206, 255]),
            ('b', [202, 186, 166, 255]),
        ],
    )
}

/// Yerleşik 16x16 Pişmiş Et piksel çizimi (ızgara izli kızarmış biftek).
pub fn builtin_cooked_meat_sprite() -> SpriteImage {
    #[rustfmt::skip]
    let rows = [
        "................",
        "......oooo......",
        "....ooCCCCoo....",
        "...oCCmmmmCCo...",
        "..oCmmMMMMmmCo..",
        "..oCmMMggMMmCo..",
        ".oCmMMgbbgMMmCo.",
        ".oCmMMggggMMmCo.",
        ".oCmmMMddMMmCCo.",
        "..oCmmmMMmmmCo..",
        "..oCCmmmmmmCCo..",
        "...ooCCmmCCoo...",
        ".....ooCCoo.....",
        ".......oo.......",
        "................",
        "................",
    ];
    parse_ascii_sprite(
        &rows,
        &[
            ('o', [54, 26, 14, 255]),
            ('C', [198, 128, 72, 255]),
            ('m', [148, 78, 38, 255]),
            ('M', [118, 56, 26, 255]),
            ('d', [78, 36, 18, 255]),
            ('g', [216, 194, 160, 255]),
            ('b', [182, 158, 126, 255]),
        ],
    )
}

/// Yerleşik 16x16 Demir Cevheri piksel çizimi (parlak pas-demir damarlı kaya parçası).
pub fn builtin_iron_ore_sprite() -> SpriteImage {
    #[rustfmt::skip]
    let rows = [
        "................",
        ".....oooooo.....",
        "...ooSSSSSSoo...",
        "..oSSsIIsSSss...",
        ".oSSsIiiIsSSso..",
        ".oSsSSiiSSsSso..",
        ".oSsSssSSsIiso..",
        ".oSssIisSSiIso..",
        ".oSssIiSSssSso..",
        "..oSsSSssSSso...",
        "..oSSssIisSso...",
        "...ooSSiiSoo....",
        ".....ooooo......",
        "................",
        "................",
        "................",
    ];
    parse_ascii_sprite(
        &rows,
        &[
            ('o', [56, 58, 64, 255]),
            ('S', [122, 126, 134, 255]),
            ('s', [92, 96, 104, 255]),
            ('I', [196, 132, 92, 255]),
            ('i', [232, 180, 136, 255]),
        ],
    )
}

/// Yerleşik 16x16 Demir Külçe piksel çizimi (pahlı, parlak metalik külçe).
pub fn builtin_iron_ingot_sprite() -> SpriteImage {
    #[rustfmt::skip]
    let rows = [
        "................",
        "................",
        ".......ooooo....",
        ".....ooHHHHHo...",
        "....oHHLLLLHho..",
        "...oHLLLLLLhmo..",
        "..oHLLLLLLhmmo..",
        "..oHLLLLLhmmdo..",
        ".oHLLLLLhmmdo...",
        ".oHLLLLhmmdo....",
        ".oHLLLhmmdo.....",
        ".oHmmmmddo......",
        "..ooodddo.......",
        "....oooo........",
        "................",
        "................",
    ];
    parse_ascii_sprite(
        &rows,
        &[
            ('o', [64, 68, 78, 255]),
            ('H', [244, 246, 252, 255]),
            ('L', [212, 218, 228, 255]),
            ('h', [176, 184, 196, 255]),
            ('m', [138, 146, 160, 255]),
            ('d', [98, 106, 118, 255]),
        ],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_single_pixel_extrudes_to_six_faces() {
        let sp = SpriteImage {
            width: 1,
            height: 1,
            pixels: vec![[220, 120, 60, 255]],
        };
        let mut verts = Vec::new();
        let mut idxs = Vec::new();
        mesh_sprite_to_flora(&sp, SpriteExtrudeConfig::default(), &mut verts, &mut idxs, 0);
        assert_eq!(verts.len(), 24);
        assert_eq!(idxs.len(), 36);
    }

    #[test]
    fn test_adjacent_pixels_cull_shared_interior_wall() {
        let sp = SpriteImage {
            width: 2,
            height: 1,
            pixels: vec![[200, 50, 50, 255], [50, 200, 50, 255]],
        };
        let mut verts = Vec::new();
        let mut idxs = Vec::new();
        mesh_sprite_to_flora(&sp, SpriteExtrudeConfig::default(), &mut verts, &mut idxs, 0);
        // 2 piksel: 2 ön + 2 arka + 2 üst + 2 alt + 1 sol + 1 sağ = 10 yüz (40 köşe, 60 indeks)
        assert_eq!(verts.len(), 40);
        assert_eq!(idxs.len(), 60);
    }

    #[test]
    fn test_builtin_item_sprites_produce_valid_3d_meshes() {
        let sprites = [
            builtin_raw_meat_sprite(),
            builtin_cooked_meat_sprite(),
            builtin_iron_ore_sprite(),
            builtin_iron_ingot_sprite(),
        ];
        for sp in &sprites {
            let mut verts = Vec::new();
            let mut idxs = Vec::new();
            mesh_sprite_to_flora(sp, SpriteExtrudeConfig::default(), &mut verts, &mut idxs, 0);
            assert!(verts.len() >= 100);
            assert_eq!(idxs.len() % 3, 0);
            for v in &verts {
                assert!(v.pos_wind.iter().all(|f| f.is_finite()));
                assert!(v.norm_ao.iter().all(|f| f.is_finite()));
                assert!(v.color_tint.iter().all(|f| f.is_finite()));
            }
        }
    }
}
