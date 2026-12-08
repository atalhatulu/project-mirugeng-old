//! 12.5 cm micro-voxel dünya sorgu ve çarpışma katmanı.

use std::collections::{HashMap, HashSet};

use glam::Vec3;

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

pub struct EditableMicroWorld {
    seed: u64,
    chunks: HashMap<(i32, i32, i32), PaddedChunk>,
}

impl EditableMicroWorld {
    pub fn new(seed: u64) -> Self {
        Self {
            seed,
            chunks: HashMap::with_capacity(512),
        }
    }

    pub fn new_from_chunks(seed: u64, chunks: HashMap<(i32, i32, i32), PaddedChunk>) -> Self {
        Self { seed, chunks }
    }

    pub fn seed(&self) -> u64 {
        self.seed
    }

    pub fn insert_streamed_lod0(&mut self, key: (i32, i32, i32), chunk: PaddedChunk) {
        self.chunks.insert(key, chunk);
    }

    pub fn evict_lod0(&mut self, key: (i32, i32, i32)) {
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

    /// Gerçek 3B katı çarpışma sorgusu (su, hava ve çimen/çiçek gibi geçilebilir bitkiler hariç).
    #[inline]
    pub fn is_solid_at(&self, pos: Vec3) -> bool {
        let [vx, vy, vz] = Self::world_to_voxel(pos);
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
        let r = radius_m.clamp(0.20, 2.50);
        let r_vox = (r / MICRO_VOXEL_M).ceil() as i32;
        let [cvx, cvy, cvz] = Self::world_to_voxel(center);
        let r2 = r * r;
        let cs = GREEDY_CHUNK_SIZE as i32;
        let chunk_m = GREEDY_CHUNK_SIZE as f32 * MICRO_VOXEL_M;

        let mut dirty_keys: HashSet<(i32, i32, i32)> = HashSet::new();
        let mut mat_counts = [0usize; 32];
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
                    let wx = (vx as f32 + 0.5) * MICRO_VOXEL_M;
                    let wy = (vy as f32 + 0.5) * MICRO_VOXEL_M;
                    let wz = (vz as f32 + 0.5) * MICRO_VOXEL_M;
                    let dist2 = (wx - center.x).powi(2)
                        + (wy - center.y).powi(2)
                        + (wz - center.z).powi(2);
                    if dist2 > r2 {
                        continue;
                    }
                    let (ckey, (lx, ly, lz)) = Self::voxel_to_chunk_local(vx, vy, vz);
                    let Some(ch) = self.chunks.get_mut(&ckey) else {
                        continue;
                    };
                    let m = ch.get(lx + 1, ly + 1, lz + 1);
                    if m == material::AIR || m == material::WATER {
                        continue;
                    }
                    if is_hard_rock(m) && !can_carve_stone {
                        hit_hard_rock = true;
                        continue;
                    }
                    ch.set(lx + 1, ly + 1, lz + 1, material::AIR);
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
                                if let Some(nch) = self.chunks.get_mut(&nkey) {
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

    /// Örneklenmiş (instanced) bir ağacı ilk vuruşta `sample_tree_voxel` ile birebir aynı
    /// `12.5 cm` voksellere dönüştürerek `EditableMicroWorld` içine basar (sıfır şekil/boyut sıçraması!).
    pub fn stamp_tree_voxels(
        &mut self,
        base_pos: Vec3,
        yaw: f32,
        scale: f32,
        kind_idx: usize,
    ) -> (Vec<(i32, i32, i32)>, Vec<(ChunkKey, [f32; 3], GreedyChunkMesh)>) {
        use crate::procedural_trees::{
            build_tree_skeleton, sample_tree_voxel, ALL_TREE_KINDS, TREE_KIND_COUNT,
        };
        let ki = kind_idx % TREE_KIND_COUNT;
        let kind = ALL_TREE_KINDS[ki];
        let canonical_seed =
            0x5452_4545_0000_0001u64.wrapping_add((ki as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let seed_hash = (ki as i32 + 1).wrapping_mul(73);
        let skel = build_tree_skeleton(kind, canonical_seed, MICRO_VOXEL_M);
        let strand_r = (MICRO_VOXEL_M * 0.78).max(0.14);
        let strand_r2 = strand_r * strand_r;

        let cy = yaw.cos();
        let sy = yaw.sin();
        let inv_scale = 1.0 / scale.max(0.1);
        let to_world = |p: Vec3| -> Vec3 {
            let s = p * scale;
            base_pos + Vec3::new(s.x * cy - s.z * sy, s.y, s.x * sy + s.z * cy)
        };
        let to_local = |w: Vec3| -> Vec3 {
            let d = (w - base_pos) * inv_scale;
            Vec3::new(d.x * cy + d.z * sy, d.y, -d.x * sy + d.z * cy)
        };
        let inv_vox = 1.0 / MICRO_VOXEL_M;
        let mut dirty_keys: std::collections::HashSet<(i32, i32, i32)> =
            std::collections::HashSet::new();
        let mut visited: std::collections::HashSet<(i32, i32, i32)> =
            std::collections::HashSet::with_capacity(4096);
        let mut stamped: Vec<(i32, i32, i32)> = Vec::with_capacity(4096);

        let mut stamp_aabb = |world_min: Vec3, world_max: Vec3| {
            let bmin = (world_min * inv_vox).floor();
            let bmax = (world_max * inv_vox).ceil();
            for vz in (bmin.z as i32)..=(bmax.z as i32) {
                let pz = (vz as f32 + 0.5) * MICRO_VOXEL_M;
                for vy in (bmin.y as i32)..=(bmax.y as i32) {
                    let py = (vy as f32 + 0.5) * MICRO_VOXEL_M;
                    for vx in (bmin.x as i32)..=(bmax.x as i32) {
                        if !visited.insert((vx, vy, vz)) {
                            continue;
                        }
                        if self.get_voxel(vx, vy, vz) != material::AIR {
                            continue;
                        }
                        let px = (vx as f32 + 0.5) * MICRO_VOXEL_M;
                        let loc = to_local(Vec3::new(px, py, pz));
                        let gx = (loc.x * inv_vox).floor() as i32;
                        let gy = (loc.y * inv_vox).floor() as i32;
                        let gz = (loc.z * inv_vox).floor() as i32;
                        let mat = sample_tree_voxel(
                            &skel,
                            loc,
                            gx,
                            gy,
                            gz,
                            MICRO_VOXEL_M,
                            strand_r2,
                            seed_hash,
                            false,
                        );
                        if mat != material::AIR
                            && self.set_voxel_and_padding(vx, vy, vz, mat, true, &mut dirty_keys)
                        {
                            stamped.push((vx, vy, vz));
                        }
                    }
                }
            }
        };

        // 1. Gövde & dal kapsüllerinin dar AABB'leri
        for &(a, b, r_a, r_b) in &skel.trunk_segs {
            let wa = to_world(a);
            let wb = to_world(b);
            let r_max = r_a.max(r_b) * scale + MICRO_VOXEL_M * 2.0;
            stamp_aabb(wa.min(wb) - Vec3::splat(r_max), wa.max(wb) + Vec3::splat(r_max));
        }

        // 2. Yaprak raflarının dar AABB'leri
        for shelf in &skel.leaf_shelves {
            let wc = to_world(shelf.center);
            let r_max = shelf.aabb_half.max_element() * scale + MICRO_VOXEL_M * 2.0;
            stamp_aabb(wc - Vec3::splat(r_max), wc + Vec3::splat(r_max));
        }

        let chunk_m = GREEDY_CHUNK_SIZE as f32 * MICRO_VOXEL_M;
        let mut dirty_chunks = Vec::with_capacity(dirty_keys.len());
        for (cx, cy, cz) in dirty_keys {
            if let Some(ch) = self.chunks.get(&(cx, cy, cz)) {
                let origin = [cx as f32 * chunk_m, cy as f32 * chunk_m, cz as f32 * chunk_m];
                let mesh = greedy_mesh_chunk(ch, origin[1], MICRO_VOXEL_M);
                dirty_chunks.push(((0u8, cx, cy, cz), origin, mesh));
            }
        }
        (stamped, dirty_chunks)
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
        let (coords, dirty) = world.stamp_tree_voxels(base, 0.3, 1.0, 0);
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
    fn test_infinite_streamer_enqueues_and_drains() {
        let mut streamer = InfiniteChunkStreamer::new(421337, std::iter::empty());
        let pos = Vec3::new(120.0, 14.0, -80.0);
        let t0 = streamer.update(pos, Vec3::NEG_Z, None, 8);
        assert!(t0.pending_count > 0, "Streamer yeni isleri kuyruklamali");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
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
}
