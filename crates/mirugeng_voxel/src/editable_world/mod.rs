//! 12.5 cm micro-voxel dünya sorgu ve çarpışma katmanı.

mod brickmap;
mod build_ops;
mod carve_ops;
mod tree_ops;
mod cluster_physics;
mod gi_grid;

pub use brickmap::{
    RtFloraProxy, RT_BRICK_DIM, RT_BRICK_U32_LEN, RT_GRID_COUNT, RT_GRID_XZ, RT_GRID_Y,
    RT_MAX_BRICKS, RT_PROXY_BUSH, RT_PROXY_CACTUS_BASE, RT_PROXY_FLOWER, RT_PROXY_GRASS,
    RT_PROXY_GRASS_SHORT, RT_PROXY_GRASS_TALL, RT_PROXY_LOG_BASE, RT_PROXY_MUSHROOM_BASE,
    RT_PROXY_PEBBLE, RT_PROXY_REED, RT_PROXY_ROCK_BASE, RT_PROXY_RUIN_ALTAR,
    RT_PROXY_RUIN_MONUMENT, RT_PROXY_TREE_BASE,
};

#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{mpsc, Arc, Mutex};

use glam::{DVec3, Vec3};

use crate::greedy_mesher::{
    greedy_mesh_chunk, GreedyChunkMesh, PaddedChunk, GREEDY_CHUNK_SIZE, MICRO_VOXEL_M,
};
use crate::material;
use crate::terrain_noise::sample_landscape_full_m;

pub use crate::chunk_streamer::{
    lod_aligned_xz_range, lod_aligned_xz_range_q, lod_cy_range, ChunkKey, InfiniteChunkStreamer,
    StreamTick, StreamedChunkResult, LOD_COUNT, LOD_VOXEL_M,
};
pub use cluster_physics::{
    build_cluster_sub_meshes, build_cluster_sub_meshes_lod, normalize_cluster_voxels,
    DetachedCluster, PendingClusterExtract,
};

/// `EditableMicroWorld::carve_sphere` çıktısı: oyulan voksel sayısı, baskın malzeme,
/// kırma parçacığı örnekleri, havada kalıp kopan küçük/büyük voksel kümeleri ve yeniden örülen chunk'lar.
pub struct CarveResult {
    pub carved_voxels: usize,
    pub dominant_material: u8,
    pub hit_hard_rock: bool,
    pub dirty_chunks: Vec<(ChunkKey, [f32; 3], GreedyChunkMesh)>,
    pub debris_samples: Vec<([f32; 3], u8)>,
    pub detached_voxels: Vec<([f32; 3], u8)>,
    pub detached_clusters: Vec<DetachedCluster>,
}

/// Bir LOD 0 chunk'ı içindeki değişen voksellerin sıkı delta temsili:
/// `(chunk_key, [(local_idx_15bit, material_id)])`.
/// `local_idx = lx | (ly << 5) | (lz << 10)` (`0..32` aralığında).
pub type ChunkVoxelDelta = ((i32, i32, i32), Vec<(u16, u8)>);

/// 32³ = 32_768 voksel için düz delta dizisi (`u8::MAX` = değişmedi sentinel değeri).
#[derive(Clone)]
pub(super) struct ChunkDeltaGrid {
    voxels: Box<[u8; 32_768]>,
    count: u16,
}

impl Default for ChunkDeltaGrid {
    fn default() -> Self {
        Self {
            voxels: Box::new([u8::MAX; 32_768]),
            count: 0,
        }
    }
}

impl ChunkDeltaGrid {
    #[inline]
    pub(super) fn get(&self, idx: u16) -> u8 {
        self.voxels[idx as usize]
    }

    #[inline]
    pub(super) fn set(&mut self, idx: u16, mat: u8) {
        let slot = &mut self.voxels[idx as usize];
        if *slot == u8::MAX {
            self.count = self.count.saturating_add(1);
        }
        *slot = mat;
    }

    #[inline]
    pub(super) fn is_empty(&self) -> bool {
        self.count == 0
    }

    #[inline]
    pub(super) fn iter(&self) -> impl Iterator<Item = (u16, u8)> + '_ {
        self.voxels
            .iter()
            .enumerate()
            .filter_map(|(i, &m)| (m != u8::MAX).then_some((i as u16, m)))
    }
}

pub enum WorldJobResult {
    Lod0Mesh((ChunkKey, [f32; 3], GreedyChunkMesh)),
    CoarseLod((ChunkKey, [f32; 3], f32, GreedyChunkMesh)),
    ClusterSubMesh {
        job_id: u64,
        origin: [f32; 3],
        sub_chunks: Vec<([f32; 3], f32, GreedyChunkMesh)>,
    },
}

enum WorldJob {
    Lod0Mesh {
        key: ChunkKey,
        origin: [f32; 3],
        chunk: PaddedChunk,
    },
    CoarseLod {
        seed: u64,
        key: ChunkKey,
        touched_deltas: Vec<((i32, i32, i32), Arc<ChunkDeltaGrid>)>,
    },
    ClusterSubMesh {
        job_id: u64,
        origin: [f32; 3],
        voxels: Vec<([u16; 3], u8)>,
    },
}

/// İki öncelikli iş kuyruğu: `hi` (Lod0Mesh / ClusterSubMesh) her zaman `lo` (CoarseLod) önünde işlenir.
#[derive(Default)]
struct JobQueues {
    hi: VecDeque<WorldJob>,
    lo: VecDeque<WorldJob>,
    closed: bool,
}

struct JobQueue {
    q: Mutex<JobQueues>,
    cv: std::sync::Condvar,
}

struct WorldWorkerPool {
    jobs: Arc<JobQueue>,
    rx: Mutex<mpsc::Receiver<WorldJobResult>>,
    _threads: Vec<std::thread::JoinHandle<()>>,
}

impl WorldWorkerPool {
    fn submit(&self, job: WorldJob) {
        if let Ok(mut g) = self.jobs.q.lock() {
            if matches!(job, WorldJob::CoarseLod { .. }) {
                g.lo.push_back(job);
            } else {
                g.hi.push_back(job);
            }
            self.jobs.cv.notify_one();
        }
    }
}

impl Drop for WorldWorkerPool {
    fn drop(&mut self) {
        if let Ok(mut g) = self.jobs.q.lock() {
            g.closed = true;
        }
        self.jobs.cv.notify_all();
    }
}

impl WorldWorkerPool {
    fn new() -> Self {
        let (res_tx, res_rx) = mpsc::channel::<WorldJobResult>();
        let jobs = Arc::new(JobQueue {
            q: Mutex::new(JobQueues::default()),
            cv: std::sync::Condvar::new(),
        });
        let n_threads = std::thread::available_parallelism()
            .map(|n| (n.get() / 2).clamp(2, 4))
            .unwrap_or(2);
        let mut threads = Vec::with_capacity(n_threads);
        for _ in 0..n_threads {
            let jobs_c = Arc::clone(&jobs);
            let tx_c = res_tx.clone();
            threads.push(std::thread::spawn(move || loop {
                let job = {
                    let Ok(mut g) = jobs_c.q.lock() else { break };
                    loop {
                        if let Some(j) = g.hi.pop_front() {
                            break Some(j);
                        }
                        if let Some(j) = g.lo.pop_front() {
                            break Some(j);
                        }
                        if g.closed {
                            break None;
                        }
                        g = match jobs_c.cv.wait(g) {
                            Ok(g) => g,
                            Err(_) => break None,
                        };
                    }
                };
                let Some(job) = job else { break };
                match job {
                    WorldJob::Lod0Mesh { key, origin, chunk } => {
                        let mesh = greedy_mesh_chunk(&chunk, origin[1], MICRO_VOXEL_M);
                        let _ = tx_c.send(WorldJobResult::Lod0Mesh((key, origin, mesh)));
                    }
                    WorldJob::CoarseLod {
                        seed,
                        key: (lod, cx, cy, cz),
                        touched_deltas,
                    } => {
                        if let Some((origin, mesh)) =
                            remesh_coarse_task_pure(seed, &touched_deltas, lod, cx, cy, cz)
                        {
                            let vox_m = crate::chunk_streamer::LOD_VOXEL_M[lod as usize];
                            let _ = tx_c.send(WorldJobResult::CoarseLod((
                                (lod, cx, cy, cz),
                                origin,
                                vox_m,
                                mesh,
                            )));
                        }
                    }
                    WorldJob::ClusterSubMesh {
                        job_id,
                        origin,
                        voxels,
                    } => {
                        let sub_chunks = build_cluster_sub_meshes(&voxels, origin[1]);
                        let _ = tx_c.send(WorldJobResult::ClusterSubMesh {
                            job_id,
                            origin,
                            sub_chunks,
                        });
                    }
                }
            }));
        }
        Self {
            jobs,
            rx: Mutex::new(res_rx),
            _threads: threads,
        }
    }
}

fn remesh_coarse_task_pure(
    seed: u64,
    touched_deltas: &[((i32, i32, i32), Arc<ChunkDeltaGrid>)],
    lod: u8,
    cx: i32,
    cy: i32,
    cz: i32,
) -> Option<([f32; 3], GreedyChunkMesh)> {
    let vox_m = crate::chunk_streamer::LOD_VOXEL_M[lod as usize];
    let ratio = (vox_m / MICRO_VOXEL_M).round().max(1.0) as i32;
    let x0 = cx * ratio;
    let y0 = cy * ratio;
    let z0 = cz * ratio;
    let cs = GREEDY_CHUNK_SIZE as i32;
    let pdim = GREEDY_CHUNK_SIZE + 2;
    let cell_count = pdim * pdim * pdim;
    let mut air_votes = vec![0u16; cell_count];
    let mut solid_votes = vec![0u16; cell_count];
    let mut solid_mat = vec![0u8; cell_count];
    let mut touched_cells: Vec<u32> = Vec::new();

    for ((dx, dy, dz), dmap) in touched_deltas {
        let base_ox = (*dx - x0) * cs;
        let base_oy = (*dy - y0) * cs;
        let base_oz = (*dz - z0) * cs;
        for (packed, mat) in dmap.iter() {
            let lx = (packed & 31) as i32;
            let ly = ((packed >> 5) & 31) as i32;
            let lz = ((packed >> 10) & 31) as i32;
            let clx = (base_ox + lx).div_euclid(ratio);
            let cly = (base_oy + ly).div_euclid(ratio);
            let clz = (base_oz + lz).div_euclid(ratio);
            if clx < -1 || clx > cs || cly < -1 || cly > cs || clz < -1 || clz > cs {
                continue;
            }
            let px = (clx + 1) as usize;
            let py = (cly + 1) as usize;
            let pz = (clz + 1) as usize;
            let ci = px + pdim * (pz + pdim * py);
            if air_votes[ci] == 0 && solid_votes[ci] == 0 {
                touched_cells.push(ci as u32);
            }
            if mat == material::AIR {
                air_votes[ci] = air_votes[ci].saturating_add(1);
            } else {
                solid_votes[ci] = solid_votes[ci].saturating_add(1);
                solid_mat[ci] = mat;
            }
        }
    }
    if touched_cells.is_empty() {
        return None;
    }

    let vox_per_cell = (ratio * ratio * ratio) as u16;
    let thresh = (vox_per_cell / 5).max(1);
    let any_meets_thresh = touched_cells
        .iter()
        .any(|&ci| air_votes[ci as usize] >= thresh || solid_votes[ci as usize] >= thresh);
    if !any_meets_thresh {
        return None;
    }

    let mut padded = crate::greedy_mesher::generate_landscape_chunk_ex(
        cx, cy, cz, vox_m, seed, false, true, false,
    );
    for &ci_u32 in &touched_cells {
        let ci = ci_u32 as usize;
        let px = ci % pdim;
        let rem = ci / pdim;
        let pz = rem % pdim;
        let py = rem / pdim;
        if air_votes[ci] >= thresh && air_votes[ci] >= solid_votes[ci] {
            padded.set(px, py, pz, material::AIR);
        } else if solid_votes[ci] >= thresh {
            padded.set(px, py, pz, solid_mat[ci]);
        }
    }

    let span = GREEDY_CHUNK_SIZE as f32 * vox_m;
    let origin = [cx as f32 * span, cy as f32 * span, cz as f32 * span];
    let mesh = greedy_mesh_chunk(&padded, origin[1], vox_m);
    Some((origin, mesh))
}

pub struct EditableMicroWorld {
    seed: u64,
    chunks: HashMap<(i32, i32, i32), PaddedChunk>,
    edited_chunks: HashSet<(i32, i32, i32)>,
    voxel_deltas: HashMap<(i32, i32, i32), Arc<ChunkDeltaGrid>>,
    pending_collapse_seeds: VecDeque<(i32, i32, i32)>,
    pending_detach_boxes: VecDeque<([i32; 3], [i32; 3])>,
    worker_pool: Option<WorldWorkerPool>,
}

impl EditableMicroWorld {
    pub fn new(seed: u64) -> Self {
        Self {
            seed,
            chunks: HashMap::with_capacity(512),
            edited_chunks: HashSet::new(),
            voxel_deltas: HashMap::new(),
            pending_collapse_seeds: VecDeque::new(),
            pending_detach_boxes: VecDeque::new(),
            worker_pool: None,
        }
    }

    pub fn new_from_chunks(seed: u64, chunks: HashMap<(i32, i32, i32), PaddedChunk>) -> Self {
        Self {
            seed,
            chunks,
            edited_chunks: HashSet::new(),
            voxel_deltas: HashMap::new(),
            pending_collapse_seeds: VecDeque::new(),
            pending_detach_boxes: VecDeque::new(),
            worker_pool: None,
        }
    }

    fn ensure_worker_pool(&mut self) -> &WorldWorkerPool {
        self.worker_pool.get_or_insert_with(WorldWorkerPool::new)
    }

    pub fn enqueue_lod0_mesh(&mut self, ckey: (i32, i32, i32), chunk: PaddedChunk) {
        let span = GREEDY_CHUNK_SIZE as f32 * MICRO_VOXEL_M;
        let origin = [ckey.0 as f32 * span, ckey.1 as f32 * span, ckey.2 as f32 * span];
        let pool = self.ensure_worker_pool();
        pool.submit(WorldJob::Lod0Mesh {
            key: (0u8, ckey.0, ckey.1, ckey.2),
            origin,
            chunk,
        });
    }

    pub fn enqueue_cluster_submesh(
        &mut self,
        job_id: u64,
        origin: [f32; 3],
        voxels: Vec<([u16; 3], u8)>,
    ) {
        let pool = self.ensure_worker_pool();
        pool.submit(WorldJob::ClusterSubMesh {
            job_id,
            origin,
            voxels,
        });
    }

    pub fn enqueue_coarse_tasks(&mut self, tasks: &[(u8, i32, i32, i32)]) {
        if tasks.is_empty() || self.voxel_deltas.is_empty() {
            return;
        }
        let seed = self.seed;
        let mut jobs = Vec::with_capacity(tasks.len());
        for &(lod, cx, cy, cz) in tasks {
            if lod == 0 || (lod as usize) >= crate::chunk_streamer::LOD_COUNT {
                continue;
            }
            let vox_m = crate::chunk_streamer::LOD_VOXEL_M[lod as usize];
            let ratio = (vox_m / MICRO_VOXEL_M).round().max(1.0) as i32;
            let x0 = cx * ratio;
            let y0 = cy * ratio;
            let z0 = cz * ratio;
            let x1 = x0 + ratio;
            let y1 = y0 + ratio;
            let z1 = z0 + ratio;
            let mut touched_deltas = Vec::new();
            let box_vol = ((x1 - x0 + 2) * (y1 - y0 + 2) * (z1 - z0 + 2)).max(0) as usize;
            if box_vol <= self.voxel_deltas.len() {
                for dz in (z0 - 1)..=z1 {
                    for dy in (y0 - 1)..=y1 {
                        for dx in (x0 - 1)..=x1 {
                            if let Some(d) = self.voxel_deltas.get(&(dx, dy, dz)) {
                                touched_deltas.push(((dx, dy, dz), Arc::clone(d)));
                            }
                        }
                    }
                }
            } else {
                for (&(dx, dy, dz), d) in &self.voxel_deltas {
                    if dx >= x0 - 1
                        && dx <= x1
                        && dy >= y0 - 1
                        && dy <= y1
                        && dz >= z0 - 1
                        && dz <= z1
                    {
                        touched_deltas.push(((dx, dy, dz), Arc::clone(d)));
                    }
                }
            }
            if !touched_deltas.is_empty() {
                jobs.push(WorldJob::CoarseLod {
                    seed,
                    key: (lod, cx, cy, cz),
                    touched_deltas,
                });
            }
        }
        if !jobs.is_empty() {
            let pool = self.ensure_worker_pool();
            for j in jobs {
                pool.submit(j);
            }
        }
    }

    /// Bu kaba (`lod >= 1`) chunk'ı (1-hücre halosu dahil) etkileyen kayıtlı voksel deltası var mı?
    /// `voxel_deltas` üzerinden türetilir; böylece tüm yazıcı yollar (kazı, inşa, import) kapsanır.
    pub fn has_coarse_deltas(&self, key: ChunkKey) -> bool {
        let (lod, cx, cy, cz) = key;
        if lod == 0 || (lod as usize) >= crate::chunk_streamer::LOD_COUNT || self.voxel_deltas.is_empty() {
            return false;
        }
        let vox_m = crate::chunk_streamer::LOD_VOXEL_M[lod as usize];
        let ratio = (vox_m / MICRO_VOXEL_M).round().max(1.0) as i32;
        let (x0, y0, z0) = (cx * ratio, cy * ratio, cz * ratio);
        let (x1, y1, z1) = (x0 + ratio, y0 + ratio, z0 + ratio);
        let box_vol = ((ratio + 2) * (ratio + 2) * (ratio + 2)).max(0) as usize;
        if box_vol <= self.voxel_deltas.len() {
            for dz in (z0 - 1)..=z1 {
                for dy in (y0 - 1)..=y1 {
                    for dx in (x0 - 1)..=x1 {
                        if self.voxel_deltas.get(&(dx, dy, dz)).is_some_and(|d| !d.is_empty()) {
                            return true;
                        }
                    }
                }
            }
            false
        } else {
            self.voxel_deltas.iter().any(|(&(dx, dy, dz), d)| {
                dx >= x0 - 1
                    && dx <= x1
                    && dy >= y0 - 1
                    && dy <= y1
                    && dz >= z0 - 1
                    && dz <= z1
                    && !d.is_empty()
            })
        }
    }

    pub fn poll_worker_results(&mut self, max_items: usize) -> Vec<WorldJobResult> {
        let Some(pool) = self.worker_pool.as_ref() else {
            return Vec::new();
        };
        let Ok(rx) = pool.rx.lock() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        while out.len() < max_items {
            match rx.try_recv() {
                Ok(res) => out.push(res),
                Err(_) => break,
            }
        }
        out
    }

    #[inline]
    fn pack_local_idx(lx: usize, ly: usize, lz: usize) -> u16 {
        (lx | (ly << 5) | (lz << 10)) as u16
    }

    #[inline]
    fn unpack_local_idx(idx: u16) -> (usize, usize, usize) {
        let v = idx as usize;
        (v & 31, (v >> 5) & 31, (v >> 10) & 31)
    }

    fn record_delta(&mut self, ckey: (i32, i32, i32), lx: usize, ly: usize, lz: usize, mat: u8) {
        let arc = self.voxel_deltas.entry(ckey).or_default();
        Arc::make_mut(arc).set(Self::pack_local_idx(lx, ly, lz), mat);
    }

    /// Tüm kazılan/düzenlenen arazi voksellerini deterministik sıralı delta listesi olarak dışa aktarır.
    pub fn export_deltas(&self) -> Vec<ChunkVoxelDelta> {
        let mut out: Vec<ChunkVoxelDelta> = self
            .voxel_deltas
            .iter()
            .filter(|(_, map)| !map.is_empty())
            .map(|(&ckey, map)| {
                let mut entries: Vec<(u16, u8)> = map.iter().collect();
                entries.sort_unstable_by_key(|&(idx, _)| idx);
                (ckey, entries)
            })
            .collect();
        out.sort_unstable_by_key(|&(ckey, _)| ckey);
        out
    }

    /// Diskten okunan voksel deltalarını dünyaya yükler; halihazırda RAM'de bulunan chunk'lara
    /// anında uygular ve GPU'ya yeniden yüklenmesi gereken kirli mesh'leri döndürür.
    pub fn import_deltas(
        &mut self,
        deltas: Vec<ChunkVoxelDelta>,
    ) -> Vec<(ChunkKey, [f32; 3], GreedyChunkMesh)> {
        let mut dirty_keys: HashSet<(i32, i32, i32)> = HashSet::new();
        let mut own_keys: HashSet<(i32, i32, i32)> = HashSet::new();
        for (ckey, entries) in deltas {
            if entries.is_empty() {
                continue;
            }
            own_keys.insert(ckey);
            let arc = self.voxel_deltas.entry(ckey).or_default();
            let grid = Arc::make_mut(arc);
            for &(idx, mat) in &entries {
                grid.set(idx, mat);
            }
            if self.chunks.contains_key(&ckey) {
                self.apply_delta_entries_to_loaded(ckey, &entries, &mut dirty_keys);
            }
        }
        let chunk_m = GREEDY_CHUNK_SIZE as f32 * MICRO_VOXEL_M;
        let mut dirty_chunks = Vec::with_capacity(dirty_keys.len());
        for (cx, cy, cz) in dirty_keys {
            self.repair_seal_bottom_halo((cx, cy, cz));
            if own_keys.contains(&(cx, cy, cz)) {
                self.edited_chunks.insert((cx, cy, cz));
            }
            if let Some(ch) = self.chunks.get(&(cx, cy, cz)) {
                let origin = [cx as f32 * chunk_m, cy as f32 * chunk_m, cz as f32 * chunk_m];
                let mesh = greedy_mesh_chunk(ch, origin[1], MICRO_VOXEL_M);
                dirty_chunks.push(((0u8, cx, cy, cz), origin, mesh));
            }
        }
        dirty_chunks
    }

    fn apply_delta_entries_to_loaded(
        &mut self,
        ckey: (i32, i32, i32),
        entries: &[(u16, u8)],
        dirty_keys: &mut HashSet<(i32, i32, i32)>,
    ) {
        let cs = GREEDY_CHUNK_SIZE as i32;
        let (cx, cy, cz) = ckey;
        if let Some(ch) = self.chunks.get_mut(&ckey) {
            for &(idx, mat) in entries {
                let (lx, ly, lz) = Self::unpack_local_idx(idx);
                ch.set(lx + 1, ly + 1, lz + 1, mat);
            }
            dirty_keys.insert(ckey);
        }
        // Sınır voksellerinin komşu chunk 1-voksellik dolgu kabuğunu güncelle.
        for &(idx, mat) in entries {
            let (lx, ly, lz) = Self::unpack_local_idx(idx);
            let ox_range = if lx == 0 {
                -1..=0
            } else if lx == GREEDY_CHUNK_SIZE - 1 {
                0..=1
            } else {
                0..=0
            };
            let oy_range = if ly == 0 {
                -1..=0
            } else if ly == GREEDY_CHUNK_SIZE - 1 {
                0..=1
            } else {
                0..=0
            };
            let oz_range = if lz == 0 {
                -1..=0
            } else if lz == GREEDY_CHUNK_SIZE - 1 {
                0..=1
            } else {
                0..=0
            };
            for ncz in oz_range {
                for ncy in oy_range.clone() {
                    for ncx in ox_range.clone() {
                        if ncx == 0 && ncy == 0 && ncz == 0 {
                            continue;
                        }
                        let nkey = (cx + ncx, cy + ncy, cz + ncz);
                        if let Some(nch) = self.chunks.get_mut(&nkey) {
                            let nlx = (lx as i32 + 1 - ncx * cs) as usize;
                            let nly = (ly as i32 + 1 - ncy * cs) as usize;
                            let nlz = (lz as i32 + 1 - ncz * cs) as usize;
                            if nlx <= GREEDY_CHUNK_SIZE + 1
                                && nly <= GREEDY_CHUNK_SIZE + 1
                                && nlz <= GREEDY_CHUNK_SIZE + 1
                            {
                                nch.set(nlx, nly, nlz, mat);
                                dirty_keys.insert(nkey);
                            }
                        }
                    }
                }
            }
        }
    }

    pub fn seed(&self) -> u64 {
        self.seed
    }

    pub fn is_edited_lod0(&self, key: (i32, i32, i32)) -> bool {
        self.edited_chunks.contains(&key)
    }

    /// Oyuncunun kazdığı/düzenlediği bir LOD 0 chunk'ı güncel voksel verisinden yeniden örer.
    pub fn remesh_lod0(&self, key: (i32, i32, i32)) -> Option<([f32; 3], GreedyChunkMesh)> {
        let ch = self.chunks.get(&key)?;
        let chunk_m = GREEDY_CHUNK_SIZE as f32 * MICRO_VOXEL_M;
        let origin = [
            key.0 as f32 * chunk_m,
            key.1 as f32 * chunk_m,
            key.2 as f32 * chunk_m,
        ];
        let mesh = greedy_mesh_chunk(ch, origin[1], MICRO_VOXEL_M);
        Some((origin, mesh))
    }

    /// Uzak LOD (`lod >= 1`) bir chunk'ın kapsadığı bölgede oyuncunun kazma/sürtme/moloz deltası varsa
    /// kaba chunk'ı bu deltalarla (1-hücre komşu halosu dahil) yeniden örüp döndürür;
    /// böylece uzaklaşınca (`LOD 1..LOD_COUNT-1`) hasarlar kaybolmaz, kalıcı olur!
    pub fn remesh_coarse_if_edited(
        &self,
        lod: u8,
        cx: i32,
        cy: i32,
        cz: i32,
    ) -> Option<([f32; 3], GreedyChunkMesh)> {
        if lod == 0 || (lod as usize) >= crate::chunk_streamer::LOD_COUNT || self.voxel_deltas.is_empty()
        {
            return None;
        }
        let vox_m = crate::chunk_streamer::LOD_VOXEL_M[lod as usize];
        let ratio = (vox_m / MICRO_VOXEL_M).round().max(1.0) as i32;
        let x0 = cx * ratio;
        let y0 = cy * ratio;
        let z0 = cz * ratio;
        let x1 = x0 + ratio;
        let y1 = y0 + ratio;
        let z1 = z0 + ratio;

        // Bu kaba chunk'ı (ve 1-hücrelik dolgu kabuğunu) etkileyen en az 1 delta var mı hızlı kontrol.
        // ratio <= 16 <= GREEDY_CHUNK_SIZE (32) olduğu için 1 kaba halo hücresi en fazla ±1 LOD0 chunk taşar.
        let mut touched_deltas: Vec<((i32, i32, i32), Arc<ChunkDeltaGrid>)> = Vec::new();
        let box_vol = ((x1 - x0 + 2) * (y1 - y0 + 2) * (z1 - z0 + 2)).max(0) as usize;
        if box_vol <= self.voxel_deltas.len() {
            for dz in (z0 - 1)..=z1 {
                for dy in (y0 - 1)..=y1 {
                    for dx in (x0 - 1)..=x1 {
                        if let Some(d) = self.voxel_deltas.get(&(dx, dy, dz)) {
                            touched_deltas.push(((dx, dy, dz), Arc::clone(d)));
                        }
                    }
                }
            }
        } else {
            for (&(dx, dy, dz), d) in &self.voxel_deltas {
                if dx >= x0 - 1 && dx <= x1 && dy >= y0 - 1 && dy <= y1 && dz >= z0 - 1 && dz <= z1 {
                    touched_deltas.push(((dx, dy, dz), Arc::clone(d)));
                }
            }
        }
        if touched_deltas.is_empty() {
            return None;
        }
        remesh_coarse_task_pure(self.seed, &touched_deltas, lod, cx, cy, cz)
    }

    /// Değişen `LOD 0` chunk'larının tüm üst kademe (`1..LOD_COUNT`: LOD 1, LOD 2, LOD 3, LOD 4)
    /// ebeveyn chunk'larını (ve kaba chunk sınırındaki komşularını) deltalarla günceller.
    pub fn remesh_coarse_parents_for_lod0(
        &self,
        dirty_lod0: &[(i32, i32, i32)],
    ) -> Vec<((u8, i32, i32, i32), [f32; 3], f32, GreedyChunkMesh)> {
        self.remesh_coarse_parents_filtered(dirty_lod0, |_| true)
    }

    pub fn collect_coarse_parents_filtered<F>(
        &self,
        dirty_lod0: &[(i32, i32, i32)],
        keep_parent: F,
    ) -> Vec<(u8, i32, i32, i32)>
    where
        F: Fn((u8, i32, i32, i32)) -> bool,
    {
        if dirty_lod0.is_empty() || self.voxel_deltas.is_empty() {
            return Vec::new();
        }
        let mut tasks: Vec<(u8, i32, i32, i32)> = Vec::new();
        for lod in 1..(crate::chunk_streamer::LOD_COUNT as u8) {
            let vox_m = crate::chunk_streamer::LOD_VOXEL_M[lod as usize];
            let ratio = (vox_m / MICRO_VOXEL_M).round().max(1.0) as i32;
            let mut parents: HashSet<(i32, i32, i32)> = HashSet::new();
            for &(x, y, z) in dirty_lod0 {
                let px = x.div_euclid(ratio);
                let py = y.div_euclid(ratio);
                let pz = z.div_euclid(ratio);
                parents.insert((px, py, pz));
                // Kaba chunk sınırındaki LOD 0 değişimi komşu kaba chunk'ın 1-hücrelik halosunu etkileyebilir.
                let rx = x.rem_euclid(ratio);
                let ry = y.rem_euclid(ratio);
                let rz = z.rem_euclid(ratio);
                if rx == 0 {
                    parents.insert((px - 1, py, pz));
                } else if rx == ratio - 1 {
                    parents.insert((px + 1, py, pz));
                }
                if ry == 0 {
                    parents.insert((px, py - 1, pz));
                } else if ry == ratio - 1 {
                    parents.insert((px, py + 1, pz));
                }
                if rz == 0 {
                    parents.insert((px, py, pz - 1));
                } else if rz == ratio - 1 {
                    parents.insert((px, py, pz + 1));
                }
            }
            for (px, py, pz) in parents {
                let key = (lod, px, py, pz);
                if keep_parent(key) {
                    tasks.push(key);
                }
            }
        }
        tasks.sort_unstable();
        tasks
    }

    pub fn remesh_coarse_parents_filtered<F>(
        &self,
        dirty_lod0: &[(i32, i32, i32)],
        keep_parent: F,
    ) -> Vec<((u8, i32, i32, i32), [f32; 3], f32, GreedyChunkMesh)>
    where
        F: Fn((u8, i32, i32, i32)) -> bool,
    {
        let tasks = self.collect_coarse_parents_filtered(dirty_lod0, keep_parent);
        self.remesh_coarse_task_batch(&tasks)
    }

    pub fn remesh_coarse_task_batch(
        &self,
        tasks: &[(u8, i32, i32, i32)],
    ) -> Vec<((u8, i32, i32, i32), [f32; 3], f32, GreedyChunkMesh)> {
        if tasks.is_empty() || self.voxel_deltas.is_empty() {
            return Vec::new();
        }

        let workers = std::thread::available_parallelism()
            .map(|n| n.get().clamp(1, 8))
            .unwrap_or(1)
            .min(tasks.len());
        if workers <= 1 {
            let mut out = Vec::with_capacity(tasks.len());
            for &(lod, px, py, pz) in tasks {
                if let Some((origin, mesh)) = self.remesh_coarse_if_edited(lod, px, py, pz) {
                    let vox_m = crate::chunk_streamer::LOD_VOXEL_M[lod as usize];
                    out.push(((lod, px, py, pz), origin, vox_m, mesh));
                }
            }
            return out;
        }

        let next_idx = std::sync::atomic::AtomicUsize::new(0);
        let tasks_ref = tasks;
        let next_ref = &next_idx;
        let mut results: Vec<(usize, ((u8, i32, i32, i32), [f32; 3], f32, GreedyChunkMesh))> =
            std::thread::scope(|s| {
                let mut handles = Vec::with_capacity(workers);
                for _ in 0..workers {
                    handles.push(s.spawn(move || {
                        let mut local = Vec::new();
                        loop {
                            let idx = next_ref.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            if idx >= tasks_ref.len() {
                                break;
                            }
                            let (lod, px, py, pz) = tasks_ref[idx];
                            if let Some((origin, mesh)) =
                                self.remesh_coarse_if_edited(lod, px, py, pz)
                            {
                                let vox_m = crate::chunk_streamer::LOD_VOXEL_M[lod as usize];
                                local.push((idx, ((lod, px, py, pz), origin, vox_m, mesh)));
                            }
                        }
                        local
                    }));
                }
                let mut combined = Vec::with_capacity(tasks_ref.len());
                for h in handles {
                    if let Ok(local) = h.join() {
                        combined.extend(local);
                    }
                }
                combined
            });
        results.sort_unstable_by_key(|(idx, _)| *idx);
        results.into_iter().map(|(_, item)| item).collect()
    }

    /// Akıştan gelen taze bir LOD 0 chunk'ı ekler. Eğer bu chunk için kayıtlı voksel deltası varsa
    /// veya 26 komşusunun sınır deltaları bu chunk'ın 1-voksellik halosuyla çakışıyorsa anında uygular
    /// ve çağıranın yeniden mesh örmesi için `true` döndürür.
    pub fn insert_streamed_lod0(&mut self, key: (i32, i32, i32), chunk: PaddedChunk) -> bool {
        if self.edited_chunks.contains(&key) {
            return false;
        }
        self.chunks.insert(key, chunk);
        self.repair_seal_bottom_halo(key);
        let mut halo_patched = false;
        if !self.voxel_deltas.is_empty() {
            if let Some(chunk) = self.chunks.get_mut(&key) {
                let cs = GREEDY_CHUNK_SIZE;
                let (cx, cy, cz) = key;
                for dz in -1i32..=1 {
                    for dy in -1i32..=1 {
                        for dx in -1i32..=1 {
                            if dx == 0 && dy == 0 && dz == 0 {
                                continue;
                            }
                            let Some(nd) = self.voxel_deltas.get(&(cx + dx, cy + dy, cz + dz)) else {
                                continue;
                            };
                            if nd.is_empty() {
                                continue;
                            }
                            let nx_r = if dx == -1 { (cs - 1)..cs } else if dx == 1 { 0..1 } else { 0..cs };
                            let ny_r = if dy == -1 { (cs - 1)..cs } else if dy == 1 { 0..1 } else { 0..cs };
                            let nz_r = if dz == -1 { (cs - 1)..cs } else if dz == 1 { 0..1 } else { 0..cs };
                            for nz in nz_r {
                                let hz = if dz == -1 { 0 } else if dz == 1 { cs + 1 } else { nz + 1 };
                                for ny in ny_r.clone() {
                                    let hy = if dy == -1 { 0 } else if dy == 1 { cs + 1 } else { ny + 1 };
                                    for nx in nx_r.clone() {
                                        let m = nd.get(Self::pack_local_idx(nx, ny, nz));
                                        if m != u8::MAX {
                                            let hx = if dx == -1 { 0 } else if dx == 1 { cs + 1 } else { nx + 1 };
                                            if chunk.get(hx, hy, hz) != m {
                                                chunk.set(hx, hy, hz, m);
                                                halo_patched = true;
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        if let Some(entries) = self
            .voxel_deltas
            .get(&key)
            .map(|m| m.iter().collect::<Vec<_>>())
        {
            if !entries.is_empty() {
                let mut dirty = HashSet::new();
                self.apply_delta_entries_to_loaded(key, &entries, &mut dirty);
                self.edited_chunks.insert(key);
                return true;
            }
        }
        halo_patched
    }

    /// Kayıtlı toplam düzenlenmiş (delta içeren) chunk sayısı (tanı HUD'u için).
    pub fn delta_chunk_count(&self) -> usize {
        self.voxel_deltas.values().filter(|d| !d.is_empty()).count()
    }

    /// Şu anda bellekte yüklü ve düzenleme deltası olan LOD 0 chunk anahtarları.
    pub fn loaded_delta_lod0_keys(&self) -> Vec<ChunkKey> {
        self.chunks
            .keys()
            .filter(|k| self.voxel_deltas.get(k).is_some_and(|d| !d.is_empty()))
            .map(|&(cx, cy, cz)| (0u8, cx, cy, cz))
            .collect()
    }

    /// Bu LOD 0 chunk'ında uygulanacak kayıtlı voksel deltası var mı?
    pub fn has_voxel_deltas(&self, key: (i32, i32, i32)) -> bool {
        self.voxel_deltas
            .get(&key)
            .is_some_and(|d| !d.is_empty())
    }

    /// Akış motoru ham arazi ağı boş (tamamen hava) olduğu için `padded_lod0` gönderemediğinde,
    /// düzenlenmiş havadaki chunk'ı prosedürel tabandan üretip deltaları uygular ve yeniden örer.
    pub fn ensure_streamed_lod0_from_deltas(
        &mut self,
        key: (i32, i32, i32),
    ) -> Option<([f32; 3], GreedyChunkMesh)> {
        if !self.has_voxel_deltas(key) {
            return None;
        }
        if !self.chunks.contains_key(&key) {
            let padded = crate::greedy_mesher::generate_landscape_chunk_ex(
                key.0,
                key.1,
                key.2,
                MICRO_VOXEL_M,
                self.seed,
                false,
                true,
                false,
            );
            if !self.insert_streamed_lod0(key, padded) {
                return None;
            }
        }
        self.remesh_lod0(key)
    }

    pub fn evict_lod0(&mut self, key: (i32, i32, i32)) {
        if self.edited_chunks.contains(&key) {
            // Düzenlemeler `voxel_deltas` içinde kalıcıysa RAM'den güvenle atılabilir.
            if self.voxel_deltas.get(&key).is_some_and(|d| !d.is_empty()) {
                self.edited_chunks.remove(&key);
            } else {
                return;
            }
        }
        self.chunks.remove(&key);
    }

    /// Yüzey akışında `seal_bottom = true` ile üretilen chunk'ların alt halosu (`ly = 0`) yapay `AIR`
    /// olarak kalır; ilk kazı anında alttaki gerçek katmanla (veya dolu taşla) onarılır ki aşağı kazınca
    /// sahte taban boşluğu / gökyüzü sızıntısı oluşmasın.
    fn repair_seal_bottom_halo(&mut self, key: (i32, i32, i32)) {
        if self.edited_chunks.contains(&key) {
            return;
        }
        let below_key = (key.0, key.1 - 1, key.2);
        let below_top: Option<[[u8; GREEDY_CHUNK_SIZE]; GREEDY_CHUNK_SIZE]> =
            self.chunks.get(&below_key).map(|bch| {
                let mut slice = [[material::STONE; GREEDY_CHUNK_SIZE]; GREEDY_CHUNK_SIZE];
                for z in 0..GREEDY_CHUNK_SIZE {
                    for x in 0..GREEDY_CHUNK_SIZE {
                        slice[z][x] = bch.get(x + 1, GREEDY_CHUNK_SIZE, z + 1);
                    }
                }
                slice
            });
        if let Some(ch) = self.chunks.get_mut(&key) {
            for z in 1..=GREEDY_CHUNK_SIZE {
                for x in 1..=GREEDY_CHUNK_SIZE {
                    if ch.get(x, 0, z) == material::AIR && ch.get(x, 1, z) != material::AIR {
                        let fill = below_top
                            .as_ref()
                            .map(|s| s[z - 1][x - 1])
                            .unwrap_or(material::STONE);
                        if fill != material::AIR {
                            ch.set(x, 0, z, fill);
                        }
                    }
                }
            }
        }
    }

    #[inline]
    pub fn world_to_voxel(p: Vec3) -> [i32; 3] {
        [
            (p.x / MICRO_VOXEL_M).floor() as i32,
            (p.y / MICRO_VOXEL_M).floor() as i32,
            (p.z / MICRO_VOXEL_M).floor() as i32,
        ]
    }

    #[inline]
    pub fn voxel_to_chunk_local(
        vx: i32,
        vy: i32,
        vz: i32,
    ) -> ((i32, i32, i32), (usize, usize, usize)) {
        let cs = GREEDY_CHUNK_SIZE as i32;
        let cx = vx.div_euclid(cs);
        let cy = vy.div_euclid(cs);
        let cz = vz.div_euclid(cs);
        let lx = vx.rem_euclid(cs) as usize;
        let ly = vy.rem_euclid(cs) as usize;
        let lz = vz.rem_euclid(cs) as usize;
        ((cx, cy, cz), (lx, ly, lz))
    }

    /// Verilen global `12.5 cm` voksel koordinatındaki malzemeyi döndürür (`-1000 m` yeraltı sınırı).
    pub fn get_voxel(&self, vx: i32, vy: i32, vz: i32) -> u8 {
        const MIN_UNDERGROUND_VOX_Y: i32 = -8000; // -1,000.0 m
        if vy < MIN_UNDERGROUND_VOX_Y {
            return material::STONE;
        }
        let (ckey, (lx, ly, lz)) = Self::voxel_to_chunk_local(vx, vy, vz);
        if let Some(ch) = self.chunks.get(&ckey) {
            return ch.get(lx + 1, ly + 1, lz + 1);
        }
        let wx = (vx as f32 + 0.5) * MICRO_VOXEL_M;
        let wy = (vy as f32 + 0.5) * MICRO_VOXEL_M;
        let wz = (vz as f32 + 0.5) * MICRO_VOXEL_M;
        let (h, _, local_water_y) = sample_landscape_full_m(wx, wz, self.seed);
        if wy <= h {
            material::STONE
        } else if wy <= local_water_y {
            material::WATER
        } else {
            material::AIR
        }
    }

    /// Yüksek gezegen koordinatlarında (`X = ±2.5M m`) `f32` yuvarlama kaybı olmadan `12.5 cm` voksel koordinatı.
    #[inline]
    pub fn world_to_voxel_f64(pos: DVec3) -> [i32; 3] {
        let inv = 1.0 / (MICRO_VOXEL_M as f64);
        [
            (pos.x * inv).floor() as i32,
            (pos.y * inv).floor() as i32,
            (pos.z * inv).floor() as i32,
        ]
    }

    /// Gerçek 3B katı çarpışma sorgusu (su, hava ve çimen/çiçek gibi geçilebilir bitkiler hariç).
    #[inline]
    pub fn is_solid_at(&self, pos: Vec3) -> bool {
        let [vx, vy, vz] = Self::world_to_voxel(pos);
        let m = self.get_voxel(vx, vy, vz);
        m != material::AIR && m != material::WATER && !(11..=15).contains(&m)
    }

    /// `f64` hassasiyetli 3B katı sorgu: büyük gezegen koordinatlarında tek voksellik gövde/direkleri asla atlamaz!
    #[inline]
    pub fn is_solid_at_f64(&self, pos: DVec3) -> bool {
        let [vx, vy, vz] = Self::world_to_voxel_f64(pos);
        let m = self.get_voxel(vx, vy, vz);
        m != material::AIR && m != material::WATER && !(11..=15).contains(&m)
    }

    /// Verilen 3B dünya konumunda su vokseli bulunup bulunmadığını döndürür.
    #[inline]
    pub fn is_water_at(&self, pos: Vec3) -> bool {
        let [vx, vy, vz] = Self::world_to_voxel(pos);
        self.get_voxel(vx, vy, vz) == material::WATER
    }

    /// Verilen ayak konumu ve boy boyunca su içinde kalma oranını (`0.0..=1.0`) hesaplar.
    pub fn water_submersion_ratio(&self, feet_pos: Vec3, height_m: f32) -> f32 {
        const SAMPLES: usize = 5;
        let mut hits = 0usize;
        for i in 0..SAMPLES {
            let frac = (i as f32 + 0.5) / SAMPLES as f32;
            let p = Vec3::new(feet_pos.x, feet_pos.y + height_m * frac, feet_pos.z);
            if self.is_water_at(p) {
                hits += 1;
            }
        }
        hits as f32 / SAMPLES as f32
    }

    /// Tam Amanatides-Woo 3B DDA voksel ışın taraması (`6.25 cm` ızgara):
    /// 1 voksellik ince kenarları/köşeleri asla atlamaz ve kesin temas yüzeyi normalini döner.
    pub fn raycast_solid_f64(
        &self,
        origin: DVec3,
        dir: DVec3,
        max_dist_m: f64,
    ) -> Option<(DVec3, Vec3)> {
        let d = dir.normalize_or_zero();
        if d.length_squared() < 0.5 {
            return None;
        }
        let vox = MICRO_VOXEL_M as f64;
        let inv_vox = 1.0 / vox;

        let mut vx = (origin.x * inv_vox).floor() as i32;
        let mut vy = (origin.y * inv_vox).floor() as i32;
        let mut vz = (origin.z * inv_vox).floor() as i32;

        let step_x = if d.x > 0.0 { 1 } else if d.x < 0.0 { -1 } else { 0 };
        let step_y = if d.y > 0.0 { 1 } else if d.y < 0.0 { -1 } else { 0 };
        let step_z = if d.z > 0.0 { 1 } else if d.z < 0.0 { -1 } else { 0 };

        let t_delta_x = if step_x != 0 { (vox / d.x).abs() } else { f64::INFINITY };
        let t_delta_y = if step_y != 0 { (vox / d.y).abs() } else { f64::INFINITY };
        let t_delta_z = if step_z != 0 { (vox / d.z).abs() } else { f64::INFINITY };

        let next_bx = if step_x > 0 { (vx + 1) as f64 * vox } else { vx as f64 * vox };
        let next_by = if step_y > 0 { (vy + 1) as f64 * vox } else { vy as f64 * vox };
        let next_bz = if step_z > 0 { (vz + 1) as f64 * vox } else { vz as f64 * vox };

        let mut t_max_x = if step_x != 0 { (next_bx - origin.x) / d.x } else { f64::INFINITY };
        let mut t_max_y = if step_y != 0 { (next_by - origin.y) / d.y } else { f64::INFINITY };
        let mut t_max_z = if step_z != 0 { (next_bz - origin.z) / d.z } else { f64::INFINITY };

        let max_steps = ((max_dist_m * inv_vox) * 3.0).ceil() as usize + 8;
        for _ in 0..max_steps {
            let (t_hit, normal) = if t_max_x <= t_max_y && t_max_x <= t_max_z {
                let t = t_max_x;
                vx += step_x;
                t_max_x += t_delta_x;
                (t, Vec3::new(-step_x as f32, 0.0, 0.0))
            } else if t_max_y <= t_max_z {
                let t = t_max_y;
                vy += step_y;
                t_max_y += t_delta_y;
                (t, Vec3::new(0.0, -step_y as f32, 0.0))
            } else {
                let t = t_max_z;
                vz += step_z;
                t_max_z += t_delta_z;
                (t, Vec3::new(0.0, 0.0, -step_z as f32))
            };

            if t_hit > max_dist_m {
                break;
            }
            let voxel_center = DVec3::new(
                (vx as f64 + 0.5) * vox,
                (vy as f64 + 0.5) * vox,
                (vz as f64 + 0.5) * vox,
            );
            if self.is_solid_at_f64(voxel_center) {
                let hit_pos = origin + d * t_hit;
                return Some((hit_pos, normal));
            }
        }
        None
    }


    pub(super) fn set_voxel_and_padding(
        &mut self,
        vx: i32,
        vy: i32,
        vz: i32,
        mat: u8,
        create_missing: bool,
        dirty_keys: &mut std::collections::HashSet<(i32, i32, i32)>,
    ) -> bool {
        let cs = GREEDY_CHUNK_SIZE as i32;
        let cx = vx.div_euclid(cs);
        let cy = vy.div_euclid(cs);
        let cz = vz.div_euclid(cs);
        let lx = vx.rem_euclid(cs) as usize;
        let ly = vy.rem_euclid(cs) as usize;
        let lz = vz.rem_euclid(cs) as usize;
        if create_missing {
            let seed = self.seed;
            self.chunks.entry((cx, cy, cz)).or_insert_with(|| {
                crate::greedy_mesher::generate_landscape_chunk_ex(
                    cx,
                    cy,
                    cz,
                    MICRO_VOXEL_M,
                    seed,
                    false,
                    true,
                    false,
                )
            });
        }
        let Some(ch) = self.chunks.get_mut(&(cx, cy, cz)) else {
            return false;
        };
        let old = ch.get(lx + 1, ly + 1, lz + 1);
        if old == mat {
            return false;
        }
        ch.set(lx + 1, ly + 1, lz + 1, mat);
        self.record_delta((cx, cy, cz), lx, ly, lz, mat);
        dirty_keys.insert((cx, cy, cz));

        let ox_range = if lx == 0 {
            -1..=0
        } else if lx == GREEDY_CHUNK_SIZE - 1 {
            0..=1
        } else {
            0..=0
        };
        let oy_range = if ly == 0 {
            -1..=0
        } else if ly == GREEDY_CHUNK_SIZE - 1 {
            0..=1
        } else {
            0..=0
        };
        let oz_range = if lz == 0 {
            -1..=0
        } else if lz == GREEDY_CHUNK_SIZE - 1 {
            0..=1
        } else {
            0..=0
        };
        let seed = self.seed;
        for ncz in oz_range {
            for ncy in oy_range.clone() {
                for ncx in ox_range.clone() {
                    if ncx == 0 && ncy == 0 && ncz == 0 {
                        continue;
                    }
                    let nkey = (cx + ncx, cy + ncy, cz + ncz);
                    // Hava açılarak bir komşu chunk yüzeyi ortaya çıktıysa ve henüz bellekte yoksa
                    // yeraltı taşı dolu olarak üret (alt chunk eksik kalıp mavi boşluk açmaz!)
                    if mat == material::AIR && !create_missing && !self.chunks.contains_key(&nkey) {
                        let gen = crate::greedy_mesher::generate_landscape_chunk_ex(
                            nkey.0,
                            nkey.1,
                            nkey.2,
                            MICRO_VOXEL_M,
                            seed,
                            false,
                            true,
                            false,
                        );
                        self.chunks.insert(nkey, gen);
                    }
                    if let Some(nch) = self.chunks.get_mut(&nkey) {
                        let nlx = (lx as i32 + 1 - ncx * cs) as usize;
                        let nly = (ly as i32 + 1 - ncy * cs) as usize;
                        let nlz = (lz as i32 + 1 - ncz * cs) as usize;
                        if nlx <= GREEDY_CHUNK_SIZE + 1
                            && nly <= GREEDY_CHUNK_SIZE + 1
                            && nlz <= GREEDY_CHUNK_SIZE + 1
                        {
                            nch.set(nlx, nly, nlz, mat);
                            dirty_keys.insert(nkey);
                        }
                    }
                }
            }
        }
        true
    }
}

#[cfg(test)]
mod lod_sync_tests {
    use super::*;

    #[test]
    fn test_large_carve_updates_all_coarse_lods_and_opens_cavity() {
        let seed = 421_337u64;
        let mut world = EditableMicroWorld::new(seed);

        // Yüzeyin hemen altında düz ve kesin katı bir zemin noktası seç (ada içinde).
        let wx = 20.0f32;
        let wz = 20.0f32;
        let surf_y = crate::sample_landscape_height_m(wx, wz, seed);
        // Yüzeyin 1.5 m altından başlayarak 2.2 m yarıçaplı büyük bir çukur oy (> 1m LOD4 hücresini kesin aşar).
        let center = Vec3::new(wx, surf_y - 1.0, wz);
        let radius = 2.2f32;

        // Çukurun kapsadığı tüm LOD 0 chunk'larını araziyle doldur ki carve_sphere tamamını oyabilsin.
        let chunk_m = GREEDY_CHUNK_SIZE as f32 * MICRO_VOXEL_M;
        let cx0 = ((center.x - radius) / chunk_m).floor() as i32 - 1;
        let cx1 = ((center.x + radius) / chunk_m).floor() as i32 + 1;
        let cy0 = ((center.y - radius) / chunk_m).floor() as i32 - 1;
        let cy1 = ((center.y + radius) / chunk_m).floor() as i32 + 1;
        let cz0 = ((center.z - radius) / chunk_m).floor() as i32 - 1;
        let cz1 = ((center.z + radius) / chunk_m).floor() as i32 + 1;
        for cz in cz0..=cz1 {
            for cy in cy0..=cy1 {
                for cx in cx0..=cx1 {
                    let ch = crate::greedy_mesher::generate_landscape_chunk_ex(
                        cx,
                        cy,
                        cz,
                        MICRO_VOXEL_M,
                        seed,
                        false,
                        true,
                        false,
                    );
                    world.insert_streamed_lod0((cx, cy, cz), ch);
                }
            }
        }

        let res = world.carve_sphere(center, radius, true);
        assert!(
            res.carved_voxels > 10_000,
            "Buyuk oyuk onbinlerce mikro-voksel temizlemeli: {}",
            res.carved_voxels
        );

        let dirty_lod0: Vec<(i32, i32, i32)> = res
            .dirty_chunks
            .iter()
            .filter_map(|((lod, cx, cy, cz), _, _)| (*lod == 0).then_some((*cx, *cy, *cz)))
            .collect();
        assert!(!dirty_lod0.is_empty());

        let coarse_updates = world.remesh_coarse_parents_for_lod0(&dirty_lod0);
        // Tüm üst LOD seviyelerinin (LOD 1, LOD 2, LOD 3 ve varsa LOD 4) güncellendiğini doğrula.
        for lod in 1..(LOD_COUNT as u8) {
            let lod_entries: Vec<_> = coarse_updates
                .iter()
                .filter(|((l, _, _, _), _, _, _)| *l == lod)
                .collect();
            assert!(
                !lod_entries.is_empty(),
                "LOD {lod} ust chunk'i buyuk kazida mutlaka guncellenmeli!"
            );

            // Oyulan merkezin düştüğü üst chunk'ın mesh'i ham (oyulmamış) arazi mesh'inden farklı olmalı
            // (çukur yüzünden iç duvar/taban geometrisi açılır).
            let vox_m = LOD_VOXEL_M[lod as usize];
            let span = GREEDY_CHUNK_SIZE as f32 * vox_m;
            let pcx = (center.x / span).floor() as i32;
            let pcy = (center.y / span).floor() as i32;
            let pcz = (center.z / span).floor() as i32;
            let (_, carved_mesh) = world
                .remesh_coarse_if_edited(lod, pcx, pcy, pcz)
                .unwrap_or_else(|| panic!("LOD {lod} merkez chunk remesh_coarse_if_edited Some donmeli"));

            let raw_padded = crate::greedy_mesher::generate_landscape_chunk_ex(
                pcx,
                pcy,
                pcz,
                vox_m,
                seed,
                false,
                true,
                false,
            );
            let raw_mesh = greedy_mesh_chunk(&raw_padded, pcy as f32 * span, vox_m);
            assert!(
                carved_mesh.indices.len() != raw_mesh.indices.len()
                    || carved_mesh.vertices.len() != raw_mesh.vertices.len()
                    || carved_mesh.local_aabb_min != raw_mesh.local_aabb_min,
                "LOD {lod} oyulan mesh ham araziyle ayni kalmamali (carved idx={}, raw idx={})",
                carved_mesh.indices.len(),
                raw_mesh.indices.len()
            );
        }
    }

    #[test]
    fn test_tiny_scratch_skips_heavy_coarse_remesh() {
        let seed = 421_337u64;
        let mut world = EditableMicroWorld::new(seed);
        let mut ch = PaddedChunk::new_empty();
        for z in 1..=GREEDY_CHUNK_SIZE {
            for y in 1..=GREEDY_CHUNK_SIZE {
                for x in 1..=GREEDY_CHUNK_SIZE {
                    ch.set(x, y, z, material::STONE);
                }
            }
        }
        world.insert_streamed_lod0((0, 0, 0), ch);
        // Yalnızca 1 mikro-voksel oy: LOD 1 etkilenebilir (thresh=1), ama LOD 2/3/4 erken çıkışla None dönmeli!
        let mut dirty = HashSet::new();
        assert!(world.set_voxel_and_padding(16, 16, 16, material::AIR, false, &mut dirty));
        assert!(
            world.remesh_coarse_if_edited(2, 0, 0, 0).is_none(),
            "Tek mikro-voksel cizigi LOD 2'yi bos yere yeniden ormemeli"
        );
        assert!(
            world.remesh_coarse_if_edited(3, 0, 0, 0).is_none(),
            "Tek mikro-voksel cizigi LOD 3'u bos yere yeniden ormemeli"
        );
        assert!(
            world.remesh_coarse_if_edited(4, 0, 0, 0).is_none(),
            "Tek mikro-voksel cizigi LOD 4'u bos yere yeniden ormemeli"
        );
    }

    #[test]
    fn test_streamed_neighbor_patches_halo_from_carved_delta() {
        let mut world = EditableMicroWorld::new_from_chunks(12345, HashMap::new());
        // Komşu (0,0,0) chunk'ının +X sınırındaki (lx=31) vokseli kazılmış gibi delta kaydet
        world.record_delta((0, 0, 0), GREEDY_CHUNK_SIZE - 1, 10, 10, material::AIR);

        // (1,0,0) chunk'ı kazıdan sonra prosedürel dolu halo (hx=0 -> STONE) ile stream ediliyor
        let mut neighbor = PaddedChunk::new_empty();
        neighbor.set(0, 11, 11, material::STONE);
        let needs_remesh = world.insert_streamed_lod0((1, 0, 0), neighbor);
        assert!(needs_remesh, "Komsu deltasiyla halosu yamanmis chunk yeniden orulmeli");
        assert_eq!(
            world.chunks.get(&(1, 0, 0)).unwrap().get(0, 11, 11),
            material::AIR,
            "Komsu sinir deltasi yeni gelen chunk'in hx=0 halosuna yansimali"
        );
        assert!(
            !world.edited_chunks.contains(&(1, 0, 0)),
            "Yalnizca halosu yamanmis komsu chunk edited_chunks icine kilitlenmemeli"
        );
    }
}
