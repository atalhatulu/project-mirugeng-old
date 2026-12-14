//! Mirugeng — 1 km Ada Mikro-Voksel Çekirdeği (`12.5 cm .. 1.0 m`, 4 kademeli LOD).

pub mod island;
pub mod mesher;
pub mod streamer;

pub use island::{generate_island_chunk, sample_island_height_m, PaddedChunk, PADDED_SIZE};
pub use mesher::{greedy_mesh_chunk, ChunkMesh, VoxelVertex};
pub use streamer::{ChunkKey, IslandStreamer, StreamTick, StreamedChunk};

/// Varsayılan ada tohumu.
pub const DEFAULT_SEED: u64 = 421_337;
/// Deniz seviyesi yüksekliği (metre).
pub const WATER_Y_M: f32 = 64.0;
/// Ada yarıçapı (metre): `R = 500 m` -> tam `1 km` çap.
pub const ISLAND_RADIUS_M: f32 = 500.0;
/// Bir chunk kenarındaki voksel sayısı (`32 × 32 × 32`).
pub const CHUNK_SIZE: usize = 32;
/// 4 iç içe tam `2×` hizalı LOD kademesi (`12.5 cm`, `25 cm`, `50 cm`, `1.0 m`).
pub const LOD_COUNT: usize = 4;
pub const LOD_VOXEL_M: [f32; LOD_COUNT] = [0.125, 0.25, 0.5, 1.0];

/// Saf mikro-voksel malzeme kimlikleri.
pub mod material {
    pub const AIR: u8 = 0;
    pub const GRASS: u8 = 1;
    pub const LIGHT_GRASS: u8 = 2;
    pub const DIRT: u8 = 3;
    pub const STONE: u8 = 4;
    pub const BASALT: u8 = 5;
    pub const MOSS_STONE: u8 = 6;
    pub const SAND: u8 = 7;
    pub const WET_GRAVEL: u8 = 8;
    pub const WATER: u8 = 9;
}

/// Malzeme -> `[R, G, B, flags]` (`bit 0 = water`).
#[inline]
pub const fn material_color_rgba(mat: u8) -> [u8; 4] {
    match mat {
        material::GRASS => [78, 126, 46, 0],
        material::LIGHT_GRASS => [98, 144, 56, 0],
        material::DIRT => [114, 82, 54, 0],
        material::STONE => [116, 114, 108, 0],
        material::BASALT => [68, 69, 72, 0],
        material::MOSS_STONE => [86, 108, 72, 0],
        material::SAND => [206, 186, 140, 0],
        material::WET_GRAVEL => [96, 94, 86, 0],
        material::WATER => [36, 162, 178, 1],
        _ => [0, 0, 0, 0],
    }
}
