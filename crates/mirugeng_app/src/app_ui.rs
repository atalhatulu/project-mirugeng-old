//! Menü, Debug HUD ve 2B Dünya Haritası durum güncellemeleri.

use winit::event_loop::ActiveEventLoop;

use crate::ui_menu::{
    draw_debug_hud, draw_pause_menu, draw_world_map_2d, HudViewState, MenuViewState,
};
use crate::weather;
use crate::{MirugengApp, EDIT_REACH_M};

impl MirugengApp {
    pub(crate) fn refresh_menu(&mut self) {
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

    pub(crate) fn activate_menu_item(&mut self, idx: usize, event_loop: &ActiveEventLoop) {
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
                1 => self.debug_lod_colors = !self.debug_lod_colors,
                2 => self.view_mode = (self.view_mode + 1) % 5,
                3 => self.wireframe = !self.wireframe,
                4 => {
                    if self.frozen_cull_vp.is_some() {
                        self.frozen_cull_vp = None;
                    } else {
                        self.frozen_cull_vp = Some((self.last_vp, self.player.eye_position_f64()));
                    }
                }
                5 => self.player.fly_mode = !self.player.fly_mode,
                6 => {
                    self.menu_open = false;
                    self.map_open = true;
                    self.map_dirty = true;
                }
                7 => {
                    self.menu_open = false;
                    self.set_cursor_lock(true);
                }
                _ => {}
            }
        }
        self.menu_dirty = true;
    }

    pub(crate) fn refresh_hud(&mut self, extent_w: u32, extent_h: u32) {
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
            weather_label: self.weather.mode.label(),
            biome_label: weather::biome_label(self.weather.active_biome),
            discovery_label,
        };
        draw_debug_hud(&mut self.hud_canvas, &view);
        if let Some(state) = self.render.as_mut() {
            state.pipeline.update_hud(self.hud_canvas.as_bytes());
        }
    }

    pub(crate) fn refresh_map(&mut self) {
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
}
