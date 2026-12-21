//! Kopuk voksel kümesi (DetachedCluster) fiziği, AABB sıkılaştırma, taban/yan-yüzey aşındırma
//! ve araziye geri oturtma yardımcıları.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet, VecDeque};

use glam::{DVec3, Vec3};

use crate::chunk_streamer::ChunkKey;
use crate::greedy_mesher::{
    greedy_mesh_chunk, GreedyChunkMesh, PaddedChunk, GREEDY_CHUNK_SIZE, MICRO_VOXEL_M,
};
use crate::material;

use super::{CarveResult, EditableMicroWorld};

#[inline]
fn is_hard_rock(m: u8) -> bool {
    matches!(
        m,
        material::STONE
            | material::MOSS_STONE
            | material::WET_GRAVEL
            | material::BASALT
            | material::VOLCANIC_SAND
            | material::CRYSTAL
    )
}

/// Havada kalıp kopan veya Gravity Gun ile sökülen voksel kütlesinin katı greedy-meshed gövdesi.
/// `2.0 m`'den büyük kütleler (`<= 5.0 m`) otomatik olarak dikişsiz `32×32×32` alt-chunk'lara bölünür.
pub struct PendingClusterExtract {
    pub origin: [f32; 3],
    pub size_m: [f32; 3],
    pub span_m: f32,
    pub voxel_count: usize,
    pub dominant_material: u8,
    pub voxels: Vec<([u16; 3], u8)>,
    pub sample_offsets: Vec<([f32; 3], u8)>,
}

pub struct DetachedCluster {
    pub origin: [f32; 3],
    pub size_m: [f32; 3],
    pub span_m: f32,
    pub voxel_count: usize,
    pub dominant_material: u8,
    /// `(yerel_ofset_m, alt_chunk_span_m, greedy_mesh)`
    pub sub_chunks: Vec<([f32; 3], f32, GreedyChunkMesh)>,
    /// Yerel `(lx, ly, lz)` koordinatları ve gerçek malzeme ID'si (kendini aşındırma + zemine oturma için).
    pub voxels: Vec<([u16; 3], u8)>,
    pub sample_offsets: Vec<([f32; 3], u8)>,
}

/// Bir kümenin yerel voksel listesini `(0, 0, 0)` tabanına sıkılaştırır:
/// minimum koordinat `> 0` ise tüm vokselleri `-min` kaydırıp `origin`i `min * MICRO_VOXEL_M` ileri alır,
/// ardından sıkılaştırılmış `(yeni_origin, size_m)` çiftini döndürür.
pub fn normalize_cluster_voxels(origin: Vec3, voxels: &mut [([u16; 3], u8)]) -> (Vec3, Vec3) {
    if voxels.is_empty() {
        return (origin, Vec3::ZERO);
    }
    let mut min_x = u16::MAX;
    let mut min_y = u16::MAX;
    let mut min_z = u16::MAX;
    let mut max_x = 0u16;
    let mut max_y = 0u16;
    let mut max_z = 0u16;
    for &([lx, ly, lz], _) in voxels.iter() {
        min_x = min_x.min(lx);
        min_y = min_y.min(ly);
        min_z = min_z.min(lz);
        max_x = max_x.max(lx);
        max_y = max_y.max(ly);
        max_z = max_z.max(lz);
    }
    if min_x > 0 || min_y > 0 || min_z > 0 {
        for ([lx, ly, lz], _) in voxels.iter_mut() {
            *lx -= min_x;
            *ly -= min_y;
            *lz -= min_z;
        }
    }
    let new_origin = origin
        + Vec3::new(
            min_x as f32 * MICRO_VOXEL_M,
            min_y as f32 * MICRO_VOXEL_M,
            min_z as f32 * MICRO_VOXEL_M,
        );
    let size_m = Vec3::new(
        (max_x as u32 - min_x as u32 + 1) as f32 * MICRO_VOXEL_M,
        (max_y as u32 - min_y as u32 + 1) as f32 * MICRO_VOXEL_M,
        (max_z as u32 - min_z as u32 + 1) as f32 * MICRO_VOXEL_M,
    );
    (new_origin, size_m)
}

/// Verilen yerel voksel listesini (`<= 5 m`) dikişsiz `32×32×32` greedy-meshed alt-chunk listesine çevirir.
pub fn build_cluster_sub_meshes(
    voxels: &[([u16; 3], u8)],
    origin_y: f32,
) -> Vec<([f32; 3], f32, GreedyChunkMesh)> {
    build_cluster_sub_meshes_lod(voxels, origin_y, 0)
}

/// Verilen yerel voksel listesini istenen LOD seviyesine (`0 = 6.25 cm`, `1 = 12.5 cm`, `2 = 25 cm`) göre greedy-meshler.
pub fn build_cluster_sub_meshes_lod(
    voxels: &[([u16; 3], u8)],
    origin_y: f32,
    lod: u8,
) -> Vec<([f32; 3], f32, GreedyChunkMesh)> {
    if voxels.is_empty() {
        return Vec::new();
    }
    let lod = lod.min(2);
    let step_vox = 1u16 << lod;
    let vox_m = MICRO_VOXEL_M * (step_vox as f32);
    let cs = GREEDY_CHUNK_SIZE as i32;
    let chunk_m = GREEDY_CHUNK_SIZE as f32 * vox_m;
    let mut max_cx = 0i32;
    let mut max_cy = 0i32;
    let mut max_cz = 0i32;
    let mut valid_count = 0usize;
    for &([lx, ly, lz], mat) in voxels {
        if mat == material::AIR || mat == material::WATER {
            continue;
        }
        max_cx = max_cx.max(((lx >> lod) as i32) / cs);
        max_cy = max_cy.max(((ly >> lod) as i32) / cs);
        max_cz = max_cz.max(((lz >> lod) as i32) / cs);
        valid_count += 1;
    }
    if valid_count == 0 {
        return Vec::new();
    }
    let nx = (max_cx + 2) as usize;
    let ny = (max_cy + 2) as usize;
    let nz = (max_cz + 2) as usize;
    let grid_len = nx.saturating_mul(ny).saturating_mul(nz);

    let mut chunks: Vec<((i32, i32, i32), Box<PaddedChunk>)> = Vec::new();
    if grid_len <= 16_384 {
        let mut grid = vec![-1i32; grid_len];
        #[inline]
        fn get_idx(
            grid: &mut [i32],
            chunks: &mut Vec<((i32, i32, i32), Box<PaddedChunk>)>,
            nx: usize,
            nz: usize,
            cx: i32,
            cy: i32,
            cz: i32,
        ) -> usize {
            let gi = ((cy as usize * nz) + cz as usize) * nx + cx as usize;
            let cur = grid[gi];
            if cur >= 0 {
                cur as usize
            } else {
                let idx = chunks.len();
                chunks.push(((cx, cy, cz), Box::new(PaddedChunk::new_empty())));
                grid[gi] = idx as i32;
                idx
            }
        }
        for &([lx, ly, lz], mat) in voxels {
            if mat == material::AIR || mat == material::WATER {
                continue;
            }
            let vx = (lx >> lod) as i32;
            let vy = (ly >> lod) as i32;
            let vz = (lz >> lod) as i32;
            let cx = vx / cs;
            let cy = vy / cs;
            let cz = vz / cs;
            let rx = (vx % cs) as usize;
            let ry = (vy % cs) as usize;
            let rz = (vz % cs) as usize;
            let idx = get_idx(&mut grid, &mut chunks, nx, nz, cx, cy, cz);
            if lod > 0 && chunks[idx].1.get(rx + 1, ry + 1, rz + 1) != material::AIR {
                continue;
            }
            chunks[idx].1.set(rx + 1, ry + 1, rz + 1, mat);
            if rx == 0 && cx > 0 {
                let n = get_idx(&mut grid, &mut chunks, nx, nz, cx - 1, cy, cz);
                chunks[n].1.set(GREEDY_CHUNK_SIZE + 1, ry + 1, rz + 1, mat);
            } else if rx == GREEDY_CHUNK_SIZE - 1 {
                let n = get_idx(&mut grid, &mut chunks, nx, nz, cx + 1, cy, cz);
                chunks[n].1.set(0, ry + 1, rz + 1, mat);
            }
            if ry == 0 && cy > 0 {
                let n = get_idx(&mut grid, &mut chunks, nx, nz, cx, cy - 1, cz);
                chunks[n].1.set(rx + 1, GREEDY_CHUNK_SIZE + 1, rz + 1, mat);
            } else if ry == GREEDY_CHUNK_SIZE - 1 {
                let n = get_idx(&mut grid, &mut chunks, nx, nz, cx, cy + 1, cz);
                chunks[n].1.set(rx + 1, 0, rz + 1, mat);
            }
            if rz == 0 && cz > 0 {
                let n = get_idx(&mut grid, &mut chunks, nx, nz, cx, cy, cz - 1);
                chunks[n].1.set(rx + 1, ry + 1, GREEDY_CHUNK_SIZE + 1, mat);
            } else if rz == GREEDY_CHUNK_SIZE - 1 {
                let n = get_idx(&mut grid, &mut chunks, nx, nz, cx, cy, cz + 1);
                chunks[n].1.set(rx + 1, ry + 1, 0, mat);
            }
        }
    } else {
        let mut map: HashMap<(i32, i32, i32), Box<PaddedChunk>> = HashMap::new();
        for &([lx, ly, lz], mat) in voxels {
            if mat == material::AIR || mat == material::WATER {
                continue;
            }
            let vx = (lx >> lod) as i32;
            let vy = (ly >> lod) as i32;
            let vz = (lz >> lod) as i32;
            let cx = vx.div_euclid(cs);
            let cy = vy.div_euclid(cs);
            let cz = vz.div_euclid(cs);
            let rx = vx.rem_euclid(cs) as usize;
            let ry = vy.rem_euclid(cs) as usize;
            let rz = vz.rem_euclid(cs) as usize;
            let entry = map
                .entry((cx, cy, cz))
                .or_insert_with(|| Box::new(PaddedChunk::new_empty()));
            if lod > 0 && entry.get(rx + 1, ry + 1, rz + 1) != material::AIR {
                continue;
            }
            entry.set(rx + 1, ry + 1, rz + 1, mat);
            if rx == 0 && cx > 0 {
                map.entry((cx - 1, cy, cz))
                    .or_insert_with(|| Box::new(PaddedChunk::new_empty()))
                    .set(GREEDY_CHUNK_SIZE + 1, ry + 1, rz + 1, mat);
            } else if rx == GREEDY_CHUNK_SIZE - 1 {
                map.entry((cx + 1, cy, cz))
                    .or_insert_with(|| Box::new(PaddedChunk::new_empty()))
                    .set(0, ry + 1, rz + 1, mat);
            }
            if ry == 0 && cy > 0 {
                map.entry((cx, cy - 1, cz))
                    .or_insert_with(|| Box::new(PaddedChunk::new_empty()))
                    .set(rx + 1, GREEDY_CHUNK_SIZE + 1, rz + 1, mat);
            } else if ry == GREEDY_CHUNK_SIZE - 1 {
                map.entry((cx, cy + 1, cz))
                    .or_insert_with(|| Box::new(PaddedChunk::new_empty()))
                    .set(rx + 1, 0, rz + 1, mat);
            }
            if rz == 0 && cz > 0 {
                map.entry((cx, cy, cz - 1))
                    .or_insert_with(|| Box::new(PaddedChunk::new_empty()))
                    .set(rx + 1, ry + 1, GREEDY_CHUNK_SIZE + 1, mat);
            } else if rz == GREEDY_CHUNK_SIZE - 1 {
                map.entry((cx, cy, cz + 1))
                    .or_insert_with(|| Box::new(PaddedChunk::new_empty()))
                    .set(rx + 1, ry + 1, 0, mat);
            }
        }
        chunks = map.into_iter().collect();
    }

    let mut out = Vec::with_capacity(chunks.len());
    if chunks.len() >= 4 {
        let workers = std::thread::available_parallelism()
            .map(|n| n.get().clamp(2, 4))
            .unwrap_or(2)
            .min(chunks.len());
        let batch = chunks.len().div_ceil(workers);
        std::thread::scope(|s| {
            let mut handles = Vec::with_capacity(workers);
            for slice in chunks.chunks(batch) {
                handles.push(s.spawn(move || {
                    let mut local = Vec::with_capacity(slice.len());
                    for ((cx, cy, cz), ch) in slice {
                        let off = [
                            *cx as f32 * chunk_m,
                            *cy as f32 * chunk_m,
                            *cz as f32 * chunk_m,
                        ];
                        let mesh = greedy_mesh_chunk(ch, origin_y + off[1], vox_m);
                        if !mesh.is_empty() {
                            local.push((off, chunk_m, mesh));
                        }
                    }
                    local
                }));
            }
            for h in handles {
                if let Ok(local) = h.join() {
                    out.extend(local);
                }
            }
        });
    } else {
        for ((cx, cy, cz), ch) in &chunks {
            let off = [
                *cx as f32 * chunk_m,
                *cy as f32 * chunk_m,
                *cz as f32 * chunk_m,
            ];
            let mesh = greedy_mesh_chunk(ch, origin_y + off[1], vox_m);
            if !mesh.is_empty() {
                out.push((off, chunk_m, mesh));
            }
        }
    }
    out
}

fn build_detached_cluster(cluster: &[(i32, i32, i32, u8)]) -> Option<DetachedCluster> {
    build_detached_cluster_lod(cluster, 0)
}

fn build_detached_cluster_lod(cluster: &[(i32, i32, i32, u8)], lod: u8) -> Option<DetachedCluster> {
    if cluster.is_empty() {
        return None;
    }
    let mut bmin = [i32::MAX; 3];
    let mut bmax = [i32::MIN; 3];
    let mut c_mats = [0usize; 64];
    for &(vx, vy, vz, mat) in cluster {
        bmin[0] = bmin[0].min(vx);
        bmin[1] = bmin[1].min(vy);
        bmin[2] = bmin[2].min(vz);
        bmax[0] = bmax[0].max(vx);
        bmax[1] = bmax[1].max(vy);
        bmax[2] = bmax[2].max(vz);
        if (mat as usize) < c_mats.len() {
            c_mats[mat as usize] += 1;
        }
    }
    let dx = (bmax[0] - bmin[0] + 1) as usize;
    let dy = (bmax[1] - bmin[1] + 1) as usize;
    let dz = (bmax[2] - bmin[2] + 1) as usize;
    let mut dom_mat = material::STONE;
    let mut best_c = 0usize;
    for (m, &cnt) in c_mats.iter().enumerate() {
        if m != material::AIR as usize && cnt > best_c {
            best_c = cnt;
            dom_mat = m as u8;
        }
    }
    let stride = (cluster.len() / 48).max(1);
    let mut sample_offsets = Vec::with_capacity(48);
    let mut local_voxels = Vec::with_capacity(cluster.len());
    for (i, &(vx, vy, vz, mat)) in cluster.iter().enumerate() {
        let lx = (vx - bmin[0]) as u16;
        let ly = (vy - bmin[1]) as u16;
        let lz = (vz - bmin[2]) as u16;
        local_voxels.push(([lx, ly, lz], mat));
        if i % stride == 0 && sample_offsets.len() < 48 {
            sample_offsets.push((
                [
                    (lx as f32 + 0.5) * MICRO_VOXEL_M,
                    (ly as f32 + 0.5) * MICRO_VOXEL_M,
                    (lz as f32 + 0.5) * MICRO_VOXEL_M,
                ],
                mat,
            ));
        }
    }
    let origin = [
        bmin[0] as f32 * MICRO_VOXEL_M,
        bmin[1] as f32 * MICRO_VOXEL_M,
        bmin[2] as f32 * MICRO_VOXEL_M,
    ];
    let sub_chunks = build_cluster_sub_meshes_lod(&local_voxels, origin[1], lod);
    if sub_chunks.is_empty() {
        return None;
    }
    let size_m = [
        dx as f32 * MICRO_VOXEL_M,
        dy as f32 * MICRO_VOXEL_M,
        dz as f32 * MICRO_VOXEL_M,
    ];
    let span_m = size_m[0].max(size_m[1]).max(size_m[2]);
    Some(DetachedCluster {
        origin,
        size_m,
        span_m,
        voxel_count: cluster.len(),
        dominant_material: dom_mat,
        sub_chunks,
        voxels: local_voxels,
        sample_offsets,
    })
}

impl EditableMicroWorld {
    /// Koparma/çökme sırasında henüz RAM'de bulunmayan (prosedürel) bir chunk'ı belleğe üretir;
    /// böylece `set_voxel_and_padding(..., AIR)` sessizce başarısız olup vokseli havada bırakmaz.
    fn ensure_chunk_loaded(&mut self, vx: i32, vy: i32, vz: i32) {
        let (ckey, _) = Self::voxel_to_chunk_local(vx, vy, vz);
        if self.chunks.contains_key(&ckey) {
            return;
        }
        let seed = self.seed;
        self.chunks.insert(
            ckey,
            crate::greedy_mesher::generate_landscape_chunk_ex(
                ckey.0,
                ckey.1,
                ckey.2,
                MICRO_VOXEL_M,
                seed,
                false,
                true,
                false,
            ),
        );
    }

    /// Kazı sonrası çevrede zemine bağlantısı kopup havada kalan voksel adacıklarını (`<= 36_000` voksel)
    /// aşağı-öncelikli (min-Y) 3B 6-komşulu BFS ile tespit eder, ızgaradan söker; küçükleri parçacık,
    /// orta/büyükleri katı greedy-meshed düşen gövde olarak döndürür.
    ///
    /// Limit üstü devasa havada kalan kütlelerde (örn. altı tamamen oyulmuş dağ tepesi > 36_000 voksel),
    /// tek bir dev rigid body yerine alt/kenar kısımlardan gerçekçi boyutlu (`2_000..=6_000` voksellik)
    /// kaya kümeleri koparıp dünyadan silerek kademeli çökme (progressive collapse) tetikler.
    pub(super) fn detach_floating_clusters(
        &mut self,
        min_v: [i32; 3],
        max_v: [i32; 3],
        dirty_keys: &mut HashSet<(i32, i32, i32)>,
    ) -> (Vec<([f32; 3], u8)>, Vec<DetachedCluster>) {
        self.detach_floating_clusters_budgeted(min_v, max_v, dirty_keys, 24_000, None)
    }

    pub(super) fn detach_floating_clusters_budgeted(
        &mut self,
        min_v: [i32; 3],
        max_v: [i32; 3],
        dirty_keys: &mut HashSet<(i32, i32, i32)>,
        max_total_visits: usize,
        max_ms: Option<f32>,
    ) -> (Vec<([f32; 3], u8)>, Vec<DetachedCluster>) {
        const MAX_DETACH_VOXELS: usize = 32_000;
        const MAX_HORIZ_UP_DIST: i32 = 128; // 8.0 m yatay/yukarı arama sınırı
        const MAX_DOWN_ANCHOR_DROP: i32 = 128; // 8.0 m kesintisiz aşağı iniş = gerçek zemin ankrajı
        const COLLAPSE_CHUNK_TARGET: usize = 7_200;
        let t_budget_start = max_ms.map(|_| std::time::Instant::now());
        const COLLAPSE_CHUNK_RADIUS: i32 = 24;
        const MAX_COLLAPSE_CHUNKS: usize = 2;
        const DIRS: [(i32, i32, i32); 6] = [
            (0, -1, 0),
            (1, 0, 0),
            (-1, 0, 0),
            (0, 0, 1),
            (0, 0, -1),
            (0, 1, 0),
        ];

        // Yalnızca yapraklar hariç tutulur (taş bloklar yapraklara çapalanmasın);
        // inşa edilen ahşap/odun bloklar dahil tüm katı yapılar havada kalınca düşer.
        let is_solid_mat =
            |m: u8| m != material::AIR && m != material::WATER && !material::is_leaves(m);
        let sx0 = min_v[0] - 1;
        let sx1 = max_v[0] + 1;
        let sy0 = (min_v[1] - 1).max(1);
        let sy1 = max_v[1] + 1;
        let sz0 = min_v[2] - 1;
        let sz1 = max_v[2] + 1;

        struct FastCoordSet {
            base: [i32; 3],
            slots: Vec<u64>,
            len: usize,
            mask: usize,
        }
        impl FastCoordSet {
            fn new(base: [i32; 3], cap_pow2: usize) -> Self {
                let cap = cap_pow2.max(64).next_power_of_two();
                Self {
                    base,
                    slots: vec![u64::MAX; cap],
                    len: 0,
                    mask: cap - 1,
                }
            }
            #[inline]
            fn pack(&self, x: i32, y: i32, z: i32) -> u64 {
                let dx = (x - self.base[0]) as i64 & 0x1F_FFFF;
                let dy = (y - self.base[1]) as i64 & 0x1F_FFFF;
                let dz = (z - self.base[2]) as i64 & 0x1F_FFFF;
                (dx as u64) | ((dy as u64) << 21) | ((dz as u64) << 42)
            }
            #[inline]
            fn hash_key(k: u64) -> usize {
                let mut h = k ^ (k >> 30);
                h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
                (h ^ (h >> 27)) as usize
            }
            fn grow(&mut self) {
                let new_cap = self.slots.len() * 2;
                let new_mask = new_cap - 1;
                let mut new_slots = vec![u64::MAX; new_cap];
                for &k in &self.slots {
                    if k == u64::MAX {
                        continue;
                    }
                    let mut idx = Self::hash_key(k) & new_mask;
                    while new_slots[idx] != u64::MAX {
                        idx = (idx + 1) & new_mask;
                    }
                    new_slots[idx] = k;
                }
                self.slots = new_slots;
                self.mask = new_mask;
            }
            #[inline]
            fn contains(&self, v: &(i32, i32, i32)) -> bool {
                let k = self.pack(v.0, v.1, v.2);
                let mut idx = Self::hash_key(k) & self.mask;
                loop {
                    let cur = self.slots[idx];
                    if cur == k {
                        return true;
                    }
                    if cur == u64::MAX {
                        return false;
                    }
                    idx = (idx + 1) & self.mask;
                }
            }
            #[inline]
            fn insert(&mut self, v: (i32, i32, i32)) -> bool {
                if (self.len + 1) * 2 >= self.slots.len() {
                    self.grow();
                }
                let k = self.pack(v.0, v.1, v.2);
                let mut idx = Self::hash_key(k) & self.mask;
                loop {
                    let cur = self.slots[idx];
                    if cur == k {
                        return false;
                    }
                    if cur == u64::MAX {
                        self.slots[idx] = k;
                        self.len += 1;
                        return true;
                    }
                    idx = (idx + 1) & self.mask;
                }
            }
            #[inline]
            fn insert_raw(&mut self, k: u64) {
                if (self.len + 1) * 2 >= self.slots.len() {
                    self.grow();
                }
                let mut idx = Self::hash_key(k) & self.mask;
                loop {
                    let cur = self.slots[idx];
                    if cur == k {
                        return;
                    }
                    if cur == u64::MAX {
                        self.slots[idx] = k;
                        self.len += 1;
                        return;
                    }
                    idx = (idx + 1) & self.mask;
                }
            }
            fn clear(&mut self) {
                self.slots.fill(u64::MAX);
                self.len = 0;
            }
            fn drain_into(&mut self, dst: &mut FastCoordSet) {
                for &k in &self.slots {
                    if k != u64::MAX {
                        dst.insert_raw(k);
                    }
                }
                self.clear();
            }
        }

        let base = [sx0, sy0, sz0];
        let mut anchored = FastCoordSet::new(base, 4096);
        let mut detached_set = FastCoordSet::new(base, 1024);
        let mut collapse_seen = FastCoordSet::new(base, 1024);
        let mut detached_out: Vec<([f32; 3], u8)> = Vec::new();
        let mut clusters_out: Vec<DetachedCluster> = Vec::new();
        let mut total_visits = 0usize;

        let mut heap: BinaryHeap<Reverse<(i32, i32, i32)>> = BinaryHeap::with_capacity(1024);
        let mut cluster: Vec<(i32, i32, i32, u8)> = Vec::with_capacity(1024);
        let mut local_vis = FastCoordSet::new(base, 4096);
        let mut collapse_q: VecDeque<(i32, i32, i32)> = VecDeque::with_capacity(512);
        let mut collapse_vis = FastCoordSet::new(base, 1024);
        let mut collapse_piece: Vec<(i32, i32, i32, u8)> = Vec::with_capacity(512);
        let mut pending_clear: Vec<(i32, i32, i32)> = Vec::new();
        let mut new_collapse_seeds: Vec<(i32, i32, i32)> = Vec::new();
        let pending_seed_room = 256usize.saturating_sub(self.pending_collapse_seeds.len());

        struct ChunkVoxelCache<'a> {
            chunks: &'a HashMap<(i32, i32, i32), crate::PaddedChunk>,
            seed: u64,
            last_ckey: (i32, i32, i32),
            last_chunk: Option<&'a crate::PaddedChunk>,
            col_cache: [(i32, i32, f32, f32); 256],
        }
        impl<'a> ChunkVoxelCache<'a> {
            #[inline]
            fn get(&mut self, vx: i32, vy: i32, vz: i32) -> u8 {
                if vy < -8000 {
                    return material::STONE;
                }
                let (ckey, (lx, ly, lz)) = EditableMicroWorld::voxel_to_chunk_local(vx, vy, vz);
                if ckey != self.last_ckey {
                    self.last_ckey = ckey;
                    self.last_chunk = self.chunks.get(&ckey);
                }
                if let Some(ch) = self.last_chunk {
                    return ch.get(lx + 1, ly + 1, lz + 1);
                }
                let cidx = ((vx.wrapping_mul(73856093) ^ vz.wrapping_mul(19349663)) as usize) & 255;
                let (cx, cz, ch, cwater) = self.col_cache[cidx];
                let (h, local_water_y) = if cx == vx && cz == vz {
                    (ch, cwater)
                } else {
                    let wx = (vx as f32 + 0.5) * MICRO_VOXEL_M;
                    let wz = (vz as f32 + 0.5) * MICRO_VOXEL_M;
                    let (h, _, lw) = crate::terrain_noise::sample_landscape_full_m(wx, wz, self.seed);
                    self.col_cache[cidx] = (vx, vz, h, lw);
                    (h, lw)
                };
                let wy = (vy as f32 + 0.5) * MICRO_VOXEL_M;
                if wy <= h {
                    material::STONE
                } else if wy <= local_water_y {
                    material::WATER
                } else {
                    material::AIR
                }
            }
            /// Bu voksel düzenlenmemiş (chunk tablosunda olmayan) doğal arazi tabanına mı ait?
            #[inline]
            fn is_unedited_ground(&mut self, vx: i32, vy: i32, vz: i32) -> bool {
                if vy < -8000 {
                    return true;
                }
                let (ckey, _) = EditableMicroWorld::voxel_to_chunk_local(vx, vy, vz);
                if self.chunks.contains_key(&ckey) {
                    return false;
                }
                let m = self.get(vx, vy, vz);
                m != material::AIR && m != material::WATER
            }
        }
        let mut reader = ChunkVoxelCache {
            chunks: &self.chunks,
            seed: self.seed,
            last_ckey: (i32::MAX, i32::MAX, i32::MAX),
            last_chunk: None,
            col_cache: [(i32::MAX, i32::MAX, 0.0, 0.0); 256],
        };

        let scan_step: usize = if (sx1 - sx0) > 24 || (sz1 - sz0) > 24 { 2 } else { 1 };

        // Kazılan hacmin tüm 6 yüzündeki hava-komşulu katı vokselleri YUKARIDAN AŞAĞIYA tara:
        // böylece taban ankrajları kotayı doldurmadan kesilen dağ tavanı her zaman yakalanır!
        'scan: for vy in (sy0..=sy1).rev().step_by(scan_step) {
            for vz in (sz0..=sz1).step_by(scan_step) {
                for vx in (sx0..=sx1).step_by(scan_step) {
                    if total_visits >= max_total_visits {
                        break 'scan;
                    }
                    if let (Some(t0), Some(lim_ms)) = (t_budget_start, max_ms) {
                        if total_visits > 0 && t0.elapsed().as_secs_f32() * 1000.0 >= lim_ms {
                            break 'scan;
                        }
                    }
                    let seed_v = (vx, vy, vz);
                    if anchored.contains(&seed_v)
                        || detached_set.contains(&seed_v)
                        || collapse_seen.contains(&seed_v)
                    {
                        continue;
                    }
                    let sm = reader.get(vx, vy, vz);
                    if !is_solid_mat(sm) {
                        continue;
                    }
                    // Yalnızca havaya/suya komşu sınır voksellerinden başla (iç hacmi atla).
                    let mut touches_empty = false;
                    for &(dx, dy, dz) in &DIRS {
                        if !is_solid_mat(reader.get(vx + dx, vy + dy, vz + dz)) {
                            touches_empty = true;
                            break;
                        }
                    }
                    if !touches_empty {
                        continue;
                    }

                    // Hızlı dikey ankraj sondası: tohumun doğrudan altında kesintisiz katı zemin varsa
                    // (MAX_DOWN_ANCHOR_DROP = 128 voksel = 8 m boyunca boşluk yoksa) BinaryHeap BFS'e hiç girme!
                    let mut straight_grounded = false;
                    for dy in 1..=MAX_DOWN_ANCHOR_DROP {
                        let py = vy - dy;
                        if py <= 0 {
                            straight_grounded = true;
                            break;
                        }
                        if !is_solid_mat(reader.get(vx, py, vz)) {
                            break;
                        }
                        if dy == MAX_DOWN_ANCHOR_DROP {
                            straight_grounded = true;
                        }
                    }
                    if straight_grounded {
                        anchored.insert(seed_v);
                        continue;
                    }

                    heap.clear();
                    cluster.clear();
                    local_vis.clear();
                    heap.push(Reverse((seed_v.1, seed_v.0, seed_v.2)));
                    local_vis.insert(seed_v);
                    let mut is_anchored = false;
                    let mut hit_limit = false;
                    let mut min_reached_y = seed_v.1;

                    while let Some(Reverse((y, x, z))) = heap.pop() {
                        total_visits += 1;
                        if y < min_reached_y {
                            min_reached_y = y;
                        }
                        if y <= 0 || seed_v.1 - y >= MAX_DOWN_ANCHOR_DROP {
                            is_anchored = true;
                            break;
                        }
                        if (x - seed_v.0).abs() > MAX_HORIZ_UP_DIST
                            || (y - seed_v.1) > MAX_HORIZ_UP_DIST
                            || (z - seed_v.2).abs() > MAX_HORIZ_UP_DIST
                            || cluster.len() >= MAX_DETACH_VOXELS
                        {
                            hit_limit = true;
                            break;
                        }
                        if total_visits >= max_total_visits {
                            // İnce BFS bütçesi doldu: körlemesine `is_anchored = true` demek yerine
                            // 25 cm (4×4×4) kaba-hücre bağlantı analiziyle gerçekten zemine bağlı mı doğrula!
                            hit_limit = true;
                            break;
                        }

                        let m = reader.get(x, y, z);
                        if !is_solid_mat(m) {
                            continue;
                        }
                        cluster.push((x, y, z, m));

                        for &(dx, dy, dz) in &DIRS {
                            let nb = (x + dx, y + dy, z + dz);
                            if anchored.contains(&nb) {
                                is_anchored = true;
                                break;
                            }
                            if local_vis.contains(&nb) || detached_set.contains(&nb) {
                                continue;
                            }
                            let nm = reader.get(nb.0, nb.1, nb.2);
                            if is_solid_mat(nm) {
                                local_vis.insert(nb);
                                heap.push(Reverse((nb.1, nb.0, nb.2)));
                            }
                        }
                        if is_anchored {
                            break;
                        }
                    }

                    // İnce BFS sınıra/bütçeye takıldıysa 25 cm (4×4×4 voksel) kaba-hücre BFS ile
                    // zemine gerçek bağlantı olup olmadığını < 0.5 ms içinde kesinleştir.
                    let mut whole_floating_cells: Option<Vec<(i32, i32, i32)>> = None;
                    if !is_anchored && hit_limit {
                        const COARSE_S: i32 = 4;
                        const MAX_COARSE_CELLS: usize = 8_192;
                        const MAX_WHOLE_BODY_CELLS: usize = 4_096; // ~64 m³: tek parça bütün düşer!
                        const MAX_COARSE_HORIZ: i32 = 64; // 16 m yatay arama
                        const MAX_COARSE_DROP: i32 = 32; // 8 m dikey iniş = gerçek zemin ankrajı
                        let sc = (
                            seed_v.0.div_euclid(COARSE_S),
                            seed_v.1.div_euclid(COARSE_S),
                            seed_v.2.div_euclid(COARSE_S),
                        );
                        let cut_cx0 = (min_v[0] - 1).div_euclid(COARSE_S);
                        let cut_cx1 = (max_v[0] + 1).div_euclid(COARSE_S);
                        let cut_cy0 = (min_v[1] - 1).div_euclid(COARSE_S);
                        let cut_cy1 = (max_v[1] + 1).div_euclid(COARSE_S);
                        let cut_cz0 = (min_v[2] - 1).div_euclid(COARSE_S);
                        let cut_cz1 = (max_v[2] + 1).div_euclid(COARSE_S);

                        let mut c_heap: BinaryHeap<Reverse<(i32, i32, i32)>> =
                            BinaryHeap::with_capacity(256);
                        let mut c_vis = FastCoordSet::new([sc.0, sc.1, sc.2], 512);
                        let mut c_list: Vec<(i32, i32, i32)> = Vec::with_capacity(256);
                        c_heap.push(Reverse((sc.1, sc.0, sc.2)));
                        c_vis.insert(sc);
                        let mut coarse_visits = 0usize;
                        let mut coarse_anchored = false;

                        while let Some(Reverse((cy, cx, cz))) = c_heap.pop() {
                            coarse_visits += 1;
                            if c_list.len() <= MAX_WHOLE_BODY_CELLS {
                                c_list.push((cx, cy, cz));
                            }
                            let bx = cx * COARSE_S;
                            let by = cy * COARSE_S;
                            let bz = cz * COARSE_S;
                            if cy <= 0
                                || sc.1 - cy >= MAX_COARSE_DROP
                                || reader.is_unedited_ground(bx + 2, by, bz + 2)
                            {
                                coarse_anchored = true;
                                break;
                            }
                            if coarse_visits >= MAX_COARSE_CELLS {
                                // 8192 kaba hücre (524k voksel = 128 m³) tarandı ve gerçek zemine
                                // ulaşılamadı: havada asılı yapıdır!
                                break;
                            }
                            let overlaps_cut = cx >= cut_cx0
                                && cx <= cut_cx1
                                && cy >= cut_cy0
                                && cy <= cut_cy1
                                && cz >= cut_cz0
                                && cz <= cut_cz1;

                            for &(dx, dy, dz) in &DIRS {
                                let ncx = cx + dx;
                                let ncy = cy + dy;
                                let ncz = cz + dz;
                                if (ncx - sc.0).abs() > MAX_COARSE_HORIZ
                                    || (ncy - sc.1) > MAX_COARSE_HORIZ
                                    || (ncz - sc.2).abs() > MAX_COARSE_HORIZ
                                {
                                    continue;
                                }
                                if c_vis.contains(&(ncx, ncy, ncz)) {
                                    continue;
                                }
                                // İnce 1-voksel yatay kesiklerde kaba hücrenin kesiğin üstünden altına
                                // köprü kurmasını engelle: kesik kutusuyla çakışan hücrede aşağı geçiş
                                // için en az bir (x, z) sütununun 4 Y katmanı birden dolu olmalı.
                                if dy == -1 && overlaps_cut {
                                    let mut has_full_col = false;
                                    'col_chk: for oz in 0..COARSE_S {
                                        for ox in 0..COARSE_S {
                                            if is_solid_mat(reader.get(bx + ox, by, bz + oz))
                                                && is_solid_mat(reader.get(bx + ox, by + 1, bz + oz))
                                                && is_solid_mat(reader.get(bx + ox, by + 2, bz + oz))
                                                && is_solid_mat(reader.get(bx + ox, by + 3, bz + oz))
                                                && is_solid_mat(reader.get(bx + ox, by - 1, bz + oz))
                                            {
                                                has_full_col = true;
                                                break 'col_chk;
                                            }
                                        }
                                    }
                                    if !has_full_col {
                                        continue;
                                    }
                                }
                                // İki kaba hücre arasında yalnızca ortak yüzde karşılıklı dolu voksel çifti varsa geç.
                                let mut face_connected = false;
                                'face_chk: for u in 0..COARSE_S {
                                    for v in 0..COARSE_S {
                                        let (ax, ay, az, nbx, nby, nbz) = match (dx, dy, dz) {
                                            (1, 0, 0) => (bx + 3, by + u, bz + v, bx + 4, by + u, bz + v),
                                            (-1, 0, 0) => (bx, by + u, bz + v, bx - 1, by + u, bz + v),
                                            (0, 1, 0) => (bx + u, by + 3, bz + v, bx + u, by + 4, bz + v),
                                            (0, -1, 0) => (bx + u, by, bz + v, bx + u, by - 1, bz + v),
                                            (0, 0, 1) => (bx + u, by + v, bz + 3, bx + u, by + v, bz + 4),
                                            _ => (bx + u, by + v, bz, bx + u, by + v, bz - 1),
                                        };
                                        if is_solid_mat(reader.get(ax, ay, az))
                                            && is_solid_mat(reader.get(nbx, nby, nbz))
                                        {
                                            face_connected = true;
                                            break 'face_chk;
                                        }
                                    }
                                }
                                if face_connected {
                                    c_vis.insert((ncx, ncy, ncz));
                                    c_heap.push(Reverse((ncy, ncx, ncz)));
                                }
                            }
                        }

                        if coarse_anchored {
                            is_anchored = true;
                        } else if max_ms.is_some()
                            && coarse_visits < MAX_COARSE_CELLS
                            && c_list.len() <= MAX_WHOLE_BODY_CELLS
                        {
                            // <= 64 m³ inşa edilmiş duvar/kule tamamen havada: 15 küçük küpe bölmek yerine
                            // kaba hücrelerdeki tüm dolu vokselleri tek bir bütün gövde olarak topla!
                            whole_floating_cells = Some(c_list);
                        }
                    }

                    if is_anchored {
                        local_vis.drain_into(&mut anchored);
                    } else if !hit_limit && !cluster.is_empty() {
                        // Tamamen kopuk orta/büyük küme (<= MAX_DETACH_VOXELS): tek parça sök!
                        for &(cx, cy, cz, _) in &cluster {
                            detached_set.insert((cx, cy, cz));
                            pending_clear.push((cx, cy, cz));
                        }
                        if cluster.len() >= 8 {
                            if let Some(dc) = build_detached_cluster(&cluster) {
                                clusters_out.push(dc);
                            }
                        } else {
                            for &(cx, cy, cz, mat) in &cluster {
                                detached_out.push((
                                    [
                                        (cx as f32 + 0.5) * MICRO_VOXEL_M,
                                        (cy as f32 + 0.5) * MICRO_VOXEL_M,
                                        (cz as f32 + 0.5) * MICRO_VOXEL_M,
                                    ],
                                    mat,
                                ));
                            }
                        }
                    } else if let Some(ref cells) = whole_floating_cells {
                        // <= 64 m³ havada kalan bütün yapı (örn. inşa edilmiş duvar/kule):
                        // 15 küçük küpe parçalamak yerine tek bir ağır bütün `DetachedCluster` olarak düşür!
                        let mut whole_vox: Vec<(i32, i32, i32, u8)> =
                            Vec::with_capacity((cells.len() * 32).min(262_144));
                        let mut overflowed = false;
                        'collect_whole: for &(cx, cy, cz) in cells {
                            let bx = cx * 4;
                            let by = cy * 4;
                            let bz = cz * 4;
                            for oy in 0..4 {
                                let vy = by + oy;
                                if vy <= 0 {
                                    continue;
                                }
                                for oz in 0..4 {
                                    let vz = bz + oz;
                                    for ox in 0..4 {
                                        let vx = bx + ox;
                                        if detached_set.contains(&(vx, vy, vz)) {
                                            continue;
                                        }
                                        let m = reader.get(vx, vy, vz);
                                        if is_solid_mat(m) {
                                            whole_vox.push((vx, vy, vz, m));
                                            if whole_vox.len() > 260_000 {
                                                overflowed = true;
                                                break 'collect_whole;
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        if !overflowed && whole_vox.len() >= 8 {
                            for &(vx, vy, vz, _) in &whole_vox {
                                detached_set.insert((vx, vy, vz));
                                pending_clear.push((vx, vy, vz));
                            }
                            let lod = if whole_vox.len() > 32_000 { 1 } else { 0 };
                            if let Some(dc) = build_detached_cluster_lod(&whole_vox, lod) {
                                clusters_out.push(dc);
                            }
                            // Kopan bütün kütlenin çevresinde kalabilecek küçük havada kırıntıları
                            // bir sonraki adımda temizlemek için komşu tohumları kuyruğa ekle.
                            if new_collapse_seeds.len() < pending_seed_room {
                                let step_n = (whole_vox.len() / 256).max(1);
                                for &(vx, vy, vz, _) in whole_vox.iter().step_by(step_n) {
                                    for &(dx, dy, dz) in &DIRS {
                                        let nb = (vx + dx, vy + dy, vz + dz);
                                        if nb.1 > 0
                                            && !detached_set.contains(&nb)
                                            && !anchored.contains(&nb)
                                            && is_solid_mat(reader.get(nb.0, nb.1, nb.2))
                                        {
                                            new_collapse_seeds.push(nb);
                                            if new_collapse_seeds.len() >= pending_seed_room {
                                                break;
                                            }
                                        }
                                    }
                                    if new_collapse_seeds.len() >= pending_seed_room {
                                        break;
                                    }
                                }
                            }
                        } else {
                            // 260k voksel üstü dev dağ tepesi: kademeli heyelan çökmesi için tohum bırak
                            if new_collapse_seeds.len() < pending_seed_room {
                                new_collapse_seeds.push(seed_v);
                            }
                        }
                        local_vis.drain_into(&mut collapse_seen);
                    } else if hit_limit && !cluster.is_empty() {
                        // Limit üstü ama aşağıya (zemine) hiçbir bağlantısı bulunamayan devasa havada kütle
                        // (örn. altı tamamen oyulmuş dağ tepesi): alt/kenar kısımlardan gerçekçi boyutlu
                        // kaya kümeleri koparıp kademeli çökme (progressive collapse) başlat!
                        let mut bottom_origins: Vec<(i32, i32, i32)> = Vec::new();
                        for &(cx, cy, cz, _) in &cluster {
                            if cy <= min_reached_y + 4
                                && !is_solid_mat(reader.get(cx, cy - 1, cz))
                            {
                                let far_enough = bottom_origins.iter().all(|&(ox, oy, oz)| {
                                    (cx - ox).abs().max((cy - oy).abs()).max((cz - oz).abs())
                                        >= COLLAPSE_CHUNK_RADIUS
                                });
                                if far_enough {
                                    bottom_origins.push((cx, cy, cz));
                                    if bottom_origins.len() >= MAX_COLLAPSE_CHUNKS {
                                        break;
                                    }
                                }
                            }
                        }

                        if bottom_origins.is_empty() {
                            bottom_origins.push(seed_v);
                        }

                        for orig in bottom_origins {
                            if detached_set.contains(&orig)
                                || !is_solid_mat(reader.get(orig.0, orig.1, orig.2))
                            {
                                continue;
                            }
                            collapse_q.clear();
                            collapse_vis.clear();
                            collapse_piece.clear();
                            collapse_q.push_back(orig);
                            collapse_vis.insert(orig);

                            while let Some((px, py, pz)) = collapse_q.pop_front() {
                                if collapse_piece.len() >= COLLAPSE_CHUNK_TARGET {
                                    break;
                                }
                                if py <= 0
                                    || (px - orig.0).abs() > COLLAPSE_CHUNK_RADIUS
                                    || (py - orig.1).abs() > COLLAPSE_CHUNK_RADIUS
                                    || (pz - orig.2).abs() > COLLAPSE_CHUNK_RADIUS
                                {
                                    continue;
                                }
                                let pm = reader.get(px, py, pz);
                                if !is_solid_mat(pm) {
                                    continue;
                                }
                                collapse_piece.push((px, py, pz, pm));

                                for &(dx, dy, dz) in &DIRS {
                                    let nb = (px + dx, py + dy, pz + dz);
                                    if nb.1 <= 0
                                        || collapse_vis.contains(&nb)
                                        || detached_set.contains(&nb)
                                        || anchored.contains(&nb)
                                    {
                                        continue;
                                    }
                                    if (nb.0 - orig.0).abs() > COLLAPSE_CHUNK_RADIUS
                                        || (nb.1 - orig.1).abs() > COLLAPSE_CHUNK_RADIUS
                                        || (nb.2 - orig.2).abs() > COLLAPSE_CHUNK_RADIUS
                                    {
                                        continue;
                                    }
                                    if is_solid_mat(reader.get(nb.0, nb.1, nb.2)) {
                                        collapse_vis.insert(nb);
                                        collapse_q.push_back(nb);
                                    }
                                }
                            }

                            if collapse_piece.len() >= 8 {
                                for &(cx, cy, cz, _) in &collapse_piece {
                                    detached_set.insert((cx, cy, cz));
                                    pending_clear.push((cx, cy, cz));
                                }
                                if let Some(dc) = build_detached_cluster(&collapse_piece) {
                                    clusters_out.push(dc);
                                }
                                // Çöken parçanın üst/yan sınırındaki kalan vokselleri sonraki karelerde otomatik devam etmesi için kuyruğa ekle
                                if new_collapse_seeds.len() < pending_seed_room {
                                    for &(cx, cy, cz, _) in &collapse_piece {
                                        for &(dx, dy, dz) in &[(0, 1, 0), (1, 0, 0), (-1, 0, 0), (0, 0, 1), (0, 0, -1)] {
                                            let nb = (cx + dx, cy + dy, cz + dz);
                                            if nb.1 > 0
                                                && !detached_set.contains(&nb)
                                                && !anchored.contains(&nb)
                                                && is_solid_mat(reader.get(nb.0, nb.1, nb.2))
                                            {
                                                new_collapse_seeds.push(nb);
                                                if new_collapse_seeds.len() >= pending_seed_room {
                                                    break;
                                                }
                                            }
                                        }
                                        if new_collapse_seeds.len() >= pending_seed_room {
                                            break;
                                        }
                                    }
                                }
                            }
                        }

                        // Bu karede aynı dev kütleyi başka tohumlardan tekrar 36k tarama; ama `anchored` yapma!
                        local_vis.drain_into(&mut collapse_seen);
                    }
                }
            }
        }

        for (cx, cy, cz) in pending_clear {
            self.ensure_chunk_loaded(cx, cy, cz);
            self.set_voxel_and_padding(cx, cy, cz, material::AIR, false, dirty_keys);
        }
        for nb in new_collapse_seeds {
            if self.pending_collapse_seeds.len() >= 256 {
                break;
            }
            self.pending_collapse_seeds.push_back(nb);
        }

        (detached_out, clusters_out)
    }

    fn mesh_dirty_chunks(
        &mut self,
        dirty_keys: &HashSet<(i32, i32, i32)>,
    ) -> Vec<(ChunkKey, [f32; 3], GreedyChunkMesh)> {
        if dirty_keys.is_empty() {
            return Vec::new();
        }
        let chunk_m = GREEDY_CHUNK_SIZE as f32 * MICRO_VOXEL_M;
        let keys: Vec<(i32, i32, i32)> = dirty_keys.iter().copied().collect();
        for &(cx, cy, cz) in &keys {
            self.repair_seal_bottom_halo((cx, cy, cz));
            self.edited_chunks.insert((cx, cy, cz));
        }
        let jobs: Vec<((i32, i32, i32), [f32; 3], &PaddedChunk)> = keys
            .iter()
            .filter_map(|&(cx, cy, cz)| {
                self.chunks.get(&(cx, cy, cz)).map(|ch| {
                    let c_origin = [
                        cx as f32 * chunk_m,
                        cy as f32 * chunk_m,
                        cz as f32 * chunk_m,
                    ];
                    ((cx, cy, cz), c_origin, ch)
                })
            })
            .collect();
        if jobs.len() >= 2 {
            let workers = std::thread::available_parallelism()
                .map(|n| n.get().clamp(2, 4))
                .unwrap_or(2)
                .min(jobs.len());
            let batch = jobs.len().div_ceil(workers);
            let mut out = Vec::with_capacity(jobs.len());
            std::thread::scope(|s| {
                let mut handles = Vec::with_capacity(workers);
                for slice in jobs.chunks(batch) {
                    handles.push(s.spawn(move || {
                        let mut local = Vec::with_capacity(slice.len());
                        for &((cx, cy, cz), c_origin, ch) in slice {
                            let c_mesh = greedy_mesh_chunk(ch, c_origin[1], MICRO_VOXEL_M);
                            local.push(((0u8, cx, cy, cz), c_origin, c_mesh));
                        }
                        local
                    }));
                }
                for h in handles {
                    if let Ok(local) = h.join() {
                        out.extend(local);
                    }
                }
            });
            out
        } else {
            jobs.into_iter()
                .map(|((cx, cy, cz), c_origin, ch)| {
                    let c_mesh = greedy_mesh_chunk(ch, c_origin[1], MICRO_VOXEL_M);
                    ((0u8, cx, cy, cz), c_origin, c_mesh)
                })
                .collect()
        }
    }

    /// Kare başına bütçeli artımlı kopma & çökme adımı (`<= 1.5 ms` / `4_000` ince ziyaret + 25 cm kaba-hücre doğrulama):
    /// `pending_detach_boxes` (en yeni kesik öncelikli) ve `pending_collapse_seeds` kuyruklarını eritir,
    /// kirli chunk mesh'lerini `WorldWorkerPool`'a asenkron gönderir.
    pub fn step_pending_collapse(&mut self) -> Option<CarveResult> {
        let mut dirty_keys: HashSet<(i32, i32, i32)> = HashSet::new();
        let (detached_voxels, detached_clusters) = if let Some((bmin, bmax)) =
            self.pending_detach_boxes.pop_back()
        {
            self.detach_floating_clusters_budgeted(bmin, bmax, &mut dirty_keys, 4_000, Some(1.5))
        } else {
            let mut seed = None;
            while let Some(s) = self.pending_collapse_seeds.pop_front() {
                let m = self.get_voxel(s.0, s.1, s.2);
                if m != material::AIR && m != material::WATER {
                    seed = Some(s);
                    break;
                }
            }
            let s = seed?;
            self.detach_floating_clusters_budgeted(
                [s.0, s.1, s.2],
                [s.0, s.1, s.2],
                &mut dirty_keys,
                4_000,
                Some(1.5),
            )
        };
        if dirty_keys.is_empty() && detached_voxels.is_empty() && detached_clusters.is_empty() {
            return None;
        }
        self.enqueue_dirty_chunks_async(&dirty_keys);
        Some(CarveResult {
            carved_voxels: 0,
            dominant_material: material::STONE,
            hit_hard_rock: false,
            dirty_chunks: Vec::new(),
            debris_samples: Vec::new(),
            detached_voxels,
            detached_clusters,
        })
    }

    /// Sağ tık Gravity Gun: seçili küre veya kutu içindeki (`<= 5.0 m`) katı vokselleri araziden
    /// tek parça greedy-meshed kütle (`DetachedCluster`) olarak koparır ve çevredeki kopuk parçaları da ayırır.
    pub fn extract_cluster_f64(
        &mut self,
        center: DVec3,
        size_m: f32,
        sphere_mode: bool,
    ) -> (CarveResult, Option<DetachedCluster>) {
        let (res, pending) = self.extract_cluster_impl(center, size_m, sphere_mode, false);
        let grabbed = pending.and_then(|p| {
            let sub_chunks = build_cluster_sub_meshes(&p.voxels, p.origin[1]);
            if sub_chunks.is_empty() {
                None
            } else {
                Some(DetachedCluster {
                    origin: p.origin,
                    size_m: p.size_m,
                    span_m: p.span_m,
                    voxel_count: p.voxel_count,
                    dominant_material: p.dominant_material,
                    sub_chunks,
                    voxels: p.voxels,
                    sample_offsets: p.sample_offsets,
                })
            }
        });
        (res, grabbed)
    }

    /// Ana thread'i bloklamayan asenkron sağ tık koparma: voksel+halo+delta günceller,
    /// alt-mesh ve arazi mesh'lerini arka plan worker'ına devreder.
    pub fn extract_cluster_async_f64(
        &mut self,
        center: DVec3,
        size_m: f32,
        sphere_mode: bool,
    ) -> (CarveResult, Option<PendingClusterExtract>) {
        self.extract_cluster_impl(center, size_m, sphere_mode, true)
    }

    fn extract_cluster_impl(
        &mut self,
        center: DVec3,
        size_m: f32,
        sphere_mode: bool,
        async_mode: bool,
    ) -> (CarveResult, Option<PendingClusterExtract>) {
        let clamped_size = size_m.clamp(MICRO_VOXEL_M, 5.0);
        let half = (clamped_size * 0.5) as f64;
        let vox_d = MICRO_VOXEL_M as f64;
        let inv_vox_d = 1.0 / vox_d;
        let single_vox = clamped_size <= MICRO_VOXEL_M * 1.1;
        let (min_vx, max_vx, min_vy, max_vy, min_vz, max_vz) = if single_vox {
            let cx = (center.x * inv_vox_d).floor() as i32;
            let cy = (center.y * inv_vox_d).floor() as i32;
            let cz = (center.z * inv_vox_d).floor() as i32;
            (cx, cx, cy, cy, cz, cz)
        } else {
            (
                ((center.x - half) * inv_vox_d).floor() as i32,
                ((center.x + half) * inv_vox_d).floor() as i32,
                ((center.y - half) * inv_vox_d).floor() as i32,
                ((center.y + half) * inv_vox_d).floor() as i32,
                ((center.z - half) * inv_vox_d).floor() as i32,
                ((center.z + half) * inv_vox_d).floor() as i32,
            )
        };
        let r2 = half * half;
        let mut dirty_keys: HashSet<(i32, i32, i32)> = HashSet::new();
        let mut extracted: Vec<(i32, i32, i32, u8)> = Vec::new();
        let mut mat_counts = [0usize; 64];

        let cs = GREEDY_CHUNK_SIZE as i32;
        let cx0 = min_vx.div_euclid(cs);
        let cx1 = max_vx.div_euclid(cs);
        let cy0 = min_vy.max(1).div_euclid(cs);
        let cy1 = max_vy.max(1).div_euclid(cs);
        let cz0 = min_vz.div_euclid(cs);
        let cz1 = max_vz.div_euclid(cs);

        let mut border_updates: Vec<(i32, i32, i32)> = Vec::new();
        for cz in cz0..=cz1 {
            for cy in cy0..=cy1 {
                for cx in cx0..=cx1 {
                    let ckey = (cx, cy, cz);
                    let seed = self.seed;
                    self.chunks.entry(ckey).or_insert_with(|| {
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
                    let base_x = cx * cs;
                    let base_y = cy * cs;
                    let base_z = cz * cs;
                    let lx0 = (min_vx - base_x).clamp(0, cs - 1) as usize;
                    let lx1 = (max_vx - base_x).clamp(0, cs - 1) as usize;
                    let ly0 = (min_vy.max(1) - base_y).clamp(0, cs - 1) as usize;
                    let ly1 = (max_vy - base_y).clamp(0, cs - 1) as usize;
                    let lz0 = (min_vz - base_z).clamp(0, cs - 1) as usize;
                    let lz1 = (max_vz - base_z).clamp(0, cs - 1) as usize;
                    if lx0 > lx1 || ly0 > ly1 || lz0 > lz1 {
                        continue;
                    }

                    let mut chunk_modified = false;
                    let mut local_deltas: Vec<(u16, u8)> = Vec::new();
                    if let Some(ch) = self.chunks.get_mut(&ckey) {
                        for lz in lz0..=lz1 {
                            let vz = base_z + lz as i32;
                            let wz = (vz as f64 + 0.5) * vox_d;
                            if !single_vox && (wz - center.z).abs() > half {
                                continue;
                            }
                            for ly in ly0..=ly1 {
                                let vy = base_y + ly as i32;
                                if vy <= 0 {
                                    continue;
                                }
                                let wy = (vy as f64 + 0.5) * vox_d;
                                if !single_vox && (wy - center.y).abs() > half {
                                    continue;
                                }
                                for lx in lx0..=lx1 {
                                    let vx = base_x + lx as i32;
                                    let wx = (vx as f64 + 0.5) * vox_d;
                                    if !single_vox {
                                        if sphere_mode {
                                            let d2 = (wx - center.x).powi(2)
                                                + (wy - center.y).powi(2)
                                                + (wz - center.z).powi(2);
                                            if d2 > r2 {
                                                continue;
                                            }
                                        } else if (wx - center.x).abs() > half {
                                            continue;
                                        }
                                    }
                                    let m = ch.get(lx + 1, ly + 1, lz + 1);
                                    if m == material::AIR || m == material::WATER {
                                        continue;
                                    }
                                    ch.set(lx + 1, ly + 1, lz + 1, material::AIR);
                                    chunk_modified = true;
                                    local_deltas.push((Self::pack_local_idx(lx, ly, lz), material::AIR));
                                    extracted.push((vx, vy, vz, m));
                                    if (m as usize) < mat_counts.len() {
                                        mat_counts[m as usize] += 1;
                                    }
                                    if lx == 0
                                        || lx == GREEDY_CHUNK_SIZE - 1
                                        || ly == 0
                                        || ly == GREEDY_CHUNK_SIZE - 1
                                        || lz == 0
                                        || lz == GREEDY_CHUNK_SIZE - 1
                                    {
                                        border_updates.push((vx, vy, vz));
                                    }
                                }
                            }
                        }
                    }
                    if chunk_modified {
                        dirty_keys.insert(ckey);
                        let arc = self.voxel_deltas.entry(ckey).or_default();
                        let grid = std::sync::Arc::make_mut(arc);
                        for (idx_p, mat_p) in local_deltas {
                            grid.set(idx_p, mat_p);
                        }
                    }
                }
            }
        }
        // Yalnızca chunk sınırına değen dış kabuk voksellerinin komşu halolarını güncelle
        for (vx, vy, vz) in border_updates {
            let cx = vx.div_euclid(cs);
            let cy = vy.div_euclid(cs);
            let cz = vz.div_euclid(cs);
            let lx = vx.rem_euclid(cs) as usize;
            let ly = vy.rem_euclid(cs) as usize;
            let lz = vz.rem_euclid(cs) as usize;
            let ox_range = if lx == 0 { -1..=0 } else if lx == GREEDY_CHUNK_SIZE - 1 { 0..=1 } else { 0..=0 };
            let oy_range = if ly == 0 { -1..=0 } else if ly == GREEDY_CHUNK_SIZE - 1 { 0..=1 } else { 0..=0 };
            let oz_range = if lz == 0 { -1..=0 } else if lz == GREEDY_CHUNK_SIZE - 1 { 0..=1 } else { 0..=0 };
            for oz in oz_range {
                for oy in oy_range.clone() {
                    for ox in ox_range.clone() {
                        if ox == 0 && oy == 0 && oz == 0 {
                            continue;
                        }
                        let nkey = (cx + ox, cy + oy, cz + oz);
                        if let Some(nch) = self.chunks.get_mut(&nkey) {
                            let nx = (lx as i32 - ox * cs) + 1;
                            let ny = (ly as i32 - oy * cs) + 1;
                            let nz = (lz as i32 - oz * cs) + 1;
                            if (0..=(GREEDY_CHUNK_SIZE as i32 + 1)).contains(&nx)
                                && (0..=(GREEDY_CHUNK_SIZE as i32 + 1)).contains(&ny)
                                && (0..=(GREEDY_CHUNK_SIZE as i32 + 1)).contains(&nz)
                            {
                                nch.set(nx as usize, ny as usize, nz as usize, material::AIR);
                                dirty_keys.insert(nkey);
                            }
                        }
                    }
                }
            }
        }

        if extracted.is_empty() {
            return (
                CarveResult {
                    carved_voxels: 0,
                    dominant_material: material::STONE,
                    hit_hard_rock: false,
                    dirty_chunks: Vec::new(),
                    debris_samples: Vec::new(),
                    detached_voxels: Vec::new(),
                    detached_clusters: Vec::new(),
                },
                None,
            );
        }

        let mut bmin = [i32::MAX; 3];
        let mut bmax = [i32::MIN; 3];
        for &(vx, vy, vz, _) in &extracted {
            bmin[0] = bmin[0].min(vx);
            bmin[1] = bmin[1].min(vy);
            bmin[2] = bmin[2].min(vz);
            bmax[0] = bmax[0].max(vx);
            bmax[1] = bmax[1].max(vy);
            bmax[2] = bmax[2].max(vz);
        }
        let mut dom_mat = material::STONE;
        let mut best_c = 0usize;
        for (m, &cnt) in mat_counts.iter().enumerate() {
            if m != material::AIR as usize && cnt > best_c {
                best_c = cnt;
                dom_mat = m as u8;
            }
        }
        let dx = (bmax[0] - bmin[0] + 1) as usize;
        let dy = (bmax[1] - bmin[1] + 1) as usize;
        let dz = (bmax[2] - bmin[2] + 1) as usize;
        let stride = (extracted.len() / 48).max(1);
        let mut sample_offsets = Vec::with_capacity(48);
        let mut local_voxels = Vec::with_capacity(extracted.len());
        for (i, &(vx, vy, vz, mat)) in extracted.iter().enumerate() {
            let lx = (vx - bmin[0]) as u16;
            let ly = (vy - bmin[1]) as u16;
            let lz = (vz - bmin[2]) as u16;
            local_voxels.push(([lx, ly, lz], mat));
            if i % stride == 0 && sample_offsets.len() < 48 {
                sample_offsets.push((
                    [
                        (lx as f32 + 0.5) * MICRO_VOXEL_M,
                        (ly as f32 + 0.5) * MICRO_VOXEL_M,
                        (lz as f32 + 0.5) * MICRO_VOXEL_M,
                    ],
                    mat,
                ));
            }
        }
        let origin = [
            bmin[0] as f32 * MICRO_VOXEL_M,
            bmin[1] as f32 * MICRO_VOXEL_M,
            bmin[2] as f32 * MICRO_VOXEL_M,
        ];
        let size_m_arr = [
            dx as f32 * MICRO_VOXEL_M,
            dy as f32 * MICRO_VOXEL_M,
            dz as f32 * MICRO_VOXEL_M,
        ];
        let pending = if !local_voxels.is_empty() {
            Some(PendingClusterExtract {
                origin,
                size_m: size_m_arr,
                span_m: size_m_arr[0].max(size_m_arr[1]).max(size_m_arr[2]),
                voxel_count: local_voxels.len(),
                dominant_material: dom_mat,
                voxels: local_voxels,
                sample_offsets,
            })
        } else {
            None
        };

        let (detached_voxels, detached_clusters, dirty_chunks) = if async_mode {
            self.pending_detach_boxes
                .push_back(([min_vx, min_vy, min_vz], [max_vx, max_vy, max_vz]));
            self.enqueue_dirty_chunks_async(&dirty_keys);
            (Vec::new(), Vec::new(), Vec::new())
        } else {
            let (dv, dc) = self.detach_floating_clusters(
                [min_vx, min_vy, min_vz],
                [max_vx, max_vy, max_vz],
                &mut dirty_keys,
            );
            let dchunks = self.mesh_dirty_chunks(&dirty_keys);
            (dv, dc, dchunks)
        };

        (
            CarveResult {
                carved_voxels: extracted.len(),
                dominant_material: dom_mat,
                hit_hard_rock: false,
                dirty_chunks,
                debris_samples: Vec::new(),
                detached_voxels,
                detached_clusters,
            },
            pending,
        )
    }

    /// Verilen dünya koordinatının çevresindeki (`±1` voksel) ilk katı malzeme kimliğini döndürür.
    /// Sürtünme ve darbe hesabında temas edilen yüzeyin sertliğini (`material::props`) bulmak için kullanılır.
    pub fn sample_contact_material_f64(&self, x: f64, y: f64, z: f64) -> u8 {
        let inv = 1.0 / MICRO_VOXEL_M as f64;
        let vx = (x * inv).floor() as i32;
        let vy = (y * inv).floor() as i32;
        let vz = (z * inv).floor() as i32;
        for dy in [0, -1, -2, 1] {
            let m = self.get_voxel(vx, vy + dy, vz);
            if m != material::AIR && m != material::WATER {
                return m;
            }
        }
        for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let m = self.get_voxel(vx + dx, vy, vz + dz);
            if m != material::AIR && m != material::WATER {
                return m;
            }
        }
        material::AIR
    }

    /// Düşen bloğun yalnızca kendi taban izi altında (`origin..origin+size`) yapay daire açmadan
    /// dikdörtgen/dönüşlü gerçek temas izine göre (`1..max_depth_vox` voksel) zemin aşındırması yapar.
    pub fn erode_footprint_f64(
        &mut self,
        origin: Vec3,
        size_m: Vec3,
        max_depth_vox: i32,
        can_erode_stone: bool,
    ) -> CarveResult {
        self.erode_footprint_inner(
            origin,
            size_m,
            None,
            max_depth_vox,
            can_erode_stone,
            true,
            36,
            &|_, _, _| true,
        )
    }

    /// Düşen/dönmüş bloğun gerçek 3B voksel doluluğu altında tam şekline uygun (dairesel ve boş-köşesiz!) zemin izi açar.
    #[allow(clippy::too_many_arguments)]
    pub fn erode_rotated_footprint_f64<F: Fn(i32, i32, i32) -> bool>(
        &mut self,
        origin: Vec3,
        size_m: Vec3,
        com_local: Vec3,
        rot_quat: [f32; 4],
        max_depth_vox: i32,
        can_erode_stone: bool,
        is_local_solid: F,
    ) -> CarveResult {
        self.erode_footprint_inner(
            origin,
            size_m,
            Some((com_local, rot_quat)),
            max_depth_vox,
            can_erode_stone,
            false,
            36,
            &is_local_solid,
        )
    }

    /// Sürekli zemin sürtmesi için hızlı ve gerçek-şekilli iz aşındırma (boş OBB köşelerini oymaz).
    #[allow(clippy::too_many_arguments)]
    pub fn erode_rotated_scrape_f64<F: Fn(i32, i32, i32) -> bool>(
        &mut self,
        origin: Vec3,
        size_m: Vec3,
        com_local: Vec3,
        rot_quat: [f32; 4],
        max_depth_vox: i32,
        can_erode_stone: bool,
        is_local_solid: F,
    ) -> CarveResult {
        self.erode_footprint_inner(
            origin,
            size_m,
            Some((com_local, rot_quat)),
            max_depth_vox,
            can_erode_stone,
            false,
            18,
            &is_local_solid,
        )
    }

    /// Sürekli zemin sürtmesi için hızlı iz aşındırma: ağır kopma BFS'sini çalıştırmadan sadece temas izini aşındırır.
    pub fn erode_footprint_scrape_f64(
        &mut self,
        origin: Vec3,
        size_m: Vec3,
        max_depth_vox: i32,
        can_erode_stone: bool,
    ) -> CarveResult {
        self.erode_footprint_inner(
            origin,
            size_m,
            None,
            max_depth_vox,
            can_erode_stone,
            false,
            18,
            &|_, _, _| true,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn erode_footprint_inner<F: Fn(i32, i32, i32) -> bool>(
        &mut self,
        origin: Vec3,
        size_m: Vec3,
        obb: Option<(Vec3, [f32; 4])>,
        max_depth_vox: i32,
        can_erode_stone: bool,
        run_detach: bool,
        max_half_span_vox: i32,
        is_local_solid: &F,
    ) -> CarveResult {
        let depth = max_depth_vox.clamp(1, 10);
        let inv_vox = 1.0 / MICRO_VOXEL_M;
        let (x0_raw, x1_raw, z0_raw, z1_raw, top_y_m, obb_ctx) = if let Some((com, rq)) = obb {
            let rot = glam::Quat::from_array(rq);
            let mut wmin = Vec3::splat(f32::MAX);
            let mut wmax = Vec3::splat(f32::MIN);
            for cx in [0.0f32, size_m.x] {
                for cy in [0.0f32, size_m.y] {
                    for cz in [0.0f32, size_m.z] {
                        let wp = origin + com + rot * (Vec3::new(cx, cy, cz) - com);
                        wmin = wmin.min(wp);
                        wmax = wmax.max(wp);
                    }
                }
            }
            (
                (wmin.x * inv_vox).floor() as i32,
                (wmax.x * inv_vox).floor() as i32,
                (wmin.z * inv_vox).floor() as i32,
                (wmax.z * inv_vox).floor() as i32,
                wmin.y,
                Some((origin, size_m, com, rot.conjugate(), wmin.y, wmax.y)),
            )
        } else {
            (
                (origin.x * inv_vox).floor() as i32,
                ((origin.x + size_m.x) * inv_vox).floor() as i32,
                (origin.z * inv_vox).floor() as i32,
                ((origin.z + size_m.z) * inv_vox).floor() as i32,
                origin.y,
                None,
            )
        };
        let mut x0 = x0_raw;
        let mut x1 = x1_raw;
        let mut z0 = z0_raw;
        let mut z1 = z1_raw;
        if !run_detach {
            let mid_x = (x0 + x1) / 2;
            let mid_z = (z0 + z1) / 2;
            x0 = x0.max(mid_x - max_half_span_vox);
            x1 = x1.min(mid_x + max_half_span_vox);
            z0 = z0.max(mid_z - max_half_span_vox);
            z1 = z1.min(mid_z + max_half_span_vox);
        }
        let top_vy = (top_y_m * inv_vox).floor() as i32;
        let cx = 0.5 * (x0 + x1) as f32;
        let cz = 0.5 * (z0 + z1) as f32;
        let hx = ((x1 - x0) as f32 * 0.5).max(1.0);
        let hz = ((z1 - z0) as f32 * 0.5).max(1.0);

        let mut dirty_keys: HashSet<(i32, i32, i32)> = HashSet::new();
        let mut debris_samples: Vec<([f32; 3], u8)> = Vec::with_capacity(32);
        let mut carved_voxels = 0usize;
        let mut dominant_material = material::DIRT;

        for vz in z0..=z1 {
            for vx in x0..=x1 {
                let h = ((vx as u64).wrapping_mul(73856093) ^ (vz as u64).wrapping_mul(83492791))
                    % 100;
                let n_smooth = 0.5
                    + 0.35 * (vx as f32 * 0.28).sin() * (vz as f32 * 0.26).cos()
                    + 0.15 * ((vx + vz) as f32 * 0.19).cos();
                let col_depth = if let Some((orig, sz, com, inv_rot, wmin_y, wmax_y)) = obb_ctx {
                    // Düşey (vx, vz) sütunu dönmüş OBB [0..sz] hacmini gerçekten kesiyor mu?
                    let wx = (vx as f32 + 0.5) * MICRO_VOXEL_M;
                    let wz = (vz as f32 + 0.5) * MICRO_VOXEL_M;
                    let y0 = wmin_y - 0.05;
                    let y1 = wmax_y + 0.05;
                    let lp0 = com + inv_rot * (Vec3::new(wx, y0, wz) - orig - com);
                    let lp1 = com + inv_rot * (Vec3::new(wx, y1, wz) - orig - com);
                    let ld = lp1 - lp0;
                    let mut tmin = 0.0f32;
                    let mut tmax = 1.0f32;
                    let mut hit = true;
                    for ax in 0..3 {
                        if ld[ax].abs() < 1e-6 {
                            if lp0[ax] < 0.0 || lp0[ax] > sz[ax] {
                                hit = false;
                                break;
                            }
                        } else {
                            let inv_d = 1.0 / ld[ax];
                            let mut a = (0.0 - lp0[ax]) * inv_d;
                            let mut b = (sz[ax] - lp0[ax]) * inv_d;
                            if a > b {
                                std::mem::swap(&mut a, &mut b);
                            }
                            tmin = tmin.max(a);
                            tmax = tmax.min(b);
                            if tmin > tmax {
                                hit = false;
                                break;
                            }
                        }
                    }
                    if !hit {
                        continue;
                    }
                    let obb_hit_y = y0 + tmin * (y1 - y0);
                    if (obb_hit_y - wmin_y).max(0.0) > 0.28 {
                        continue;
                    }
                    // Gerçek şekil kontrolü: OBB boş köşelerini atlayıp temas bandındaki dolu vokseli bul!
                    let y_span = (y1 - y0).max(1e-4);
                    let tmax_contact = tmax.min(((wmin_y + 0.28) - y0) / y_span);
                    let dt_step = (0.5 * MICRO_VOXEL_M) / y_span;
                    let mut t_cur = tmin;
                    let mut hit_min_y = None;
                    while t_cur <= tmax_contact + 1e-5 {
                        let lp = lp0 + ld * t_cur;
                        let lx = (lp.x * inv_vox).floor() as i32;
                        let ly = (lp.y * inv_vox).floor() as i32;
                        let lz = (lp.z * inv_vox).floor() as i32;
                        if is_local_solid(lx, ly, lz) {
                            hit_min_y = Some(y0 + t_cur * y_span);
                            break;
                        }
                        t_cur += dt_step;
                    }
                    let Some(hit_min_y) = hit_min_y else {
                        continue;
                    };
                    let lift_above_min = (hit_min_y - wmin_y).max(0.0);
                    let tilt_f = (1.0 - lift_above_min / 0.28).clamp(0.25, 1.0);
                    ((depth as f32 * tilt_f * (0.88 + n_smooth * 0.22)).round() as i32)
                        .clamp(1, depth)
                } else {
                    let nx = (vx as f32 - cx) / hx;
                    let nz = (vz as f32 - cz) / hz;
                    // Kutu/dikdörtgen ayak izi (dairesel çukur yerine gerçek kare/dikdörtgen izi)
                    let box_norm = nx.abs().max(nz.abs());
                    if box_norm > 0.98 + n_smooth * 0.06 {
                        continue;
                    }
                    let edge_f = (1.0 - (box_norm * 0.35)).clamp(0.55, 1.0);
                    ((depth as f32 * edge_f * (0.85 + n_smooth * 0.25)).round() as i32)
                        .clamp(1, depth)
                };
                if col_depth == 0 {
                    continue;
                }
                // Tabana değen ince üst kabuğu (`top_vy + 1`) da dahil edip aşağı 10 voksele kadar ilk katı yüzeyi bul!
                let mut start_vy = top_vy + 1;
                let min_scan_y = (top_vy - 10).max(1);
                while start_vy > min_scan_y {
                    let m_top = self.get_voxel(vx, start_vy, vz);
                    if m_top != material::AIR && m_top != material::WATER {
                        break;
                    }
                    start_vy -= 1;
                }
                for dy in 0..col_depth {
                    let vy = start_vy - dy;
                    if vy <= 0 {
                        break;
                    }
                    let m = self.get_voxel(vx, vy, vz);
                    if m == material::AIR || m == material::WATER {
                        continue;
                    }
                    if is_hard_rock(m) && !can_erode_stone {
                        break;
                    }
                    let (ckey, _) = Self::voxel_to_chunk_local(vx, vy, vz);
                    let seed = self.seed;
                    self.chunks.entry(ckey).or_insert_with(|| {
                        crate::greedy_mesher::generate_landscape_chunk_ex(
                            ckey.0,
                            ckey.1,
                            ckey.2,
                            MICRO_VOXEL_M,
                            seed,
                            false,
                            true,
                            false,
                        )
                    });
                    if self.set_voxel_and_padding(vx, vy, vz, material::AIR, false, &mut dirty_keys)
                    {
                        dominant_material = m;
                        let wp = [
                            (vx as f32 + 0.5) * MICRO_VOXEL_M,
                            (vy as f32 + 0.5) * MICRO_VOXEL_M,
                            (vz as f32 + 0.5) * MICRO_VOXEL_M,
                        ];
                        if debris_samples.len() < 32 {
                            debris_samples.push((wp, m));
                        } else {
                            let r = (h ^ (vy as u64).wrapping_mul(19349663))
                                % (carved_voxels as u64 + 1);
                            if (r as usize) < 32 {
                                debris_samples[r as usize] = (wp, m);
                            }
                        }
                        carved_voxels += 1;
                    }
                }
            }
        }

        // Yalnızca gerçek darbe/derin aşındırmada kopma BFS'si çalıştır (sürtmede 0 FPS drop)
        let mut detached_voxels = Vec::new();
        let mut detached_clusters = Vec::new();
        if run_detach && carved_voxels > 0 {
            let (dv, dc) = self.detach_floating_clusters(
                [x0 - 2, (top_vy - depth - 3).max(1), z0 - 2],
                [x1 + 2, top_vy + 4, z1 + 2],
                &mut dirty_keys,
            );
            detached_voxels = dv;
            detached_clusters = dc;
        }

        let dirty_chunks = if self.worker_pool.is_some() {
            self.enqueue_dirty_chunks_async(&dirty_keys);
            Vec::new()
        } else {
            self.mesh_dirty_chunks(&dirty_keys)
        };
        CarveResult {
            carved_voxels,
            dominant_material,
            hit_hard_rock: false,
            dirty_chunks,
            debris_samples,
            detached_voxels,
            detached_clusters,
        }
    }

    /// Taşınan veya kayan bir kütle yatayda (`dir_xz`) bir dikey duvar / uçurum yüzeyine sürtündüğünde,
    /// temas edilen yan yüzeyde organik radyal düşüşle `1..=max_depth_vox` voksel derinliğinde
    /// aşındırma yapar. Komşu chunk sınırlarını `set_voxel_and_padding` ile su sızdırmaz tutar;
    /// `vy <= 0` (`Y <= 0.0625 m`) taban kayasını ve `AIR`/`WATER` voksellerini korur.
    pub fn erode_side_face_f64(
        &mut self,
        origin: Vec3,
        size_m: Vec3,
        dir_xz: Vec3,
        max_depth_vox: i32,
        can_erode_stone: bool,
    ) -> CarveResult {
        let empty = CarveResult {
            carved_voxels: 0,
            dominant_material: material::DIRT,
            hit_hard_rock: false,
            dirty_chunks: Vec::new(),
            debris_samples: Vec::new(),
            detached_voxels: Vec::new(),
            detached_clusters: Vec::new(),
        };
        if max_depth_vox <= 0 {
            return empty;
        }
        let dx_f = dir_xz.x as f64;
        let dz_f = dir_xz.z as f64;
        let horiz_len = (dx_f * dx_f + dz_f * dz_f).sqrt();
        if horiz_len < 1e-6 {
            return empty;
        }
        let nx = dx_f / horiz_len;
        let nz = dz_f / horiz_len;
        let tx = -nz;
        let tz = nx;

        let depth = max_depth_vox.clamp(1, 8);
        let vox_d = MICRO_VOXEL_M as f64;
        let inv_vox_d = 1.0 / vox_d;

        let hx = (size_m.x as f64 * 0.5).max(vox_d * 0.5);
        let hy = (size_m.y as f64 * 0.5).max(vox_d * 0.5);
        let hz = (size_m.z as f64 * 0.5).max(vox_d * 0.5);
        let cx = origin.x as f64 + size_m.x as f64 * 0.5;
        let cy = origin.y as f64 + size_m.y as f64 * 0.5;
        let cz = origin.z as f64 + size_m.z as f64 * 0.5;

        let r_normal = hx * nx.abs() + hz * nz.abs();
        let half_tangent = (hx * tx.abs() + hz * tz.abs()).max(vox_d * 0.5);

        let face_x = cx + nx * r_normal;
        let face_y = cy;
        let face_z = cz + nz * r_normal;

        let step_u = vox_d * 0.75;
        let u_steps = (half_tangent / step_u).ceil() as i32;
        let v_steps = (hy / vox_d).ceil() as i32;

        let mut dirty_keys: HashSet<(i32, i32, i32)> = HashSet::new();
        let mut debris_samples: Vec<([f32; 3], u8)> = Vec::with_capacity(32);
        let mut mat_counts = [0usize; 64];
        let mut carved_voxels = 0usize;
        let mut hit_hard_rock = false;

        for iv in -v_steps..=v_steps {
            let v = iv as f64 * vox_d;
            if v.abs() > hy + vox_d * 0.25 {
                continue;
            }
            let by = face_y + v;
            let bvy = (by * inv_vox_d).floor() as i32;
            // Y <= 0.0625 m taban kayasını koru
            if bvy <= 0 {
                continue;
            }
            let nv = (v / hy).clamp(-1.5, 1.5);

            for iu in -u_steps..=u_steps {
                let u = iu as f64 * step_u;
                if u.abs() > half_tangent + step_u * 0.25 {
                    continue;
                }
                let nu = (u / half_tangent).clamp(-1.5, 1.5);
                let r_norm = (nu * nu + nv * nv).sqrt();

                let bx = face_x + tx * u;
                let bz = face_z + tz * u;
                let bvx = (bx * inv_vox_d).floor() as i32;
                let bvz = (bz * inv_vox_d).floor() as i32;

                let h = ((bvx as u64).wrapping_mul(73856093)
                    ^ (bvy as u64).wrapping_mul(19349663)
                    ^ (bvz as u64).wrapping_mul(83492791))
                    % 100;
                // Düşük frekanslı yumuşak dalga (greedy mesher dostu organik kanal)
                let n_smooth = 0.5
                    + 0.35 * (bvy as f64 * 0.28).sin() * ((bvx + bvz) as f64 * 0.24).cos()
                    + 0.15 * ((bvx - bvz) as f64 * 0.19).cos();
                let rim_cut = 0.82 + n_smooth * 0.20;
                if r_norm > rim_cut {
                    continue;
                }
                let radial_f = (1.0 - (r_norm / rim_cut)).powf(0.70);
                let col_depth = ((depth as f64 * radial_f * (0.80 + n_smooth * 0.35)).round() as i32)
                    .clamp(0, depth);
                if col_depth == 0 {
                    continue;
                }

                // Bloğun temas yüzeyi duvarın hemen önünde durabileceği için 0..=2 voksel ileride ilk katı duvarı bul
                let mut start_step: Option<i32> = None;
                for p in 0..=2 {
                    let px = bx + nx * (p as f64 * vox_d);
                    let pz = bz + nz * (p as f64 * vox_d);
                    let vx = (px * inv_vox_d).floor() as i32;
                    let vz = (pz * inv_vox_d).floor() as i32;
                    let m = self.get_voxel(vx, bvy, vz);
                    if m != material::AIR && m != material::WATER {
                        start_step = Some(p);
                        break;
                    }
                }
                let Some(s0) = start_step else {
                    continue;
                };

                for d_step in 0..col_depth {
                    let dist = (s0 + d_step) as f64 * vox_d;
                    let px = bx + nx * dist;
                    let pz = bz + nz * dist;
                    let vx = (px * inv_vox_d).floor() as i32;
                    let vz = (pz * inv_vox_d).floor() as i32;
                    let m = self.get_voxel(vx, bvy, vz);
                    if m == material::AIR || m == material::WATER {
                        continue;
                    }
                    if is_hard_rock(m) && !can_erode_stone {
                        hit_hard_rock = true;
                        break;
                    }
                    let (ckey, _) = Self::voxel_to_chunk_local(vx, bvy, vz);
                    let seed = self.seed;
                    self.chunks.entry(ckey).or_insert_with(|| {
                        crate::greedy_mesher::generate_landscape_chunk_ex(
                            ckey.0,
                            ckey.1,
                            ckey.2,
                            MICRO_VOXEL_M,
                            seed,
                            false,
                            true,
                            false,
                        )
                    });
                    if self.set_voxel_and_padding(vx, bvy, vz, material::AIR, false, &mut dirty_keys)
                    {
                        if (m as usize) < mat_counts.len() {
                            mat_counts[m as usize] += 1;
                        }
                        let wp = [
                            (vx as f32 + 0.5) * MICRO_VOXEL_M,
                            (bvy as f32 + 0.5) * MICRO_VOXEL_M,
                            (vz as f32 + 0.5) * MICRO_VOXEL_M,
                        ];
                        if debris_samples.len() < 32 {
                            debris_samples.push((wp, m));
                        } else {
                            let r = (h
                                ^ (vx as u64).wrapping_mul(73856093)
                                ^ (vz as u64).wrapping_mul(83492791))
                                % (carved_voxels as u64 + 1);
                            if (r as usize) < 32 {
                                debris_samples[r as usize] = (wp, m);
                            }
                        }
                        carved_voxels += 1;
                    }
                }
            }
        }

        let mut dominant_material = material::DIRT;
        let mut best_cnt = 0usize;
        for (m, &cnt) in mat_counts.iter().enumerate() {
            if m != material::AIR as usize && cnt > best_cnt {
                best_cnt = cnt;
                dominant_material = m as u8;
            }
        }

        let chunk_m = GREEDY_CHUNK_SIZE as f32 * MICRO_VOXEL_M;
        let mut dirty_chunks = Vec::with_capacity(dirty_keys.len());
        for (cx, cy, cz) in dirty_keys {
            self.repair_seal_bottom_halo((cx, cy, cz));
            self.edited_chunks.insert((cx, cy, cz));
            if let Some(ch) = self.chunks.get(&(cx, cy, cz)) {
                let c_origin = [
                    cx as f32 * chunk_m,
                    cy as f32 * chunk_m,
                    cz as f32 * chunk_m,
                ];
                let c_mesh = greedy_mesh_chunk(ch, c_origin[1], MICRO_VOXEL_M);
                dirty_chunks.push(((0u8, cx, cy, cz), c_origin, c_mesh));
            }
        }

        CarveResult {
            carved_voxels,
            dominant_material,
            hit_hard_rock,
            dirty_chunks,
            debris_samples,
            detached_voxels: Vec::new(),
            detached_clusters: Vec::new(),
        }
    }

    /// Yere düşen katı voksel kütlesinin sağlam kalan voksellerini gerçek arazi ızgarasına geri yerleştirir;
    /// alt/kenardan kopan küçük parçaları doğru malzeme renginde enkaz olarak döndürür.
    pub fn stamp_cluster_f64(
        &mut self,
        origin: Vec3,
        voxels: &[([u16; 3], u8)],
        chip_ratio: f32,
    ) -> (Vec<(ChunkKey, [f32; 3], GreedyChunkMesh)>, Vec<([f32; 3], u8)>) {
        let base_vx = (origin.x / MICRO_VOXEL_M).round() as i32;
        let base_vy = (origin.y / MICRO_VOXEL_M).round() as i32;
        let base_vz = (origin.z / MICRO_VOXEL_M).round() as i32;
        let chunk_m = GREEDY_CHUNK_SIZE as f32 * MICRO_VOXEL_M;
        let mut dirty_keys: HashSet<(i32, i32, i32)> = HashSet::new();
        let mut chipped: Vec<([f32; 3], u8)> = Vec::with_capacity(48);
        let chip_thresh = (chip_ratio.clamp(0.0, 0.5) * 100.0) as u64;

        for &([lx, ly, lz], mat) in voxels {
            let vx = base_vx + lx as i32;
            let vy = base_vy + ly as i32;
            let vz = base_vz + lz as i32;
            if vy <= 0 {
                continue;
            }
            let h = ((vx as u64).wrapping_mul(73856093)
                ^ (vy as u64).wrapping_mul(19349663)
                ^ (vz as u64).wrapping_mul(83492791))
                % 100;
            // Alt tabaka (ly <= 1) çarpma anında hafifçe aşınıp enkaz verir
            if ly <= 1 && h < chip_thresh {
                if chipped.len() < 48 {
                    chipped.push((
                        [
                            (vx as f32 + 0.5) * MICRO_VOXEL_M,
                            (vy as f32 + 0.5) * MICRO_VOXEL_M,
                            (vz as f32 + 0.5) * MICRO_VOXEL_M,
                        ],
                        mat,
                    ));
                }
                continue;
            }
            let cur = self.get_voxel(vx, vy, vz);
            if cur == material::AIR || cur == material::WATER {
                let (ckey, _) = Self::voxel_to_chunk_local(vx, vy, vz);
                let seed = self.seed;
                self.chunks.entry(ckey).or_insert_with(|| {
                    crate::greedy_mesher::generate_landscape_chunk_ex(
                        ckey.0,
                        ckey.1,
                        ckey.2,
                        MICRO_VOXEL_M,
                        seed,
                        false,
                        true,
                        false,
                    )
                });
                self.set_voxel_and_padding(vx, vy, vz, mat, false, &mut dirty_keys);
            }
        }

        let mut dirty_chunks = Vec::with_capacity(dirty_keys.len());
        for (cx, cy, cz) in dirty_keys {
            self.repair_seal_bottom_halo((cx, cy, cz));
            self.edited_chunks.insert((cx, cy, cz));
            if let Some(ch) = self.chunks.get(&(cx, cy, cz)) {
                let c_origin = [
                    cx as f32 * chunk_m,
                    cy as f32 * chunk_m,
                    cz as f32 * chunk_m,
                ];
                let c_mesh = greedy_mesh_chunk(ch, c_origin[1], MICRO_VOXEL_M);
                dirty_chunks.push(((0u8, cx, cy, cz), c_origin, c_mesh));
            }
        }
        (dirty_chunks, chipped)
    }

    /// Taneli malzemeler (toprak, kum, kar, çakıl) yüksek hızda çarptığında düz dilimlere bölünmek yerine
    /// çarpma noktasından momentum yönüne doğru akışkan kum/moloz fiziğiyle (eğimden aşağı kayarak)
    /// zemine doğal bir tümsek olarak yığılır.
    pub fn deposit_granular_pile_f64(
        &mut self,
        impact_center: Vec3,
        vel_xz: Vec3,
        voxels: &[([u16; 3], u8)],
    ) -> Vec<((u8, i32, i32, i32), [f32; 3], GreedyChunkMesh)> {
        if voxels.is_empty() {
            return Vec::new();
        }
        let inv_vox = 1.0 / MICRO_VOXEL_M;
        let base_vx = (impact_center.x * inv_vox).floor() as i32;
        let base_vy = (impact_center.y * inv_vox).floor() as i32;
        let base_vz = (impact_center.z * inv_vox).floor() as i32;

        let spd_xz = (vel_xz.x * vel_xz.x + vel_xz.z * vel_xz.z).sqrt();
        let (dx_dir, dz_dir) = if spd_xz > 0.4 {
            (vel_xz.x / spd_xz, vel_xz.z / spd_xz)
        } else {
            (0.0, 0.0)
        };
        let momentum_reach = (spd_xz * 0.45).clamp(0.0, 9.0);
        let spread_r = ((voxels.len() as f32).cbrt() * 0.85).clamp(3.0, 14.0);

        // Çok büyük bloklarda akıcı kare süresi için en fazla 1800 tane yığ (geri kalanı havada parçacık olur)
        let max_grains = 1800usize;
        let stride = (voxels.len() / max_grains).max(1);
        let mut dirty_keys: HashSet<(i32, i32, i32)> = HashSet::new();

        for (idx, &([lx, ly, lz], mat)) in voxels.iter().step_by(stride).take(max_grains).enumerate()
        {
            let h = ((idx as u64).wrapping_mul(2654435761)
                ^ (lx as u64).wrapping_mul(73856093)
                ^ (ly as u64).wrapping_mul(19349663)
                ^ (lz as u64).wrapping_mul(83492791))
                .wrapping_mul(0x9E37_79B9_7F4A_7C15);
            let a = ((h & 0xFFFF) as f32 / 65535.0) * std::f32::consts::TAU;
            let r = (((h >> 16) & 0xFFFF) as f32 / 65535.0).sqrt() * spread_r;
            let fwd_push = (((h >> 32) & 0xFFFF) as f32 / 65535.0) * momentum_reach;

            let mut gx = base_vx + (a.cos() * r + dx_dir * fwd_push).round() as i32;
            let mut gz = base_vz + (a.sin() * r + dz_dir * fwd_push).round() as i32;

            // Bu sütunda ilk katı yüzeyin hemen üstünü bul
            let mut gy = base_vy + 6;
            let min_y = (base_vy - 14).max(1);
            while gy > min_y {
                let below = self.get_voxel(gx, gy - 1, gz);
                if below != material::AIR && below != material::WATER {
                    break;
                }
                gy -= 1;
            }
            if gy <= min_y {
                continue;
            }
            let mut up_guard = 0;
            while up_guard < 10 {
                let cur = self.get_voxel(gx, gy, gz);
                if cur == material::AIR || cur == material::WATER {
                    break;
                }
                gy += 1;
                up_guard += 1;
            }
            if up_guard >= 10 {
                continue;
            }

            // Falling-sand hücresel eğim akışı: komşu sütun en az 2 voksel alçaksa aşağı kay (doğal şev açısı!)
            for _ in 0..6 {
                let mut best_step: Option<(i32, i32, i32)> = None;
                let mut best_y = gy - 1;
                for (ox, oz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                    let nx = gx + ox;
                    let nz = gz + oz;
                    let mut ny = gy;
                    while ny > min_y {
                        let m = self.get_voxel(nx, ny - 1, nz);
                        if m != material::AIR && m != material::WATER {
                            break;
                        }
                        ny -= 1;
                    }
                    if ny < best_y
                        && matches!(self.get_voxel(nx, ny, nz), material::AIR | material::WATER)
                    {
                        best_y = ny;
                        best_step = Some((nx, ny, nz));
                    }
                }
                if let Some((nx, ny, nz)) = best_step {
                    gx = nx;
                    gy = ny;
                    gz = nz;
                } else {
                    break;
                }
            }

            let (ckey, _) = Self::voxel_to_chunk_local(gx, gy, gz);
            let seed = self.seed;
            self.chunks.entry(ckey).or_insert_with(|| {
                crate::greedy_mesher::generate_landscape_chunk_ex(
                    ckey.0,
                    ckey.1,
                    ckey.2,
                    MICRO_VOXEL_M,
                    seed,
                    false,
                    true,
                    false,
                )
            });
            self.set_voxel_and_padding(gx, gy, gz, mat, false, &mut dirty_keys);
        }

        let chunk_m = GREEDY_CHUNK_SIZE as f32 * MICRO_VOXEL_M;
        let mut dirty_chunks = Vec::with_capacity(dirty_keys.len());
        for (cx, cy, cz) in dirty_keys {
            self.repair_seal_bottom_halo((cx, cy, cz));
            self.edited_chunks.insert((cx, cy, cz));
            if let Some(ch) = self.chunks.get(&(cx, cy, cz)) {
                let c_origin = [
                    cx as f32 * chunk_m,
                    cy as f32 * chunk_m,
                    cz as f32 * chunk_m,
                ];
                let c_mesh = greedy_mesh_chunk(ch, c_origin[1], MICRO_VOXEL_M);
                dirty_chunks.push(((0u8, cx, cy, cz), c_origin, c_mesh));
            }
        }
        dirty_chunks
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_empty_test_world(
        cx_range: std::ops::RangeInclusive<i32>,
        cy_range: std::ops::RangeInclusive<i32>,
        cz_range: std::ops::RangeInclusive<i32>,
    ) -> EditableMicroWorld {
        let mut map = HashMap::new();
        for cz in cz_range {
            for cy in cy_range.clone() {
                for cx in cx_range.clone() {
                    map.insert((cx, cy, cz), PaddedChunk::new_empty());
                }
            }
        }
        EditableMicroWorld::new_from_chunks(99, map)
    }

    fn fill_box(
        world: &mut EditableMicroWorld,
        x0: i32,
        x1: i32,
        y0: i32,
        y1: i32,
        z0: i32,
        z1: i32,
        mat: u8,
    ) {
        let mut dirty = HashSet::new();
        for vz in z0..=z1 {
            for vy in y0..=y1 {
                for vx in x0..=x1 {
                    world.set_voxel_and_padding(vx, vy, vz, mat, false, &mut dirty);
                }
            }
        }
    }

    #[test]
    fn test_floating_stone_block_detaches_when_side_bridge_severed() {
        let mut world = make_empty_test_world(0..=1, 0..=1, 0..=1);
        // Zemine (y=0) bağlı duvar
        fill_box(&mut world, 2, 3, 0, 20, 10, 20, material::STONE);
        // Altı ve diğer tüm yanları oyulmuş 10x10x10 (1000 voksel) taş blok
        fill_box(&mut world, 10, 19, 10, 19, 10, 19, material::STONE);
        // Bloğu duvara yalnızca üst-yan köprüden bağla (blok temas noktasının altında katı taş var!)
        fill_box(&mut world, 4, 9, 18, 18, 15, 15, material::STONE);

        // Son yan köprü vokselini (9, 18, 15) kes
        let cut = DVec3::new(
            9.5 * MICRO_VOXEL_M as f64,
            18.5 * MICRO_VOXEL_M as f64,
            15.5 * MICRO_VOXEL_M as f64,
        );
        let res = world.carve_box_f64(cut, MICRO_VOXEL_M, true);
        assert_eq!(res.carved_voxels, 1);
        assert_eq!(
            res.detached_clusters.len(),
            1,
            "Altı ve yanları boş taş blok yan köprü kesilince tek parça kopmalı"
        );
        assert_eq!(res.detached_clusters[0].voxel_count, 1000);
        assert!(!res.detached_clusters[0].sub_chunks.is_empty());
        assert_eq!(
            world.get_voxel(15, 15, 15),
            material::AIR,
            "Kopan taş bloğun vokselleri dünyadan silinmeli"
        );
        assert_eq!(
            world.get_voxel(2, 15, 15),
            material::STONE,
            "Zemine bağlı duvar yerinde kalmalı"
        );
    }

    #[test]
    fn test_large_floating_stone_block_over_old_limit_detaches() {
        let mut world = make_empty_test_world(0..=1, 0..=1, 0..=1);
        // Eski 8192 sınırını aşan 24x24x24 = 13_824 voksellik taş kütle
        fill_box(&mut world, 4, 27, 8, 31, 4, 27, material::STONE);
        // Tek 1x1 destek sütunu (y=0..=7)
        fill_box(&mut world, 16, 16, 0, 7, 16, 16, material::STONE);

        // Destek sütununun ortasını (16, 4, 16) kes
        let cut = DVec3::new(
            16.5 * MICRO_VOXEL_M as f64,
            4.5 * MICRO_VOXEL_M as f64,
            16.5 * MICRO_VOXEL_M as f64,
        );
        let res = world.carve_box_f64(cut, MICRO_VOXEL_M, true);
        assert_eq!(res.carved_voxels, 1);
        let detached_total: usize = res.detached_clusters.iter().map(|c| c.voxel_count).sum();
        assert_eq!(
            detached_total,
            24 * 24 * 24 + 3,
            "13_824 voksellik kütle + üst sütun parçası tamamen kopmalı"
        );
        assert_eq!(world.get_voxel(16, 20, 16), material::AIR);
        assert_eq!(world.get_voxel(16, 1, 16), material::STONE);
    }

    #[test]
    fn test_over_limit_floating_mountain_triggers_progressive_collapse() {
        let mut world = make_empty_test_world(0..=2, 0..=2, 0..=2);
        // 36_000 sınırını aşan devasa 40x30x40 = 48_000 voksellik havada asılı dağ tepesi
        fill_box(&mut world, 4, 43, 12, 41, 4, 43, material::STONE);
        // Son ince destek sütunu (y=0..=11)
        fill_box(&mut world, 24, 24, 0, 11, 24, 24, material::STONE);

        // Destek sütununu (24, 6, 24) keserek dağ tepesini tamamen havada bırak
        let cut = DVec3::new(
            24.5 * MICRO_VOXEL_M as f64,
            6.5 * MICRO_VOXEL_M as f64,
            24.5 * MICRO_VOXEL_M as f64,
        );
        let res = world.carve_box_f64(cut, MICRO_VOXEL_M, true);
        assert_eq!(res.carved_voxels, 1);
        assert!(
            !res.detached_clusters.is_empty(),
            "Limit üstü havada kalan dağ tepesi göz ardı edilmemeli, kademeli çökme başlamalı"
        );
        let total_collapsed: usize = res.detached_clusters.iter().map(|c| c.voxel_count).sum();
        assert!(
            total_collapsed >= 2_000,
            "Kademeli çökme gerçekçi kaya kümeleri koparmalı: got {}",
            total_collapsed
        );
        for cl in &res.detached_clusters {
            assert!(
                cl.voxel_count <= 8_000,
                "Çökme parçası tek bir dev rigid body olmamalı: got {}",
                cl.voxel_count
            );
            assert!(!cl.sub_chunks.is_empty());
        }
        // Çöken parçanın vokselleri dünyadan gerçekten silinmiş olmalı
        let first = &res.detached_clusters[0];
        let [lx, ly, lz] = first.voxels[0].0;
        let wx = (first.origin[0] / MICRO_VOXEL_M).round() as i32 + lx as i32;
        let wy = (first.origin[1] / MICRO_VOXEL_M).round() as i32 + ly as i32;
        let wz = (first.origin[2] / MICRO_VOXEL_M).round() as i32 + lz as i32;
        assert_eq!(
            world.get_voxel(wx, wy, wz),
            material::AIR,
            "Çöken kaya parçasının vokselleri dünyadan silinmiş olmalı"
        );
    }

    #[test]
    fn test_grounded_mountain_does_not_falsely_collapse() {
        let mut world = make_empty_test_world(0..=2, 0..=2, 0..=2);
        // Zemine (y=0) doğrudan oturan 40x30x40 dağ kütlesi
        fill_box(&mut world, 4, 43, 0, 29, 4, 43, material::STONE);

        // Yan yüzeyden küçük bir oyuk aç
        let cut = DVec3::new(
            4.5 * MICRO_VOXEL_M as f64,
            15.5 * MICRO_VOXEL_M as f64,
            24.5 * MICRO_VOXEL_M as f64,
        );
        let res = world.carve_sphere_f64(cut, 2.0 * MICRO_VOXEL_M, true);
        assert!(res.carved_voxels > 0);
        assert!(
            res.detached_clusters.is_empty(),
            "Zemine oturan sağlam dağ yanlışlıkla çökmemeli"
        );
        assert_eq!(world.get_voxel(24, 15, 24), material::STONE);
    }

    #[test]
    fn test_async_budgeted_collapse_drops_large_floating_built_wall_and_wood() {
        // Görseldeki senaryo: inşa edilmiş büyük taş/ahşap duvarın altı tamamen oyulduğunda
        // `step_pending_collapse` (asenkron bütçeli yol) havada asılı bırakmamalı, tamamını çökertmeli!
        let mut world = make_empty_test_world(0..=2, 0..=2, 0..=2);
        // 32x24x12 = 9_216 voksellik (eski 2_000 bütçesini aşan!) inşa edilmiş ahşap/taş duvar
        fill_box(&mut world, 8, 39, 12, 35, 10, 21, material::WOOD);
        // Tek destek sütunu (y=0..=11)
        fill_box(&mut world, 20, 23, 0, 11, 14, 17, material::STONE);

        // Destek sütununu asenkron oyun yolundaki gibi (`carve_box_f64_async`) kes
        let cut = DVec3::new(
            22.0 * MICRO_VOXEL_M as f64,
            8.0 * MICRO_VOXEL_M as f64,
            16.0 * MICRO_VOXEL_M as f64,
        );
        let res = world.carve_box_async_f64(cut, 8.0 * MICRO_VOXEL_M, true);
        assert!(res.carved_voxels > 0);

        let mut total_detached = 0usize;
        for _ in 0..32 {
            if let Some(step) = world.step_pending_collapse() {
                total_detached += step.detached_voxels.len();
                total_detached += step
                    .detached_clusters
                    .iter()
                    .map(|c| c.voxel_count)
                    .sum::<usize>();
            } else {
                break;
            }
        }
        assert!(
            total_detached >= 32 * 24 * 12,
            "Asenkron bütçeli çökme tüm havada kalan ahşap duvarı düşürmeli: detached={total_detached}"
        );
        assert_eq!(
            world.get_voxel(24, 24, 15),
            material::AIR,
            "Havada kalan duvarın içi tamamen boşalmış olmalı"
        );
        assert_eq!(
            world.get_voxel(21, 1, 15),
            material::STONE,
            "Zemine bağlı alt sütun yerinde kalmalı"
        );
    }

    #[test]
    fn test_floating_arch_with_overhanging_corners_below_cut_top_collapses() {
        // Görseldeki kemer kesimi senaryosu: duvarın ortasından kubbeli bir oyuk açıldığında
        // duvarın yan köşeleri kesik tavanından 2+ m aşağıda sarkar; kaba BFS bu sarkmayı
        // yanlışlıkla zemin ankrajı sanmamalı ve tüm havada kalan duvarı çökertmelidir!
        let mut world = make_empty_test_world(0..=2, 0..=2, 0..=2);
        // 48x28x10 duvar (y=8..=35), alt uçları y=8'de havada, ortada tek kalın sütun (y=0..=15)
        fill_box(&mut world, 4, 51, 8, 35, 10, 19, material::STONE);
        fill_box(&mut world, 20, 35, 0, 7, 10, 19, material::STONE);

        // Sütunu kemer şeklinde (y=6..=18) küreyle kes: kesik tavanı y=18, sarkan köşeler y=8!
        let cut = DVec3::new(
            28.0 * MICRO_VOXEL_M as f64,
            10.0 * MICRO_VOXEL_M as f64,
            15.0 * MICRO_VOXEL_M as f64,
        );
        let res = world.carve_sphere_async_f64(cut, 10.0 * MICRO_VOXEL_M, true);
        assert!(res.carved_voxels > 0);

        let mut total_detached = 0usize;
        for _ in 0..64 {
            if let Some(step) = world.step_pending_collapse() {
                total_detached += step.detached_voxels.len();
                total_detached += step
                    .detached_clusters
                    .iter()
                    .map(|c| c.voxel_count)
                    .sum::<usize>();
            } else {
                break;
            }
        }
        assert!(
            total_detached >= 8_000,
            "Sarkan köşeli havada kemer duvar tamamen çökmeli: detached={total_detached}"
        );
        assert_eq!(
            world.get_voxel(10, 20, 15),
            material::AIR,
            "Sarkan sol kanat havada kalmamalı"
        );
        assert_eq!(
            world.get_voxel(45, 20, 15),
            material::AIR,
            "Sarkan sağ kanat havada kalmamalı"
        );
    }
}
