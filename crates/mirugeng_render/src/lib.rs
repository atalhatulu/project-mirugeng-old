//! Mirugeng Vulkan 1.3 Minimal 1 km Ada Render Motoru.

pub mod context;
pub mod hud;
pub mod island_pipeline;

pub use context::{VulkanContext, FRAMES_IN_FLIGHT};
pub use hud::{
    DebugHudCanvas, HUD_BG, HUD_BORDER, HUD_CYAN, HUD_GOLD, HUD_GREEN, HUD_HEADER, HUD_HEIGHT,
    HUD_MUTED, HUD_RED, HUD_WHITE, HUD_WIDTH,
};
pub use island_pipeline::{ChunkUpload, FrameStats, IslandPipeline};
