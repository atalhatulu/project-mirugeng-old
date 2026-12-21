//! Mirugeng 0.4 — Sonsuz Akışlı Binary Greedy-Meshed Micro-Voxel Motoru.
//!
//! Modüller:
//! - [`player`]: yürüme, 3B çarpışma, klasik uçuş (`FLY`), Elytra süzülme (`GLIDE`) ve `Z` zoom
//! - [`ui_menu`]: `Esc` ayarlar menüsü ve Debug HUD çizimi
//! - [`world_gen`]: paralel başlangıç arazi üretimi ve texel-hizalı 2-kademeli CSM matrisleri

mod app_input;
mod app_render;
mod app_ui;
mod app_world;
mod audio;
mod build_mode;
mod catalog;
mod chat;
mod crafting;
mod damage;
mod gameplay_hud;
mod inventory;
mod mining;
mod flora_physics;
mod gi_sync;
mod physics;
mod island_trees;
mod player;
mod space_trees;
mod spawn;
mod ui_menu;
mod save_system;
mod weather;
mod world_gen;

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Instant;

use glam::{DVec3, Mat4, Vec3};
use mirugeng_render::{DebugHudCanvas, MeshFrameStats, VoxelMeshPipeline, VulkanContext};
use mirugeng_voxel::{
    parse_world_seed, sample_landscape_height_m, ChunkKey, EditableMicroWorld,
    InfiniteChunkStreamer, VoxelVertex, DEFAULT_WORLD_SEED, LANDSCAPE_WATER_Y_M,
};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition};
use winit::event::{DeviceEvent, DeviceId, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::KeyCode;
use winit::window::{CursorGrabMode, Window, WindowId};

use player::PlayerController;
use spawn::{ensure_safe_spawn_above_world, find_scenic_spawn};
use weather::WeatherSystem;
use world_gen::{build_landscape_parallel, BuiltLandscape};

const DOUBLE_TAP_WINDOW_SECS: f32 = 0.30;
/// Karakterin vurma/kazma menzili (m).
pub(crate) const PLAYER_HIT_REACH_M: f64 = 3.0;
// KRİTİK: `ctx`, `window` yok edilmeden önce düşmelidir (Wayland/X11).
pub(crate) struct RenderState {
    pub(crate) pipeline: VoxelMeshPipeline,
    pub(crate) ctx: VulkanContext,
    pub(crate) window: Arc<Window>,
}

impl Drop for RenderState {
    fn drop(&mut self) {
        self.pipeline.destroy(&self.ctx);
    }
}

pub(crate) struct MirugengApp {
    pub(crate) seed: u64,
    pub(crate) world: EditableMicroWorld,
    pub(crate) streamer: InfiniteChunkStreamer,
    pub(crate) covered_parents: std::sync::Arc<HashSet<ChunkKey>>,
    /// Kazı/sürtme sırasında anlık FPS drop yememek için ertelenen üst LOD (1..4) remesh kuyruğu.
    pub(crate) pending_coarse_lod0: HashSet<(i32, i32, i32)>,
    pub(crate) pending_coarse_tasks: Vec<(u8, i32, i32, i32)>,
    pub(crate) pending_cluster_extracts:
        std::collections::HashMap<u64, (mirugeng_voxel::editable_world::PendingClusterExtract, f32)>,
    pub(crate) next_cluster_job_id: u64,
    pub(crate) pending_gpu_chunk_uploads: std::collections::VecDeque<(
        ChunkKey,
        [f32; 3],
        f32,
        mirugeng_voxel::GreedyChunkMesh,
    )>,
    pub(crate) coarse_remesh_timer: f32,
    pub(crate) gi_emissive_cd: f32,
    pub(crate) rt_pending_dirty: bool,
    pub(crate) gi_nearby_trees: Vec<mirugeng_voxel::editable_world::RtFloraProxy>,
    pub(crate) gi_trees_eye: Option<Vec3>,
    pub(crate) gi_trees_count: usize,
    pub(crate) stream_pending: usize,
    pub(crate) initial_landscape: Option<BuiltLandscape>,
    pub(crate) last_stats: MeshFrameStats,
    pub(crate) render: Option<RenderState>,
    pub(crate) hud_canvas: DebugHudCanvas,
    pub(crate) sys_mon: crate::app_ui::SystemMonitor,
    pub(crate) show_hud: bool,
    pub(crate) wireframe: bool,
    pub(crate) debug_lod_colors: bool,
    pub(crate) random_face_colors: bool,
    pub(crate) show_chunk_borders: bool,
    pub(crate) show_weight_heatmap: bool,
    /// Bitki/çimen yumuşak (thin-foliage) shader modu (devre dışı; oynanış odaklı keskin görünüm).
    pub(crate) foliage_soft: bool,
    pub(crate) view_mode: u8,
    pub(crate) shadows_enabled: bool,
    pub(crate) cloud_mode: u32,
    pub(crate) cloud_min_y: f32,
    pub(crate) cloud_max_y: f32,
    pub(crate) cloud_coverage: f32,
    pub(crate) hiz_cull_enabled: bool,
    pub(crate) cirrus_enabled: bool,
    pub(crate) trees_enabled: bool,
    pub(crate) plants_enabled: bool,
    pub(crate) props_enabled: bool,
    pub(crate) creatures_enabled: bool,
    pub(crate) water_enabled: bool,
    pub(crate) lod_quality: u8,
    pub(crate) render_chunks: u16,
    pub(crate) menu_tab: u8,
    pub(crate) fog_density_mult: f32,
    pub(crate) forest_mist_mult: f32,
    pub(crate) chunk_drain_per_frame: usize,
    pub(crate) forward_shift_ratio: f32,
    pub(crate) fps_cap: u32,
    pub(crate) frozen_cull_vp: Option<(Mat4, DVec3)>,
    pub(crate) last_vp: Mat4,
    pub(crate) menu_open: bool,
    pub(crate) menu_dirty: bool,
    pub(crate) cursor_pos: (f32, f32),
    pub(crate) hovered_menu_idx: Option<usize>,
    pub(crate) weather: WeatherSystem,
    pub(crate) audio: audio::AudioSystem,
    pub(crate) prev_in_water: bool,
    pub(crate) prev_grounded: bool,
    pub(crate) prev_bob_step: i32,
    pub(crate) player: PlayerController,
    pub(crate) pressed_keys: HashSet<KeyCode>,
    pub(crate) last_space_press: Option<Instant>,
    pub(crate) right_mouse_looking: bool,
    pub(crate) cursor_locked: bool,
    pub(crate) saw_raw_motion: bool,
    pub(crate) ignore_next_warp: bool,
    pub(crate) sun_angle: f32,
    pub(crate) auto_sun: bool,
    pub(crate) time_scale: f32,
    pub(crate) world_time: f32,
    pub(crate) start_time: Instant,
    pub(crate) last_frame_time: Instant,
    pub(crate) fps_timer: Instant,
    pub(crate) fps_frames: u32,
    pub(crate) current_fps: f32,
    pub(crate) fps_history: [f32; 96],
    pub(crate) fps_hist_idx: usize,
    pub(crate) current_frame_ms: f32,
    pub(crate) hud_timer: Instant,
    pub(crate) total_frames: u64,
    pub(crate) max_frames: Option<u64>,
    pub(crate) screenshot_path: Option<String>,
    pub(crate) flora_lists: Box<[Vec<mirugeng_render::flora::FloraInstance>; mirugeng_render::flora::FLORA_SPECIES_COUNT]>,
    pub(crate) static_flora_colliders: flora_physics::StaticFloraColliders,
    pub(crate) debris: physics::DebrisSystem,
    pub(crate) carve_size_idx: usize,
    pub(crate) carve_sphere_mode: bool,
    pub(crate) mining: mining::MiningState,
    pub(crate) windowed_mode: bool,
    pub(crate) window_res_idx: usize,
    pub(crate) inspected_body_info: Option<(usize, f32, u8)>,
    pub(crate) tool_mode: build_mode::ToolMode,
    pub(crate) mode_wheel: build_mode::ModeWheelState,
    pub(crate) mouse_left_held: bool,
    pub(crate) mouse_right_held: bool,
    pub(crate) build: build_mode::BuildState,
    pub(crate) build_preview_extents: Option<Vec3>,
    pub(crate) build_snapped: bool,
    pub(crate) build_over_limit: bool,
    pub(crate) build_preview_cost_units: u32,
    pub(crate) build_preview_stock_units: u32,
    pub(crate) build_preview_insufficient: bool,
    pub(crate) build_preview_overlaps_player: bool,
    pub(crate) inventory: inventory::InventoryState,
    pub(crate) game_mode: chat::GameMode,
    pub(crate) chat: chat::ChatState,
    pub(crate) vitals: gameplay_hud::SurvivalVitals,
    pub(crate) toasts: gameplay_hud::ToastQueue,
    pub(crate) minimap: gameplay_hud::MinimapCache,
    pub(crate) pending_voxel_damages: Vec<damage::PendingVoxelDamage>,
    pub(crate) tree_chop: Option<damage::TreeChopState>,
    pub(crate) log_chop: Option<damage::LogChopState>,
    pub(crate) standing_tree_bodies: std::collections::HashMap<i32, damage::StandingTreeInfo>,
    pub(crate) gi_occ_buf: Vec<u8>,
    pub(crate) gi_last_origin: Option<Vec3>,
    pub(crate) gi_dirty: bool,
    pub(crate) gi_sync_cd: f32,
    pub(crate) gi_last_sun_y: f32,
    pub(crate) gi_last_lod0_gen: u64,
    /// `0 = KAPALI, 1 = DUSUK, 2 = ORTA, 3 = YUKSEK`
    pub(crate) gi_quality: u8,
    /// Emissive ışık kürelerinden çıkarılan yönlü nokta ışık önbelleği: `(world_pos, radius_m, intensity, occ_6dir)`
    pub(crate) cached_emissive_lights: Vec<(Vec3, f32, f32, [f32; 6])>,
    pub(crate) placed_torches: Vec<build_mode::PlacedTorch>,
    pub(crate) torch_fx_accum: f32,
    /// En son bakılan / yakındaki aktif planar ayna yüzeyi: `(plane_world_pos, plane_normal)`
    pub(crate) last_mirror_plane: Option<(glam::DVec3, Vec3)>,
    pub(crate) rt_grid_buf: Vec<u32>,
    pub(crate) rt_pool_buf: Vec<u32>,
    pub(crate) rt_last_origin: Option<Vec3>,
    pub(crate) fsr_mode: u8,
    pub(crate) bloom_enabled: bool,
    pub(crate) god_rays_enabled: bool,
    pub(crate) auto_exposure_enabled: bool,
    pub(crate) mirror_bounces: u32,
    pub(crate) path_tracing: bool,
}

pub(crate) const CARVE_BOX_SIZES_M: [f32; 10] = [0.0625, 0.125, 0.25, 0.50, 1.00, 1.50, 2.00, 3.00, 4.00, 5.00];
pub(crate) const WINDOW_RESOLUTIONS: [(u32, u32, &str); 3] = [
    (1920, 1080, "1080P (1920X1080)"),
    (1280, 720, "720P (1280X720)"),
    (854, 480, "480P (854X480)"),
];

impl MirugengApp {
    fn new() -> Self {
        let max_frames = std::env::var("MIRUGENG_MAX_FRAMES")
            .ok()
            .and_then(|v| v.parse::<u64>().ok());
        let screenshot_path = std::env::var("MIRUGENG_SCREENSHOT").ok();
        let save_data = if save_system::autosave_enabled() {
            match save_system::load_save_file() {
                Ok(s) => s,
                Err(e) => {
                    eprintln!("[Mirugeng] Kayit okunamadi, yeni dunya aciliyor: {e}");
                    None
                }
            }
        } else {
            None
        };
        let wireframe = std::env::var("MIRUGENG_WIREFRAME").is_ok();
        let random_face_colors = std::env::var("MIRUGENG_RANDOM_COLORS").is_ok();
        let far_fly = std::env::var("MIRUGENG_FAR_FLY").is_ok();
        let window_res_idx = match std::env::var("MIRUGENG_RES")
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase()
            .as_str()
        {
            "1080p" | "1080" => 0,
            "480p" | "480" => 2,
            _ => 1, // Varsayilan: 720p (1280x720)
        };
        let windowed_mode = std::env::var("MIRUGENG_FULLSCREEN").is_err();
        let seed = if let Some(s) = &save_data {
            s.seed
        } else {
            match std::env::var("MIRUGENG_SEED") {
                Ok(raw) if !raw.trim().is_empty() && !raw.trim().eq_ignore_ascii_case("random") => {
                    parse_world_seed(&raw)
                }
                _ => {
                    let mut z = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_nanos() as u64)
                        .unwrap_or(DEFAULT_WORLD_SEED);
                    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
                    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
                    z = z ^ (z >> 31);
                    100_000_000 + (z % 900_000_000)
                }
            }
        };

        let (scenic_feet, scenic_target) = find_scenic_spawn(seed);
        let (spawn_x, spawn_z) = if far_fly {
            (600.0f32, -450.0f32)
        } else {
            (scenic_feet.x, scenic_feet.z)
        };
        let spawn_y =
            sample_landscape_height_m(spawn_x, spawn_z, seed).max(LANDSCAPE_WATER_Y_M + 1.5);
        let mut feet = if far_fly {
            Vec3::new(spawn_x, spawn_y + 28.0, spawn_z)
        } else {
            scenic_feet
        };
        if let Some(s) = &save_data {
            feet = s.feet.as_vec3();
        }

        let t0 = Instant::now();
        let mut built = build_landscape_parallel(seed, feet);
        let near_chunks = std::mem::take(&mut built.near_chunks);
        let initial_keys = std::mem::take(&mut built.initial_keys);
        let mut world = EditableMicroWorld::new_from_chunks(seed, near_chunks);
        if !far_fly && save_data.is_none() {
            feet = ensure_safe_spawn_above_world(&world, feet);
        }
        let mut startup_uploads: std::collections::VecDeque<(
            ChunkKey,
            [f32; 3],
            f32,
            mirugeng_voxel::GreedyChunkMesh,
        )> = std::collections::VecDeque::new();
        let mut loaded_edited_keys: Vec<(i32, i32, i32)> = Vec::new();
        if let Some(s) = &save_data {
            loaded_edited_keys = s
                .deltas
                .iter()
                .filter(|(_, entries)| !entries.is_empty())
                .map(|&(k, _)| k)
                .collect();
            for (key, origin, mesh) in world.import_deltas(s.deltas.clone()) {
                startup_uploads.push_back((key, origin, mirugeng_voxel::MICRO_VOXEL_M, mesh));
            }
        }
        let saved_inventory = save_data
            .as_ref()
            .map(|s| s.inventory.clone())
            .unwrap_or_else(inventory::InventoryState::empty);
        let mut streamer = InfiniteChunkStreamer::new(seed, initial_keys);
        streamer.set_render_chunks(256);
        streamer.register_edited_lod0_chunks(&loaded_edited_keys);
        save_system::collect_loaded_edited_uploads(
            &mut world,
            &streamer,
            &loaded_edited_keys,
            &mut startup_uploads,
        );
        let gen_ms = t0.elapsed().as_secs_f32() * 1000.0;
        let vram_bytes = built.vertices.len() * std::mem::size_of::<VoxelVertex>()
            + built.indices.len() * std::mem::size_of::<u32>();
        let vram_mb = vram_bytes as f32 / (1024.0 * 1024.0);
        let greedy_ratio =
            built.total_naive_quads as f32 / built.total_greedy_quads.max(1) as f32;

        println!(
            "[Mirugeng 0.4] Sonsuz Akisli Greedy Micro-Voxel Motoru hazir ({:.0} ms, SEED: {}): {} chunk, {}K greedy quad ({:.1}x sikistirma), {:.1} MB VRAM.",
            gen_ms,
            seed,
            built.chunks.len(),
            built.total_greedy_quads / 1000,
            greedy_ratio,
            vram_mb,
        );
        println!(
            "[Mirugeng 0.4] Kontroller: Esc = Ayarlar Menusu | G = Suzul | 2x Space = Ucus | Z = Zoom | T = Gun/Gece | P = Path Tracing | Sag Tik = Blok Al | Q+Fare = Tutulan Blogu Dondur"
        );

        let target = if far_fly {
            Vec3::new(spawn_x + 90.0, spawn_y + 20.0, spawn_z - 120.0)
        } else {
            scenic_target
        };
        let mut player = PlayerController::new(feet, target);
        player.fly_mode = wireframe || far_fly;

        let now = Instant::now();
        let mut app = Self {
            seed,
            world,
            streamer,
            covered_parents: std::sync::Arc::new(HashSet::new()),
            pending_coarse_lod0: HashSet::new(),
            pending_coarse_tasks: Vec::new(),
            pending_cluster_extracts: std::collections::HashMap::new(),
            next_cluster_job_id: 1,
            pending_gpu_chunk_uploads: startup_uploads,
            coarse_remesh_timer: 0.0,
            gi_emissive_cd: 0.0,
            rt_pending_dirty: false,
            gi_nearby_trees: Vec::new(),
            gi_trees_eye: None,
            gi_trees_count: usize::MAX,
            stream_pending: 0,
            initial_landscape: Some(built),
            last_stats: MeshFrameStats::default(),
            render: None,
            hud_canvas: DebugHudCanvas::new(),
            sys_mon: crate::app_ui::SystemMonitor::new(),
            show_hud: true,
            wireframe,
            debug_lod_colors: false,
            random_face_colors,
            show_chunk_borders: false,
            show_weight_heatmap: false,
            foliage_soft: false,
            view_mode: 0,
            shadows_enabled: true,
            cloud_mode: 2, // Her şey tek MAX profilde (F5 ile Açık/Kapalı)
            cloud_min_y: 255.0,
            cloud_max_y: 660.0,
            cloud_coverage: 0.46,
            hiz_cull_enabled: true,
            cirrus_enabled: false,
            trees_enabled: true,      // 2 km Ada GPU-instanced 3-LOD orman agaclari
            plants_enabled: true,
            props_enabled: true,
            creatures_enabled: false,
            water_enabled: true,
            lod_quality: 2, // Varsayilan YUKSEK (2 km Ada, 12.5 cm .. 1.0 m)
            render_chunks: 256,
            menu_tab: 0,
            fog_density_mult: 1.0,
            forest_mist_mult: 1.0,
            chunk_drain_per_frame: 12,
            forward_shift_ratio: 0.0, // Simetrik kamera merkezi: saga sola donuste 0 chunk evict / 0 FPS dususu!
            fps_cap: 0, // Varsayilan sinirsiz MAX FPS (F6 ile 60 / 120 / MAX degistirilebilir)
            frozen_cull_vp: None,
            last_vp: Mat4::IDENTITY,
            menu_open: false,
            menu_dirty: true,
            cursor_pos: (0.0, 0.0),
            hovered_menu_idx: None,
            weather: WeatherSystem::default(),
            audio: audio::AudioSystem::new(),
            prev_in_water: false,
            prev_grounded: true,
            prev_bob_step: 0,
            player,
            pressed_keys: HashSet::new(),
            last_space_press: None,
            right_mouse_looking: false,
            cursor_locked: false,
            saw_raw_motion: false,
            ignore_next_warp: false,
            sun_angle: std::env::var("MIRUGENG_HOUR")
                .ok()
                .and_then(|v| v.parse::<f32>().ok())
                .map(|hr| (((hr - 6.0).rem_euclid(24.0)) / 24.0) * std::f32::consts::TAU)
                .unwrap_or(0.26),
            auto_sun: true,
            time_scale: 1.0,
            world_time: 0.0,
            start_time: now,
            last_frame_time: now,
            fps_timer: now,
            fps_frames: 0,
            current_fps: 0.0,
            fps_history: [60.0; 96],
            fps_hist_idx: 0,
            current_frame_ms: 0.0,
            hud_timer: now,
            total_frames: 0,
            max_frames,
            screenshot_path,
            flora_lists: Box::new(std::array::from_fn(|_| Vec::new())),
            static_flora_colliders: flora_physics::StaticFloraColliders::new(),
            debris: physics::DebrisSystem::new(seed),
            carve_size_idx: crate::mining::SURVIVAL_MAX_CARVE_IDX, // Varsayılan: 0.50 m (Survival max; Creative'de 5.00 m'ye kadar)
            carve_sphere_mode: true, // Varsayılan: Voksel Küre (B ile Küp/Küre geçişi)
            mining: mining::MiningState::default(),
            windowed_mode,
            window_res_idx,
            inspected_body_info: None,
            tool_mode: build_mode::ToolMode::DestroyPhysics,
            mode_wheel: build_mode::ModeWheelState::default(),
            mouse_left_held: false,
            mouse_right_held: false,
            build: build_mode::BuildState::default(),
            build_preview_extents: None,
            build_snapped: false,
            build_over_limit: false,
            build_preview_cost_units: 0,
            build_preview_stock_units: 0,
            build_preview_insufficient: false,
            build_preview_overlaps_player: false,
            inventory: saved_inventory,
            game_mode: chat::GameMode::Survival,
            chat: chat::ChatState::default(),
            vitals: gameplay_hud::SurvivalVitals::default(),
            toasts: gameplay_hud::ToastQueue::new(),
            minimap: gameplay_hud::MinimapCache::new(),
            pending_voxel_damages: Vec::new(),
            tree_chop: None,
            log_chop: None,
            standing_tree_bodies: std::collections::HashMap::new(),
            gi_occ_buf: vec![0u8; mirugeng_render::GI_VOXEL_COUNT],
            gi_last_origin: None,
            gi_dirty: true,
            gi_sync_cd: 0.0,
            gi_last_sun_y: -99.0,
            gi_last_lod0_gen: 0,
            gi_quality: 2, // Varsayılan: ORTA (4.5m kayma, 10 adım)
            cached_emissive_lights: Vec::new(),
            placed_torches: Vec::new(),
            torch_fx_accum: 0.0,
            last_mirror_plane: None,
            rt_grid_buf: vec![0u32; mirugeng_voxel::editable_world::RT_GRID_COUNT],
            rt_pool_buf: Vec::with_capacity(65536),
            rt_last_origin: None,
            fsr_mode: 0,
            bloom_enabled: true,
            god_rays_enabled: true,
            auto_exposure_enabled: true,
            mirror_bounces: 4,
            path_tracing: false,
        };
        if let Some(s) = save_data {
            app.player.feet_pos = s.feet;
            app.player.yaw = s.yaw;
            app.player.pitch = s.pitch;
            app.player.vel_y = 0.0;
            app.player.grounded = false;
            app.game_mode = s.game_mode;
            app.sun_angle = s.sun_angle;
            app.auto_sun = s.auto_sun;
            app.time_scale = s.time_scale;
            app.world_time = s.world_time;
            app.vitals.reset(s.sun_angle);
            app.vitals.health = s.health;
            app.vitals.energy = s.energy;
            app.vitals.hunger = s.hunger;
            app.vitals.thirst = s.thirst;
            app.vitals.day_count = s.day_count.max(1);
            app.weather.mode = save_system::weather_mode_from_u8(s.weather_mode);
            app.inventory.open = false;
            app.inventory.ui_tab = 0;
            app.inventory.hover_slot = None;
            app.inventory.craft_hover = None;
            app.inventory.cursor_stack = None;
            app.apply_active_hotbar_item();
            println!("[Mirugeng] Kayit yuklendi: SEED {} ({} degisiklik).", s.seed, app.world.export_deltas().len());
        } else {
            println!("[Mirugeng] Yeni dunya olusturuldu (henuz kaydedilmedi; Esc > KAYIT).");
        }
        app
    }

    pub(crate) fn apply_window_mode(&mut self) {
        if let Some(st) = self.render.as_mut() {
            if self.windowed_mode {
                st.window.set_fullscreen(None);
                let (w, h, _) = WINDOW_RESOLUTIONS[self.window_res_idx.min(WINDOW_RESOLUTIONS.len() - 1)];
                let _ = st.window.request_inner_size(LogicalSize::new(w, h));
            } else {
                st.window
                    .set_fullscreen(Some(winit::window::Fullscreen::Borderless(None)));
            }
            st.ctx.resized = true;
        }
    }

    pub(crate) fn max_carve_size_idx(&self) -> usize {
        if self.game_mode == crate::chat::GameMode::Creative {
            CARVE_BOX_SIZES_M.len() - 1
        } else {
            let base = match self.inventory.active_stack().map(|s| s.item) {
                Some(crate::catalog::ITEM_STONE_SHOVEL) => 5, // 1.50 m geniş kazı
                Some(crate::catalog::ITEM_WOOD_SHOVEL) => 4,  // 1.00 m geniş kazı
                _ => crate::mining::SURVIVAL_MAX_CARVE_IDX,   // 0.50 m
            };
            base.min(CARVE_BOX_SIZES_M.len() - 1)
        }
    }

    pub(crate) fn carve_size_m(&self) -> f32 {
        CARVE_BOX_SIZES_M[self.carve_size_idx.min(self.max_carve_size_idx())]
    }

    /// Normal modda sol tık kırma alanı: fare tekerleğiyle 1 voksel (6.25 cm) .. 5.00 m arası ayarlanır.
    pub(crate) fn mining_carve_size_m(&self) -> f32 {
        self.carve_size_m()
    }

    pub(crate) fn set_cursor_lock(&mut self, lock: bool) {
        if !lock {
            self.mining.held = false;
            self.mining.timer = 0.0;
            self.mining.target_center = None;
        }
        let Some(state) = self.render.as_ref() else {
            return;
        };
        if lock == self.cursor_locked {
            return;
        }
        if lock {
            let locked_ok = state
                .window
                .set_cursor_grab(CursorGrabMode::Locked)
                .or_else(|_| state.window.set_cursor_grab(CursorGrabMode::Confined))
                .is_ok();
            state.window.set_cursor_visible(false);
            let size = state.window.inner_size();
            let center = PhysicalPosition::new(size.width as f64 * 0.5, size.height as f64 * 0.5);
            self.ignore_next_warp = true;
            let _ = state.window.set_cursor_position(center);
            self.cursor_locked = true;
            if !locked_ok {
                self.saw_raw_motion = false;
            }
        } else {
            let _ = state.window.set_cursor_grab(CursorGrabMode::None);
            state.window.set_cursor_visible(true);
            self.cursor_locked = false;
        }
    }

    pub(crate) fn sun_direction(&self) -> Vec3 {
        let elev = self.sun_angle.sin();
        let horiz = self.sun_angle.cos();
        Vec3::new(horiz * 0.86, elev * 0.84, -horiz * 0.51).normalize()
    }

    pub(crate) fn sun_phase_label(&self) -> &'static str {
        let sy = self.sun_direction().y;
        if sy > 0.45 {
            "OGLE"
        } else if sy > 0.05 {
            "GUN BATIMI"
        } else if sy > -0.15 {
            "ALACAKARANLIK"
        } else {
            "GECE"
        }
    }
}

impl ApplicationHandler for MirugengApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.render.is_some() {
            return;
        }
        let (init_w, init_h, _) =
            WINDOW_RESOLUTIONS[self.window_res_idx.min(WINDOW_RESOLUTIONS.len() - 1)];
        let mut attrs = Window::default_attributes()
            .with_title("Mirugeng 0.4 — Greedy-Meshed Micro-Voxel Engine (Vulkan 1.3)")
            .with_inner_size(LogicalSize::new(init_w, init_h));
        if !self.windowed_mode {
            attrs = attrs.with_fullscreen(Some(winit::window::Fullscreen::Borderless(None)));
        }

        let window = Arc::new(
            event_loop
                .create_window(attrs)
                .expect("Pencere olusturulamadi"),
        );
        let size = window.inner_size();
        let ctx = VulkanContext::new(window.as_ref(), size.width, size.height)
            .expect("VulkanContext baslatilamadi");

        let built = self
            .initial_landscape
            .take()
            .expect("Landscape zaten yuklendi");
        let mut pipeline = VoxelMeshPipeline::new(
            &ctx,
            bytemuck::cast_slice(&built.vertices),
            bytemuck::cast_slice(&built.indices),
            built.chunks,
        )
        .expect("VoxelMeshPipeline olusturulamadi");
        // Space Colonization + Pipe Model: 10 benzersiz ada ağacı varyasyonu × 3 LOD (12.5/30/65 cm)
        if self.trees_enabled {
            let t_tree = Instant::now();
            let atlas = space_trees::bake_space_colonization_atlas();
            pipeline
                .set_extra_flora_tree_meshes(&ctx, &atlas.vertices, &atlas.indices, &atlas.ranges)
                .expect("Space Colonization agac LOD atlasi yuklenemedi");
            let (tree_lists, tree_count) =
                island_trees::generate_island_trees(self.seed, self.player.feet_position_f32());
            pipeline.update_static_flora_instances(DVec3::ZERO, &tree_lists);
            *self.flora_lists = tree_lists;
            self.static_flora_colliders
                .rebuild(self.flora_lists.as_slice());
            let atlas_tris_k = atlas.indices.len() / 3000;
            let atlas_mb = (atlas.vertices.len() * std::mem::size_of::<mirugeng_render::flora::FloraVertex>()
                + atlas.indices.len() * 4) as f32
                / (1024.0 * 1024.0);
            println!(
                "[Mirugeng] 2 km Ada ormani hazir: {} agac (10x3 LOD, {}K ucgen, {:.1} MB VRAM, {:.0} ms).",
                tree_count,
                atlas_tris_k,
                atlas_mb,
                t_tree.elapsed().as_secs_f32() * 1000.0
            );
        }

        self.render = Some(RenderState {
            pipeline,
            ctx,
            window,
        });
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: WindowId,
        event: WindowEvent,
    ) {
        self.handle_window_event(event_loop, event);
    }

    fn device_event(
        &mut self,
        _event_loop: &ActiveEventLoop,
        _device_id: DeviceId,
        event: DeviceEvent,
    ) {
        self.handle_device_event(event);
    }
    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(state) = self.render.as_ref() {
            state.window.request_redraw();
        }
    }
}

fn main() {
    let event_loop = EventLoop::new().expect("EventLoop olusturulamadi");
    event_loop.set_control_flow(ControlFlow::Poll);
    let mut app = MirugengApp::new();
    event_loop
        .run_app(&mut app)
        .expect("Uygulama dongusu hatayla sonlandi");
}
