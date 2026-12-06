//! 6-kademeli (`12.5 cm .. 4.0 m`) 3B (X, Y, Z) sonsuz asenkron Greedy-Mesh akış motoru.

use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashSet};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};

use glam::Vec3;

use crate::greedy_mesher::{
    generate_landscape_chunk, greedy_mesh_chunk, sample_landscape_height_m, smooth_mesh_chunk,
    use_smooth_for_lod, GreedyChunkMesh, PaddedChunk, GREEDY_CHUNK_SIZE, LANDSCAPE_WATER_Y_M,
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

/// Kalite profiline göre (`0=DUSUK, 1=ORTA, 2=YUKSEK, 3=ULTRA`) üst kademeye tam `2x` hizalı X/Z aralığı.
#[inline]
pub fn lod_aligned_xz_range_q(lod: usize, center_c: i32, quality: u8) -> (i32, i32) {
    let q = (quality as usize).min(3);
    // Üst kademe (2x) biriminde yarıçaplar [LOD 0..8]; LOD 9 doğrudan chunk yarıçapı (2048 m/chunk -> ~75 km ufuk!)
    const PARENT_HALF: [[i32; 9]; 4] = [
        [1, 1, 1, 2, 2, 2, 2, 2, 2], // 0: KISA   (~4.1 km ufuk)
        [2, 2, 2, 2, 2, 2, 2, 3, 3], // 1: ORTA   (~6.1 km ufuk)
        [3, 3, 3, 3, 3, 3, 3, 3, 4], // 2: YUKSEK (~12.3 km ufuk)
        [3, 3, 3, 3, 3, 3, 3, 4, 4], // 3: ULTRA  (~24.6 km gezegen ufku)
    ];
    const FAR_RADIUS: [i32; 4] = [2, 3, 6, 12];

    if lod < 9 {
        let p = center_c.div_euclid(2);
        let r = PARENT_HALF[q][lod];
        ((p - r) * 2, (p + r + 1) * 2 - 1)
    } else {
        let r = FAR_RADIUS[q];
        (center_c - r, center_c + r)
    }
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
}

#[derive(Clone, Copy, Debug)]
struct StreamJob {
    key: ChunkKey,
    /// Daha düşük skor = daha yüksek öncelik: `(lod_tier, behind_camera, dist_sq_bits)`
    tier: u8,
    behind: u8,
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

/// 6 halkalı (`12.5 cm .. 4.0 m`, canlı kalite ayarlı) 3B (X, Y, Z) sonsuz asenkron Greedy-Mesh akış yöneticisi.
pub struct InfiniteChunkStreamer {
    seed: u64,
    loaded: HashSet<ChunkKey>,
    pending: HashSet<ChunkKey>,
    last_centers: [(i32, i32, i32); LOD_COUNT],
    last_zoom_centers: Option<[(i32, i32, i32); 3]>,
    last_fwd_xz: Vec3,
    lod_quality: u8,
    quality_dirty: bool,
    initialized: bool,
    cached_hidden: HashSet<ChunkKey>,
    hidden_dirty: bool,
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
            .map(|n| n.get().saturating_sub(1).clamp(2, 16))
            .unwrap_or(4);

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
                    let padded = generate_landscape_chunk(cx, cy, cz, vox_m, seed, detail_flora);
                    let mesh = greedy_mesh_chunk(&padded, origin[1], vox_m);
                    (mesh, if lod == 0 { Some(padded) } else { None })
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

        Self {
            seed,
            loaded,
            pending: HashSet::new(),
            last_centers: [(i32::MAX, i32::MAX, i32::MAX); LOD_COUNT],
            last_zoom_centers: None,
            last_fwd_xz: Vec3::Z,
            lod_quality: 1, // Varsayılan ORTA (~6.1 km ufuk)
            quality_dirty: false,
            initialized: false,
            cached_hidden: HashSet::new(),
            hidden_dirty: true,
            job_queue,
            res_rx,
            workers,
        }
    }

    pub fn set_lod_quality(&mut self, quality: u8) {
        let q = quality.min(3);
        if self.lod_quality != q {
            self.lod_quality = q;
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
        let quality = if player_pos.y > 1500.0 {
            self.lod_quality.max(2)
        } else {
            self.lod_quality
        };
        // Yüksekte uçarken ince LOD'ların boş gökyüzünde kalmasını önle: zemin yüksekliğine çıpala!
        let ground_y =
            sample_landscape_height_m(player_pos.x, player_pos.z, self.seed).max(LANDSCAPE_WATER_Y_M);
        let anchor_y = player_pos.y.min(ground_y + 18.0).max(MIN_WORLD_Y_M);
        let mut centers = [(0i32, 0i32, 0i32); LOD_COUNT];
        for lod in 0..LOD_COUNT {
            let span = GREEDY_CHUNK_SIZE as f32 * LOD_VOXEL_M[lod];
            let min_cy = (MIN_WORLD_Y_M / span).floor() as i32;
            centers[lod] = (
                (player_pos.x / span).floor() as i32,
                ((anchor_y / span).floor() as i32).max(min_cy),
                (player_pos.z / span).floor() as i32,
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

        let surf_cy_lod0 = ((ground_y / (GREEDY_CHUNK_SIZE as f32 * LOD_VOXEL_M[0])).ceil() as i32) + 2;
        let in_box = |key: ChunkKey, center: (i32, i32, i32), q_use: u8| -> bool {
            let (lod, cx, cy, cz) = key;
            let (ccx, ccy, ccz) = center;
            let (x_min, x_max) = lod_aligned_xz_range_q(lod as usize, ccx, q_use);
            let (z_min, z_max) = lod_aligned_xz_range_q(lod as usize, ccz, q_use);
            let (cy_min, mut cy_max) = lod_cy_range(lod as usize, ccy);
            if lod == 0 && (cx - ccx).abs() <= 2 && (cz - ccz).abs() <= 2 {
                cy_max = cy_max.max(surf_cy_lod0);
            }
            let span = GREEDY_CHUNK_SIZE as f32 * LOD_VOXEL_M[lod as usize];
            let min_cy = (MIN_WORLD_Y_M / span).floor() as i32;
            cx >= x_min - 1
                && cx <= x_max + 1
                && cz >= z_min - 1
                && cz <= z_max + 1
                && cy >= (cy_min - 1).max(min_cy)
                && cy <= cy_max + 1
        };

        let in_keep_range = |key: ChunkKey| -> bool {
            if in_box(key, centers[key.0 as usize], quality) {
                return true;
            }
            if key.0 < 3 {
                if let Some(zc) = zoom_centers {
                    return in_box(key, zc[key.0 as usize], quality.min(1));
                }
            }
            false
        };

        let mut evicted = Vec::new();
        let fwd_xz = Vec3::new(cam_forward.x, 0.0, cam_forward.z).normalize_or_zero();
        let centers_changed = !self.initialized
            || self.quality_dirty
            || centers != self.last_centers
            || zoom_centers != self.last_zoom_centers;
        let turned = fwd_xz.dot(self.last_fwd_xz) < 0.90;

        let make_job = |key: ChunkKey| -> StreamJob {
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
            let behind = if d2 < span * span * 2.5 || dot_f > -0.10 {
                0u8
            } else {
                1u8
            };
            let tier = if behind == 0 { lod } else { 10 + lod };
            let cone_w = if behind == 0 {
                (1.25 - 0.55 * dot_f.max(0.0)).max(0.45)
            } else {
                1.0
            };
            let eff_d2 = d2 * cone_w + (lod as f32) * 4.0;
            StreamJob {
                key,
                tier,
                behind,
                dist_sq: eff_d2,
            }
        };

        // Merkez, LOD kalitesi, Z zoom odağı veya bakış yönü (~25°) değiştiyse kuyruk önceliklerini tazele!
        if centers_changed || turned {
            self.last_fwd_xz = fwd_xz;
            if centers_changed {
                self.initialized = true;
                self.quality_dirty = false;
                self.last_centers = centers;
                self.last_zoom_centers = zoom_centers;

                // 1. Menzil dışına çıkan chunk'ları (histerezis +1 ile) boşalt
                let to_evict: Vec<ChunkKey> = self
                    .loaded
                    .iter()
                    .copied()
                    .filter(|&k| !in_keep_range(k))
                    .collect();
                for key in to_evict {
                    self.loaded.remove(&key);
                    self.hidden_dirty = true;
                    evicted.push(key);
                }

                self.pending.retain(|&k| in_keep_range(k));
            }

            // Bekleyen işlerin önceliklerini güncel kamera konumu & bakış yönüne göre yeniden hesapla!
            {
                let (lock, cvar) = &*self.job_queue;
                let mut guard = lock.lock().expect("Stream queue retain lock");
                let mut kept = BinaryHeap::with_capacity(guard.jobs.len());
                for j in guard.jobs.drain() {
                    if self.pending.contains(&j.key) {
                        kept.push(make_job(j.key));
                    }
                }
                if centers_changed {
                    let seed = self.seed;
                    let mut enqueue_box = |lod: usize, center: (i32, i32, i32), q_use: u8| {
                        let (ccx, ccy, ccz) = center;
                        let (x_min, x_max) = lod_aligned_xz_range_q(lod, ccx, q_use);
                        let (z_min, z_max) = lod_aligned_xz_range_q(lod, ccz, q_use);
                        let (cy_min, cy_max) = lod_cy_range(lod, ccy);
                        let span = GREEDY_CHUNK_SIZE as f32 * LOD_VOXEL_M[lod];
                        let smooth = use_smooth_for_lod(lod as u8);

                        for cz in z_min..=z_max {
                            let wz0 = cz as f32 * span;
                            for cx in x_min..=x_max {
                                let wx0 = cx as f32 * span;
                                let col_cy_max = if lod >= 4 && !smooth {
                                    let mut col_max_h = LANDSCAPE_WATER_Y_M;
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
                                        if h > col_max_h {
                                            col_max_h = h;
                                        }
                                    }
                                    (((col_max_h + span.max(256.0)) / span).ceil() as i32)
                                        .max(cy_min)
                                        .min(cy_max)
                                } else {
                                    cy_max
                                };
                                for cy in cy_min..=col_cy_max {
                                    let key = (lod as u8, cx, cy, cz);
                                    if !self.loaded.contains(&key) && !self.pending.contains(&key) {
                                        self.pending.insert(key);
                                        kept.push(make_job(key));
                                    }
                                }
                            }
                        }
                    };
                    for lod in 0..LOD_COUNT {
                        enqueue_box(lod, centers[lod], quality);
                    }
                    if let Some(zc) = zoom_centers {
                        for lod in 0..3 {
                            enqueue_box(lod, zc[lod], quality.min(1));
                        }
                    }
                }
                guard.jobs = kept;
                cvar.notify_all();
            }
        }

        // 3. Arka planda hazır olan chunk'ları topla (boş/menzil dışı eski sonuçlar bütçeyi yemez!)
        let mut added = Vec::with_capacity(max_drain_per_frame);
        let mut drained_non_empty = 0usize;
        let mut total_popped = 0usize;
        while drained_non_empty < max_drain_per_frame && total_popped < max_drain_per_frame * 8 {
            match self.res_rx.try_recv() {
                Ok(res) => {
                    total_popped += 1;
                    self.pending.remove(&res.key);
                    if in_keep_range(res.key) {
                        if self.loaded.insert(res.key) {
                            self.hidden_dirty = true;
                        }
                        if !res.mesh.is_empty() {
                            drained_non_empty += 1;
                        }
                        added.push(res);
                    }
                }
                Err(_) => break,
            }
        }

        let out_covered_parents = if self.hidden_dirty {
            let mut covered_parents = HashSet::new();
            for &(lod, cx, cy, cz) in &self.loaded {
                if lod >= 1 {
                    let child_lod = lod - 1;
                    let parent_smooth = use_smooth_for_lod(lod);
                    let child_smooth = use_smooth_for_lod(child_lod);
                    let mut all_ready = true;
                    if parent_smooth && child_smooth {
                        's2s: for dz in 0..2 {
                            for dx in 0..2 {
                                if !self
                                    .loaded
                                    .contains(&(child_lod, cx * 2 + dx, 0, cz * 2 + dz))
                                {
                                    all_ready = false;
                                    break 's2s;
                                }
                            }
                        }
                    } else if parent_smooth && !child_smooth {
                        let (cy_min, cy_max) =
                            lod_cy_range(child_lod as usize, centers[child_lod as usize].1);
                        's2v: for dz in 0..2 {
                            for dx in 0..2 {
                                for ccy in cy_min..=cy_max {
                                    if !self.loaded.contains(&(
                                        child_lod,
                                        cx * 2 + dx,
                                        ccy,
                                        cz * 2 + dz,
                                    )) {
                                        all_ready = false;
                                        break 's2v;
                                    }
                                }
                            }
                        }
                    } else {
                        'v2v: for dz in 0..2 {
                            for dy in 0..2 {
                                for dx in 0..2 {
                                    if !self.loaded.contains(&(
                                        child_lod,
                                        cx * 2 + dx,
                                        cy * 2 + dy,
                                        cz * 2 + dz,
                                    )) {
                                        all_ready = false;
                                        break 'v2v;
                                    }
                                }
                            }
                        }
                    }
                    if all_ready {
                        covered_parents.insert((lod, cx, cy, cz));
                    }
                }
            }

            // Eksik kalan yarım çocuk gruplarını herhangi bir atası (LOD+1..9) hâlâ görünürken gizle (0 Z-fighting!)
            let mut hidden_chunks = covered_parents.clone();
            for &(lod, cx, cy, cz) in &self.loaded {
                let mut ax = cx;
                let mut ay = cy;
                let mut az = cz;
                let mut has_visible_ancestor = false;
                for p_lod in (lod + 1)..(LOD_COUNT as u8) {
                    ax = ax.div_euclid(2);
                    ay = if use_smooth_for_lod(p_lod) {
                        0
                    } else {
                        ay.div_euclid(2)
                    };
                    az = az.div_euclid(2);
                    let anc = (p_lod, ax, ay, az);
                    if self.loaded.contains(&anc) && !covered_parents.contains(&anc) {
                        has_visible_ancestor = true;
                        break;
                    }
                }
                if has_visible_ancestor {
                    hidden_chunks.insert((lod, cx, cy, cz));
                }
            }
            self.cached_hidden = hidden_chunks;
            self.hidden_dirty = false;
            Some(self.cached_hidden.clone())
        } else {
            None
        };

        StreamTick {
            added,
            evicted,
            covered_parents: out_covered_parents,
            loaded_count: self.loaded.len(),
            pending_count: self.pending.len(),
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
