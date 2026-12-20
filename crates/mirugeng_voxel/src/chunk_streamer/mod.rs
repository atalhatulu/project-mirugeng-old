//! 6-kademeli (`12.5 cm .. 4.0 m`) 3B (X, Y, Z) sonsuz asenkron Greedy-Mesh akış motoru.

mod queue;
#[cfg(test)]
mod tests;

use std::collections::{BinaryHeap, HashMap, HashSet};
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use parking_lot::{Condvar, Mutex};
use std::thread::{self, JoinHandle};

use glam::Vec3;

use crate::greedy_mesher::{
    generate_landscape_chunk_ex, greedy_mesh_chunk, sample_landscape_height_m, GreedyChunkMesh,
    VoxelVertex, GREEDY_CHUNK_SIZE, LANDSCAPE_WATER_Y_M,
};

pub use queue::{
    lod_aligned_xz_range, lod_aligned_xz_range_q, lod_aligned_xz_range_r, lod_cy_range,
    lod_preset_radii, ChunkKey, StreamTick, StreamedChunkResult, LOD_COUNT, LOD_VOXEL_M,
    MIN_WORLD_Y_M,
};
use queue::{
    has_visible_ancestor, is_chunk_in_visible_cone, is_parent_covered_fast, is_ridge_occluded,
    make_stream_job, parent_key, SharedStreamQueue, StreamJob,
};

/// 2 km ada L3 iskeleti (|cx|, |cz| <= 20) VRAM'de kalıcı tutulur (~12 MB);
/// yakın L0/L1/L2 chunk'ları ise RAM'de pişmiş-mesh LRU önbelleğinde (en fazla 1.500 chunk ≈ ~60 MB) saklanır.
const ISLAND_L3_PIN_HALF: i32 = 20;
const MAX_RAM_MESH_CACHE: usize = 1500;

/// 4 halkalı (`12.5 cm .. 1.0 m`, canlı kalite ayarlı) 3B (X, Y, Z) sonsuz asenkron Greedy-Mesh akış yöneticisi.
pub struct InfiniteChunkStreamer {
    seed: u64,
    loaded: HashSet<ChunkKey>,
    pending: HashSet<ChunkKey>,
    /// Yakın (LOD 0..2) pişmiş mesh LRU önbelleği: geri dönüşlerde CPU arazi+meshing 0 ms!
    mesh_cache: HashMap<ChunkKey, (u32, [f32; 3], f32, Arc<GreedyChunkMesh>)>,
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
    cached_hidden: Arc<HashSet<ChunkKey>>,
    col_bounds: HashMap<(u8, i32, i32), (i32, i32)>,
    /// Oyuncunun kazdığı/inşa ettiği LOD 0 chunk anahtarları (arazi yüzey bandı dışında kalan
    /// havadaki yapıların da akışa ve LOD kapsamına dahil edilmesi için).
    edited_lod0: HashSet<(i32, i32, i32)>,
    /// Bu düzenlemelerden türetilen, her LOD için düzenleme içeren chunk sütunlarının dikey aralığı.
    edited_col_bounds: HashMap<(u8, i32, i32), (i32, i32)>,
    edited_dirty: bool,
    hidden_dirty: bool,
    update_tick: u32,
    cached_vis_counts: (usize, usize, usize, usize),
    job_queue: Arc<(Mutex<SharedStreamQueue>, Condvar)>,
    res_rx: Receiver<StreamedChunkResult>,
    workers: Vec<JoinHandle<()>>,
}

fn mesh_bytes(mesh: &GreedyChunkMesh) -> usize {
    (mesh.vertices.len() + mesh.water_vertices.len()) * std::mem::size_of::<VoxelVertex>()
        + (mesh.indices.len() + mesh.water_indices.len()) * std::mem::size_of::<u32>()
}

/// Bekleyen LOD 0 sayısı arttıkça kare başına sonuç toplama bütçesini katlar.
/// Doğuş/ışınlanma sonrası binlerce 2 m LOD 0 küpi beklerken sabit bütçe saniyelerce
/// kaba yüzey demekti; kuyruk boşalınca boost kendiliğinden 1'e iner.
#[inline]
pub(super) fn drain_boost(l0_pending: usize) -> u8 {
    if l0_pending > 2048 {
        6
    } else if l0_pending > 512 {
        3
    } else if l0_pending > 128 {
        2
    } else {
        1
    }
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
            .map(|n| (n.get().saturating_sub(2)).clamp(3, 8))
            .unwrap_or(3);

        let mut workers = Vec::with_capacity(worker_count);
        for _ in 0..worker_count {
            let jq = Arc::clone(&job_queue);
            let tx = res_tx.clone();
            workers.push(thread::spawn(move || loop {
                let job = {
                    let (lock, cvar) = &*jq;
                    let mut guard = lock.lock();
                    while guard.jobs.is_empty() && !guard.shutdown {
                        cvar.wait(&mut guard);
                    }
                    if guard.shutdown {
                        break;
                    }
                    guard.jobs.pop()
                };
                let Some(job) = job else {
                    continue;
                };
                let key = job.key;
                let (lod, cx, cy, cz) = key;
                let vox_m = LOD_VOXEL_M[lod as usize];
                let span = GREEDY_CHUNK_SIZE as f32 * vox_m;
                let origin = [cx as f32 * span, cy as f32 * span, cz as f32 * span];
                let detail_flora = lod == 0;
                let _ = job.caves_allowed;
                let res = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    let padded = generate_landscape_chunk_ex(
                        cx,
                        cy,
                        cz,
                        vox_m,
                        seed,
                        detail_flora,
                        lod == 0, // LOD 0 yeraltı taşı dolu üretilir: kazma/sürtmede mavi chunk boşluğu 0!
                        false, // Eski prosedürel yer altı mağaraları kapalı (kazılan yerler dolu kaya kalır)
                    );
                    let mesh = greedy_mesh_chunk(&padded, origin[1], vox_m);
                    let padded_lod0 = if lod == 0 && !mesh.is_empty() {
                        Some(padded)
                    } else {
                        None
                    };
                    StreamedChunkResult {
                        key,
                        origin,
                        voxel_m: vox_m,
                        mesh,
                        padded_lod0,
                    }
                })) {
                    Ok(r) => r,
                    Err(_) => {
                        eprintln!("[Mirugeng] Chunk worker panic: {key:?}, pending temizleniyor.");
                        StreamedChunkResult {
                            key,
                            origin,
                            voxel_m: vox_m,
                            mesh: GreedyChunkMesh::default(),
                            padded_lod0: None,
                        }
                    }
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
            mesh_cache: HashMap::with_capacity(512),
            last_centers: [(i32::MAX, i32::MAX, i32::MAX); LOD_COUNT],
            last_zoom_centers: None,
            last_fwd_xz: Vec3::Z,
            smoothed_fwd_xz: Vec3::Z,
            lod_quality: 1, // Varsayılan ORTA (LOD 0..3: 12.5 cm .. 1.0 m maks. küp)
            lod_radii: lod_preset_radii(1),
            forward_shift_ratio: 0.0,
            last_effective_quality: 1,
            last_min_lod: 0,
            max_active_lod: (LOD_COUNT - 1) as u8,
            last_ridge_pos: Vec3::splat(f32::MAX),
            quality_dirty: false,
            initialized: false,
            last_player_underground: false,
            last_deep_enclosed: false,
            true_covered_parents,
            cached_hidden: Arc::new(HashSet::new()),
            col_bounds: HashMap::with_capacity(2048),
            edited_lod0: HashSet::new(),
            edited_col_bounds: HashMap::new(),
            edited_dirty: false,
            hidden_dirty: true,
            update_tick: 0,
            cached_vis_counts: (0, 0, 0, 0),
            job_queue,
            res_rx,
            workers,
        }
    }

    /// Dünyada düzenlenmiş (kazı/inşa/geri al) LOD 0 chunk'larını akış motoruna bildirir.
    /// Böylece arazi yüzey bandının üstünde kalan hava chunk'larındaki yapılar da doğru LOD'da
    /// yüklenir, yeniden örülür ve oyuncu uzaklaşınca normal biçimde boşaltılır.
    fn record_edited_lod0(&mut self, keys: &[(i32, i32, i32)], mark_loaded: bool) -> bool {
        let mut changed = false;
        for &(cx, cy, cz) in keys {
            if mark_loaded {
                let key = (0u8, cx, cy, cz);
                if self.loaded.insert(key) {
                    changed = true;
                    self.hidden_dirty = true;
                }
            }
            if !self.edited_lod0.insert((cx, cy, cz)) {
                continue;
            }
            changed = true;
            for lod in 0..LOD_COUNT {
                let ratio = 1i32 << lod;
                let pcx = cx.div_euclid(ratio);
                let pcy = cy.div_euclid(ratio);
                let pcz = cz.div_euclid(ratio);
                let lk = (lod as u8, pcx, pcz);
                let e = self
                    .edited_col_bounds
                    .entry(lk)
                    .or_insert((pcy, pcy));
                e.0 = e.0.min(pcy);
                e.1 = e.1.max(pcy);
                // Anında mevcut sütun sınırlarına da yansıt: bir sonraki akış güncellemesindeki
                // boşaltma (evict) kontrolü henüz enqueue_box çalışmadan düzenlenmiş havadaki
                // chunk'ları yanlışlıkla menzil dışı saymasın.
                let c = self.col_bounds.entry(lk).or_insert((e.0, e.1));
                c.0 = c.0.min(e.0);
                c.1 = c.1.max(e.1);
            }
        }
        if changed {
            self.edited_dirty = true;
        }
        changed
    }

    /// Dünyada düzenlenmiş (kazı/inşa/geri al) LOD 0 chunk'larını akış motoruna bildirir.
    /// Böylece arazi yüzey bandının üstünde kalan hava chunk'larındaki yapılar da doğru LOD'da
    /// yüklenir, yeniden örülür ve oyuncu uzaklaşınca normal biçimde boşaltılır.
    pub fn register_edited_lod0_chunks(&mut self, keys: &[(i32, i32, i32)]) {
        let _ = self.record_edited_lod0(keys, false);
    }

    /// Anında düzenlenen (inşa/kazı/undo) LOD 0 chunk'larını hem kaydeder hem `loaded` işaretler;
    /// böylece GPU yükleme kapısı (`streamer.is_loaded`) onları atlamaz ve ilk kareden görünürler.
    /// Sonraki akış güncellemeleri menzil dışına çıkınca normal biçimde boşaltır.
    pub fn mark_edited_lod0_loaded(&mut self, keys: &[(i32, i32, i32)]) {
        let _ = self.record_edited_lod0(keys, true);
    }

    /// Kayıt yükleme / yeni dünya sonrası düzenleme kayıtlarını sıfırlar.
    pub fn clear_edited_lod0_chunks(&mut self) {
        self.edited_lod0.clear();
        self.edited_col_bounds.clear();
        self.edited_dirty = true;
    }

    pub fn set_lod_quality(&mut self, quality: u8) {
        let q = quality.min(3);
        let preset = lod_preset_radii(q);
        let max_l = (LOD_COUNT - 1) as u8;
        if self.lod_quality != q || self.lod_radii != preset || self.max_active_lod != max_l {
            self.lod_quality = q;
            self.lod_radii = preset;
            self.max_active_lod = max_l;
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

    /// Minecraft tarzı `16 m` ana chunk cinsinden görüş mesafesini ayarlar (maks. küp boyutu `1.0 m` = LOD 4).
    pub fn set_render_chunks(&mut self, chunks_16m: u16) {
        let max_l = (LOD_COUNT - 1) as u8;
        let (q, max_lod, preset): (u8, u8, [i32; LOD_COUNT]) = match chunks_16m {
            0..=2 => (0, max_l - 1, [2, 2, 1, 1, 1]),
            3..=4 => (0, max_l - 1, [2, 2, 2, 2, 1]),
            5..=8 => (0, max_l, [2, 2, 1, 2, 2]),
            9..=16 => (0, max_l, [2, 2, 1, 2, 3]),
            17..=32 => (0, max_l, lod_preset_radii(0)),
            33..=64 => (1, max_l, lod_preset_radii(1)),
            65..=128 => (1, max_l, lod_preset_radii(1)),
            129..=256 => (2, max_l, lod_preset_radii(2)),
            _ => (3, max_l, lod_preset_radii(3)),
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
        let max_r = match lod {
            4 => 20,
            3 => 12,
            _ => 8,
        };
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

    /// Kazılan/düzenlenen LOD 0 chunk'larını ve etkiledikleri kaba üst LOD (`1..LOD_COUNT`)
    /// ebeveynlerini RAM LRU önbelleğinden düşürür; böylece geri dönüşte eski oyulmamış mesh dönmez.
    pub fn invalidate_mesh_cache_for_lod0(&mut self, dirty_lod0: &[(i32, i32, i32)]) {
        if dirty_lod0.is_empty() || self.mesh_cache.is_empty() {
            return;
        }
        for &(x, y, z) in dirty_lod0 {
            self.mesh_cache.remove(&(0u8, x, y, z));
            for lod in 1..(LOD_COUNT as u8) {
                let ratio = (LOD_VOXEL_M[lod as usize] / LOD_VOXEL_M[0]).round().max(1.0) as i32;
                let px = x.div_euclid(ratio);
                let py = y.div_euclid(ratio);
                let pz = z.div_euclid(ratio);
                self.mesh_cache.remove(&(lod, px, py, pz));
                let rx = x.rem_euclid(ratio);
                let ry = y.rem_euclid(ratio);
                let rz = z.rem_euclid(ratio);
                if rx == 0 {
                    self.mesh_cache.remove(&(lod, px - 1, py, pz));
                } else if rx == ratio - 1 {
                    self.mesh_cache.remove(&(lod, px + 1, py, pz));
                }
                if ry == 0 {
                    self.mesh_cache.remove(&(lod, px, py - 1, pz));
                } else if ry == ratio - 1 {
                    self.mesh_cache.remove(&(lod, px, py + 1, pz));
                }
                if rz == 0 {
                    self.mesh_cache.remove(&(lod, px, py, pz - 1));
                } else if rz == ratio - 1 {
                    self.mesh_cache.remove(&(lod, px, py, pz + 1));
                }
            }
        }
    }

    /// Güncel (kazılmış/düzenlenmiş) bir yakın chunk mesh'ini RAM LRU önbelleğine senkronize eder.
    pub fn update_mesh_cache(
        &mut self,
        key: ChunkKey,
        origin: [f32; 3],
        voxel_m: f32,
        mesh: GreedyChunkMesh,
    ) {
        // LOD 0 asla önbelleğe alınmaz (geri yüklemede `padded_lod0` olmazdı); yalnız LOD 1..=3.
        if key.0 == 0 || (key.0 as usize) + 1 >= LOD_COUNT {
            return;
        }
        if mesh.is_empty() {
            self.mesh_cache.remove(&key);
        } else {
            self.mesh_cache
                .insert(key, (self.update_tick, origin, voxel_m, Arc::new(mesh)));
        }
    }

    /// RAM LRU mesh önbelleğini tamamen temizler (ör. dünya kaydı / delta içe aktarımında).
    pub fn is_loaded(&self, key: ChunkKey) -> bool {
        self.loaded.contains(&key)
    }

    pub fn clear_mesh_cache(&mut self) {
        self.mesh_cache.clear();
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
        let quality = if player_pos.y > 1500.0 {
            self.lod_quality.max(2)
        } else {
            self.lod_quality
        };
        let radii_cur = if quality != self.lod_quality {
            lod_preset_radii(quality)
        } else {
            self.lod_radii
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
                let (rx0, rx1) = lod_aligned_xz_range_r(lod, 0, radii_cur[lod]);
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
            if cx < x_min - 2 || cx > x_max + 2 || cz < z_min - 2 || cz > z_max + 2 {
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
        // Bir LOD chunk'ı, daha ince bir aktif LOD kutusunun tamamen içindeyse o bölge zaten
        // doğrudan ince LOD tarafından hedefleniyordur; ara kademe (LOD 3->2->1->0 zinciri) olarak
        // yüklenmesi gereksizdir. Yalnızca sınır/mühür chunk'ları ebeveyn olarak kalır.
        let is_covered_by_finer_active = |key: ChunkKey| -> bool {
            let (lod, cx, cy, cz) = key;
            if lod == 0 || lod > eff_max_active_lod {
                return false;
            }
            let f_start = min_active_lod as usize;
            for f in f_start..(lod as usize) {
                if f > eff_max_active_lod as usize {
                    continue;
                }
                let d = lod as i32 - f as i32;
                let scale = 1i32 << d;
                let c_x0 = cx * scale;
                let c_x1 = c_x0 + scale - 1;
                let c_y0 = cy * scale;
                let c_y1 = c_y0 + scale - 1;
                let c_z0 = cz * scale;
                let c_z1 = c_z0 + scale - 1;
                let (fx0, fx1) =
                    lod_aligned_xz_range_r(f, centers[f].0, radii_cur[f]);
                let (fz0, fz1) =
                    lod_aligned_xz_range_r(f, centers[f].2, radii_cur[f]);
                let (fy0, fy1) = lod_cy_range(f, centers[f].1);
                if c_x0 >= fx0
                    && c_x1 <= fx1
                    && c_y0 >= fy0
                    && c_y1 <= fy1
                    && c_z0 >= fz0
                    && c_z1 <= fz1
                {
                    return true;
                }
            }
            false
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
        let edited_dirty = self.edited_dirty;
        let centers_changed = quality_changed
            || underground_changed
            || deep_changed
            || min_lod_changed
            || ridge_moved
            || centers != self.last_centers
            || zoom_changed
            || edited_dirty;
        let turned = fwd_xz.dot(self.last_fwd_xz) < 0.90;
        let mut added = Vec::with_capacity(max_drain_per_frame);
        const MAX_DRAIN_BYTES_PER_FRAME: usize = 2 * 1024 * 1024;
        // Akış hızı adaptif boost: LOD 0 küpleri 2 m boyutunda; doğuş/ışınlanma çevresinde
        // binlerce LOD 0 beklerken sabit 12/kare bütçe ~10 s kaba yüzey demekti. Kuyruk
        // doluyken bütçe geçici olarak katlanır (kuyruk boşalınca kendiliğinden iner).
        let l0_pending = self.pending.iter().filter(|k| k.0 == 0).count();
        let boost = drain_boost(l0_pending);
        let eff_drain = max_drain_per_frame.saturating_mul(boost as usize);
        let eff_drain_bytes = MAX_DRAIN_BYTES_PER_FRAME.saturating_mul(boost as usize).min(32 * 1024 * 1024);
        let mut drained_non_empty = 0usize;
        let mut drained_bytes = 0usize;

        // Merkez, LOD kalitesi, Z zoom odağı veya bakış yönü (~25°) değiştiyse arkada kalanları boşalt ve önündekileri kuyruğa al!
        // Önemli: sütun yükseklik örneklemesi (sample_landscape_height_m) mutex KILIDINI ALMADAN önce yapılır!
        if centers_changed || (turned && (self.update_tick & 3) == 0) {
            self.last_fwd_xz = fwd_xz;
            let mut candidate_jobs: Vec<(ChunkKey, u8)> = Vec::new();

            if centers_changed {
                // 1. Menzil dışına çıkan chunk'ları (histerezis +1 ile) boşalt;
                //    2 km ada içindeki L3 iskeletini (`|cx|, |cz| <= 20`) VRAM'de kalıcı tut (~12 MB)!
                let to_evict: Vec<ChunkKey> = self
                    .loaded
                    .iter()
                    .copied()
                    .filter(|&k| {
                        let pin_l3 =
                            k.0 == (LOD_COUNT - 1) as u8 && k.1.abs() <= ISLAND_L3_PIN_HALF && k.3.abs() <= ISLAND_L3_PIN_HALF;
                        !pin_l3 && !in_keep_range(&self.col_bounds, k)
                    })
                    .collect();
                for key in to_evict {
                    self.loaded.remove(&key);
                    self.true_covered_parents.remove(&key);
                    let mut cur = key;
                    while let Some(p) = parent_key(cur) {
                        self.true_covered_parents.remove(&p);
                        cur = p;
                    }
                    self.hidden_dirty = true;
                    force_hidden_recompute = true;
                    evicted.push(key);
                }

                let col_bounds_ro = &self.col_bounds;
                self.pending.retain(|&k| {
                    in_keep_range(col_bounds_ro, k) && !is_covered_by_finer_active(k)
                });

                // 2. Yeni işleri ve LOD 0..9 sütun yükseklik sınırlarını mutex dışında hesapla.
                // Önce tüm sütun sınırları (col_bounds) doldurulur ki make_stream_job içinde all_lod0_children_loaded doğru çalışsın!
                let seed = self.seed;
                let col_bounds = &mut self.col_bounds;
                if min_lod_changed || quality_changed || deep_changed {
                    col_bounds.retain(|&(l, _, _), _| l >= min_active_lod && l <= eff_max_active_lod);
                }
                let loaded = &self.loaded;
                let pending = &mut self.pending;
                let edited_col_bounds = &self.edited_col_bounds;
                let mut enqueue_box = |lod: usize, center: (i32, i32, i32), q_use: u8, clear_lod: bool| {
                    let (ccx, ccy, ccz) = center;
                    let r_use = if q_use == quality {
                        radii_cur[lod]
                    } else {
                        lod_preset_radii(q_use)[lod]
                    };
                    let (x_min, x_max) = lod_aligned_xz_range_r(lod, ccx, r_use);
                    let (z_min, z_max) = lod_aligned_xz_range_r(lod, ccz, r_use);
                    let (cy_min, _cy_max) = lod_cy_range(lod, ccy);
                    let span = GREEDY_CHUNK_SIZE as f32 * LOD_VOXEL_M[lod];
                    if clear_lod {
                        // Artımlı: kutudaki aktif sütunlar korunur, yalnız kutu dışına çıkanlar silinir.
                        col_bounds.retain(|&(l, bx, bz), _| {
                            l != lod as u8
                                || (bx >= x_min && bx <= x_max && bz >= z_min && bz <= z_max)
                        });
                    }
                    let full_recompute = quality_changed
                        || underground_changed
                        || deep_changed
                        || min_lod_changed
                        || edited_dirty;

                    for cz in z_min..=z_max {
                        let wz0 = cz as f32 * span;
                        for cx in x_min..=x_max {
                            let wx0 = cx as f32 * span;
                            if clear_lod && !full_recompute {
                                // Sütun sınırı zaten var ve tüm chunk'ları yüklü/bekliyorsa yeniden örnekleme yok.
                                if let Some(&(bmin, bmax)) = col_bounds.get(&(lod as u8, cx, cz)) {
                                    if (bmin..=bmax).all(|cy| {
                                        let k = (lod as u8, cx, cy, cz);
                                        loaded.contains(&k)
                                            || pending.contains(&k)
                                            || (lod > 0 && clear_lod && is_covered_by_finer_active(k))
                                    }) {
                                        continue;
                                    }
                                }
                            }
                            let (mut col_cy_min, mut col_cy_max, col_surf_min_h, col_surf_max_h) = {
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
                                // Ağaç ve flora GPU-instanced çizildiği için arazi yığınlarında gökyüzü payı gerekmez;
                                // yalnızca yüzey bandını (col_min_h .. col_max_h) kuyruğa almak boş hava/gömülü kaya işlerini keser.
                                if lod == 0 {
                                    let top = (((col_max_h + 1.0) / span).floor() as i32)
                                        .clamp(min_world_cy, max_world_cy);
                                    let surf_bot = (((col_min_h - 3.5) / span).floor() as i32)
                                        .clamp(min_world_cy, top);
                                    let bot = if !player_underground {
                                        surf_bot
                                    } else {
                                        (cy_min - 2).min(surf_bot).clamp(min_world_cy, top)
                                    };
                                    (bot, top, col_min_h, col_max_h)
                                } else if lod == 1 {
                                    let top = (((col_max_h + 1.5) / span).floor() as i32)
                                        .clamp(min_world_cy, max_world_cy);
                                    let surf_bot = (((col_min_h - 4.5) / span).floor() as i32)
                                        .clamp(min_world_cy, top);
                                    let bot = if !player_underground {
                                        surf_bot
                                    } else {
                                        (cy_min - 2).min(surf_bot).clamp(min_world_cy, top)
                                    };
                                    (bot, top, col_min_h, col_max_h)
                                } else if lod == 2 {
                                    let top = (((col_max_h + 2.5) / span).floor() as i32)
                                        .clamp(min_world_cy, max_world_cy);
                                    let surf_bot = (((col_min_h - 6.0) / span).floor() as i32)
                                        .clamp(min_world_cy, top);
                                    let bot = if !player_underground {
                                        surf_bot
                                    } else {
                                        cy_min.min(surf_bot).clamp(min_world_cy, top)
                                    };
                                    (bot, top, col_min_h, col_max_h)
                                } else if lod == 3 {
                                    let top = (((col_max_h + 4.0) / span).floor() as i32)
                                        .clamp(min_world_cy, max_world_cy);
                                    let surf_bot = (((col_min_h - 8.0) / span).floor() as i32)
                                        .clamp(min_world_cy, top);
                                    let bot = if !player_underground {
                                        surf_bot
                                    } else {
                                        cy_min.min(surf_bot).clamp(min_world_cy, top)
                                    };
                                    (bot, top, col_min_h, col_max_h)
                                } else {
                                    let top = (((col_max_h + (vox_m * 8.0).max(8.0)) / span).floor()
                                        as i32)
                                        .clamp(min_world_cy, max_world_cy);
                                    let m = (vox_m * 12.0).max(12.0);
                                    let bot = (((col_min_h - m) / span).floor() as i32)
                                        .clamp(min_world_cy, top);
                                    (bot, top, col_min_h, col_max_h)
                                }
                            };
                            // Arazi yüzey bandının üstünde/altında kalan inşa edilmiş/oyulmuş
                            // chunk'ları da bu sütunun aktif dikey aralığına dahil et.
                            if let Some(&(e_min, e_max)) = edited_col_bounds.get(&(lod as u8, cx, cz)) {
                                col_cy_min = col_cy_min.min(e_min);
                                col_cy_max = col_cy_max.max(e_max);
                            }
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

                            for cy in col_cy_min..=col_cy_max {
                                let key = (lod as u8, cx, cy, cz);
                                if !(lod > 0 && clear_lod && is_covered_by_finer_active(key))
                                    && !loaded.contains(&key)
                                    && !pending.contains(&key)
                                {
                                    pending.insert(key);
                                    let underground = if lod <= 3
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
                        || edited_dirty
                    {
                        enqueue_box(lod, centers[lod], quality, true);
                    }
                }
                if let Some(zc) = zoom_centers {
                    let prev_zc = self.last_zoom_centers;
                    for lod in 0..3 {
                        if quality_changed || underground_changed || prev_zc.is_none_or(|p| p[lod] != zc[lod]) {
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
                            let pin_l3 = lod == (LOD_COUNT - 1) as u8
                                && cx.abs() <= ISLAND_L3_PIN_HALF
                                && cz.abs() <= ISLAND_L3_PIN_HALF;
                            !pin_l3
                                && lod <= (LOD_COUNT - 1) as u8
                                && col_bounds_ref
                                    .get(&(lod, cx, cz))
                                    .is_some_and(|&(cmin, _)| cy < cmin)
                        })
                        .collect();
                    for key in deep_evict {
                        self.loaded.remove(&key);
                        self.true_covered_parents.remove(&key);
                        let mut cur = key;
                        while let Some(p) = parent_key(cur) {
                            self.true_covered_parents.remove(&p);
                            cur = p;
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
                self.edited_dirty = false;
            }

            let r0_use = self.lod_radii[0];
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
            let lod0_bounds = if min_active_lod > 0 {
                // LOD 0 aktif değil (uçuş): `inside_lod0_fully` / `is_shield` kapalı kalsın.
                [
                    f32::INFINITY,
                    f32::NEG_INFINITY,
                    f32::INFINITY,
                    f32::NEG_INFINITY,
                    f32::INFINITY,
                    f32::NEG_INFINITY,
                ]
            } else {
                [
                    x0_min as f32 * lod0_span,
                    (x0_max + 1) as f32 * lod0_span,
                    z0_min as f32 * lod0_span,
                    (z0_max + 1) as f32 * lod0_span,
                    lod0_cy_min as f32 * lod0_span,
                    (lod0_cy_max + 1) as f32 * lod0_span,
                ]
            };

            // Önbellekte (RAM LRU) zaten pişmiş halde duran yakın chunk'ları 0 ms'de anında geri yükle;
            // bunu işçi kuyruğuna eklemeden önce yap ki işçiler gereksiz yere aynı chunk'ı tekrar üretip
            // önbelleği ham (oyulmamış) araziyle ezmesin!
            if centers_changed && !self.mesh_cache.is_empty() {
                let cur_tick = self.update_tick;
                let mut cache_hits: Vec<ChunkKey> = self
                    .pending
                    .iter()
                    .copied()
                    .filter(|k| (1..(LOD_COUNT as u8 - 1)).contains(&k.0) && self.mesh_cache.contains_key(k))
                    .collect();
                // Deterministik, oyuncuya yakın önce: bütçe dolunca kalanlar işçilere gider.
                cache_hits.sort_unstable_by_key(|k| {
                    let (c, _, _) = centers[k.0 as usize];
                    ((k.1 - c).abs() + (k.3 - centers[k.0 as usize].2).abs(), k.0)
                });
                for k in cache_hits {
                    if drained_non_empty >= eff_drain
                        || (drained_non_empty > 0 && drained_bytes >= eff_drain_bytes)
                    {
                        break;
                    }
                    if let Some((last_t, origin, voxel_m, mesh)) = self.mesh_cache.get_mut(&k) {
                        *last_t = cur_tick;
                        drained_non_empty += 1;
                        drained_bytes += mesh_bytes(mesh);
                        self.pending.remove(&k);
                        self.loaded.insert(k);
                        self.hidden_dirty = true;
                        force_hidden_recompute = true;
                        added.push(StreamedChunkResult {
                            key: k,
                            origin: *origin,
                            voxel_m: *voxel_m,
                            mesh: (**mesh).clone(),
                            padded_lod0: None,
                        });
                    }
                }
            }

            let new_jobs: Vec<StreamJob> = candidate_jobs
                .into_iter()
                .filter(|(key, _)| self.pending.contains(key))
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
                        &self.true_covered_parents,
                        None,
                    )
                })
                .collect();

            // Bekleyen işlerin önceliklerini kilit DIŞINDA yeniden hesapla (worker thread'ler arazi örneklemesi beklerken kilitlenmez!)
            let prev_jobs: Vec<StreamJob> = {
                let (lock, _) = &*self.job_queue;
                let mut guard = lock.lock();
                guard.jobs.drain().collect()
            };
            let mut kept_vec: Vec<StreamJob> = prev_jobs
                .into_iter()
                .filter(|j| self.pending.contains(&j.key))
                .map(|j| {
                    let cached_ridge = if !centers_changed {
                        j.ridge_occluded
                    } else {
                        None
                    };
                    make_stream_job(
                        self.seed,
                        j.key,
                        j.underground,
                        player_underground,
                        player_pos,
                        fwd_xz,
                        zoom_focus,
                        lod0_bounds,
                        &self.true_covered_parents,
                        cached_ridge,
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
            let (lock, cvar) = &*self.job_queue;
            let mut guard = lock.lock();
            guard.jobs = BinaryHeap::from(kept_vec);
            cvar.notify_all();
        }

        // 3. Arka planda hazır olan chunk'ları topla (boş/menzil dışı eski sonuçlar bütçeyi yemez; 2 MiB/kare tavanı!)
        let mut total_popped = 0usize;
        while drained_non_empty < eff_drain
            && (drained_non_empty == 0 || drained_bytes < eff_drain_bytes)
            && total_popped < eff_drain * 8
        {
            match self.res_rx.try_recv() {
                Ok(res) => {
                    total_popped += 1;
                    let was_pending = self.pending.remove(&res.key);
                    if was_pending
                        && in_keep_range(&self.col_bounds, res.key)
                        && !is_covered_by_finer_active(res.key)
                    {
                        if self.loaded.insert(res.key) {
                            self.hidden_dirty = true;
                            {
                                let k = res.key;
                                if k.0 >= 1
                                    && is_parent_covered_fast(
                                        &self.loaded,
                                        &self.true_covered_parents,
                                        &self.col_bounds,
                                        k,
                                    )
                                {
                                    self.true_covered_parents.insert(k);
                                    if Arc::make_mut(&mut self.cached_hidden).insert(k) {
                                        cached_hidden_changed = true;
                                    }
                                } else {
                                    // Parent daha erken gelip hali hazırda görünür çocukları/torunları varsa anında yeniden hesapla
                                    if k.0 >= 1 {
                                        {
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
                                        && Arc::make_mut(&mut self.cached_hidden).insert(k)
                                    {
                                        cached_hidden_changed = true;
                                    }
                                }
                                // Aşağıdan yukarıya O(1) (en fazla 8 çocuk/seviye) ata zinciri kontrolü:
                                let mut anc_opt = parent_key(k);
                                while let Some(p) = anc_opt {
                                    if is_parent_covered_fast(
                                        &self.loaded,
                                        &self.true_covered_parents,
                                        &self.col_bounds,
                                        p,
                                    ) {
                                        let inserted = self.true_covered_parents.insert(p);
                                        if self.loaded.contains(&p) && inserted {
                                            force_hidden_recompute = true;
                                        }
                                        anc_opt = parent_key(p);
                                    } else {
                                        break;
                                    }
                                }
                            }
                        }
                        if !res.mesh.is_empty() {
                            drained_non_empty += 1;
                            drained_bytes += mesh_bytes(&res.mesh);
                            // Yakın (LOD 0..2) boş olmayan pişmiş mesh'i RAM LRU önbelleğine kaydet
                            if (1..(LOD_COUNT as u8 - 1)).contains(&res.key.0) {
                                self.mesh_cache.insert(
                                    res.key,
                                    (
                                        self.update_tick,
                                        res.origin,
                                        res.voxel_m,
                                        Arc::new(res.mesh.clone()),
                                    ),
                                );
                                if self.mesh_cache.len() > MAX_RAM_MESH_CACHE {
                                    let mut ages: Vec<(ChunkKey, u32)> = self
                                        .mesh_cache
                                        .iter()
                                        .map(|(&ck, &(t, _, _, _))| (ck, t))
                                        .collect();
                                    ages.sort_unstable_by_key(|&(_, t)| t);
                                    let drop_n = (MAX_RAM_MESH_CACHE / 7).max(1);
                                    for (old_k, _) in ages.into_iter().take(drop_n) {
                                        self.mesh_cache.remove(&old_k);
                                    }
                                }
                            }
                        }
                        added.push(res);
                    }
                }
                Err(_) => break,
            }
        }

        let need_full_recompute = self.hidden_dirty
            && (force_hidden_recompute
                || edited_dirty
                || self.pending.is_empty()
                || (self.update_tick & 7) == 0);

        let out_covered_parents = if need_full_recompute {
            // Aşağıdan yukarıya (LOD 1 -> LOD 4) tek geçişli O(N) kapsama hesabı (0 özyineleme!):
            // Ara LOD'lar yüklü olmasa bile (ör. sadece LOD 0 yüklüyse) aday ebeveynleri yukarı taşır.
            let mut covered_all: HashSet<ChunkKey> = HashSet::new();
            let mut candidates: Vec<HashSet<ChunkKey>> =
                (0..LOD_COUNT).map(|_| HashSet::new()).collect();
            for &key in &self.loaded {
                if let Some(p) = parent_key(key) {
                    candidates[p.0 as usize].insert(p);
                }
                if key.0 >= 1 {
                    candidates[key.0 as usize].insert(key);
                }
            }
            // Yukarıdan aşağıya aday tohumlama: dik dağ zirvesi/yamacında bir LOD 3 hücresinin
            // içinde tamamen havada kalan LOD 2/LOD 1 alt-bloklarının yüklü çocuğu olmasa bile
            // candidates'a girip "boşluktan kapsanmış" sayılmasını sağlar (LOD 3 kilitlenmesini çözer!).
            for lod in (2..LOD_COUNT).rev() {
                let parents: Vec<ChunkKey> = candidates[lod].iter().copied().collect();
                let child_lod = (lod - 1) as u8;
                for (_, cx, cy, cz) in parents {
                    for dz in 0..2 {
                        let chz = cz * 2 + dz;
                        for dx in 0..2 {
                            let chx = cx * 2 + dx;
                            if let Some(&(c_min, c_max)) =
                                self.col_bounds.get(&(child_lod, chx, chz))
                            {
                                for dy in 0..2 {
                                    let chy = cy * 2 + dy;
                                    if chy >= c_min && chy <= c_max {
                                        candidates[child_lod as usize]
                                            .insert((child_lod, chx, chy, chz));
                                    }
                                }
                            }
                        }
                    }
                }
            }
            for lod in 1..LOD_COUNT {
                let cands: Vec<ChunkKey> = candidates[lod].iter().copied().collect();
                for p in cands {
                    if is_parent_covered_fast(&self.loaded, &covered_all, &self.col_bounds, p) {
                        covered_all.insert(p);
                        if let Some(gp) = parent_key(p) {
                            candidates[gp.0 as usize].insert(gp);
                        }
                    }
                }
            }
            let covered_parents: HashSet<ChunkKey> = covered_all
                .iter()
                .copied()
                .filter(|k| self.loaded.contains(k))
                .collect();
            self.true_covered_parents = covered_all;

            // Eksik kalan yarım çocuk gruplarını herhangi bir atası (LOD+1..4) hâlâ görünürken gizle (0 Z-fighting!)
            let mut hidden_chunks = covered_parents;
            for &k in &self.loaded {
                if has_visible_ancestor(&self.loaded, &self.true_covered_parents, k) {
                    hidden_chunks.insert(k);
                }
            }
            self.cached_hidden = Arc::new(hidden_chunks);
            self.hidden_dirty = false;
            Some(Arc::clone(&self.cached_hidden))
        } else if cached_hidden_changed {
            Some(Arc::clone(&self.cached_hidden))
        } else {
            None
        };

        if (self.update_tick & 7) == 0 || self.update_tick <= 1 {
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
            self.cached_vis_counts = (
                visible_loaded_count,
                unseen_loaded_count,
                visible_pending_count,
                unseen_pending_count,
            );
        }
        let (
            visible_loaded_count,
            unseen_loaded_count,
            visible_pending_count,
            unseen_pending_count,
        ) = self.cached_vis_counts;

        if std::env::var_os("MIRU_STREAM_STATS").is_some() && (self.update_tick % 30) == 0 {
            let qlen = {
                let (lock, _) = &*self.job_queue;
                lock.lock().jobs.len()
            };
            eprintln!(
                "[stream] t={} pend={} l0pend={} loaded={} queued={} drained={} ({} KiB) boost={}x",
                self.update_tick,
                self.pending.len(),
                l0_pending,
                self.loaded.len(),
                qlen,
                drained_non_empty,
                drained_bytes / 1024,
                boost
            );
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
            let mut guard = lock.lock();
            guard.shutdown = true;
            guard.jobs.clear();
            cvar.notify_all();
        }
        for w in self.workers.drain(..) {
            let _ = w.join();
        }
    }
}

#[cfg(test)]
mod cache_sync_tests {
    use super::*;

    #[test]
    fn test_invalidate_mesh_cache_for_lod0_clears_self_and_coarse_ancestors() {
        let mut streamer = InfiniteChunkStreamer::new(421_337, std::iter::empty());
        let mut padded = crate::greedy_mesher::PaddedChunk::new_empty();
        padded.set(2, 2, 2, crate::material::STONE);
        let dummy_mesh = greedy_mesh_chunk(&padded, 0.0, LOD_VOXEL_M[0]);
        // LOD 0 (4, 2, 4), LOD 1 (2, 1, 2) ve LOD 2 (1, 0, 1) önbelleğe ekle; alakasız (2, 9, 0, 9) korunmalı.
        streamer.update_mesh_cache((0, 4, 2, 4), [0.0; 3], LOD_VOXEL_M[0], dummy_mesh.clone());
        streamer.update_mesh_cache((1, 2, 1, 2), [0.0; 3], LOD_VOXEL_M[1], dummy_mesh.clone());
        streamer.update_mesh_cache((2, 1, 0, 1), [0.0; 3], LOD_VOXEL_M[2], dummy_mesh.clone());
        streamer.update_mesh_cache((2, 9, 0, 9), [0.0; 3], LOD_VOXEL_M[2], dummy_mesh);

        streamer.invalidate_mesh_cache_for_lod0(&[(4, 2, 4)]);

        assert!(!streamer.mesh_cache.contains_key(&(0, 4, 2, 4)));
        assert!(!streamer.mesh_cache.contains_key(&(1, 2, 1, 2)));
        assert!(!streamer.mesh_cache.contains_key(&(2, 1, 0, 1)));
        assert!(
            streamer.mesh_cache.contains_key(&(2, 9, 0, 9)),
            "Alakasiz chunk onbellekte korunmali"
        );
    }
}

