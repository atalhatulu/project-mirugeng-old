//! 6-kademeli (`12.5 cm .. 4.0 m`) 3B (X, Y, Z) sonsuz asenkron Greedy-Mesh akış motoru.

use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap, HashSet};
use std::sync::Arc;

use glam::Vec3;

use crate::greedy_mesher::{
    sample_landscape_height_m, GreedyChunkMesh, PaddedChunk, GREEDY_CHUNK_SIZE, MICRO_VOXEL_M,
};

/// Evrensel chunk kimliği: `(lod, cx, cy, cz)`.
pub type ChunkKey = (u8, i32, i32, i32);

/// 5 iç içe pürüzsüz `2x` kademe (`6.25 cm -> 12.5 cm -> 25 cm -> 50 cm -> 1.0 m` — DENEY):
pub const LOD_COUNT: usize = 5;
pub const LOD_VOXEL_M: [f32; LOD_COUNT] = [MICRO_VOXEL_M, 0.125, 0.25, 0.50, 1.0];

/// Kalite profiline göre (`0=KISA, 1=ORTA, 2=YUKSEK, 3=ULTRA`) 5-kademeli LOD yarıçap tablosu.
#[inline]
pub const fn lod_preset_radii(quality: u8) -> [i32; LOD_COUNT] {
    match quality {
        0 => [2, 2, 2, 3, 8],   // KISA   (L0:10m, L1:20m, L2:40m, L3:112m, L4:544m)
        1 => [2, 3, 3, 4, 12],  // ORTA   (L0:10m, L1:28m, L2:56m, L3:144m, L4:800m)
        2 => [3, 4, 4, 5, 16],  // YUKSEK (L0:14m, L1:36m, L2:72m, L3:176m, L4:1056m -> arena taşması 0!)
        _ => [4, 5, 5, 6, 18],  // ULTRA  (L0:18m, L1:44m, L2:88m, L3:208m, L4:1184m)
    }
}

/// Verilen özel yarıçap değeriyle (`r`) üst kademeye tam `2x` hizalı X/Z aralığı.
#[inline]
pub fn lod_aligned_xz_range_r(lod: usize, center_c: i32, r: i32) -> (i32, i32) {
    let p = center_c.div_euclid(2);
    let max_r = match lod {
        4 => 20,
        3 => 12,
        _ => 8,
    };
    let rad = r.clamp(1, max_r);
    ((p - rad) * 2, (p + rad + 1) * 2 - 1)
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
    let span = GREEDY_CHUNK_SIZE as f32 * LOD_VOXEL_M[lod.min(LOD_COUNT - 1)];
    let min_p = ((MIN_WORLD_Y_M / span).floor() as i32).div_euclid(2);
    match lod {
        0 => {
            let p = ccy.div_euclid(2);
            let pmin = (p - 3).max(min_p);
            let pmax = pmin + 7;
            (pmin * 2, (pmax + 1) * 2 - 1)
        }
        1 => {
            let p = ccy.div_euclid(2);
            let pmin = (p - 2).max(min_p);
            let pmax = pmin + 6;
            (pmin * 2, (pmax + 1) * 2 - 1)
        }
        2 => {
            let p = ccy.div_euclid(2);
            let pmin = (p - 2).max(min_p);
            let pmax = pmin + 5;
            (pmin * 2, (pmax + 1) * 2 - 1)
        }
        3 => {
            let p = ccy.div_euclid(2);
            let pmin = (p - 1).max(min_p);
            let pmax = pmin + 3;
            (pmin * 2, (pmax + 1) * 2 - 1)
        }
        _ => {
            let p = ccy.div_euclid(2);
            let pmin = (p - 1).max(min_p);
            let pmax = pmin + 2;
            (pmin * 2, (pmax + 1) * 2 - 1)
        }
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
    pub covered_parents: Option<Arc<HashSet<ChunkKey>>>,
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
    /// `None`: henüz test edilmedi (ör. koni 0 dışında); `Some`: önbelleğe alınmış sonuç.
    pub(super) ridge_occluded: Option<bool>,
    pub(super) dist_sq: f32,
}

impl PartialEq for StreamJob {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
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
            .then_with(|| other.dist_sq.total_cmp(&self.dist_sq))
            .then_with(|| other.key.cmp(&self.key))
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
        cy.div_euclid(2),
        cz.div_euclid(2),
    ))
}

/// Tek seviye (`<= 8` çocuk) O(1) kapsama kontrolü:
/// `covered` kümesi aşağıdan yukarıya (`LOD 1 -> LOD 2 -> ...`) doldurulduğunda,
/// özyineleme maliyeti (`O(8^4)`) olmadan `LOD 0` torunlarının `LOD 4`'ü doğrudan kapsaması garanti edilir!
#[inline]
pub(super) fn is_parent_covered_fast(
    loaded: &HashSet<ChunkKey>,
    covered: &HashSet<ChunkKey>,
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
                if chy >= c_min && chy <= c_max {
                    let child_key = (child_lod, chx, chy, chz);
                    if !loaded.contains(&child_key) && !covered.contains(&child_key) {
                        return false;
                    }
                }
            }
        }
    }
    true
}

#[cfg(test)]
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
                if chy >= c_min && chy <= c_max {
                    let child_key = (child_lod, chx, chy, chz);
                    let ready = loaded.contains(&child_key)
                        || (child_lod >= 1
                            && all_v2v_children_loaded(loaded, col_bounds, child_key));
                    if !ready {
                        return false;
                    }
                }
            }
        }
    }
    true
}

#[cfg(test)]
#[inline]
pub(super) fn is_parent_covered(
    loaded: &HashSet<ChunkKey>,
    col_bounds: &HashMap<(u8, i32, i32), (i32, i32)>,
    key: ChunkKey,
) -> bool {
    all_v2v_children_loaded(loaded, col_bounds, key)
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
        ay = ay.div_euclid(2);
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
    let dot_raw = dx * fwd_xz.x + dz * fwd_xz.z;
    dot_raw > 0.0 && dot_raw * dot_raw > 0.0225 * dist2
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
    covered: &HashSet<ChunkKey>,
    cached_ridge: Option<bool>,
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
    // 6 m içi tam çevre (360°): ayak altındaki LOD 3 karesinin arkada kalan yarısı
    // asla bekletilmez, en yakın kare tek seferde 64/64 açılır!
    let immediate_bubble = lod == 0 && d2 < 6.0 * 6.0;
    let cone = if immediate_bubble || d2 < span * span * 2.5 || dot_f > 0.45 {
        0u8
    } else if dot_f > -0.10 {
        1u8
    } else {
        2u8
    };
    let behind = if cone == 2 { 1u8 } else { 0u8 };

    // LOD 0 koruma kalkanı: LOD 0 kutusunu kısmen örten ve henüz ince torunlarla kaplanmamış dış kenar
    // ebeveynleri tamamlanır ki üst LOD 4, LOD 0'ı gizlemesin.
    // Tamamen LOD 0 kutusunun içinde kalan ara LOD'lar (LOD 1..3) artık kalkan olarak öne geçmez;
    // özyinelemeli kapsama sayesinde doğrudan LOD 0 yüklenir.
    let inside_lod0_fully = if lod >= 1 && lod <= 3 {
        let x0 = cx as f32 * span;
        let z0 = cz as f32 * span;
        let y0 = cy as f32 * span;
        x0 >= lod0_bounds[0]
            && x0 + span <= lod0_bounds[1]
            && z0 >= lod0_bounds[2]
            && z0 + span <= lod0_bounds[3]
            && y0 >= lod0_bounds[4]
            && y0 + span <= lod0_bounds[5]
    } else {
        false
    };
    let is_shield = if lod >= 1 && (lod as usize) + 1 < LOD_COUNT && !inside_lod0_fully {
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
        in_box_p && !covered.contains(&key)
    } else {
        false
    };

    let ridge_cache: Option<bool> = match cached_ridge {
        Some(v) => Some(v),
        None => {
            if cone == 0 && !is_shield && underground == 0 {
                let chunk_top_y = wy + span * 0.5 + 8.0;
                Some(is_ridge_occluded(player_pos, wx, chunk_top_y, wz, seed))
            } else {
                None
            }
        }
    };
    let ridge_occluded = ridge_cache.unwrap_or(false);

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
    } else if immediate_bubble {
        // 1. Öncelik (0): Oyuncunun dibindeki 6 m yarıçap (360°, yamaç altı dahil) -> LOD 3 asla takılı kalmaz!
        0
    } else if inside_lod0_fully {
        // Zaten LOD 0 kutusunun tamamen içindeki ara katman (LOD 1..3): en düşük öncelik,
        // LOD 0 bitince doğrudan kapsanmış sayılacağı için ara kademe basamaklanması olmaz!
        45 + lod
    } else if underground != 0 && lod >= 1 && !is_shield {
        // Yüzeyde ara LOD'ların derin tabanları en sona; LOD 0'ın yamaç altları üstte normal sırada kalır (LOD 3 kilidi önlenir!)
        50 + cone * 10 + lod
    } else if ridge_occluded {
        40 + lod
    } else if cone == 0 {
        // 2. Öncelik: Kameranın baktığı yön (belirli mesafe LOD 0 -> kenar mührü -> LOD 1..3)
        if lod == 0 {
            1
        } else if is_shield {
            2 + lod.min(3) // 3..=5
        } else if lod <= 3 {
            6 + lod // 7..=9
        } else {
            10 + (LOD_COUNT as u8 - 1 - lod) // 10..
        }
    } else if cone == 1 {
        // 3. Öncelik: Çevre yan halkası (uzaklığa göre LOD 0 -> mühür -> LOD 1..3)
        if lod == 0 {
            16
        } else if is_shield {
            17 + lod.min(3)
        } else {
            21 + lod
        }
    } else if lod == 0 {
        // 4. Öncelik: Kamera arkası çevre (uzaklığa göre)
        26
    } else if is_shield {
        27 + lod.min(3)
    } else {
        31 + lod
    };
    let cone_w = if cone == 0 {
        (1.15 - 0.55 * dot_f.max(0.0)).max(0.45)
    } else {
        1.0
    };
    let eff_d2 = if lod <= 1 && zoom_focus.is_none() {
        // LOD 3 (16×16 m) ebeveyn hücresi bazlı gruplama: dağınık sıralamak yerine
        // en yakın LOD 3 hücresinin tüm çocuklarını (64/64) arka arkaya bitirip yakından uzağa açar!
        let shift = 3 - lod;
        let l3_cx = cx.div_euclid(1 << shift);
        let l3_cz = cz.div_euclid(1 << shift);
        let l3_span = GREEDY_CHUNK_SIZE as f32 * LOD_VOXEL_M[3];
        let p_dx = (l3_cx as f32 + 0.5) * l3_span - player_pos.x;
        let p_dz = (l3_cz as f32 + 0.5) * l3_span - player_pos.z;
        let p_d2 = p_dx * p_dx + p_dz * p_dz;
        let p_dir = Vec3::new(p_dx, 0.0, p_dz).normalize_or_zero();
        let p_cone_w = if immediate_bubble {
            1.0
        } else {
            (1.15 - 0.55 * p_dir.dot(fwd_xz).max(0.0)).max(0.45)
        };
        (p_d2 * p_cone_w).floor() * 1024.0 + d2.min(1000.0)
    } else {
        d2 * cone_w + (lod as f32) * 4.0
    };
    StreamJob {
        key,
        tier,
        behind,
        underground,
        caves_allowed,
        ridge_occluded: ridge_cache,
        dist_sq: eff_d2,
    }
}

