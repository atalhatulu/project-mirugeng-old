//! Standart MagicaVoxel (`.vox` v150) ikili voksel model okuyucu, yazıcı ve yüzey-ayıklamalı mesh dönüştürücü.
//!
//! Harici araçlarda (MagicaVoxel, Goxel) çizilen modelleri doğrudan Mirugeng `FloraVertex` GPU atlasına
//! dönüştürür: gizli iç yüzeyler 6-komşu testiyle elenir; palet aralıklarıyla dinamik tonlama ve emisyon
//! otomatik desteklenir.

use std::collections::HashMap;
use std::path::Path;

use crate::flora::FloraVertex;

/// Tek bir MagicaVoxel vokseli (`x, y, z`: model içi koordinat, `color_index`: 1..=255 palet indeksi).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VoxVoxel {
    pub x: u8,
    pub y: u8,
    pub z: u8,
    pub color_index: u8,
}

/// Bellekteki `.vox` sahne verisi (`size`: `[sx, sy, sz]`, MagicaVoxel Z-yukarı eksen düzeninde).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VoxModel {
    pub size: [u32; 3],
    pub voxels: Vec<VoxVoxel>,
    pub palette: [[u8; 4]; 256],
}

/// `.vox` modelini `FloraVertex`/`u32` üçgenlerine dönüştürme ayarları.
#[derive(Clone, Copy, Debug)]
pub struct VoxMeshConfig {
    /// Bir vokselin dünya/model ölçeğindeki kenar uzunluğu (m).
    pub voxel_size: f32,
    /// X merkezleme (`true`: `[-W/2, +W/2]`).
    pub center_x: bool,
    /// Y (MagicaVoxel `Z`) merkezleme (`false`: taban `y = 0`).
    pub center_y: bool,
    /// Z (MagicaVoxel `Y`) merkezleme (`true`: `[-D/2, +D/2]`).
    pub center_z: bool,
    /// Sabit AO / shader tür etiketi (`Some(-5.0)` tavşan, `Some(-6.0)` tilki, `None` komşuluk AO).
    pub ao_override: Option<f32>,
    /// Canlı/bitki uzuv hareketi için rüzgar ağırlığı hesaplayıcı `(color_idx, wx, wy, wz) -> wind`.
    pub wind_fn: Option<fn(u8, f32, f32, f32) -> f32>,
    /// Dinamik renk tonu alacak palet indeksi aralığı `(min_idx, max_idx)` (`tint_mask = 1.0`).
    pub tint_palette_range: Option<(u8, u8)>,
    /// Parlayan (HDR emissive) palet indeksi aralığı `(min_idx, max_idx)` (`tint_mask = 3.0`).
    pub emissive_palette_range: Option<(u8, u8)>,
}

impl Default for VoxMeshConfig {
    fn default() -> Self {
        Self {
            voxel_size: 0.04,
            center_x: true,
            center_y: false,
            center_z: true,
            ao_override: None,
            wind_fn: None,
            tint_palette_range: Some((200, 215)),
            emissive_palette_range: Some((240, 250)),
        }
    }
}

/// `.vox` içinde `RGBA` parçası yoksa kullanılacak varsayılan palet.
pub fn default_vox_palette() -> [[u8; 4]; 256] {
    let mut pal = [[255u8; 4]; 256];
    pal[0] = [0, 0, 0, 0];
    for i in 1..256 {
        let v = i as u8;
        pal[i] = [v, v, v, 255];
    }
    pal
}

#[inline]
fn read_u32_le(bytes: &[u8], off: usize) -> Option<u32> {
    bytes
        .get(off..off + 4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

/// Standart MagicaVoxel `.vox` ikili verisini ayrıştırır.
pub fn parse_vox_bytes(bytes: &[u8]) -> Result<VoxModel, String> {
    if bytes.len() < 20 || &bytes[0..4] != b"VOX " {
        return Err("gecersiz .vox imzasi (VOX  bekleniyor)".to_string());
    }
    let version = read_u32_le(bytes, 4).ok_or_else(|| "eksik .vox surumu".to_string())?;
    if version == 0 {
        return Err("desteklenmeyen .vox surumu: 0".to_string());
    }
    if &bytes[8..12] != b"MAIN" {
        return Err("MAIN chunk bulunamadi".to_string());
    }
    let main_content_sz = read_u32_le(bytes, 12).unwrap_or(0) as usize;
    let main_children_sz = read_u32_le(bytes, 16).unwrap_or(0) as usize;
    let mut cursor = 20 + main_content_sz;
    let end = (cursor + main_children_sz).min(bytes.len());

    let mut size: Option<[u32; 3]> = None;
    let mut voxels: Vec<VoxVoxel> = Vec::new();
    let mut palette = default_vox_palette();

    while cursor + 12 <= end {
        let id = &bytes[cursor..cursor + 4];
        let content_sz = read_u32_le(bytes, cursor + 4).unwrap_or(0) as usize;
        let children_sz = read_u32_le(bytes, cursor + 8).unwrap_or(0) as usize;
        let content_start = cursor + 12;
        let content_end = (content_start + content_sz).min(end);
        let data = &bytes[content_start..content_end];

        match id {
            b"SIZE" if size.is_none() && data.len() >= 12 => {
                let sx = read_u32_le(data, 0).unwrap_or(1);
                let sy = read_u32_le(data, 4).unwrap_or(1);
                let sz = read_u32_le(data, 8).unwrap_or(1);
                size = Some([sx, sy, sz]);
            }
            b"XYZI" if voxels.is_empty() && data.len() >= 4 => {
                let n = read_u32_le(data, 0).unwrap_or(0) as usize;
                let avail = (data.len() - 4) / 4;
                let take = n.min(avail);
                voxels.reserve(take);
                for i in 0..take {
                    let o = 4 + i * 4;
                    voxels.push(VoxVoxel {
                        x: data[o],
                        y: data[o + 1],
                        z: data[o + 2],
                        color_index: data[o + 3],
                    });
                }
            }
            b"RGBA" if data.len() >= 1024 => {
                // MagicaVoxel'de palet[1..=255] = RGBA[0..255], indeks 0 şeffaf boşluktur.
                for i in 0..255 {
                    let o = i * 4;
                    palette[i + 1] = [data[o], data[o + 1], data[o + 2], data[o + 3]];
                }
                palette[0] = [0, 0, 0, 0];
            }
            _ => {}
        }

        cursor = (content_start + content_sz + children_sz).min(end);
        if content_sz == 0 && children_sz == 0 && content_start == cursor {
            break;
        }
    }

    let size = size.unwrap_or_else(|| {
        let mx = voxels.iter().map(|v| v.x as u32 + 1).max().unwrap_or(1);
        let my = voxels.iter().map(|v| v.y as u32 + 1).max().unwrap_or(1);
        let mz = voxels.iter().map(|v| v.z as u32 + 1).max().unwrap_or(1);
        [mx, my, mz]
    });

    Ok(VoxModel {
        size,
        voxels,
        palette,
    })
}

/// Dosya yolundan `.vox` modelini yükler.
pub fn load_vox_file(path: &Path) -> Result<VoxModel, String> {
    let bytes = std::fs::read(path)
        .map_err(|e| format!("{} okunamadi: {e}", path.display()))?;
    parse_vox_bytes(&bytes)
}

/// Bellekteki `VoxModel` yapısını standart MagicaVoxel v150 `.vox` baytlarına yazar.
pub fn write_vox_bytes(model: &VoxModel) -> Vec<u8> {
    let xyzi_len = 4 + model.voxels.len() * 4;
    let children_len = (12 + 12) + (12 + xyzi_len) + (12 + 1024);
    let mut out = Vec::with_capacity(20 + children_len);

    out.extend_from_slice(b"VOX ");
    out.extend_from_slice(&150u32.to_le_bytes());
    out.extend_from_slice(b"MAIN");
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&(children_len as u32).to_le_bytes());

    // SIZE chunk
    out.extend_from_slice(b"SIZE");
    out.extend_from_slice(&12u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&model.size[0].to_le_bytes());
    out.extend_from_slice(&model.size[1].to_le_bytes());
    out.extend_from_slice(&model.size[2].to_le_bytes());

    // XYZI chunk
    out.extend_from_slice(b"XYZI");
    out.extend_from_slice(&(xyzi_len as u32).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&(model.voxels.len() as u32).to_le_bytes());
    for v in &model.voxels {
        out.extend_from_slice(&[v.x, v.y, v.z, v.color_index]);
    }

    // RGBA chunk (256 * 4 bytes: MagicaVoxel index 1..=255 stored at slots 0..255)
    out.extend_from_slice(b"RGBA");
    out.extend_from_slice(&1024u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    for i in 1..256 {
        out.extend_from_slice(&model.palette[i]);
    }
    out.extend_from_slice(&[0, 0, 0, 255]);

    out
}

#[inline]
fn push_face_quad(
    verts: &mut Vec<FloraVertex>,
    idxs: &mut Vec<u32>,
    base_v: u32,
    p0: [f32; 3],
    p1: [f32; 3],
    p2: [f32; 3],
    p3: [f32; 3],
    n: [f32; 3],
    wind: f32,
    ao: f32,
    col: [f32; 3],
    tint_mask: f32,
) {
    let i0 = (verts.len() as u32) - base_v;
    for p in [p0, p1, p2, p3] {
        verts.push(FloraVertex {
            pos_wind: [p[0], p[1], p[2], wind],
            norm_ao: [n[0], n[1], n[2], ao],
            color_tint: [col[0], col[1], col[2], tint_mask],
        });
    }
    idxs.extend_from_slice(&[i0, i0 + 1, i0 + 2, i0, i0 + 2, i0 + 3]);
}

/// `.vox` modelini 6-yönlü gizli yüzey ayıklamasıyla (`face culling`) `FloraVertex`/`u32` atlasına ekler.
///
/// Eksen dönüşümü: MagicaVoxel `(vx, vy, vz)` -> Mirugeng `(vx, vz, vy)` (+Y yukarı, +Z ileri).
pub fn mesh_vox_to_flora(
    model: &VoxModel,
    cfg: VoxMeshConfig,
    verts: &mut Vec<FloraVertex>,
    idxs: &mut Vec<u32>,
    base_v: u32,
) {
    if model.voxels.is_empty() {
        return;
    }

    let mut min_x = i32::MAX;
    let mut min_y = i32::MAX;
    let mut min_z = i32::MAX;
    let mut max_x = i32::MIN;
    let mut max_y = i32::MIN;
    let mut max_z = i32::MIN;
    let mut occ: HashMap<(i32, i32, i32), u8> = HashMap::with_capacity(model.voxels.len());

    for v in &model.voxels {
        if v.color_index == 0 {
            continue;
        }
        let gx = v.x as i32;
        let gy = v.z as i32; // MagicaVoxel Z -> Y yukarı
        let gz = v.y as i32; // MagicaVoxel Y -> Z ileri
        min_x = min_x.min(gx);
        min_y = min_y.min(gy);
        min_z = min_z.min(gz);
        max_x = max_x.max(gx);
        max_y = max_y.max(gy);
        max_z = max_z.max(gz);
        occ.insert((gx, gy, gz), v.color_index);
    }
    if occ.is_empty() {
        return;
    }

    let vs = cfg.voxel_size;
    let ox = if cfg.center_x {
        (min_x + max_x + 1) as f32 * 0.5 * vs
    } else {
        min_x as f32 * vs
    };
    let oy = if cfg.center_y {
        (min_y + max_y + 1) as f32 * 0.5 * vs
    } else {
        min_y as f32 * vs
    };
    let oz = if cfg.center_z {
        (min_z + max_z + 1) as f32 * 0.5 * vs
    } else {
        min_z as f32 * vs
    };

    for (&(gx, gy, gz), &cidx) in &occ {
        let rgba = model.palette[cidx as usize];
        let col = [
            rgba[0] as f32 / 255.0,
            rgba[1] as f32 / 255.0,
            rgba[2] as f32 / 255.0,
        ];
        let tint_mask = if cfg
            .emissive_palette_range
            .is_some_and(|(lo, hi)| cidx >= lo && cidx <= hi)
        {
            3.0
        } else if cfg
            .tint_palette_range
            .is_some_and(|(lo, hi)| cidx >= lo && cidx <= hi)
        {
            1.0
        } else {
            0.0
        };

        let x0 = gx as f32 * vs - ox;
        let x1 = x0 + vs;
        let y0 = gy as f32 * vs - oy;
        let y1 = y0 + vs;
        let z0 = gz as f32 * vs - oz;
        let z1 = z0 + vs;

        let cx = (x0 + x1) * 0.5;
        let cy = (y0 + y1) * 0.5;
        let cz = (z0 + z1) * 0.5;
        let wind = cfg.wind_fn.map_or(0.0, |f| f(cidx, cx, cy, cz));

        let face_ao = |base: f32, nx: i32, ny: i32, nz: i32| -> f32 {
            if let Some(ov) = cfg.ao_override {
                return ov;
            }
            // Üst/yan yüzeylere hafif derinlik tonu
            let _ = (nx, ny, nz);
            base
        };

        // +Z
        if !occ.contains_key(&(gx, gy, gz + 1)) {
            push_face_quad(
                verts,
                idxs,
                base_v,
                [x0, y0, z1],
                [x1, y0, z1],
                [x1, y1, z1],
                [x0, y1, z1],
                [0.0, 0.0, 1.0],
                wind,
                face_ao(0.95, 0, 0, 1),
                col,
                tint_mask,
            );
        }
        // -Z
        if !occ.contains_key(&(gx, gy, gz - 1)) {
            push_face_quad(
                verts,
                idxs,
                base_v,
                [x1, y0, z0],
                [x0, y0, z0],
                [x0, y1, z0],
                [x1, y1, z0],
                [0.0, 0.0, -1.0],
                wind,
                face_ao(0.93, 0, 0, -1),
                col,
                tint_mask,
            );
        }
        // +X
        if !occ.contains_key(&(gx + 1, gy, gz)) {
            push_face_quad(
                verts,
                idxs,
                base_v,
                [x1, y0, z1],
                [x1, y0, z0],
                [x1, y1, z0],
                [x1, y1, z1],
                [1.0, 0.0, 0.0],
                wind,
                face_ao(0.94, 1, 0, 0),
                col,
                tint_mask,
            );
        }
        // -X
        if !occ.contains_key(&(gx - 1, gy, gz)) {
            push_face_quad(
                verts,
                idxs,
                base_v,
                [x0, y0, z0],
                [x0, y0, z1],
                [x0, y1, z1],
                [x0, y1, z0],
                [-1.0, 0.0, 0.0],
                wind,
                face_ao(0.94, -1, 0, 0),
                col,
                tint_mask,
            );
        }
        // +Y (üst)
        if !occ.contains_key(&(gx, gy + 1, gz)) {
            push_face_quad(
                verts,
                idxs,
                base_v,
                [x0, y1, z1],
                [x1, y1, z1],
                [x1, y1, z0],
                [x0, y1, z0],
                [0.0, 1.0, 0.0],
                wind,
                face_ao(1.0, 0, 1, 0),
                col,
                tint_mask,
            );
        }
        // -Y (alt)
        if !occ.contains_key(&(gx, gy - 1, gz)) {
            push_face_quad(
                verts,
                idxs,
                base_v,
                [x0, y0, z0],
                [x1, y0, z0],
                [x1, y0, z1],
                [x0, y0, z1],
                [0.0, -1.0, 0.0],
                wind,
                face_ao(0.88, 0, -1, 0),
                col,
                tint_mask,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_vox_write_read_roundtrip_and_face_culling() {
        let mut pal = default_vox_palette();
        pal[1] = [180, 110, 60, 255];
        pal[202] = [230, 232, 238, 255];
        let mut voxels = Vec::new();
        for z in 0..2 {
            for y in 0..2 {
                for x in 0..2 {
                    voxels.push(VoxVoxel {
                        x,
                        y,
                        z,
                        color_index: if z == 1 { 202 } else { 1 },
                    });
                }
            }
        }
        let model = VoxModel {
            size: [2, 2, 2],
            voxels,
            palette: pal,
        };
        let encoded = write_vox_bytes(&model);
        let decoded = parse_vox_bytes(&encoded).expect("roundtrip .vox okunmali");
        assert_eq!(decoded.size, [2, 2, 2]);
        assert_eq!(decoded.voxels.len(), 8);
        assert_eq!(decoded.palette[1], [180, 110, 60, 255]);
        assert_eq!(decoded.palette[202], [230, 232, 238, 255]);

        // 2x2x2 katı küpte sadece 24 dış yüz (24 * 6 = 144 indeks) üretilmeli (iç yüzler ayıklanmalı!)
        let mut verts = Vec::new();
        let mut idxs = Vec::new();
        mesh_vox_to_flora(&decoded, VoxMeshConfig::default(), &mut verts, &mut idxs, 0);
        assert_eq!(idxs.len(), 24 * 6);
        assert_eq!(verts.len(), 24 * 4);
        assert!(verts.iter().any(|v| (v.color_tint[3] - 1.0).abs() < 1e-3));
        assert!(verts.iter().any(|v| v.color_tint[3].abs() < 1e-3));
    }
}
