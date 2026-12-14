//! Mirugeng — Sade 1 km Ada Çekirdeği (`12.5 cm .. 1.0 m` mikro-voksel, yüksek FPS).

mod telemetry;

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Instant;

use glam::{DVec3, Mat4, Vec3};
use mirugeng_render::{
    ChunkUpload, DebugHudCanvas, FrameStats, IslandPipeline, VulkanContext, HUD_BG, HUD_CYAN,
    HUD_GOLD, HUD_GREEN, HUD_RED,
};
use mirugeng_voxel::{
    sample_island_height_m, ChunkKey, IslandStreamer, DEFAULT_SEED, WATER_Y_M,
};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{DeviceEvent, ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{CursorGrabMode, Window, WindowId};

use telemetry::SystemMonitor;

struct RenderState {
    window: Arc<Window>,
    ctx: VulkanContext,
    pipeline: IslandPipeline,
}

impl Drop for RenderState {
    fn drop(&mut self) {
        self.pipeline.destroy(&self.ctx);
    }
}

struct IslandApp {
    render: Option<RenderState>,
    streamer: IslandStreamer,
    covered_parents: HashSet<ChunkKey>,
    hud_canvas: DebugHudCanvas,
    sys_mon: SystemMonitor,
    show_hud: bool,
    cursor_locked: bool,
    // Oyuncu durumu
    pos: DVec3,
    vel_y: f32,
    yaw: f32,
    pitch: f32,
    fly_mode: bool,
    keys: HashSet<KeyCode>,
    // Zamanlama
    start_instant: Instant,
    last_frame: Instant,
    fps_timer: Instant,
    fps_frames: u32,
    current_fps: f32,
    current_ms: f32,
    last_stats: FrameStats,
    last_hud_refresh: Instant,
}

impl IslandApp {
    fn new() -> Self {
        let spawn = find_island_spawn(DEFAULT_SEED);
        let to_mtn = Vec3::new(20.0 - spawn.x as f32, 0.0, -155.0 - spawn.z as f32);
        let yaw = to_mtn.x.atan2(-to_mtn.z);
        Self {
            render: None,
            streamer: IslandStreamer::new(DEFAULT_SEED),
            covered_parents: HashSet::new(),
            hud_canvas: DebugHudCanvas::new(),
            sys_mon: SystemMonitor::new(),
            show_hud: true,
            cursor_locked: false,
            pos: spawn,
            vel_y: 0.0,
            yaw,
            pitch: -0.06,
            fly_mode: false,
            keys: HashSet::new(),
            start_instant: Instant::now(),
            last_frame: Instant::now(),
            fps_timer: Instant::now(),
            fps_frames: 0,
            current_fps: 0.0,
            current_ms: 0.0,
            last_stats: FrameStats::default(),
            last_hud_refresh: Instant::now(),
        }
    }

    fn set_cursor_lock(&mut self, locked: bool) {
        self.cursor_locked = locked;
        if let Some(st) = self.render.as_ref() {
            if locked {
                let _ = st
                    .window
                    .set_cursor_grab(CursorGrabMode::Locked)
                    .or_else(|_| st.window.set_cursor_grab(CursorGrabMode::Confined));
                st.window.set_cursor_visible(false);
            } else {
                let _ = st.window.set_cursor_grab(CursorGrabMode::None);
                st.window.set_cursor_visible(true);
            }
        }
    }

    fn update_movement(&mut self, dt: f32) {
        let dt = dt.clamp(0.0, 0.05);
        let fwd_xz = Vec3::new(self.yaw.sin(), 0.0, -self.yaw.cos());
        let right_xz = Vec3::new(self.yaw.cos(), 0.0, self.yaw.sin());
        let fwd_3d = Vec3::new(
            self.yaw.sin() * self.pitch.cos(),
            self.pitch.sin(),
            -self.yaw.cos() * self.pitch.cos(),
        );

        let mut move_dir = Vec3::ZERO;
        if self.keys.contains(&KeyCode::KeyW) {
            move_dir += if self.fly_mode { fwd_3d } else { fwd_xz };
        }
        if self.keys.contains(&KeyCode::KeyS) {
            move_dir -= if self.fly_mode { fwd_3d } else { fwd_xz };
        }
        if self.keys.contains(&KeyCode::KeyD) {
            move_dir += right_xz;
        }
        if self.keys.contains(&KeyCode::KeyA) {
            move_dir -= right_xz;
        }
        if self.fly_mode {
            if self.keys.contains(&KeyCode::Space) {
                move_dir.y += 1.0;
            }
            if self.keys.contains(&KeyCode::ControlLeft) || self.keys.contains(&KeyCode::KeyC) {
                move_dir.y -= 1.0;
            }
            let speed = if self.keys.contains(&KeyCode::ShiftLeft) {
                85.0
            } else {
                26.0
            };
            if move_dir.length_squared() > 1e-4 {
                let d = move_dir.normalize() * speed * dt;
                self.pos += d.as_dvec3();
            }
            self.vel_y = 0.0;
        } else {
            let in_water = self.pos.y < WATER_Y_M as f64 - 0.4;
            let speed = if in_water {
                5.8
            } else if self.keys.contains(&KeyCode::ShiftLeft) {
                10.5
            } else {
                6.2
            };
            if move_dir.length_squared() > 1e-4 {
                let d = move_dir.normalize() * speed * dt;
                self.pos.x += d.x as f64;
                self.pos.z += d.z as f64;
            }

            let ground_y =
                sample_island_height_m(self.pos.x as f32, self.pos.z as f32, DEFAULT_SEED) as f64;
            let on_ground = self.pos.y <= ground_y + 0.05;

            if in_water {
                if self.keys.contains(&KeyCode::Space) {
                    self.vel_y = 4.6;
                } else {
                    self.vel_y = (self.vel_y - 6.0 * dt).clamp(-3.5, 4.6);
                }
            } else if on_ground && self.keys.contains(&KeyCode::Space) {
                self.vel_y = 8.4;
            } else {
                self.vel_y -= 24.0 * dt;
            }
            self.pos.y += (self.vel_y * dt) as f64;
            if self.pos.y < ground_y {
                self.pos.y = ground_y;
                self.vel_y = 0.0;
            }
        }
    }

    fn view_proj(&self, aspect: f32) -> (Mat4, Mat4) {
        let dir = Vec3::new(
            self.yaw.sin() * self.pitch.cos(),
            self.pitch.sin(),
            -self.yaw.cos() * self.pitch.cos(),
        )
        .normalize();
        let view = Mat4::look_to_rh(Vec3::ZERO, dir, Vec3::Y);
        let mut proj = Mat4::perspective_rh(70.0_f32.to_radians(), aspect.max(0.1), 0.1, 1800.0);
        proj.y_axis.y *= -1.0; // Vulkan NDC Y-down
        let vp = proj * view;
        (vp, vp.inverse())
    }

    fn refresh_hud(&mut self) {
        self.sys_mon.poll();
        self.hud_canvas.clear();
        let gpu_s = self
            .sys_mon
            .gpu_pct
            .map(|g| format!("{g}%"))
            .unwrap_or_else(|| "N/A".to_string());
        let vram_s = self
            .sys_mon
            .vram_mb
            .map(|v| format!("{v:.0}MB"))
            .unwrap_or_else(|| "-".to_string());
        let mode_s = if self.fly_mode { "FLY" } else { "WALK" };
        let l0 = format!(
            "FPS:{:.0} ({:.1}MS) | CPU:{:.0}% GPU:{} RAM:{:.0}MB VRAM:{}",
            self.current_fps, self.current_ms, self.sys_mon.cpu_pct, gpu_s, self.sys_mon.ram_mb, vram_s
        );
        let l1 = format!(
            "CHK:{}/{} TRI:{}K POS:{:+.0},{:+.0},{:+.0} {} [F:UC F3:HUD]",
            self.last_stats.rendered_chunks,
            self.last_stats.total_chunks,
            self.last_stats.rendered_triangles / 1000,
            self.pos.x,
            self.pos.y - WATER_Y_M as f64,
            self.pos.z,
            mode_s
        );
        let max_load = self
            .sys_mon
            .cpu_pct
            .max(self.sys_mon.gpu_pct.unwrap_or(0) as f32);
        let c0 = if max_load >= 85.0 {
            HUD_RED
        } else if max_load >= 65.0 {
            HUD_GOLD
        } else {
            HUD_GREEN
        };
        self.hud_canvas.fill_rect(6, 6, 496, 16, HUD_BG);
        self.hud_canvas.draw_text_at(10, 10, &l0, c0, 1);
        self.hud_canvas.fill_rect(6, 24, 496, 16, HUD_BG);
        self.hud_canvas.draw_text_at(10, 28, &l1, HUD_CYAN, 1);

        if let Some(st) = self.render.as_mut() {
            st.pipeline.update_hud(self.hud_canvas.as_bytes());
        }
    }

    fn render_frame(&mut self, event_loop: &ActiveEventLoop) {
        let dt = self.last_frame.elapsed().as_secs_f32();
        self.last_frame = Instant::now();
        self.update_movement(dt);

        // Arka plan chunk akışından yeni chunk'ları GPU'ya yükle (kare başına maks 16)
        let tick = self.streamer.update(self.pos.as_vec3(), 16);
        if let Some(cov) = tick.covered_parents {
            self.covered_parents = cov;
        }
        if let Some(st) = self.render.as_mut() {
            for k in tick.removed {
                st.pipeline.remove_chunk(&st.ctx, k);
            }
            for ch in tick.added {
                let aabb_min = [
                    ch.origin[0] + ch.mesh.local_aabb_min[0],
                    ch.origin[1] + ch.mesh.local_aabb_min[1],
                    ch.origin[2] + ch.mesh.local_aabb_min[2],
                ];
                let aabb_max = [
                    ch.origin[0] + ch.mesh.local_aabb_max[0],
                    ch.origin[1] + ch.mesh.local_aabb_max[1],
                    ch.origin[2] + ch.mesh.local_aabb_max[2],
                ];
                let _ = st.pipeline.upsert_chunk(
                    &st.ctx,
                    ChunkUpload {
                        key: ch.key,
                        origin: ch.origin,
                        voxel_m: ch.voxel_m,
                        aabb_min,
                        aabb_max,
                        vertex_bytes: bytemuck::cast_slice(&ch.mesh.vertices),
                        index_bytes: bytemuck::cast_slice(&ch.mesh.indices),
                        index_count: ch.mesh.indices.len() as u32,
                        dir_index_counts: ch.mesh.dir_index_counts,
                        water_vertex_bytes: bytemuck::cast_slice(&ch.mesh.water_vertices),
                        water_index_bytes: bytemuck::cast_slice(&ch.mesh.water_indices),
                        water_index_count: ch.mesh.water_indices.len() as u32,
                        voxel_count: ch.mesh.voxel_count,
                    },
                );
            }
        }

        if self.show_hud && self.last_hud_refresh.elapsed().as_secs_f32() >= 0.25 {
            self.last_hud_refresh = Instant::now();
            self.refresh_hud();
        }

        let Some(st) = self.render.as_mut() else {
            return;
        };
        let size = st.window.inner_size();
        if size.width == 0 || size.height == 0 {
            return;
        }
        let frame = match st.ctx.begin_frame(size.width, size.height) {
            Ok(Some(f)) => f,
            Ok(None) => return,
            Err(e) => {
                eprintln!("[Mirugeng] begin_frame hatasi: {e}");
                event_loop.exit();
                return;
            }
        };
        if let Err(e) = st.pipeline.ensure_extent(&st.ctx) {
            eprintln!("[Mirugeng] ensure_extent hatasi: {e}");
            event_loop.exit();
            return;
        }

        let (image_index, cmd) = frame;
        let ext = st.ctx.swapchain.extent;
        let aspect = ext.width as f32 / ext.height.max(1) as f32;
        let (vp, inv_vp) = self.view_proj(aspect);
        let eye = DVec3::new(self.pos.x, self.pos.y + 1.65, self.pos.z);
        let sun_dir = Vec3::new(0.45, 0.72, -0.52).normalize();
        let time_s = self.start_instant.elapsed().as_secs_f32();

        let st = self.render.as_mut().unwrap();
        self.last_stats = st.pipeline.record_frame(
            &st.ctx,
            cmd,
            image_index,
            eye,
            vp,
            inv_vp,
            sun_dir,
            time_s,
            self.show_hud,
            &self.covered_parents,
        );

        if let Err(e) = st.ctx.end_frame(image_index, cmd, size.width, size.height) {
            eprintln!("[Mirugeng] end_frame hatasi: {e}");
            event_loop.exit();
            return;
        }

        self.fps_frames += 1;
        let elapsed = self.fps_timer.elapsed().as_secs_f32();
        if elapsed >= 0.35 {
            self.current_fps = self.fps_frames as f32 / elapsed;
            self.current_ms = (elapsed / self.fps_frames as f32) * 1000.0;
            self.fps_frames = 0;
            self.fps_timer = Instant::now();
        }
    }
}

fn find_island_spawn(seed: u64) -> DVec3 {
    let mut best_score = f32::NEG_INFINITY;
    let mut best = DVec3::new(0.0, WATER_Y_M as f64 + 10.0, 145.0);
    for gz in 6..=16 {
        for gx in -10..=10 {
            let cx = gx as f32 * 14.0;
            let cz = gz as f32 * 14.0;
            let h = sample_island_height_m(cx, cz, seed);
            if !(WATER_Y_M + 3.5..=WATER_Y_M + 24.0).contains(&h) {
                continue;
            }
            let slope = ((sample_island_height_m(cx + 2.5, cz, seed)
                - sample_island_height_m(cx - 2.5, cz, seed))
            .abs()
                + (sample_island_height_m(cx, cz + 2.5, seed)
                    - sample_island_height_m(cx, cz - 2.5, seed))
                .abs())
                / 5.0;
            if slope > 0.40 {
                continue;
            }
            let score = 20.0 - slope * 35.0 - cx.abs() * 0.04 - (cz - 150.0).abs() * 0.05;
            if score > best_score {
                best_score = score;
                best = DVec3::new(cx as f64, h as f64 + 0.5, cz as f64);
            }
        }
    }
    best
}

impl ApplicationHandler for IslandApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.render.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title("Mirugeng — 1 km Ada")
            .with_inner_size(LogicalSize::new(1280.0, 720.0));
        let window = Arc::new(
            event_loop
                .create_window(attrs)
                .expect("Pencere olusturulamadi"),
        );
        let size = window.inner_size();
        let ctx = VulkanContext::new(window.as_ref(), size.width, size.height)
            .expect("VulkanContext baslatilamadi");
        let pipeline = IslandPipeline::new(&ctx).expect("IslandPipeline baslatilamadi");
        self.render = Some(RenderState {
            window,
            ctx,
            pipeline,
        });
        self.set_cursor_lock(true);
        self.refresh_hud();
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(sz) => {
                if let Some(st) = self.render.as_mut() {
                    if sz.width > 0 && sz.height > 0 {
                        let _ = st.ctx.recreate_swapchain(sz.width, sz.height);
                    }
                }
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => {
                if !self.cursor_locked {
                    self.set_cursor_lock(true);
                }
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if let PhysicalKey::Code(code) = event.physical_key {
                    match event.state {
                        ElementState::Pressed => {
                            if !event.repeat {
                                match code {
                                    KeyCode::Escape => {
                                        if self.cursor_locked {
                                            self.set_cursor_lock(false);
                                        } else {
                                            event_loop.exit();
                                        }
                                    }
                                    KeyCode::KeyF => self.fly_mode = !self.fly_mode,
                                    KeyCode::F3 => {
                                        self.show_hud = !self.show_hud;
                                        if self.show_hud {
                                            self.refresh_hud();
                                        }
                                    }
                                    _ => {}
                                }
                            }
                            self.keys.insert(code);
                        }
                        ElementState::Released => {
                            self.keys.remove(&code);
                        }
                    }
                }
            }
            WindowEvent::RedrawRequested => {
                self.render_frame(event_loop);
            }
            _ => {}
        }
    }

    fn device_event(
        &mut self,
        _event_loop: &ActiveEventLoop,
        _device_id: winit::event::DeviceId,
        event: DeviceEvent,
    ) {
        if self.cursor_locked {
            if let DeviceEvent::MouseMotion { delta: (dx, dy) } = event {
                const SENS: f32 = 0.0022;
                self.yaw += dx as f32 * SENS;
                self.pitch = (self.pitch - dy as f32 * SENS).clamp(-1.52, 1.52);
            }
        }
    }

    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(st) = self.render.as_ref() {
            st.window.request_redraw();
        }
    }
}

fn main() {
    let event_loop = EventLoop::new().expect("EventLoop olusturulamadi");
    event_loop.set_control_flow(ControlFlow::Poll);
    let mut app = IslandApp::new();
    event_loop
        .run_app(&mut app)
        .expect("Uygulama dongusu hatayla sonlandi");
}
