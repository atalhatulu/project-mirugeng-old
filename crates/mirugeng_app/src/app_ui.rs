//! Menü ve Debug HUD durum güncellemeleri.

use winit::event_loop::ActiveEventLoop;

use crate::ui_menu::{draw_debug_hud, draw_pause_menu, HudViewState, MenuViewState};
use crate::weather;
use crate::MirugengApp;

impl MirugengApp {
    pub(crate) fn refresh_menu(&mut self) {
        self.sys_mon.poll();
        let phase = self.sun_phase_label();
        let view_mode_label = if self.random_face_colors {
            "BLOK RENK (C)"
        } else if self.debug_lod_colors {
            "LOD RENK (V)"
        } else {
            "NORMAL"
        };
        let view = MenuViewState {
            tab: self.menu_tab,
            lod_quality: self.lod_quality,
            lod_radii: self.streamer.lod_radii(),
            fog_density_mult: self.fog_density_mult,
            forest_mist_mult: self.forest_mist_mult,
            chunk_drain_per_frame: self.chunk_drain_per_frame,
            forward_shift_ratio: self.forward_shift_ratio,
            weather_label: self.weather.mode.label(),
            wireframe: self.wireframe,
            cloud_mode: self.cloud_mode,
            cloud_min_y: self.cloud_min_y,
            cloud_max_y: self.cloud_max_y,
            cloud_coverage: self.cloud_coverage,
            shadows_enabled: self.shadows_enabled,
            hiz_cull_enabled: self.hiz_cull_enabled,
            cirrus_enabled: self.cirrus_enabled,
            frustum_frozen: self.frozen_cull_vp.is_some(),
            water_enabled: self.water_enabled,
            greedy_meshing_enabled: mirugeng_voxel::greedy_mesher::greedy_meshing_enabled(),
            view_mode_label,
            show_chunk_borders: self.show_chunk_borders,
            fps_cap: self.fps_cap,
            auto_sun: self.auto_sun,
            sun_phase: phase,
            fly_mode: self.player.fly_mode,
            windowed_mode: self.windowed_mode,
            window_res_label: crate::WINDOW_RESOLUTIONS
                [self.window_res_idx.min(crate::WINDOW_RESOLUTIONS.len() - 1)]
                .2,
            master_volume: self.audio.master_volume,
            sfx_volume: self.audio.sfx_volume,
            ambience_volume: self.audio.ambience_volume,
            hovered_idx: self.hovered_menu_idx,
            fps: self.current_fps,
            cpu_pct: self.sys_mon.cpu_pct,
            gpu_pct: self.sys_mon.gpu_pct,
            ram_mb: self.sys_mon.ram_mb,
            vram_mb: self.sys_mon.hw_vram_mb.unwrap_or(self.last_stats.vram_total_mb),
        };
        draw_pause_menu(&mut self.hud_canvas, &view);
        if let Some(state) = self.render.as_mut() {
            state.pipeline.update_hud(self.hud_canvas.as_bytes());
        }
        self.menu_dirty = false;
    }

    pub(crate) fn activate_menu_item(
        &mut self,
        idx: usize,
        delta: i32,
        event_loop: &ActiveEventLoop,
    ) {
        // Üst sekme geçişleri (100=GENEL, 101=LOD, 102=SIS/CHK, 103=SES)
        self.audio.play(crate::audio::SoundId::UiClick);
        if idx == crate::ui_menu::MENU_TAB_GENEL {
            self.menu_tab = 0;
            self.menu_dirty = true;
            return;
        } else if idx == crate::ui_menu::MENU_TAB_LOD {
            self.menu_tab = 1;
            self.menu_dirty = true;
            return;
        } else if idx == crate::ui_menu::MENU_TAB_SIS_CHUNK {
            self.menu_tab = 2;
            self.menu_dirty = true;
            return;
        } else if idx == crate::ui_menu::MENU_TAB_SES {
            self.menu_tab = 3;
            self.menu_dirty = true;
            return;
        } else if idx == crate::ui_menu::MENU_TAB_BULUT {
            self.menu_tab = 4;
            self.menu_dirty = true;
            return;
        } else if idx == crate::ui_menu::MENU_TAB_DEBUG {
            self.menu_tab = 5;
            self.menu_dirty = true;
            return;
        }

        if self.menu_tab == 4 {
            let step = if delta >= 0 { 1 } else { -1 };
            let mut settings_changed = false;
            match idx {
                0 => {
                    let order = [0u32, 1, 2, 3];
                    let pos = order.iter().position(|&m| m == self.cloud_mode).unwrap_or(1) as i32;
                    self.cloud_mode = order[(pos + step).rem_euclid(order.len() as i32) as usize];
                    settings_changed = true;
                }
                1 => {
                    self.cloud_min_y =
                        (self.cloud_min_y + step as f32 * 25.0).clamp(200.0, self.cloud_max_y - 60.0);
                }
                2 => {
                    self.cloud_max_y =
                        (self.cloud_max_y + step as f32 * 30.0).clamp(self.cloud_min_y + 60.0, 1100.0);
                }
                3 => {
                    self.cloud_coverage = (self.cloud_coverage + step as f32 * 0.05).clamp(0.10, 0.95);
                }
                4 => self.cirrus_enabled = !self.cirrus_enabled,
                5 => {
                    self.weather.cycle_mode();
                }
                6 => self.auto_sun = !self.auto_sun,
                7 => {
                    let sy = self.sun_direction().y;
                    self.sun_angle = if sy > 0.45 {
                        0.26
                    } else if sy > 0.05 {
                        -1.25
                    } else {
                        1.15
                    };
                }
                8 => {
                    self.cloud_mode = 1;
                    self.cloud_min_y = 335.0;
                    self.cloud_max_y = 520.0;
                    self.cloud_coverage = 0.56;
                    self.cirrus_enabled = true;
                    settings_changed = true;
                }
                _ => {}
            }
            if settings_changed {
            }
            self.menu_dirty = true;
            return;
        }

        if self.menu_tab == 5 {
            match idx {
                0 => self.water_enabled = !self.water_enabled,
                1 => {
                    let next = !mirugeng_voxel::greedy_mesher::greedy_meshing_enabled();
                    mirugeng_voxel::greedy_mesher::set_greedy_meshing_enabled(next);
                }
                2 => self.hiz_cull_enabled = !self.hiz_cull_enabled,
                3 => {
                    if self.frozen_cull_vp.is_some() {
                        self.frozen_cull_vp = None;
                    } else {
                        self.frozen_cull_vp = Some((self.last_vp, self.player.eye_position_f64()));
                    }
                }
                4 => {
                    if self.random_face_colors {
                        self.random_face_colors = false;
                        self.debug_lod_colors = false;
                    } else if self.debug_lod_colors {
                        self.debug_lod_colors = false;
                        self.random_face_colors = true;
                    } else {
                        self.debug_lod_colors = true;
                    }
                }
                5 => self.show_chunk_borders = !self.show_chunk_borders,
                6 => {
                    self.water_enabled = true;
                    self.hiz_cull_enabled = true;
                    self.frozen_cull_vp = None;
                    self.debug_lod_colors = false;
                    self.random_face_colors = false;
                    self.show_chunk_borders = false;
                    if !mirugeng_voxel::greedy_mesher::greedy_meshing_enabled() {
                        mirugeng_voxel::greedy_mesher::set_greedy_meshing_enabled(true);
                    }
                }
                _ => {}
            }
            self.menu_dirty = true;
            return;
        }

        if self.menu_tab == 3 {
            let mut settings_changed = false;
            match idx {
                0 => {
                    self.audio.adjust_master(delta as f32 * 0.05);
                    settings_changed = true;
                }
                1 => {
                    self.audio.adjust_sfx(delta as f32 * 0.05);
                    self.audio.play(crate::audio::SoundId::HitWood);
                    settings_changed = true;
                }
                2 => {
                    self.audio.adjust_ambience(delta as f32 * 0.05);
                    settings_changed = true;
                }
                3 => {
                    if self.audio.master_volume <= 0.001 {
                        self.audio.adjust_master(0.80);
                    } else {
                        self.audio.adjust_master(-1.0);
                    }
                    settings_changed = true;
                }
                4 => {
                    self.audio.reset_volumes();
                    settings_changed = true;
                }
                5 => {
                    self.menu_open = false;
                    self.set_cursor_lock(true);
                }
                6 => {
                    event_loop.exit();
                }
                _ => {}
            }
            if settings_changed {
            }
            self.menu_dirty = true;
            return;
        }

        if self.menu_tab == 1 {
            // 4-kademeli LOD 0..3 sınırları (Sol tık: +1, Sağ tık: -1)
            if idx < 4 {
                let cur = self.streamer.lod_radii()[idx];
                self.streamer.set_lod_radius(idx, cur + delta);
            } else if idx == 4 {
                self.lod_quality = 2;
                self.render_chunks = 256;
                self.streamer.set_lod_quality(2);
            }
            self.menu_dirty = true;
            return;
        }

        if self.menu_tab == 2 {
            let mut settings_changed = false;
            match idx {
                0 => {
                    self.fog_density_mult =
                        (self.fog_density_mult + delta as f32 * 0.25).clamp(0.0, 4.0);
                    settings_changed = true;
                }
                1 => {
                    self.forest_mist_mult =
                        (self.forest_mist_mult + delta as f32 * 0.25).clamp(0.0, 3.0);
                    settings_changed = true;
                }
                2 => {
                    const STEPS: [usize; 6] = [4, 8, 16, 24, 32, 48];
                    let pos = STEPS
                        .iter()
                        .position(|&s| s == self.chunk_drain_per_frame)
                        .unwrap_or(2) as i32;
                    let next = (pos + delta).clamp(0, (STEPS.len() - 1) as i32) as usize;
                    self.chunk_drain_per_frame = STEPS[next];
                }
                3 => {
                    const SHIFTS: [f32; 4] = [0.0, 0.20, 0.35, 0.50];
                    let pos = SHIFTS
                        .iter()
                        .position(|&s| (s - self.forward_shift_ratio).abs() < 0.05)
                        .unwrap_or(2) as i32;
                    let next = (pos + delta).clamp(0, (SHIFTS.len() - 1) as i32) as usize;
                    self.forward_shift_ratio = SHIFTS[next];
                    self.streamer
                        .set_forward_shift_ratio(self.forward_shift_ratio);
                }
                4 => {
                    self.weather.cycle_mode();
                }
                5 => self.wireframe = !self.wireframe,
                6 => {
                    self.lod_quality = 2;
                    self.render_chunks = 256;
                    self.streamer.set_lod_quality(2);
                    self.fog_density_mult = 1.0;
                    self.forest_mist_mult = 1.0;
                    self.chunk_drain_per_frame = 12;
                    self.forward_shift_ratio = 0.35;
                    self.streamer.set_forward_shift_ratio(0.35);
                    settings_changed = true;
                }
                7 => {
                    self.menu_open = false;
                    self.set_cursor_lock(true);
                }
                8 => {
                    event_loop.exit();
                }
                _ => {}
            }
            if settings_changed {
            }
            self.menu_dirty = true;
            return;
        }

        // Sekme 0: GENEL
        let mut settings_changed = false;
        match idx {
            0 => {
                self.menu_open = false;
                self.set_cursor_lock(true);
            }
            1 => {
                self.windowed_mode = !self.windowed_mode;
                self.apply_window_mode();
                settings_changed = true;
            }
            2 => {
                let len = crate::WINDOW_RESOLUTIONS.len() as i32;
                let step = if delta >= 0 { 1 } else { -1 };
                self.window_res_idx = (self.window_res_idx as i32 + step).rem_euclid(len) as usize;
                self.windowed_mode = true;
                self.apply_window_mode();
                settings_changed = true;
            }
            3 => {
                self.cloud_mode = if self.cloud_mode > 0 { 0 } else { 2 };
                settings_changed = true;
            }
            4 => {
                self.shadows_enabled = !self.shadows_enabled;
                settings_changed = true;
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
            7 => self.player.fly_mode = !self.player.fly_mode,
            8 => {
                event_loop.exit();
            }
            _ => {}
        }
        let _ = settings_changed;
        self.menu_dirty = true;
    }

    pub(crate) fn refresh_hud(&mut self, extent_w: u32, extent_h: u32) {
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
        self.sys_mon.poll();
        let p_pos = self.player.feet_position_f32();
        let ground_y = mirugeng_voxel::sample_landscape_height_m(p_pos.x, p_pos.z, self.seed);
        let build_hud_str = (self.tool_mode == crate::build_mode::ToolMode::Build)
            .then(|| self.build.hud_label(self.build_preview_extents, self.build_snapped));
        let view = HudViewState {
            seed: self.seed,
            fps: self.current_fps,
            fps_cap: self.fps_cap,
            frame_ms: self.current_frame_ms,
            extent_w,
            extent_h,
            pos: p_pos,
            mode_label: &mode_label,
            stats: self.last_stats,
            stream_loaded: self.stream_loaded,
            stream_pending: self.stream_pending,
            stream_vis_loaded: self.stream_vis_loaded,
            stream_vis_pending: self.stream_vis_pending,
            stream_unseen_loaded: self.stream_unseen_loaded,
            stream_unseen_pending: self.stream_unseen_pending,
            frustum_frozen: self.frozen_cull_vp.is_some(),
            cloud_mode: self.cloud_mode,
            shadows_enabled: self.shadows_enabled,
            wireframe: self.wireframe,
            cursor_locked: self.cursor_locked,
            greedy_ratio: self.greedy_ratio,
            weather_label: self.weather.mode.label(),
            biome_label: weather::biome_label(self.weather.active_biome),
            discovery_label: None,
            cpu_pct: self.sys_mon.cpu_pct,
            gpu_pct: self.sys_mon.gpu_pct,
            ram_mb: self.sys_mon.ram_mb,
            hw_vram_mb: self.sys_mon.hw_vram_mb,
            sun_angle: self.sun_angle,
            time_scale: self.time_scale,
            yaw_deg: self.player.yaw.to_degrees(),
            pitch_deg: self.player.pitch.to_degrees(),
            ground_y,
            held_voxels: self
                .debris
                .held_voxel_count()
                .or_else(|| self.inspected_body_info.map(|(v, _, _)| v)),
            held_mass_kg: self
                .debris
                .held_mass_kg()
                .or_else(|| self.inspected_body_info.map(|(_, kg, _)| kg)),
            held_mat_label: self
                .debris
                .held_dominant_material()
                .or_else(|| self.inspected_body_info.map(|(_, _, m)| m))
                .map(mirugeng_voxel::material::tr_label),
            build_hud_label: build_hud_str.as_deref(),
        };
        draw_debug_hud(&mut self.hud_canvas, &view);
        if let Some(state) = self.render.as_mut() {
            state.pipeline.update_hud(self.hud_canvas.as_bytes());
        }
    }

    pub(crate) fn refresh_profiler(&mut self, extent_w: u32, extent_h: u32) {
        self.sys_mon.poll();
        let mode_label = if self.player.fly_mode { "FLY" } else { "WALK" };
        let p_pos = self.player.feet_position_f32();
        let ground_y = mirugeng_voxel::sample_landscape_height_m(p_pos.x, p_pos.z, self.seed);
        let build_hud_str = (self.tool_mode == crate::build_mode::ToolMode::Build)
            .then(|| self.build.hud_label(self.build_preview_extents, self.build_snapped));
        let view = HudViewState {
            seed: self.seed,
            fps: self.current_fps,
            fps_cap: self.fps_cap,
            frame_ms: self.current_frame_ms,
            extent_w,
            extent_h,
            pos: p_pos,
            mode_label,
            stats: self.last_stats,
            stream_loaded: self.stream_loaded,
            stream_pending: self.stream_pending,
            stream_vis_loaded: self.stream_vis_loaded,
            stream_vis_pending: self.stream_vis_pending,
            stream_unseen_loaded: self.stream_unseen_loaded,
            stream_unseen_pending: self.stream_unseen_pending,
            frustum_frozen: self.frozen_cull_vp.is_some(),
            cloud_mode: self.cloud_mode,
            shadows_enabled: self.shadows_enabled,
            wireframe: self.wireframe,
            cursor_locked: self.cursor_locked,
            greedy_ratio: self.greedy_ratio,
            weather_label: self.weather.mode.label(),
            biome_label: weather::biome_label(self.weather.active_biome),
            discovery_label: None,
            cpu_pct: self.sys_mon.cpu_pct,
            gpu_pct: self.sys_mon.gpu_pct,
            ram_mb: self.sys_mon.ram_mb,
            hw_vram_mb: self.sys_mon.hw_vram_mb,
            sun_angle: self.sun_angle,
            time_scale: self.time_scale,
            yaw_deg: self.player.yaw.to_degrees(),
            pitch_deg: self.player.pitch.to_degrees(),
            ground_y,
            held_voxels: self
                .debris
                .held_voxel_count()
                .or_else(|| self.inspected_body_info.map(|(v, _, _)| v)),
            held_mass_kg: self
                .debris
                .held_mass_kg()
                .or_else(|| self.inspected_body_info.map(|(_, kg, _)| kg)),
            held_mat_label: self
                .debris
                .held_dominant_material()
                .or_else(|| self.inspected_body_info.map(|(_, _, m)| m))
                .map(mirugeng_voxel::material::tr_label),
            build_hud_label: build_hud_str.as_deref(),
        };
        crate::ui_menu::draw_profiler_overlay(&mut self.hud_canvas, &view);
        if let Some(state) = self.render.as_mut() {
            state.pipeline.update_hud(self.hud_canvas.as_bytes());
        }
    }
}

/// Linux `/proc` + `/sys/class/drm` üzerinden düşük maliyetli (0.5 sn aralıklı) CPU%, GPU%, RAM ve VRAM ölçer.
pub(crate) struct SystemMonitor {
    pub cpu_pct: f32,
    pub gpu_pct: Option<u32>,
    pub ram_mb: f32,
    pub hw_vram_mb: Option<f32>,
    prev_cpu_total: u64,
    prev_cpu_idle: u64,
    gpu_busy_path: Option<std::path::PathBuf>,
    vram_used_path: Option<std::path::PathBuf>,
    last_poll: std::time::Instant,
    initialized: bool,
}

impl SystemMonitor {
    pub(crate) fn new() -> Self {
        let mut gpu_busy_path = None;
        let mut vram_used_path = None;
        for card in 0..8 {
            let base = format!("/sys/class/drm/card{card}/device");
            let busy = std::path::PathBuf::from(format!("{base}/gpu_busy_percent"));
            if gpu_busy_path.is_none() && busy.exists() {
                gpu_busy_path = Some(busy);
            }
            let vram = std::path::PathBuf::from(format!("{base}/mem_info_vram_used"));
            if vram_used_path.is_none() && vram.exists() {
                vram_used_path = Some(vram);
            }
        }
        let (prev_cpu_total, prev_cpu_idle) = read_cpu_jiffies().unwrap_or((0, 0));
        Self {
            cpu_pct: 0.0,
            gpu_pct: None,
            ram_mb: read_process_ram_mb(),
            hw_vram_mb: None,
            prev_cpu_total,
            prev_cpu_idle,
            gpu_busy_path,
            vram_used_path,
            last_poll: std::time::Instant::now(),
            initialized: false,
        }
    }

    pub(crate) fn poll(&mut self) {
        if self.initialized && self.last_poll.elapsed().as_secs_f32() < 0.45 {
            return;
        }
        self.last_poll = std::time::Instant::now();
        self.initialized = true;
        self.ram_mb = read_process_ram_mb();
        if let Some((total, idle)) = read_cpu_jiffies() {
            let dt = total.saturating_sub(self.prev_cpu_total);
            let di = idle.saturating_sub(self.prev_cpu_idle);
            if dt > 0 {
                let busy = dt.saturating_sub(di) as f32;
                self.cpu_pct = ((busy / dt as f32) * 100.0).clamp(0.0, 100.0);
            }
            self.prev_cpu_total = total;
            self.prev_cpu_idle = idle;
        }
        if let Some(ref p) = self.gpu_busy_path {
            if let Ok(s) = std::fs::read_to_string(p) {
                if let Ok(v) = s.trim().parse::<u32>() {
                    self.gpu_pct = Some(v.min(100));
                }
            }
        }
        if let Some(ref p) = self.vram_used_path {
            if let Ok(s) = std::fs::read_to_string(p) {
                if let Ok(bytes) = s.trim().parse::<u64>() {
                    self.hw_vram_mb = Some(bytes as f32 / (1024.0 * 1024.0));
                }
            }
        }
    }
}

fn read_cpu_jiffies() -> Option<(u64, u64)> {
    let text = std::fs::read_to_string("/proc/stat").ok()?;
    let first = text.lines().next()?;
    let mut parts = first.split_whitespace();
    if parts.next()? != "cpu" {
        return None;
    }
    let vals: Vec<u64> = parts.filter_map(|s| s.parse::<u64>().ok()).collect();
    if vals.len() < 4 {
        return None;
    }
    let idle = vals[3].saturating_add(*vals.get(4).unwrap_or(&0));
    let total: u64 = vals.iter().copied().sum();
    Some((total, idle))
}

/// Linux `/proc/self/statm` üzerinden aktif işlemin gerçek fiziksel bellek (RSS, MB) kullanımını okur.
fn read_process_ram_mb() -> f32 {
    if let Ok(text) = std::fs::read_to_string("/proc/self/statm") {
        if let Some(rss_pages) = text.split_whitespace().nth(1).and_then(|s| s.parse::<u64>().ok())
        {
            return (rss_pages as f32 * 4096.0) / (1024.0 * 1024.0);
        }
    }
    0.0
}
