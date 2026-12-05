//! Binary Face-Culled Greedy Mesher ve Micro-Voxel Arazi Üreticisi.
//!
//! Referans Görsel 1 -> 2'deki optimizasyon mimarisi:
//! - Her `32x32x32` chunk, 1 voksel komşu kenarlıklı (`34x34x34`) olarak örneklenir (sıfır chunk çatlağı).
//! - 6 yönün tamamında `u64` bitmask ile iç yüzler tek bit işleminde elenir (`col & !(col >> 1)`).
//! - Aynı düzlemdeki eş malzeme + AO yüzleri 2B Greedy Meshing ile en büyük dikdörtgenlerde birleştirilir.
//! - Her köşe yalnızca **8 bayt** (`VoxelVertex`: `packed0: u32`, `color_rgba: u32`) yer kaplar.
//! - Aynı mesher hem yakın `12.5 cm` micro-voxel, hem orta `50 cm`, hem uzak `2.0 m` dağ LOD'larını üretir!

use bytemuck::{Pod, Zeroable};

use crate::material;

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
pub use crate::smooth_mesher::{smooth_mesh_chunk, smooth_terrain_enabled, use_smooth_for_lod};
pub use crate::terrain_noise::{
    sample_landscape_height_m, sample_planet_climate, seed_planet_offset,
};
use crate::terrain_noise::{
    chunk_has_potential_cave, hash2_seed, sample_cave_override,
};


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
pub(crate) fn material_color_rgba(mat: u8, world_y_m: f32, normal_id: u32) -> [u8; 4] {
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
