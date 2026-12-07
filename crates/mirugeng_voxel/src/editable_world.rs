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
