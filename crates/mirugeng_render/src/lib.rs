//! Mirugeng Vulkan 1.3 donanım katmanı ve kamera yardımcıları.
//!
//! 12.5 cm hibrit micro-voxel mesh işlem hattını (`mesh_pipeline`), GPU-Instanced bitki örtüsünü (`flora`),
//! Vulkan 1.3 RHI altyapısını (`context`), bitmap Debug HUD katmanını (`hud`) ve 3B kamera/ışık yapılarını (`camera_3d`) içerir.

pub mod block_textures;
pub mod camera_3d;
pub mod context;
pub mod flora;
pub mod hud;
pub mod mesh_pipeline;
pub mod sprite_extrude;
pub mod vox_loader;

pub use camera_3d::{AmbientLight, Camera3D, DirectionalLight};
pub use context::{Swapchain, VulkanContext, FRAMES_IN_FLIGHT};
pub use hud::{
    DebugHudCanvas, HUD_BG, HUD_BORDER, HUD_CYAN, HUD_GOLD, HUD_GREEN, HUD_HEADER, HUD_HEIGHT,
    HUD_ICON_BARK, HUD_ICON_BASALT, HUD_ICON_CRYSTAL, HUD_ICON_EMERALD, HUD_ICON_FLAME,
    HUD_ICON_GRASS, HUD_ICON_SAND, HUD_ICON_SNOW, HUD_ICON_STEEL, HUD_ICON_STONE,
    HUD_ICON_STONE_DARK, HUD_ICON_WOOD, HUD_ICON_YELLOW, HUD_INPUT_BG, HUD_MUTED, HUD_RED,
    HUD_WHITE, HUD_WIDTH, MAP_DEEP_OCEAN, MAP_DESERT, MAP_FAULT_ORANGE, MAP_FAULT_RED, MAP_GRID,
    MAP_MOUNTAIN, MAP_PLATE_CONT, MAP_PLATE_OCEAN, MAP_POLAR_SNOW, MAP_PURPLE, MAP_RAINFOREST,
    MAP_RED_CANYON, MAP_RIFT_CYAN, MAP_SAVANNA, MAP_SEA_ICE, MAP_SHALLOW_OCEAN, MAP_TAIGA,
    MAP_TEMPERATE, MAP_TROPICAL_REEF, MAP_TUNDRA,
};
pub use mesh_pipeline::{
    ChunkDrawRecord, DynamicChunkUpload, MeshFrameStats, MeshSceneUniforms, RenderDebugConfig,
    VoxelMeshPipeline, GI_CELL_M, GI_DIM_XZ, GI_DIM_Y, GI_VOXEL_COUNT, MAX_POINT_LIGHTS,
    SHADOW_MAP_RES,
};
