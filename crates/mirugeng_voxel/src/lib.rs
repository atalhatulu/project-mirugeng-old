//! Mirugeng 12.5 cm Hibrit Mikro-Voksel Motoru Çekirdeği.
//!
//! - Tek standart voksel ölçeği: `MICRO_VOXEL_M = 0.125` (12.5 cm).
//! - 10 kademeli LOD piramidi: `LOD 0..1` Binary Greedy Meshing, `LOD 2..9` pürüzsüz arazi ağı.
//! - Biyom-uyumlu deterministik bitki örtüsü / orman dağıtıcısı (`biome_gen`).

pub mod biome_gen;
pub mod chunk_streamer;
pub mod editable_world;
pub mod greedy_mesher;
pub mod procedural_trees;
pub mod terrain_gen;
pub mod terrain_noise;

pub use editable_world::{
    lod_aligned_xz_range, lod_aligned_xz_range_q, lod_cy_range, ChunkKey, ChunkVoxelDelta,
    EditableMicroWorld, InfiniteChunkStreamer, StreamTick, StreamedChunkResult, LOD_COUNT,
    LOD_VOXEL_M,
};
pub use greedy_mesher::{
    generate_landscape_chunk, generate_landscape_chunk_ex, greedy_mesh_chunk,
    sample_landscape_height_m, sample_planet_climate, seed_planet_offset, GreedyChunkMesh,
    PaddedChunk, VoxelVertex,
    GREEDY_CHUNK_SIZE, LANDSCAPE_WATER_Y_M, MICRO_VOXEL_M,
};

pub use terrain_noise::{
    active_world_gen_config, island_seed_basis, is_water_test_scene, set_active_world_gen_config,
    IslandBlueprint, WorldGenConfig, WATER_TEST_SCENE_SEED,
};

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
    pub const LIGHT_GRASS: u8 = 11;
    pub const RED_FLOWER: u8 = 12;
    pub const YELLOW_FLOWER: u8 = 13;
    pub const PURPLE_FLOWER: u8 = 14;
    pub const REED_LILY: u8 = 15;
    pub const MOSS_TURF: u8 = 16;
    pub const VOLCANIC_SAND: u8 = 17;
    pub const WET_GRAVEL: u8 = 18;
    pub const BIRCH_WOOD: u8 = 19;
    pub const BIRCH_LEAVES: u8 = 20;
    pub const AUTUMN_LEAVES: u8 = 21;
    pub const MOSS_STONE: u8 = 22;
    pub const MUSHROOM_CAP: u8 = 23;
    pub const CAMPFIRE_EMBER: u8 = 24;
    pub const SAVANNA_GRASS: u8 = 25;
    pub const TAIGA_GRASS: u8 = 26;
    pub const TUNDRA_GROUND: u8 = 27;
    pub const JUNGLE_GRASS: u8 = 28;
    pub const RED_SANDSTONE: u8 = 29;
    pub const CACTUS: u8 = 30;
    pub const ICE_CORE: u8 = 31;
    pub const PACKED_ICE: u8 = 32;
    pub const CHERRY_LEAVES: u8 = 33;
    pub const PRISM: u8 = 34;
    pub const PINE_WOOD: u8 = 35;
    pub const PINE_LEAVES: u8 = 36;
    // Statik uzay-kolonizasyon ağaç atlasıyla birebir aynı renkler için ağaç özel malzemeleri
    pub const TREE_OAK_LEAF_A: u8 = 37;
    pub const TREE_OAK_LEAF_B: u8 = 38;
    pub const TREE_PINE_LEAF_A: u8 = 39;
    pub const TREE_PINE_LEAF_B: u8 = 40;
    pub const TREE_BIRCH_LEAF_A: u8 = 41;
    pub const TREE_BIRCH_LEAF_B: u8 = 42;
    pub const TREE_WILLOW_LEAF_A: u8 = 43;
    pub const TREE_WILLOW_LEAF_B: u8 = 44;
    pub const TREE_WILLOW_WOOD: u8 = 45;
    // Gövdeden ayrıldığında tamamen dökülen ince dal malzemeleri (renkleri kendi odunlarıyla aynı)
    pub const TREE_OAK_BRANCH: u8 = 46;
    pub const TREE_PINE_BRANCH: u8 = 47;
    pub const TREE_BIRCH_BRANCH: u8 = 48;
    pub const TREE_WILLOW_BRANCH: u8 = 49;

    /// Her voksel malzemesinin fiziksel özellikleri (kütle, sertlik, darbe dayanımı).
    #[derive(Debug, Clone, Copy, PartialEq)]
    pub struct MaterialProps {
        /// Yoğunluk (`kg/m³`). 1 mikro-voksel (`0.0625³ m³`) kütlesi = `density_kg_m3 * 0.000244140625`.
        pub density_kg_m3: f32,
        /// Sürtünme / aşındırma sertliği (Mohs benzeri `0.5 .. 10.0`).
        /// Yüksek sertlikli malzeme düşük sertlikli yüzeyi hızla aşındırır.
        pub hardness: f32,
        /// Darbe dayanımı (`0.2 .. 3.0`). Yüksek değerler çarpmada daha zor parçalanır.
        pub toughness: f32,
    }

    pub const fn props(mat: u8) -> MaterialProps {
        match mat {
            BASALT => MaterialProps {
                density_kg_m3: 2900.0,
                hardness: 8.5,
                toughness: 2.3,
            },
            STONE | MOSS_STONE => MaterialProps {
                density_kg_m3: 2600.0,
                hardness: 7.2,
                toughness: 1.9,
            },
            RED_SANDSTONE => MaterialProps {
                density_kg_m3: 2250.0,
                hardness: 5.5,
                toughness: 1.35,
            },
            CRYSTAL => MaterialProps {
                density_kg_m3: 2500.0,
                hardness: 8.0,
                toughness: 0.75, // Sert ama kırılgan
            },
            PRISM => MaterialProps {
                density_kg_m3: 2500.0,
                hardness: 8.2,
                toughness: 1.1,
            },
            ICE_CORE | PACKED_ICE => MaterialProps {
                density_kg_m3: 920.0,
                hardness: 3.2,
                toughness: 0.60, // Çarpınca kolay parçalanır
            },
            WOOD | BIRCH_WOOD | PINE_WOOD | TREE_WILLOW_WOOD | TREE_OAK_BRANCH
            | TREE_PINE_BRANCH | TREE_BIRCH_BRANCH | TREE_WILLOW_BRANCH => MaterialProps {
                density_kg_m3: 680.0,
                hardness: 3.4,
                toughness: 2.1, // Lifli ve esnek, zor kırılır
            },
            WET_GRAVEL => MaterialProps {
                density_kg_m3: 1750.0,
                hardness: 3.6,
                toughness: 0.85,
            },
            SAND | VOLCANIC_SAND => MaterialProps {
                density_kg_m3: 1600.0,
                hardness: 1.8,
                toughness: 0.55,
            },
            DIRT | TUNDRA_GROUND => MaterialProps {
                density_kg_m3: 1400.0,
                hardness: 2.0,
                toughness: 0.75,
            },
            GRASS | LIGHT_GRASS | MOSS_TURF | SAVANNA_GRASS | TAIGA_GRASS | JUNGLE_GRASS => {
                MaterialProps {
                    density_kg_m3: 1320.0,
                    hardness: 1.9,
                    toughness: 0.80,
                }
            }
            SNOW => MaterialProps {
                density_kg_m3: 420.0,
                hardness: 0.9,
                toughness: 0.40,
            },
            LEAVES | BIRCH_LEAVES | AUTUMN_LEAVES | CHERRY_LEAVES | PINE_LEAVES
            | TREE_OAK_LEAF_A | TREE_OAK_LEAF_B | TREE_PINE_LEAF_A | TREE_PINE_LEAF_B
            | TREE_BIRCH_LEAF_A | TREE_BIRCH_LEAF_B | TREE_WILLOW_LEAF_A | TREE_WILLOW_LEAF_B
            | RED_FLOWER | YELLOW_FLOWER | PURPLE_FLOWER | REED_LILY | MUSHROOM_CAP | CACTUS => MaterialProps {
                density_kg_m3: 320.0,
                hardness: 0.8,
                toughness: 0.45,
            },
            WATER => MaterialProps {
                density_kg_m3: 1000.0,
                hardness: 0.1,
                toughness: 0.1,
            },
            _ => MaterialProps {
                density_kg_m3: 1300.0,
                hardness: 2.0,
                toughness: 0.85,
            },
        }
    }

    /// Odun/gövde malzemesi mi?
    pub const fn is_wood(mat: u8) -> bool {
        matches!(
            mat,
            WOOD | BIRCH_WOOD | PINE_WOOD | TREE_WILLOW_WOOD
                | TREE_OAK_BRANCH | TREE_PINE_BRANCH | TREE_BIRCH_BRANCH | TREE_WILLOW_BRANCH
        )
    }

    /// İnce dal malzemesi mi? (Devrilirken gövdeden dökülüp parçalanır)
    pub const fn is_tree_branch(mat: u8) -> bool {
        matches!(
            mat,
            TREE_OAK_BRANCH | TREE_PINE_BRANCH | TREE_BIRCH_BRANCH | TREE_WILLOW_BRANCH
        )
    }

    /// Ağaç gövdesi/dal/yaprağına ait özel ağaç malzemesi mi?
    pub const fn is_tree_part(mat: u8) -> bool {
        matches!(
            mat,
            WOOD | BIRCH_WOOD | PINE_WOOD | TREE_WILLOW_WOOD
                | TREE_OAK_BRANCH | TREE_PINE_BRANCH | TREE_BIRCH_BRANCH | TREE_WILLOW_BRANCH
                | TREE_OAK_LEAF_A | TREE_OAK_LEAF_B | TREE_PINE_LEAF_A | TREE_PINE_LEAF_B
                | TREE_BIRCH_LEAF_A | TREE_BIRCH_LEAF_B | TREE_WILLOW_LEAF_A | TREE_WILLOW_LEAF_B
        )
    }

    /// Ağaçta gövdeden kopup dökülebilen dal/yaprak malzemesi mi?
    pub const fn is_tree_sheddable(mat: u8) -> bool {
        is_tree_branch(mat)
            || matches!(
                mat,
                TREE_OAK_LEAF_A | TREE_OAK_LEAF_B | TREE_PINE_LEAF_A | TREE_PINE_LEAF_B
                    | TREE_BIRCH_LEAF_A | TREE_BIRCH_LEAF_B | TREE_WILLOW_LEAF_A | TREE_WILLOW_LEAF_B
            )
    }

    /// Yaprak/taç malzemesi mi?
    pub const fn is_leaves(mat: u8) -> bool {
        matches!(
            mat,
            LEAVES | BIRCH_LEAVES | AUTUMN_LEAVES | CHERRY_LEAVES | PINE_LEAVES
                | TREE_OAK_LEAF_A | TREE_OAK_LEAF_B | TREE_PINE_LEAF_A | TREE_PINE_LEAF_B
                | TREE_BIRCH_LEAF_A | TREE_BIRCH_LEAF_B | TREE_WILLOW_LEAF_A | TREE_WILLOW_LEAF_B
        )
    }

    /// Taneli / yumuşak malzeme mi? (Yüksek hızda çarpınca düz dilimler yerine akışkan kum/moloz yığını gibi dağılır.)
    pub const fn is_granular(mat: u8) -> bool {
        matches!(
            mat,
            DIRT | GRASS
                | LIGHT_GRASS
                | MOSS_TURF
                | SAVANNA_GRASS
                | TAIGA_GRASS
                | TUNDRA_GROUND
                | JUNGLE_GRASS
                | SAND
                | VOLCANIC_SAND
                | WET_GRAVEL
                | SNOW
        )
    }

    /// HUD için kısa Türkçe malzeme etiketi (ASCII büyük harf).
    pub const fn tr_label(mat: u8) -> &'static str {
        match mat {
            GRASS | LIGHT_GRASS | MOSS_TURF | SAVANNA_GRASS | TAIGA_GRASS | JUNGLE_GRASS => "CIMEN",
            DIRT | TUNDRA_GROUND => "TOPRAK",
            STONE | MOSS_STONE => "TAS",
            BASALT => "BAZALT",
            RED_SANDSTONE => "KUMTASI",
            SAND | VOLCANIC_SAND => "KUM",
            WET_GRAVEL => "CAKIL",
            SNOW => "KAR",
            ICE_CORE | PACKED_ICE => "BUZ",
            WOOD | BIRCH_WOOD | PINE_WOOD => "ODUN",
            LEAVES | BIRCH_LEAVES | AUTUMN_LEAVES | CHERRY_LEAVES | PINE_LEAVES => "YAPRAK",
            CRYSTAL => "AYNA",
            PRISM => "PRIZMA",
            CAMPFIRE_EMBER => "ISIK",
            WATER => "SU",
            _ => "BLOK",
        }
    }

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
            LIGHT_GRASS => "LIGHT_GRASS",
            RED_FLOWER => "RED_FLOWER",
            YELLOW_FLOWER => "YELLOW_FLOWER",
            PURPLE_FLOWER => "PURPLE_FLOWER",
            REED_LILY => "REED_LILY",
            MOSS_TURF => "MOSS_TURF",
            VOLCANIC_SAND => "VOLCANIC_SAND",
            WET_GRAVEL => "WET_GRAVEL",
            BIRCH_WOOD => "BIRCH_WOOD",
            BIRCH_LEAVES => "BIRCH_LEAVES",
            AUTUMN_LEAVES => "AUTUMN_LEAVES",
            MOSS_STONE => "MOSS_STONE",
            MUSHROOM_CAP => "MUSHROOM_CAP",
            CAMPFIRE_EMBER => "CAMPFIRE_EMBER",
            SAVANNA_GRASS => "SAVANNA_GRASS",
            TAIGA_GRASS => "TAIGA_GRASS",
            TUNDRA_GROUND => "TUNDRA_GROUND",
            JUNGLE_GRASS => "JUNGLE_GRASS",
            RED_SANDSTONE => "RED_SANDSTONE",
            CACTUS => "CACTUS",
            ICE_CORE => "ICE_CORE",
            PACKED_ICE => "PACKED_ICE",
            CHERRY_LEAVES => "CHERRY_LEAVES",
            PRISM => "PRISM",
            PINE_WOOD => "PINE_WOOD",
            PINE_LEAVES => "PINE_LEAVES",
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
