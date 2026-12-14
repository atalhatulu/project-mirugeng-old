//! 6-kademeli (`12.5 cm .. 4.0 m`) 3B (X, Y, Z) sonsuz asenkron Greedy-Mesh akış motoru.

use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap, HashSet};

use glam::Vec3;

use crate::greedy_mesher::{
    sample_landscape_height_m, use_smooth_for_lod, GreedyChunkMesh, PaddedChunk, GREEDY_CHUNK_SIZE,
    MICRO_VOXEL_M,
};

/// Evrensel chunk kimliği: `(lod, cx, cy, cz)`.
pub type ChunkKey = (u8, i32, i32, i32);

/// 10 iç içe pürüzsüz `2x` kademe (`12.5 cm .. 64.0 m` -> ~75 km gerçek 3B küresel gezegen ufku!):
/// Her kademe üstündekinin tam `2x2` (veya vokselde `2x2x2`) çocuğu olduğu için geçişler atomik ve Bayer eritmeli!
pub const LOD_COUNT: usize = 10;
pub const LOD_VOXEL_M: [f32; LOD_COUNT] = [
    MICRO_VOXEL_M,
    0.25,
    0.50,
    1.0,
    2.0,
    4.0,
    8.0,
    16.0,
    32.0,
    64.0,
];

/// Kalite profiline göre (`0=KISA, 1=ORTA, 2=YUKSEK, 3=ULTRA`) varsayılan LOD yarıçap tablosu.
/// Varsayılan aktif kademeler `LOD 0..3` (`12.5 cm -> 25 cm -> 50 cm -> 1.0 m` maks. küp).
#[inline]
pub const fn lod_preset_radii(quality: u8) -> [i32; LOD_COUNT] {
    match quality {
        0 => [2, 1, 2, 5, 2, 3, 3, 2, 2, 2],  // KISA (~352 m, maks. 1 m küp)
        1 => [3, 2, 2, 8, 2, 2, 2, 3, 3, 4],  // ORTA (~544 m, maks. 1 m küp)
        2 => [3, 2, 3, 12, 3, 3, 3, 3, 4, 6], // YUKSEK (~800 m yarıçap / 1.6 km çap -> 1 km Ada tam görünür)
        _ => [4, 3, 4, 15, 3, 3, 3, 4, 4, 12], // ULTRA (~992 m yarıçap / ~2 km çap)
    }
}

/// Verilen özel yarıçap değeriyle (`r`) üst kademeye tam `2x` hizalı X/Z aralığı.
#[inline]
pub fn lod_aligned_xz_range_r(lod: usize, center_c: i32, r: i32) -> (i32, i32) {
    if lod < 9 {
        let p = center_c.div_euclid(2);
        let max_r = if lod == 3 { 16 } else { 6 };
        let rad = r.clamp(1, max_r);
        ((p - rad) * 2, (p + rad + 1) * 2 - 1)
    } else {
        let rad = r.clamp(1, 16);
        (center_c - rad, center_c + rad)
    }
}

/// Kalite profiline göre (`0=DUSUK, 1=ORTA, 2=YUKSEK, 3=ULTRA`) üst kademeye tam `2x` hizalı X/Z aralığı.
#[inline]
pub fn lod_aligned_xz_range_q(lod: usize, center_c: i32, quality: u8) -> (i32, i32) {
    let radii = lod_preset_radii(quality);
    lod_aligned_xz_range_r(lod, center_c, radii[lod.min(LOD_COUNT - 1)])
}

/// Varsayılan (ORTA) kalite profili için üst kademeye tam `2x` hizalı X/Z aralığı.
#[inline]
pub fn lod_aligned_xz_range(lod: usize, center_c: i32) -> (i32, i32) {
    lod_aligned_xz_range_q(lod, center_c, 1)
}

/// Yeraltı maksimum derinlik sınırı (`-1,000.0 m`).
pub const MIN_WORLD_Y_M: f32 = -1000.0;

/// Verilen LOD ve zemin-çıpalı merkez `ccy` için üst kademe sınırına tam `2x` hizalı dikey `(cy_min, cy_max)`.
#[inline]
pub fn lod_cy_range(lod: usize, ccy: i32) -> (i32, i32) {
    // Pürüzsüz uzak LOD'lar tek `cy = 0` üzerinde tam yükseklik (0..512 m) üretir -> 10x hızlı ve sıfır dikey kesik!
    if use_smooth_for_lod(lod as u8) {
        return (0, 0);
    }
    let span = GREEDY_CHUNK_SIZE as f32 * LOD_VOXEL_M[lod];
    let min_p = ((MIN_WORLD_Y_M / span).floor() as i32).div_euclid(2);
    match lod {
        0 => {
            let p = ccy.div_euclid(2);
            let pmin = (p - 2).max(min_p);
            let pmax = pmin + 6;
            (pmin * 2, (pmax + 1) * 2 - 1)
        }
        1 => {
            // LOD 1 (8 m chunk): kamera/zemin çevresinde 96 m dikey bant (12 katman)
            let p = ccy.div_euclid(2);
            let pmin = (p - 2).max(min_p);
            let pmax = pmin + 5;
            (pmin * 2, (pmax + 1) * 2 - 1)
        }
        2 => {
            let p = ccy.div_euclid(2);
            let pmin = (p - 1).max(min_p);
            let pmax = pmin + 3;
            (pmin * 2, (pmax + 1) * 2 - 1)
        }
        3 => {
            let p = ccy.div_euclid(2);
            let pmin = (p - 1).max(min_p);
            let pmax = pmin + 2;
            (pmin * 2, (pmax + 1) * 2 - 1)
        }
        4 => (min_p * 2, 63), // 64 m/chunk -> MIN_WORLD_Y_M..4,096 m
        5 => (min_p * 2, 31), // 128 m/chunk -> MIN_WORLD_Y_M..4,096 m (LOD 4 ile tam 2x hizalı)
        6 => (min_p * 2, 15), // 256 m/chunk -> MIN_WORLD_Y_M..4,096 m (LOD 5 ile tam 2x hizalı)
        7 => (min_p * 2, 7),  // 512 m/chunk -> MIN_WORLD_Y_M..4,096 m
        8 => (min_p * 2, 3),  // 1,024 m/chunk -> MIN_WORLD_Y_M..4,096 m
        _ => (min_p * 2, 1),  // 2,048 m/chunk -> MIN_WORLD_Y_M..4,096 m
    }
}

/// Arka plan işçisinin ürettiği tek bir akış chunk sonucu.
pub struct StreamedChunkResult {
    pub key: ChunkKey,
    pub origin: [f32; 3],
    pub voxel_m: f32,
    pub mesh: GreedyChunkMesh,
    pub padded_lod0: Option<PaddedChunk>,
}

/// Her karede `InfiniteChunkStreamer::update` tarafından döndürülen delta.
pub struct StreamTick {
    pub added: Vec<StreamedChunkResult>,
    pub evicted: Vec<ChunkKey>,
    /// Tüm alt çocukları (2x2x2 = 8 çocuk) GPU'ya hazır olan üst kademe chunk'ları (yalnızca değiştiğinde dolu döner).
    pub covered_parents: Option<HashSet<ChunkKey>>,
    pub loaded_count: usize,
    pub pending_count: usize,
    pub visible_loaded_count: usize,
    pub visible_pending_count: usize,
    pub unseen_loaded_count: usize,
    pub unseen_pending_count: usize,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct StreamJob {
    pub(super) key: ChunkKey,
    /// Daha düşük skor = daha yüksek öncelik: `(tier, behind, dist_sq)`
    pub(super) tier: u8,
    pub(super) behind: u8,
    pub(super) underground: u8,
    pub(super) caves_allowed: bool,
    pub(super) dist_sq: f32,
}

impl PartialEq for StreamJob {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
    }
}
impl Eq for StreamJob {}

impl Ord for StreamJob {
    fn cmp(&self, other: &Self) -> Ordering {
        // BinaryHeap max-heap olduğu için küçük (tier, behind, dist_sq) değerleri BÜYÜK kabul edilir!
        other
            .tier
            .cmp(&self.tier)
            .then_with(|| other.behind.cmp(&self.behind))
            .then_with(|| {
                other
                    .dist_sq
                    .partial_cmp(&self.dist_sq)
                    .unwrap_or(Ordering::Equal)
            })
    }
}

impl PartialOrd for StreamJob {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

pub(super) struct SharedStreamQueue {
    pub(super) jobs: BinaryHeap<StreamJob>,
    pub(super) shutdown: bool,
}

#[inline]
pub(super) fn parent_key(key: ChunkKey) -> Option<ChunkKey> {
    let (lod, cx, cy, cz) = key;
    if lod + 1 >= LOD_COUNT as u8 {
        return None;
    }
    Some((
        lod + 1,
        cx.div_euclid(2),
        if use_smooth_for_lod(lod + 1) {
            0
        } else {
            cy.div_euclid(2)
        },
        cz.div_euclid(2),
    ))
}

#[inline]
pub(super) fn all_v2v_children_loaded(
    loaded: &HashSet<ChunkKey>,
    col_bounds: &HashMap<(u8, i32, i32), (i32, i32)>,
    key: ChunkKey,
) -> bool {
    let (lod, cx, cy, cz) = key;
    if lod == 0 {
        return false;
    }
    let child_lod = lod - 1;
    for dz in 0..2 {
        let chz = cz * 2 + dz;
        for dx in 0..2 {
            let chx = cx * 2 + dx;
            let Some(&(c_min, c_max)) = col_bounds.get(&(child_lod, chx, chz)) else {
                return false;
            };
            for dy in 0..2 {
                let chy = cy * 2 + dy;
                // Alt kademe sütun tavanı/tabanı tarafından boş gökyüzü veya katı yeraltı olarak kırpılmışsa çocuk tam sayılır.
                // LOD 2 kontrolünde, LOD 1 çocuk yuvası zaten tüm LOD 0 torunlarıyla doluysa LOD 0 kalkanı yeterli sayılır.
                if chy >= c_min && chy <= c_max {
                    let child_key = (child_lod, chx, chy, chz);
                    let ready = loaded.contains(&child_key)
                        || (child_lod == 1
                            && all_lod0_children_loaded(loaded, col_bounds, child_key));
                    if !ready {
                        return false;
                    }
                }
            }
        }
    }
    true
}

#[inline]
pub(super) fn all_lod0_children_loaded(
    loaded: &HashSet<ChunkKey>,
    col_bounds: &HashMap<(u8, i32, i32), (i32, i32)>,
    lod1_key: ChunkKey,
) -> bool {
    let (lod, cx, cy, cz) = lod1_key;
    if lod != 1 {
        return false;
    }
    for dz in 0..2 {
        let chz = cz * 2 + dz;
        for dx in 0..2 {
            let chx = cx * 2 + dx;
            let Some(&(c_min, c_max)) = col_bounds.get(&(0, chx, chz)) else {
                return false;
            };
            for dy in 0..2 {
                let chy = cy * 2 + dy;
                if chy >= c_min && chy <= c_max && !loaded.contains(&(0, chx, chy, chz)) {
                    return false;
                }
            }
        }
    }
    true
}

#[inline]
pub(super) fn is_parent_covered(
    loaded: &HashSet<ChunkKey>,
    col_bounds: &HashMap<(u8, i32, i32), (i32, i32)>,
    key: ChunkKey,
) -> bool {
    let (lod, cx, _cy, cz) = key;
    if lod == 0 {
        return false;
    }
    let child_lod = lod - 1;
    let parent_smooth = use_smooth_for_lod(lod);
    let child_smooth = use_smooth_for_lod(child_lod);
    if parent_smooth && child_smooth {
        for dz in 0..2 {
            for dx in 0..2 {
                if !loaded.contains(&(child_lod, cx * 2 + dx, 0, cz * 2 + dz)) {
                    return false;
                }
            }
        }
        true
    } else if parent_smooth && !child_smooth {
        for dz in 0..2 {
            let chz = cz * 2 + dz;
            for dx in 0..2 {
                let chx = cx * 2 + dx;
                let Some(&(c_min, c_max)) = col_bounds.get(&(child_lod, chx, chz)) else {
                    return false;
                };
                for ccy in c_min..=c_max {
                    if !loaded.contains(&(child_lod, chx, ccy, chz)) {
                        return false;
                    }
                }
            }
        }
        true
    } else {
        all_v2v_children_loaded(loaded, col_bounds, key)
    }
}

#[inline]
pub(super) fn has_visible_ancestor(
    loaded: &HashSet<ChunkKey>,
    hidden: &HashSet<ChunkKey>,
    key: ChunkKey,
) -> bool {
    let (lod, mut ax, mut ay, mut az) = key;
    for p_lod in (lod + 1)..(LOD_COUNT as u8) {
        ax = ax.div_euclid(2);
        ay = if use_smooth_for_lod(p_lod) {
            0
        } else {
            ay.div_euclid(2)
        };
        az = az.div_euclid(2);
        let anc = (p_lod, ax, ay, az);
        if loaded.contains(&anc) && !hidden.contains(&anc) {
            return true;
        }
    }
    false
}

#[inline]
pub(super) fn is_chunk_in_visible_cone(key: ChunkKey, player_pos: Vec3, fwd_xz: Vec3) -> bool {
    if fwd_xz.length_squared() < 0.25 {
        return true;
    }
    let (lod, cx, _, cz) = key;
    let span = GREEDY_CHUNK_SIZE as f32 * LOD_VOXEL_M[lod as usize];
    let dx = (cx as f32 + 0.5) * span - player_pos.x;
    let dz = (cz as f32 + 0.5) * span - player_pos.z;
    let dist2 = dx * dx + dz * dz;
    let safety_r = (span * 1.75).max(20.0);
    if dist2 <= safety_r * safety_r {
        return true;
    }
    let dot_f = (dx * fwd_xz.x + dz * fwd_xz.z) / dist2.sqrt();
    dot_f > 0.15
}

#[inline]
pub(super) fn is_ridge_occluded(
    player_pos: Vec3,
    wx: f32,
    chunk_top_y: f32,
    wz: f32,
    seed: u64,
) -> bool {
    let dx = wx - player_pos.x;
    let dz = wz - player_pos.z;
    let dist_xz = (dx * dx + dz * dz).sqrt();
    if dist_xz <= 96.0 {
        return false;
    }
    let eye_y = player_pos.y + 1.6;
    let slope = (chunk_top_y - eye_y) / dist_xz;
    for &t in &[0.15f32, 0.28, 0.40, 0.52, 0.65, 0.78, 0.90] {
        let sx = player_pos.x + dx * t;
        let sz = player_pos.z + dz * t;
        let h_mid = sample_landscape_height_m(sx, sz, seed);
        if h_mid - 6.0 > eye_y + slope * (dist_xz * t) {
            return true;
        }
    }
    false
}

#[allow(clippy::too_many_arguments)]
pub(super) fn make_stream_job(
    seed: u64,
    key: ChunkKey,
    underground: u8,
    caves_allowed: bool,
    player_pos: Vec3,
    fwd_xz: Vec3,
    zoom_focus: Option<Vec3>,
    lod0_bounds: [f32; 6],
    loaded: &HashSet<ChunkKey>,
    col_bounds: &HashMap<(u8, i32, i32), (i32, i32)>,
) -> StreamJob {
    let (lod, cx, cy, cz) = key;
    let span = GREEDY_CHUNK_SIZE as f32 * LOD_VOXEL_M[lod as usize];
    let wx = (cx as f32 + 0.5) * span;
    let wy = (cy as f32 + 0.5) * span;
    let wz = (cz as f32 + 0.5) * span;
    let dx = wx - player_pos.x;
    let dy = wy - player_pos.y;
    let dz = wz - player_pos.z;
    let mut d2 = dx * dx + dy * dy + dz * dz;
    if lod < 3 {
        if let Some(zp) = zoom_focus {
            let zdx = wx - zp.x;
            let zdy = wy - zp.y;
            let zdz = wz - zp.z;
            let zd2 = zdx * zdx + zdy * zdy + zdz * zdz;
            d2 = d2.min(zd2);
        }
    }
    let dir_xz = Vec3::new(dx, 0.0, dz).normalize_or_zero();
    let dot_f = dir_xz.dot(fwd_xz);
    let cone = if d2 < span * span * 2.5 || dot_f > 0.45 {
        0u8
    } else if dot_f > -0.10 {
        1u8
    } else {
        2u8
    };
    let behind = if cone == 2 { 1u8 } else { 0u8 };

    // LOD 0 koruma kalkanı: LOD 0 kutusunu örten LOD 1..8 ebeveyn/ata zinciri önce dolar ki LOD 9..3 LOD 0'ı ezmesin.
    // Zaten tüm LOD 0 çocuklarıyla dolu olan LOD 1 yuvaları acil kalkana sokulmaz (LOD 2'yi doğrudan LOD 0 örter).
    // Kalkan içindeki alt yeraltı katmanları da tutulur ki üst LOD 2/3/4 kapsanıp LOD 0'ı gizlemesin.
    let is_shield = if (1..=8).contains(&lod) {
        let p_span = span * 2.0;
        let px0 = cx.div_euclid(2) as f32 * p_span;
        let pz0 = cz.div_euclid(2) as f32 * p_span;
        let py0 = cy.div_euclid(2) as f32 * p_span;
        let in_box_p = px0 + p_span > lod0_bounds[0]
            && px0 < lod0_bounds[1]
            && pz0 + p_span > lod0_bounds[2]
            && pz0 < lod0_bounds[3]
            && py0 + p_span > lod0_bounds[4]
            && py0 < lod0_bounds[5];
        in_box_p && !(lod == 1 && all_lod0_children_loaded(loaded, col_bounds, key))
    } else {
        false
    };

    let ridge_occluded = lod <= 6
        && cone == 0
        && !is_shield
        && underground == 0
        && {
            let chunk_top_y = wy + span * 0.5 + 8.0;
            is_ridge_occluded(player_pos, wx, chunk_top_y, wz, seed)
        };

    let tier = if caves_allowed {
        if lod == 0 && d2 < 24.0 * 24.0 {
            0
        } else if cone == 0 && lod <= 3 {
            1 + lod
        } else if is_shield {
            5 + lod
        } else if cone == 1 && lod <= 3 {
            14 + lod
        } else if lod <= 3 {
            22 + lod
        } else {
            35 + cone * 5 + lod
        }
    } else if underground != 0 && !is_shield {
        50 + cone * 10 + lod
    } else if lod == 0 && d2 < 24.0 * 24.0 {
        0
    } else if is_shield {
        lod // 1..=8: LOD 0 kalkanı
    } else if ridge_occluded {
        40 + lod
    } else if cone == 0 {
        if lod >= 3 {
            9 + (9 - lod) // 9..=15: kaba ufuk (LOD 9..3)
        } else {
            match lod {
                2 => 16,
                1 => 17,
                _ => 18,
            }
        }
    } else if cone == 1 {
        20 + lod
    } else {
        30 + lod
    };
    let cone_w = if cone == 0 {
        (1.15 - 0.55 * dot_f.max(0.0)).max(0.45)
    } else {
        1.0
    };
    let eff_d2 = d2 * cone_w + (lod as f32) * 4.0;
    StreamJob {
        key,
        tier,
        behind,
        underground,
        caves_allowed,
        dist_sq: eff_d2,
    }
}

