//! 12.5 cm micro-voxel dünya sorgu ve çarpışma katmanı.

use std::collections::{HashMap, HashSet};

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

/// `EditableMicroWorld::carve_sphere` çıktısı: oyulan voksel sayısı, baskın malzeme ve yeniden örülen chunk'lar.
pub struct CarveResult {
    pub carved_voxels: usize,
    pub dominant_material: u8,
    pub hit_hard_rock: bool,
    pub dirty_chunks: Vec<(ChunkKey, [f32; 3], GreedyChunkMesh)>,
}

/// Bir LOD 0 chunk'ı içindeki değişen voksellerin sıkı delta temsili:
/// `(chunk_key, [(local_idx_15bit, material_id)])`.
/// `local_idx = lx | (ly << 5) | (lz << 10)` (`0..32` aralığında).
pub type ChunkVoxelDelta = ((i32, i32, i32), Vec<(u16, u8)>);

pub struct EditableMicroWorld {
    seed: u64,
    chunks: HashMap<(i32, i32, i32), PaddedChunk>,
    edited_chunks: HashSet<(i32, i32, i32)>,
    voxel_deltas: HashMap<(i32, i32, i32), HashMap<u16, u8>>,
}

impl EditableMicroWorld {
    pub fn new(seed: u64) -> Self {
        Self {
            seed,
            chunks: HashMap::with_capacity(512),
            edited_chunks: HashSet::new(),
            voxel_deltas: HashMap::new(),
        }
    }

    pub fn new_from_chunks(seed: u64, chunks: HashMap<(i32, i32, i32), PaddedChunk>) -> Self {
        Self {
            seed,
            chunks,
            edited_chunks: HashSet::new(),
            voxel_deltas: HashMap::new(),
        }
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
        self.voxel_deltas
            .entry(ckey)
            .or_default()
            .insert(Self::pack_local_idx(lx, ly, lz), mat);
    }

    /// Tüm kazılan/düzenlenen arazi voksellerini deterministik sıralı delta listesi olarak dışa aktarır.
    pub fn export_deltas(&self) -> Vec<ChunkVoxelDelta> {
        let mut out: Vec<ChunkVoxelDelta> = self
            .voxel_deltas
            .iter()
            .filter(|(_, map)| !map.is_empty())
            .map(|(&ckey, map)| {
                let mut entries: Vec<(u16, u8)> = map.iter().map(|(&k, &v)| (k, v)).collect();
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
        for (ckey, entries) in deltas {
            if entries.is_empty() {
                continue;
            }
            let entry_map = self.voxel_deltas.entry(ckey).or_default();
            for &(idx, mat) in &entries {
                entry_map.insert(idx, mat);
            }
            if self.chunks.contains_key(&ckey) {
                self.apply_delta_entries_to_loaded(ckey, &entries, &mut dirty_keys);
            }
        }
        let chunk_m = GREEDY_CHUNK_SIZE as f32 * MICRO_VOXEL_M;
        let mut dirty_chunks = Vec::with_capacity(dirty_keys.len());
        for (cx, cy, cz) in dirty_keys {
            self.edited_chunks.insert((cx, cy, cz));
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

    /// Prosedürel / fiziksel üst örtü kontrolü: oyuncunun başının üstünde gerçek katı kaya/tavan
    /// vokseli varsa (doğal mağara, kazılmış tünel veya çıkıntı) `true` döner.
    pub fn has_overhead_cover(&self, eye: Vec3, max_check_m: f32) -> bool {
        let mut h = 0.45f32;
        while h <= max_check_m {
            if self.is_solid_at(Vec3::new(eye.x, eye.y + h, eye.z)) {
                return true;
            }
            h += 0.50;
        }
        false
    }

    /// Akıştan gelen taze bir LOD 0 chunk'ı ekler. Eğer bu chunk için kayıtlı voksel deltası varsa
    /// deltayı anında uygular ve çağıranın yeniden mesh örmesi için `true` döndürür.
    pub fn insert_streamed_lod0(&mut self, key: (i32, i32, i32), chunk: PaddedChunk) -> bool {
        if self.edited_chunks.contains(&key) {
            return false;
        }
        self.chunks.insert(key, chunk);
        if let Some(entries) = self
            .voxel_deltas
            .get(&key)
            .map(|m| m.iter().map(|(&k, &v)| (k, v)).collect::<Vec<_>>())
        {
            if !entries.is_empty() {
                let mut dirty = HashSet::new();
                self.apply_delta_entries_to_loaded(key, &entries, &mut dirty);
                self.edited_chunks.insert(key);
                return true;
            }
        }
        false
    }

    pub fn evict_lod0(&mut self, key: (i32, i32, i32)) {
        if self.edited_chunks.contains(&key) {
            return;
        }
        self.chunks.remove(&key);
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

    /// Verilen dünya noktasında `radius_m` yarıçaplı gerçek bir küre oyuk açar ve etkilenen LOD 0 chunk'larını
    /// dikişsiz şekilde (komşu dolgu kabukları dahil) yeniden greedy-mesh eder.
    pub fn carve_sphere(&mut self, center: Vec3, radius_m: f32, can_carve_stone: bool) -> CarveResult {
        self.carve_sphere_f64(center.as_dvec3(), radius_m, can_carve_stone)
    }

    /// Yüksek gezegen koordinatlarında (`X = ±2.5M m`) `12.5 cm` hassasiyet kaybı olmadan (`f64`) küre oyuk açar.
    pub fn carve_sphere_f64(
        &mut self,
        center: DVec3,
        radius_m: f32,
        can_carve_stone: bool,
    ) -> CarveResult {
        let r = radius_m.clamp(0.20, 2.50) as f64;
        let vox_d = MICRO_VOXEL_M as f64;
        let inv_vox_d = 1.0 / vox_d;
        let r_vox = (r * inv_vox_d).ceil() as i32;
        let cvx = (center.x * inv_vox_d).floor() as i32;
        let cvy = (center.y * inv_vox_d).floor() as i32;
        let cvz = (center.z * inv_vox_d).floor() as i32;
        let r2 = r * r;
        let cs = GREEDY_CHUNK_SIZE as i32;
        let chunk_m = GREEDY_CHUNK_SIZE as f32 * MICRO_VOXEL_M;

        let mut dirty_keys: HashSet<(i32, i32, i32)> = HashSet::new();
        let mut mat_counts = [0usize; 64];
        let mut carved_voxels = 0usize;
        let mut hit_hard_rock = false;

        let is_hard_rock = |m: u8| {
            matches!(
                m,
                material::STONE
                    | material::MOSS_STONE
                    | material::WET_GRAVEL
                    | material::BASALT
                    | material::VOLCANIC_SAND
                    | material::CRYSTAL
            )
        };

        for dz in -r_vox..=r_vox {
            for dy in -r_vox..=r_vox {
                for dx in -r_vox..=r_vox {
                    let vx = cvx + dx;
                    let vy = cvy + dy;
                    let vz = cvz + dz;
                    let wx = (vx as f64 + 0.5) * vox_d;
                    let wy = (vy as f64 + 0.5) * vox_d;
                    let wz = (vz as f64 + 0.5) * vox_d;
                    let dist2 = (wx - center.x).powi(2)
                        + (wy - center.y).powi(2)
                        + (wz - center.z).powi(2);
                    if dist2 > r2 {
                        continue;
                    }
                    let (ckey, (lx, ly, lz)) = Self::voxel_to_chunk_local(vx, vy, vz);
                    let seed = self.seed;
                    let ch = self.chunks.entry(ckey).or_insert_with(|| {
                        crate::greedy_mesher::generate_landscape_chunk(
                            ckey.0,
                            ckey.1,
                            ckey.2,
                            MICRO_VOXEL_M,
                            seed,
                            false,
                        )
                    });
                    let m = ch.get(lx + 1, ly + 1, lz + 1);
                    if m == material::AIR || m == material::WATER {
                        continue;
                    }
                    if is_hard_rock(m) && !can_carve_stone {
                        hit_hard_rock = true;
                        continue;
                    }
                    ch.set(lx + 1, ly + 1, lz + 1, material::AIR);
                    self.record_delta(ckey, lx, ly, lz, material::AIR);
                    dirty_keys.insert(ckey);
                    carved_voxels += 1;
                    if (m as usize) < mat_counts.len() {
                        mat_counts[m as usize] += 1;
                    }

                    // Komşu chunk'ların 1-voksellik dolgu kabuğunu güncelle (dikişsiz sınırlar!)
                    let (cx, cy, cz) = ckey;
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
                                let nch = self.chunks.entry(nkey).or_insert_with(|| {
                                    crate::greedy_mesher::generate_landscape_chunk(
                                        nkey.0,
                                        nkey.1,
                                        nkey.2,
                                        MICRO_VOXEL_M,
                                        seed,
                                        false,
                                    )
                                });
                                let nlx = (lx as i32 + 1 - ncx * cs) as usize;
                                let nly = (ly as i32 + 1 - ncy * cs) as usize;
                                let nlz = (lz as i32 + 1 - ncz * cs) as usize;
                                if nlx <= GREEDY_CHUNK_SIZE + 1
                                    && nly <= GREEDY_CHUNK_SIZE + 1
                                    && nlz <= GREEDY_CHUNK_SIZE + 1
                                {
                                    nch.set(nlx, nly, nlz, material::AIR);
                                    dirty_keys.insert(nkey);
                                }
                            }
                        }
                    }
                }
            }
        }

        let mut dominant_material = material::GRASS;
        let mut best_cnt = 0usize;
        for (m, &cnt) in mat_counts.iter().enumerate() {
            if m != material::AIR as usize && cnt > best_cnt {
                best_cnt = cnt;
                dominant_material = m as u8;
            }
        }

        let mut dirty_chunks = Vec::with_capacity(dirty_keys.len());
        for (cx, cy, cz) in dirty_keys {
            self.edited_chunks.insert((cx, cy, cz));
            if let Some(ch) = self.chunks.get(&(cx, cy, cz)) {
                let origin = [cx as f32 * chunk_m, cy as f32 * chunk_m, cz as f32 * chunk_m];
                let mesh = greedy_mesh_chunk(ch, origin[1], MICRO_VOXEL_M);
                dirty_chunks.push(((0u8, cx, cy, cz), origin, mesh));
            }
        }

        CarveResult {
            carved_voxels,
            dominant_material,
            hit_hard_rock,
            dirty_chunks,
        }
    }

    /// Ağaç gövdesini yatay testere/balta kesiği gibi (ince dikey `2*half_y` şerit, yatay `half_xz` derinlik)
    /// yalnızca odun/yaprak voksellerinden oyar.
    pub fn carve_horizontal_cut(
        &mut self,
        center: Vec3,
        half_xz: f32,
        half_y: f32,
    ) -> CarveResult {
        let inv_vox = 1.0 / MICRO_VOXEL_M;
        let min_vx = ((center.x - half_xz) * inv_vox).floor() as i32;
        let max_vx = ((center.x + half_xz) * inv_vox).ceil() as i32;
        let min_vy = ((center.y - half_y) * inv_vox).floor() as i32;
        let max_vy = ((center.y + half_y) * inv_vox).ceil() as i32;
        let min_vz = ((center.z - half_xz) * inv_vox).floor() as i32;
        let max_vz = ((center.z + half_xz) * inv_vox).ceil() as i32;
        let r2 = half_xz * half_xz;

        let mut dirty_keys: std::collections::HashSet<(i32, i32, i32)> =
            std::collections::HashSet::new();
        let mut mat_counts = [0usize; 64];
        let mut carved_voxels = 0usize;

        for vz in min_vz..=max_vz {
            let dz = (vz as f32 + 0.5) * MICRO_VOXEL_M - center.z;
            for vx in min_vx..=max_vx {
                let dx = (vx as f32 + 0.5) * MICRO_VOXEL_M - center.x;
                if dx * dx + dz * dz > r2 {
                    continue;
                }
                for vy in min_vy..=max_vy {
                    let dy = ((vy as f32 + 0.5) * MICRO_VOXEL_M - center.y).abs();
                    if dy > half_y {
                        continue;
                    }
                    let m = self.get_voxel(vx, vy, vz);
                    let is_tree_mat = matches!(
                        m,
                        material::WOOD
                            | material::BIRCH_WOOD
                            | material::LEAVES
                            | material::BIRCH_LEAVES
                            | material::AUTUMN_LEAVES
                            | material::CHERRY_LEAVES
                    );
                    if !is_tree_mat {
                        continue;
                    }
                    if self.set_voxel_and_padding(vx, vy, vz, material::AIR, false, &mut dirty_keys)
                    {
                        if (m as usize) < mat_counts.len() {
                            mat_counts[m as usize] += 1;
                        }
                        carved_voxels += 1;
                    }
                }
            }
        }

        let mut dominant_material = material::WOOD;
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
            self.edited_chunks.insert((cx, cy, cz));
            if let Some(ch) = self.chunks.get(&(cx, cy, cz)) {
                let origin = [cx as f32 * chunk_m, cy as f32 * chunk_m, cz as f32 * chunk_m];
                let mesh = greedy_mesh_chunk(ch, origin[1], MICRO_VOXEL_M);
                dirty_chunks.push(((0u8, cx, cy, cz), origin, mesh));
            }
        }

        CarveResult {
            carved_voxels,
            dominant_material,
            hit_hard_rock: false,
            dirty_chunks,
        }
    }

    /// Vokselleştirilmiş bir ağacın (`tree_voxels`) tabandan fiziksel olarak kopup kopmadığını
    /// 3B 26-komşulu BFS bağlantılılık testiyle kesin olarak belirler.
    /// Yatay, eğik veya dip oyma dahil hiçbir kesikte havada ağaç kalmaz; komşu ağaçlar sonucu bozmaz.
    /// Kopma varsa `(Some((kopma_y_m, kaldirilacak_vokseller)), 0)`, yoksa `(None, kalan_en_ince_kesit)` döner.
    pub fn check_tree_severed(
        &self,
        tree_voxels: &[(i32, i32, i32)],
        base_y_m: f32,
        hit_y_m: f32,
    ) -> (Option<(f32, Vec<(i32, i32, i32)>)>, usize) {
        use std::collections::{HashSet, VecDeque};

        let mut wood_set: HashSet<(i32, i32, i32)> = HashSet::with_capacity(tree_voxels.len() / 3);
        let mut min_vy = i32::MAX;
        let mut max_vy = i32::MIN;
        for &(vx, vy, vz) in tree_voxels {
            let (ckey, (lx, ly, lz)) = Self::voxel_to_chunk_local(vx, vy, vz);
            let m = self
                .chunks
                .get(&ckey)
                .map_or(material::AIR, |ch| ch.get(lx + 1, ly + 1, lz + 1));
            if matches!(m, material::WOOD | material::BIRCH_WOOD) {
                wood_set.insert((vx, vy, vz));
                if vy < min_vy {
                    min_vy = vy;
                }
                if vy > max_vy {
                    max_vy = vy;
                }
            }
        }

        if wood_set.is_empty() {
            return (Some((base_y_m, tree_voxels.to_vec())), 0);
        }

        let base_vy = (base_y_m / MICRO_VOXEL_M).floor() as i32;
        let hit_vy = (hit_y_m / MICRO_VOXEL_M).floor() as i32;
        // Kütük çıpası: zemine en yakın gerçek odun tabanından (eğimli arazide base_vy + 2..8 olabilir)
        // başla; böylece ağacın kesik altında kalan gerçek kütüğü ASLA silinmez, yerde kalır!
        let mut reached: HashSet<(i32, i32, i32)> = HashSet::with_capacity(wood_set.len());
        let mut queue: VecDeque<(i32, i32, i32)> = VecDeque::new();
        if min_vy <= base_vy + 8 {
            let anchor_max_vy = (min_vy + 2).min(hit_vy.saturating_sub(1).max(min_vy));
            for &coord in &wood_set {
                if coord.1 <= anchor_max_vy {
                    reached.insert(coord);
                    queue.push_back(coord);
                }
            }
        }

        while let Some((x, y, z)) = queue.pop_front() {
            for dz in -1..=1 {
                for dy in -1..=1 {
                    for dx in -1..=1 {
                        if dx == 0 && dy == 0 && dz == 0 {
                            continue;
                        }
                        let nb = (x + dx, y + dy, z + dz);
                        if wood_set.contains(&nb) && reached.insert(nb) {
                            queue.push_back(nb);
                        }
                    }
                }
            }
        }

        let reached_max_vy = reached.iter().map(|&(_, y, _)| y).max().unwrap_or(base_vy);
        let unreached_upper = wood_set
            .iter()
            .filter(|&&(x, y, z)| y >= base_vy + 4 && !reached.contains(&(x, y, z)))
            .count();

        let is_severed = reached.is_empty()
            || (max_vy >= base_vy + 8 && reached_max_vy < max_vy - 4)
            || unreached_upper >= 12;

        if is_severed {
            let cut_y_m = if reached.is_empty() {
                base_y_m
            } else {
                (reached_max_vy as f32 + 1.0) * MICRO_VOXEL_M
            };
            // Tabanda bağlı kalan gerçek kütük (`reached`) korunur; havada kalan tüm gövde + yapraklar temizlenir!
            let floating: Vec<(i32, i32, i32)> = tree_voxels
                .iter()
                .copied()
                .filter(|c| !reached.contains(c))
                .collect();
            return (Some((cut_y_m, floating)), 0);
        }

        let hit_vy = (hit_y_m / MICRO_VOXEL_M).floor() as i32;
        let mut best_slice = usize::MAX;
        for vy in (hit_vy - 6)..=(hit_vy + 6) {
            let cnt = wood_set.iter().filter(|&&(_, y, _)| y == vy).count();
            if cnt < best_slice {
                best_slice = cnt;
            }
        }
        (None, if best_slice == usize::MAX { 0 } else { best_slice })
    }

    /// Kesik noktası etrafındaki `±1.0 m` dikey bantta her yatay dilimi tek tek tarar.
    /// Herhangi bir yatay dilimde kalan odun voksel sayısı `0` ise ağaç fiziksel olarak kopmuştur!
    /// `(en_dusuk_odun_sayisi, kopma_yuksekligi_m)` döndürür.
    pub fn find_severed_slice_y(
        &self,
        base_x: f32,
        base_z: f32,
        hit_y: f32,
        radius_m: f32,
    ) -> (usize, f32) {
        let inv_vox = 1.0 / MICRO_VOXEL_M;
        let min_vx = ((base_x - radius_m) * inv_vox).floor() as i32;
        let max_vx = ((base_x + radius_m) * inv_vox).ceil() as i32;
        let min_vz = ((base_z - radius_m) * inv_vox).floor() as i32;
        let max_vz = ((base_z + radius_m) * inv_vox).ceil() as i32;
        let vy_center = (hit_y * inv_vox).floor() as i32;

        let mut best_count = usize::MAX;
        let mut best_y = hit_y;
        for vy in (vy_center - 8)..=(vy_center + 8) {
            let mut count = 0usize;
            for vz in min_vz..=max_vz {
                for vx in min_vx..=max_vx {
                    let m = self.get_voxel(vx, vy, vz);
                    if matches!(m, material::WOOD | material::BIRCH_WOOD) {
                        count += 1;
                    }
                }
            }
            if count < best_count {
                best_count = count;
                best_y = (vy as f32 + 0.5) * MICRO_VOXEL_M;
                if best_count == 0 {
                    break;
                }
            }
        }
        (best_count, best_y)
    }

    /// Belirli kesik yüksekliğinde (`cut_y`) ağaç gövdesi kesitinde kalan odun voksel sayısını ölçer.
    /// `0` döndürdüğünde gövde yatay kesikle tamamen koparılmış demektir!
    pub fn count_wood_in_slice(&self, base_x: f32, base_z: f32, cut_y: f32, radius_m: f32) -> usize {
        let inv_vox = 1.0 / MICRO_VOXEL_M;
        let min_vx = ((base_x - radius_m) * inv_vox).floor() as i32;
        let max_vx = ((base_x + radius_m) * inv_vox).ceil() as i32;
        let min_vz = ((base_z - radius_m) * inv_vox).floor() as i32;
        let max_vz = ((base_z + radius_m) * inv_vox).ceil() as i32;
        let vy_mid = (cut_y * inv_vox).floor() as i32;
        let mut count = 0usize;
        for vz in min_vz..=max_vz {
            for vx in min_vx..=max_vx {
                let m = self.get_voxel(vx, vy_mid, vz);
                if matches!(m, material::WOOD | material::BIRCH_WOOD) {
                    count += 1;
                }
            }
        }
        count
    }

    fn set_voxel_and_padding(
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
            self.chunks
                .entry((cx, cy, cz))
                .or_insert_with(PaddedChunk::new_empty);
        }
        let Some(ch) = self.chunks.get_mut(&(cx, cy, cz)) else {
            return false;
        };
        let old = ch.get(lx + 1, ly + 1, lz + 1);
        if old == mat {
            return false;
        }
        ch.set(lx + 1, ly + 1, lz + 1, mat);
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
        true
    }

    /// Örneklenmiş (instanced) bir ağacı ilk vuruşta GPU mesh'i üreten **birebir aynı pişirilmiş
    /// `12.5 cm` kanonik voksel ızgarasından** (`get_canonical_tree_voxels`) `f64` hassasiyetle
    /// dünyaya basar (büyük gezegen koordinatlarında 0 kayma, 0 şekil değişimi, < 2 ms!),
    /// varsa ilk ısırığı (`initial_bite`) tek geçişte oyar ve etkilenen chunk'ları YALNIZCA 1 kez örer.
    pub fn stamp_tree_voxels(
        &mut self,
        base_pos: DVec3,
        yaw: f32,
        scale: f32,
        kind_idx: usize,
        initial_bite: Option<(DVec3, f32)>,
    ) -> (
        Vec<(i32, i32, i32)>,
        usize,
        Vec<(ChunkKey, [f32; 3], GreedyChunkMesh)>,
    ) {
        let canon = crate::procedural_trees::get_canonical_tree_voxels(kind_idx);
        let cy = (yaw as f64).cos();
        let sy = (yaw as f64).sin();
        let scale_d = (scale as f64).max(0.05);
        let inv_scale = 1.0 / scale_d;
        let vox_d = MICRO_VOXEL_M as f64;
        let inv_vox_d = 1.0 / vox_d;

        let mut dirty_keys: HashSet<(i32, i32, i32)> = HashSet::new();
        let mut stamped: Vec<(i32, i32, i32)> = Vec::with_capacity(canon.solid.len());
        let mut visited: HashSet<(i32, i32, i32)> = HashSet::with_capacity(canon.solid.len() * 2);

        // Yalnızca yüklü chunk'taki mevcut vokseli okur (yüklü değilse AIR -> sıfır arazi gürültü maliyeti!)
        let peek_loaded =
            |chunks: &HashMap<(i32, i32, i32), PaddedChunk>, vx: i32, vy: i32, vz: i32| -> u8 {
                let (ckey, (lx, ly, lz)) = Self::voxel_to_chunk_local(vx, vy, vz);
                chunks
                    .get(&ckey)
                    .map_or(material::AIR, |ch| ch.get(lx + 1, ly + 1, lz + 1))
            };

        let hx = 0.5 * vox_d * scale_d * (cy.abs() + sy.abs());
        let hy = 0.5 * vox_d * scale_d;
        let hz = hx;

        // 1. Pişirilmiş kanonik ağacın her dolu vokseli için sıkı f64 dünya zarfında ters-dönüşümle birebir bas!
        for &(gx, gy, gz, _) in &canon.solid {
            let lcx = (gx as f64 + 0.5) * vox_d;
            let lcy = (gy as f64 + 0.5) * vox_d;
            let lcz = (gz as f64 + 0.5) * vox_d;
            let wx = base_pos.x + (lcx * cy - lcz * sy) * scale_d;
            let wy = base_pos.y + lcy * scale_d;
            let wz = base_pos.z + (lcx * sy + lcz * cy) * scale_d;

            let vx0 = ((wx - hx) * inv_vox_d).floor() as i32;
            let vx1 = ((wx + hx) * inv_vox_d).floor() as i32;
            let vy0 = ((wy - hy) * inv_vox_d).floor() as i32;
            let vy1 = ((wy + hy) * inv_vox_d).floor() as i32;
            let vz0 = ((wz - hz) * inv_vox_d).floor() as i32;
            let vz1 = ((wz + hz) * inv_vox_d).floor() as i32;

            for vz in vz0..=vz1 {
                let pz = (vz as f64 + 0.5) * vox_d;
                let dz = (pz - base_pos.z) * inv_scale;
                for vy in vy0..=vy1 {
                    let py = (vy as f64 + 0.5) * vox_d;
                    let dy = (py - base_pos.y) * inv_scale;
                    let igy = (dy * inv_vox_d).floor() as i32;
                    for vx in vx0..=vx1 {
                        if !visited.insert((vx, vy, vz)) {
                            continue;
                        }
                        let px = (vx as f64 + 0.5) * vox_d;
                        let dx = (px - base_pos.x) * inv_scale;
                        let lx = dx * cy + dz * sy;
                        let lz = -dx * sy + dz * cy;
                        let igx = (lx * inv_vox_d).floor() as i32;
                        let igz = (lz * inv_vox_d).floor() as i32;
                        let mat = canon.get(igx, igy, igz);
                        if mat != material::AIR
                            && peek_loaded(&self.chunks, vx, vy, vz) == material::AIR
                            && self.set_voxel_and_padding(
                                vx,
                                vy,
                                vz,
                                mat,
                                true,
                                &mut dirty_keys,
                            )
                        {
                            stamped.push((vx, vy, vz));
                        }
                    }
                }
            }
        }

        // 2. İlk vuruş ısırığını mesh örmeden önce aynı geçişte `f64` hassasiyetle oy (çift remesh yok!)
        let mut initial_carved = 0usize;
        if let Some((bite_c, bite_r)) = initial_bite {
            let br = bite_r as f64;
            let r2 = br * br;
            let min_vx = ((bite_c.x - br) * inv_vox_d).floor() as i32;
            let max_vx = ((bite_c.x + br) * inv_vox_d).ceil() as i32;
            let min_vy = ((bite_c.y - br) * inv_vox_d).floor() as i32;
            let max_vy = ((bite_c.y + br) * inv_vox_d).ceil() as i32;
            let min_vz = ((bite_c.z - br) * inv_vox_d).floor() as i32;
            let max_vz = ((bite_c.z + br) * inv_vox_d).ceil() as i32;
            for vz in min_vz..=max_vz {
                let dz = (vz as f64 + 0.5) * vox_d - bite_c.z;
                for vy in min_vy..=max_vy {
                    let dy = (vy as f64 + 0.5) * vox_d - bite_c.y;
                    for vx in min_vx..=max_vx {
                        let dx = (vx as f64 + 0.5) * vox_d - bite_c.x;
                        if dx * dx + dy * dy + dz * dz <= r2 {
                            let cur = peek_loaded(&self.chunks, vx, vy, vz);
                            if matches!(
                                cur,
                                material::WOOD
                                    | material::BIRCH_WOOD
                                    | material::LEAVES
                                    | material::BIRCH_LEAVES
                                    | material::AUTUMN_LEAVES
                                    | material::CHERRY_LEAVES
                            ) && self.set_voxel_and_padding(
                                vx,
                                vy,
                                vz,
                                material::AIR,
                                false,
                                &mut dirty_keys,
                            ) {
                                initial_carved += 1;
                            }
                        }
                    }
                }
            }
        }

        let chunk_m = GREEDY_CHUNK_SIZE as f32 * MICRO_VOXEL_M;
        let mut dirty_chunks = Vec::with_capacity(dirty_keys.len());
        for (cx, cy, cz) in dirty_keys {
            self.edited_chunks.insert((cx, cy, cz));
            if let Some(ch) = self.chunks.get(&(cx, cy, cz)) {
                let origin = [cx as f32 * chunk_m, cy as f32 * chunk_m, cz as f32 * chunk_m];
                let mesh = greedy_mesh_chunk(ch, origin[1], MICRO_VOXEL_M);
                dirty_chunks.push(((0u8, cx, cy, cz), origin, mesh));
            }
        }
        (stamped, initial_carved, dirty_chunks)
    }

    /// Gövdesi koparılan voksel ağacın yalnızca `min_y_m` kesik seviyesinin üstündeki voksellerini
    /// temizler; böylece kestiğin gerçek ağaç kütüğü/dibi yerde kalır!
    pub fn clear_voxels_above(
        &mut self,
        coords: &[(i32, i32, i32)],
        min_y_m: f32,
    ) -> (usize, Vec<(ChunkKey, [f32; 3], GreedyChunkMesh)>) {
        let min_vy = (min_y_m / MICRO_VOXEL_M).floor() as i32;
        let mut dirty_keys: std::collections::HashSet<(i32, i32, i32)> =
            std::collections::HashSet::new();
        let mut cleared = 0usize;
        for &(vx, vy, vz) in coords {
            if vy >= min_vy
                && self.set_voxel_and_padding(vx, vy, vz, material::AIR, false, &mut dirty_keys)
            {
                cleared += 1;
            }
        }
        let chunk_m = GREEDY_CHUNK_SIZE as f32 * MICRO_VOXEL_M;
        let mut dirty_chunks = Vec::with_capacity(dirty_keys.len());
        for (cx, cy, cz) in dirty_keys {
            self.edited_chunks.insert((cx, cy, cz));
            if let Some(ch) = self.chunks.get(&(cx, cy, cz)) {
                let origin = [cx as f32 * chunk_m, cy as f32 * chunk_m, cz as f32 * chunk_m];
                let mesh = greedy_mesh_chunk(ch, origin[1], MICRO_VOXEL_M);
                dirty_chunks.push(((0u8, cx, cy, cz), origin, mesh));
            }
        }
        (cleared, dirty_chunks)
    }

    /// Gövdesi tamamen koparılan voksel ağacın havada kalan tüm voksellerini sıfırlar ve chunk'ları yeniler.
    pub fn clear_voxels(
        &mut self,
        coords: &[(i32, i32, i32)],
    ) -> (usize, Vec<(ChunkKey, [f32; 3], GreedyChunkMesh)>) {
        let mut dirty_keys: std::collections::HashSet<(i32, i32, i32)> =
            std::collections::HashSet::new();
        let mut cleared = 0usize;
        for &(vx, vy, vz) in coords {
            if self.set_voxel_and_padding(vx, vy, vz, material::AIR, false, &mut dirty_keys) {
                cleared += 1;
            }
        }
        let chunk_m = GREEDY_CHUNK_SIZE as f32 * MICRO_VOXEL_M;
        let mut dirty_chunks = Vec::with_capacity(dirty_keys.len());
        for (cx, cy, cz) in dirty_keys {
            self.edited_chunks.insert((cx, cy, cz));
            if let Some(ch) = self.chunks.get(&(cx, cy, cz)) {
                let origin = [cx as f32 * chunk_m, cy as f32 * chunk_m, cz as f32 * chunk_m];
                let mesh = greedy_mesh_chunk(ch, origin[1], MICRO_VOXEL_M);
                dirty_chunks.push(((0u8, cx, cy, cz), origin, mesh));
            }
        }
        (cleared, dirty_chunks)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_world_chunk_insert_and_evict() {
        use crate::greedy_mesher::generate_landscape_chunk;
        let mut map = HashMap::new();
        let ch = generate_landscape_chunk(0, 1, 0, MICRO_VOXEL_M, 421337, true);
        map.insert((0, 1, 0), ch);
        let mut world = EditableMicroWorld::new_from_chunks(421337, map);
        let _ = world.get_voxel(16, 48, 16);
        world.evict_lod0((0, 1, 0));
    }

    #[test]
    fn test_carve_sphere_removes_voxels_and_remeshes_dirty_chunks() {
        let mut ch = PaddedChunk::new_empty();
        for z in 1..=GREEDY_CHUNK_SIZE {
            for y in 1..=16 {
                for x in 1..=GREEDY_CHUNK_SIZE {
                    ch.set(x, y, z, if y == 16 { material::GRASS } else { material::DIRT });
                }
            }
        }
        let mut map = HashMap::new();
        map.insert((0, 0, 0), ch);
        let mut world = EditableMicroWorld::new_from_chunks(12345, map);
        let center = Vec3::new(2.0, 1.9, 2.0);
        assert!(world.is_solid_at(center));
        let res = world.carve_sphere(center, 0.55, false);
        assert!(res.carved_voxels > 40, "kure oyugu vokselleri temizlemeli: {}", res.carved_voxels);
        assert!(!world.is_solid_at(center), "oyulan merkez artik bosluk olmali");
        assert_eq!(res.dirty_chunks.len(), 1);
    }

    #[test]
    fn test_stamp_tree_voxels_carve_and_clear() {
        let mut world = EditableMicroWorld::new_from_chunks(42, HashMap::new());
        let surf = crate::sample_landscape_height_m(4.0, 4.0, 42);
        let base = Vec3::new(4.0, surf + 0.5, 4.0);
        let (coords, _, dirty) = world.stamp_tree_voxels(base.as_dvec3(), 0.3, 1.0, 0, None);
        assert!(coords.len() > 200, "agac vokselleri basilmali: {}", coords.len());
        assert!(!dirty.is_empty());
        // Gövde ortasını yatay testere kesiğiyle oy
        let cut = base + Vec3::new(0.0, 1.5, 0.0);
        let before_wood = world.count_wood_in_slice(base.x, base.z, cut.y, 1.5);
        assert!(before_wood > 0, "kesik yuksekliginde odun olmali");
        let res = world.carve_horizontal_cut(cut, 0.95, 0.16);
        assert!(res.carved_voxels > 5, "yatay kesik odun voksellerini oymali");
        let after_wood = world.count_wood_in_slice(base.x, base.z, cut.y, 1.5);
        assert_eq!(after_wood, 0, "tam yatay kesik govdeyi koparmali");
        // Kalan ağaç voksellerini temizle
        let (cleared, _) = world.clear_voxels(&coords);
        assert!(cleared > 100);
    }

    #[test]
    fn test_check_tree_severed_detects_diagonal_and_horizontal_cuts() {
        let mut world = EditableMicroWorld::new_from_chunks(42, HashMap::new());
        let base = Vec3::new(4.0, 2.0, 4.0);
        let (coords, _, _) = world.stamp_tree_voxels(base.as_dvec3(), 0.2, 1.0, 0, None);
        assert!(coords.len() > 200);
        // Kesik yokken ağaç bağlı olmalı
        let (sev0, rem0) = world.check_tree_severed(&coords, base.y, base.y + 1.4);
        assert!(sev0.is_none(), "kesilmemis agac kopuk sayilmamali");
        assert!(rem0 > 0);
        // Eğik yarık aç (farklı X noktalarında farklı Y yüksekliklerinde, tüm Z derinliği boyunca oy)
        for step in -4..=4 {
            let off_x = step as f32 * 0.18;
            let off_y = 1.35 + step as f32 * 0.08;
            for dz in [-0.36f32, 0.0, 0.36] {
                let _ = world.carve_sphere(
                    Vec3::new(base.x + off_x, base.y + off_y, base.z + dz),
                    0.35,
                    true,
                );
            }
        }
        let (sev1, rem1) = world.check_tree_severed(&coords, base.y, base.y + 1.35);
        assert_eq!(rem1, 0, "egik kesik govdeyi tamamen koparmali");
        let (cut_y, floating) = sev1.expect("BFS egik kesikte kopmayi kesin yakalamali");
        assert!(cut_y >= base.y && cut_y < base.y + 3.0);
        assert!(floating.len() > 100, "havadaki ust agac vokselleri listelenmeli");
        let (cleared, _) = world.clear_voxels(&floating);
        assert!(cleared > 100);
    }

    #[test]
    fn test_infinite_streamer_enqueues_and_drains() {
        let mut streamer = InfiniteChunkStreamer::new(421337, std::iter::empty());
        let pos = Vec3::new(120.0, 14.0, -80.0);
        let t0 = streamer.update(pos, Vec3::NEG_Z, None, 8);
        assert!(t0.pending_count > 0, "Streamer yeni isleri kuyruklamali");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(8);
        let mut produced = false;
        while std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(25));
            let t1 = streamer.update(pos, Vec3::NEG_Z, None, 16);
            if !t1.added.is_empty() {
                produced = true;
                break;
            }
        }
        assert!(produced, "Arka plan iscileri chunk uretmeli");
    }

    #[test]
    fn test_is_water_at_respects_high_mountain_lakes() {
        use crate::greedy_mesher::LANDSCAPE_WATER_Y_M;
        use crate::terrain_noise::{hash2_seed, sample_planet_climate};
        let seed = 421_337u64;
        let cell = 440.0f32;
        let mut target = None;
        'search: for iz in -35..=35 {
            for ix in -35..=35 {
                let wx = ix as f32 * 12_000.0;
                let wz = iz as f32 * 12_000.0;
                let (_, _, moist, _) = sample_planet_climate(wx, wz, 100.0, seed);
                if moist <= 0.25 {
                    continue;
                }
                let gx0 = (wx / cell).floor() as i32;
                let gz0 = (wz / cell).floor() as i32;
                for dz in -1..=1 {
                    for dx in -1..=1 {
                        let gx = gx0 + dx;
                        let gz = gz0 + dz;
                        let cx = (gx as f32 + 0.28 + hash2_seed(gx, gz, seed ^ 0x4C41_0001) * 0.44) * cell;
                        let cz = (gz as f32 + 0.28 + hash2_seed(gx, gz, seed ^ 0x4C41_0002) * 0.44) * cell;
                        let (h, _, wy) = sample_landscape_full_m(cx, cz, seed);
                        if wy > LANDSCAPE_WATER_Y_M + 2.0 && h < wy - 1.0 {
                            target = Some((cx, cz, h, wy));
                            break 'search;
                        }
                    }
                }
            }
        }
        let (lx, lz, lh, lwy) = target.expect("Yuksek dag golu bulunmali");
        let world = EditableMicroWorld::new(seed);
        assert!(
            world.is_water_at(Vec3::new(lx, (lh + lwy) * 0.5, lz)),
            "Yuksek gol icinde is_water_at true olmali"
        );
        assert!(
            !world.is_water_at(Vec3::new(lx, lwy + 1.0, lz)),
            "Yuksek gol ustunde is_water_at false olmali"
        );

        // terrain_gen chunk uretiminde gercek WATER vokselleri olustugunu ve flora_gen'in su altinda cimen/cicek uretmedigini dogrula
        let mid_y = (lh + lwy) * 0.5;
        let [vx, vy, vz] = EditableMicroWorld::world_to_voxel(Vec3::new(lx, mid_y, lz));
        let ((cx, cy, cz), (llx, lly, llz)) = EditableMicroWorld::voxel_to_chunk_local(vx, vy, vz);
        let chunk = crate::greedy_mesher::generate_landscape_chunk(
            cx,
            cy,
            cz,
            MICRO_VOXEL_M,
            seed,
            false,
        );
        assert_eq!(
            chunk.get(llx + 1, lly + 1, llz + 1),
            material::WATER,
            "terrain_gen yuksek gol icinde WATER vokseli uretmeli"
        );

        let flora = crate::flora_gen::generate_flora_around(lx as f64, lz as f64, seed);
        for inst in flora[crate::flora_gen::SPECIES_GRASS]
            .iter()
            .chain(flora[crate::flora_gen::SPECIES_FLOWER].iter())
        {
            let rx = inst.pos_scale[0];
            let ry = inst.pos_scale[1];
            let rz = inst.pos_scale[2];
            if rx * rx + rz * rz < 12.0 * 12.0 {
                let local_wy =
                    crate::terrain_noise::sample_local_water_y_m(lx + rx, lz + rz, seed);
                assert!(
                    ry >= local_wy,
                    "Yuksek gol icinde karasal cimen/cicek uretilmemeli: ry={ry}, local_wy={local_wy}"
                );
            }
        }
    }

    #[test]
    fn test_voxel_deltas_export_import_and_stream_apply() {
        let mut world = EditableMicroWorld::new(42);
        let make_solid = || {
            let mut ch = PaddedChunk::new_empty();
            for z in 1..=GREEDY_CHUNK_SIZE {
                for y in 1..=GREEDY_CHUNK_SIZE {
                    for x in 1..=GREEDY_CHUNK_SIZE {
                        ch.set(x, y, z, material::STONE);
                    }
                }
            }
            ch
        };
        world.insert_streamed_lod0((0, 0, 0), make_solid());
        let res = world.carve_sphere(Vec3::new(2.0, 2.0, 2.0), 0.45, true);
        assert!(res.carved_voxels > 0);
        let deltas = world.export_deltas();
        assert!(!deltas.is_empty(), "Kazilan vokseller delta olarak kaydedilmeli");

        // Yeni bir dunyaya deltalar yuklenip chunk sonradan akistan geldiginde ayni oyuk olusmali
        let mut fresh = EditableMicroWorld::new(42);
        let dirty_now = fresh.import_deltas(deltas.clone());
        assert!(dirty_now.is_empty(), "Chunk henuz yuklenmedigi icin hemen kirli olmamali");
        let applied = fresh.insert_streamed_lod0((0, 0, 0), make_solid());
        assert!(applied, "Akistan gelen chunk'a bekleyen deltalar uygulanmali");
        assert!(fresh.is_edited_lod0((0, 0, 0)));
        assert_eq!(fresh.get_voxel(16, 16, 16), material::AIR);
        assert_eq!(fresh.export_deltas(), deltas);
    }
}
