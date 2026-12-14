//! 4-kademeli (`12.5 cm -> 25 cm -> 50 cm -> 1.0 m`) asenkron 1 km Ada Chunk Akış Motoru.
//! - Tam `2×` ebeveyn-çocuk hizalı `covered_parents` (0 Z-fighting, 0 delik)
//! - Boş gökyüzü ve derin yeraltı chunk'larını hiç kuyruğa almaz

use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap, HashSet};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};

use glam::Vec3;

use crate::island::{generate_island_chunk, sample_island_height_m};
use crate::mesher::{greedy_mesh_chunk, ChunkMesh};
use crate::{CHUNK_SIZE, LOD_COUNT, LOD_VOXEL_M, WATER_Y_M};

pub type ChunkKey = (u8, i32, i32, i32);

/// `(LOD 0..3)` varsayılan yarıçapları (ebeveyn hücresi cinsinden, tam `2×` hizalı):
/// - LOD 0 (12.5 cm, 4 m chunk): rad=3 -> `~28 m`
/// - LOD 1 (25 cm,   8 m chunk): rad=3 -> `~56 m`
/// - LOD 2 (50 cm,  16 m chunk): rad=4 -> `~144 m`
/// - LOD 3 (1.0 m,  32 m chunk): rad=10 -> `~672 m` (tüm 1 km ada + çevresindeki deniz ufku!)
pub const ISLAND_LOD_RADII: [i32; LOD_COUNT] = [3, 3, 4, 10];

pub struct StreamedChunk {
    pub key: ChunkKey,
    pub origin: [f32; 3],
    pub voxel_m: f32,
    pub mesh: ChunkMesh,
}

pub struct StreamTick {
    pub added: Vec<StreamedChunk>,
    pub removed: Vec<ChunkKey>,
    pub covered_parents: Option<HashSet<ChunkKey>>,
    pub loaded_count: usize,
    pub pending_count: usize,
}

#[derive(Clone, Copy)]
struct StreamJob {
    key: ChunkKey,
    priority: u32,
}

impl PartialEq for StreamJob {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
    }
}
impl Eq for StreamJob {}
impl Ord for StreamJob {
    fn cmp(&self, other: &Self) -> Ordering {
        other.priority.cmp(&self.priority)
    }
}
impl PartialOrd for StreamJob {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

struct SharedQueue {
    jobs: BinaryHeap<StreamJob>,
    shutdown: bool,
}

#[inline]
fn aligned_xz(center: i32, r: i32) -> (i32, i32) {
    let p = center.div_euclid(2);
    ((p - r) * 2, (p + r + 1) * 2 - 1)
}

#[inline]
fn parent_key(key: ChunkKey) -> Option<ChunkKey> {
    if key.0 + 1 >= LOD_COUNT as u8 {
        return None;
    }
    Some((
        key.0 + 1,
        key.1.div_euclid(2),
        key.2.div_euclid(2),
        key.3.div_euclid(2),
    ))
}

fn is_parent_covered(
    loaded: &HashSet<ChunkKey>,
    col_bounds: &HashMap<(u8, i32, i32), (i32, i32)>,
    key: ChunkKey,
) -> bool {
    let (lod, cx, cy, cz) = key;
    if lod == 0 {
        return false;
    }
    let clod = lod - 1;
    for dz in 0..2 {
        for dx in 0..2 {
            let chx = cx * 2 + dx;
            let chz = cz * 2 + dz;
            let Some(&(cmin, cmax)) = col_bounds.get(&(clod, chx, chz)) else {
                return false;
            };
            for dy in 0..2 {
                let chy = cy * 2 + dy;
                if chy >= cmin && chy <= cmax && !loaded.contains(&(clod, chx, chy, chz)) {
                    return false;
                }
            }
        }
    }
    true
}

fn has_visible_ancestor(
    loaded: &HashSet<ChunkKey>,
    covered: &HashSet<ChunkKey>,
    mut key: ChunkKey,
) -> bool {
    while let Some(p) = parent_key(key) {
        if loaded.contains(&p) && !covered.contains(&p) {
            return true;
        }
        key = p;
    }
    false
}

pub struct IslandStreamer {
    seed: u64,
    loaded: HashSet<ChunkKey>,
    pending: HashSet<ChunkKey>,
    col_bounds: HashMap<(u8, i32, i32), (i32, i32)>,
    last_centers: [(i32, i32); LOD_COUNT],
    hidden_dirty: bool,
    queue: Arc<(Mutex<SharedQueue>, Condvar)>,
    rx: Receiver<StreamedChunk>,
    workers: Vec<JoinHandle<()>>,
}

impl IslandStreamer {
    pub fn new(seed: u64) -> Self {
        let num_workers = thread::available_parallelism()
            .map(|n| n.get().clamp(2, 6))
            .unwrap_or(4);
        let queue = Arc::new((
            Mutex::new(SharedQueue {
                jobs: BinaryHeap::new(),
                shutdown: false,
            }),
            Condvar::new(),
        ));
        let (tx, rx) = mpsc::channel();
        let mut workers = Vec::with_capacity(num_workers);

        for _ in 0..num_workers {
            let q = Arc::clone(&queue);
            let tx_w = tx.clone();
            workers.push(thread::spawn(move || loop {
                let job = {
                    let (lock, cvar) = &*q;
                    let mut g = lock.lock().expect("streamer lock");
                    while g.jobs.is_empty() && !g.shutdown {
                        g = cvar.wait(g).expect("streamer wait");
                    }
                    if g.shutdown {
                        break;
                    }
                    g.jobs.pop()
                };
                let Some(job) = job else { continue };
                let (lod, cx, cy, cz) = job.key;
                let vox_m = LOD_VOXEL_M[lod as usize];
                let span = CHUNK_SIZE as f32 * vox_m;
                let origin = [cx as f32 * span, cy as f32 * span, cz as f32 * span];
                let padded = generate_island_chunk(cx, cy, cz, vox_m, seed);
                let mesh = greedy_mesh_chunk(&padded, vox_m);
                if tx_w
                    .send(StreamedChunk {
                        key: job.key,
                        origin,
                        voxel_m: vox_m,
                        mesh,
                    })
                    .is_err()
                {
                    break;
                }
            }));
        }

        Self {
            seed,
            loaded: HashSet::with_capacity(2048),
            pending: HashSet::with_capacity(1024),
            col_bounds: HashMap::with_capacity(2048),
            last_centers: [(i32::MAX, i32::MAX); LOD_COUNT],
            hidden_dirty: true,
            queue,
            rx,
            workers,
        }
    }

    pub fn update(&mut self, player_pos: Vec3, max_drain: usize) -> StreamTick {
        let mut centers = [(0i32, 0i32); LOD_COUNT];
        for lod in 0..LOD_COUNT {
            let span = CHUNK_SIZE as f32 * LOD_VOXEL_M[lod];
            centers[lod] = (
                (player_pos.x / span).floor() as i32,
                (player_pos.z / span).floor() as i32,
            );
        }

        let mut removed = Vec::new();
        let mut new_jobs = Vec::new();

        for lod in 0..LOD_COUNT {
            if centers[lod] == self.last_centers[lod] {
                continue;
            }
            self.last_centers[lod] = centers[lod];
            let span = CHUNK_SIZE as f32 * LOD_VOXEL_M[lod];
            let (x0, x1) = aligned_xz(centers[lod].0, ISLAND_LOD_RADII[lod]);
            let (z0, z1) = aligned_xz(centers[lod].1, ISLAND_LOD_RADII[lod]);

            // Menzil dışındaki eski chunk'ları boşalt
            self.loaded.retain(|&k| {
                if k.0 as usize != lod {
                    return true;
                }
                let keep = k.1 >= x0 && k.1 <= x1 && k.3 >= z0 && k.3 <= z1;
                if !keep {
                    removed.push(k);
                    self.hidden_dirty = true;
                }
                keep
            });
            self.pending.retain(|&k| {
                k.0 as usize != lod || (k.1 >= x0 && k.1 <= x1 && k.3 >= z0 && k.3 <= z1)
            });

            // Yeni sütunları tara ve yalnızca yüzey+su bandındaki chunk'ları kuyruğa al
            for cz in z0..=z1 {
                let wz0 = cz as f32 * span;
                for cx in x0..=x1 {
                    let wx0 = cx as f32 * span;
                    let mut mn = f32::MAX;
                    let mut mx = WATER_Y_M;
                    for &(ox, oz) in &[(0.0f32, 0.0f32), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0), (0.5, 0.5)] {
                        let h = sample_island_height_m(wx0 + ox * span, wz0 + oz * span, self.seed);
                        mn = mn.min(h);
                        mx = mx.max(h);
                    }
                    let cy_top = ((mx + 2.0) / span).floor() as i32;
                    let cy_bot = ((mn - 4.0) / span).floor().max(0.0) as i32;
                    self.col_bounds.insert((lod as u8, cx, cz), (cy_bot, cy_top));

                    let dx = (wx0 + 0.5 * span) - player_pos.x;
                    let dz = (wz0 + 0.5 * span) - player_pos.z;
                    let dist_m = (dx * dx + dz * dz).sqrt() as u32;
                    // Önce uzak iskelet (LOD 3 -> 2 -> 1 -> 0) ve yakın mesafe
                    let base_prio = ((LOD_COUNT - 1 - lod) as u32) * 2000 + dist_m;

                    for cy in cy_bot..=cy_top {
                        let key = (lod as u8, cx, cy, cz);
                        if !self.loaded.contains(&key) && self.pending.insert(key) {
                            new_jobs.push(StreamJob {
                                key,
                                priority: base_prio,
                            });
                        }
                    }
                }
            }
        }

        if !new_jobs.is_empty() {
            let (lock, cvar) = &*self.queue;
            let mut g = lock.lock().expect("streamer lock");
            for j in new_jobs {
                g.jobs.push(j);
            }
            cvar.notify_all();
        }

        let mut added = Vec::new();
        let limit = max_drain.max(1);
        for _ in 0..limit {
            match self.rx.try_recv() {
                Ok(res) => {
                    if self.pending.remove(&res.key) {
                        self.loaded.insert(res.key);
                        self.hidden_dirty = true;
                        added.push(res);
                    }
                }
                Err(_) => break,
            }
        }

        let covered_parents = if self.hidden_dirty {
            let mut covered = HashSet::new();
            for &k in &self.loaded {
                if k.0 >= 1 && is_parent_covered(&self.loaded, &self.col_bounds, k) {
                    covered.insert(k);
                }
            }
            let mut hidden = covered.clone();
            for &k in &self.loaded {
                if has_visible_ancestor(&self.loaded, &covered, k) {
                    hidden.insert(k);
                }
            }
            self.hidden_dirty = false;
            Some(hidden)
        } else {
            None
        };

        StreamTick {
            added,
            removed,
            covered_parents,
            loaded_count: self.loaded.len(),
            pending_count: self.pending.len(),
        }
    }
}

impl Drop for IslandStreamer {
    fn drop(&mut self) {
        {
            let (lock, cvar) = &*self.queue;
            let mut g = lock.lock().expect("streamer drop lock");
            g.shutdown = true;
            cvar.notify_all();
        }
        for w in self.workers.drain(..) {
            let _ = w.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DEFAULT_SEED;

    #[test]
    fn test_island_streamer_loads_chunks_cleanly() {
        let mut s = IslandStreamer::new(DEFAULT_SEED);
        let pos = Vec3::new(0.0, 80.0, 120.0);
        let mut total = 0usize;
        for _ in 0..40 {
            let tick = s.update(pos, 16);
            total += tick.added.len();
            if total >= 24 {
                break;
            }
            thread::sleep(std::time::Duration::from_millis(15));
        }
        assert!(total >= 24, "IslandStreamer en az 24 chunk üretmeli: {total}");
    }
}
