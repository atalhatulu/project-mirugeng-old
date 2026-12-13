//! 6-kademeli (`12.5 cm .. 4.0 m`) 3B (X, Y, Z) sonsuz asenkron Greedy-Mesh akış motoru.

use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap, HashSet};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};

use glam::Vec3;

use crate::greedy_mesher::{
    generate_landscape_chunk_ex, greedy_mesh_chunk, sample_landscape_height_m, smooth_mesh_chunk,
    use_smooth_for_lod, GreedyChunkMesh, PaddedChunk, VoxelVertex, GREEDY_CHUNK_SIZE,
    LANDSCAPE_WATER_Y_M, MICRO_VOXEL_M,
};
use crate::smooth_mesher::smooth_terrain_enabled;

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

/// Kalite profiline göre (`0=KISA, 1=ORTA, 2=YUKSEK, 3=ULTRA`) varsayılan 10-kademeli LOD yarıçap tablosu.
#[inline]
pub const fn lod_preset_radii(quality: u8) -> [i32; LOD_COUNT] {
    match quality {
        0 => [2, 1, 1, 2, 2, 3, 3, 2, 2, 2],  // KISA (~4.1 km, 16m bloklar > 1 km)
        1 => [3, 2, 2, 2, 2, 2, 2, 3, 3, 4],  // ORTA (~8.2 km)
        2 => [4, 3, 3, 3, 3, 3, 3, 3, 4, 6],  // YUKSEK (~12.3 km)
        _ => [5, 3, 3, 3, 3, 3, 3, 4, 4, 12], // ULTRA (~24.6 km)
    }
}

/// Verilen özel yarıçap değeriyle (`r`) üst kademeye tam `2x` hizalı X/Z aralığı.
#[inline]
pub fn lod_aligned_xz_range_r(lod: usize, center_c: i32, r: i32) -> (i32, i32) {
    if lod < 9 {
        let p = center_c.div_euclid(2);
        let rad = r.clamp(1, 6);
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
        4 => (0, 63), // 64 m/chunk -> 0..4,096 m (3,450 m zirveleri kesmez)
        5 => (0, 31), // 128 m/chunk -> 0..4,096 m (LOD 4 ile tam 2x hizalı)
        6 => (0, 15), // 256 m/chunk -> 0..4,096 m (LOD 5 ile tam 2x hizalı)
        7 => (0, 7),  // 512 m/chunk -> 0..4,096 m
        8 => (0, 3),  // 1,024 m/chunk -> 0..4,096 m
        _ => (0, 1),  // 2,048 m/chunk -> 0..4,096 m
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
struct StreamJob {
    key: ChunkKey,
    /// Daha düşük skor = daha yüksek öncelik: `(tier, behind, dist_sq)`
    tier: u8,
    behind: u8,
    underground: u8,
    caves_allowed: bool,
    dist_sq: f32,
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

struct SharedStreamQueue {
    jobs: BinaryHeap<StreamJob>,
    shutdown: bool,
}

#[inline]
fn parent_key(key: ChunkKey) -> Option<ChunkKey> {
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
fn all_v2v_children_loaded(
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
fn all_lod0_children_loaded(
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
fn is_parent_covered(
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
fn has_visible_ancestor(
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
fn is_chunk_in_visible_cone(key: ChunkKey, player_pos: Vec3, fwd_xz: Vec3) -> bool {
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
fn is_ridge_occluded(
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
fn make_stream_job(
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

/// 6 halkalı (`12.5 cm .. 4.0 m`, canlı kalite ayarlı) 3B (X, Y, Z) sonsuz asenkron Greedy-Mesh akış yöneticisi.
pub struct InfiniteChunkStreamer {
    seed: u64,
    loaded: HashSet<ChunkKey>,
    pending: HashSet<ChunkKey>,
    last_centers: [(i32, i32, i32); LOD_COUNT],
    last_zoom_centers: Option<[(i32, i32, i32); 3]>,
    last_fwd_xz: Vec3,
    smoothed_fwd_xz: Vec3,
    lod_quality: u8,
    lod_radii: [i32; LOD_COUNT],
    forward_shift_ratio: f32,
    last_effective_quality: u8,
    last_min_lod: u8,
    max_active_lod: u8,
    last_ridge_pos: Vec3,
    quality_dirty: bool,
    initialized: bool,
    last_player_underground: bool,
    last_deep_enclosed: bool,
    true_covered_parents: HashSet<ChunkKey>,
    cached_hidden: HashSet<ChunkKey>,
    col_bounds: HashMap<(u8, i32, i32), (i32, i32)>,
    hidden_dirty: bool,
    update_tick: u32,
    job_queue: Arc<(Mutex<SharedStreamQueue>, Condvar)>,
    res_rx: Receiver<StreamedChunkResult>,
    workers: Vec<JoinHandle<()>>,
}

impl InfiniteChunkStreamer {
    pub fn new(seed: u64, initial_loaded: impl IntoIterator<Item = ChunkKey>) -> Self {
        let loaded: HashSet<ChunkKey> = initial_loaded.into_iter().collect();
        let job_queue = Arc::new((
            Mutex::new(SharedStreamQueue {
                jobs: BinaryHeap::new(),
                shutdown: false,
            }),
            Condvar::new(),
        ));
        let (res_tx, res_rx) = mpsc::channel::<StreamedChunkResult>();
        let worker_count = thread::available_parallelism()
            .map(|n| (n.get() / 3).clamp(1, 3))
            .unwrap_or(2);

        let mut workers = Vec::with_capacity(worker_count);
        for _ in 0..worker_count {
            let jq = Arc::clone(&job_queue);
            let tx = res_tx.clone();
            workers.push(thread::spawn(move || loop {
                let job = {
                    let (lock, cvar) = &*jq;
                    let mut guard = lock.lock().expect("Stream worker lock");
                    while guard.jobs.is_empty() && !guard.shutdown {
                        guard = cvar.wait(guard).expect("Stream worker wait");
                    }
                    if guard.shutdown {
                        break;
                    }
                    guard.jobs.pop()
                };
                let Some(job) = job else {
                    continue;
                };
                let (lod, cx, cy, cz) = job.key;
                let vox_m = LOD_VOXEL_M[lod as usize];
                let span = GREEDY_CHUNK_SIZE as f32 * vox_m;
                let mut origin = [cx as f32 * span, cy as f32 * span, cz as f32 * span];
                let (mesh, padded_lod0) = if use_smooth_for_lod(lod) {
                    let m = smooth_mesh_chunk(cx, cy, cz, vox_m, seed);
                    origin[1] = m.smooth_base_y;
                    (m, None)
                } else {
                    let detail_flora = lod == 0;
                    let padded = generate_landscape_chunk_ex(
                        cx,
                        cy,
                        cz,
                        vox_m,
                        seed,
                        detail_flora,
                        false,
                        job.caves_allowed,
                    );
                    let mesh = greedy_mesh_chunk(&padded, origin[1], vox_m);
                    let padded_lod0 = if lod == 0 && !mesh.is_empty() {
                        Some(padded)
                    } else {
                        None
                    };
                    (mesh, padded_lod0)
                };
                let res = StreamedChunkResult {
                    key: job.key,
                    origin,
                    voxel_m: vox_m,
                    mesh,
                    padded_lod0,
                };
                if tx.send(res).is_err() {
                    break;
                }
            }));
        }

        let true_covered_parents = HashSet::new();
        Self {
            seed,
            loaded,
            pending: HashSet::new(),
            last_centers: [(i32::MAX, i32::MAX, i32::MAX); LOD_COUNT],
            last_zoom_centers: None,
            last_fwd_xz: Vec3::Z,
            smoothed_fwd_xz: Vec3::Z,
            lod_quality: 1, // Varsayılan ORTA (~6.1 km ufuk)
            lod_radii: lod_preset_radii(1),
            forward_shift_ratio: 0.35,
            last_effective_quality: 1,
            last_min_lod: 0,
            max_active_lod: 9,
            last_ridge_pos: Vec3::splat(f32::MAX),
            quality_dirty: false,
            initialized: false,
            last_player_underground: false,
            last_deep_enclosed: false,
            true_covered_parents,
            cached_hidden: HashSet::new(),
            col_bounds: HashMap::with_capacity(2048),
            hidden_dirty: true,
            update_tick: 0,
            job_queue,
            res_rx,
            workers,
        }
    }

    pub fn set_lod_quality(&mut self, quality: u8) {
        let q = quality.min(3);
        let preset = lod_preset_radii(q);
        if self.lod_quality != q || self.lod_radii != preset || self.max_active_lod != 9 {
            self.lod_quality = q;
            self.lod_radii = preset;
            self.max_active_lod = 9;
            self.quality_dirty = true;
        }
    }

    pub fn set_max_active_lod(&mut self, max_lod: u8) {
        let m = max_lod.min((LOD_COUNT - 1) as u8);
        if self.max_active_lod != m {
            self.max_active_lod = m;
            self.quality_dirty = true;
        }
    }

    /// Minecraft tarzı `16 m` ana chunk cinsinden görüş mesafesini ayarlar (`2..=1536` chunk).
    pub fn set_render_chunks(&mut self, chunks_16m: u16) {
        let (q, max_lod, preset): (u8, u8, [i32; LOD_COUNT]) = match chunks_16m {
            0..=2 => (0, 2, [2, 1, 1, 1, 1, 1, 1, 1, 1, 1]),
            3..=4 => (0, 2, [2, 2, 2, 1, 1, 1, 1, 1, 1, 1]),
            5..=8 => (0, 3, [3, 2, 2, 2, 1, 1, 1, 1, 1, 1]),
            9..=12 => (0, 4, [3, 2, 2, 2, 1, 1, 1, 1, 1, 1]),
            13..=16 => (0, 4, [3, 2, 2, 2, 2, 1, 1, 1, 1, 1]),
            17..=32 => (0, 5, [3, 2, 2, 2, 2, 2, 1, 1, 1, 1]),
            33..=64 => (0, 6, [3, 2, 2, 2, 2, 2, 2, 1, 1, 1]),
            65..=128 => (0, 7, [3, 2, 2, 2, 2, 2, 2, 2, 1, 1]),
            129..=256 => (0, 8, [3, 2, 2, 2, 2, 2, 2, 3, 2, 1]),
            257..=512 => (1, 9, lod_preset_radii(1)),
            513..=768 => (2, 9, lod_preset_radii(2)),
            _ => (3, 9, lod_preset_radii(3)),
        };
        if self.lod_quality != q || self.lod_radii != preset || self.max_active_lod != max_lod {
            self.lod_quality = q;
            self.lod_radii = preset;
            self.max_active_lod = max_lod;
            self.quality_dirty = true;
        }
    }

    pub fn lod_radii(&self) -> [i32; LOD_COUNT] {
        self.lod_radii
    }

    pub fn set_lod_radius(&mut self, lod: usize, radius: i32) {
        if lod >= LOD_COUNT {
            return;
        }
        let max_r = if lod == 9 { 16 } else { 6 };
        let clamped = radius.clamp(1, max_r);
        if self.lod_radii[lod] != clamped {
            self.lod_radii[lod] = clamped;
            self.quality_dirty = true;
        }
    }

    pub fn set_forward_shift_ratio(&mut self, ratio: f32) {
        let r = ratio.clamp(0.0, 0.55);
        if (self.forward_shift_ratio - r).abs() > 1e-3 {
            self.forward_shift_ratio = r;
            self.quality_dirty = true;
        }
    }

    pub fn update(
        &mut self,
        player_pos: Vec3,
        cam_forward: Vec3,
        zoom_focus: Option<Vec3>,
        max_drain_per_frame: usize,
    ) -> StreamTick {
        self.update_with_cover(player_pos, cam_forward, zoom_focus, max_drain_per_frame, false)
    }

    pub fn update_with_cover(
        &mut self,
        player_pos: Vec3,
        cam_forward: Vec3,
        zoom_focus: Option<Vec3>,
        max_drain_per_frame: usize,
        overhead_cover: bool,
    ) -> StreamTick {
        self.update_tick = self.update_tick.wrapping_add(1);
        let smooth_mode = smooth_terrain_enabled();
        let quality = if player_pos.y > 1500.0 {
            self.lod_quality.max(2)
        } else {
            self.lod_quality
        };
        let fwd_xz = Vec3::new(cam_forward.x, 0.0, cam_forward.z).normalize_or_zero();
        if fwd_xz.length_squared() > 0.01 {
            if !self.initialized {
                self.smoothed_fwd_xz = fwd_xz;
            } else {
                self.smoothed_fwd_xz = self.smoothed_fwd_xz.lerp(fwd_xz, 0.08).normalize_or_zero();
            }
        }
        let shift_dir = if self.smoothed_fwd_xz.length_squared() > 0.01 {
            self.smoothed_fwd_xz
        } else {
            fwd_xz
        };
        // Yüksekte uçarken ince LOD'ların boş gökyüzünde kalmasını önle: zemin yüksekliğine çıpala!
        let ground_y =
            sample_landscape_height_m(player_pos.x, player_pos.z, self.seed).max(LANDSCAPE_WATER_Y_M);
        let agl = (player_pos.y - ground_y).max(0.0);
        let min_active_lod: u8 = match self.last_min_lod {
            0 => {
                if agl > 135.0 {
                    2
                } else if agl > 55.0 {
                    1
                } else {
                    0
                }
            }
            1 => {
                if agl > 135.0 {
                    2
                } else if agl < 42.0 {
                    0
                } else {
                    1
                }
            }
            _ => {
                if agl < 42.0 {
                    0
                } else if agl < 110.0 {
                    1
                } else {
                    2
                }
            }
        };
        let min_active_lod = min_active_lod.min(self.max_active_lod);
        let min_lod_changed = min_active_lod != self.last_min_lod;
        let anchor_y = player_pos.y.min(ground_y + 18.0).max(MIN_WORLD_Y_M);
        let mut centers = [(0i32, 0i32, 0i32); LOD_COUNT];
        for lod in 0..LOD_COUNT {
            let span = GREEDY_CHUNK_SIZE as f32 * LOD_VOXEL_M[lod];
            let min_cy = (MIN_WORLD_Y_M / span).floor() as i32;
            // Bakış yönüne hafif öne kaydırma (ayarlardan değiştirilebilir)
            let forward_shift_m = if lod <= 6 {
                let (rx0, rx1) = lod_aligned_xz_range_r(lod, 0, self.lod_radii[lod]);
                let half_span_m = ((rx1 - rx0 + 1) as f32 * 0.5) * span;
                half_span_m * self.forward_shift_ratio
            } else {
                0.0
            };
            let cx_pos = player_pos.x + shift_dir.x * forward_shift_m;
            let cz_pos = player_pos.z + shift_dir.z * forward_shift_m;
            centers[lod] = (
                (cx_pos / span).floor() as i32,
                ((anchor_y / span).floor() as i32).max(min_cy),
                (cz_pos / span).floor() as i32,
            );
        }

        let zoom_centers: Option<[(i32, i32, i32); 3]> = zoom_focus.map(|zp| {
            let zg = sample_landscape_height_m(zp.x, zp.z, self.seed).max(LANDSCAPE_WATER_Y_M);
            let z_anc_y = zp.y.min(zg + 12.0).max(zg - 4.0).max(MIN_WORLD_Y_M);
            std::array::from_fn(|lod| {
                let span = GREEDY_CHUNK_SIZE as f32 * LOD_VOXEL_M[lod];
                let min_cy = (MIN_WORLD_Y_M / span).floor() as i32;
                (
                    (zp.x / span).floor() as i32,
                    ((z_anc_y / span).floor() as i32).max(min_cy),
                    (zp.z / span).floor() as i32,
                )
            })
        });

        let radii_cur = self.lod_radii;
        let surf_cy_lod0 = ((ground_y / (GREEDY_CHUNK_SIZE as f32 * LOD_VOXEL_M[0])).ceil() as i32) + 2;
        let in_box = |col_bounds_map: &HashMap<(u8, i32, i32), (i32, i32)>,
                      key: ChunkKey,
                      center: (i32, i32, i32),
                      q_use: u8|
         -> bool {
            let (lod, cx, cy, cz) = key;
            let (ccx, ccy, ccz) = center;
            let r_use = if q_use == quality {
                radii_cur[lod as usize]
            } else {
                lod_preset_radii(q_use)[lod as usize]
            };
            let (x_min, x_max) = lod_aligned_xz_range_r(lod as usize, ccx, r_use);
            let (z_min, z_max) = lod_aligned_xz_range_r(lod as usize, ccz, r_use);
            if cx < x_min - 1 || cx > x_max + 1 || cz < z_min - 1 || cz > z_max + 1 {
                return false;
            }
            // Dik dağ yamacı / derin vadi chunk'ları sütunun gerçek yüzey bandı (`col_bounds`) içindeyse
            // oyuncu yüksekliğine bağlı `lod_cy_range` yüzünden erken boşaltılmaz!
            if let Some(&(cmin, cmax)) = col_bounds_map.get(&(lod, cx, cz)) {
                if cy >= cmin - 1 && cy <= cmax + 1 {
                    return true;
                }
            }
            let (cy_min, mut cy_max) = lod_cy_range(lod as usize, ccy);
            if lod == 0 && (cx - ccx).abs() <= 2 && (cz - ccz).abs() <= 2 {
                cy_max = cy_max.max(surf_cy_lod0);
            }
            let span = GREEDY_CHUNK_SIZE as f32 * LOD_VOXEL_M[lod as usize];
            let min_cy = (MIN_WORLD_Y_M / span).floor() as i32;
            cy >= (cy_min - 1).max(min_cy) && cy <= cy_max + 1
        };

        let in_proc_cave = player_pos.y < ground_y
            && crate::terrain_noise::sample_cave_override_with_water(
                player_pos.x,
                player_pos.y,
                player_pos.z,
                ground_y,
                LANDSCAPE_WATER_Y_M,
                0.3,
                self.seed,
                true,
            )
            .is_some();
        let player_underground = overhead_cover || in_proc_cave || player_pos.y < ground_y - 3.0;
        let deep_enclosed_cave =
            player_underground && (overhead_cover || in_proc_cave) && player_pos.y < ground_y - 16.0;
        let eff_max_active_lod = if deep_enclosed_cave {
            self.max_active_lod.min(3)
        } else {
            self.max_active_lod
        };
        let in_keep_range =
            |col_bounds_map: &HashMap<(u8, i32, i32), (i32, i32)>, key: ChunkKey| -> bool {
                let (lod, cx, cy, cz) = key;
                if !player_underground && lod <= 3 {
                    if let Some(&(cmin, _)) = col_bounds_map.get(&(lod, cx, cz)) {
                        if cy < cmin {
                            return false;
                        }
                    }
                }
                if lod >= min_active_lod
                    && lod <= eff_max_active_lod
                    && in_box(col_bounds_map, key, centers[lod as usize], quality)
                {
                    return true;
                }
                if lod < 3 {
                    if let Some(zc) = zoom_centers {
                        return in_box(col_bounds_map, key, zc[lod as usize], quality.min(1));
                    }
                }
                false
            };

        let mut evicted = Vec::new();
        let mut force_hidden_recompute = false;
        let mut cached_hidden_changed = false;
        let underground_changed = player_underground != self.last_player_underground;
        let deep_changed = deep_enclosed_cave != self.last_deep_enclosed;
        let quality_changed =
            !self.initialized || self.quality_dirty || quality != self.last_effective_quality;
        let zoom_changed = zoom_centers != self.last_zoom_centers;
        let ridge_moved = self.initialized
            && ((player_pos - self.last_ridge_pos).length_squared() > 16.0 * 16.0
                || (player_pos.y - self.last_ridge_pos.y).abs() > 4.0);
        let centers_changed = quality_changed
            || underground_changed
            || deep_changed
            || min_lod_changed
            || ridge_moved
            || centers != self.last_centers
            || zoom_changed;
        let turned = fwd_xz.dot(self.last_fwd_xz) < 0.90;

        // Merkez, LOD kalitesi, Z zoom odağı veya bakış yönü (~25°) değiştiyse arkada kalanları boşalt ve önündekileri kuyruğa al!
        // Önemli: sütun yükseklik örneklemesi (sample_landscape_height_m) mutex KILIDINI ALMADAN önce yapılır!
        if centers_changed || turned {
            self.last_fwd_xz = fwd_xz;
            let mut candidate_jobs: Vec<(ChunkKey, u8)> = Vec::new();

            if centers_changed {
                // 1. Menzil dışına çıkan chunk'ları (histerezis +1 ile) boşalt
                let to_evict: Vec<ChunkKey> = self
                    .loaded
                    .iter()
                    .copied()
                    .filter(|&k| !in_keep_range(&self.col_bounds, k))
                    .collect();
                for key in to_evict {
                    self.loaded.remove(&key);
                    self.true_covered_parents.remove(&key);
                    if let Some(p) = parent_key(key) {
                        self.true_covered_parents.remove(&p);
                    }
                    self.hidden_dirty = true;
                    force_hidden_recompute = true;
                    evicted.push(key);
                }

                let col_bounds_ro = &self.col_bounds;
                self.pending.retain(|&k| in_keep_range(col_bounds_ro, k));

                // Oyuncu mağaraya / kazılan tünele girdiğinde mevcut LOD 0..3'ü ekrandan silmeden
                // (`self.loaded` korunur -> `LOD 4` üstüne patlamaz!) arka planda mağaralı olarak
                // yeniden kuyruğa alıyoruz.
                let requeue_caves = underground_changed && player_underground;

                // 2. Yeni işleri ve LOD 0..9 sütun yükseklik sınırlarını mutex dışında hesapla.
                // Önce tüm sütun sınırları (col_bounds) doldurulur ki make_stream_job içinde all_lod0_children_loaded doğru çalışsın!
                let seed = self.seed;
                let col_bounds = &mut self.col_bounds;
                if min_lod_changed || quality_changed || deep_changed {
                    col_bounds.retain(|&(l, _, _), _| l >= min_active_lod && l <= eff_max_active_lod);
                }
                let loaded = &self.loaded;
                let pending = &mut self.pending;
                let mut enqueue_box = |lod: usize, center: (i32, i32, i32), q_use: u8, clear_lod: bool| {
                    let (ccx, ccy, ccz) = center;
                    let r_use = if q_use == quality {
                        radii_cur[lod]
                    } else {
                        lod_preset_radii(q_use)[lod]
                    };
                    let (x_min, x_max) = lod_aligned_xz_range_r(lod, ccx, r_use);
                    let (z_min, z_max) = lod_aligned_xz_range_r(lod, ccz, r_use);
                    let (cy_min, cy_max) = lod_cy_range(lod, ccy);
                    let span = GREEDY_CHUNK_SIZE as f32 * LOD_VOXEL_M[lod];
                    let smooth = use_smooth_for_lod(lod as u8);
                    if clear_lod {
                        col_bounds.retain(|&(l, _, _), _| l != lod as u8);
                    }

                    for cz in z_min..=z_max {
                        let wz0 = cz as f32 * span;
                        for cx in x_min..=x_max {
                            let wx0 = cx as f32 * span;
                            let (col_cy_min, col_cy_max, col_surf_min_h, col_surf_max_h) =
                                if smooth {
                                    (cy_min, cy_max, 0.0f32, 0.0f32)
                                } else {
                                let (col_min_h, col_max_h) = if lod < 2 {
                                    let mut mn = f32::MAX;
                                    let mut mx = LANDSCAPE_WATER_Y_M;
                                    for &(ox, oz) in &[
                                        (0.0f32, 0.0f32),
                                        (1.0, 0.0),
                                        (0.0, 1.0),
                                        (1.0, 1.0),
                                        (0.5, 0.5),
                                    ] {
                                        let h = sample_landscape_height_m(
                                            wx0 + ox * span,
                                            wz0 + oz * span,
                                            seed,
                                        );
                                        if h < mn {
                                            mn = h;
                                        }
                                        if h > mx {
                                            mx = h;
                                        }
                                    }
                                    (mn, mx)
                                } else {
                                    // LOD 2..9: geniş sütun içi vadi çöküntülerini kaçırmamak için 3×3 örnekleme
                                    let mut mn = f32::MAX;
                                    let mut mx = LANDSCAPE_WATER_Y_M;
                                    for &oz in &[0.0f32, 0.5, 1.0] {
                                        for &ox in &[0.0f32, 0.5, 1.0] {
                                            let h = sample_landscape_height_m(
                                                wx0 + ox * span,
                                                wz0 + oz * span,
                                                seed,
                                            );
                                            if h < mn {
                                                mn = h;
                                            }
                                            if h > mx {
                                                mx = h;
                                            }
                                        }
                                    }
                                    (mn, mx)
                                };

                                let vox_m = LOD_VOXEL_M[lod];
                                let min_world_cy = (MIN_WORLD_Y_M / span).floor() as i32;
                                let max_world_cy = (4096.0 / span).ceil() as i32;
                                if lod == 0 {
                                    // Dik dağ/vadi yüzeyleri oyuncu `cy_min..cy_max` penceresine sıkıştırılmaz;
                                    // `col_min_h - 16.0` sığ mağara girişlerini ve uçurum oyuklarını gökyüzü deliksiz kapatır.
                                    let top = (((col_max_h + 28.0) / span).floor() as i32)
                                        .clamp(min_world_cy, max_world_cy);
                                    let surf_bot = (((col_min_h - 16.0) / span).floor() as i32)
                                        .clamp(min_world_cy, top);
                                    let bot = if !player_underground {
                                        surf_bot
                                    } else {
                                        (cy_min - 2).min(surf_bot).clamp(min_world_cy, top)
                                    };
                                    (bot, top, col_min_h, col_max_h)
                                } else if lod == 1 {
                                    let top = (((col_max_h + 28.0) / span).floor() as i32)
                                        .clamp(min_world_cy, max_world_cy);
                                    let surf_bot = (((col_min_h - 24.0) / span).floor() as i32)
                                        .clamp(min_world_cy, top);
                                    let bot = if !player_underground {
                                        surf_bot
                                    } else {
                                        (cy_min - 2).min(surf_bot).clamp(min_world_cy, top)
                                    };
                                    (bot, top, col_min_h, col_max_h)
                                } else if lod <= 3 {
                                    let top = (((col_max_h + 32.0) / span).floor() as i32)
                                        .clamp(min_world_cy, max_world_cy);
                                    let m = 24.0f32.max(vox_m * 4.0);
                                    let surf_bot = (((col_min_h - m) / span).floor() as i32)
                                        .clamp(min_world_cy, top);
                                    let bot = if !player_underground {
                                        surf_bot
                                    } else {
                                        cy_min.min(surf_bot).clamp(min_world_cy, top)
                                    };
                                    (bot, top, col_min_h, col_max_h)
                                } else if lod <= 8 {
                                    let top = (((col_max_h + span.max(128.0)) / span).floor()
                                        as i32)
                                        .min(cy_max);
                                    let m = 48.0f32.max(vox_m * 2.0);
                                    let bot = (((col_min_h - m) / span).floor() as i32)
                                        .max(cy_min)
                                        .min(top);
                                    (bot, top, col_min_h, col_max_h)
                                } else {
                                    let top = (((col_max_h + 256.0) / span).floor() as i32)
                                        .max(cy_min)
                                        .min(cy_max);
                                    let m = 48.0f32.max(vox_m * 2.0);
                                    let bot = (((col_min_h - m) / span).floor() as i32)
                                        .max(cy_min)
                                        .min(top);
                                    (bot, top, col_min_h, col_max_h)
                                }
                            };
                            if clear_lod && !player_underground && (1..=4).contains(&lod) {
                                let p_span = span * 2.0;
                                let px0 = cx.div_euclid(2) as f32 * p_span;
                                let pz0 = cz.div_euclid(2) as f32 * p_span;
                                let pdx = (px0 - player_pos.x)
                                    .max(0.0)
                                    .max(player_pos.x - (px0 + p_span));
                                let pdz = (pz0 - player_pos.z)
                                    .max(0.0)
                                    .max(player_pos.z - (pz0 + p_span));
                                let actual_top_y =
                                    (col_surf_max_h + 24.0).max(LANDSCAPE_WATER_Y_M + 24.0);
                                if pdx * pdx + pdz * pdz > 128.0 * 128.0
                                    && is_ridge_occluded(
                                        player_pos,
                                        wx0 + 0.5 * span,
                                        actual_top_y,
                                        wz0 + 0.5 * span,
                                        seed,
                                    )
                                {
                                    continue;
                                }
                            }
                            col_bounds.insert((lod as u8, cx, cz), (col_cy_min, col_cy_max));

                            let force_cave_refresh = requeue_caves && lod <= 3;
                            for cy in col_cy_min..=col_cy_max {
                                let key = (lod as u8, cx, cy, cz);
                                if (force_cave_refresh || !loaded.contains(&key))
                                    && !pending.contains(&key)
                                {
                                    pending.insert(key);
                                    let underground = if !smooth
                                        && lod <= 3
                                        && ((cy + 1) as f32 * span) < col_surf_min_h - 4.0
                                    {
                                        1u8
                                    } else {
                                        0u8
                                    };
                                    candidate_jobs.push((key, underground));
                                }
                            }
                        }
                    }
                };

                for lod in 0..LOD_COUNT {
                    if lod < min_active_lod as usize || lod > eff_max_active_lod as usize {
                        continue;
                    }
                    if quality_changed
                        || underground_changed
                        || deep_changed
                        || min_lod_changed
                        || (ridge_moved && (1..=4).contains(&lod))
                        || centers[lod] != self.last_centers[lod]
                    {
                        enqueue_box(lod, centers[lod], quality, true);
                    }
                }
                if let Some(zc) = zoom_centers {
                    let prev_zc = self.last_zoom_centers;
                    for lod in 0..3 {
                        if quality_changed || underground_changed || prev_zc.map_or(true, |p| p[lod] != zc[lod]) {
                            enqueue_box(lod, zc[lod], quality.min(1), false);
                        }
                    }
                }

                // Oyuncu yüzeye çıktığında artık gereksiz olan derin yeraltı LOD 0..3 chunk'larını boşalt
                if !player_underground {
                    let col_bounds_ref = &self.col_bounds;
                    let deep_evict: Vec<ChunkKey> = self
                        .loaded
                        .iter()
                        .copied()
                        .filter(|&(lod, cx, cy, cz)| {
                            lod <= 3
                                && col_bounds_ref
                                    .get(&(lod, cx, cz))
                                    .is_some_and(|&(cmin, _)| cy < cmin)
                        })
                        .collect();
                    for key in deep_evict {
                        self.loaded.remove(&key);
                        self.true_covered_parents.remove(&key);
                        if let Some(p) = parent_key(key) {
                            self.true_covered_parents.remove(&p);
                        }
                        self.hidden_dirty = true;
                        force_hidden_recompute = true;
                        evicted.push(key);
                    }
                    self.pending.retain(|&(lod, cx, cy, cz)| {
                        lod > 3
                            || col_bounds_ref
                                .get(&(lod, cx, cz))
                                .is_none_or(|&(cmin, _)| cy >= cmin)
                    });
                }

                self.initialized = true;
                self.quality_dirty = false;
                self.last_player_underground = player_underground;
                self.last_deep_enclosed = deep_enclosed_cave;
                self.last_effective_quality = quality;
                self.last_min_lod = min_active_lod;
                self.last_centers = centers;
                self.last_ridge_pos = player_pos;
                self.last_zoom_centers = zoom_centers;
            }

            let r0_use = self.lod_radii[0].min(3);
            let (x0_min, x0_max) = lod_aligned_xz_range_r(0, centers[0].0, r0_use);
            let (z0_min, z0_max) = lod_aligned_xz_range_r(0, centers[0].2, r0_use);
            let (cy0_min, cy0_max) = lod_cy_range(0, centers[0].1);
            let lod0_span = GREEDY_CHUNK_SIZE as f32 * LOD_VOXEL_M[0];
            let (lod0_cy_min, lod0_cy_max) = if !player_underground {
                let mut mn = i32::MAX;
                let mut mx = i32::MIN;
                for cz in z0_min..=z0_max {
                    for cx in x0_min..=x0_max {
                        if let Some(&(cmin, cmax)) = self.col_bounds.get(&(0, cx, cz)) {
                            mn = mn.min(cmin);
                            mx = mx.max(cmax);
                        }
                    }
                }
                if mn <= mx {
                    (mn, mx)
                } else {
                    (cy0_min, cy0_max)
                }
            } else {
                (cy0_min, cy0_max)
            };
            let lod0_bounds = [
                x0_min as f32 * lod0_span,
                (x0_max + 1) as f32 * lod0_span,
                z0_min as f32 * lod0_span,
                (z0_max + 1) as f32 * lod0_span,
                lod0_cy_min as f32 * lod0_span,
                (lod0_cy_max + 1) as f32 * lod0_span,
            ];

            let new_jobs: Vec<StreamJob> = candidate_jobs
                .into_iter()
                .map(|(key, underground)| {
                    make_stream_job(
                        self.seed,
                        key,
                        underground,
                        player_underground,
                        player_pos,
                        fwd_xz,
                        zoom_focus,
                        lod0_bounds,
                        &self.loaded,
                        &self.col_bounds,
                    )
                })
                .collect();

            // Bekleyen işlerin önceliklerini güncel kamera konumu & bakış yönüne göre yeniden hesapla (sadece heap işlemi)!
            let (lock, cvar) = &*self.job_queue;
            let mut guard = lock.lock().expect("Stream queue retain lock");
            let mut kept_vec: Vec<StreamJob> = guard
                .jobs
                .drain()
                .filter(|j| self.pending.contains(&j.key))
                .map(|j| {
                    make_stream_job(
                        self.seed,
                        j.key,
                        j.underground,
                        player_underground,
                        player_pos,
                        fwd_xz,
                        zoom_focus,
                        lod0_bounds,
                        &self.loaded,
                        &self.col_bounds,
                    )
                })
                .collect();
            kept_vec.extend(new_jobs);
            let fast_flight = agl > 55.0 && !player_underground && zoom_focus.is_none();
            if fast_flight {
                kept_vec.retain(|j| {
                    if j.behind != 0 && j.key.0 <= 2 {
                        self.pending.remove(&j.key);
                        false
                    } else {
                        true
                    }
                });
            }
            guard.jobs = BinaryHeap::from(kept_vec);
            cvar.notify_all();
        }

        // 3. Arka planda hazır olan chunk'ları topla (boş/menzil dışı eski sonuçlar bütçeyi yemez; 4 MiB/kare tavanı!)
        const MAX_DRAIN_BYTES_PER_FRAME: usize = 2 * 1024 * 1024;
        let mut added = Vec::with_capacity(max_drain_per_frame);
        let mut drained_non_empty = 0usize;
        let mut drained_bytes = 0usize;
        let mut total_popped = 0usize;
        while drained_non_empty < max_drain_per_frame
            && (drained_non_empty == 0 || drained_bytes < MAX_DRAIN_BYTES_PER_FRAME)
            && total_popped < max_drain_per_frame * 8
        {
            match self.res_rx.try_recv() {
                Ok(res) => {
                    total_popped += 1;
                    self.pending.remove(&res.key);
                    if in_keep_range(&self.col_bounds, res.key) {
                        if self.loaded.insert(res.key) {
                            self.hidden_dirty = true;
                            if !smooth_mode {
                                let k = res.key;
                                if k.0 >= 1 && is_parent_covered(&self.loaded, &self.col_bounds, k) {
                                    self.true_covered_parents.insert(k);
                                    if self.cached_hidden.insert(k) {
                                        cached_hidden_changed = true;
                                    }
                                } else {
                                    // Parent daha erken gelip hali hazırda görünür çocukları/torunları varsa anında yeniden hesapla
                                    if k.0 >= 1 {
                                        if self.loaded.len() < 3000 || use_smooth_for_lod(k.0) {
                                            force_hidden_recompute = true;
                                        } else {
                                            let child_lod = k.0 - 1;
                                            'chk_child: for dz in 0..2 {
                                                for dy in 0..2 {
                                                    for dx in 0..2 {
                                                        if self.loaded.contains(&(
                                                            child_lod,
                                                            k.1 * 2 + dx,
                                                            k.2 * 2 + dy,
                                                            k.3 * 2 + dz,
                                                        )) {
                                                            force_hidden_recompute = true;
                                                            break 'chk_child;
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                    if has_visible_ancestor(&self.loaded, &self.cached_hidden, k)
                                        && self.cached_hidden.insert(k)
                                    {
                                        cached_hidden_changed = true;
                                    }
                                }
                                if let Some(p) = parent_key(k) {
                                    if self.loaded.contains(&p)
                                        && is_parent_covered(&self.loaded, &self.col_bounds, p)
                                    {
                                        self.true_covered_parents.insert(p);
                                        if self.loaded.len() < 3000 || use_smooth_for_lod(p.0) {
                                            force_hidden_recompute = true;
                                        }
                                    }
                                }
                            }
                        }
                        if !res.mesh.is_empty() {
                            drained_non_empty += 1;
                            drained_bytes += (res.mesh.vertices.len()
                                + res.mesh.water_vertices.len())
                                * std::mem::size_of::<VoxelVertex>()
                                + (res.mesh.indices.len() + res.mesh.water_indices.len())
                                    * std::mem::size_of::<u32>();
                        }
                        added.push(res);
                    }
                }
                Err(_) => break,
            }
        }

        let need_full_recompute = self.hidden_dirty
            && (force_hidden_recompute
                || self.pending.is_empty()
                || (self.update_tick & 3) == 0);

        let out_covered_parents = if need_full_recompute {
            let mut covered_parents = HashSet::new();
            for &key in &self.loaded {
                if key.0 >= 1 && is_parent_covered(&self.loaded, &self.col_bounds, key) {
                    covered_parents.insert(key);
                }
            }
            self.true_covered_parents = covered_parents;

            // Eksik kalan yarım çocuk gruplarını herhangi bir atası (LOD+1..9) hâlâ görünürken gizle (0 Z-fighting!)
            let mut hidden_chunks = self.true_covered_parents.clone();
            for &k in &self.loaded {
                if has_visible_ancestor(&self.loaded, &self.true_covered_parents, k) {
                    hidden_chunks.insert(k);
                }
            }
            self.cached_hidden = hidden_chunks;
            self.hidden_dirty = false;
            Some(self.cached_hidden.clone())
        } else if cached_hidden_changed {
            Some(self.cached_hidden.clone())
        } else {
            None
        };

        let mut visible_loaded_count = 0usize;
        let mut unseen_loaded_count = 0usize;
        for &k in &self.loaded {
            if is_chunk_in_visible_cone(k, player_pos, fwd_xz) {
                visible_loaded_count += 1;
            } else {
                unseen_loaded_count += 1;
            }
        }
        let mut visible_pending_count = 0usize;
        let mut unseen_pending_count = 0usize;
        for &k in &self.pending {
            if is_chunk_in_visible_cone(k, player_pos, fwd_xz) {
                visible_pending_count += 1;
            } else {
                unseen_pending_count += 1;
            }
        }

        StreamTick {
            added,
            evicted,
            covered_parents: out_covered_parents,
            loaded_count: self.loaded.len(),
            pending_count: self.pending.len(),
            visible_loaded_count,
            visible_pending_count,
            unseen_loaded_count,
            unseen_pending_count,
        }
    }
}

impl Drop for InfiniteChunkStreamer {
    fn drop(&mut self) {
        {
            let (lock, cvar) = &*self.job_queue;
            if let Ok(mut guard) = lock.lock() {
                guard.shutdown = true;
                guard.jobs.clear();
                cvar.notify_all();
            }
        }
        for w in self.workers.drain(..) {
            let _ = w.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_covered_parents_incremental_and_eviction() {
        let mut streamer = InfiniteChunkStreamer::new(421337, std::iter::empty());
        // Başlangıçta üst ve alt boş
        let t0 = streamer.update(Vec3::new(120.0, 70.0, -80.0), Vec3::NEG_Z, None, 32);
        assert!(t0.pending_count > 0);
        let mut drained = 0usize;
        for _ in 0..120 {
            let t = streamer.update(Vec3::new(120.0, 70.0, -80.0), Vec3::NEG_Z, None, 32);
            for r in &t.added {
                if r.key.0 == 0 && r.mesh.is_empty() {
                    assert!(
                        r.padded_lod0.is_none(),
                        "Bos LOD 0 chunk padded_lod0 tahsis etmemeli"
                    );
                }
            }
            drained += t.added.len();
            if drained > 0 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        assert!(drained > 0);
    }

    #[test]
    fn test_surface_culls_deep_underground_but_loads_in_cave() {
        let seed = 123456789u64;
        let wx = 120.0f32;
        let wz = -80.0f32;
        let ground_y = sample_landscape_height_m(wx, wz, seed).max(LANDSCAPE_WATER_Y_M);

        let mut streamer = InfiniteChunkStreamer::new(seed, std::iter::empty());
        // Oyuncu yüzeyde yürürken derin mağara chunk'ları kuyruğa alınmamalı
        let _ = streamer.update(Vec3::new(wx, ground_y + 2.0, wz), Vec3::NEG_Z, None, 0);
        let span0 = GREEDY_CHUNK_SIZE as f32 * LOD_VOXEL_M[0];
        let cx0 = (wx / span0).floor() as i32;
        let cz0 = (wz / span0).floor() as i32;
        let deep_cy0 = ((ground_y - 24.0) / span0).floor() as i32;
        assert!(
            !streamer.pending.contains(&(0, cx0, deep_cy0, cz0)),
            "Yüzeydeyken derin yeraltı LOD 0 chunk kuyruğa alınmamalı"
        );

        // Oyuncu yeraltına indiğinde derin mağara chunk'ları açılmalı
        let _ = streamer.update(Vec3::new(wx, ground_y - 12.0, wz), Vec3::NEG_Z, None, 0);
        assert!(
            streamer.pending.contains(&(0, cx0, deep_cy0, cz0))
                || streamer.loaded.contains(&(0, cx0, deep_cy0, cz0)),
            "Yeraltına inildiğinde derin LOD 0 mağara chunk'ı kuyruğa alınmalı"
        );
    }

    #[test]
    fn test_horizon_lods_prioritized_before_far_lod0() {
        let j_near_lod0 = StreamJob {
            key: (0, 0, 0, 0),
            tier: 0,
            behind: 0,
            underground: 0,
            caves_allowed: false,
            dist_sq: 100.0,
        };
        let j_lod1_cone = StreamJob {
            key: (1, 1, 0, 1),
            tier: 1,
            behind: 0,
            underground: 0,
            caves_allowed: false,
            dist_sq: 900.0,
        };
        let j_lod4_cone = StreamJob {
            key: (4, 1, 0, 1),
            tier: 4,
            behind: 0,
            underground: 0,
            caves_allowed: false,
            dist_sq: 50_000.0,
        };
        let j_far_lod0 = StreamJob {
            key: (0, 5, 0, 5),
            tier: 10,
            behind: 0,
            underground: 0,
            caves_allowed: false,
            dist_sq: 1600.0,
        };
        let j_side = StreamJob {
            key: (2, -1, 0, 1),
            tier: 14,
            behind: 0,
            underground: 0,
            caves_allowed: false,
            dist_sq: 400.0,
        };
        let j_underground = StreamJob {
            key: (1, 0, -2, 0),
            tier: 41,
            behind: 0,
            underground: 1,
            caves_allowed: true,
            dist_sq: 50.0,
        };
        let mut heap = BinaryHeap::from(vec![
            j_underground,
            j_side,
            j_far_lod0,
            j_lod4_cone,
            j_lod1_cone,
            j_near_lod0,
        ]);
        assert_eq!(heap.pop().unwrap().key, (0, 0, 0, 0));
        assert_eq!(heap.pop().unwrap().key, (1, 1, 0, 1));
        assert_eq!(heap.pop().unwrap().key, (4, 1, 0, 1));
        assert_eq!(heap.pop().unwrap().key, (0, 5, 0, 5));
        assert_eq!(heap.pop().unwrap().key, (2, -1, 0, 1));
        assert_eq!(heap.pop().unwrap().key, (1, 0, -2, 0));
    }

    #[test]
    fn test_lod4_to_9_does_not_enqueue_buried_chunks_below_col_min_h() {
        let seed = 421337u64;
        let mut streamer = InfiniteChunkStreamer::new(seed, std::iter::empty());
        let pos = Vec3::new(120.0, 120.0, -80.0);
        let _ = streamer.update(pos, Vec3::NEG_Z, None, 0);

        let mut checked_cols = 0usize;
        for lod in 4..LOD_COUNT {
            let vox_m = LOD_VOXEL_M[lod];
            let span = GREEDY_CHUNK_SIZE as f32 * vox_m;
            if use_smooth_for_lod(lod as u8) {
                for &(_, _cx, cy, _cz) in streamer.pending.iter().filter(|k| k.0 as usize == lod) {
                    assert_eq!(cy, 0, "Smooth ufuk LOD {lod} yalnizca tek katman cy=0 uretmeli");
                    checked_cols += 1;
                }
                continue;
            }
            for &(_, cx, cy, cz) in streamer.pending.iter().filter(|k| k.0 as usize == lod) {
                let wx0 = cx as f32 * span;
                let wz0 = cz as f32 * span;
                let mut col_min_h = f32::MAX;
                for &oz in &[0.0f32, 0.5, 1.0] {
                    for &ox in &[0.0f32, 0.5, 1.0] {
                        let h = sample_landscape_height_m(wx0 + ox * span, wz0 + oz * span, seed);
                        col_min_h = col_min_h.min(h);
                    }
                }
                let m = 48.0f32.max(vox_m * 2.0);
                let expected_min_cy = (((col_min_h - m) / span).floor() as i32).max(0);
                assert!(
                    cy >= expected_min_cy,
                    "LOD {lod} gomulu chunk kuyruga alinmamali: cy={cy} < expected_min_cy={expected_min_cy} (col_min_h={col_min_h})"
                );
                checked_cols += 1;
            }
        }
        assert!(checked_cols > 0, "LOD 4..9 sutunlari kontrol edilmeli");
    }

    #[test]
    fn test_ridge_occluded_chunk_is_demoted_below_visible_cone() {
        let seed = 421337u64;
        // Find a natural ridge where mid-point terrain is significantly higher than player + target chunk top
        let span = GREEDY_CHUNK_SIZE as f32 * LOD_VOXEL_M[2]; // 64m
        let mut found = None;
        'outer: for pz_i in (-2000..=2000).step_by(500) {
            for px_i in (-4000..=4000).step_by(250) {
                let px = px_i as f32;
                let pz = pz_i as f32;
                let py = sample_landscape_height_m(px, pz, seed) + 2.0;
                for &dist in &[300.0f32, 600.0, 900.0] {
                    let cx = (px / span).floor() as i32;
                    let cz = ((pz + dist) / span).floor() as i32;
                    let wx = (cx as f32 + 0.5) * span;
                    let wz = (cz as f32 + 0.5) * span;
                    let wy = sample_landscape_height_m(wx, wz, seed).max(LANDSCAPE_WATER_Y_M);
                    let cy = (wy / span).floor() as i32;
                    let chunk_top_y = ((cy as f32 + 1.0) * span + 8.0).min(wy + 32.0);
                    if is_ridge_occluded(Vec3::new(px, py, pz), wx, chunk_top_y, wz, seed) {
                        found = Some((Vec3::new(px, py, pz), cx, cy, cz));
                        break 'outer;
                    }
                }
            }
        }
        let (player_pos, cx, cy, cz) = found.expect("En az bir sirt-gizli konum bulunmali");
        let empty_loaded = HashSet::new();
        let empty_bounds = HashMap::new();
        let lod0_bounds = [0.0; 6];
        let occluded_job = make_stream_job(
            seed,
            (2, cx, cy, cz),
            0,
            false,
            player_pos,
            Vec3::Z,
            None,
            lod0_bounds,
            &empty_loaded,
            &empty_bounds,
        );
        // Same distance, but raised high above the ridge (sky-visible)
        let visible_job = make_stream_job(
            seed,
            (2, cx, cy + 12, cz),
            0,
            false,
            player_pos,
            Vec3::Z,
            None,
            lod0_bounds,
            &empty_loaded,
            &empty_bounds,
        );
        assert!(
            occluded_job.tier >= 40 && occluded_job.tier < 50,
            "Sirt arkasindaki chunk tier 40..49 olmali, gelen: {}",
            occluded_job.tier
        );
        assert!(
            visible_job.tier < 20,
            "Gorunur konideki chunk tier < 20 olmali, gelen: {}",
            visible_job.tier
        );
        assert!(visible_job > occluded_job, "Gorunur chunk daha yuksek oncelikli olmali");
    }

    #[test]
    fn test_stream_tick_splits_visible_and_unseen_counts() {
        let seed = 421337u64;
        let pos = Vec3::new(0.0, 120.0, 0.0);
        let mut streamer = InfiniteChunkStreamer::new(seed, std::iter::empty());
        let tick = streamer.update(pos, Vec3::Z, None, 0);
        assert!(tick.visible_pending_count > 0, "Görülen ön konide bekleyen chunk olmalı");
        assert!(tick.unseen_pending_count > 0, "Görülmeyen yan/arka alanda bekleyen chunk olmalı");
        assert_eq!(
            tick.visible_loaded_count + tick.unseen_loaded_count,
            tick.loaded_count
        );
        assert_eq!(
            tick.visible_pending_count + tick.unseen_pending_count,
            tick.pending_count
        );
    }

    #[test]
    fn test_high_altitude_skips_lod0_and_shifts_mid_lods_forward() {
        let seed = 421337u64;
        let wx = 0.0f32;
        let wz = 0.0f32;
        let ground_y = sample_landscape_height_m(wx, wz, seed).max(LANDSCAPE_WATER_Y_M);
        let pos = Vec3::new(wx, ground_y + 175.0, wz);
        let mut streamer = InfiniteChunkStreamer::new(seed, std::iter::empty());
        let _tick = streamer.update(pos, Vec3::Z, None, 0);

        assert_eq!(streamer.last_min_lod, 2, "175 m AGL ucusunda LOD 0 ve LOD 1 atlanmali");
        assert!(
            streamer.pending.iter().all(|&(lod, _, _, _)| lod >= 2),
            "Yuksek irtifada pending icinde lod < 2 olmamali"
        );
        assert!(
            streamer.pending.iter().any(|&(lod, _, _, _)| lod == 2),
            "LOD 2 chunk'lari yuklenmis/kuyrukta olmali"
        );

        for lod in 2..=6 {
            let span = GREEDY_CHUNK_SIZE as f32 * LOD_VOXEL_M[lod];
            let base_cz = (wz / span).floor() as i32;
            assert!(
                streamer.last_centers[lod].2 > base_cz,
                "LOD {lod} merkezi (+Z bakis yonune) ileri kaymis olmali: center_cz={}, base_cz={base_cz}",
                streamer.last_centers[lod].2
            );
        }
    }

    #[test]
    fn test_near_lod0_is_not_hidden_by_smooth_horizon_parent() {
        let seed = 421337u64;
        let ground_y = sample_landscape_height_m(0.0, 0.0, seed).max(LANDSCAPE_WATER_Y_M);
        let pos = Vec3::new(0.0, ground_y + 2.0, 0.0);
        let mut streamer = InfiniteChunkStreamer::new(seed, std::iter::empty());
        let _ = streamer.update(pos, Vec3::Z, None, 0);

        let to_load: Vec<ChunkKey> = streamer
            .pending
            .iter()
            .copied()
            .filter(|k| k.0 <= 5)
            .collect();
        assert!(!to_load.is_empty(), "LOD 0..5 chunk'lari kuyruga alinmis olmali");
        for k in to_load {
            streamer.pending.remove(&k);
            streamer.loaded.insert(k);
        }
        streamer.hidden_dirty = true;
        let mut hidden = streamer.cached_hidden.clone();
        for _ in 0..4 {
            let tick = streamer.update(pos, Vec3::Z, None, 0);
            if let Some(h) = tick.covered_parents {
                hidden = h;
                break;
            }
        }

        assert!(
            streamer
                .loaded
                .iter()
                .filter(|k| k.0 == 5)
                .any(|k| hidden.contains(k)),
            "2x2 LOD 4 cocugu yuklu olan LOD 5 pürüzsüz ufuk chunk'i gizlenmeli"
        );
        assert!(
            streamer
                .loaded
                .iter()
                .filter(|k| k.0 == 0)
                .all(|k| !hidden.contains(k)),
            "Yakin LOD 0 chunk'lari ust smooth ufuk parent tarafindan gizlenmemeli"
        );
    }

    #[test]
    fn test_set_render_chunks_caps_max_active_lod() {
        let seed = 421337u64;
        let ground_y = sample_landscape_height_m(0.0, 0.0, seed).max(LANDSCAPE_WATER_Y_M);
        let pos = Vec3::new(0.0, ground_y + 2.0, 0.0);
        let mut streamer = InfiniteChunkStreamer::new(seed, std::iter::empty());
        streamer.set_render_chunks(8);
        let _ = streamer.update(pos, Vec3::Z, None, 0);

        assert_eq!(streamer.max_active_lod, 3, "8 chunk (128m) ayarinda tavan LOD 3 olmali");
        assert!(
            streamer.pending.iter().all(|&(lod, _, _, _)| lod <= 3),
            "8 chunk ayarinda LOD >= 4 kuyruga alinmamali"
        );
        assert!(
            streamer.pending.iter().any(|&(lod, _, _, _)| lod == 3),
            "LOD 3 yuklenmis olmali"
        );
    }

    #[test]
    fn test_ridge_occluded_mid_lods_are_skipped_from_enqueue() {
        let seed = 421337u64;
        let lod = 3usize;
        let span = GREEDY_CHUNK_SIZE as f32 * LOD_VOXEL_M[lod]; // 32 m
        let p_span = span * 2.0; // 64 m
        let mut found = None;
        'outer: for pz_i in (-2000..=2000).step_by(500) {
            for px_i in (-4000..=4000).step_by(250) {
                let px = px_i as f32;
                let pz = pz_i as f32;
                let ground_p = sample_landscape_height_m(px, pz, seed).max(LANDSCAPE_WATER_Y_M);
                let player_pos = Vec3::new(px, ground_p + 2.0, pz);
                let cx = (px / span).floor() as i32;
                let cz = ((pz + 180.0) / span).floor() as i32;
                let px0 = cx.div_euclid(2) as f32 * p_span;
                let pz0 = cz.div_euclid(2) as f32 * p_span;
                let pdx = (px0 - px).max(0.0).max(px - (px0 + p_span));
                let pdz = (pz0 - pz).max(0.0).max(pz - (pz0 + p_span));
                if pdx * pdx + pdz * pdz <= 128.0 * 128.0 {
                    continue;
                }
                let wx = (cx as f32 + 0.5) * span;
                let wz = (cz as f32 + 0.5) * span;
                let wy = sample_landscape_height_m(wx, wz, seed).max(LANDSCAPE_WATER_Y_M);
                let top_y = (((wy + 32.0) / span).floor() + 1.0) * span;
                if is_ridge_occluded(player_pos, wx, top_y, wz, seed) {
                    found = Some((player_pos, cx, cz, top_y));
                    break 'outer;
                }
            }
        }
        let (valley_pos, cx, cz, top_y) =
            found.expect("En az bir 128m disinda sirt-gizli LOD 3 sutunu bulunmali");

        let mut streamer = InfiniteChunkStreamer::new(seed, std::iter::empty());
        let _ = streamer.update(valley_pos, Vec3::Z, None, 0);
        assert!(
            !streamer
                .pending
                .iter()
                .any(|&(l, x, _, z)| l == lod as u8 && x == cx && z == cz),
            "Vadi arkasindaki sirt-gizli LOD 3 ({cx}, {cz}) kuyruga alinmamali"
        );

        let high_pos = Vec3::new(valley_pos.x, top_y + 220.0, valley_pos.z);
        let _ = streamer.update(high_pos, Vec3::Z, None, 0);
        assert!(
            streamer
                .pending
                .iter()
                .any(|&(l, x, _, z)| l == lod as u8 && x == cx && z == cz),
            "Tepeye cikildiginda ayni LOD 3 ({cx}, {cz}) kuyruga alinmali"
        );
    }

    #[test]
    fn test_deep_enclosed_cave_skips_outside_horizon_and_prioritizes_forward_caves() {
        let seed = 421337u64;
        let wx = 0.0f32;
        let wz = 0.0f32;
        let ground_y = sample_landscape_height_m(wx, wz, seed).max(LANDSCAPE_WATER_Y_M);
        let deep_pos = Vec3::new(wx, ground_y - 26.0, wz);

        let mut streamer = InfiniteChunkStreamer::new(seed, std::iter::empty());
        // Yüzeydeyken LOD 4..9 ufuk katmanları yüklenir; derin kapalı mağaraya inince dış ufuk temizlenir
        let _ = streamer.update_with_cover(Vec3::new(wx, ground_y + 2.0, wz), Vec3::NEG_Z, None, 0, false);
        assert!(
            streamer.pending.iter().any(|&(lod, _, _, _)| lod >= 4),
            "Yuzeyde LOD 4..9 ufuk chunklari kuyrukta olmali"
        );

        let _ = streamer.update_with_cover(deep_pos, Vec3::NEG_Z, None, 0, true);
        assert!(
            streamer.pending.iter().all(|&(lod, _, _, _)| lod <= 3),
            "Derin kapali magarada dis yuzey LOD 4..9 kuyruga alinmamali"
        );

        // Bakış yönündeki yeraltı LOD 2/3 mağara chunk'ı arka/yüzey chunk'larından ÖNCE yüklenmeli
        let fwd_cave = make_stream_job(
            seed,
            (2, 0, 1, -2),
            1,
            true,
            deep_pos,
            Vec3::NEG_Z,
            None,
            [-4.0, 4.0, -4.0, 4.0, 0.0, 8.0],
            &streamer.loaded,
            &streamer.col_bounds,
        );
        let behind_cave = make_stream_job(
            seed,
            (2, 0, 1, 2),
            1,
            true,
            deep_pos,
            Vec3::NEG_Z,
            None,
            [-4.0, 4.0, -4.0, 4.0, 0.0, 8.0],
            &streamer.loaded,
            &streamer.col_bounds,
        );
        let far_surface = make_stream_job(
            seed,
            (5, 0, 1, -2),
            0,
            true,
            deep_pos,
            Vec3::NEG_Z,
            None,
            [-4.0, 4.0, -4.0, 4.0, 0.0, 8.0],
            &streamer.loaded,
            &streamer.col_bounds,
        );
        assert!(
            fwd_cave > behind_cave,
            "Magarada bakis konisindeki chunk arkadakinden once gelmeli: fwd={fwd_cave:?}, behind={behind_cave:?}"
        );
        assert!(
            fwd_cave > far_surface,
            "Magarada bakis konisindeki magara chunk'i dis yuzey LOD 5'ten once gelmeli"
        );
    }

    #[test]
    fn test_fast_flight_drops_behind_lod0_to_2_jobs() {
        let seed = 421337u64;
        let wx = 0.0f32;
        let wz = 0.0f32;
        let ground_y = sample_landscape_height_m(wx, wz, seed).max(LANDSCAPE_WATER_Y_M);
        let pos = Vec3::new(wx, ground_y + 80.0, wz);
        let fwd = Vec3::Z;
        let mut streamer = InfiniteChunkStreamer::new(seed, std::iter::empty());
        let _tick = streamer.update(pos, fwd, None, 0);

        let fwd_xz = Vec3::new(fwd.x, 0.0, fwd.z).normalize_or_zero();
        let behind_lod1_or_2 = streamer.pending.iter().any(|&(lod, cx, _, cz)| {
            if lod > 2 {
                return false;
            }
            let span = GREEDY_CHUNK_SIZE as f32 * LOD_VOXEL_M[lod as usize];
            let dx = (cx as f32 + 0.5) * span - pos.x;
            let dz = (cz as f32 + 0.5) * span - pos.z;
            let d2 = dx * dx + dz * dz;
            let dir_xz = Vec3::new(dx, 0.0, dz).normalize_or_zero();
            d2 >= span * span * 2.5 && dir_xz.dot(fwd_xz) <= -0.10
        });
        assert!(
            !behind_lod1_or_2,
            "Yuksek hizli ucus sirasinda bakis arkasindaki LOD 0..2 isleri dusurulmeli"
        );
    }
}
