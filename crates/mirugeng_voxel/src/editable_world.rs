//! 12.5 cm micro-voxel dünya sorgu ve çarpışma katmanı.

use std::collections::HashMap;

use glam::Vec3;

use crate::greedy_mesher::{
    sample_landscape_height_m, PaddedChunk, GREEDY_CHUNK_SIZE, LANDSCAPE_WATER_Y_M, MICRO_VOXEL_M,
};
use crate::material;

pub use crate::chunk_streamer::{
    lod_aligned_xz_range, lod_aligned_xz_range_q, lod_cy_range, ChunkKey, InfiniteChunkStreamer,
    StreamTick, StreamedChunkResult, LOD_COUNT, LOD_MAX_CY, LOD_RADIUS, LOD_VOXEL_M, LOD_Y_RADIUS,
};

pub const NEAR_MIN_CX: i32 = -6;
pub const NEAR_MAX_CX: i32 = 5;
pub const NEAR_MIN_CY: i32 = 0;
pub const NEAR_MAX_CY: i32 = 7;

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
        let h = sample_landscape_height_m(wx, wz, self.seed);
        if wy <= h {
            material::STONE
        } else if wy <= LANDSCAPE_WATER_Y_M {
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
    fn test_infinite_streamer_enqueues_and_drains() {
        let mut streamer = InfiniteChunkStreamer::new(421337, std::iter::empty());
        let t0 = streamer.update(Vec3::new(120.0, 14.0, -80.0), Vec3::NEG_Z, None, 8);
        assert!(t0.pending_count > 0, "Streamer yeni isleri kuyruklamali");
        std::thread::sleep(std::time::Duration::from_millis(80));
        let t1 = streamer.update(Vec3::new(120.0, 14.0, -80.0), Vec3::NEG_Z, None, 16);
        assert!(!t1.added.is_empty(), "Arka plan iscileri chunk uretmeli");
    }
}
