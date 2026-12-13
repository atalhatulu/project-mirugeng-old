//! Binary Face-Culled Greedy Mesher ve Micro-Voxel Arazi Üreticisi.
//!
//! Referans Görsel 1 -> 2'deki optimizasyon mimarisi:
//! - Her `32x32x32` chunk, 1 voksel komşu kenarlıklı (`34x34x34`) olarak örneklenir (sıfır chunk çatlağı).
//! - 6 yönün tamamında `u64` bitmask ile iç yüzler tek bit işleminde elenir (`col & !(col >> 1)`).
//! - Aynı düzlemdeki eş malzeme + AO yüzleri 2B Greedy Meshing ile en büyük dikdörtgenlerde birleştirilir.
//! - Her köşe yalnızca **8 bayt** (`VoxelVertex`: `packed0: u32`, `color_rgba: u32`) yer kaplar.
//! - Aynı mesher hem yakın `12.5 cm` micro-voxel, hem orta `50 cm`, hem uzak `2.0 m` dağ LOD'larını üretir!

use std::sync::atomic::{AtomicBool, Ordering};

use bytemuck::{Pod, Zeroable};

use crate::material;

static GREEDY_MESHING_ENABLED: AtomicBool = AtomicBool::new(true);

/// Runtime Greedy Meshing birleştirme durumunu döndürür (false = yalnızca iç yüz elemesi, 1x1 dörtgenler).
#[inline]
pub fn greedy_meshing_enabled() -> bool {
    GREEDY_MESHING_ENABLED.load(Ordering::Relaxed)
}

/// Runtime Greedy Meshing birleştirmesini açar/kapatır (Debug sekmesi için).
#[inline]
pub fn set_greedy_meshing_enabled(enabled: bool) {
    GREEDY_MESHING_ENABLED.store(enabled, Ordering::Relaxed);
}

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
    /// Sıkı yerel AABB alt köşesi (`origin`'e göre metre).
    pub local_aabb_min: [f32; 3],
    /// Sıkı yerel AABB üst köşesi (`origin`'e göre metre).
    pub local_aabb_max: [f32; 3],
    /// 6 eksen yönü (`0:+X, 1:-X, 2:+Y, 3:-Y, 4:+Z, 5:-Z`) için `indices` dilim uzunlukları.
    pub dir_index_counts: [u32; 6],
}

impl GreedyChunkMesh {
    pub fn is_empty(&self) -> bool {
        self.indices.is_empty() && self.water_indices.is_empty()
    }
}

/// Üretilen köşe ve su köşelerinden `origin`-bağıl sıkı yerel AABB sınırlarını hesaplar.
#[inline]
pub(crate) fn compute_local_aabb(
    vertices: &[VoxelVertex],
    water_vertices: &[VoxelVertex],
    voxel_m: f32,
) -> ([f32; 3], [f32; 3]) {
    if vertices.is_empty() && water_vertices.is_empty() {
        return ([0.0; 3], [0.0; 3]);
    }
    let y_step = smooth_y_step(voxel_m);
    let mut bmin = [f32::MAX; 3];
    let mut bmax = [f32::MIN; 3];
    for v in vertices.iter().chain(water_vertices.iter()) {
        let p = v.packed0;
        let (x, y, z) = if (p & 0x8000_0000) != 0 {
            let lx = (p & 0x3F) as f32 * voxel_m;
            let lz = ((p >> 6) & 0x3F) as f32 * voxel_m;
            let ly = ((p >> 12) & 0x7FF) as f32 * y_step;
            (lx, ly, lz)
        } else {
            let lx = (p & 0x3F) as f32 * voxel_m;
            let ly = ((p >> 6) & 0x3F) as f32 * voxel_m;
            let lz = ((p >> 12) & 0x3F) as f32 * voxel_m;
            (lx, ly, lz)
        };
        bmin[0] = bmin[0].min(x);
        bmin[1] = bmin[1].min(y);
        bmin[2] = bmin[2].min(z);
        bmax[0] = bmax[0].max(x);
        bmax[1] = bmax[1].max(y);
        bmax[2] = bmax[2].max(z);
    }
    (bmin, bmax)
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

/// Pürüzsüz (smooth) arazi köşeleri için 4-bit yüzey malzeme kodu (`rgba[3]` bit 4..7).
#[inline]
pub(crate) const fn smooth_mat_code(mat: u8) -> u8 {
    match mat {
        material::GRASS => 1,
        material::DIRT => 2,
        material::BASALT => 3,
        material::SAND => 4,
        material::WATER => 5,
        material::SNOW => 6,
        material::MOSS_STONE => 7,
        material::SAVANNA_GRASS => 8,
        material::TAIGA_GRASS => 9,
        material::TUNDRA_GROUND => 10,
        material::JUNGLE_GRASS => 11,
        material::RED_SANDSTONE => 12,
        material::WET_GRAVEL => 13,
        material::PACKED_ICE => 14,
        material::MOSS_TURF => 15,
        _ => 0, // STONE
    }
}

/// Malzeme + katman (strata) rengini `[R, G, B, flags]` olarak döndürür.
/// `flags`: bit 0 = water, bit 1 = emissive, bit 2 = foliage, bit 3 = smooth.
#[inline]
pub(crate) fn material_color_rgba(mat: u8, world_y_m: f32, normal_id: u32) -> [u8; 4] {
    match mat {
        material::GRASS => {
            if normal_id == 2 {
                [102, 134, 52, 0] // Güneşli sıcak zeytin-çayır yeşili
            } else {
                [88, 114, 46, 0]
            }
        }
        material::DIRT => [108, 82, 56, 0], // sıcak doğal orman toprağı
        material::STONE => {
            // Sıcak kireçtaşı / kumtaşı / eskitilmiş kaya katmanları (color_key ile %100 senkron 6 bant)
            let band = ((world_y_m * 0.09).floor() as i32).rem_euclid(6);
            match band {
                0 => [166, 158, 140, 0], // sıcak açık kireçtaşı
                1 => [148, 144, 134, 0], // yumuşak kaya grisi
                2 => [178, 168, 146, 0], // güneşli kumlu kireçtaşı
                3 => [138, 136, 128, 0], // gölgeli orta kaya
                4 => [168, 156, 136, 0], // sıcak eskitilmiş kumtaşı
                _ => [156, 150, 138, 0], // doğal nötr kireçtaşı
            }
        }
        material::BASALT => [84, 86, 92, 0],    // volkanik koyu bazalt
        material::SAND => [206, 186, 140, 0],   // sıcak altın kıyı/çöl kumu
        material::WOOD => [104, 74, 46, 0],     // sıcak ceviz/meşe kabuğu
        material::LEAVES => [84, 122, 44, 4],   // doğal güneşli zeytin yaprağı (bit2 = foliage)
        material::CRYSTAL => [255, 194, 72, 2], // bit1 = emissive
        material::WATER => [30, 142, 148, 1],   // bit0 = water (berrak turkuaz nehir/kıyı suyu)
        material::SNOW => [236, 242, 248, 0],
        // Ek bitki/çiçek ve biyom zemin kimlikleri (11..18)
        material::LIGHT_GRASS => [112, 144, 58, 4],   // zeminle uyumlu sıcak çimen tutamı
        material::RED_FLOWER => [226, 56, 52, 4],     // kırmızı çiçek
        material::YELLOW_FLOWER => [234, 186, 48, 4], // sarı çiçek
        material::PURPLE_FLOWER => [168, 86, 224, 4], // mor çiçek
        material::REED_LILY => [74, 132, 54, 4],      // gölet nilüferi / sazlık
        material::MOSS_TURF => {
            if normal_id == 2 {
                [102, 128, 44, 0]
            } else {
                [72, 88, 36, 0]
            }
        }
        material::VOLCANIC_SAND => [34, 38, 44, 0], // siyah volkanik kum
        material::WET_GRAVEL => [86, 90, 94, 0],    // ıslak kıyı/nehir çakılı
        material::BIRCH_WOOD => [216, 212, 202, 0],   // beyaz huş gövdesi
        material::BIRCH_LEAVES => [76, 146, 52, 4],   // taze bahar yeşili huş yaprağı
        material::AUTUMN_LEAVES => [186, 108, 34, 4], // sıcak sonbahar kehribar yaprağı
        material::CHERRY_LEAVES => [238, 152, 184, 4], // kiraz çiçeği pembe yaprağı (bit2 = foliage)
        material::MOSS_STONE => [88, 118, 62, 0],      // yosunlu orman taşı/kütüğü
        material::MUSHROOM_CAP => [182, 56, 48, 0],   // doğal kırmızı orman mantarı şapkası
        material::CAMPFIRE_EMBER => [255, 118, 28, 2], // parlayan kamp ateşi koru (emissive)
        material::SAVANNA_GRASS => {
            if normal_id == 2 {
                [146, 134, 58, 0] // sıcak altın-zeytin savan otu
            } else {
                [124, 114, 52, 0]
            }
        }
        material::TAIGA_GRASS => {
            if normal_id == 2 {
                [52, 86, 46, 0] // koyu boreal tayga zemini
            } else {
                [46, 76, 42, 0]
            }
        }
        material::TUNDRA_GROUND => {
            if normal_id == 2 {
                [104, 96, 74, 0] // arktik liken/permafrost zemini
            } else {
                [86, 80, 62, 0]
            }
        }
        material::JUNGLE_GRASS => {
            if normal_id == 2 {
                [86, 122, 46, 0] // güneşli gür orman zemini (koyu çamur yerine sıcak zeytin)
            } else {
                [74, 104, 42, 0]
            }
        }
        material::RED_SANDSTONE => [162, 96, 60, 0], // kızıl çöl/kanyon kumtaşı
        material::CACTUS => [66, 132, 54, 0],        // çöl kaktüsü (flags=0: yaprak rüzgarı yok!)
        material::ICE_CORE => [130, 214, 255, 2],    // soğuk mavi parlayan buz çekirdeği (emissive)
        material::PACKED_ICE => [176, 218, 244, 0],  // kutup deniz buzu / buzul kütlesi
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
    greedy_mesh_chunk_with_merge(chunk, origin_y_m, voxel_m, greedy_meshing_enabled())
}

/// Bir `PaddedChunk` içinden opsiyonel 2B Greedy Meshing birleştirmesi ile üçgen ağı üretir.
pub fn greedy_mesh_chunk_with_merge(
    chunk: &PaddedChunk,
    origin_y_m: f32,
    voxel_m: f32,
    merge: bool,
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
    let mut water_x = [[0u64; PADDED_SIZE]; PADDED_SIZE];
    let mut water_y = [[0u64; PADDED_SIZE]; PADDED_SIZE];
    let mut water_z = [[0u64; PADDED_SIZE]; PADDED_SIZE];
    let mut has_water = false;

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
                    water_x[y][z] |= 1u64 << x;
                    water_y[x][z] |= 1u64 << y;
                    water_z[x][y] |= 1u64 << z;
                    has_water = true;
                }
            }
        }
    }
    out.naive_quad_count = naive_solid_voxels * 6;
    if naive_solid_voxels == 0 && !has_water {
        return out;
    }

    // 32 iç bit maskesi (bit 1..=32)
    const INNER_MASK: u64 = ((1u64 << GREEDY_CHUNK_SIZE) - 1) << 1;

    // 2B greedy birleştirme anahtarı: (mat, strata_band, ao_4corners_packed)
    // 0 = boş / birleştirildi
    let mut mask = [0u32; GREEDY_CHUNK_SIZE * GREEDY_CHUNK_SIZE];
    let mut strata_colors = [[0u8; 4]; GREEDY_CHUNK_SIZE * GREEDY_CHUNK_SIZE];

    let allow_skirts = voxel_m <= 32.0;
    let skirt_depth: usize = if voxel_m >= 4.0 { 1 } else { 2 };

    // 6 yön: 0:+X, 1:-X, 2:+Y, 3:-Y, 4:+Z, 5:-Z
    for face_dir in 0..6u32 {
        let dir_start = out.indices.len();
        let axis = (face_dir / 2) as usize; // 0=X, 1=Y, 2=Z
        let is_pos = (face_dir & 1) == 0;

        // Her sütunun görünür yüz bitmask'ını yön başına 1 kez hesapla ve boş dilimleri tamamen atla
        let mut vis_cols = [0u64; GREEDY_CHUNK_SIZE * GREEDY_CHUNK_SIZE];
        let mut slice_active_mask = 0u64;
        let skirt_axis = allow_skirts && (axis == 0 || axis == 2);
        let skirt_bit = if is_pos {
            1u64 << GREEDY_CHUNK_SIZE
        } else {
            1u64 << 1
        };
        for v in 0..GREEDY_CHUNK_SIZE {
            let pv = v + 1;
            for u in 0..GREEDY_CHUNK_SIZE {
                let pu = u + 1;
                let col = match axis {
                    0 => cols_x[pu][pv],
                    1 => cols_y[pu][pv],
                    _ => cols_z[pu][pv],
                };
                let vis_bits = if is_pos {
                    col & !(col >> 1)
                } else {
                    col & !(col << 1)
                } & INNER_MASK;
                vis_cols[u + v * GREEDY_CHUNK_SIZE] = vis_bits;
                slice_active_mask |= vis_bits;
                if skirt_axis && (col & skirt_bit) != 0 {
                    slice_active_mask |= skirt_bit;
                }
            }
        }
        if slice_active_mask == 0 {
            continue;
        }

        // Her dilim (slice = 0..32) için görünür yüzleri bitmask'tan çıkar ve 2B greedy birleştir
        for slice in 0..GREEDY_CHUNK_SIZE {
            let p_slice = slice + 1;
            let slice_bit = 1u64 << p_slice;
            if (slice_active_mask & slice_bit) == 0 {
                continue;
            }
            let is_skirt_slice = skirt_axis
                && ((is_pos && slice == GREEDY_CHUNK_SIZE - 1) || (!is_pos && slice == 0));
            let mut any_in_slice = false;
            mask.fill(0);

            for v in 0..GREEDY_CHUNK_SIZE {
                let pv = v + 1;
                for u in 0..GREEDY_CHUNK_SIZE {
                    let pu = u + 1;
                    let is_visible = (vis_cols[u + v * GREEDY_CHUNK_SIZE] & slice_bit) != 0;

                    // LOD sınır dikişi eteği (skirt): LOD 0..8 dış ±X / ±Z kenarlarında yüzeye açık voksellerin
                    // altında (ve komşu sütun daha alçaksa dik düşüş boyunca) etek üret.
                    let n_slice = if is_pos { p_slice + 1 } else { p_slice - 1 };
                    let is_lod_skirt = !is_visible
                        && is_skirt_slice
                        && {
                            let col = match axis {
                                0 => cols_x[pu][pv],
                                _ => cols_z[pu][pv],
                            };
                            (col & slice_bit) != 0
                        }
                        && {
                            let (bx, by, bz, nx, nz) = if axis == 0 {
                                (p_slice, pu, pv, n_slice, pv)
                            } else {
                                (pu, pv, p_slice, pu, n_slice)
                            };
                            // Bitmask yalnızca geçerli 0..=33 (`PADDED_SIZE - 1`) bitleri içinde kontrol edilir;
                            // by == 31 / 32 iken bit 34+ her zaman 0 olduğundan sahte tavan duvarları üretilmez.
                            let max_above = (PADDED_SIZE - 1).saturating_sub(by);
                            let check_bits = max_above.min(skirt_depth);
                            let self_near_top = check_bits > 0 && {
                                let above_mask = ((1u64 << check_bits) - 1) << (by + 1);
                                (cols_y[bx][bz] & above_mask) != above_mask
                            };
                            let nbr_steep_near_top = if cols_y[bx][bz] != cols_y[nx][nz] {
                                let cliff_bits = max_above.min(6);
                                cliff_bits > 0 && {
                                    let above_mask = ((1u64 << cliff_bits) - 1) << (by + 1);
                                    (cols_y[nx][nz] & above_mask) != above_mask
                                }
                            } else {
                                false
                            };
                            // Mağara ağzı / ters çıkıntı (overhang) eteği: üstü katı ama altında
                            // `skirt_depth` voksel içinde hava bulunan dış ±X / ±Z dudaklarını da kapat.
                            let below_bits = by.min(skirt_depth);
                            let self_near_overhang = below_bits > 0 && {
                                let below_mask = ((1u64 << below_bits) - 1) << (by - below_bits);
                                (cols_y[bx][bz] & below_mask) != below_mask
                            };
                            self_near_top || nbr_steep_near_top || self_near_overhang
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
                    // Taş dışındaki malzemeler aynı renk olduğundan strata anahtarı 0; taşta 6-bant frekansı ile birebir eşleş
                    let color_key = if mat == material::STONE {
                        (((wy_m * 0.09).floor() as i32).rem_euclid(6) as u32) + 1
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
                    let mut h = 1;
                    if merge {
                        while u + w < GREEDY_CHUNK_SIZE
                            && mask[(u + w) + v * GREEDY_CHUNK_SIZE] == key
                        {
                            w += 1;
                        }

                        // Yükseklik (v boyunca) büyüt
                        'grow_h: while v + h < GREEDY_CHUNK_SIZE {
                            for k in 0..w {
                                if mask[(u + k) + (v + h) * GREEDY_CHUNK_SIZE] != key {
                                    break 'grow_h;
                                }
                            }
                            h += 1;
                        }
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
        out.dir_index_counts[face_dir as usize] = (out.indices.len() - dir_start) as u32;
    }

    // 3. Yansımalı sakin su yüzeyi (+Y üst yüzleri) ve şelale / yüksek akarsu dikey yan duvarları (±X, ±Z)
    // İç su-su ve su-opak yüzleri elenir; yalnızca `WATER` -> `AIR` sınırlarında 2B greedy birleştirilmiş yüz üretilir.
    if has_water {
        let mut wvis_cols = [0u64; GREEDY_CHUNK_SIZE * GREEDY_CHUNK_SIZE];
        let mut wmask = [0u32; GREEDY_CHUNK_SIZE * GREEDY_CHUNK_SIZE];

        for &face_dir in &[2u32, 0, 1, 4, 5] {
            let axis = (face_dir / 2) as usize; // 0=X, 1=Y, 2=Z
            let is_pos = (face_dir & 1) == 0;
            let mut water_active_mask = 0u64;

            for v in 0..GREEDY_CHUNK_SIZE {
                let pv = v + 1;
                for u in 0..GREEDY_CHUNK_SIZE {
                    let pu = u + 1;
                    let (col_w, col_o) = match axis {
                        0 => (water_x[pu][pv], cols_x[pu][pv]),
                        1 => (water_y[pu][pv], cols_y[pu][pv]),
                        _ => (water_z[pu][pv], cols_z[pu][pv]),
                    };
                    let vis_bits = if col_w != 0 {
                        let occupied = col_w | col_o;
                        let raw_vis = if is_pos {
                            col_w & !(occupied >> 1)
                        } else {
                            col_w & !(occupied << 1)
                        };
                        raw_vis & INNER_MASK
                    } else {
                        0
                    };
                    wvis_cols[u + v * GREEDY_CHUNK_SIZE] = vis_bits;
                    water_active_mask |= vis_bits;
                }
            }
            if water_active_mask == 0 {
                continue;
            }

            let rgba = material_color_rgba(material::WATER, LANDSCAPE_WATER_Y_M, face_dir);
            let flip_winding = match face_dir {
                0 | 3 | 4 => false, // +X, -Y, +Z
                _ => true,          // -X, +Y, -Z
            };

            for slice in 0..GREEDY_CHUNK_SIZE {
                let p_slice = slice + 1;
                let slice_bit = 1u64 << p_slice;
                if (water_active_mask & slice_bit) == 0 {
                    continue;
                }
                let mut any_w = false;
                wmask.fill(0);

                let n_slice = if is_pos { p_slice + 1 } else { p_slice - 1 };
                for v in 0..GREEDY_CHUNK_SIZE {
                    let pv = v + 1;
                    for u in 0..GREEDY_CHUNK_SIZE {
                        let pu = u + 1;
                        if (wvis_cols[u + v * GREEDY_CHUNK_SIZE] & slice_bit) != 0 {
                            let ao_pack = if face_dir == 2 {
                                // +Y su yüzeyinde üst komşu düzlemden kıyı/duvar AO hesapla (shore_damp + kıyı köpüğü için!)
                                let occ = |du: isize, dv: isize| -> bool {
                                    let nu = (pu as isize + du) as usize;
                                    let nv = (pv as isize + dv) as usize;
                                    is_opaque(chunk.get(nu, n_slice, nv))
                                };
                                let s_um = occ(-1, 0);
                                let s_up = occ(1, 0);
                                let s_vm = occ(0, -1);
                                let s_vp = occ(0, 1);
                                let ao00 = corner_ao(s_um, s_vm, occ(-1, -1));
                                let ao10 = corner_ao(s_up, s_vm, occ(1, -1));
                                let ao11 = corner_ao(s_up, s_vp, occ(1, 1));
                                let ao01 = corner_ao(s_um, s_vp, occ(-1, 1));
                                (ao00 as u32)
                                    | ((ao10 as u32) << 2)
                                    | ((ao11 as u32) << 4)
                                    | ((ao01 as u32) << 6)
                            } else {
                                0xFF
                            };
                            wmask[u + v * GREEDY_CHUNK_SIZE] = 1 | (ao_pack << 1);
                            any_w = true;
                            out.culled_quad_count += 1;
                        }
                    }
                }
                if !any_w {
                    continue;
                }

                let s_coord = (slice + if is_pos { 1 } else { 0 }) as u32;
                let make_pos = |uc: u32, vc: u32| -> (u32, u32, u32) {
                    match axis {
                        0 => (s_coord, uc, vc),
                        1 => (uc, s_coord, vc),
                        _ => (uc, vc, s_coord),
                    }
                };

                for v in 0..GREEDY_CHUNK_SIZE {
                    let mut u = 0;
                    while u < GREEDY_CHUNK_SIZE {
                        let key = wmask[u + v * GREEDY_CHUNK_SIZE];
                        if key == 0 {
                            u += 1;
                            continue;
                        }
                        let mut w = 1;
                        let mut h = 1;
                        if merge {
                            while u + w < GREEDY_CHUNK_SIZE
                                && wmask[(u + w) + v * GREEDY_CHUNK_SIZE] == key
                            {
                                w += 1;
                            }
                            'grow_wh: while v + h < GREEDY_CHUNK_SIZE {
                                for k in 0..w {
                                    if wmask[(u + k) + (v + h) * GREEDY_CHUNK_SIZE] != key {
                                        break 'grow_wh;
                                    }
                                }
                                h += 1;
                            }
                        }
                        for dv in 0..h {
                            for du in 0..w {
                                wmask[(u + du) + (v + dv) * GREEDY_CHUNK_SIZE] = 0;
                            }
                        }

                        let ao_pack = key >> 1;
                        let ao00 = ao_pack & 3;
                        let ao10 = (ao_pack >> 2) & 3;
                        let ao11 = (ao_pack >> 4) & 3;
                        let ao01 = (ao_pack >> 6) & 3;

                        let u0 = u as u32;
                        let u1 = (u + w) as u32;
                        let v0 = v as u32;
                        let v1 = (v + h) as u32;
                        let p00 = make_pos(u0, v0);
                        let p10 = make_pos(u1, v0);
                        let p11 = make_pos(u1, v1);
                        let p01 = make_pos(u0, v1);

                        let base = out.water_vertices.len() as u32;
                        out.water_vertices.push(VoxelVertex::pack(
                            p00.0,
                            p00.1,
                            p00.2,
                            face_dir,
                            ao00,
                            material::WATER as u32,
                            rgba,
                        ));
                        out.water_vertices.push(VoxelVertex::pack(
                            p10.0,
                            p10.1,
                            p10.2,
                            face_dir,
                            ao10,
                            material::WATER as u32,
                            rgba,
                        ));
                        out.water_vertices.push(VoxelVertex::pack(
                            p11.0,
                            p11.1,
                            p11.2,
                            face_dir,
                            ao11,
                            material::WATER as u32,
                            rgba,
                        ));
                        out.water_vertices.push(VoxelVertex::pack(
                            p01.0,
                            p01.1,
                            p01.2,
                            face_dir,
                            ao01,
                            material::WATER as u32,
                            rgba,
                        ));
                        let flip_ao = (ao00 + ao11) < (ao10 + ao01);
                        if !flip_winding {
                            if !flip_ao {
                                out.water_indices.extend_from_slice(&[
                                    base,
                                    base + 1,
                                    base + 2,
                                    base,
                                    base + 2,
                                    base + 3,
                                ]);
                            } else {
                                out.water_indices.extend_from_slice(&[
                                    base + 1,
                                    base + 2,
                                    base + 3,
                                    base + 1,
                                    base + 3,
                                    base,
                                ]);
                            }
                        } else if !flip_ao {
                            out.water_indices.extend_from_slice(&[
                                base,
                                base + 2,
                                base + 1,
                                base,
                                base + 3,
                                base + 2,
                            ]);
                        } else {
                            out.water_indices.extend_from_slice(&[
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
    }

    let (bmin, bmax) = compute_local_aabb(&out.vertices, &out.water_vertices, voxel_m);
    out.local_aabb_min = bmin;
    out.local_aabb_max = bmax;
    out
}


pub use crate::terrain_gen::{generate_landscape_chunk, generate_landscape_chunk_ex};


#[cfg(test)]
mod tests {
    use super::*;
    use crate::terrain_noise::sample_cave_override;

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
        assert_eq!(mesh.dir_index_counts.iter().sum::<u32>(), mesh.indices.len() as u32);
        assert_eq!(mesh.dir_index_counts, [6, 6, 6, 6, 6, 6]);
        assert_eq!(mesh.local_aabb_min, [0.0, 0.0, 0.0]);
        assert_eq!(
            mesh.local_aabb_max,
            [16.0 * MICRO_VOXEL_M, 4.0 * MICRO_VOXEL_M, 16.0 * MICRO_VOXEL_M]
        );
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
        assert_eq!(mesh.dir_index_counts.iter().sum::<u32>(), mesh.indices.len() as u32);
        for axis in 0..3 {
            assert!(mesh.local_aabb_min[axis] <= mesh.local_aabb_max[axis]);
            assert!(mesh.local_aabb_min[axis] >= 0.0);
            assert!(mesh.local_aabb_max[axis] <= chunk_m + 1e-4);
        }
    }

    #[test]
    fn test_lod_skirt_no_fake_top_edge_walls_on_solid_chunk() {
        // ly = 0..=33 tamamen katı chunk: üstte (34+) bitler 0 olsa bile sahte is_lod_skirt duvarı üretmemeli
        let solid = PaddedChunk::new_filled(material::STONE);
        for &vox_m in &[0.25f32, 0.5, 2.0, 8.0, 16.0, 64.0] {
            let mesh = greedy_mesh_chunk(&solid, 0.0, vox_m);
            assert!(
                mesh.is_empty(),
                "Tamamen kati chunk (voxel_m={vox_m}) sahte ust kenar duvari uretmemeli, indices={}",
                mesh.indices.len()
            );
        }

        // Yüzeyi ly = 20'de biten yatay düzlemde:
        // - voxel_m = 0.5 (LOD 2) yalnızca en fazla 2 katman (ly=19..=20) etek üretmeli
        // - voxel_m = 64.0 (LOD 9) hiç etek üretmemeli (yalnızca +Y üst yüzü)
        let mut flat = PaddedChunk::new_empty();
        for z in 0..PADDED_SIZE {
            for y in 0..=20 {
                for x in 0..PADDED_SIZE {
                    flat.set(x, y, z, material::STONE);
                }
            }
        }
        let mesh_lod2 = greedy_mesh_chunk(&flat, 0.0, 0.5);
        assert_eq!(mesh_lod2.dir_index_counts[2], 6); // +Y üst yüzü
        assert_eq!(mesh_lod2.dir_index_counts[3], 0); // -Y alt yüzü yok
        assert!(mesh_lod2.local_aabb_min[1] >= 18.0 * 0.5 - 1e-4); // en fazla 2 voksel aşağı (y=18..20)
        assert_eq!(mesh_lod2.local_aabb_max[1], 20.0 * 0.5);

        let mesh_lod9 = greedy_mesh_chunk(&flat, 0.0, 64.0);
        assert_eq!(mesh_lod9.dir_index_counts, [0, 0, 6, 0, 0, 0]);
        assert_eq!(mesh_lod9.local_aabb_min[1], 20.0 * 64.0);
        assert_eq!(mesh_lod9.local_aabb_max[1], 20.0 * 64.0);
    }

    #[test]
    fn test_tight_local_aabb_greedy_and_smooth() {
        let mut chunk = PaddedChunk::new_empty();
        for z in 8..=14 {
            for y in 3..=6 {
                for x in 4..=10 {
                    chunk.set(x, y, z, material::DIRT);
                }
            }
        }
        let vox_m = 0.25f32;
        let mesh = greedy_mesh_chunk(&chunk, 0.0, vox_m);
        assert_eq!(mesh.dir_index_counts.iter().sum::<u32>(), mesh.indices.len() as u32);
        assert_eq!(mesh.local_aabb_min, [3.0 * vox_m, 2.0 * vox_m, 7.0 * vox_m]);
        assert_eq!(mesh.local_aabb_max, [10.0 * vox_m, 6.0 * vox_m, 14.0 * vox_m]);

        let smooth = smooth_mesh_chunk(0, 0, 0, 2.0, 421337);
        assert!(!smooth.is_empty());
        assert_eq!(smooth.dir_index_counts, [0; 6]);
        assert_eq!(smooth.local_aabb_min[0], 0.0);
        assert_eq!(smooth.local_aabb_min[2], 0.0);
        assert_eq!(smooth.local_aabb_max[0], 32.0 * 2.0);
        assert_eq!(smooth.local_aabb_max[2], 32.0 * 2.0);
        assert!(smooth.local_aabb_max[1] >= smooth.local_aabb_min[1]);
        assert!(smooth.local_aabb_max[1] < 500.0);
    }

    #[test]
    fn test_surface_mode_suppresses_buried_caves() {
        let seed = 421337u64;
        // Yüksek arazi altında gömülü LOD 1 (0.25 m) ve LOD 0 (0.125 m) chunk'ları caves_allowed=false iken boş (gömülü) dönmeli
        let wx = 400.0f32;
        let wz = 400.0f32;
        let h = sample_landscape_height_m(wx, wz, seed);
        let span1 = GREEDY_CHUNK_SIZE as f32 * 0.25;
        let cx1 = (wx / span1).floor() as i32;
        let cz1 = (wz / span1).floor() as i32;
        let cy1 = ((h - 32.0) / span1).floor() as i32;
        let buried_lod1 = generate_landscape_chunk_ex(cx1, cy1, cz1, 0.25, seed, false, false, false);
        let mesh1 = greedy_mesh_chunk(&buried_lod1, cy1 as f32 * span1, 0.25);
        assert!(
            mesh1.is_empty(),
            "Yuzey modunda (caves_allowed=false) gomulu LOD 1 magara boslugu oyulmamali"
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

    #[test]
    fn test_material_flags_and_stone_band_merging() {
        assert_eq!(material_color_rgba(material::CACTUS, 70.0, 2)[3] & 4, 0);
        assert_eq!(material_color_rgba(material::CHERRY_LEAVES, 70.0, 2), [238, 152, 184, 4]);
        assert_eq!(material_color_rgba(material::ICE_CORE, 70.0, 2)[3] & 2, 2);
        assert_eq!(material_color_rgba(material::WATER, 64.0, 2)[3] & 1, 1);

        // Tek taş bandı içinde (y = 0..8 m, band 0: [0, 11.11m)) greedy mesher tek birleşik quad üretmeli
        let mut chunk = PaddedChunk::new_empty();
        for z in 1..=8 {
            for y in 1..=16 {
                for x in 1..=8 {
                    chunk.set(x, y, z, material::STONE);
                }
            }
        }
        let mesh = greedy_mesh_chunk(&chunk, 0.0, MICRO_VOXEL_M);
        assert_eq!(mesh.greedy_quad_count, 6);
        let mat_in_packed = (mesh.vertices[0].packed0 >> 23) & 0xFF;
        assert_eq!(mat_in_packed, material::STONE as u32);
    }

    #[test]
    fn test_water_side_faces_emit_on_air_and_cull_internal_water_and_solid() {
        // 4x6x4 şelale sütunu: etrafı tamamen hava -> +Y üst yüzü + 4 dikey yan yüz (+X, -X, +Z, -Z) = 5 greedy quad!
        let mut column = PaddedChunk::new_empty();
        for z in 5..=8 {
            for y in 2..=7 {
                for x in 5..=8 {
                    column.set(x, y, z, material::WATER);
                }
            }
        }
        let mesh = greedy_mesh_chunk(&column, 0.0, MICRO_VOXEL_M);
        assert_eq!(
            mesh.water_indices.len(),
            5 * 6,
            "Su sutunu 1 ust (+Y) + 4 yan (+X,-X,+Z,-Z) olmak uzere tam 5 greedy quad uretmeli"
        );
        let mut normal_counts = [0usize; 6];
        for v in mesh.water_vertices.chunks_exact(4) {
            let nid = ((v[0].packed0 >> 18) & 0x7) as usize;
            normal_counts[nid] += 1;
        }
        assert_eq!(normal_counts[0], 1, "+X selale yan yuzu uretilmeli");
        assert_eq!(normal_counts[1], 1, "-X selale yan yuzu uretilmeli");
        assert_eq!(normal_counts[2], 1, "+Y su ust yuzu uretilmeli");
        assert_eq!(normal_counts[3], 0, "-Y alt yuz uretilmemeli");
        assert_eq!(normal_counts[4], 1, "+Z selale yan yuzu uretilmeli");
        assert_eq!(normal_counts[5], 1, "-Z selale yan yuzu uretilmeli");

        // Tamamen su ile dolu 34x34x34 tabaka (y = 0..=8): iç su-su yan yüzleri tamamen elenmeli, yalnızca +Y üst yüzü kalmalı
        let mut flat_ocean = PaddedChunk::new_empty();
        for z in 0..PADDED_SIZE {
            for y in 0..=8 {
                for x in 0..PADDED_SIZE {
                    flat_ocean.set(x, y, z, material::WATER);
                }
            }
        }
        let ocean_mesh = greedy_mesh_chunk(&flat_ocean, 0.0, MICRO_VOXEL_M);
        assert_eq!(
            ocean_mesh.water_indices.len(),
            6,
            "Duz okyanusta ic su-su yan yuzleri elenmeli, yalnizca 1 (+Y) ust quad kalmali"
        );
        let nid = (ocean_mesh.water_vertices[0].packed0 >> 18) & 0x7;
        assert_eq!(nid, 2);

        // Taş duvarla çevrili su havuzu: taşla komşu yan yüzler elenmeli, yalnızca +Y üst yüzü üretilmeli
        let mut pool = PaddedChunk::new_empty();
        for z in 4..=9 {
            for y in 2..=6 {
                for x in 4..=9 {
                    let is_wall = x == 4 || x == 9 || z == 4 || z == 9;
                    pool.set(x, y, z, if is_wall { material::STONE } else { material::WATER });
                }
            }
        }
        let pool_mesh = greedy_mesh_chunk(&pool, 0.0, MICRO_VOXEL_M);
        assert_eq!(
            pool_mesh.water_indices.len(),
            6,
            "Tas duvarla cevrili su havuzunda opak duvara bakan su yan yuzleri elenmeli"
        );
    }

    #[test]
    fn test_steep_cliff_lod_skirt_seals_drop_and_stone_colors_are_readable() {
        // Dik uçurum sınırı: x=32 yüksekliği y=26, komşu padding x=33 yüksekliği y=21.
        // Coarser LOD komşusu daha da alçak olabileceğinden x=33'ün üst katmanları altında etek üretilmeli!
        let mut cliff = PaddedChunk::new_empty();
        for z in 0..PADDED_SIZE {
            for x in 0..PADDED_SIZE {
                let top_y = if x <= 32 { 26 } else { 21 };
                for y in 0..=top_y {
                    cliff.set(x, y, z, material::STONE);
                }
            }
        }
        for &vox_m in &[0.125f32, 0.5, 4.0] {
            let mesh = greedy_mesh_chunk(&cliff, 0.0, vox_m);
            // +X yönünde (face_dir=0) sadece 22..26 değil, 21 altı etek yüzleri de üretilmiş olmalı
            assert!(
                mesh.dir_index_counts[0] > 0,
                "vox_m={vox_m} dik ucurum +X yuzleri uretilmeli"
            );
            // En düşük +X yüzü y <= 20*vox_m seviyesine kadar inmiş olmalı (skirt y=21 altına uzanır)
            let mut min_px_y = f32::MAX;
            for i in &mesh.indices[..mesh.dir_index_counts[0] as usize] {
                let v = mesh.vertices[*i as usize];
                let ly = ((v.packed0 >> 6) & 0x3F) as f32 * vox_m;
                min_px_y = min_px_y.min(ly);
            }
            assert!(
                min_px_y <= 20.0 * vox_m + 1e-4,
                "vox_m={vox_m} dik ucurum etegi komsu y=21 altini da ortmeli: min_px_y={min_px_y}, limit={}",
                20.0 * vox_m
            );
        }

        // Kaya renklerinin kömür-siyah olmadığını ve 6 strata bandında okunabilir orta-açık tonlar verdiğini doğrula
        let mut lumas = Vec::new();
        for band in 0..6 {
            let y_m = band as f32 / 0.09 + 1.0;
            let [r, g, b, _] = material_color_rgba(material::STONE, y_m, 0);
            let avg = (r as u32 + g as u32 + b as u32) / 3;
            assert!(
                avg >= 115 && avg <= 165,
                "STONE band {band} orta-acik okunabilir tonda olmali: [{r}, {g}, {b}]"
            );
            lumas.push(avg);
        }
        let min_l = *lumas.iter().min().unwrap();
        let max_l = *lumas.iter().max().unwrap();
        assert!(max_l - min_l >= 16, "STONE strata bantlari belirgin varyasyona sahip olmali");

        let [br, bg, bb, _] = material_color_rgba(material::BASALT, 80.0, 0);
        assert!(
            (br as u32 + bg as u32 + bb as u32) / 3 >= 80,
            "BASALT zifiri siyah olmamali: [{br}, {bg}, {bb}]"
        );
    }

    #[test]
    fn test_water_shoreline_computes_low_ao_against_rising_bank() {
        // y=4 seviyesinde su, x=10'da y=5..7 yükselen taş kıyı duvarı: su kenarı köşesi AO < 3 olmalı
        let mut shore = PaddedChunk::new_empty();
        for z in 4..=12 {
            for x in 4..=12 {
                if x >= 10 {
                    for y in 1..=7 {
                        shore.set(x, y, z, material::STONE);
                    }
                } else {
                    for y in 1..=3 {
                        shore.set(x, y, z, material::STONE);
                    }
                    shore.set(x, 4, z, material::WATER);
                }
            }
        }
        let mesh = greedy_mesh_chunk(&shore, 0.0, MICRO_VOXEL_M);
        let mut has_low_ao = false;
        let mut has_full_ao = false;
        for v in &mesh.water_vertices {
            let nid = (v.packed0 >> 18) & 0x7;
            if nid == 2 {
                let ao = (v.packed0 >> 21) & 0x3;
                if ao < 3 {
                    has_low_ao = true;
                } else {
                    has_full_ao = true;
                }
            }
        }
        assert!(has_low_ao, "Yukselen kiyiya degen su kosesi ao < 3 almali");
        assert!(has_full_ao, "Acik su kosesi ao == 3 almali");
    }

    #[test]
    fn test_overhang_cave_mouth_lod0_lod1_seam_crack_ratio() {
        // Mağara ağzı ters çıkıntısı (overhang) sahnesi:
        // Üst katman tamamen katı tavan (y >= ceiling(x, z)), alt kısım açık mağara boşluğu.
        // Eğimli tavan sınırı x = 4.0 m'de L0 (0.125 m) ile L1 (0.25 m) arasında dikey kuantizasyon
        // farkı oluşturur.
        let ceiling_y_m = |wx: f32, wz: f32| -> f32 {
            1.85 + 0.35 * (wz * 0.7).sin().abs() + (wx - 4.0) * 0.28
        };

        let mut l0 = PaddedChunk::new_empty();
        for pz in 0..PADDED_SIZE {
            let wz = (pz as f32 - 0.5) * 0.125;
            for px in 0..PADDED_SIZE {
                let wx = (px as f32 - 0.5) * 0.125;
                let cy = ceiling_y_m(wx, wz);
                for py in 0..PADDED_SIZE {
                    let wy = (py as f32 - 0.5) * 0.125;
                    if wy >= cy {
                        l0.set(px, py, pz, material::STONE);
                    }
                }
            }
        }

        // x = 4.0 m sınırında L0 (+X yüzü, px=32) mesh'ini ör ve sınır düzlemindeki (x = 4.0 m)
        // kaplanan (ly, lz) 0.125 m hücrelerini işaretle.
        let mesh_l0 = greedy_mesh_chunk(&l0, 0.0, 0.125);
        let mut sealed_px = [[false; GREEDY_CHUNK_SIZE]; GREEDY_CHUNK_SIZE];
        let px_indices = &mesh_l0.indices[..mesh_l0.dir_index_counts[0] as usize];
        for tri in px_indices.chunks_exact(6) {
            let mut min_y = usize::MAX;
            let mut max_y = 0usize;
            let mut min_z = usize::MAX;
            let mut max_z = 0usize;
            let mut on_outer = true;
            for &idx in &[tri[0], tri[1], tri[2], tri[5]] {
                let p0 = mesh_l0.vertices[idx as usize].packed0;
                let vx = (p0 & 0x3F) as usize;
                let vy = ((p0 >> 6) & 0x3F) as usize;
                let vz = ((p0 >> 12) & 0x3F) as usize;
                if vx != GREEDY_CHUNK_SIZE {
                    on_outer = false;
                }
                min_y = min_y.min(vy);
                max_y = max_y.max(vy);
                min_z = min_z.min(vz);
                max_z = max_z.max(vz);
            }
            if on_outer && min_y < max_y && min_z < max_z {
                for z in min_z..max_z.min(GREEDY_CHUNK_SIZE) {
                    for y in min_y..max_y.min(GREEDY_CHUNK_SIZE) {
                        sealed_px[z][y] = true;
                    }
                }
            }
        }

        // Mağara tavan dudağının (x=4.0m sınırında üstü katı, altı hava olan tüm katı hücreler)
        // L0 +X etek yüzüyle kapatılıp kapatılmadığını sayısal olarak ölç.
        let mut lip_cells = 0usize;
        let mut unsealed_lip_cells = 0usize;
        for lz in 0..GREEDY_CHUNK_SIZE {
            for ly in 1..GREEDY_CHUNK_SIZE {
                let is_solid = l0.get(GREEDY_CHUNK_SIZE, ly + 1, lz + 1) != material::AIR;
                let below_air = l0.get(GREEDY_CHUNK_SIZE, ly, lz + 1) == material::AIR;
                if is_solid && below_air {
                    lip_cells += 1;
                    if !sealed_px[lz][ly] {
                        unsealed_lip_cells += 1;
                    }
                }
            }
        }
        assert!(lip_cells > 0, "Test sahnesi magara agzi overhang dudagi icermeli");
        let crack_pct = (unsealed_lip_cells as f32 / lip_cells as f32) * 100.0;
        eprintln!(
            "[Overhang LOD Seam] lip_cells={lip_cells}, unsealed={unsealed_lip_cells}, crack_pct={crack_pct:.1}%"
        );
        assert_eq!(
            unsealed_lip_cells, 0,
            "Magara agzi ters cikinti (overhang) LOD sinirinda acik catlak kalmamali (crack={crack_pct:.1}%)"
        );
    }

    #[test]
    fn test_greedy_mesher_merge_disabled_emits_unit_quads() {
        let mut chunk = PaddedChunk::new_empty();
        for z in 1..=16 {
            for y in 1..=4 {
                for x in 1..=16 {
                    chunk.set(x, y, z, material::STONE);
                }
            }
        }
        let merged = greedy_mesh_chunk_with_merge(&chunk, 0.0, MICRO_VOXEL_M, true);
        let unmerged = greedy_mesh_chunk_with_merge(&chunk, 0.0, MICRO_VOXEL_M, false);
        assert_eq!(merged.greedy_quad_count, 6);
        assert_eq!(unmerged.greedy_quad_count, unmerged.culled_quad_count);
        assert!(unmerged.greedy_quad_count > merged.greedy_quad_count * 100);
    }
}
