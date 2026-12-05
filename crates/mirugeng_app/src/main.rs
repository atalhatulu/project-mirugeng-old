//! Mirugeng 0.4 — Sonsuz Akışlı Binary Greedy-Meshed Micro-Voxel Motoru.
//!
//! Modüller:
//! - [`player`]: yürüme, 3B çarpışma, klasik uçuş (`FLY`), Elytra süzülme (`GLIDE`) ve `Z` zoom
//! - [`ui_menu`]: `Esc` ayarlar menüsü ve Debug HUD çizimi
//! - [`world_gen`]: paralel başlangıç arazi üretimi ve texel-hizalı 2-kademeli CSM matrisleri

mod app_ui;
mod app_world;
mod player;
mod spawn;
mod start_menu;
mod ui_menu;
mod weather;
mod world_gen;
mod world_save;

use std::collections::HashSet;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use glam::{DVec3, Mat4, Vec3};
use mirugeng_render::{
    DebugHudCanvas, MeshFrameStats, MeshSceneUniforms, VoxelMeshPipeline, VulkanContext,
    SHADOW_MAP_RES,
};
use mirugeng_voxel::{
    get_or_build_atlas, parse_world_seed, sample_landscape_height_m, seed_planet_offset,
    ChunkKey, EditableMicroWorld, InfiniteChunkStreamer, VoxelVertex, DEFAULT_WORLD_SEED,
    LANDSCAPE_WATER_Y_M,
};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition};
use winit::event::{DeviceEvent, DeviceId, ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{CursorGrabMode, Window, WindowId};

use player::PlayerController;
use spawn::{
    ensure_safe_spawn_above_world, find_biome_teleport_target, find_scenic_spawn,
    next_random_seed, DISCOVERY_TARGETS,
};
use start_menu::{landing_hit_test, start_menu_hit_test, LandingHit, NewWorldField, StartScreen};
use ui_menu::menu_hit_test;
use weather::WeatherSystem;
use world_gen::{build_landscape_parallel, compute_csm_matrices, BuiltLandscape};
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

pub(crate) struct MirugengApp {
    pub(crate) seed: u64,
    pub(crate) world: EditableMicroWorld,
    pub(crate) streamer: InfiniteChunkStreamer,
    pub(crate) covered_parents: HashSet<ChunkKey>,
    pub(crate) stream_loaded: usize,
    pub(crate) stream_pending: usize,
    pub(crate) initial_landscape: Option<BuiltLandscape>,
    pub(crate) vram_mb: f32,
    pub(crate) greedy_ratio: f32,
    pub(crate) total_naive_quads: u64,
    pub(crate) total_greedy_quads: u64,
    pub(crate) last_stats: MeshFrameStats,
    pub(crate) render: Option<RenderState>,
    pub(crate) hud_canvas: DebugHudCanvas,
    pub(crate) show_hud: bool,
    pub(crate) wireframe: bool,
    pub(crate) debug_lod_colors: bool,
    pub(crate) view_mode: u8,
    pub(crate) shadows_enabled: bool,
    pub(crate) cloud_mode: u32,
    pub(crate) lod_quality: u8,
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
    pub(crate) last_flora_key: Option<(i32, i32, u64)>,
    pub(crate) cursor_pos: (f32, f32),
    pub(crate) hovered_menu_idx: Option<usize>,
    pub(crate) weather: WeatherSystem,
    pub(crate) discovery_idx: usize,
    pub(crate) discovery_notice: Option<(String, Instant)>,
    pub(crate) player: PlayerController,
    pub(crate) pressed_keys: HashSet<KeyCode>,
    pub(crate) last_space_press: Option<Instant>,
    pub(crate) right_mouse_looking: bool,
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
        let start_screen = if max_frames.is_none()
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
        let streamer = InfiniteChunkStreamer::new(seed, initial_keys);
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
            total_naive_quads: built.total_naive_quads,
            total_greedy_quads: built.total_greedy_quads,
            initial_landscape: Some(built),
            vram_mb,
            greedy_ratio,
            last_stats: MeshFrameStats::default(),
            render: None,
            hud_canvas: DebugHudCanvas::new(),
            show_hud: true,
            wireframe,
            debug_lod_colors: true,
            view_mode: 0,
            shadows_enabled: true,
            cloud_mode: 2,  // Varsayilan ULTRA
            lod_quality: 1, // Varsayilan ORTA (6.1 km sis ufku)
            fps_cap: 60,    // Varsayilan 60 FPS kilit
            frozen_cull_vp: None,
            last_vp: Mat4::IDENTITY,
            menu_open: false,
            menu_dirty: true,
            start_screen,
            world_name: "MIRUGENG-1".to_string(),
            world_slug: "mirugeng-1".to_string(),
            new_name_buf: format!("MIRUGENG-{}", saved_worlds.len() + 1),
            new_seed_buf: String::new(),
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
            last_flora_key: None,
            cursor_pos: (0.0, 0.0),
            hovered_menu_idx: None,
            weather: WeatherSystem::default(),
            discovery_idx: 0,
            discovery_notice: None,
            player,
            pressed_keys: HashSet::new(),
            last_space_press: None,
            right_mouse_looking: false,
            cursor_locked: false,
            saw_raw_motion: false,
            ignore_next_warp: false,
            sun_angle: 0.26,
            auto_sun: false,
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

    fn render_frame(&mut self, event_loop: &ActiveEventLoop) {
        let now = Instant::now();
        let dt = (now - self.last_frame_time).as_secs_f32().min(0.1);
        self.last_frame_time = now;

        let ui_blocking = self.menu_open || self.map_open || self.start_screen.is_some();
        if !ui_blocking {
            self.player.update(dt, &self.pressed_keys, &self.world);
        }
        {
            let eye = self.player.eye_position();
            self.weather.update(dt, eye.x, eye.y, eye.z, self.seed);
        }
        self.pump_infinite_streaming();

        if self.auto_sun {
            self.sun_angle += dt * 0.35;
            self.world_time += dt * 38.0;
        } else {
            self.world_time += dt;
        }
        if !ui_blocking && self.pressed_keys.contains(&KeyCode::BracketLeft) {
            self.sun_angle -= dt * 0.9;
            self.world_time -= dt * 55.0;
        }
        if !ui_blocking && self.pressed_keys.contains(&KeyCode::BracketRight) {
            self.sun_angle += dt * 0.9;
            self.world_time += dt * 55.0;
        }

        if self.genesis_active && self.map_open {
            // Başlangıç 4 aşamalı gezegen oluşum animasyonu (her aşama ~0.90 sn -> 3.6 sn sonra 3B dünyaya geçer)
            let elapsed_g = self.genesis_timer.elapsed().as_secs_f32();
            let stage = (elapsed_g / 0.90) as u8;
            if stage >= 4 {
                self.genesis_active = false;
                self.map_open = false;
                self.map_layer = 3;
                self.menu_dirty = true;
            } else if stage != self.map_layer {
                self.map_layer = stage;
                self.map_dirty = true;
            }
        }

        if self.start_screen.is_some() {
            if self.menu_dirty || self.total_frames == 0 {
                self.refresh_start_screen();
            }
        } else if self.map_open {
            if self.map_dirty || self.total_frames == 0 {
                self.refresh_map();
            }
        } else if self.menu_open {
            if self.menu_dirty || self.hud_timer.elapsed().as_secs_f32() >= 0.20 {
                self.refresh_menu();
                self.hud_timer = Instant::now();
            }
        } else if self.show_hud
            && (self.total_frames == 0
                || self.menu_dirty
                || (self.screenshot_path.is_some() && self.total_frames == 30)
                || self.hud_timer.elapsed().as_secs_f32() >= 0.12)
        {
            if let Some(state) = self.render.as_ref() {
                if self.current_fps < 1.0 && self.fps_frames > 0 {
                    let secs = self.fps_timer.elapsed().as_secs_f32().max(0.001);
                    self.current_fps = self.fps_frames as f32 / secs;
                    self.current_frame_ms = (secs / self.fps_frames as f32) * 1000.0;
                }
                let ext = state.ctx.swapchain.extent;
                self.refresh_hud(ext.width, ext.height);
                self.menu_dirty = false;
                self.hud_timer = Instant::now();
            }
        }

        let sun_dir = self.sun_direction();
        let eye_f64 = self.player.eye_position_f64();
        let eye = eye_f64.as_vec3();
        let light_vps = compute_csm_matrices(eye_f64, sun_dir);
        let elapsed = self.world_time;
        let _ = self.start_time;
        let wireframe = self.wireframe;
        let show_hud = self.show_hud;
        let shadows_enabled = self.shadows_enabled;
        let cloud_mode = self.cloud_mode;
        let overlay_open = self.menu_open || self.map_open || self.start_screen.is_some();
        let (seed_ox, seed_oz) = seed_planet_offset(self.seed);

        let Some(state) = self.render.as_mut() else {
            return;
        };
        let size = state.window.inner_size();
        if size.width == 0 || size.height == 0 {
            return;
        }

        let frame = match state.ctx.begin_frame(size.width, size.height) {
            Ok(Some(f)) => f,
            Ok(None) => {
                let _ = state.pipeline.ensure_extent(&state.ctx);
                return;
            }
            Err(e) => {
                eprintln!("[Mirugeng] begin_frame hatasi: {e}");
                event_loop.exit();
                return;
            }
        };

        if let Err(e) = state.pipeline.ensure_extent(&state.ctx) {
            eprintln!("[Mirugeng] ensure_extent hatasi: {e}");
            event_loop.exit();
            return;
        }

        let (image_index, cmd) = frame;
        state.pipeline.flush_retired(&state.ctx);
        let ext = state.ctx.swapchain.extent;
        let aspect = ext.width as f32 / ext.height.max(1) as f32;
        let (vp, inv_vp) = self.player.view_proj(aspect);
        self.last_vp = vp;
        let (cull_vp, cull_cam) = self.frozen_cull_vp.unwrap_or((vp, eye_f64));

        let day_t = ((sun_dir.y + 0.10) / 0.34).clamp(0.0, 1.0);
        let sunset_t = ((sun_dir.y + 0.16) / 0.24).clamp(0.0, 1.0)
            * (1.0 - ((sun_dir.y - 0.14) / 0.32).clamp(0.0, 1.0));
        let fog_day = Vec3::new(0.80, 0.86, 0.93);
        let fog_sunset = Vec3::new(0.94, 0.70, 0.56);
        let fog_night = Vec3::new(0.010, 0.018, 0.040);
        let fog_rgb = fog_night.lerp(fog_day.lerp(fog_sunset, sunset_t), day_t);
        // Adaptive Fog: 10-kademeli gezegen LOD ufuk menziline (28..75 km) göre sis yoğunluğunu uyarla!
        let adaptive_fog_density = match self.lod_quality {
            0 => 0.00072, // KISA (~4.1 km)
            1 => 0.00046, // ORTA (~6.1 km)
            2 => 0.00024, // YUKSEK (~12.3 km)
            _ => 0.00014, // ULTRA (~24.6 km)
        };

        let brush_sphere = [0.0; 4];

        let cam_surf_y = sample_landscape_height_m(eye.x, eye.z, self.seed);
        let cam_depth = if self.world.is_water_at(eye) {
            -1.0
        } else {
            (cam_surf_y - eye.y).max(0.0)
        };

        let ubo = MeshSceneUniforms {
            view_proj: vp.to_cols_array_2d(),
            inv_view_proj: inv_vp.to_cols_array_2d(),
            light_vp: [
                light_vps[0].to_cols_array_2d(),
                light_vps[1].to_cols_array_2d(),
            ],
            cam_pos_time: [eye.x, eye.y, eye.z, elapsed],
            sun_dir_intensity: [sun_dir.x, sun_dir.y, sun_dir.z, 2.35],
            fog_color_density: [fog_rgb.x, fog_rgb.y, fog_rgb.z, adaptive_fog_density],
            screen_hud_params: [
                ext.width as f32,
                ext.height as f32,
                if show_hud { 1.0 } else { 0.0 },
                if wireframe { 1.0 } else { 0.0 },
            ],
            shadow_params: [
                52.0,
                400.0,
                if shadows_enabled { 1.0 } else { 0.0 },
                1.0 / SHADOW_MAP_RES as f32,
            ],
            planet_seed_params: [
                seed_ox,
                seed_oz,
                if self.view_mode > 0 {
                    10.0 + self.view_mode as f32
                } else if self.debug_lod_colors {
                    1.0
                } else {
                    0.0
                },
                cam_depth,
            ],
            brush_sphere,
            weather_params: self.weather.weather_params(),
            wind_params: self.weather.wind_params(),
        };
        state.pipeline.update_scene(&state.ctx, &ubo);

        // GPU-Instanced Biyom Bitki Örtüsü (24 m'lik sabit dünya ızgarasında yalnızca hücre/seed değişince ~4 ms güncellenir!)
        if self.start_screen.is_none() && eye_f64.y < 1550.0 {
            let snap_x = (eye_f64.x / 24.0).floor() as i32;
            let snap_z = (eye_f64.z / 24.0).floor() as i32;
            let flora_key = (snap_x, snap_z, self.seed);
            if self.last_flora_key != Some(flora_key) {
                self.last_flora_key = Some(flora_key);
                let ax = (snap_x as f64 + 0.5) * 24.0;
                let az = (snap_z as f64 + 0.5) * 24.0;
                let raw_lists = mirugeng_voxel::flora_gen::generate_flora_around(ax, az, self.seed);
                let gpu_lists: [Vec<mirugeng_render::flora::FloraInstance>;
                    mirugeng_render::flora::FLORA_SPECIES_COUNT] =
                    std::array::from_fn(|sp| {
                        raw_lists[sp]
                            .iter()
                            .filter(|r| {
                                let wx = ax as f32 + r.pos_scale[0];
                                let wy = r.pos_scale[1] - 0.14;
                                let wz = az as f32 + r.pos_scale[2];
                                self.world.is_solid_at(Vec3::new(wx, wy, wz))
                            })
                            .map(|r| mirugeng_render::flora::FloraInstance {
                                pos_scale: r.pos_scale,
                                rot_color: r.rot_color,
                            })
                            .collect()
                    });
                state
                    .pipeline
                    .update_flora_instances(DVec3::new(ax, 0.0, az), &gpu_lists);
            }
        }

        self.last_stats = state.pipeline.record_and_blit(
            &state.ctx,
            cmd,
            image_index,
            eye_f64,
            cull_cam,
            cull_vp,
            light_vps,
            &self.covered_parents,
            wireframe,
            shadows_enabled,
            cloud_mode,
            overlay_open,
            self.frozen_cull_vp.is_some(),
        );

        if let Err(e) = state
            .ctx
            .end_frame(image_index, cmd, size.width, size.height)
        {
            eprintln!("[Mirugeng] end_frame hatasi: {e}");
            event_loop.exit();
            return;
        }

        self.total_frames += 1;
        self.fps_frames += 1;
        let fps_elapsed = self.fps_timer.elapsed().as_secs_f32();
        if fps_elapsed >= 0.35 {
            self.current_fps = self.fps_frames as f32 / fps_elapsed;
            self.current_frame_ms = (fps_elapsed / self.fps_frames as f32) * 1000.0;
            self.fps_frames = 0;
            self.fps_timer = Instant::now();
        }

        if let Some(ref out_path) = self.screenshot_path {
            if self.total_frames == 50 {
                if let Some(state) = self.render.as_ref() {
                    match state.pipeline.readback_rgba(&state.ctx) {
                        Ok((w, h, rgba)) => {
                            if let Err(e) = save_rgba_as_ppm(out_path, w, h, &rgba) {
                                eprintln!("[Mirugeng] Ekran goruntusu hatasi: {e}");
                            } else {
                                println!(
                                    "[Mirugeng] Ekran goruntusu kaydedildi: {out_path} ({w}x{h}, {:.0} FPS)",
                                    self.current_fps
                                );
                            }
                        }
                        Err(e) => eprintln!("[Mirugeng] Readback hatasi: {e}"),
                    }
                }
                if self.max_frames.is_none() {
                    event_loop.exit();
                    return;
                }
            }
        }

        if let Some(limit) = self.max_frames {
            if self.total_frames >= limit {
                event_loop.exit();
                return;
            }
        }

        if self.fps_cap > 0 && self.max_frames.is_none() {
            let target = Duration::from_secs_f64(1.0 / self.fps_cap as f64);
            let spent = now.elapsed();
            if spent < target {
                let rem = target - spent;
                if rem > Duration::from_millis(2) {
                    thread::sleep(rem - Duration::from_millis(1));
                }
                while now.elapsed() < target {
                    std::hint::spin_loop();
                }
            }
        }
    }
}

fn save_rgba_as_ppm(path: &str, width: u32, height: u32, rgba: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(parent) = std::path::Path::new(path).parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let mut file = std::fs::File::create(path)?;
    write!(file, "P6\n{} {}\n255\n", width, height)?;
    let mut rgb = Vec::with_capacity((width * height * 3) as usize);
    for px in rgba.chunks_exact(4) {
        rgb.push(px[0]);
        rgb.push(px[1]);
        rgb.push(px[2]);
    }
    file.write_all(&rgb)?;
    Ok(())
}

impl ApplicationHandler for MirugengApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.render.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title("Mirugeng 0.4 — Greedy-Meshed Micro-Voxel Engine (Vulkan 1.3)")
            .with_inner_size(LogicalSize::new(1280, 720));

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
        match event {
            WindowEvent::CloseRequested => {
                self.save_current_world();
                event_loop.exit();
            }
            WindowEvent::Focused(false) => {
                self.set_cursor_lock(false);
                self.pressed_keys.clear();
                self.right_mouse_looking = false;
            }
            WindowEvent::Resized(_) => {
                if let Some(state) = self.render.as_mut() {
                    state.ctx.resized = true;
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor_pos = (position.x as f32, position.y as f32);
                if let Some(screen) = self.start_screen {
                    if let Some(state) = self.render.as_ref() {
                        let ext = state.ctx.swapchain.extent;
                        if screen == StartScreen::LandingSelect {
                            let hit = landing_hit_test(
                                self.cursor_pos.0,
                                self.cursor_pos.1,
                                ext.width,
                                ext.height,
                            );
                            if hit != self.hovered_landing {
                                self.hovered_landing = hit;
                                self.menu_dirty = true;
                            }
                        } else {
                            let hit = start_menu_hit_test(
                                screen,
                                self.cursor_pos.0,
                                self.cursor_pos.1,
                                ext.width,
                                ext.height,
                                self.saved_worlds.len(),
                            );
                            if hit != self.hovered_menu_idx {
                                self.hovered_menu_idx = hit;
                                self.menu_dirty = true;
                            }
                        }
                    }
                    return;
                }
                if self.menu_open {
                    if let Some(state) = self.render.as_ref() {
                        let ext = state.ctx.swapchain.extent;
                        let hit = menu_hit_test(
                            self.cursor_pos.0,
                            self.cursor_pos.1,
                            ext.width,
                            ext.height,
                        );
                        if hit != self.hovered_menu_idx {
                            self.hovered_menu_idx = hit;
                            self.menu_dirty = true;
                        }
                    }
                    return;
                }
                if self.cursor_locked && !self.saw_raw_motion {
                    if self.ignore_next_warp {
                        self.ignore_next_warp = false;
                        return;
                    }
                    if let Some(state) = self.render.as_ref() {
                        let size = state.window.inner_size();
                        let cx = size.width as f64 * 0.5;
                        let cy = size.height as f64 * 0.5;
                        let dx = (position.x - cx) as f32;
                        let dy = (position.y - cy) as f32;
                        if dx.abs() > 0.5 || dy.abs() > 0.5 {
                            self.player.rotate(dx, dy);
                            self.ignore_next_warp = true;
                            let _ = state
                                .window
                                .set_cursor_position(PhysicalPosition::new(cx, cy));
                        }
                    }
                }
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if let PhysicalKey::Code(code) = event.physical_key {
                    match event.state {
                        ElementState::Pressed => {
                            if let Some(screen) = self.start_screen {
                                match screen {
                                    StartScreen::Home => {
                                        if code == KeyCode::Escape {
                                            event_loop.exit();
                                        } else if !event.repeat {
                                            match code {
                                                KeyCode::Digit1 => self.activate_start_menu(0, event_loop),
                                                KeyCode::Digit2 => self.activate_start_menu(1, event_loop),
                                                _ => {}
                                            }
                                        }
                                    }
                                    StartScreen::NewWorld => {
                                        if code == KeyCode::Escape {
                                            self.activate_start_menu(4, event_loop);
                                        } else if code == KeyCode::Tab && !event.repeat {
                                            self.active_field = match self.active_field {
                                                NewWorldField::Name => NewWorldField::Seed,
                                                NewWorldField::Seed => NewWorldField::Name,
                                            };
                                            self.menu_dirty = true;
                                        } else if code == KeyCode::Enter && !event.repeat {
                                            self.begin_landing_selection();
                                        } else if code == KeyCode::Backspace {
                                            match self.active_field {
                                                NewWorldField::Name => {
                                                    self.new_name_buf.pop();
                                                }
                                                NewWorldField::Seed => {
                                                    self.new_seed_buf.pop();
                                                }
                                            }
                                            self.menu_dirty = true;
                                        } else if let Some(txt) = event.text.as_ref() {
                                            for ch in txt.chars() {
                                                if !ch.is_ascii() || ch.is_control() {
                                                    continue;
                                                }
                                                match self.active_field {
                                                    NewWorldField::Name => {
                                                        if self.new_name_buf.len() < 22
                                                            && (ch.is_ascii_alphanumeric()
                                                                || ch == ' '
                                                                || ch == '-'
                                                                || ch == '_')
                                                        {
                                                            self.new_name_buf
                                                                .push(ch.to_ascii_uppercase());
                                                        }
                                                    }
                                                    NewWorldField::Seed => {
                                                        if self.new_seed_buf.len() < 20
                                                            && (ch.is_ascii_alphanumeric()
                                                                || ch == '-')
                                                        {
                                                            self.new_seed_buf.push(ch);
                                                        }
                                                    }
                                                }
                                            }
                                            self.menu_dirty = true;
                                        }
                                    }
                                    StartScreen::LoadWorld => {
                                        if code == KeyCode::Escape {
                                            self.activate_start_menu(6, event_loop);
                                        }
                                    }
                                    StartScreen::LandingSelect => {
                                        if !event.repeat {
                                            match code {
                                                KeyCode::Escape => {
                                                    self.activate_landing_hit(LandingHit::Back);
                                                }
                                                KeyCode::Enter | KeyCode::Space => {
                                                    self.activate_landing_hit(LandingHit::Confirm);
                                                }
                                                KeyCode::Digit1 => {
                                                    self.map_layer = 0;
                                                    self.menu_dirty = true;
                                                }
                                                KeyCode::Digit2 => {
                                                    self.map_layer = 1;
                                                    self.menu_dirty = true;
                                                }
                                                KeyCode::Digit3 => {
                                                    self.map_layer = 2;
                                                    self.menu_dirty = true;
                                                }
                                                KeyCode::Digit4 => {
                                                    self.map_layer = 3;
                                                    self.menu_dirty = true;
                                                }
                                                _ => {}
                                            }
                                        }
                                    }
                                }
                                return;
                            }
                            if code == KeyCode::Escape {
                                if !event.repeat {
                                    if self.map_open {
                                        self.map_open = false;
                                        self.genesis_active = false;
                                        self.menu_dirty = true;
                                        if self.pending_world_rebuild {
                                            let s = self.seed;
                                            self.rebuild_world_for_seed(s);
                                        }
                                        self.set_cursor_lock(true);
                                    } else if self.menu_open {
                                        self.menu_open = false;
                                        self.menu_dirty = true;
                                        self.set_cursor_lock(true);
                                    } else {
                                        self.menu_open = true;
                                        self.menu_dirty = true;
                                        self.hovered_menu_idx = None;
                                        self.pressed_keys.clear();
                                        self.set_cursor_lock(false);
                                    }
                                }
                                return;
                            }
                            if !event.repeat {
                                match code {
                                    KeyCode::KeyM => {
                                        if self.map_open {
                                            self.map_open = false;
                                            self.genesis_active = false;
                                            self.menu_dirty = true;
                                            if self.pending_world_rebuild {
                                                let s = self.seed;
                                                self.rebuild_world_for_seed(s);
                                            }
                                            self.set_cursor_lock(true);
                                        } else {
                                            self.menu_open = false;
                                            self.map_open = true;
                                            self.map_dirty = true;
                                            self.pressed_keys.clear();
                                            self.set_cursor_lock(false);
                                        }
                                        return;
                                    }
                                    KeyCode::KeyR => {
                                        let new_seed = self.next_random_seed();
                                        if self.map_open {
                                            // Harita açıkken R -> yeni tektonik gezegeni 1/4 aşamasından başlatıp göster!
                                            self.seed = new_seed;
                                            let atlas = get_or_build_atlas(new_seed);
                                            if let Some(state) = self.render.as_mut() {
                                                state.pipeline.update_planet_atlas(&atlas.to_gpu_rgba32f());
                                            }
                                            self.pending_world_rebuild = true;
                                            self.genesis_active = true;
                                            self.genesis_timer = Instant::now();
                                            self.map_layer = 0;
                                            self.map_dirty = true;
                                        } else if !self.menu_open {
                                            self.rebuild_world_for_seed(new_seed);
                                        }
                                        return;
                                    }
                                    KeyCode::Space => {
                                        if self.map_open && self.genesis_active {
                                            self.genesis_active = false;
                                            self.map_open = false;
                                            self.map_layer = 3;
                                            self.menu_dirty = true;
                                            if self.pending_world_rebuild {
                                                let s = self.seed;
                                                self.rebuild_world_for_seed(s);
                                            }
                                            return;
                                        }
                                        let now = Instant::now();
                                        if !self.player.grounded
                                            && !self.player.fly_mode
                                            && !self.player.glide_mode
                                            && self.player.vel_y < -2.0
                                        {
                                            self.player.toggle_glide();
                                            self.last_space_press = None;
                                        } else if let Some(prev) = self.last_space_press {
                                            if now.duration_since(prev).as_secs_f32()
                                                <= DOUBLE_TAP_WINDOW_SECS
                                            {
                                                self.player.glide_mode = false;
                                                self.player.fly_mode = !self.player.fly_mode;
                                                self.player.vel_y = 0.0;
                                                self.last_space_press = None;
                                            } else {
                                                self.last_space_press = Some(now);
                                            }
                                        } else {
                                            self.last_space_press = Some(now);
                                        }
                                    }
                                    KeyCode::KeyG => {
                                        self.player.toggle_glide();
                                        self.menu_dirty = true;
                                    }
                                    KeyCode::Digit1 => {
                                        if self.map_open {
                                            self.genesis_active = false;
                                            self.map_layer = 0;
                                            self.map_dirty = true;
                                        }
                                    }
                                    KeyCode::Digit2 => {
                                        if self.map_open {
                                            self.genesis_active = false;
                                            self.map_layer = 1;
                                            self.map_dirty = true;
                                        }
                                    }
                                    KeyCode::Digit3 => {
                                        if self.map_open {
                                            self.genesis_active = false;
                                            self.map_layer = 2;
                                            self.map_dirty = true;
                                        }
                                    }
                                    KeyCode::Digit4 => {
                                        if self.map_open {
                                            self.genesis_active = false;
                                            self.map_layer = 3;
                                            self.map_dirty = true;
                                        }
                                    }
                                    KeyCode::F8 => {
                                        self.weather.cycle_mode();
                                        self.menu_dirty = true;
                                    }
                                    KeyCode::F9 => {
                                        {
                                            let (target_biome, label) = DISCOVERY_TARGETS
                                                [self.discovery_idx % DISCOVERY_TARGETS.len()];
                                            self.discovery_idx =
                                                (self.discovery_idx + 1) % DISCOVERY_TARGETS.len();
                                            let origin = self.player.feet_position_f32();
                                            if let Some(dest) = find_biome_teleport_target(
                                                origin,
                                                self.seed,
                                                target_biome,
                                            ) {
                                                self.player.feet_pos = dest.as_dvec3();
                                                self.player.vel_y = 0.0;
                                                self.player.glide_vel = Vec3::ZERO;
                                                self.player.grounded = false;
                                                self.player.glide_mode = false;
                                                self.last_flora_key = None;
                                                self.rebuild_world_for_seed(self.seed);
                                                self.discovery_notice =
                                                    Some((label.to_string(), Instant::now()));
                                                self.menu_dirty = true;
                                                println!(
                                                    "[Mirugeng] F9 Kesif: {} -> ({:.0}, {:.0}, {:.0})",
                                                    label, dest.x, dest.y, dest.z
                                                );
                                            } else {
                                                self.discovery_notice = Some((
                                                    format!("{} (NOT FOUND)", label),
                                                    Instant::now(),
                                                ));
                                                self.menu_dirty = true;
                                            }
                                        }
                                    }
                                    KeyCode::KeyT => self.auto_sun = !self.auto_sun,
                                    KeyCode::KeyV => self.debug_lod_colors = !self.debug_lod_colors,
                                    KeyCode::F2 => self.wireframe = !self.wireframe,
                                    KeyCode::F3 => self.show_hud = !self.show_hud,
                                    KeyCode::F4 => self.shadows_enabled = !self.shadows_enabled,
                                    KeyCode::F5 => {
                                        self.cloud_mode = match self.cloud_mode {
                                            1 => 2,
                                            2 => 0,
                                            _ => 1,
                                        };
                                    }
                                    KeyCode::F6 => {
                                        self.fps_cap = match self.fps_cap {
                                            60 => 120,
                                            120 => 0,
                                            _ => 60,
                                        };
                                    }
                                    KeyCode::F7 => {
                                        if self.frozen_cull_vp.is_some() {
                                            self.frozen_cull_vp = None;
                                        } else {
                                            self.frozen_cull_vp = Some((
                                                self.last_vp,
                                                self.player.eye_position_f64(),
                                            ));
                                        }
                                    }
                                    KeyCode::Tab => self.set_cursor_lock(!self.cursor_locked),
                                    KeyCode::PageUp | KeyCode::Equal => {
                                        self.player.adjust_fly_speed(2.0);
                                    }
                                    KeyCode::PageDown | KeyCode::Minus => {
                                        self.player.adjust_fly_speed(-2.0);
                                    }
                                    _ => {}
                                }
                            }
                            self.pressed_keys.insert(code);
                        }
                        ElementState::Released => {
                            self.pressed_keys.remove(&code);
                        }
                    }
                }
            }
            WindowEvent::MouseInput { state, button, .. } => match button {
                MouseButton::Right => {
                    if !self.cursor_locked {
                        self.right_mouse_looking = state == ElementState::Pressed;
                    }
                }
                MouseButton::Left => {
                    if let Some(screen) = self.start_screen {
                        if state == ElementState::Pressed {
                            if let Some(st) = self.render.as_ref() {
                                let ext = st.ctx.swapchain.extent;
                                if screen == StartScreen::LandingSelect {
                                    if let Some(hit) = landing_hit_test(
                                        self.cursor_pos.0,
                                        self.cursor_pos.1,
                                        ext.width,
                                        ext.height,
                                    ) {
                                        self.activate_landing_hit(hit);
                                    }
                                } else if let Some(idx) = start_menu_hit_test(
                                    screen,
                                    self.cursor_pos.0,
                                    self.cursor_pos.1,
                                    ext.width,
                                    ext.height,
                                    self.saved_worlds.len(),
                                ) {
                                    self.activate_start_menu(idx, event_loop);
                                }
                            }
                        }
                        return;
                    }
                    if self.map_open {
                        return;
                    }
                    if self.menu_open {
                        if state == ElementState::Pressed {
                            if let Some(st) = self.render.as_ref() {
                                let ext = st.ctx.swapchain.extent;
                                if let Some(idx) = menu_hit_test(
                                    self.cursor_pos.0,
                                    self.cursor_pos.1,
                                    ext.width,
                                    ext.height,
                                ) {
                                    self.activate_menu_item(idx, event_loop);
                                }
                            }
                        }
                        return;
                    }
                    if state == ElementState::Pressed && !self.cursor_locked {
                        self.set_cursor_lock(true);
                    }
                }
                _ => {}
            },
            WindowEvent::RedrawRequested => self.render_frame(event_loop),
            _ => {}
        }
    }

    fn device_event(
        &mut self,
        _event_loop: &ActiveEventLoop,
        _device_id: DeviceId,
        event: DeviceEvent,
    ) {
        if let DeviceEvent::MouseMotion { delta: (dx, dy) } = event {
            if self.start_screen.is_none()
                && !self.menu_open
                && !self.map_open
                && (self.cursor_locked || self.right_mouse_looking)
            {
                self.saw_raw_motion = true;
                self.player.rotate(dx as f32, dy as f32);
            }
        }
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
