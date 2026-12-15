//! 12.5 cm micro-voxel dünya sorgu ve çarpışma katmanı.

#[cfg(test)]
mod tests;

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

/// Havada kalıp kopan veya Gravity Gun ile sökülen voksel kütlesinin katı greedy-meshed gövdesi.
/// `2.0 m`'den büyük kütleler (`<= 5.0 m`) otomatik olarak dikişsiz `32×32×32` alt-chunk'lara bölünür.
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

/// Verilen yerel voksel listesini (`<= 5 m`) dikişsiz `32×32×32` greedy-meshed alt-chunk listesine çevirir.
pub fn build_cluster_sub_meshes(
    voxels: &[([u16; 3], u8)],
    origin_y: f32,
) -> Vec<([f32; 3], f32, GreedyChunkMesh)> {
    if voxels.is_empty() {
        return Vec::new();
    }
    let cs = GREEDY_CHUNK_SIZE as i32;
    let chunk_m = GREEDY_CHUNK_SIZE as f32 * MICRO_VOXEL_M;
    let mut map: HashMap<(i32, i32, i32), PaddedChunk> = HashMap::new();
    for &([lx, ly, lz], mat) in voxels {
        if mat == material::AIR || mat == material::WATER {
            continue;
        }
        let vx = lx as i32;
        let vy = ly as i32;
        let vz = lz as i32;
        let cx = vx.div_euclid(cs);
        let cy = vy.div_euclid(cs);
        let cz = vz.div_euclid(cs);
        let rx = vx.rem_euclid(cs) as usize;
        let ry = vy.rem_euclid(cs) as usize;
        let rz = vz.rem_euclid(cs) as usize;
        map.entry((cx, cy, cz))
            .or_insert_with(PaddedChunk::new_empty)
            .set(rx + 1, ry + 1, rz + 1, mat);
        // İç alt-chunk sınırlarında dikişsiz komşu halosu (iç yüz oluşmaz!)
        if rx == 0 && cx > 0 {
            map.entry((cx - 1, cy, cz))
                .or_insert_with(PaddedChunk::new_empty)
                .set(GREEDY_CHUNK_SIZE + 1, ry + 1, rz + 1, mat);
        } else if rx == GREEDY_CHUNK_SIZE - 1 {
            map.entry((cx + 1, cy, cz))
                .or_insert_with(PaddedChunk::new_empty)
                .set(0, ry + 1, rz + 1, mat);
        }
        if ry == 0 && cy > 0 {
            map.entry((cx, cy - 1, cz))
                .or_insert_with(PaddedChunk::new_empty)
                .set(rx + 1, GREEDY_CHUNK_SIZE + 1, rz + 1, mat);
        } else if ry == GREEDY_CHUNK_SIZE - 1 {
            map.entry((cx, cy + 1, cz))
                .or_insert_with(PaddedChunk::new_empty)
                .set(rx + 1, 0, rz + 1, mat);
        }
        if rz == 0 && cz > 0 {
            map.entry((cx, cy, cz - 1))
                .or_insert_with(PaddedChunk::new_empty)
                .set(rx + 1, ry + 1, GREEDY_CHUNK_SIZE + 1, mat);
        } else if rz == GREEDY_CHUNK_SIZE - 1 {
            map.entry((cx, cy, cz + 1))
                .or_insert_with(PaddedChunk::new_empty)
                .set(rx + 1, ry + 1, 0, mat);
        }
    }
    let mut out = Vec::with_capacity(map.len());
    for ((cx, cy, cz), ch) in map {
        let off = [cx as f32 * chunk_m, cy as f32 * chunk_m, cz as f32 * chunk_m];
        let mesh = greedy_mesh_chunk(&ch, origin_y + off[1], MICRO_VOXEL_M);
        if !mesh.is_empty() {
            out.push((off, chunk_m, mesh));
        }
    }
    out
}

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
            self.repair_seal_bottom_halo((cx, cy, cz));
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
        let r = radius_m.clamp(0.03125, 2.60) as f64;
        let vox_d = MICRO_VOXEL_M as f64;
        let inv_vox_d = 1.0 / vox_d;
        let single_vox = r <= vox_d * 0.55;
        let r_vox = if single_vox { 0 } else { (r * inv_vox_d).ceil() as i32 };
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
        let mut debris_samples: Vec<([f32; 3], u8)> = Vec::with_capacity(48);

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
                    // Y <= 0.0 m ana kaya (bedrock) tabanı: boşluğa düşmeyi önlemek için kazılamaz
                    if vy <= 0 {
                        continue;
                    }
                    let wx = (vx as f64 + 0.5) * vox_d;
                    let wy = (vy as f64 + 0.5) * vox_d;
                    let wz = (vz as f64 + 0.5) * vox_d;
                    let dist2 = (wx - center.x).powi(2)
                        + (wy - center.y).powi(2)
                        + (wz - center.z).powi(2);
                    if !single_vox && dist2 > r2 {
                        continue;
                    }
                    let (ckey, (lx, ly, lz)) = Self::voxel_to_chunk_local(vx, vy, vz);
                    let seed = self.seed;
                    let ch = self.chunks.entry(ckey).or_insert_with(|| {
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
                    // Orantılı rezervuar örnekleme: kırılan hacmin gerçek malzeme dağılımını birebir yansıtır
                    if debris_samples.len() < 48 {
                        debris_samples.push(([wx as f32, wy as f32, wz as f32], m));
                    } else {
                        let h = ((vx as u64).wrapping_mul(73856093)
                            ^ (vy as u64).wrapping_mul(19349663)
                            ^ (vz as u64).wrapping_mul(83492791))
                            % (carved_voxels as u64 + 1);
                        if (h as usize) < 48 {
                            debris_samples[h as usize] = ([wx as f32, wy as f32, wz as f32], m);
                        }
                    }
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
                                    crate::greedy_mesher::generate_landscape_chunk_ex(
                                        nkey.0,
                                        nkey.1,
                                        nkey.2,
                                        MICRO_VOXEL_M,
                                        seed,
                                        false,
                                        true,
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

        let (detached_voxels, detached_clusters) = if carved_voxels > 0 {
            self.detach_floating_clusters(
                [cvx - r_vox, cvy - r_vox, cvz - r_vox],
                [cvx + r_vox, cvy + r_vox, cvz + r_vox],
                &mut dirty_keys,
            )
        } else {
            (Vec::new(), Vec::new())
        };

        let mut dirty_chunks = Vec::with_capacity(dirty_keys.len());
        for (cx, cy, cz) in dirty_keys {
            self.repair_seal_bottom_halo((cx, cy, cz));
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
            debris_samples,
            detached_voxels,
            detached_clusters,
        }
    }

    /// Kazı sonrası çevrede zemine bağlantısı kopup havada kalan voksel adacıklarını (`<= 8192` voksel)
    /// sınırlı 3B 6-komşulu BFS ile tespit eder, ızgaradan söker; küçükleri parçacık, büyükleri katı
    /// greedy-meshed düşen gövde olarak döndürür.
    fn detach_floating_clusters(
        &mut self,
        min_v: [i32; 3],
        max_v: [i32; 3],
        dirty_keys: &mut HashSet<(i32, i32, i32)>,
    ) -> (Vec<([f32; 3], u8)>, Vec<DetachedCluster>) {
        const MAX_CLUSTER: usize = 8192;
        const MAX_DIST: i32 = 44;
        const MAX_TOTAL_VISITS: usize = 48_000;
        const DIRS: [(i32, i32, i32); 6] = [
            (1, 0, 0),
            (-1, 0, 0),
            (0, 1, 0),
            (0, -1, 0),
            (0, 0, 1),
            (0, 0, -1),
        ];

        let is_solid_mat = |m: u8| m != material::AIR && m != material::WATER;
        let sx0 = min_v[0] - 1;
        let sx1 = max_v[0] + 1;
        let sy0 = (min_v[1] - 1).max(2);
        let sy1 = max_v[1] + 1;
        let sz0 = min_v[2] - 1;
        let sz1 = max_v[2] + 1;

        let span_x = (sx1 - sx0 + 1).max(1);
        let span_y = (sy1 - sy0 + 1).max(1);
        let span_z = (sz1 - sz0 + 1).max(1);
        let step = if span_x * span_y * span_z > 24_000 { 2 } else { 1 };

        // YUKARIDAN AŞAĞIYA tara (yalnızca dış kabuk değil, küre köşelerinde kalan kopuk parçalar dahil!)
        // ve altında HAVA (`!is_solid(vx, vy-1, vz)`) olan tüm sarkık/havada asılı blokları tohumla!
        let mut seeds: Vec<(i32, i32, i32)> = Vec::new();
        let mut vy = sy1;
        while vy >= sy0 {
            let mut vz = sz0;
            while vz <= sz1 {
                let mut vx = sx0;
                while vx <= sx1 {
                    if is_solid_mat(self.get_voxel(vx, vy, vz))
                        && !is_solid_mat(self.get_voxel(vx, vy - 1, vz))
                    {
                        seeds.push((vx, vy, vz));
                        if seeds.len() >= 384 {
                            break;
                        }
                    }
                    vx += step;
                }
                if seeds.len() >= 384 {
                    break;
                }
                vz += step;
            }
            if seeds.len() >= 384 {
                break;
            }
            vy -= step;
        }

        let mut anchored: HashSet<(i32, i32, i32)> = HashSet::with_capacity(1024);
        let mut detached_set: HashSet<(i32, i32, i32)> = HashSet::new();
        let mut detached_out: Vec<([f32; 3], u8)> = Vec::new();
        let mut clusters_out: Vec<DetachedCluster> = Vec::new();
        let mut total_visits = 0usize;
        let mut queue = std::collections::VecDeque::with_capacity(512);
        let mut cluster: Vec<(i32, i32, i32, u8)> = Vec::with_capacity(512);
        let mut local_vis: HashSet<(i32, i32, i32)> = HashSet::with_capacity(512);

        for seed_v in seeds {
            if total_visits >= MAX_TOTAL_VISITS {
                break;
            }
            if anchored.contains(&seed_v) || detached_set.contains(&seed_v) {
                continue;
            }
            let sm = self.get_voxel(seed_v.0, seed_v.1, seed_v.2);
            if !is_solid_mat(sm) {
                continue;
            }

            queue.clear();
            cluster.clear();
            local_vis.clear();
            queue.push_back(seed_v);
            local_vis.insert(seed_v);
            let mut is_anchored = false;

            while let Some((x, y, z)) = queue.pop_front() {
                total_visits += 1;
                if y <= 1
                    || (x - seed_v.0).abs() > MAX_DIST
                    || (y - seed_v.1).abs() > MAX_DIST
                    || (z - seed_v.2).abs() > MAX_DIST
                    || cluster.len() >= MAX_CLUSTER
                    || total_visits >= MAX_TOTAL_VISITS
                {
                    is_anchored = true;
                    break;
                }
                let m = self.get_voxel(x, y, z);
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
                    let nm = self.get_voxel(nb.0, nb.1, nb.2);
                    if is_solid_mat(nm) {
                        local_vis.insert(nb);
                        queue.push_back(nb);
                    }
                }
                if is_anchored {
                    break;
                }
            }

            if is_anchored {
                for v in local_vis.drain() {
                    anchored.insert(v);
                }
            } else if !cluster.is_empty() {
                let mut bmin = [i32::MAX; 3];
                let mut bmax = [i32::MIN; 3];
                let mut c_mats = [0usize; 64];
                for &(vx, vy, vz, mat) in &cluster {
                    bmin[0] = bmin[0].min(vx);
                    bmin[1] = bmin[1].min(vy);
                    bmin[2] = bmin[2].min(vz);
                    bmax[0] = bmax[0].max(vx);
                    bmax[1] = bmax[1].max(vy);
                    bmax[2] = bmax[2].max(vz);
                    if (mat as usize) < c_mats.len() {
                        c_mats[mat as usize] += 1;
                    }
                    detached_set.insert((vx, vy, vz));
                    self.set_voxel_and_padding(vx, vy, vz, material::AIR, false, dirty_keys);
                }
                let dx = (bmax[0] - bmin[0] + 1) as usize;
                let dy = (bmax[1] - bmin[1] + 1) as usize;
                let dz = (bmax[2] - bmin[2] + 1) as usize;
                let fits_rigid = cluster.len() >= 8;
                if fits_rigid {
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
                    let sub_chunks = build_cluster_sub_meshes(&local_voxels, origin[1]);
                    if !sub_chunks.is_empty() {
                        let size_m = [
                            dx as f32 * MICRO_VOXEL_M,
                            dy as f32 * MICRO_VOXEL_M,
                            dz as f32 * MICRO_VOXEL_M,
                        ];
                        let span_m = size_m[0].max(size_m[1]).max(size_m[2]);
                        clusters_out.push(DetachedCluster {
                            origin,
                            size_m,
                            span_m,
                            voxel_count: cluster.len(),
                            dominant_material: dom_mat,
                            sub_chunks,
                            voxels: local_voxels,
                            sample_offsets,
                        });
                    }
                } else {
                    for &(vx, vy, vz, mat) in &cluster {
                        detached_out.push((
                            [
                                (vx as f32 + 0.5) * MICRO_VOXEL_M,
                                (vy as f32 + 0.5) * MICRO_VOXEL_M,
                                (vz as f32 + 0.5) * MICRO_VOXEL_M,
                            ],
                            mat,
                        ));
                    }
                }
            }
        }

        (detached_out, clusters_out)
    }

    /// Sağ tık Gravity Gun: seçili küre veya kutu içindeki (`<= 5.0 m`) katı vokselleri araziden
    /// tek parça greedy-meshed kütle (`DetachedCluster`) olarak koparır ve çevredeki kopuk parçaları da ayırır.
    pub fn extract_cluster_f64(
        &mut self,
        center: DVec3,
        size_m: f32,
        sphere_mode: bool,
    ) -> (CarveResult, Option<DetachedCluster>) {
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
        let chunk_m = GREEDY_CHUNK_SIZE as f32 * MICRO_VOXEL_M;
        let mut dirty_keys: HashSet<(i32, i32, i32)> = HashSet::new();
        let mut extracted: Vec<(i32, i32, i32, u8)> = Vec::new();
        let mut mat_counts = [0usize; 64];

        for vz in min_vz..=max_vz {
            for vy in min_vy..=max_vy {
                if vy <= 0 {
                    continue;
                }
                for vx in min_vx..=max_vx {
                    let wx = (vx as f64 + 0.5) * vox_d;
                    let wy = (vy as f64 + 0.5) * vox_d;
                    let wz = (vz as f64 + 0.5) * vox_d;
                    if !single_vox {
                        if sphere_mode {
                            let d2 = (wx - center.x).powi(2)
                                + (wy - center.y).powi(2)
                                + (wz - center.z).powi(2);
                            if d2 > r2 {
                                continue;
                            }
                        } else if (wx - center.x).abs() > half
                            || (wy - center.y).abs() > half
                            || (wz - center.z).abs() > half
                        {
                            continue;
                        }
                    }
                    let m = self.get_voxel(vx, vy, vz);
                    if m == material::AIR || m == material::WATER {
                        continue;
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
                        extracted.push((vx, vy, vz, m));
                        if (m as usize) < mat_counts.len() {
                            mat_counts[m as usize] += 1;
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
        let sub_chunks = build_cluster_sub_meshes(&local_voxels, origin[1]);
        let grabbed = if !sub_chunks.is_empty() {
            let size_m_arr = [
                dx as f32 * MICRO_VOXEL_M,
                dy as f32 * MICRO_VOXEL_M,
                dz as f32 * MICRO_VOXEL_M,
            ];
            Some(DetachedCluster {
                origin,
                size_m: size_m_arr,
                span_m: size_m_arr[0].max(size_m_arr[1]).max(size_m_arr[2]),
                voxel_count: local_voxels.len(),
                dominant_material: dom_mat,
                sub_chunks,
                voxels: local_voxels,
                sample_offsets,
            })
        } else {
            None
        };

        let (detached_voxels, detached_clusters) =
            self.detach_floating_clusters([min_vx, min_vy, min_vz], [max_vx, max_vy, max_vz], &mut dirty_keys);

        let mut dirty_chunks = Vec::with_capacity(dirty_keys.len());
        for (cx, cy, cz) in dirty_keys {
            self.repair_seal_bottom_halo((cx, cy, cz));
            self.edited_chunks.insert((cx, cy, cz));
            if let Some(ch) = self.chunks.get(&(cx, cy, cz)) {
                let c_origin = [cx as f32 * chunk_m, cy as f32 * chunk_m, cz as f32 * chunk_m];
                let c_mesh = greedy_mesh_chunk(ch, c_origin[1], MICRO_VOXEL_M);
                dirty_chunks.push(((0u8, cx, cy, cz), c_origin, c_mesh));
            }
        }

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
            grabbed,
        )
    }

    /// Düşen bloğun yalnızca kendi taban izi altında (`origin..origin+size`) yapay küre açmadan
    /// organik, düzensiz ve sığ (`1..max_depth_vox` voksel) zemin aşındırması yapar.
    pub fn erode_footprint_f64(
        &mut self,
        origin: Vec3,
        size_m: Vec3,
        max_depth_vox: i32,
        can_erode_stone: bool,
    ) -> CarveResult {
        let depth = max_depth_vox.clamp(1, 5);
        let inv_vox = 1.0 / MICRO_VOXEL_M;
        let x0 = (origin.x * inv_vox).floor() as i32;
        let x1 = ((origin.x + size_m.x) * inv_vox).floor() as i32;
        let z0 = (origin.z * inv_vox).floor() as i32;
        let z1 = ((origin.z + size_m.z) * inv_vox).floor() as i32;
        let top_vy = (origin.y * inv_vox).floor() as i32;
        let cx = 0.5 * (x0 + x1) as f32;
        let cz = 0.5 * (z0 + z1) as f32;
        let hx = ((x1 - x0) as f32 * 0.5).max(1.0);
        let hz = ((z1 - z0) as f32 * 0.5).max(1.0);
        let chunk_m = GREEDY_CHUNK_SIZE as f32 * MICRO_VOXEL_M;

        let mut dirty_keys: HashSet<(i32, i32, i32)> = HashSet::new();
        let mut debris_samples: Vec<([f32; 3], u8)> = Vec::with_capacity(32);
        let mut carved_voxels = 0usize;
        let mut dominant_material = material::DIRT;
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

        for vz in z0..=z1 {
            for vx in x0..=x1 {
                let nx = (vx as f32 - cx) / hx;
                let nz = (vz as f32 - cz) / hz;
                let r_norm = (nx * nx + nz * nz).sqrt();
                let h = ((vx as u64).wrapping_mul(73856093) ^ (vz as u64).wrapping_mul(83492791)) % 100;
                let n01 = h as f32 * 0.01;
                // Organik, girintili çıkıntılı radyal aşınma (düz kare kesim yok!)
                let rim_cut = 0.78 + n01 * 0.32;
                if r_norm > rim_cut {
                    continue;
                }
                let radial_f = (1.0 - (r_norm / rim_cut)).powf(0.85);
                let col_depth = ((depth as f32 * radial_f * (0.55 + n01 * 0.80)).round() as i32)
                    .clamp(0, depth);
                if col_depth == 0 {
                    continue;
                }
                // Bloğun alt tabanı zeminin 1 voksel üstünde durduğu için gerçek zemin yüzeyini (top_vy-1..top_vy-2) bul!
                let mut start_vy = top_vy - 1;
                if start_vy > 1 {
                    let m_top = self.get_voxel(vx, start_vy, vz);
                    if m_top == material::AIR || m_top == material::WATER {
                        let m_below = self.get_voxel(vx, start_vy - 1, vz);
                        if m_below != material::AIR && m_below != material::WATER {
                            start_vy -= 1;
                        }
                    }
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
                            let r = (h ^ (vy as u64).wrapping_mul(19349663)) % (carved_voxels as u64 + 1);
                            if (r as usize) < 32 {
                                debris_samples[r as usize] = (wp, m);
                            }
                        }
                        carved_voxels += 1;
                    }
                }
            }
        }

        let mut dirty_chunks = Vec::with_capacity(dirty_keys.len());
        for (cx, cy, cz) in dirty_keys {
            self.repair_seal_bottom_halo((cx, cy, cz));
            self.edited_chunks.insert((cx, cy, cz));
            if let Some(ch) = self.chunks.get(&(cx, cy, cz)) {
                let c_origin = [cx as f32 * chunk_m, cy as f32 * chunk_m, cz as f32 * chunk_m];
                let c_mesh = greedy_mesh_chunk(ch, c_origin[1], MICRO_VOXEL_M);
                dirty_chunks.push(((0u8, cx, cy, cz), c_origin, c_mesh));
            }
        }
        CarveResult {
            carved_voxels,
            dominant_material,
            hit_hard_rock: false,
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
                let c_origin = [cx as f32 * chunk_m, cy as f32 * chunk_m, cz as f32 * chunk_m];
                let c_mesh = greedy_mesh_chunk(ch, c_origin[1], MICRO_VOXEL_M);
                dirty_chunks.push(((0u8, cx, cy, cz), c_origin, c_mesh));
            }
        }
        (dirty_chunks, chipped)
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

    /// Belirtilen merkezde `size_m × size_m × size_m` eksen-hizalı küp oyuk açar (varsayılan 1.0 m, 0.125..4.0 m).
    pub fn carve_box_f64(
        &mut self,
        center: DVec3,
        size_m: f32,
        can_carve_stone: bool,
    ) -> CarveResult {
        let half = (size_m.clamp(0.0625, 5.0) * 0.5) as f64;
        let vox_d = MICRO_VOXEL_M as f64;
        let inv_vox_d = 1.0 / vox_d;
        let single_vox = size_m <= MICRO_VOXEL_M * 1.1;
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
        let cs = GREEDY_CHUNK_SIZE as i32;
        let chunk_m = GREEDY_CHUNK_SIZE as f32 * MICRO_VOXEL_M;

        let mut dirty_keys: HashSet<(i32, i32, i32)> = HashSet::new();
        let mut mat_counts = [0usize; 64];
        let mut carved_voxels = 0usize;
        let mut hit_hard_rock = false;
        let mut debris_samples: Vec<([f32; 3], u8)> = Vec::with_capacity(48);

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

        for vz in min_vz..=max_vz {
            for vy in min_vy..=max_vy {
                if vy <= 0 {
                    continue;
                }
                for vx in min_vx..=max_vx {
                    let wx = (vx as f64 + 0.5) * vox_d;
                    let wy = (vy as f64 + 0.5) * vox_d;
                    let wz = (vz as f64 + 0.5) * vox_d;
                    if !single_vox
                        && ((wx - center.x).abs() > half
                            || (wy - center.y).abs() > half
                            || (wz - center.z).abs() > half)
                    {
                        continue;
                    }
                    let (ckey, (lx, ly, lz)) = Self::voxel_to_chunk_local(vx, vy, vz);
                    let seed = self.seed;
                    let ch = self.chunks.entry(ckey).or_insert_with(|| {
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
                    // Orantılı rezervuar örnekleme: kırılan hacmin gerçek malzeme dağılımını birebir yansıtır
                    if debris_samples.len() < 48 {
                        debris_samples.push(([wx as f32, wy as f32, wz as f32], m));
                    } else {
                        let h = ((vx as u64).wrapping_mul(73856093)
                            ^ (vy as u64).wrapping_mul(19349663)
                            ^ (vz as u64).wrapping_mul(83492791))
                            % (carved_voxels as u64 + 1);
                        if (h as usize) < 48 {
                            debris_samples[h as usize] = ([wx as f32, wy as f32, wz as f32], m);
                        }
                    }
                    carved_voxels += 1;
                    if (m as usize) < mat_counts.len() {
                        mat_counts[m as usize] += 1;
                    }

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
                                    crate::greedy_mesher::generate_landscape_chunk_ex(
                                        nkey.0,
                                        nkey.1,
                                        nkey.2,
                                        MICRO_VOXEL_M,
                                        seed,
                                        false,
                                        true,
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

        let (detached_voxels, detached_clusters) = if carved_voxels > 0 {
            self.detach_floating_clusters(
                [min_vx, min_vy, min_vz],
                [max_vx, max_vy, max_vz],
                &mut dirty_keys,
            )
        } else {
            (Vec::new(), Vec::new())
        };

        let mut dirty_chunks = Vec::with_capacity(dirty_keys.len());
        for (cx, cy, cz) in dirty_keys {
            self.repair_seal_bottom_halo((cx, cy, cz));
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
            debris_samples,
            detached_voxels,
            detached_clusters,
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
            self.repair_seal_bottom_halo((cx, cy, cz));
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
            debris_samples: Vec::new(),
            detached_voxels: Vec::new(),
            detached_clusters: Vec::new(),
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
            self.repair_seal_bottom_halo((cx, cy, cz));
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
            self.repair_seal_bottom_halo((cx, cy, cz));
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
            self.repair_seal_bottom_halo((cx, cy, cz));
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

