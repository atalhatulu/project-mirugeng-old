//! Binary Face-Culled Greedy Mesher ve Micro-Voxel Arazi Üreticisi.
//!
//! Referans Görsel 1 -> 2'deki optimizasyon mimarisi:
//! - Her `32x32x32` chunk, 1 voksel komşu kenarlıklı (`34x34x34`) olarak örneklenir (sıfır chunk çatlağı).
//! - 6 yönün tamamında `u64` bitmask ile iç yüzler tek bit işleminde elenir (`col & !(col >> 1)`).
//! - Aynı düzlemdeki eş malzeme + AO yüzleri 2B Greedy Meshing ile en büyük dikdörtgenlerde birleştirilir.
//! - Her köşe yalnızca **8 bayt** (`VoxelVertex`: `packed0: u32`, `color_rgba: u32`) yer kaplar.
//! - Aynı mesher hem yakın `12.5 cm` micro-voxel, hem orta `50 cm`, hem uzak `2.0 m` dağ LOD'larını üretir!

#[cfg(test)]
mod tests;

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
/// Yakın micro-voxel kenar uzunluğu (`0.0625 m = 6.25 cm` DENEY, tam 2'nin kuvveti).
pub const MICRO_VOXEL_M: f32 = 0.0625;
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
#[derive(Clone)]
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
/// `flags`: bit 0 = water, bit 1 = emissive, bit 2 = foliage, bit 3 = smooth.
#[inline]
pub(crate) fn material_color_rgba(mat: u8, world_y_m: f32, normal_id: u32) -> [u8; 4] {
    match mat {
        material::GRASS => {
            if normal_id == 2 {
                [54, 70, 52, 0] // Soğuk Kuzey / Alp çimeni (düşük doygunluklu serin çam-yosun yeşili)
            } else {
                [44, 58, 44, 0]
            }
        }
        material::DIRT => [70, 64, 58, 0], // serin nemli kuzey orman toprağı / humusu
        material::STONE => {
            // GORSEL_DIL: koyu Alp graniti / serin dağ kayası katmanları (6 bant).
            // Sert yatay dikişleri önlemek için bantlar simetrik dalga olarak sıralanır
            // (komşu geçiş farkı her kanalda <= 6, toplam varyasyon >= 16).
            let band = ((world_y_m * 0.09).floor() as i32).rem_euclid(6);
            match band {
                0 => [128, 126, 123, 0], // orta Alp graniti
                1 => [122, 121, 119, 0], // serin gölgeli granit
                2 => [128, 126, 123, 0], // orta Alp graniti
                3 => [134, 132, 128, 0], // açık eskitilmiş kaya
                4 => [140, 138, 134, 0], // güneşli kireçli granit
                _ => [134, 132, 128, 0], // açık eskitilmiş kaya
            }
        }
        material::BASALT => [82, 82, 84, 0],    // serin koyu arduvaz/dağ kayası
        material::SAND => [162, 150, 122, 0],   // doğal mat çakıl-kum kıyısı
        material::WOOD => [66, 56, 48, 0],      // koyu Alp ladini kabuğu (statik ağaç atlasıyla aynı)
        material::LEAVES => [54, 68, 44, 4],    // yumuşak zeytin-çam orman yaprağı (bit2 = foliage)
        material::CRYSTAL => [255, 194, 72, 2], // bit1 = emissive
        material::WATER => [26, 134, 138, 1],   // bit0 = water (derin buzul zümrüt-turkuaz)
        material::SNOW => [232, 238, 246, 0],
        // Ek bitki/çiçek ve biyom zemin kimlikleri (11..18)
        material::LIGHT_GRASS => [62, 78, 60, 4],     // serin adaçayı Alp çimeni
        material::RED_FLOWER => [192, 54, 48, 4],     // kırmızı çiçek
        material::YELLOW_FLOWER => [204, 162, 48, 4], // sarı çiçek
        material::PURPLE_FLOWER => [142, 78, 186, 4], // mor çiçek
        material::REED_LILY => [62, 76, 48, 4],       // yumuşak zeytin gölet sazlığı
        material::MOSS_TURF => {
            if normal_id == 2 {
                [48, 64, 50, 0]
            } else {
                [38, 52, 42, 0]
            }
        }
        material::VOLCANIC_SAND => [34, 38, 44, 0], // siyah volkanik kum
        material::WET_GRAVEL => [72, 74, 76, 0],    // ıslak kıyı/nehir çakılı
        material::BIRCH_WOOD => [64, 58, 54, 0], // soğuk Kuzey/Buzul ladini gövdesi (statik ağaçla aynı)
        material::BIRCH_LEAVES => [92, 104, 60, 4], // yumuşak sıcak huş yaprağı
        material::AUTUMN_LEAVES => [172, 98, 32, 4], // sıcak sonbahar kehribar yaprağı
        material::CHERRY_LEAVES => [238, 152, 184, 4], // kiraz çiçeği pembe yaprağı (bit2 = foliage)
        material::MOSS_STONE => [74, 82, 58, 0],       // yumuşak yosunlu orman taşı/kütüğü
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
                [64, 78, 54, 0] // yumuşak boreal adaçayı-zeytin tayga zemini
            } else {
                [54, 66, 48, 0]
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
                [94, 114, 62, 0] // doğal sıcak zeytin orman zemini
            } else {
                [80, 98, 54, 0]
            }
        }
        material::RED_SANDSTONE => [162, 96, 60, 0], // kızıl çöl/kanyon kumtaşı
        material::CACTUS => [66, 132, 54, 0],        // çöl kaktüsü (flags=0: yaprak rüzgarı yok!)
        material::ICE_CORE => [130, 214, 255, 2],    // soğuk mavi parlayan buz çekirdeği (emissive)
        material::PACKED_ICE => [176, 218, 244, 0],  // kutup deniz buzu / buzul kütlesi
        material::PRISM => [120, 175, 255, 1],       // kozmik/prizmatik kırılma camı
        material::PINE_WOOD => [74, 62, 52, 0],      // koyu kuzey çamı/ladin kabuğu (statik ağaçla aynı)
        material::PINE_LEAVES => [52, 72, 60, 4],    // derin kuzey çam/ladin yaprağı
        material::TREE_OAK_LEAF_A => [40, 58, 50, 4],
        material::TREE_OAK_LEAF_B => [54, 74, 62, 4],
        material::TREE_PINE_LEAF_A => [46, 66, 54, 4],
        material::TREE_PINE_LEAF_B => [62, 82, 68, 4],
        material::TREE_BIRCH_LEAF_A => [44, 62, 66, 4],
        material::TREE_BIRCH_LEAF_B => [62, 82, 86, 4],
        material::TREE_WILLOW_LEAF_A => [36, 52, 46, 4],
        material::TREE_WILLOW_LEAF_B => [50, 68, 58, 4],
        material::TREE_WILLOW_WOOD => [58, 50, 44, 0],
        material::TREE_OAK_BRANCH => [66, 56, 48, 0],
        material::TREE_PINE_BRANCH => [74, 62, 52, 0],
        material::TREE_BIRCH_BRANCH => [64, 58, 54, 0],
        material::TREE_WILLOW_BRANCH => [58, 50, 44, 0],
        _ => [180, 180, 180, 0],
    }
}

#[inline]
fn is_opaque(mat: u8) -> bool {
    mat != material::AIR && mat != material::WATER && mat != material::PRISM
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

struct MesherBitmasks {
    cols_x: [[u64; PADDED_SIZE]; PADDED_SIZE],
    cols_y: [[u64; PADDED_SIZE]; PADDED_SIZE],
    cols_z: [[u64; PADDED_SIZE]; PADDED_SIZE],
    water_x: [[u64; PADDED_SIZE]; PADDED_SIZE],
    water_y: [[u64; PADDED_SIZE]; PADDED_SIZE],
    water_z: [[u64; PADDED_SIZE]; PADDED_SIZE],
    prev_had_water: bool,
}

impl MesherBitmasks {
    fn new() -> Self {
        Self {
            cols_x: [[0u64; PADDED_SIZE]; PADDED_SIZE],
            cols_y: [[0u64; PADDED_SIZE]; PADDED_SIZE],
            cols_z: [[0u64; PADDED_SIZE]; PADDED_SIZE],
            water_x: [[0u64; PADDED_SIZE]; PADDED_SIZE],
            water_y: [[0u64; PADDED_SIZE]; PADDED_SIZE],
            water_z: [[0u64; PADDED_SIZE]; PADDED_SIZE],
            prev_had_water: false,
        }
    }

    fn reset(&mut self) {
        self.cols_x.fill([0u64; PADDED_SIZE]);
        self.cols_y.fill([0u64; PADDED_SIZE]);
        self.cols_z.fill([0u64; PADDED_SIZE]);
        if self.prev_had_water {
            self.water_x.fill([0u64; PADDED_SIZE]);
            self.water_y.fill([0u64; PADDED_SIZE]);
            self.water_z.fill([0u64; PADDED_SIZE]);
            self.prev_had_water = false;
        }
    }
}

thread_local! {
    static MESHER_BITMASKS: std::cell::RefCell<Box<MesherBitmasks>> =
        std::cell::RefCell::new(Box::new(MesherBitmasks::new()));
}

/// Bir `PaddedChunk` içinden opsiyonel 2B Greedy Meshing birleştirmesi ile üçgen ağı üretir.
pub fn greedy_mesh_chunk_with_merge(
    chunk: &PaddedChunk,
    origin_y_m: f32,
    voxel_m: f32,
    merge: bool,
) -> GreedyChunkMesh {
    MESHER_BITMASKS.with(|cell| {
        let mut scratch = cell.borrow_mut();
        scratch.reset();
        let bm = &mut **scratch;
        greedy_mesh_chunk_with_scratch(chunk, origin_y_m, voxel_m, merge, bm)
    })
}

fn greedy_mesh_chunk_with_scratch(
    chunk: &PaddedChunk,
    origin_y_m: f32,
    voxel_m: f32,
    merge: bool,
    bm: &mut MesherBitmasks,
) -> GreedyChunkMesh {
    let mut out = GreedyChunkMesh::default();
    let mut naive_solid_voxels = 0u32;

    // 1. Önce ham voksel sayısını ve 3 eksenlik `u64` doluluk bitmask'larını doldur
    // axis 0 (X): [y][z] boyunca x bitleri (bit 0..33)
    // axis 1 (Y): [x][z] boyunca y bitleri (bit 0..33)
    // axis 2 (Z): [x][y] boyunca z bitleri (bit 0..33)
    let cols_x = &mut bm.cols_x;
    let cols_y = &mut bm.cols_y;
    let cols_z = &mut bm.cols_z;
    let water_x = &mut bm.water_x;
    let water_y = &mut bm.water_y;
    let water_z = &mut bm.water_z;
    let mut has_water = false;
    let mut has_inner_water = false;

    for z in 0..PADDED_SIZE {
        for y in 0..PADDED_SIZE {
            let row_base = y * PADDED_SIZE + z * PADDED_SIZE * PADDED_SIZE;
            for x in 0..PADDED_SIZE {
                let m = chunk.voxels[row_base + x];
                if is_opaque(m) {
                    cols_x[y][z] |= 1u64 << x;
                    cols_y[x][z] |= 1u64 << y;
                    cols_z[x][y] |= 1u64 << z;
                    if (1..=GREEDY_CHUNK_SIZE).contains(&x)
                        && (1..=GREEDY_CHUNK_SIZE).contains(&y)
                        && (1..=GREEDY_CHUNK_SIZE).contains(&z)
                    {
                        naive_solid_voxels += 1;
                    }
                } else if m == material::WATER || m == material::PRISM {
                    water_x[y][z] |= 1u64 << x;
                    water_y[x][z] |= 1u64 << y;
                    water_z[x][y] |= 1u64 << z;
                    has_water = true;
                    if (1..=GREEDY_CHUNK_SIZE).contains(&x)
                        && (1..=GREEDY_CHUNK_SIZE).contains(&y)
                        && (1..=GREEDY_CHUNK_SIZE).contains(&z)
                    {
                        has_inner_water = true;
                    }
                }
            }
        }
    }
    bm.prev_had_water = has_water;
    out.naive_quad_count = naive_solid_voxels * 6;
    if naive_solid_voxels == 0 && !has_inner_water {
        return out;
    }

    // 32 iç bit maskesi (bit 1..=32)
    const PADDED_MASK: u64 = (1u64 << PADDED_SIZE) - 1;
    const INNER_MASK: u64 = ((1u64 << GREEDY_CHUNK_SIZE) - 1) << 1;

    // 2B greedy birleştirme anahtarı: (mat, strata_band, ao_4corners_packed)
    // 0 = boş / birleştirildi
    let mut mask = [0u32; GREEDY_CHUNK_SIZE * GREEDY_CHUNK_SIZE];
    let mut strata_colors = [[0u8; 4]; GREEDY_CHUNK_SIZE * GREEDY_CHUNK_SIZE];

    let allow_skirts = voxel_m > MICRO_VOXEL_M && voxel_m <= 32.0;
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
                    let (bx, bz) = if axis == 0 {
                        (if is_pos { GREEDY_CHUNK_SIZE } else { 1 }, pv)
                    } else {
                        (pu, if is_pos { GREEDY_CHUNK_SIZE } else { 1 })
                    };
                    if (cols_y[bx][bz] & PADDED_MASK) != PADDED_MASK {
                        slice_active_mask |= skirt_bit;
                    }
                }
            }
        }
        if slice_active_mask == 0 {
            continue;
        }
        if out.vertices.capacity() == 0 {
            out.vertices.reserve(1024);
            out.indices.reserve(1536);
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
                    let ao_pack = if is_visible {
                        (ao00 as u32) | ((ao10 as u32) << 2) | ((ao11 as u32) << 4) | ((ao01 as u32) << 6)
                    } else {
                        0xFF // etek yüzleri: nötr AO (3), simsiyah değil
                    };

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

                    let (dst_verts, dst_inds) = if mat_id == material::CRYSTAL as u32 {
                        (&mut out.water_vertices, &mut out.water_indices)
                    } else {
                        (&mut out.vertices, &mut out.indices)
                    };
                    let base = dst_verts.len() as u32;
                    dst_verts.push(VoxelVertex::pack(
                        p00.0, p00.1, p00.2, face_dir, ao00, mat_id, rgba,
                    ));
                    dst_verts.push(VoxelVertex::pack(
                        p10.0, p10.1, p10.2, face_dir, ao10, mat_id, rgba,
                    ));
                    dst_verts.push(VoxelVertex::pack(
                        p11.0, p11.1, p11.2, face_dir, ao11, mat_id, rgba,
                    ));
                    dst_verts.push(VoxelVertex::pack(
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
                            dst_inds
                                .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
                        } else {
                            dst_inds.extend_from_slice(&[
                                base + 1,
                                base + 2,
                                base + 3,
                                base + 1,
                                base + 3,
                                base,
                            ]);
                        }
                    } else if !flip_ao {
                        dst_inds
                            .extend_from_slice(&[base, base + 2, base + 1, base, base + 3, base + 2]);
                    } else {
                        dst_inds.extend_from_slice(&[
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
    if has_inner_water {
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
                            let w_mat = match axis {
                                0 => chunk.get(p_slice, pu, pv),
                                1 => chunk.get(pu, p_slice, pv),
                                _ => chunk.get(pu, pv, p_slice),
                            };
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
                            wmask[u + v * GREEDY_CHUNK_SIZE] = (w_mat as u32) | (ao_pack << 8);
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

                        let w_mat = (key & 0xFF) as u8;
                        let ao_pack = key >> 8;
                        let rgba = material_color_rgba(w_mat, LANDSCAPE_WATER_Y_M, face_dir);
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
                            w_mat as u32,
                            rgba,
                        ));
                        out.water_vertices.push(VoxelVertex::pack(
                            p10.0,
                            p10.1,
                            p10.2,
                            face_dir,
                            ao10,
                            w_mat as u32,
                            rgba,
                        ));
                        out.water_vertices.push(VoxelVertex::pack(
                            p11.0,
                            p11.1,
                            p11.2,
                            face_dir,
                            ao11,
                            w_mat as u32,
                            rgba,
                        ));
                        out.water_vertices.push(VoxelVertex::pack(
                            p01.0,
                            p01.1,
                            p01.2,
                            face_dir,
                            ao01,
                            w_mat as u32,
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


