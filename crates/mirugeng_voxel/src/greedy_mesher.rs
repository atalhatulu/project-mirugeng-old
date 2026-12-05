//! Binary Face-Culled Greedy Mesher ve Micro-Voxel Arazi Üreticisi.
//!
//! Referans Görsel 1 -> 2'deki optimizasyon mimarisi:
//! - Her `32x32x32` chunk, 1 voksel komşu kenarlıklı (`34x34x34`) olarak örneklenir (sıfır chunk çatlağı).
//! - 6 yönün tamamında `u64` bitmask ile iç yüzler tek bit işleminde elenir (`col & !(col >> 1)`).
//! - Aynı düzlemdeki eş malzeme + AO yüzleri 2B Greedy Meshing ile en büyük dikdörtgenlerde birleştirilir.
//! - Her köşe yalnızca **8 bayt** (`VoxelVertex`: `packed0: u32`, `color_rgba: u32`) yer kaplar.
//! - Aynı mesher hem yakın `12.5 cm` micro-voxel, hem orta `50 cm`, hem uzak `2.0 m` dağ LOD'larını üretir!

use bytemuck::{Pod, Zeroable};

use crate::{hash3_f32, material};

/// Chunk kenar uzunluğu (voksel).
pub const GREEDY_CHUNK_SIZE: usize = 32;
/// 1 voksel komşu kenarlıklı tampon boyutu (`34x34x34`).
pub const PADDED_SIZE: usize = GREEDY_CHUNK_SIZE + 2;
/// Yakın micro-voxel kenar uzunluğu (`0.125 m = 12.5 cm`, tam 2'nin kuvveti -> sıfır kayan nokta kayması).
pub const MICRO_VOXEL_M: f32 = 0.125;
/// Su yüzeyi yüksekliği (metre — 55 m derin denizler ve 480 m dev zirveler için 64 m).
pub const LANDSCAPE_WATER_Y_M: f32 = 64.0;

/// 8 baytlık sıkıştırılmış GPU voksel köşesi (`voxel_mesh.vert` ile birebir eşleşir).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct VoxelVertex {
    /// bit 0..5: x (0..32), bit 6..11: y (0..32), bit 12..17: z (0..32),
    /// bit 18..20: normal_id (0:+X, 1:-X, 2:+Y, 3:-Y, 4:+Z, 5:-Z),
    /// bit 21..22: ao (0..3),
    /// bit 23..30: material_id (0..255)
    pub packed0: u32,
    /// `0xFFBBGGRR` (R=0..7, G=8..15, B=16..23, flags=24..31: bit0=water, bit1=emissive, bit2=foliage)
    pub color_rgba: u32,
}

/// Her LOD için uyarlanan 11-bit dikey paketleme adımı (`voxel_mesh.vert` & `shadow_depth.vert` ile %100 aynı!):
/// - LOD 2 (0.5 m): 3.1 cm hassasiyet (64 m dikey aralık)
/// - LOD 3..6 (1..8 m): 6.25 cm .. 50 cm hassasiyet
/// - LOD 7..9 (16..64 m): 1.0 m hassasiyet (tek chunk içinde 2.047 m dikey aralık -> 3.300 m zirveler kesilmez!)
#[inline]
pub fn smooth_y_step(voxel_m: f32) -> f32 {
    (voxel_m * 0.0625).clamp(0.03125, 1.0)
}

impl VoxelVertex {
    #[inline]
    pub fn pack(
        x: u32,
        y: u32,
        z: u32,
        normal_id: u32,
        ao: u32,
        mat_id: u32,
        rgba: [u8; 4],
    ) -> Self {
        let packed0 = (x & 0x3F)
            | ((y & 0x3F) << 6)
            | ((z & 0x3F) << 12)
            | ((normal_id & 0x7) << 18)
            | ((ao & 0x3) << 21)
            | ((mat_id & 0xFF) << 23);
        let color_rgba = u32::from_le_bytes(rgba);
        Self {
            packed0,
            color_rgba,
        }
    }

    /// Pürüzsüz sürekli arazi köşesi (bit 31 = 1):
    /// 11-bit `y_q` + 4+4-bit kuadratik (`sign*sqrt`) normal -> tepelerde 1°-4° pürüzsüz gölgeleme (0 kamuflaj izi!).
    #[inline]
    pub fn pack_smooth(
        x: u32,
        z: u32,
        local_y_m: f32,
        y_step: f32,
        nx: f32,
        nz: f32,
        _ao_high: bool,
        mut rgba: [u8; 4],
    ) -> Self {
        rgba[3] |= 8; // bit 3 = is_smooth
        let max_y = 2047.0 * y_step;
        let y_q = ((local_y_m.clamp(0.0, max_y) / y_step).round() as u32).min(2047);
        // Kuadratik normal sıkıştırma: yumuşak yamaçlarda (|n| < 0.35) 5x daha yüksek hassasiyet!
        let enc_n = |n: f32| -> u32 {
            let c = n.clamp(-1.0, 1.0);
            let s = c.signum() * c.abs().sqrt();
            (((s + 1.0) * 7.5).round() as u32).min(15)
        };
        let nx_q = enc_n(nx);
        let nz_q = enc_n(nz);
        let packed0 = 0x8000_0000u32
            | (x & 0x3F)
            | ((z & 0x3F) << 6)
            | ((y_q & 0x7FF) << 12)
            | ((nx_q & 0xF) << 23)
            | ((nz_q & 0xF) << 27);
        let color_rgba = u32::from_le_bytes(rgba);
        Self {
            packed0,
            color_rgba,
        }
    }
}

/// Verilen LOD kademesi için pürüzsüz eğimli ağ mı yoksa saf micro-voxel küp mü üretilsin?
/// - Varsayılan (Saf Mikro-Voksel): TÜM kademeler (`LOD 0..9`: `12.5 cm .. 64 m`) kübik Greedy Meshing!
/// - `MIRUGENG_SMOOTH=1`: isteğe bağlı pürüzsüz yükseklik ağı modu.
#[inline]
pub fn use_smooth_for_lod(_lod: u8) -> bool {
    std::env::var("MIRUGENG_SMOOTH").is_ok()
}

/// Geriye dönük uyumluluk yardımcısı (`MIRUGENG_SMOOTH=1`).
#[inline]
pub fn smooth_terrain_enabled() -> bool {
    std::env::var("MIRUGENG_SMOOTH").is_ok()
}

/// Kare bloklar yerine tam pürüzsüz sürekli yükseklik ağı + yumuşak normalli dağ/vadi/su üretir.
/// Not: Her `(cx, cz)` sütunu için yalnızca `cy == 0` üzerinde tek parça tam yükseklik yüzeyi üretir (sıfır dikey kesik!).
pub fn smooth_mesh_chunk(
    cx: i32,
    cy: i32,
    cz: i32,
    voxel_m: f32,
    seed: u64,
) -> GreedyChunkMesh {
    let mut out = GreedyChunkMesh::default();
    if cy != 0 {
        return out;
    }
    let chunk_m = GREEDY_CHUNK_SIZE as f32 * voxel_m;
    let base_x = cx as f32 * chunk_m;
    let base_z = cz as f32 * chunk_m;

    const G: usize = GREEDY_CHUNK_SIZE + 1; // 33x33 köşe ızgarası
    let mut heights = [0.0f32; G * G];
    let mut min_h = f32::MAX;
    for gz in 0..G {
        let wz = base_z + gz as f32 * voxel_m;
        for gx in 0..G {
            let wx = base_x + gx as f32 * voxel_m;
            let h = sample_landscape_height_m(wx, wz, seed);
            heights[gx + gz * G] = h;
            if h < min_h {
                min_h = h;
            }
        }
    }

    // İnce LOD sınır eteği + LOD-uyarlı dikey adım (`smooth_y_step`)
    let y_step = smooth_y_step(voxel_m);
    let skirt_drop = (voxel_m * 0.85).clamp(0.5, 4.0);
    let smooth_base_y = (min_h - skirt_drop).floor().max(0.0);
    out.smooth_base_y = smooth_base_y;

    out.vertices.reserve(G * G + 4 * G);
    out.indices.reserve(GREEDY_CHUNK_SIZE * GREEDY_CHUNK_SIZE * 6 + 4 * GREEDY_CHUNK_SIZE * 6);

    let step_n = voxel_m.max(0.25);
    for gz in 0..G {
        let wz = base_z + gz as f32 * voxel_m;
        for gx in 0..G {
            let wx = base_x + gx as f32 * voxel_m;
            let h = heights[gx + gz * G];
            let hx_l = if gx > 0 {
                heights[(gx - 1) + gz * G]
            } else {
                sample_landscape_height_m(wx - step_n, wz, seed)
            };
            let hx_r = if gx + 1 < G {
                heights[(gx + 1) + gz * G]
            } else {
                sample_landscape_height_m(wx + step_n, wz, seed)
            };
            let hz_d = if gz > 0 {
                heights[gx + (gz - 1) * G]
            } else {
                sample_landscape_height_m(wx, wz - step_n, seed)
            };
            let hz_u = if gz + 1 < G {
                heights[gx + (gz + 1) * G]
            } else {
                sample_landscape_height_m(wx, wz + step_n, seed)
            };
            let dhx = (hx_r - hx_l) / (2.0 * step_n);
            let dhz = (hz_u - hz_d) / (2.0 * step_n);
            let inv_len = 1.0 / (dhx * dhx + 1.0 + dhz * dhz).sqrt();
            let nx = -dhx * inv_len;
            let nz = -dhz * inv_len;
            let slope = dhx.abs() + dhz.abs();

            // Dünya iklim ve biyom haritasına göre renk (kutup, tundra, tayga, ılıman, savan, çöl, yağmur ormanı, Alp!)
            let rgba = biome_surface_rgba(wx, wz, h, slope, seed);
            let ao_high = slope < 1.25;
            out.vertices.push(VoxelVertex::pack_smooth(
                gx as u32,
                gz as u32,
                h - smooth_base_y,
                y_step,
                nx,
                nz,
                ao_high,
                rgba,
            ));
        }
    }

    for gz in 0..GREEDY_CHUNK_SIZE {
        for gx in 0..GREEDY_CHUNK_SIZE {
            let v00 = (gz * G + gx) as u32;
            let v10 = v00 + 1;
            let v01 = ((gz + 1) * G + gx) as u32;
            let v11 = v01 + 1;
            out.indices.extend_from_slice(&[v00, v11, v10, v00, v01, v11]);
        }
    }

    // İnce LOD sınır eteği (dev dikey duvar değil, yalnızca kademe çatlağını kapatan ince etek!)
    let mut add_skirt = |edge_coords: &[(usize, usize)]| {
        let base_skirt = out.vertices.len() as u32;
        for &(gx, gz) in edge_coords {
            let top = out.vertices[gz * G + gx];
            let h = (heights[gx + gz * G] - skirt_drop).max(0.0);
            let rgba = top.color_rgba.to_le_bytes();
            out.vertices.push(VoxelVertex::pack_smooth(
                gx as u32,
                gz as u32,
                h - smooth_base_y,
                y_step,
                0.0,
                0.0,
                false,
                rgba,
            ));
        }
        for i in 0..GREEDY_CHUNK_SIZE {
            let (gx0, gz0) = edge_coords[i];
            let (gx1, gz1) = edge_coords[i + 1];
            let t0 = (gz0 * G + gx0) as u32;
            let t1 = (gz1 * G + gx1) as u32;
            let b0 = base_skirt + i as u32;
            let b1 = base_skirt + i as u32 + 1;
            // Dışa bakan CCW sargılama -> LOD 1 <-> LOD 2 sınırındaki beyaz gökyüzü noktalarını %100 kapatır!
            out.indices.extend_from_slice(&[t0, t1, b1, t0, b1, b0]);
        }
    };
    let e_north: Vec<(usize, usize)> = (0..G).map(|x| (x, 0)).collect();
    let e_south: Vec<(usize, usize)> = (0..G).rev().map(|x| (x, G - 1)).collect();
    let e_west: Vec<(usize, usize)> = (0..G).rev().map(|z| (0, z)).collect();
    let e_east: Vec<(usize, usize)> = (0..G).map(|z| (G - 1, z)).collect();
    add_skirt(&e_north);
    add_skirt(&e_south);
    add_skirt(&e_west);
    add_skirt(&e_east);

    // Su yüzeyi: yalnızca gerçekten su altında kalan hücrelere çiz (tepeden gri su üçgeni taşmaz!)
    if min_h < LANDSCAPE_WATER_Y_M {
        let wrgba = material_color_rgba(material::WATER, LANDSCAPE_WATER_Y_M, 2);
        for gz in 0..GREEDY_CHUNK_SIZE {
            for gx in 0..GREEDY_CHUNK_SIZE {
                let h00 = heights[gx + gz * G];
                let h10 = heights[(gx + 1) + gz * G];
                let h01 = heights[gx + (gz + 1) * G];
                let h11 = heights[(gx + 1) + (gz + 1) * G];
                if h00 < LANDSCAPE_WATER_Y_M
                    || h10 < LANDSCAPE_WATER_Y_M
                    || h01 < LANDSCAPE_WATER_Y_M
                    || h11 < LANDSCAPE_WATER_Y_M
                {
                    let base = out.water_vertices.len() as u32;
                    let x0 = gx as u32;
                    let z0 = gz as u32;
                    let water_local_y = (LANDSCAPE_WATER_Y_M - smooth_base_y).max(0.0);
                    out.water_vertices.push(VoxelVertex::pack_smooth(
                        x0,
                        z0,
                        water_local_y,
                        y_step,
                        0.0,
                        0.0,
                        true,
                        wrgba,
                    ));
                    out.water_vertices.push(VoxelVertex::pack_smooth(
                        x0 + 1,
                        z0,
                        water_local_y,
                        y_step,
                        0.0,
                        0.0,
                        true,
                        wrgba,
                    ));
                    out.water_vertices.push(VoxelVertex::pack_smooth(
                        x0 + 1,
                        z0 + 1,
                        water_local_y,
                        y_step,
                        0.0,
                        0.0,
                        true,
                        wrgba,
                    ));
                    out.water_vertices.push(VoxelVertex::pack_smooth(
                        x0,
                        z0 + 1,
                        water_local_y,
                        y_step,
                        0.0,
                        0.0,
                        true,
                        wrgba,
                    ));
                    out.water_indices.extend_from_slice(&[
                        base,
                        base + 2,
                        base + 1,
                        base,
                        base + 3,
                        base + 2,
                    ]);
                }
            }
        }
    }

    out.naive_quad_count = (GREEDY_CHUNK_SIZE * GREEDY_CHUNK_SIZE) as u32;
    out.greedy_quad_count = (GREEDY_CHUNK_SIZE * GREEDY_CHUNK_SIZE) as u32;
    out
}

/// Tek bir chunk'ın Greedy Meshing çıktısı (opak arazi + yarı saydam/yansımalı su ayrı).
#[derive(Clone, Debug, Default)]
pub struct GreedyChunkMesh {
    pub vertices: Vec<VoxelVertex>,
    pub indices: Vec<u32>,
    pub water_vertices: Vec<VoxelVertex>,
    pub water_indices: Vec<u32>,
    /// Optimizasyon ölçümü: ham (face-culled) dörtgen sayısı.
    pub culled_quad_count: u32,
    /// Optimizasyon ölçümü: greedy birleştirme sonrası dörtgen sayısı.
    pub greedy_quad_count: u32,
    /// Optimizasyon ölçümü: hiç optimizasyon olmadan ham 6-yüz dörtgen sayısı.
    pub naive_quad_count: u32,
    /// Pürüzsüz uzak LOD chunk'ları için taban dünya Y yüksekliği (m) — 3000 m+ dağlar için.
    pub smooth_base_y: f32,
}

impl GreedyChunkMesh {
    pub fn is_empty(&self) -> bool {
        self.indices.is_empty() && self.water_indices.is_empty()
    }
}

/// 1 voksel kenarlıklı (`34x34x34`) chunk voksel verisi.
pub struct PaddedChunk {
    pub voxels: Vec<u8>,
}

impl PaddedChunk {
    pub fn new_empty() -> Self {
        Self {
            voxels: vec![0u8; PADDED_SIZE * PADDED_SIZE * PADDED_SIZE],
        }
    }

    pub fn new_filled(mat: u8) -> Self {
        Self {
            voxels: vec![mat; PADDED_SIZE * PADDED_SIZE * PADDED_SIZE],
        }
    }

    #[inline]
    pub fn idx(x: usize, y: usize, z: usize) -> usize {
        x + y * PADDED_SIZE + z * PADDED_SIZE * PADDED_SIZE
    }

    #[inline]
    pub fn get(&self, x: usize, y: usize, z: usize) -> u8 {
        self.voxels[Self::idx(x, y, z)]
    }

    #[inline]
    pub fn set(&mut self, x: usize, y: usize, z: usize, mat: u8) {
        self.voxels[Self::idx(x, y, z)] = mat;
    }
}

/// Malzeme + katman (strata) rengini `[R, G, B, flags]` olarak döndürür.
/// `flags`: bit 0 = water, bit 1 = emissive, bit 2 = foliage.
#[inline]
fn material_color_rgba(mat: u8, world_y_m: f32, normal_id: u32) -> [u8; 4] {
    match mat {
        material::GRASS => {
            if normal_id == 2 {
                [74, 118, 42, 0] // İzlanda tarzı zengin zeytin-zümrüt çayır
            } else {
                [68, 108, 40, 0] // üst yüzeyle uyumlu çayır kenarı (siyah basamak şeridi yapmaz!)
            }
        }
        material::DIRT => [74, 62, 46, 0], // koyu nemli turba/toprak
        material::STONE => {
            // Doğal koyu bazalt-granit & kahve-gri kıyı uçurumu tonları
            let band = ((world_y_m * 0.09).floor() as i32).rem_euclid(6);
            match band {
                0 => [76, 70, 64, 0], // koyu volkanik bazalt-kahve
                1 => [64, 62, 60, 0], // kömür bazalt
                2 => [92, 82, 70, 0], // sıcak eskitilmiş uçurum kayası
                3 => [56, 56, 58, 0], // ıslak koyu arduvaz
                4 => [84, 74, 62, 0], // kahverengi yosunlu kaya
                _ => [70, 68, 65, 0], // orta koyu granit
            }
        }
        material::BASALT => [46, 48, 52, 0],    // koyu İzlanda bazaltı
        material::SAND => [196, 174, 128, 0],   // sıcak altın kıyı kumu (ılıman koylar)
        material::WOOD => [94, 62, 38, 0],
        material::LEAVES => [46, 108, 48, 4],   // bit2 = foliage
        material::CRYSTAL => [255, 194, 72, 2], // bit1 = emissive
        material::WATER => [24, 112, 134, 1],   // bit0 = water (canlı turkuaz kıyı suyu)
        material::SNOW => [236, 242, 248, 0],
        // Ek bitki/çiçek ve biyom zemin kimlikleri (11..18)
        11 => [118, 178, 64, 4], // açık çimen tutamı
        12 => [226, 56, 52, 4],  // kırmızı çiçek
        13 => [234, 186, 48, 4], // sarı çiçek
        14 => [168, 86, 224, 4], // mor çiçek
        15 => [74, 132, 54, 4],  // gölet nilüferi / sazlık
        16 => {
            // İzlanda yosunlu sarı-zeytin tepe örtüsü (referans görseldeki parlak yosunlu yamaçlar!)
            if normal_id == 2 {
                [102, 128, 44, 0]
            } else {
                [72, 88, 36, 0]
            }
        }
        17 => [34, 38, 44, 0], // İzlanda siyah volkanik kumu (Reynisfjara!)
        18 => [52, 56, 62, 0], // ıslak koyu kıyı çakılı / bazalt kırması
        material::BIRCH_WOOD => [216, 212, 202, 0],   // beyaz huş gövdesi
        material::BIRCH_LEAVES => [76, 146, 52, 4],   // taze bahar yeşili huş yaprağı
        material::AUTUMN_LEAVES => [186, 108, 34, 4], // sıcak sonbahar kehribar yaprağı
        material::MOSS_STONE => [68, 96, 44, 0],      // yosunlu orman taşı/kütüğü
        material::MUSHROOM_CAP => [198, 44, 38, 0],   // kırmızı orman mantarı şapkası
        material::CAMPFIRE_EMBER => [255, 118, 28, 2], // parlayan kamp ateşi koru (emissive)
        _ => [180, 180, 180, 0],
    }
}

#[inline]
fn is_opaque(mat: u8) -> bool {
    mat != material::AIR && mat != material::WATER
}

#[inline]
fn corner_ao(side1: bool, side2: bool, corner: bool) -> u8 {
    if side1 && side2 {
        0
    } else {
        3 - (side1 as u8 + side2 as u8 + corner as u8)
    }
}

/// Bir `PaddedChunk` içinden Binary Face Culling + 2B Greedy Meshing ile üçgen ağı üretir.
pub fn greedy_mesh_chunk(
    chunk: &PaddedChunk,
    origin_y_m: f32,
    voxel_m: f32,
) -> GreedyChunkMesh {
    let mut out = GreedyChunkMesh::default();
    let mut naive_solid_voxels = 0u32;

    // 1. Önce ham voksel sayısını ve 3 eksenlik `u64` doluluk bitmask'larını doldur
    // axis 0 (X): [y][z] boyunca x bitleri (bit 0..33)
    // axis 1 (Y): [x][z] boyunca y bitleri (bit 0..33)
    // axis 2 (Z): [x][y] boyunca z bitleri (bit 0..33)
    let mut cols_x = [[0u64; PADDED_SIZE]; PADDED_SIZE];
    let mut cols_y = [[0u64; PADDED_SIZE]; PADDED_SIZE];
    let mut cols_z = [[0u64; PADDED_SIZE]; PADDED_SIZE];
    let mut water_y = [[0u64; PADDED_SIZE]; PADDED_SIZE];

    for z in 0..PADDED_SIZE {
        for y in 0..PADDED_SIZE {
            let row_base = y * PADDED_SIZE + z * PADDED_SIZE * PADDED_SIZE;
            for x in 0..PADDED_SIZE {
                let m = chunk.voxels[row_base + x];
                if is_opaque(m) {
                    cols_x[y][z] |= 1u64 << x;
                    cols_y[x][z] |= 1u64 << y;
                    cols_z[x][y] |= 1u64 << z;
                    if x >= 1
                        && x <= GREEDY_CHUNK_SIZE
                        && y >= 1
                        && y <= GREEDY_CHUNK_SIZE
                        && z >= 1
                        && z <= GREEDY_CHUNK_SIZE
                    {
                        naive_solid_voxels += 1;
                    }
                } else if m == material::WATER {
                    water_y[x][z] |= 1u64 << y;
                }
            }
        }
    }
    out.naive_quad_count = naive_solid_voxels * 6;
    if naive_solid_voxels == 0 && water_y.iter().all(|row| row.iter().all(|&b| b == 0)) {
        return out;
    }

    // 32 iç bit maskesi (bit 1..=32)
    const INNER_MASK: u64 = ((1u64 << GREEDY_CHUNK_SIZE) - 1) << 1;

    // 2B greedy birleştirme anahtarı: (mat, strata_band, ao_4corners_packed)
    // 0 = boş / birleştirildi
    let mut mask = [0u32; GREEDY_CHUNK_SIZE * GREEDY_CHUNK_SIZE];
    let mut strata_colors = [[0u8; 4]; GREEDY_CHUNK_SIZE * GREEDY_CHUNK_SIZE];

    // 6 yön: 0:+X, 1:-X, 2:+Y, 3:-Y, 4:+Z, 5:-Z
    for face_dir in 0..6u32 {
        let axis = (face_dir / 2) as usize; // 0=X, 1=Y, 2=Z
        let is_pos = (face_dir & 1) == 0;

        // Her dilim (slice = 0..32) için görünür yüzleri bitmask'tan çıkar ve 2B greedy birleştir
        for slice in 0..GREEDY_CHUNK_SIZE {
            let p_slice = slice + 1;
            let mut any_in_slice = false;
            mask.fill(0);

            for v in 0..GREEDY_CHUNK_SIZE {
                let pv = v + 1;
                for u in 0..GREEDY_CHUNK_SIZE {
                    let pu = u + 1;

                    let col = match axis {
                        0 => cols_x[pu][pv], // u=y, v=z
                        1 => cols_y[pu][pv], // u=x, v=z
                        _ => cols_z[pu][pv], // u=x, v=y
                    };

                    // Binary face culling: 1 bit kaydırma ile görünür yüz testi!
                    let vis_bits = if is_pos {
                        col & !(col >> 1)
                    } else {
                        col & !(col << 1)
                    } & INNER_MASK;

                    let is_visible = (vis_bits & (1u64 << p_slice)) != 0;

                    // LOD sınır dikişi eteği (skirt): dış ±X / ±Z chunk kenarlarında yüzeye yakın
                    // ilk 3 vokselin yan yüzünü koru ki farklı LOD kademeleri arasında gökyüzü sızmasın!
                    let is_lod_skirt = !is_visible
                        && (axis == 0 || axis == 2)
                        && ((is_pos && slice == GREEDY_CHUNK_SIZE - 1) || (!is_pos && slice == 0))
                        && (col & (1u64 << p_slice)) != 0
                        && {
                            let (bx, by, bz) = if axis == 0 {
                                (p_slice, pu, pv)
                            } else {
                                (pu, pv, p_slice)
                            };
                            // Üstteki 3 vokselden en az biri boşsa yüzey kenarındayız -> eteği kapat!
                            let above_mask = 0b1110u64 << by;
                            (cols_y[bx][bz] & above_mask) != above_mask
                        };

                    if !is_visible && !is_lod_skirt {
                        continue;
                    }

                    let (px, py, pz) = match axis {
                        0 => (p_slice, pu, pv),
                        1 => (pu, p_slice, pv),
                        _ => (pu, pv, p_slice),
                    };
                    let mat = chunk.get(px, py, pz);

                    // Komşu düzlemde (n_slice) 8 komşudan 4 köşe AO hesapla
                    let n_slice = if is_pos { p_slice + 1 } else { p_slice - 1 };
                    let occ = |du: isize, dv: isize| -> bool {
                        let nu = (pu as isize + du) as usize;
                        let nv = (pv as isize + dv) as usize;
                        let (nx, ny, nz) = match axis {
                            0 => (n_slice, nu, nv),
                            1 => (nu, n_slice, nv),
                            _ => (nu, nv, n_slice),
                        };
                        is_opaque(chunk.get(nx, ny, nz))
                    };

                    let s_um = occ(-1, 0);
                    let s_up = occ(1, 0);
                    let s_vm = occ(0, -1);
                    let s_vp = occ(0, 1);
                    let ao00 = corner_ao(s_um, s_vm, occ(-1, -1));
                    let ao10 = corner_ao(s_up, s_vm, occ(1, -1));
                    let ao11 = corner_ao(s_up, s_vp, occ(1, 1));
                    let ao01 = corner_ao(s_um, s_vp, occ(-1, 1));
                    let ao_pack =
                        (ao00 as u32) | ((ao10 as u32) << 2) | ((ao11 as u32) << 4) | ((ao01 as u32) << 6);

                    let wy_m = origin_y_m + (py as f32 - 0.5) * voxel_m;
                    let rgba = material_color_rgba(mat, wy_m, face_dir);
                    // Taş dışındaki malzemeler aynı renk olduğundan strata anahtarı 0; taşta şerit kimliği
                    let color_key = if mat == material::STONE {
                        (((wy_m * 0.42).floor() as i32).rem_euclid(10) as u32) + 1
                    } else {
                        0
                    };

                    let idx2d = u + v * GREEDY_CHUNK_SIZE;
                    mask[idx2d] = (mat as u32) | (ao_pack << 8) | (color_key << 16);
                    strata_colors[idx2d] = rgba;
                    any_in_slice = true;
                    out.culled_quad_count += 1;
                }
            }

            if !any_in_slice {
                continue;
            }

            // 2B Greedy dikdörtgen birleştirme (Görsel 2!)
            for v in 0..GREEDY_CHUNK_SIZE {
                let mut u = 0;
                while u < GREEDY_CHUNK_SIZE {
                    let key = mask[u + v * GREEDY_CHUNK_SIZE];
                    if key == 0 {
                        u += 1;
                        continue;
                    }
                    let rgba = strata_colors[u + v * GREEDY_CHUNK_SIZE];

                    // Genişlik (u boyunca) büyüt
                    let mut w = 1;
                    while u + w < GREEDY_CHUNK_SIZE && mask[(u + w) + v * GREEDY_CHUNK_SIZE] == key
                    {
                        w += 1;
                    }

                    // Yükseklik (v boyunca) büyüt
                    let mut h = 1;
                    'grow_h: while v + h < GREEDY_CHUNK_SIZE {
                        for k in 0..w {
                            if mask[(u + k) + (v + h) * GREEDY_CHUNK_SIZE] != key {
                                break 'grow_h;
                            }
                        }
                        h += 1;
                    }

                    // Kullanılan hücreleri temizle
                    for dv in 0..h {
                        for du in 0..w {
                            mask[(u + du) + (v + dv) * GREEDY_CHUNK_SIZE] = 0;
                        }
                    }

                    let mat_id = key & 0xFF;
                    let ao_pack = (key >> 8) & 0xFF;
                    let ao00 = ao_pack & 3;
                    let ao10 = (ao_pack >> 2) & 3;
                    let ao11 = (ao_pack >> 4) & 3;
                    let ao01 = (ao_pack >> 6) & 3;

                    let s_coord = (slice + if is_pos { 1 } else { 0 }) as u32;
                    let u0 = u as u32;
                    let u1 = (u + w) as u32;
                    let v0 = v as u32;
                    let v1 = (v + h) as u32;

                    let make_pos = |uc: u32, vc: u32| -> (u32, u32, u32) {
                        match axis {
                            0 => (s_coord, uc, vc),
                            1 => (uc, s_coord, vc),
                            _ => (uc, vc, s_coord),
                        }
                    };

                    let p00 = make_pos(u0, v0);
                    let p10 = make_pos(u1, v0);
                    let p11 = make_pos(u1, v1);
                    let p01 = make_pos(u0, v1);

                    let base = out.vertices.len() as u32;
                    out.vertices.push(VoxelVertex::pack(
                        p00.0, p00.1, p00.2, face_dir, ao00, mat_id, rgba,
                    ));
                    out.vertices.push(VoxelVertex::pack(
                        p10.0, p10.1, p10.2, face_dir, ao10, mat_id, rgba,
                    ));
                    out.vertices.push(VoxelVertex::pack(
                        p11.0, p11.1, p11.2, face_dir, ao11, mat_id, rgba,
                    ));
                    out.vertices.push(VoxelVertex::pack(
                        p01.0, p01.1, p01.2, face_dir, ao01, mat_id, rgba,
                    ));

                    // Dışa bakan CCW (saat yönü tersi) sargılama + AO köşegen çevirme
                    let flip_winding = match face_dir {
                        0 | 3 | 4 => false, // +X, -Y, +Z
                        _ => true,          // -X, +Y, -Z
                    };
                    let flip_ao = (ao00 + ao11) < (ao10 + ao01);

                    if !flip_winding {
                        if !flip_ao {
                            out.indices
                                .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
                        } else {
                            out.indices.extend_from_slice(&[
                                base + 1,
                                base + 2,
                                base + 3,
                                base + 1,
                                base + 3,
                                base,
                            ]);
                        }
                    } else if !flip_ao {
                        out.indices
                            .extend_from_slice(&[base, base + 2, base + 1, base, base + 3, base + 2]);
                    } else {
                        out.indices.extend_from_slice(&[
                            base + 1,
                            base + 3,
                            base + 2,
                            base + 1,
                            base,
                            base + 3,
                        ]);
                    }

                    out.greedy_quad_count += 1;
                    u += w;
                }
            }
        }
    }

    // 3. Yansımalı sakin su yüzeyi (+Y üst yüzleri, 2B greedy birleştirilmiş!)
    let mut wmask = [false; GREEDY_CHUNK_SIZE * GREEDY_CHUNK_SIZE];
    for slice in 0..GREEDY_CHUNK_SIZE {
        let p_slice = slice + 1;
        let mut any_w = false;
        wmask.fill(false);

        for z in 0..GREEDY_CHUNK_SIZE {
            for x in 0..GREEDY_CHUNK_SIZE {
                let col_w = water_y[x + 1][z + 1];
                let col_o = cols_y[x + 1][z + 1];
                let above_empty = ((col_w | col_o) & (1u64 << (p_slice + 1))) == 0;
                if (col_w & (1u64 << p_slice)) != 0 && above_empty {
                    wmask[x + z * GREEDY_CHUNK_SIZE] = true;
                    any_w = true;
                    out.culled_quad_count += 1;
                }
            }
        }
        if !any_w {
            continue;
        }
        let rgba = material_color_rgba(material::WATER, LANDSCAPE_WATER_Y_M, 2);
        let sy = (slice + 1) as u32;
        for z in 0..GREEDY_CHUNK_SIZE {
            let mut x = 0;
            while x < GREEDY_CHUNK_SIZE {
                if !wmask[x + z * GREEDY_CHUNK_SIZE] {
                    x += 1;
                    continue;
                }
                let mut w = 1;
                while x + w < GREEDY_CHUNK_SIZE && wmask[(x + w) + z * GREEDY_CHUNK_SIZE] {
                    w += 1;
                }
                let mut h = 1;
                'grow_wh: while z + h < GREEDY_CHUNK_SIZE {
                    for k in 0..w {
                        if !wmask[(x + k) + (z + h) * GREEDY_CHUNK_SIZE] {
                            break 'grow_wh;
                        }
                    }
                    h += 1;
                }
                for dz in 0..h {
                    for dx in 0..w {
                        wmask[(x + dx) + (z + dz) * GREEDY_CHUNK_SIZE] = false;
                    }
                }
                let base = out.water_vertices.len() as u32;
                let (x0, x1) = (x as u32, (x + w) as u32);
                let (z0, z1) = (z as u32, (z + h) as u32);
                out.water_vertices.push(VoxelVertex::pack(
                    x0,
                    sy,
                    z0,
                    2,
                    3,
                    material::WATER as u32,
                    rgba,
                ));
                out.water_vertices.push(VoxelVertex::pack(
                    x1,
                    sy,
                    z0,
                    2,
                    3,
                    material::WATER as u32,
                    rgba,
                ));
                out.water_vertices.push(VoxelVertex::pack(
                    x1,
                    sy,
                    z1,
                    2,
                    3,
                    material::WATER as u32,
                    rgba,
                ));
                out.water_vertices.push(VoxelVertex::pack(
                    x0,
                    sy,
                    z1,
                    2,
                    3,
                    material::WATER as u32,
                    rgba,
                ));
                out.water_indices.extend_from_slice(&[
                    base,
                    base + 2,
                    base + 1,
                    base,
                    base + 3,
                    base + 2,
                ]);
                out.greedy_quad_count += 1;
                x += w;
            }
        }
    }

    out
}

#[inline]
fn smooth2(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn hash2_seed(ix: i32, iz: i32, seed: u64) -> f32 {
    let s = (seed as i32).wrapping_mul(1_664_525);
    hash3_f32(ix.wrapping_add(s), 137, iz.wrapping_sub(s))
}

fn vnoise2(x: f32, z: f32, seed: u64) -> f32 {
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
fn shared_hash2(ix: i32, iz: i32) -> f32 {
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

fn shared_fbm2(mut x: f32, mut z: f32, octaves: usize) -> f32 {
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
#[inline]
pub fn sample_planet_climate(wx: f32, wz: f32, h_m: f32, seed: u64) -> (f32, f32, f32, f32) {
    let s = sample_planet_atlas_fast(wx, wz, seed);
    let raw_lat = ((crate::planet_sim::PLANET_EQUATOR_Z_M - wz)
        / crate::planet_sim::PLANET_RADIUS_M)
        .sin();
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

/// Uzak smooth LOD (`LOD 2..9`) için `sky_hud.frag` ile birebir uyumlu Dünya biyom rengi.
fn biome_surface_rgba(wx: f32, wz: f32, h_m: f32, slope: f32, seed: u64) -> [u8; 4] {
    let (abs_lat, temp, moisture, _) = sample_planet_climate(wx, wz, h_m, seed);
    let desert_t = smoothstep_f32(0.28, 0.14, moisture) * smoothstep_f32(0.48, 0.68, temp);
    let savanna_t = smoothstep_f32(0.42, 0.24, moisture) * smoothstep_f32(0.42, 0.64, temp);
    let jungle_t = smoothstep_f32(0.48, 0.68, moisture) * smoothstep_f32(0.58, 0.78, temp);
    let taiga_t = smoothstep_f32(0.32, 0.18, temp);
    let tundra_t = smoothstep_f32(0.18, 0.10, temp);
    let snow_t = smoothstep_f32(0.11, 0.05, temp) * smoothstep_f32(1.95, 1.35, slope);

    let mut col = [0.16, 0.32, 0.10]; // ılıman yeşil ova
    col = lerp3(col, [0.06, 0.24, 0.07], jungle_t); // ekvator yağmur ormanı
    col = lerp3(col, [0.46, 0.43, 0.20], savanna_t * 0.75); // savan / step
    col = lerp3(col, [0.78, 0.66, 0.42], desert_t); // Sahra altın çölü
    col = lerp3(col, [0.11, 0.21, 0.12], taiga_t); // kuzey tayga ormanı
    col = lerp3(col, [0.34, 0.31, 0.24], tundra_t); // arktik tundra

    // Kıyı kumsalı (kutup dışı ılıman/tropikal kıyılar)
    let beach_t = smoothstep_f32(LANDSCAPE_WATER_Y_M + 3.4, LANDSCAPE_WATER_Y_M + 0.5, h_m)
        * smoothstep_f32(1.35, 0.85, slope)
        * smoothstep_f32(0.72, 0.58, abs_lat);
    col = lerp3(col, [0.76, 0.68, 0.49], beach_t);

    // Kayalık dağ yamaçları ve dik uçurumlar (çöl kuşağında kızıl kumtaşı, diğer yerlerde Alp graniti)
    let rock_col = lerp3([0.35, 0.32, 0.28], [0.58, 0.36, 0.24], desert_t);
    let rock_t = smoothstep_f32(420.0, 680.0, h_m).max(smoothstep_f32(1.15, 1.65, slope));
    col = lerp3(col, rock_col, rock_t);

    // Kutup buzulları + yüksek Alp karı
    col = lerp3(col, [0.91, 0.94, 0.98], snow_t);

    [
        (col[0] * 255.0).clamp(0.0, 255.0) as u8,
        (col[1] * 255.0).clamp(0.0, 255.0) as u8,
        (col[2] * 255.0).clamp(0.0, 255.0) as u8,
        8, // bit3 = smooth
    ]
}

/// 4 Aşamalı Tektonik `PlanetAtlas` + 3B Yerel Dağ/Kanyon/Nehir Detayı (`sky_hud.frag` ile %100 senkron!).
pub fn sample_landscape_height_m(wx: f32, wz: f32, seed: u64) -> f32 {
    let s = sample_planet_atlas_fast(wx, wz, seed);
    let (ox, oz) = seed_planet_offset(seed);
    let px = wx + ox;
    let pz = wz + oz;
    // `sky_hud.frag` ile %100 aynı fraktal kıyı şeridi kırılımı!
    let coast_break = (shared_fbm2(px * 0.000014 + 3.1, pz * 0.000014 - 5.7, 3) - 0.5) * 32.0;
    let base_e = s.base_elev_m + coast_break;

    let land_mask = ((base_e - (LANDSCAPE_WATER_Y_M - 2.0)) / 18.0).clamp(0.0, 1.0);

    // 1. Tektonik levha içi: sakin ovalar ve nazik tepeler (30..85 m)
    let hills = if land_mask > 0.001 {
        let h_broad = ((shared_fbm2(px * 0.00045 + 6.4, pz * 0.00045 - 3.8, 3) - 0.28) / 0.46)
            .clamp(0.0, 1.0);
        let h_ridge = ((shared_soft_ridged2(px * 0.0012 - 2.2, pz * 0.0012 + 5.1, 3) - 0.28)
            / 0.50)
            .clamp(0.0, 1.0);
        (h_broad * 52.0 + h_ridge.powf(1.4) * 32.0) * land_mask
    } else {
        0.0
    };

    // 2. Tektonik Çarpışma / Dalma-Batma Sıradağları (s.mountain_uplift > 0 -> 1.800..3.300 m keskin Alp zirveleri!)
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
        (massif.powf(1.2) * 1150.0 + ridge.powf(1.35) * 1550.0 + spur.powf(1.3) * 280.0)
            * s.mountain_uplift
            * land_mask
    } else {
        0.0
    };

    // 3. Tektonik Rift / Ayrılma Kanyonları (s.rift_canyon > 0 -> basamaklı Grand Canyon yarığı!)
    let canyon_h = if s.rift_canyon > 0.02 && land_mask > 0.001 {
        let cw2_x = (shared_fbm2(px * 0.00020 + 5.1, pz * 0.00020 - 3.3, 2) - 0.5) * 1100.0;
        let cw2_z = (shared_fbm2(px * 0.00020 - 7.4, pz * 0.00020 + 2.8, 2) - 0.5) * 1100.0;
        let pv_f = shared_fbm2((px + cw2_x) * 0.00022 + 3.1, (pz + cw2_z) * 0.00022 - 6.7, 3);
        let gorge_carve = (1.0 - ((pv_f - 0.50).abs() / 0.068).clamp(0.0, 1.0)).powf(1.4);
        let raw_mesa = 230.0 * (1.0 - gorge_carve * 0.88);
        let strata = (raw_mesa / 46.0).floor() * 46.0
            + smoothstep_f32(0.18, 0.82, (raw_mesa / 46.0).fract()) * 46.0;
        (raw_mesa * 0.45 + strata * 0.55) * s.rift_canyon * land_mask
    } else {
        0.0
    };

    // 4. Yerel mikro detay ve geniş ~6 km aralıklı büyük ova nehirleri (spagetti su ağı tamamen biter!)
    let rolling = fbm2(wx * 0.0038, wz * 0.0038, seed ^ 0x2222, 3);
    let micro = fbm2(wx * 0.036, wz * 0.036, seed ^ 0x3333, 2);
    let mut h = base_e
        + hills
        + alpine_h
        + canyon_h
        + (rolling - 0.5) * 18.0 * land_mask
        + (micro - 0.5) * 1.6 * land_mask;

    if land_mask > 0.10 && h < 145.0 && s.mountain_uplift < 0.25 {
        // ~6 km dalga boylu, geniş kıvrımlı büyük nehirler (her 500m'de bir su birikintisi olmaz!)
        let rw_x = (fbm2(wx * 0.00022 + 11.4, wz * 0.00022 - 4.2, seed ^ 0x6611, 2) - 0.5) * 680.0;
        let rw_z = (fbm2(wx * 0.00022 - 6.8, wz * 0.00022 + 9.5, seed ^ 0x6622, 2) - 0.5) * 680.0;
        let river_f = fbm2((wx + rw_x) * 0.00017, (wz + rw_z) * 0.00017, seed ^ 0x7711, 3);
        let river_carve = (1.0 - ((river_f - 0.5).abs() / 0.016).clamp(0.0, 1.0)).powf(1.85);
        let river_allow = (1.0 - ((h - 86.0) / 58.0).clamp(0.0, 1.0)).powf(1.4);
        let eff_carve = river_carve * river_allow;
        if eff_carve > 0.001 {
            let river_bed = 55.0 + (rolling - 0.5) * 3.0;
            h = h * (1.0 - eff_carve) + river_bed * eff_carve;
        }
    }

    h.clamp(4.0, 3450.0)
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

/// Verilen dünya koordinatında mağara, çıkıntı (overhang) veya kristal mağarası (grotto)
/// malzemesini döndürür; `None` ise normal arazi katmanı korunur.
#[inline]
fn sample_cave_override(
    wx: f32,
    wy: f32,
    wz: f32,
    surf_h: f32,
    slope: f32,
    seed: u64,
) -> Option<u8> {
    if wy < 10.0 || surf_h <= LANDSCAPE_WATER_Y_M + 5.0 {
        return None;
    }
    // Su seviyesinin altında yalnızca kalın kaya tavanı varsa oy (su sızmasını önle)
    if wy < LANDSCAPE_WATER_Y_M + 2.0 && surf_h <= LANDSCAPE_WATER_Y_M + 10.0 {
        return None;
    }
    // Doğuş alanı (0, 0) çevresinde yüzeye yakın çöküntü açma
    let r2 = wx * wx + wz * wz;
    if r2 < 24.0 * 24.0 && wy > surf_h - 14.0 {
        return None;
    }

    let depth = surf_h - wy;
    let floor_fade = ((wy - 10.0) / 5.0).clamp(0.0, 1.0);

    // 1. Dik yamaçlarda ve sırtlarda dramatik 3B uçurum çıkıntıları / oyukları (overhang)
    if slope > 0.62 && depth > 0.5 && depth < 13.5 && surf_h > LANDSCAPE_WATER_Y_M + 7.0 {
        let ov = vnoise3(wx * 0.045, wy * 0.065, wz * 0.045, seed ^ 0xCA01);
        let cliff_mask = ((slope - 0.62) / 0.55).clamp(0.0, 1.0);
        if ov * cliff_mask > 0.56 {
            return Some(material::AIR);
        }
    }

    if depth < 3.8 {
        return None;
    }

    let depth_fade = ((depth - 3.8) / 4.2).clamp(0.0, 1.0);
    let field = raw_cave_field(wx, wy, wz, seed) * floor_fade * depth_fade;
    let is_grotto = vnoise3(wx * 0.014, wy * 0.020, wz * 0.014, seed ^ 0xC715) > 0.57;

    if field > 0.0 {
        // Mağara içi: sarkıtlar, dikitler ve parlayan kristal kümeleri
        let col = vnoise2(wx * 0.42, wz * 0.42, seed ^ 0x57A1);
        if col > 0.74 {
            let near_ceil = raw_cave_field(wx, wy + 1.8, wz, seed) <= 0.0;
            let near_floor = raw_cave_field(wx, wy - 1.8, wz, seed) <= 0.0;
            if near_ceil || near_floor {
                let tip_crystal = is_grotto && col > 0.81;
                return Some(if tip_crystal {
                    material::CRYSTAL
                } else {
                    material::STONE
                });
            }
        }

        if is_grotto {
            let near_wall = raw_cave_field(wx, wy - 1.3, wz, seed) <= 0.0
                || raw_cave_field(wx, wy + 1.3, wz, seed) <= 0.0;
            if near_wall {
                let c_noise = vnoise3(wx * 0.28, wy * 0.28, wz * 0.28, seed ^ 0xE317);
                if c_noise > 0.73 {
                    return Some(material::CRYSTAL);
                }
            }
        }

        return Some(material::AIR);
    }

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
fn chunk_has_potential_cave(
    base_x: f32,
    base_y: f32,
    base_z: f32,
    chunk_m: f32,
    max_h: f32,
    seed: u64,
) -> bool {
    if base_y + chunk_m < 10.0 || max_h <= LANDSCAPE_WATER_Y_M + 5.0 || base_y > max_h - 3.5 {
        return false;
    }
    for iz in 0..3 {
        let wz = base_z + (iz as f32 * 0.5) * chunk_m;
        for iy in 0..3 {
            let wy = base_y + (iy as f32 * 0.5) * chunk_m;
            if wy < 10.0 {
                continue;
            }
            for ix in 0..3 {
                let wx = base_x + (ix as f32 * 0.5) * chunk_m;
                if raw_cave_field(wx, wy, wz, seed) > -0.14 {
                    return true;
                }
            }
        }
    }
    false
}

/// Gerçek 12.5 cm / 25 cm voksel çimen, çiçek, taş/kaya ve ağaç üretimi aktif.
const ENABLE_FLORA_AND_TREES: bool = true;

/// Bir `(cx, cy, cz)` chunk'ını verilen `voxel_m` ölçeğinde üretir (yakın 12.5cm + orta 50cm + uzak 2m).
pub fn generate_landscape_chunk(
    cx: i32,
    cy: i32,
    cz: i32,
    voxel_m: f32,
    seed: u64,
    detail_flora: bool,
) -> PaddedChunk {
    generate_landscape_chunk_ex(cx, cy, cz, voxel_m, seed, detail_flora, false)
}

pub fn generate_landscape_chunk_ex(
    cx: i32,
    cy: i32,
    cz: i32,
    voxel_m: f32,
    seed: u64,
    detail_flora: bool,
    fill_underground_stone: bool,
) -> PaddedChunk {
    let mut chunk = PaddedChunk::new_empty();
    let chunk_m = GREEDY_CHUNK_SIZE as f32 * voxel_m;
    let base_x = cx as f32 * chunk_m;
    let base_y = cy as f32 * chunk_m;
    let base_z = cz as f32 * chunk_m;

    // 1. Önce 34x34 yükseklik haritasını hesapla ve tamamen hava veya tamamen yeraltı chunk'larını erken atla!
    let mut heights = [0.0f32; PADDED_SIZE * PADDED_SIZE];
    let mut max_h = LANDSCAPE_WATER_Y_M;
    let mut min_h = f32::MAX;
    for lz in 0..PADDED_SIZE {
        let wz = base_z + (lz as f32 - 0.5) * voxel_m;
        for lx in 0..PADDED_SIZE {
            let wx = base_x + (lx as f32 - 0.5) * voxel_m;
            // Orta-uzak LOD 3..4 (1..2 m) bloklarında 3-noktalı alan ortalaması, uzak LOD 5..9'da hızlı tek nokta
            let h = if (0.99..=2.5).contains(&voxel_m) {
                let r = voxel_m * 0.32;
                (sample_landscape_height_m(wx, wz, seed)
                    + sample_landscape_height_m(wx + r, wz, seed)
                    + sample_landscape_height_m(wx, wz + r, seed))
                    / 3.0
            } else {
                sample_landscape_height_m(wx, wz, seed)
            };
            heights[lx + lz * PADDED_SIZE] = h;
            if h > max_h {
                max_h = h;
            }
            if h < min_h {
                min_h = h;
            }
        }
    }

    let sky_margin = if ENABLE_FLORA_AND_TREES && voxel_m <= 2.1 {
        20.0
    } else {
        voxel_m * 2.0
    };
    // Tamamen gökyüzünde (hava) VEYA tamamen yerin altında gömülü (sıfır dış yüz -> 5x hızlı akış!)
    if base_y > max_h + sky_margin {
        return chunk;
    }
    let caves_enabled = voxel_m <= 1.05;
    if base_y + chunk_m < min_h - voxel_m * 2.5
        && (!caves_enabled || !chunk_has_potential_cave(base_x, base_y, base_z, chunk_m, max_h, seed))
    {
        return if fill_underground_stone {
            PaddedChunk::new_filled(material::STONE)
        } else {
            chunk
        };
    }

    let flora_on = ENABLE_FLORA_AND_TREES && detail_flora;

    // 2. Saf arazi, kaya katmanları, sahil, su ve 3B mağaralar/kristal grottolar
    for lz in 0..PADDED_SIZE {
        let wz = base_z + (lz as f32 - 0.5) * voxel_m;
        for lx in 0..PADDED_SIZE {
            let wx = base_x + (lx as f32 - 0.5) * voxel_m;
            let surf_h = heights[lx + lz * PADDED_SIZE];

            // Yerel eğim (dik uçurumlarda çimen yerine katmanlı kaya çıkar!)
            let hx = heights[lx.min(PADDED_SIZE - 2) + 1 + lz * PADDED_SIZE];
            let hz = heights[lx + (lz.min(PADDED_SIZE - 2) + 1) * PADDED_SIZE];
            let slope = ((hx - surf_h).abs() + (hz - surf_h).abs()) / voxel_m;

            let _ = flora_on;
            let (abs_lat_c, temp_c, moist_c, _) = sample_planet_climate(wx, wz, surf_h, seed);
            let is_desert_c = moist_c < 0.24 && temp_c > 0.56;
            let is_polar_ice_c = abs_lat_c > 0.968;

            for ly in 0..PADDED_SIZE {
                let wy = base_y + (ly as f32 - 0.5) * voxel_m;
                if wy <= surf_h {
                    if caves_enabled {
                        if let Some(cave_mat) =
                            sample_cave_override(wx, wy, wz, surf_h, slope, seed)
                        {
                            if cave_mat != material::AIR {
                                chunk.set(lx, ly, lz, cave_mat);
                            }
                            continue;
                        }
                    }
                    let depth = surf_h - wy;
                    let mat = if temp_c < 0.09 && slope < 1.85 && depth < 3.5 {
                        material::SNOW
                    } else if (is_desert_c || surf_h < LANDSCAPE_WATER_Y_M + 2.8)
                        && slope < 1.35
                        && depth < 2.4
                    {
                        // Subtropikal çöller ve sıcak kıyı kumsalları
                        material::SAND
                    } else if slope > 1.35 || surf_h > 460.0 || depth > 2.2 {
                        material::STONE
                    } else if depth < voxel_m * 1.4 {
                        material::GRASS
                    } else {
                        material::DIRT
                    };
                    chunk.set(lx, ly, lz, mat);
                } else if wy <= LANDSCAPE_WATER_Y_M {
                    if is_polar_ice_c && wy > LANDSCAPE_WATER_Y_M - 1.2 {
                        // Kutup deniz buzu tabakası (Arktik / Antarktika buz kütlesi)
                        chunk.set(lx, ly, lz, material::SNOW);
                    } else {
                        chunk.set(lx, ly, lz, material::WATER);
                    }
                }
            }
        }
    }

    // 3. VoxelPrefab Ağaçlar (Çam, Meşe, Kaktüs) ve Kaya Kütleleri (LOD 0..4'e kadar kesintisiz silüet!)
    if ENABLE_FLORA_AND_TREES && voxel_m <= 2.1 {
        #[derive(Clone, Copy)]
        enum VoxelPrefab {
            Pine,
            Oak,
            Cactus,
            Boulder,
        }

        let cell_m = 8.5f32;
        let min_tcx = ((base_x - 6.5) / cell_m).floor() as i32;
        let max_tcx = ((base_x + chunk_m + 6.5) / cell_m).floor() as i32;
        let min_tcz = ((base_z - 6.5) / cell_m).floor() as i32;
        let max_tcz = ((base_z + chunk_m + 6.5) / cell_m).floor() as i32;

        for tcz in min_tcz..=max_tcz {
            for tcx in min_tcx..=max_tcx {
                let h0 = hash2_seed(tcx, tcz, seed ^ 0x7777);
                if h0 < 0.36 {
                    continue;
                }
                let jx = hash2_seed(tcx, tcz, seed ^ 0x8888) * 5.0 - 2.5;
                let jz = hash2_seed(tcx, tcz, seed ^ 0x9999) * 5.0 - 2.5;
                let tx = (tcx as f32 + 0.5) * cell_m + jx;
                let tz = (tcz as f32 + 0.5) * cell_m + jz;

                // Doğuş noktasını (0, 0) açık bırak
                if (tx * tx + tz * tz).sqrt() < 7.0 {
                    continue;
                }

                let ty = sample_landscape_height_m(tx, tz, seed);
                if ty < LANDSCAPE_WATER_Y_M + 1.2 || ty > 1020.0 {
                    continue;
                }
                let (lat_t, temp_t, moist_t, _) = sample_planet_climate(tx, tz, ty, seed);
                let biome = crate::biome_gen::classify_biome(lat_t, temp_t, moist_t);

                // Hücrelerin ~%20'sinde biyom dekorasyon objesi (mantar, kamp ateşi, harabe, çöl anıtı, buz dikiti)
                if h0 < 0.56 {
                    let h_prop = hash2_seed(tcx, tcz, seed ^ 0x3D91);
                    if let Some(prop) = crate::biome_gen::pick_biome_prop(biome, h_prop) {
                        if base_y <= ty + prop.max_height_m() + 0.5 && base_y + chunk_m >= ty - 0.5
                        {
                            let yaw = hash2_seed(tcx, tcz, seed ^ 0xB412) * std::f32::consts::TAU;
                            crate::biome_gen::stamp_biome_prop(
                                &mut chunk, prop, tx, ty, tz, base_x, base_y, base_z, voxel_m,
                                yaw,
                            );
                        }
                    }
                    continue;
                }

                let tree_seed = seed
                    ^ ((tcx as i64 as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15))
                    ^ ((tcz as i64 as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9));

                if biome == crate::biome_gen::BiomeId::TemperateForest {
                    let h_feat = hash2_seed(tcx, tcz, seed ^ 0x4F1B);
                    let feat = crate::biome_gen::pick_temperate_feature(h_feat);
                    let proc_kind = match feat {
                        crate::biome_gen::ForestFeature::Oak => {
                            Some(crate::procedural_trees::ProcTreeKind::Oak)
                        }
                        crate::biome_gen::ForestFeature::Birch => {
                            Some(crate::procedural_trees::ProcTreeKind::Birch)
                        }
                        crate::biome_gen::ForestFeature::AutumnOak => {
                            Some(crate::procedural_trees::ProcTreeKind::AutumnOak)
                        }
                        crate::biome_gen::ForestFeature::WeepingWillow => {
                            Some(crate::procedural_trees::ProcTreeKind::WeepingWillow)
                        }
                        _ => None,
                    };
                    if let Some(pk) = proc_kind {
                        let skel =
                            crate::procedural_trees::build_tree_skeleton(pk, tree_seed, voxel_m);
                        if base_y <= ty + skel.total_height + 1.0 && base_y + chunk_m >= ty - 0.5
                        {
                            crate::procedural_trees::stamp_procedural_tree(
                                &mut chunk,
                                &skel,
                                tx,
                                ty,
                                tz,
                                base_x,
                                base_y,
                                base_z,
                                voxel_m,
                                tcx.wrapping_mul(17) ^ tcz.wrapping_mul(31),
                            );
                        }
                        continue;
                    } else {
                        let feat_h = match feat {
                            crate::biome_gen::ForestFeature::FallenLog => 1.2,
                            _ => 1.3 + hash2_seed(tcx, tcz, seed ^ 0xAAAA) * 1.1,
                        };
                        if base_y <= ty + feat_h + 1.5 && base_y + chunk_m >= ty - 0.5 {
                            let max_r = 2.6f32;
                            let trunk_r = (0.28f32).max(voxel_m * 0.60);
                            let yaw = hash2_seed(tcx, tcz, seed ^ 0xCAFE) * std::f32::consts::TAU;
                            let lx0 = (((tx - max_r - base_x) / voxel_m).floor() as i32 + 1)
                                .clamp(0, PADDED_SIZE as i32 - 1) as usize;
                            let lx1 = (((tx + max_r - base_x) / voxel_m).ceil() as i32 + 1)
                                .clamp(0, PADDED_SIZE as i32 - 1) as usize;
                            let lz0 = (((tz - max_r - base_z) / voxel_m).floor() as i32 + 1)
                                .clamp(0, PADDED_SIZE as i32 - 1) as usize;
                            let lz1 = (((tz + max_r - base_z) / voxel_m).ceil() as i32 + 1)
                                .clamp(0, PADDED_SIZE as i32 - 1) as usize;
                            let ly0 = (((ty - base_y) / voxel_m).floor() as i32 + 1)
                                .clamp(0, PADDED_SIZE as i32 - 1) as usize;
                            let ly1 = (((ty + feat_h - base_y) / voxel_m).ceil() as i32 + 1)
                                .clamp(0, PADDED_SIZE as i32 - 1) as usize;
                            crate::biome_gen::stamp_temperate_feature(
                                &mut chunk, feat, tx, ty, tz, base_x, base_y, base_z, voxel_m,
                                feat_h, trunk_r, yaw, lx0, lx1, ly0, ly1, lz0, lz1,
                            );
                        }
                        continue;
                    }
                }

                let is_desert = moist_t < 0.24 && temp_t > 0.54;
                if h0 >= 0.65
                    && !is_desert
                    && matches!(
                        biome,
                        crate::biome_gen::BiomeId::Jungle
                            | crate::biome_gen::BiomeId::Savanna
                            | crate::biome_gen::BiomeId::Taiga
                    )
                {
                    let pk = match biome {
                        crate::biome_gen::BiomeId::Jungle => {
                            if hash2_seed(tcx, tcz, seed ^ 0x4F1B) < 0.72 {
                                crate::procedural_trees::ProcTreeKind::Jungle
                            } else {
                                crate::procedural_trees::ProcTreeKind::WeepingWillow
                            }
                        }
                        crate::biome_gen::BiomeId::Savanna => {
                            crate::procedural_trees::ProcTreeKind::Acacia
                        }
                        crate::biome_gen::BiomeId::Taiga => {
                            if hash2_seed(tcx, tcz, seed ^ 0x4F1B) < 0.24 {
                                crate::procedural_trees::ProcTreeKind::Birch
                            } else {
                                crate::procedural_trees::ProcTreeKind::Pine
                            }
                        }
                        _ => unreachable!(),
                    };
                    let skel =
                        crate::procedural_trees::build_tree_skeleton(pk, tree_seed, voxel_m);
                    if base_y <= ty + skel.total_height + 1.0 && base_y + chunk_m >= ty - 0.5 {
                        crate::procedural_trees::stamp_procedural_tree(
                            &mut chunk,
                            &skel,
                            tx,
                            ty,
                            tz,
                            base_x,
                            base_y,
                            base_z,
                            voxel_m,
                            tcx.wrapping_mul(23) ^ tcz.wrapping_mul(37),
                        );
                    }
                    continue;
                }

                let prefab = if h0 < 0.65 && (ty > 380.0 || temp_t < 0.25 || is_desert) {
                    VoxelPrefab::Boulder
                } else if is_desert {
                    if h0 < 0.86 {
                        continue;
                    }
                    VoxelPrefab::Cactus
                } else if temp_t < 0.14 {
                    continue;
                } else if temp_t < 0.38 || ty > 420.0 {
                    VoxelPrefab::Pine
                } else if hash2_seed(tcx, tcz, seed ^ 0xBEEF) < 0.35 {
                    VoxelPrefab::Pine
                } else {
                    VoxelPrefab::Oak
                };

                let tree_h = match prefab {
                    VoxelPrefab::Boulder => 1.2 + hash2_seed(tcx, tcz, seed ^ 0xAAAA) * 1.4,
                    VoxelPrefab::Cactus => 2.8 + hash2_seed(tcx, tcz, seed ^ 0xAAAA) * 1.6,
                    VoxelPrefab::Oak => {
                        let skel = crate::procedural_trees::build_tree_skeleton(
                            crate::procedural_trees::ProcTreeKind::Oak,
                            tree_seed,
                            voxel_m,
                        );
                        if base_y <= ty + skel.total_height + 1.0 && base_y + chunk_m >= ty - 0.5 {
                            crate::procedural_trees::stamp_procedural_tree(
                                &mut chunk,
                                &skel,
                                tx,
                                ty,
                                tz,
                                base_x,
                                base_y,
                                base_z,
                                voxel_m,
                                tcx.wrapping_mul(17) ^ tcz.wrapping_mul(31),
                            );
                        }
                        continue;
                    }
                    VoxelPrefab::Pine => {
                        let skel = crate::procedural_trees::build_tree_skeleton(
                            crate::procedural_trees::ProcTreeKind::Pine,
                            tree_seed,
                            voxel_m,
                        );
                        if base_y <= ty + skel.total_height + 1.0 && base_y + chunk_m >= ty - 0.5 {
                            crate::procedural_trees::stamp_procedural_tree(
                                &mut chunk,
                                &skel,
                                tx,
                                ty,
                                tz,
                                base_x,
                                base_y,
                                base_z,
                                voxel_m,
                                tcx.wrapping_mul(19) ^ tcz.wrapping_mul(29),
                            );
                        }
                        continue;
                    }
                };
                if base_y > ty + tree_h + 1.5 || base_y + chunk_m < ty - 0.5 {
                    continue;
                }

                let trunk_r = (0.28f32).max(voxel_m * 0.60);
                let max_canopy_r = match prefab {
                    VoxelPrefab::Boulder => 1.4,
                    VoxelPrefab::Cactus => 0.9,
                    VoxelPrefab::Oak | VoxelPrefab::Pine => unreachable!(),
                };

                let lx0 = (((tx - max_canopy_r - base_x) / voxel_m).floor() as i32 + 1)
                    .clamp(0, PADDED_SIZE as i32 - 1) as usize;
                let lx1 = (((tx + max_canopy_r - base_x) / voxel_m).ceil() as i32 + 1)
                    .clamp(0, PADDED_SIZE as i32 - 1) as usize;
                let lz0 = (((tz - max_canopy_r - base_z) / voxel_m).floor() as i32 + 1)
                    .clamp(0, PADDED_SIZE as i32 - 1) as usize;
                let lz1 = (((tz + max_canopy_r - base_z) / voxel_m).ceil() as i32 + 1)
                    .clamp(0, PADDED_SIZE as i32 - 1) as usize;
                let ly0 = (((ty - base_y) / voxel_m).floor() as i32 + 1)
                    .clamp(0, PADDED_SIZE as i32 - 1) as usize;
                let ly1 = (((ty + tree_h - base_y) / voxel_m).ceil() as i32 + 1)
                    .clamp(0, PADDED_SIZE as i32 - 1) as usize;

                for lz in lz0..=lz1 {
                    let wz = base_z + (lz as f32 - 0.5) * voxel_m;
                    let dz = wz - tz;
                    for lx in lx0..=lx1 {
                        let wx = base_x + (lx as f32 - 0.5) * voxel_m;
                        let dx = wx - tx;
                        let dist_xz = (dx * dx + dz * dz).sqrt();
                        for ly in ly0..=ly1 {
                            let wy = base_y + (ly as f32 - 0.5) * voxel_m;
                            let rel_y = wy - ty;
                            if rel_y < 0.0 || rel_y > tree_h {
                                continue;
                            }
                            match prefab {
                                VoxelPrefab::Boulder => {
                                    let ry = rel_y / tree_h;
                                    let r_rock = max_canopy_r * (1.0 - ry * 0.72);
                                    if dist_xz <= r_rock && chunk.get(lx, ly, lz) == material::AIR {
                                        chunk.set(lx, ly, lz, material::STONE);
                                    }
                                }
                                VoxelPrefab::Cactus => {
                                    let in_stem = dist_xz <= trunk_r * 1.1;
                                    let in_arm_r = ((dx - 0.55).hypot(dz) <= trunk_r * 0.85 && rel_y > tree_h * 0.35 && rel_y < tree_h * 0.78)
                                        || (dz.abs() <= trunk_r * 0.85 && dx > 0.0 && dx < 0.55 && (rel_y - tree_h * 0.35).abs() < 0.25);
                                    let in_arm_l = ((dx + 0.52).hypot(dz) <= trunk_r * 0.85 && rel_y > tree_h * 0.45 && rel_y < tree_h * 0.85)
                                        || (dz.abs() <= trunk_r * 0.85 && dx < 0.0 && dx > -0.52 && (rel_y - tree_h * 0.45).abs() < 0.25);
                                    if (in_stem || in_arm_r || in_arm_l) && chunk.get(lx, ly, lz) == material::AIR {
                                        chunk.set(lx, ly, lz, material::LEAVES);
                                    }
                                }
                                VoxelPrefab::Oak | VoxelPrefab::Pine => unreachable!(),
                            }
                        }
                    }
                }
            }
        }
    }

    chunk
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_greedy_mesher_reduces_flat_slab_to_minimal_quads() {
        let mut chunk = PaddedChunk::new_empty();
        // 16x4x16 düz taş blok: ham 6-yüz = 1024 * 6 = 6144 dörtgen!
        // Greedy meshing bunu neredeyse 6 büyük yüze (~6..12 dörtgen) indirmelidir!
        for z in 1..=16 {
            for y in 1..=4 {
                for x in 1..=16 {
                    chunk.set(x, y, z, material::BASALT);
                }
            }
        }
        let mesh = greedy_mesh_chunk(&chunk, 0.0, MICRO_VOXEL_M);
        assert_eq!(mesh.naive_quad_count, 16 * 4 * 16 * 6);
        assert_eq!(mesh.greedy_quad_count, 6, "Duz dikdortgen prizma tam 6 greedy dortgene inmeli!");
        assert_eq!(mesh.indices.len(), 6 * 6);
    }

    #[test]
    fn test_greedy_mesher_landscape_compression_ratio() {
        let seed = 421337u64;
        let h = sample_landscape_height_m(2.0, 2.0, seed);
        let chunk_m = GREEDY_CHUNK_SIZE as f32 * MICRO_VOXEL_M;
        let cy = (h / chunk_m).floor() as i32;
        let chunk = generate_landscape_chunk(0, cy, 0, MICRO_VOXEL_M, seed, true);
        let mesh = greedy_mesh_chunk(&chunk, cy as f32 * chunk_m, MICRO_VOXEL_M);
        assert!(mesh.greedy_quad_count > 0);
        assert!(
            mesh.greedy_quad_count < mesh.culled_quad_count,
            "Greedy ({}) face-culled ({}) sayisindan kucuk olmali",
            mesh.greedy_quad_count,
            mesh.culled_quad_count
        );
    }

    #[test]
    fn test_caves_and_crystal_grottos_carve_underground() {
        // Yüksek arazi altında mağara ve kristal grotto üretiminin deterministik çalıştığını doğrula
        let seed = 421337u64;
        let mut carved_air = false;
        let mut found_crystal = false;
        for iz in 0..8 {
            for ix in 0..8 {
                let wx = 400.0 + ix as f32 * 18.0;
                let wz = 400.0 + iz as f32 * 18.0;
                let surf_h = 120.0;
                for iy in 0..16 {
                    let wy = 24.0 + iy as f32 * 3.0;
                    if let Some(mat) = sample_cave_override(wx, wy, wz, surf_h, 0.2, seed) {
                        if mat == material::AIR {
                            carved_air = true;
                        } else if mat == material::CRYSTAL {
                            found_crystal = true;
                        }
                    }
                }
            }
        }
        assert!(carved_air, "Yeraltinda en az bir magara boslugu oyulmali");
        assert!(found_crystal, "Magaralarda parlayan CRYSTAL kumesi uretilmeli");
        // Doğuş alanı (0, 0) yüzeye yakın oyulmamalı
        assert!(sample_cave_override(0.0, 66.0, 0.0, 72.0, 0.1, seed).is_none());
    }
}
