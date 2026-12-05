//! Mirugeng 12.5 cm Hibrit Mikro-Voksel & 3B Gezegen Motoru Çekirdeği.
//!
//! - Tek standart voksel ölçeği: `MICRO_VOXEL_M = 0.125` (12.5 cm).
//! - 10 kademeli LOD piramidi: `LOD 0..1` Binary Greedy Meshing, `LOD 2..9` pürüzsüz arazi ağı.
//! - 3B Birim-Küre 4 aşamalı tektonik & iklim simülatörü (`planet_sim`).
//! - Biyom-uyumlu deterministik bitki örtüsü / orman dağıtıcısı (`flora_gen`).

pub mod biome_gen;
pub mod chunk_streamer;
pub mod editable_world;
pub mod flora_gen;
pub mod greedy_mesher;
pub mod planet_sim;
pub mod procedural_trees;
pub mod voxel_physics;
pub mod water_sim;

pub use editable_world::{
    lod_aligned_xz_range, lod_aligned_xz_range_q, lod_cy_range, ChunkKey, EditableMicroWorld,
    InfiniteChunkStreamer, MicroRaycastHit, StreamTick, StreamedChunkResult, LOD_COUNT,
    LOD_MAX_CY, LOD_RADIUS, LOD_VOXEL_M, LOD_Y_RADIUS, NEAR_MAX_CX, NEAR_MAX_CY, NEAR_MIN_CX,
    NEAR_MIN_CY,
};
pub use greedy_mesher::{
    generate_landscape_chunk, greedy_mesh_chunk, sample_landscape_height_m, sample_planet_climate,
    seed_planet_offset, smooth_mesh_chunk, smooth_terrain_enabled, use_smooth_for_lod,
    GreedyChunkMesh, PaddedChunk, VoxelVertex, GREEDY_CHUNK_SIZE, LANDSCAPE_WATER_Y_M,
    MICRO_VOXEL_M,
};
pub use planet_sim::{
    get_or_build_atlas, get_or_build_planet_atlas, world_xz_to_atlas_uv, PlanetAtlas, PlanetSample,
    TectonicPlate, ATLAS_H, ATLAS_W, PLANET_EQUATOR_Z_M, PLANET_HALF_CIRC_M, PLANET_QUARTER_CIRC_M,
    PLANET_RADIUS_M,
};
pub use voxel_physics::{detach_floating_islands, grab_world_cluster, FallingVoxelCluster};
pub use water_sim::WaterSimulator;

pub const DEFAULT_WORLD_SEED: u64 = 42_1337;

/// Metin veya sayısal seed dizesini deterministik `u64` tohumuna çevirir.
pub fn parse_world_seed(raw: &str) -> u64 {
    let trimmed = raw.trim();
    if let Ok(num) = trimmed.parse::<u64>() {
        return num;
    }
    if let Ok(signed) = trimmed.parse::<i64>() {
        return signed as u64;
    }
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in trimmed.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// Temel voksel malzeme kimlikleri (`0` = hava).
pub mod material {
    pub const AIR: u8 = 0;
    pub const GRASS: u8 = 1;
    pub const DIRT: u8 = 2;
    pub const STONE: u8 = 3;
    pub const BASALT: u8 = 4;
    pub const SAND: u8 = 5;
    pub const WOOD: u8 = 6;
    pub const LEAVES: u8 = 7;
    pub const CRYSTAL: u8 = 8;
    pub const WATER: u8 = 9;
    pub const SNOW: u8 = 10;
    pub const BIRCH_WOOD: u8 = 19;
    pub const BIRCH_LEAVES: u8 = 20;
    pub const AUTUMN_LEAVES: u8 = 21;
    pub const MOSS_STONE: u8 = 22;
    pub const MUSHROOM_CAP: u8 = 23;
    pub const CAMPFIRE_EMBER: u8 = 24;

    pub const fn name(mat: u8) -> &'static str {
        match mat {
            AIR => "AIR",
            GRASS => "GRASS",
            DIRT => "DIRT",
            STONE => "STONE",
            BASALT => "BASALT",
            SAND => "SAND",
            WOOD => "WOOD",
            LEAVES => "LEAVES",
            CRYSTAL => "CRYSTAL",
            WATER => "WATER",
            SNOW => "SNOW",
            BIRCH_WOOD => "BIRCH_WOOD",
            BIRCH_LEAVES => "BIRCH_LEAVES",
            AUTUMN_LEAVES => "AUTUMN_LEAVES",
            MOSS_STONE => "MOSS_STONE",
            MUSHROOM_CAP => "MUSHROOM_CAP",
            CAMPFIRE_EMBER => "CAMPFIRE_EMBER",
            _ => "UNKNOWN",
        }
    }
}

pub(crate) fn hash3_f32(x: i32, y: i32, z: i32) -> f32 {
    let mut n = (x as u32)
        .wrapping_mul(374_761_393)
        .wrapping_add((y as u32).wrapping_mul(668_265_263))
        .wrapping_add((z as u32).wrapping_mul(2_147_483_647));
    n = (n ^ (n >> 13)).wrapping_mul(1_274_126_177);
    n ^= n >> 16;
    (n & 0xFFFF) as f32 / 65535.0
}
