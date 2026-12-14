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
mod console;
mod creatures;
mod drops;
mod inventory;
mod player;
mod spawn;
mod start_menu;
mod tree_harvest;
mod ui_menu;
mod weather;
mod world_gen;
mod world_save;

use std::collections::HashSet;
use std::sync::atomic::{AtomicU32, AtomicU8};
use std::sync::{mpsc::Receiver, Arc};
use std::time::Instant;

use glam::{DVec3, Mat4, Vec3};
use mirugeng_render::{DebugHudCanvas, MeshFrameStats, VoxelMeshPipeline, VulkanContext};
use mirugeng_voxel::{
    get_or_build_atlas, parse_world_seed, sample_landscape_height_m, ChunkKey, EditableMicroWorld,
    InfiniteChunkStreamer, VoxelVertex, DEFAULT_WORLD_SEED, LANDSCAPE_WATER_Y_M,
};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition};
use winit::event::{DeviceEvent, DeviceId, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::KeyCode;
use winit::window::{CursorGrabMode, Window, WindowId};

use player::PlayerController;
use spawn::{ensure_safe_spawn_above_world, find_scenic_spawn, next_random_seed};
use start_menu::{LandingHit, NewWorldField, StartScreen};
use weather::WeatherSystem;
use world_gen::{build_landscape_parallel, BuiltLandscape};
use world_save::{list_saved_worlds, SavedWorld};

const DOUBLE_TAP_WINDOW_SECS: f32 = 0.30;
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

pub(crate) struct WorldBuildResult {
    pub(crate) seed: u64,
    pub(crate) built: BuiltLandscape,
    pub(crate) atlas_gpu: Vec<[f32; 4]>,
    pub(crate) spawn_override: Option<(Vec3, f32, f32)>,
    pub(crate) elapsed_ms: f32,
}

pub(crate) struct PendingWorldLoad {
    pub(crate) seed: u64,
    pub(crate) save_after_load: bool,
    pub(crate) stage: Arc<AtomicU8>,
    pub(crate) done_chunks: Arc<AtomicU32>,
    pub(crate) total_chunks: Arc<AtomicU32>,
    pub(crate) rx: Receiver<WorldBuildResult>,
}

pub(crate) struct MirugengApp {
    pub(crate) seed: u64,
    pub(crate) world: EditableMicroWorld,
    pub(crate) streamer: InfiniteChunkStreamer,
    pub(crate) covered_parents: HashSet<ChunkKey>,
    pub(crate) stream_loaded: usize,
    pub(crate) stream_pending: usize,
    pub(crate) stream_vis_loaded: usize,
    pub(crate) stream_vis_pending: usize,
    pub(crate) stream_unseen_loaded: usize,
    pub(crate) stream_unseen_pending: usize,
    pub(crate) initial_landscape: Option<BuiltLandscape>,
    pub(crate) vram_mb: f32,
    pub(crate) greedy_ratio: f32,
    pub(crate) total_naive_quads: u64,
    pub(crate) total_greedy_quads: u64,
    pub(crate) last_stats: MeshFrameStats,
    pub(crate) render: Option<RenderState>,
    pub(crate) hud_canvas: DebugHudCanvas,
    pub(crate) sys_mon: crate::app_ui::SystemMonitor,
    pub(crate) show_hud: bool,
    pub(crate) profiler_open: bool,
    pub(crate) wireframe: bool,
    pub(crate) debug_lod_colors: bool,
    pub(crate) random_face_colors: bool,
    pub(crate) show_chunk_borders: bool,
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
    pub(crate) start_screen: Option<StartScreen>,
    pub(crate) world_name: String,
    pub(crate) world_slug: String,
    pub(crate) new_name_buf: String,
    pub(crate) new_seed_buf: String,
    pub(crate) new_world_cfg: mirugeng_voxel::WorldGenConfig,
    pub(crate) active_field: NewWorldField,
    pub(crate) saved_worlds: Vec<SavedWorld>,
    pub(crate) landing_target_xz: (f32, f32),
    pub(crate) hovered_landing: Option<LandingHit>,
    pub(crate) map_open: bool,
    pub(crate) map_dirty: bool,
    pub(crate) map_layer: u8,
    pub(crate) genesis_active: bool,
    pub(crate) genesis_timer: Instant,
    pub(crate) pending_world_rebuild: bool,
    pub(crate) pending_world_load: Option<PendingWorldLoad>,
    pub(crate) last_flora_key: Option<(i32, i32, u64, u8)>,
    pub(crate) flora_rx: Option<
        Receiver<(
            u64,
            DVec3,
            [Vec<mirugeng_voxel::flora_gen::FloraInstanceRaw>;
                mirugeng_render::flora::FLORA_SPECIES_COUNT],
        )>,
    >,
    pub(crate) cached_flora_anchor: DVec3,
    pub(crate) cached_base_flora: [Vec<mirugeng_render::flora::FloraInstance>;
        mirugeng_render::flora::FLORA_SPECIES_COUNT],
    pub(crate) merged_flora_scratch: [Vec<mirugeng_render::flora::FloraInstance>;
        mirugeng_render::flora::FLORA_SPECIES_COUNT],
    pub(crate) flora_static_dirty: bool,
    pub(crate) last_chopped_count: usize,
    pub(crate) creatures: creatures::CreatureSystem,
    pub(crate) trees: tree_harvest::TreeHarvestState,
    pub(crate) inventory: inventory::InventoryState,
    pub(crate) effects: drops::WorldEffects,
    pub(crate) last_vm_state: (Option<inventory::ItemKind>, bool),
    pub(crate) look_label: Option<(String, u8)>,
    pub(crate) console: console::ConsoleState,
    pub(crate) cursor_pos: (f32, f32),
    pub(crate) hovered_menu_idx: Option<usize>,
    pub(crate) weather: WeatherSystem,
    pub(crate) audio: audio::AudioSystem,
    pub(crate) prev_in_water: bool,
    pub(crate) prev_grounded: bool,
    pub(crate) prev_bob_step: i32,
    pub(crate) discovery_idx: usize,
    pub(crate) discovery_notice: Option<(String, Instant)>,
    pub(crate) player: PlayerController,
    pub(crate) pressed_keys: HashSet<KeyCode>,
    pub(crate) last_space_press: Option<Instant>,
    pub(crate) right_mouse_looking: bool,
    pub(crate) left_mouse_held: bool,
    pub(crate) hold_chop_cooldown: f32,
    pub(crate) cursor_locked: bool,
    pub(crate) saw_raw_motion: bool,
    pub(crate) ignore_next_warp: bool,
    pub(crate) sun_angle: f32,
    pub(crate) auto_sun: bool,
    pub(crate) world_time: f32,
    pub(crate) start_time: Instant,
    pub(crate) last_frame_time: Instant,
    pub(crate) fps_timer: Instant,
    pub(crate) fps_frames: u32,
    pub(crate) current_fps: f32,
    pub(crate) current_frame_ms: f32,
    pub(crate) hud_timer: Instant,
    pub(crate) total_frames: u64,
    pub(crate) max_frames: Option<u64>,
    pub(crate) screenshot_path: Option<String>,
}

impl MirugengApp {
    fn new() -> Self {
        let max_frames = std::env::var("MIRUGENG_MAX_FRAMES")
            .ok()
            .and_then(|v| v.parse::<u64>().ok());
        let screenshot_path = std::env::var("MIRUGENG_SCREENSHOT").ok();
        let wireframe = std::env::var("MIRUGENG_WIREFRAME").is_ok();
        let random_face_colors = std::env::var("MIRUGENG_RANDOM_COLORS").is_ok();
        let far_fly = std::env::var("MIRUGENG_FAR_FLY").is_ok();
        let orbit_test = std::env::var("MIRUGENG_ORBIT_TEST").is_ok();
        let mid_orbit_test = std::env::var("MIRUGENG_MID_ORBIT_TEST").is_ok();
        let seed = match std::env::var("MIRUGENG_SEED") {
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
        };

        let (scenic_feet, scenic_target) = find_scenic_spawn(seed);
        let (spawn_x, spawn_z) = if far_fly {
            (600.0f32, -450.0f32)
        } else {
            (scenic_feet.x, scenic_feet.z)
        };
        let spawn_y =
            sample_landscape_height_m(spawn_x, spawn_z, seed).max(LANDSCAPE_WATER_Y_M + 1.5);
        let mut feet = if orbit_test {
            Vec3::new(0.0, 2_600_000.0, 0.0)
        } else if mid_orbit_test {
            Vec3::new(0.0, 68_000.0, 0.0)
        } else if far_fly {
            Vec3::new(spawn_x, spawn_y + 28.0, spawn_z)
        } else {
            scenic_feet
        };

        let map_test = std::env::var("MIRUGENG_MAP_TEST").is_ok();
        let map_layer_env = std::env::var("MIRUGENG_MAP_LAYER")
            .ok()
            .and_then(|s| s.parse::<u8>().ok())
            .map(|v| v.min(3));
        let show_start_menu = std::env::var("MIRUGENG_MENU").is_ok();
        let start_screen = if show_start_menu
            && max_frames.is_none()
            && screenshot_path.is_none()
            && !orbit_test
            && !mid_orbit_test
            && !far_fly
            && !map_test
        {
            Some(StartScreen::Home)
        } else {
            None
        };
        if start_screen.is_some() {
            feet = Vec3::new(0.0, 68_000.0, 0.0);
        }
        let t0 = Instant::now();
        let mut built = if start_screen.is_none() {
            build_landscape_parallel(seed, feet)
        } else {
            BuiltLandscape {
                vertices: Vec::new(),
                indices: Vec::new(),
                chunks: Vec::new(),
                initial_keys: Vec::new(),
                near_chunks: std::collections::HashMap::new(),
                total_naive_quads: 0,
                total_greedy_quads: 0,
            }
        };
        let near_chunks = std::mem::take(&mut built.near_chunks);
        let initial_keys = std::mem::take(&mut built.initial_keys);
        let world = EditableMicroWorld::new_from_chunks(seed, near_chunks);
        if start_screen.is_none() && !far_fly && !orbit_test && !mid_orbit_test {
            feet = ensure_safe_spawn_above_world(&world, feet);
        }
        let mut streamer = InfiniteChunkStreamer::new(seed, initial_keys);
        streamer.set_render_chunks(256);
        let saved_worlds = list_saved_worlds();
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
            "[Mirugeng 0.4] Kontroller: Esc = Ayarlar Menusu | G = Suzul | 2x Space = Ucus | Z = Zoom | T = Gun/Gece"
        );

        let target = if orbit_test {
            Vec3::new(1_200_000.0, -400_000.0, -900_000.0)
        } else if mid_orbit_test || start_screen.is_some() {
            Vec3::new(140_000.0, 0.0, -140_000.0)
        } else if far_fly {
            Vec3::new(spawn_x + 90.0, spawn_y + 20.0, spawn_z - 120.0)
        } else {
            scenic_target
        };
        let mut player = PlayerController::new(feet, target);
        player.fly_mode = wireframe || far_fly || orbit_test || mid_orbit_test || start_screen.is_some();

        let genesis_active = false;
        let map_open = map_test;
        let map_layer = map_layer_env.unwrap_or(3);
        let now = Instant::now();
        Self {
            seed,
            world,
            streamer,
            covered_parents: HashSet::new(),
            stream_loaded: built.initial_keys.len(),
            stream_pending: 0,
            stream_vis_loaded: built.initial_keys.len(),
            stream_vis_pending: 0,
            stream_unseen_loaded: 0,
            stream_unseen_pending: 0,
            total_naive_quads: built.total_naive_quads,
            total_greedy_quads: built.total_greedy_quads,
            initial_landscape: Some(built),
            vram_mb,
            greedy_ratio,
            last_stats: MeshFrameStats::default(),
            render: None,
            hud_canvas: DebugHudCanvas::new(),
            sys_mon: crate::app_ui::SystemMonitor::new(),
            show_hud: true,
            profiler_open: false,
            wireframe,
            debug_lod_colors: false,
            random_face_colors,
            show_chunk_borders: false,
            view_mode: 0,
            shadows_enabled: true,
            cloud_mode: 0, // Sade 1 km Ada varsayilani (ESC -> BULUT'tan acilabilir)
            cloud_min_y: 335.0,
            cloud_max_y: 520.0,
            cloud_coverage: 0.56,
            hiz_cull_enabled: true,
            cirrus_enabled: false,
            trees_enabled: false,     // Agir sistemler baslangicta kapali (ESC -> DEBUG'dan tek tikla acilabilir)
            plants_enabled: false,
            props_enabled: false,
            creatures_enabled: false,
            water_enabled: true,
            lod_quality: 2, // Varsayilan YUKSEK (1 km Ada, 12.5 cm .. 1.0 m)
            render_chunks: 256,
            menu_tab: 0,
            fog_density_mult: 1.0,
            forest_mist_mult: 1.0,
            chunk_drain_per_frame: 12,
            forward_shift_ratio: 0.35,
            fps_cap: 0, // Sinirsiz (MAILBOX ile yirtilmasiz yuksek FPS)
            frozen_cull_vp: None,
            last_vp: Mat4::IDENTITY,
            menu_open: false,
            menu_dirty: true,
            start_screen,
            world_name: "MIRUGENG-1".to_string(),
            world_slug: "mirugeng-1".to_string(),
            new_name_buf: format!("MIRUGENG-{}", saved_worlds.len() + 1),
            new_seed_buf: String::new(),
            new_world_cfg: mirugeng_voxel::WorldGenConfig::default(),
            active_field: NewWorldField::Name,
            saved_worlds,
            landing_target_xz: (scenic_feet.x, scenic_feet.z),
            hovered_landing: None,
            map_open,
            map_dirty: true,
            map_layer,
            genesis_active,
            genesis_timer: now,
            pending_world_rebuild: false,
            pending_world_load: None,
            last_flora_key: None,
            flora_rx: None,
            cached_flora_anchor: DVec3::ZERO,
            cached_base_flora: std::array::from_fn(|_| Vec::new()),
            merged_flora_scratch: std::array::from_fn(|_| Vec::new()),
            flora_static_dirty: true,
            last_chopped_count: 0,
            creatures: creatures::CreatureSystem::new(seed),
            trees: tree_harvest::TreeHarvestState::new(),
            inventory: inventory::InventoryState::new(),
            effects: drops::WorldEffects::new(),
            last_vm_state: (None, false),
            look_label: None,
            console: console::ConsoleState::new(),
            cursor_pos: (0.0, 0.0),
            hovered_menu_idx: None,
            weather: WeatherSystem::default(),
            audio: audio::AudioSystem::new(),
            prev_in_water: false,
            prev_grounded: true,
            prev_bob_step: 0,
            discovery_idx: 0,
            discovery_notice: None,
            player,
            pressed_keys: HashSet::new(),
            last_space_press: None,
            right_mouse_looking: false,
            left_mouse_held: false,
            hold_chop_cooldown: 0.0,
            cursor_locked: false,
            saw_raw_motion: false,
            ignore_next_warp: false,
            sun_angle: 0.26,
            auto_sun: true,
            world_time: 0.0,
            start_time: now,
            last_frame_time: now,
            fps_timer: now,
            fps_frames: 0,
            current_fps: 0.0,
            current_frame_ms: 0.0,
            hud_timer: now,
            total_frames: 0,
            max_frames,
            screenshot_path,
        }
    }

    pub(crate) fn set_cursor_lock(&mut self, lock: bool) {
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
            self.left_mouse_held = false;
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

    fn next_random_seed(&self) -> u64 {
        next_random_seed(self.seed)
    }

}

impl ApplicationHandler for MirugengApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.render.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title("Mirugeng 0.4 — Greedy-Meshed Micro-Voxel Engine (Vulkan 1.3)")
            .with_inner_size(LogicalSize::new(1920, 1080))
            .with_fullscreen(Some(winit::window::Fullscreen::Borderless(None)));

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
        let atlas = get_or_build_atlas(self.seed);
        pipeline.update_planet_atlas(&atlas.to_gpu_rgba32f());
        // Bağımsız 7 tür × 3 atomik voksel LOD ağaç mesh atlasını yalnızca ağaçlar açıkken yükle
        if self.trees_enabled {
            let baked_trees = mirugeng_voxel::procedural_trees::bake_procedural_tree_lod_meshes();
            let tree_verts: Vec<mirugeng_render::flora::FloraVertex> = baked_trees
                .vertices
                .iter()
                .map(|v| mirugeng_render::flora::FloraVertex {
                    pos_wind: v.pos_wind,
                    norm_ao: v.norm_ao,
                    color_tint: v.color_tint,
                })
                .collect();
            let tree_ranges: [mirugeng_render::flora::FloraMeshRange;
                mirugeng_render::flora::TREE_ATLAS_SLOTS] = std::array::from_fn(|i| {
                let r = baked_trees.ranges[i];
                mirugeng_render::flora::FloraMeshRange {
                    index_offset: r.index_offset,
                    index_count: r.index_count,
                    vertex_offset: r.vertex_offset,
                }
            });
            pipeline
                .set_extra_flora_tree_meshes(&ctx, &tree_verts, &baked_trees.indices, &tree_ranges)
                .expect("Bagimsiz agac LOD atlasi yuklenemedi");
        }
        self.genesis_timer = Instant::now();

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
    app.apply_saved_settings();
    event_loop
        .run_app(&mut app)
        .expect("Uygulama dongusu hatayla sonlandi");
}
