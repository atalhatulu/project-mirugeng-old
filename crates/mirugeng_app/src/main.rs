//! Mirugeng 0.4 — Sonsuz Akışlı Binary Greedy-Meshed Micro-Voxel Motoru.
//!
//! Modüller:
//! - [`player`]: yürüme, 3B çarpışma, klasik uçuş (`FLY`), Elytra süzülme (`GLIDE`) ve `Z` zoom
//! - [`ui_menu`]: `Esc` ayarlar menüsü ve Debug HUD çizimi
//! - [`world_gen`]: paralel başlangıç arazi üretimi ve texel-hizalı 2-kademeli CSM matrisleri

mod ambient_audio;
mod audio;
mod gravity_gun;
mod player;
mod ui_menu;
mod weather;
mod world_gen;

use std::collections::HashSet;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use glam::{DVec3, Mat4, Vec3};
use mirugeng_render::{
    DebugHudCanvas, DynamicChunkUpload, MeshFrameStats, MeshSceneUniforms, VoxelMeshPipeline,
    VulkanContext, SHADOW_MAP_RES,
};
use mirugeng_voxel::biome_gen::{classify_biome, BiomeId};
use mirugeng_voxel::greedy_mesher::sample_planet_climate;
use mirugeng_voxel::{
    get_or_build_atlas, material, parse_world_seed, sample_landscape_height_m, seed_planet_offset,
    ChunkKey, EditableMicroWorld, GreedyChunkMesh, InfiniteChunkStreamer, VoxelVertex,
    WaterSimulator, DEFAULT_WORLD_SEED, GREEDY_CHUNK_SIZE, LANDSCAPE_WATER_Y_M, MICRO_VOXEL_M,
};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition};
use winit::event::{
    DeviceEvent, DeviceId, ElementState, MouseButton, MouseScrollDelta, WindowEvent,
};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{CursorGrabMode, Window, WindowId};

use ambient_audio::AmbientAudio;
use gravity_gun::GravityGunController;
use player::PlayerController;
use ui_menu::{
    draw_debug_hud, draw_pause_menu, draw_world_map_2d, menu_hit_test, HudViewState, MenuViewState,
};
use weather::WeatherSystem;
use world_gen::{build_landscape_parallel, compute_csm_matrices, BuiltLandscape};

const DOUBLE_TAP_WINDOW_SECS: f32 = 0.30;
const EDIT_REACH_M: f32 = 14.0;
const EDIT_COOLDOWN_SECS: f32 = 0.10;

const BUILD_PALETTE: [(u8, &str); 6] = [
    (material::STONE, "1:STONE"),
    (material::WOOD, "2:WOOD"),
    (material::GRASS, "3:GRASS"),
    (material::SAND, "4:SAND"),
    (material::CRYSTAL, "5:CRYSTAL"),
    (material::WATER, "6:WATER"),
];

const DISCOVERY_TARGETS: [(BiomeId, &str); 6] = [
    (BiomeId::TemperateForest, "FOREST / ARCH"),
    (BiomeId::Taiga, "TAIGA / WATCHTOWER"),
    (BiomeId::Jungle, "JUNGLE / MUSHROOM"),
    (BiomeId::Savanna, "SAVANNA / CAMPFIRE"),
    (BiomeId::Desert, "DESERT / OASIS"),
    (BiomeId::Tundra, "TUNDRA / ICE SPIRE"),
];

/// Verilen başlangıç noktasından dışa doğru çok-ölçekli spiral taramayla hedef biyomda
/// su üstünde güvenli bir kara noktası bulur (`F9` hızlı keşif ışınlanması).
fn find_biome_teleport_target(origin: Vec3, seed: u64, target: BiomeId) -> Option<Vec3> {
    let check_candidate = |wx: f32, wz: f32| -> Option<Vec3> {
        let h_m = sample_landscape_height_m(wx, wz, seed);
        if h_m < LANDSCAPE_WATER_Y_M + 2.0 {
            return None;
        }
        let (abs_lat, temp, moisture, _) = sample_planet_climate(wx, wz, h_m, seed);
        if classify_biome(abs_lat, temp, moisture) == target {
            Some(Vec3::new(wx, h_m + 1.5, wz))
        } else {
            None
        }
    };

    let dirs: [(f32, f32); 8] = [
        (1.0, 0.0),
        (-1.0, 0.0),
        (0.0, 1.0),
        (0.0, -1.0),
        (0.707, 0.707),
        (0.707, -0.707),
        (-0.707, 0.707),
        (-0.707, -0.707),
    ];

    // 1. Önce oyuncunun yakın ve bölgesel çevresinde spiral tara (128 m .. 260 km)
    for &step in &[128.0f32, 512.0, 2_048.0, 8_192.0, 32_768.0] {
        for ring in 1..=8 {
            let r = step * ring as f32;
            for &(dx, dz) in &dirs {
                if let Some(pos) = check_candidate(origin.x + dx * r, origin.z + dz * r) {
                    return Some(pos);
                }
            }
        }
    }

    // 2. Kutup/ekvator biyomları için gezegen enlemleri boyunca tara (kuzey/güney ekseni)
    for ring in 1..=48 {
        let dist = ring as f32 * 45_000.0;
        for &(dx, dz) in &dirs {
            if let Some(pos) = check_candidate(dx * dist, dz * dist) {
                return Some(pos);
            }
        }
    }

    None
}

/// Başlangıçta su kenarına/biyom manzarasına bakan yüksek, düz ve güvenli bir seyir noktası seçer.
fn find_scenic_spawn(seed: u64) -> (Vec3, Vec3) {
    let mut best_score = f32::NEG_INFINITY;
    let mut best_pos = Vec3::new(-8.0, LANDSCAPE_WATER_Y_M + 4.0, 8.0);
    let mut best_dir = Vec3::new(0.7, 0.0, -0.7).normalize();

    let dirs: [(f32, f32); 8] = [
        (1.0, 0.0),
        (-1.0, 0.0),
        (0.0, 1.0),
        (0.0, -1.0),
        (0.707, 0.707),
        (0.707, -0.707),
        (-0.707, 0.707),
        (-0.707, -0.707),
    ];

    for gz in -16..=16 {
        for gx in -16..=16 {
            let cx = gx as f32 * 16.0;
            let cz = gz as f32 * 16.0;
            let h = sample_landscape_height_m(cx, cz, seed);
            if h < LANDSCAPE_WATER_Y_M + 3.0 || h > LANDSCAPE_WATER_Y_M + 32.0 {
                continue;
            }

            // Yerel eğim: oyuncunun kaymayacağı kadar düz bir seyir terası tercih et
            let hx1 = sample_landscape_height_m(cx + 2.5, cz, seed);
            let hx0 = sample_landscape_height_m(cx - 2.5, cz, seed);
            let hz1 = sample_landscape_height_m(cx, cz + 2.5, seed);
            let hz0 = sample_landscape_height_m(cx, cz - 2.5, seed);
            let max_diff = (h - hx1)
                .abs()
                .max((h - hx0).abs())
                .max((h - hz1).abs())
                .max((h - hz0).abs());
            if max_diff > 3.2 {
                continue;
            }

            // İdeal yükseklik: su seviyesinden 7..20 m yukarıda
            let elev_above = h - LANDSCAPE_WATER_Y_M;
            let elev_score = 18.0 - (elev_above - 12.0).abs() * 0.9;
            let flat_score = (3.2 - max_diff) * 4.0;

            // Yakın çevrede su / kıyı manzarası ara
            let mut water_bonus = 0.0f32;
            let mut look_dir = Vec3::new(0.7, 0.0, -0.7).normalize();
            let mut lowest_h = h;
            for &(dx, dz) in &dirs {
                for &dist in &[24.0f32, 48.0, 72.0] {
                    let nh = sample_landscape_height_m(cx + dx * dist, cz + dz * dist, seed);
                    if nh < LANDSCAPE_WATER_Y_M - 0.5 {
                        let w_score = if dist < 55.0 { 26.0 } else { 18.0 };
                        if w_score > water_bonus {
                            water_bonus = w_score;
                            look_dir = Vec3::new(dx, 0.0, dz);
                        }
                    }
                    if nh < lowest_h {
                        lowest_h = nh;
                        if water_bonus <= 0.0 {
                            look_dir = Vec3::new(dx, 0.0, dz);
                        }
                    }
                }
            }

            let dist_pen = (cx * cx + cz * cz).sqrt() * 0.015;
            let score = elev_score + flat_score + water_bonus - dist_pen;
            if score > best_score {
                best_score = score;
                best_pos = Vec3::new(cx, h + 0.65, cz);
                best_dir = look_dir;
            }
        }
    }

    if best_score == f32::NEG_INFINITY {
        let h = sample_landscape_height_m(-8.0, 8.0, seed).max(LANDSCAPE_WATER_Y_M + 2.0);
        best_pos = Vec3::new(-8.0, h + 0.65, 8.0);
    }
    let look_target = Vec3::new(
        best_pos.x + best_dir.x * 64.0,
        (LANDSCAPE_WATER_Y_M + 2.0).max(best_pos.y - 3.5),
        best_pos.z + best_dir.z * 64.0,
    );
    (best_pos, look_target)
}

/// Oyuncunun ayak ve baş konumunun asla katı voksel içine gömülmemesini garanti eder.
fn ensure_safe_spawn_above_world(world: &EditableMicroWorld, mut feet: Vec3) -> Vec3 {
    for _ in 0..32 {
        let low_solid = world.is_solid_at(feet + Vec3::Y * 0.35);
        let head_solid = world.is_solid_at(feet + Vec3::Y * 1.55);
        if !low_solid && !head_solid {
            break;
        }
        feet.y += 0.5;
    }
    feet
}

// KRİTİK: `ctx`, `window` yok edilmeden önce düşmelidir (Wayland/X11).
struct RenderState {
    pipeline: VoxelMeshPipeline,
    ctx: VulkanContext,
    window: Arc<Window>,
}

impl Drop for RenderState {
    fn drop(&mut self) {
        self.pipeline.destroy(&self.ctx);
    }
}

struct MirugengApp {
    seed: u64,
    world: EditableMicroWorld,
    streamer: InfiniteChunkStreamer,
    covered_parents: HashSet<ChunkKey>,
    stream_loaded: usize,
    stream_pending: usize,
    initial_landscape: Option<BuiltLandscape>,
    vram_mb: f32,
    greedy_ratio: f32,
    total_naive_quads: u64,
    total_greedy_quads: u64,
    last_stats: MeshFrameStats,
    render: Option<RenderState>,
    hud_canvas: DebugHudCanvas,
    show_hud: bool,
    wireframe: bool,
    debug_lod_colors: bool,
    view_mode: u8,
    ssr_enabled: bool,
    shadows_enabled: bool,
    cloud_mode: u32,
    lod_quality: u8,
    fps_cap: u32,
    frozen_cull_vp: Option<(Mat4, DVec3)>,
    last_vp: Mat4,
    menu_open: bool,
    menu_page: u8,
    menu_dirty: bool,
    map_open: bool,
    map_dirty: bool,
    map_layer: u8,
    genesis_active: bool,
    genesis_timer: Instant,
    pending_world_rebuild: bool,
    last_flora_key: Option<(i32, i32, u64)>,
    cursor_pos: (f32, f32),
    hovered_menu_idx: Option<usize>,
    selected_mat_idx: usize,
    left_mouse_held: bool,
    right_mouse_held: bool,
    edit_cooldown: f32,
    total_edited_voxels: usize,
    brush_radius_m: f32,
    weather: WeatherSystem,
    water_sim: WaterSimulator,
    demo_edit_pending: bool,
    gravity_gun: GravityGunController,
    ambient_audio: AmbientAudio,
    discovery_idx: usize,
    discovery_notice: Option<(String, Instant)>,
    player: PlayerController,
    pressed_keys: HashSet<KeyCode>,
    last_space_press: Option<Instant>,
    right_mouse_looking: bool,
    cursor_locked: bool,
    saw_raw_motion: bool,
    ignore_next_warp: bool,
    sun_angle: f32,
    auto_sun: bool,
    world_time: f32,
    start_time: Instant,
    last_frame_time: Instant,
    fps_timer: Instant,
    fps_frames: u32,
    current_fps: f32,
    current_frame_ms: f32,
    hud_timer: Instant,
    total_frames: u64,
    max_frames: Option<u64>,
    screenshot_path: Option<String>,
}

impl MirugengApp {
    fn new() -> Self {
        let max_frames = std::env::var("MIRUGENG_MAX_FRAMES")
            .ok()
            .and_then(|v| v.parse::<u64>().ok());
        let screenshot_path = std::env::var("MIRUGENG_SCREENSHOT").ok();
        let wireframe = std::env::var("MIRUGENG_WIREFRAME").is_ok();
        let demo_edit_pending = std::env::var("MIRUGENG_DEMO_EDIT").is_ok();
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
        } else if demo_edit_pending {
            (-8.0f32, 8.0f32)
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
        } else if demo_edit_pending {
            Vec3::new(spawn_x, spawn_y + 0.5, spawn_z)
        } else {
            scenic_feet
        };

        let map_test = std::env::var("MIRUGENG_MAP_TEST").is_ok();
        let map_layer_env = std::env::var("MIRUGENG_MAP_LAYER")
            .ok()
            .and_then(|s| s.parse::<u8>().ok())
            .map(|v| v.min(3));
        let t0 = Instant::now();
        let mut built = build_landscape_parallel(seed, feet);
        let near_chunks = std::mem::take(&mut built.near_chunks);
        let initial_keys = std::mem::take(&mut built.initial_keys);
        let world = EditableMicroWorld::new_from_chunks(seed, near_chunks);
        if !far_fly && !orbit_test && !mid_orbit_test {
            feet = ensure_safe_spawn_above_world(&world, feet);
        }
        let streamer = InfiniteChunkStreamer::new(seed, initial_keys);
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
            "[Mirugeng 0.4] Kontroller: Esc = Ayarlar Menusu | G = Suzul | 2x Space = Ucus | Z = Zoom | T = Gun/Gece | Sol/Sag Tik = Kazi/Insa"
        );

        let target = if orbit_test {
            Vec3::new(1_200_000.0, -400_000.0, -900_000.0)
        } else if mid_orbit_test {
            Vec3::new(140_000.0, 0.0, -140_000.0)
        } else if demo_edit_pending {
            Vec3::new(-4.0, spawn_y + 1.2, 4.0)
        } else if far_fly {
            Vec3::new(spawn_x + 90.0, spawn_y + 20.0, spawn_z - 120.0)
        } else {
            scenic_target
        };
        let mut player = PlayerController::new(feet, target);
        player.fly_mode = wireframe || far_fly || orbit_test || mid_orbit_test;

        let genesis_active = false;
        let map_open = map_test;
        let map_layer = map_layer_env.unwrap_or(3);
        let now = Instant::now();
        let mut ambient_audio = AmbientAudio::new();
        if max_frames.is_some() || screenshot_path.is_some() {
            ambient_audio.set_muted(true);
        }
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
            ssr_enabled: true,
            shadows_enabled: true,
            cloud_mode: 2,  // Varsayilan ULTRA
            lod_quality: 1, // Varsayilan ORTA (6.1 km sis ufku)
            fps_cap: 60,    // Varsayilan 60 FPS kilit
            frozen_cull_vp: None,
            last_vp: Mat4::IDENTITY,
            menu_open: false,
            menu_page: 0,
            menu_dirty: true,
            map_open,
            map_dirty: true,
            map_layer,
            genesis_active,
            genesis_timer: now,
            pending_world_rebuild: false,
            last_flora_key: None,
            cursor_pos: (0.0, 0.0),
            hovered_menu_idx: None,
            selected_mat_idx: 0,
            left_mouse_held: false,
            right_mouse_held: false,
            edit_cooldown: 0.0,
            total_edited_voxels: 0,
            brush_radius_m: 0.50,
            weather: WeatherSystem::default(),
            water_sim: WaterSimulator::new(),
            demo_edit_pending,
            gravity_gun: GravityGunController::new(),
            ambient_audio,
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

    fn set_cursor_lock(&mut self, lock: bool) {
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
            self.right_mouse_held = false;
        }
    }

    fn sun_direction(&self) -> Vec3 {
        let elev = self.sun_angle.sin();
        let horiz = self.sun_angle.cos();
        Vec3::new(horiz * 0.86, elev * 0.84, -horiz * 0.51).normalize()
    }

    fn sun_phase_label(&self) -> &'static str {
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

    fn apply_edit(&mut self, is_build: bool) {
        let eye = self.player.eye_position();
        let (forward, _, _) = self.player.basis();
        if !is_build && self.gravity_gun.try_launch_held(forward) {
            return;
        }
        let Some(hit) = self.world.raycast(eye, forward, EDIT_REACH_M) else {
            return;
        };
        let brush_vox = (self.brush_radius_m / MICRO_VOXEL_M).round().clamp(1.0, 40.0) as i32;
        let (center_vox, radius, mat) = if is_build {
            let (m, _) = BUILD_PALETTE[self.selected_mat_idx];
            (hit.prev_air, brush_vox, m)
        } else {
            (hit.voxel, brush_vox, material::AIR)
        };
        self.apply_sphere_edit(center_vox, radius, mat);
    }

    fn apply_sphere_edit(&mut self, center_vox: [i32; 3], radius: i32, mat: u8) {
        let (changed, rebuilt) = self.world.edit_sphere(center_vox, radius, mat);
        if changed == 0 || rebuilt.is_empty() {
            return;
        }
        self.total_edited_voxels += changed;
        if mat == material::AIR {
            self.ambient_audio.play_dig();
        } else {
            self.ambient_audio.play_build();
        }
        let span_m = GREEDY_CHUNK_SIZE as f32 * MICRO_VOXEL_M;
        let uploads: Vec<DynamicChunkUpload<'_>> = rebuilt
            .iter()
            .map(|(key, origin, mesh)| DynamicChunkUpload {
                key: (0, key.0, key.1, key.2),
                origin: *origin,
                voxel_m: MICRO_VOXEL_M,
                span_m,
                vertex_bytes: bytemuck::cast_slice(&mesh.vertices),
                index_bytes: bytemuck::cast_slice(&mesh.indices),
                index_count: mesh.indices.len() as u32,
                water_vertex_bytes: bytemuck::cast_slice(&mesh.water_vertices),
                water_index_bytes: bytemuck::cast_slice(&mesh.water_indices),
                water_index_count: mesh.water_indices.len() as u32,
                voxel_count: mesh.naive_quad_count / 6,
            })
            .collect();
        if let Some(state) = self.render.as_mut() {
            if let Err(e) = state.pipeline.update_dynamic_chunks(&state.ctx, &uploads) {
                eprintln!("[Mirugeng] Dinamik chunk guncelleme hatasi: {e}");
            }
        }
        if mat == material::AIR || mat == material::WATER {
            self.water_sim.notify_sphere(&self.world, center_vox, radius);
        }
        if mat == material::AIR {
            self.last_flora_key = None;
            let dirty = self.gravity_gun.on_carve(
                &mut self.world,
                self.seed,
                center_vox,
                None,
                None,
            );
            if !dirty.is_empty() {
                if let Some(state) = self.render.as_mut() {
                    GravityGunController::upload_dirty(&dirty, &state.ctx, &mut state.pipeline);
                }
            }
        }
    }

    fn pump_infinite_streaming(&mut self) {
        let (forward, _, _) = self.player.basis();
        let feet_p = self.player.feet_position_f32();
        let surf_here = sample_landscape_height_m(feet_p.x, feet_p.z, self.seed).max(LANDSCAPE_WATER_Y_M);
        let zoom_focus = if self.player.zoom_factor() > 1.6 {
            let eye_f = self.player.eye_position_f64().as_vec3();
            let mut hit_p = None;
            for step in 2..=30 {
                let t = step as f32 * 16.0;
                let p = eye_f + forward * t;
                let gh = sample_landscape_height_m(p.x, p.z, self.seed).max(LANDSCAPE_WATER_Y_M);
                if p.y <= gh + 2.0 {
                    hit_p = Some(Vec3::new(p.x, gh, p.z));
                    break;
                }
            }
            Some(hit_p.unwrap_or_else(|| eye_f + forward * 320.0))
        } else if feet_p.y < surf_here - 10.0 {
            // Yeraltındayken üstteki yüzey / mağara girişi LOD 0'dan silinmesin!
            Some(Vec3::new(feet_p.x, surf_here, feet_p.z))
        } else {
            None
        };
        let tick = self
            .streamer
            .update(feet_p, forward, zoom_focus, 160);
        self.covered_parents = tick.covered_parents;
        self.stream_loaded = tick.loaded_count;
        self.stream_pending = tick.pending_count;

        if !tick.evicted.is_empty() {
            let mut gpu_evict = Vec::with_capacity(tick.evicted.len());
            for &(lod, cx, cy, cz) in &tick.evicted {
                if lod == 0 {
                    if self.world.is_edited((cx, cy, cz)) {
                        let dx = (cx as f32 * 4.0 - feet_p.x).abs();
                        let dz = (cz as f32 * 4.0 - feet_p.z).abs();
                        if dx < 160.0 && dz < 160.0 {
                            continue;
                        }
                    }
                    self.world.evict_unedited_lod0((cx, cy, cz));
                }
                gpu_evict.push((lod, cx, cy, cz));
            }
            if !gpu_evict.is_empty() {
                if let Some(state) = self.render.as_mut() {
                    state.pipeline.evict_chunks(&state.ctx, &gpu_evict);
                }
            }
        }

        if tick.added.is_empty() {
            return;
        }

        let mut meshes_to_upload: Vec<(ChunkKey, [f32; 3], f32, GreedyChunkMesh)> =
            Vec::with_capacity(tick.added.len());
        for res in tick.added {
            let (lod, cx, cy, cz) = res.key;
            if lod == 0 && self.world.is_edited((cx, cy, cz)) {
                if let Some((orig, edited_mesh)) = self.world.remesh_edited_chunk((cx, cy, cz)) {
                    meshes_to_upload.push((res.key, orig, MICRO_VOXEL_M, edited_mesh));
                }
            } else {
                if !res.mesh.is_empty() {
                    if let Some(padded) = res.padded_lod0 {
                        self.world.insert_streamed_lod0((cx, cy, cz), padded);
                    }
                    meshes_to_upload.push((res.key, res.origin, res.voxel_m, res.mesh));
                }
            }
        }

        if meshes_to_upload.is_empty() {
            return;
        }
        let uploads: Vec<DynamicChunkUpload<'_>> = meshes_to_upload
            .iter()
            .map(|(key, origin, vox_m, mesh)| DynamicChunkUpload {
                key: *key,
                origin: *origin,
                voxel_m: *vox_m,
                span_m: GREEDY_CHUNK_SIZE as f32 * *vox_m,
                vertex_bytes: bytemuck::cast_slice(&mesh.vertices),
                index_bytes: bytemuck::cast_slice(&mesh.indices),
                index_count: mesh.indices.len() as u32,
                water_vertex_bytes: bytemuck::cast_slice(&mesh.water_vertices),
                water_index_bytes: bytemuck::cast_slice(&mesh.water_indices),
                water_index_count: mesh.water_indices.len() as u32,
                voxel_count: mesh.naive_quad_count / 6,
            })
            .collect();
        if let Some(state) = self.render.as_mut() {
            if let Err(e) = state.pipeline.update_dynamic_chunks(&state.ctx, &uploads) {
                eprintln!("[Mirugeng] Akis chunk GPU hatasi: {e}");
            }
        }
    }

    fn run_demo_edit(&mut self) {
        let base_x = -4.0f32;
        let base_z = 4.0f32;
        let base_y = sample_landscape_height_m(base_x, base_z, self.seed)
            .max(LANDSCAPE_WATER_Y_M + 0.1);
        let c = EditableMicroWorld::world_to_voxel(Vec3::new(base_x, base_y, base_z));
        self.apply_sphere_edit([c[0], c[1] + 2, c[2]], 5, material::STONE);
        for dy in 2..18 {
            self.apply_sphere_edit([c[0], c[1] + dy, c[2]], 2, material::STONE);
        }
        self.apply_sphere_edit([c[0], c[1] + 10, c[2]], 2, material::AIR);
        self.apply_sphere_edit([c[0], c[1] + 20, c[2]], 3, material::CRYSTAL);
    }

    fn refresh_menu(&mut self) {
        let phase = self.sun_phase_label();
        let view = MenuViewState {
            page: self.menu_page,
            lod_quality: self.lod_quality,
            cloud_mode: self.cloud_mode,
            shadows_enabled: self.shadows_enabled,
            fps_cap: self.fps_cap,
            auto_sun: self.auto_sun,
            sun_phase: phase,
            wireframe: self.wireframe,
            frustum_frozen: self.frozen_cull_vp.is_some(),
            show_hud: self.show_hud,
            ssr_enabled: self.ssr_enabled,
            debug_lod_colors: self.debug_lod_colors,
            view_mode: self.view_mode,
            fly_mode: self.player.fly_mode,
            hovered_idx: self.hovered_menu_idx,
        };
        draw_pause_menu(&mut self.hud_canvas, &view);
        if let Some(state) = self.render.as_mut() {
            state.pipeline.update_hud(self.hud_canvas.as_bytes());
        }
        self.menu_dirty = false;
    }

    fn activate_menu_item(&mut self, idx: usize, event_loop: &ActiveEventLoop) {
        if self.menu_page == 0 {
            match idx {
                0 => {
                    self.menu_open = false;
                    self.set_cursor_lock(true);
                }
                1 => {
                    self.lod_quality = (self.lod_quality + 1) % 4;
                    self.streamer.set_lod_quality(self.lod_quality);
                }
                2 => {
                    self.cloud_mode = match self.cloud_mode {
                        1 => 2,
                        2 => 0,
                        _ => 1,
                    };
                }
                3 => self.shadows_enabled = !self.shadows_enabled,
                4 => {
                    self.fps_cap = match self.fps_cap {
                        60 => 120,
                        120 => 0,
                        _ => 60,
                    };
                }
                5 => self.auto_sun = !self.auto_sun,
                6 => {
                    let sy = self.sun_direction().y;
                    self.sun_angle = if sy > 0.45 {
                        0.26
                    } else if sy > 0.05 {
                        -1.25
                    } else {
                        1.15
                    };
                }
                7 => {
                    self.menu_page = 1;
                    self.hovered_menu_idx = None;
                }
                8 => self.show_hud = !self.show_hud,
                9 => event_loop.exit(),
                _ => {}
            }
        } else {
            match idx {
                0 => {
                    self.menu_page = 0;
                    self.hovered_menu_idx = None;
                }
                1 => self.ssr_enabled = !self.ssr_enabled,
                2 => self.debug_lod_colors = !self.debug_lod_colors,
                3 => self.view_mode = (self.view_mode + 1) % 5,
                4 => self.wireframe = !self.wireframe,
                5 => {
                    if self.frozen_cull_vp.is_some() {
                        self.frozen_cull_vp = None;
                    } else {
                        self.frozen_cull_vp = Some((self.last_vp, self.player.eye_position_f64()));
                    }
                }
                6 => self.player.fly_mode = !self.player.fly_mode,
                7 => {
                    self.menu_open = false;
                    self.map_open = true;
                    self.map_dirty = true;
                }
                8 => {
                    self.menu_open = false;
                    self.set_cursor_lock(true);
                }
                _ => {}
            }
        }
        self.menu_dirty = true;
    }

    fn refresh_hud(&mut self, extent_w: u32, extent_h: u32) {
        let eye = self.player.eye_position();
        let (forward, _, _) = self.player.basis();
        let hit = self.world.raycast(eye, forward, EDIT_REACH_M);
        let mode_label = if self.player.glide_mode {
            format!("GLIDE {:.0}M/S", self.player.glide_vel.length())
        } else if self.player.fly_mode {
            let spd = self.player.last_fly_speed_mps;
            if spd >= 1000.0 {
                format!("FLY {:.1}KM/S", spd / 1000.0)
            } else {
                format!("FLY {:.0}M/S", spd)
            }
        } else if self.player.crouching {
            "CROUCH".to_string()
        } else {
            "WALK".to_string()
        };
        let (_, build_name) = BUILD_PALETTE[self.selected_mat_idx];
        let discovery_label = self
            .discovery_notice
            .as_ref()
            .filter(|(_, t)| t.elapsed().as_secs_f32() < 4.5)
            .map(|(lbl, _)| lbl.as_str());
        let view = HudViewState {
            seed: self.seed,
            fps: self.current_fps,
            fps_cap: self.fps_cap,
            frame_ms: self.current_frame_ms,
            extent_w,
            extent_h,
            pos: self.player.feet_position_f32(),
            mode_label: &mode_label,
            stats: self.last_stats,
            stream_loaded: self.stream_loaded,
            stream_pending: self.stream_pending,
            frustum_frozen: self.frozen_cull_vp.is_some(),
            cloud_mode: self.cloud_mode,
            shadows_enabled: self.shadows_enabled,
            wireframe: self.wireframe,
            cursor_locked: self.cursor_locked,
            greedy_ratio: self.greedy_ratio,
            total_naive_quads: self.total_naive_quads,
            total_greedy_quads: self.total_greedy_quads,
            vram_mb: self.vram_mb,
            hit,
            total_edited_voxels: self.total_edited_voxels,
            selected_mat_idx: self.selected_mat_idx,
            brush_radius_m: self.brush_radius_m,
            holding_cluster: self.gravity_gun.held_idx.is_some(),
            build_name,
            weather_label: self.weather.mode.label(),
            biome_label: weather::biome_label(self.weather.active_biome),
            discovery_label,
        };
        draw_debug_hud(&mut self.hud_canvas, &view);
        if let Some(state) = self.render.as_mut() {
            state.pipeline.update_hud(self.hud_canvas.as_bytes());
        }
    }

    fn next_random_seed(&self) -> u64 {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0x9E37_79B9_7F4A_7C15);
        let mut x = self.seed ^ nanos.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        x ^= x >> 31;
        let s = (x % 899_999) + 100_000;
        if s == self.seed { s + 1 } else { s }
    }

    fn rebuild_world_for_seed(&mut self, new_seed: u64) {
        self.seed = new_seed;
        self.pending_world_rebuild = false;
        let t0 = Instant::now();

        // Oyuncu yerdeyse yeni dünyanın güvenli yüzeyine yerleştir; uçuş/yörüngedeyse irtifasını koru
        if !self.player.fly_mode && !self.player.glide_mode {
            let (scenic_feet, scenic_target) = find_scenic_spawn(new_seed);
            let dir = (scenic_target - (scenic_feet + Vec3::Y * 1.75)).normalize_or_zero();
            self.player.feet_pos = scenic_feet.as_dvec3();
            self.player.pitch = dir.y.clamp(-0.99, 0.99).asin();
            self.player.yaw = dir.z.atan2(dir.x);
            self.player.vel_y = 0.0;
        } else {
            let cur = self.player.feet_position_f32();
            let surf_y = sample_landscape_height_m(cur.x, cur.z, new_seed);
            if !self.player.fly_mode && !self.player.glide_mode {
                self.player.feet_pos.y = (surf_y.max(LANDSCAPE_WATER_Y_M) + 0.65) as f64;
                self.player.vel_y = 0.0;
            } else if cur.y < surf_y + 2.0 {
                self.player.feet_pos.y = (surf_y + 4.0) as f64;
            }
        }
        let center = self.player.feet_position_f32();

        let built = build_landscape_parallel(new_seed, center);
        let init_len = built.initial_keys.len();
        self.world = EditableMicroWorld::new_from_chunks(new_seed, built.near_chunks);
        if !self.player.fly_mode && !self.player.glide_mode {
            let safe = ensure_safe_spawn_above_world(&self.world, self.player.feet_position_f32());
            self.player.feet_pos = safe.as_dvec3();
        }
        self.streamer = InfiniteChunkStreamer::new(new_seed, built.initial_keys);
        self.streamer.set_lod_quality(self.lod_quality);
        self.covered_parents.clear();
        self.stream_loaded = init_len;
        self.stream_pending = 0;
        self.total_naive_quads = built.total_naive_quads;
        self.total_greedy_quads = built.total_greedy_quads;
        self.total_edited_voxels = 0;
        let vram_bytes = built.vertices.len() * std::mem::size_of::<VoxelVertex>()
            + built.indices.len() * std::mem::size_of::<u32>();
        self.vram_mb = vram_bytes as f32 / (1024.0 * 1024.0);
        self.greedy_ratio =
            built.total_naive_quads as f32 / built.total_greedy_quads.max(1) as f32;

        if let Some(state) = self.render.as_mut() {
            unsafe {
                let _ = state.ctx.device.device_wait_idle();
            }
            state.pipeline.destroy(&state.ctx);
            state.pipeline = VoxelMeshPipeline::new(
                &state.ctx,
                bytemuck::cast_slice(&built.vertices),
                bytemuck::cast_slice(&built.indices),
                built.chunks,
            )
            .expect("Yeni seed icin VoxelMeshPipeline olusturulamadi");
            let atlas = get_or_build_atlas(new_seed);
            state.pipeline.update_planet_atlas(&atlas.to_gpu_rgba32f());
        }
        self.menu_dirty = true;
        self.map_dirty = true;
        println!(
            "[Mirugeng] Yeni dunya olusturuldu (SEED: {}, {:.0} ms).",
            new_seed,
            t0.elapsed().as_secs_f32() * 1000.0
        );
    }

    fn refresh_map(&mut self) {
        draw_world_map_2d(
            &mut self.hud_canvas,
            self.seed,
            self.player.feet_position_f32(),
            self.map_layer,
            self.genesis_active,
            self.pending_world_rebuild,
        );
        if let Some(state) = self.render.as_mut() {
            state.pipeline.update_hud(self.hud_canvas.as_bytes());
        }
        self.map_dirty = false;
    }

    fn render_frame(&mut self, event_loop: &ActiveEventLoop) {
        let now = Instant::now();
        let dt = (now - self.last_frame_time).as_secs_f32().min(0.1);
        self.last_frame_time = now;

        if self.demo_edit_pending && self.render.is_some() {
            self.demo_edit_pending = false;
            self.run_demo_edit();
        }

        let ui_blocking = self.menu_open || self.map_open;
        let prev_feet = self.player.feet_pos;
        if !ui_blocking {
            self.player.update(dt, &self.pressed_keys, &self.world);
        }
        {
            let eye = self.player.eye_position();
            let (forward, _, _) = self.player.basis();
            self.weather.update(dt, eye.x, eye.y, eye.z, self.seed);
            if !ui_blocking {
                let new_feet = self.player.feet_pos;
                let horiz_speed = ((new_feet.x - prev_feet.x).hypot(new_feet.z - prev_feet.z)
                    as f32)
                    / dt.max(0.001);
                let feet_f32 = self.player.feet_position_f32();
                let in_water = self.world.is_water_at(feet_f32 + Vec3::Y * 0.8);
                let ground_v = EditableMicroWorld::world_to_voxel(feet_f32 - Vec3::Y * 0.15);
                let ground_mat = self.world.get_voxel(ground_v[0], ground_v[1], ground_v[2]);
                let rain_intensity = self.weather.weather_params()[0];
                let wp = self.weather.wind_params();
                let wind_speed = (wp[0] * wp[0] + wp[1] * wp[1]).sqrt();
                self.ambient_audio.update(
                    dt,
                    horiz_speed,
                    self.player.grounded,
                    in_water,
                    self.player.fly_mode,
                    self.player.glide_mode,
                    self.player.vel_y,
                    ground_mat,
                    rain_intensity,
                    wind_speed,
                );
            }
            self.gravity_gun.step(
                dt,
                &self.world,
                eye,
                forward,
                self.render.as_mut().map(|r| &mut r.pipeline),
            );
            let water_rebuilt = self.water_sim.update(dt, &mut self.world, eye, 96);
            if !water_rebuilt.is_empty() {
                let span_m = GREEDY_CHUNK_SIZE as f32 * MICRO_VOXEL_M;
                let uploads: Vec<DynamicChunkUpload<'_>> = water_rebuilt
                    .iter()
                    .map(|(key, origin, mesh)| DynamicChunkUpload {
                        key: (0, key.0, key.1, key.2),
                        origin: *origin,
                        voxel_m: MICRO_VOXEL_M,
                        span_m,
                        vertex_bytes: bytemuck::cast_slice(&mesh.vertices),
                        index_bytes: bytemuck::cast_slice(&mesh.indices),
                        index_count: mesh.indices.len() as u32,
                        water_vertex_bytes: bytemuck::cast_slice(&mesh.water_vertices),
                        water_index_bytes: bytemuck::cast_slice(&mesh.water_indices),
                        water_index_count: mesh.water_indices.len() as u32,
                        voxel_count: mesh.naive_quad_count / 6,
                    })
                    .collect();
                if let Some(state) = self.render.as_mut() {
                    if let Err(e) = state.pipeline.update_dynamic_chunks(&state.ctx, &uploads) {
                        eprintln!("[Mirugeng] Su akisi chunk guncelleme hatasi: {e}");
                    }
                }
            }
        }
        self.pump_infinite_streaming();

        if self.edit_cooldown > 0.0 {
            self.edit_cooldown = (self.edit_cooldown - dt).max(0.0);
        }
        if !ui_blocking && self.cursor_locked && self.edit_cooldown <= 0.0 {
            if self.left_mouse_held {
                self.apply_edit(false);
                self.edit_cooldown = EDIT_COOLDOWN_SECS;
            }
        }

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

        if self.map_open {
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
        let overlay_open = self.menu_open || self.map_open;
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

        let (forward, _, _) = self.player.basis();
        let brush_sphere = if !self.menu_open
            && !self.map_open
            && self.gravity_gun.held_idx.is_none()
        {
            if let Some(hit) = self.world.raycast(eye, forward, EDIT_REACH_M) {
                let hx = (hit.voxel[0] as f32 + 0.5) * MICRO_VOXEL_M;
                let hy = (hit.voxel[1] as f32 + 0.5) * MICRO_VOXEL_M;
                let hz = (hit.voxel[2] as f32 + 0.5) * MICRO_VOXEL_M;
                [hx - eye.x, hy - eye.y, hz - eye.z, self.brush_radius_m]
            } else {
                [0.0; 4]
            }
        } else {
            [0.0; 4]
        };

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
        if eye_f64.y < 1550.0 {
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

        state.pipeline.set_ssr_enabled(self.ssr_enabled);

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
            WindowEvent::CloseRequested => event_loop.exit(),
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
                                        } else {
                                            self.selected_mat_idx = 0;
                                            self.menu_dirty = true;
                                        }
                                    }
                                    KeyCode::Digit2 => {
                                        if self.map_open {
                                            self.genesis_active = false;
                                            self.map_layer = 1;
                                            self.map_dirty = true;
                                        } else {
                                            self.selected_mat_idx = 1;
                                            self.menu_dirty = true;
                                        }
                                    }
                                    KeyCode::Digit3 => {
                                        if self.map_open {
                                            self.genesis_active = false;
                                            self.map_layer = 2;
                                            self.map_dirty = true;
                                        } else {
                                            self.selected_mat_idx = 2;
                                            self.menu_dirty = true;
                                        }
                                    }
                                    KeyCode::Digit4 => {
                                        if self.map_open {
                                            self.genesis_active = false;
                                            self.map_layer = 3;
                                            self.map_dirty = true;
                                        } else {
                                            self.selected_mat_idx = 3;
                                            self.menu_dirty = true;
                                        }
                                    }
                                    KeyCode::Digit5 => {
                                        self.selected_mat_idx = 4;
                                        self.menu_dirty = true;
                                    }
                                    KeyCode::Digit6 => {
                                        self.selected_mat_idx = 5;
                                        self.menu_dirty = true;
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
                                                self.gravity_gun = GravityGunController::new();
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
            WindowEvent::MouseWheel { delta, .. } => {
                if !self.menu_open && !self.map_open {
                    let notches = match delta {
                        MouseScrollDelta::LineDelta(_, y) => y,
                        MouseScrollDelta::PixelDelta(p) => (p.y as f32) / 40.0,
                    };
                    if notches.abs() > 0.001 {
                        self.brush_radius_m =
                            (self.brush_radius_m * 1.18f32.powf(notches)).clamp(0.125, 5.0);
                        self.menu_dirty = true;
                    }
                }
            }
            WindowEvent::MouseInput { state, button, .. } => match button {
                MouseButton::Right => {
                    if self.cursor_locked {
                        let pressed = state == ElementState::Pressed;
                        self.right_mouse_held = pressed;
                        {
                            let eye = self.player.eye_position();
                            let (forward, _, _) = self.player.basis();
                            let grab_vox =
                                (self.brush_radius_m / MICRO_VOXEL_M).round().clamp(1.0, 10.0) as i32;
                            let dirty = self.gravity_gun.handle_right_mouse(
                                pressed,
                                &mut self.world,
                                self.seed,
                                eye,
                                forward,
                                grab_vox,
                            );
                            if !dirty.is_empty() {
                                if let Some(st) = self.render.as_mut() {
                                    GravityGunController::upload_dirty(
                                        &dirty,
                                        &st.ctx,
                                        &mut st.pipeline,
                                    );
                                }
                            }
                        }
                    } else {
                        self.right_mouse_looking = state == ElementState::Pressed;
                    }
                }
                MouseButton::Left => {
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
                    if state == ElementState::Pressed {
                        if !self.cursor_locked {
                            self.set_cursor_lock(true);
                        } else {
                            self.left_mouse_held = true;
                            if self.edit_cooldown <= 0.0 {
                                self.apply_edit(false);
                                self.edit_cooldown = EDIT_COOLDOWN_SECS;
                            }
                        }
                    } else {
                        self.left_mouse_held = false;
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
            if !self.menu_open && !self.map_open && (self.cursor_locked || self.right_mouse_looking) {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_find_scenic_spawn_is_above_water_and_surface() {
        for seed in [DEFAULT_WORLD_SEED, 123_456_789, 987_654_321] {
            let (feet, target) = find_scenic_spawn(seed);
            let surf = sample_landscape_height_m(feet.x, feet.z, seed);
            assert!(
                feet.y >= LANDSCAPE_WATER_Y_M + 2.0,
                "spawn below water for seed {seed}: {}",
                feet.y
            );
            assert!(
                feet.y >= surf + 0.4,
                "spawn buried under surface for seed {seed}: {} < {}",
                feet.y,
                surf
            );
            assert!((target - feet).length() > 10.0);
        }
    }

    #[test]
    fn test_find_biome_teleport_target_finds_all_biomes_above_water() {
        let origin = Vec3::new(0.0, LANDSCAPE_WATER_Y_M + 10.0, 0.0);
        for &(biome, label) in &DISCOVERY_TARGETS {
            let pos = find_biome_teleport_target(origin, DEFAULT_WORLD_SEED, biome)
                .unwrap_or_else(|| panic!("failed to find biome {label}"));
            let surf = sample_landscape_height_m(pos.x, pos.z, DEFAULT_WORLD_SEED);
            assert!(
                pos.y >= LANDSCAPE_WATER_Y_M + 2.0,
                "{label} underwater: {}",
                pos.y
            );
            assert!(pos.y >= surf + 0.5, "{label} buried: {} < {}", pos.y, surf);
        }
    }
}
