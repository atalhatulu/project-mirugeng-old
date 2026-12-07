//! Menü, Debug HUD ve 2B Dünya Haritası durum güncellemeleri.

use std::sync::atomic::Ordering;

use mirugeng_voxel::{atlas_uv_to_world_xz, get_or_build_atlas, parse_world_seed};
use winit::event_loop::ActiveEventLoop;

use crate::spawn::find_scenic_spawn;
use crate::start_menu::{
    draw_landing_selector, draw_load_world_menu, draw_loading_screen, draw_new_world_menu,
    draw_start_home, LandingHit, NewWorldField, StartScreen,
};
use crate::ui_menu::{
    draw_debug_hud, draw_pause_menu, draw_world_map_2d, HudViewState, MenuViewState,
};
use crate::weather;
use crate::world_save::list_saved_worlds;
use crate::MirugengApp;

impl MirugengApp {
    pub(crate) fn refresh_start_screen(&mut self) {
        let Some(screen) = self.start_screen else {
            return;
        };
        match screen {
            StartScreen::Home => {
                draw_start_home(&mut self.hud_canvas, self.hovered_menu_idx, self.saved_worlds.len());
            }
            StartScreen::NewWorld => {
                draw_new_world_menu(
                    &mut self.hud_canvas,
                    &self.new_name_buf,
                    &self.new_seed_buf,
                    self.active_field,
                    self.hovered_menu_idx,
                );
            }
            StartScreen::LoadWorld => {
                draw_load_world_menu(&mut self.hud_canvas, &self.saved_worlds, self.hovered_menu_idx);
            }
            StartScreen::LandingSelect => {
                draw_landing_selector(
                    &mut self.hud_canvas,
                    self.seed,
                    self.landing_target_xz.0,
                    self.landing_target_xz.1,
                    self.map_layer,
                    self.hovered_landing,
                );
            }
            StartScreen::Loading => {
                let (seed, stage, done, total) = if let Some(p) = self.pending_world_load.as_ref() {
                    (
                        p.seed,
                        p.stage.load(Ordering::Relaxed),
                        p.done_chunks.load(Ordering::Relaxed),
                        p.total_chunks.load(Ordering::Relaxed),
                    )
                } else {
                    (self.seed, 2, 1, 1)
                };
                draw_loading_screen(
                    &mut self.hud_canvas,
                    &self.world_name,
                    seed,
                    stage,
                    done,
                    total,
                );
            }
        }
        if let Some(state) = self.render.as_mut() {
            state.pipeline.update_hud(self.hud_canvas.as_bytes());
        }
        self.menu_dirty = false;
    }

    pub(crate) fn begin_landing_selection(&mut self) {
        let seed = if self.new_seed_buf.trim().is_empty() {
            self.next_random_seed()
        } else {
            parse_world_seed(&self.new_seed_buf)
        };
        self.seed = seed;
        let atlas = get_or_build_atlas(seed);
        if let Some(state) = self.render.as_mut() {
            state.pipeline.update_planet_atlas(&atlas.to_gpu_rgba32f());
        }
        let (scenic_feet, _) = find_scenic_spawn(seed);
        self.landing_target_xz = (scenic_feet.x, scenic_feet.z);
        self.player.feet_pos = glam::DVec3::new(0.0, 68_000.0, 0.0);
        self.player.fly_mode = true;
        self.map_layer = 3;
        self.start_screen = Some(StartScreen::LandingSelect);
        self.hovered_menu_idx = None;
        self.hovered_landing = None;
        self.menu_dirty = true;
    }

    pub(crate) fn activate_start_menu(&mut self, idx: usize, event_loop: &ActiveEventLoop) {
        let Some(screen) = self.start_screen else {
            return;
        };
        match screen {
            StartScreen::Home => match idx {
                0 => {
                    self.start_screen = Some(StartScreen::NewWorld);
                    self.active_field = NewWorldField::Name;
                    self.hovered_menu_idx = None;
                }
                1 => {
                    self.saved_worlds = list_saved_worlds();
                    self.start_screen = Some(StartScreen::LoadWorld);
                    self.hovered_menu_idx = None;
                }
                2 => {
                    self.world_name = "SU TEST SAHNESI".to_string();
                    self.start_async_world_load(
                        mirugeng_voxel::WATER_TEST_SCENE_SEED,
                        false,
                        false,
                    );
                }
                3 => event_loop.exit(),
                _ => {}
            },
            StartScreen::NewWorld => match idx {
                0 => self.active_field = NewWorldField::Name,
                1 => self.active_field = NewWorldField::Seed,
                2 => {
                    self.new_seed_buf = self.next_random_seed().to_string();
                }
                3 => self.begin_landing_selection(),
                4 => {
                    self.start_screen = Some(StartScreen::Home);
                    self.hovered_menu_idx = None;
                }
                _ => {}
            },
            StartScreen::LoadWorld => {
                if idx == 6 {
                    self.start_screen = Some(StartScreen::Home);
                    self.hovered_menu_idx = None;
                } else if let Some(w) = self.saved_worlds.get(idx).cloned() {
                    self.load_saved_world(w);
                }
            }
            StartScreen::LandingSelect | StartScreen::Loading => {}
        }
        self.menu_dirty = true;
    }

    pub(crate) fn activate_landing_hit(&mut self, hit: LandingHit) {
        match hit {
            LandingHit::MapUv(u, v) => {
                self.landing_target_xz = atlas_uv_to_world_xz(u, v);
                self.menu_dirty = true;
            }
            LandingHit::Confirm => {
                self.land_at_selected_spot();
            }
            LandingHit::Back => {
                self.start_screen = Some(StartScreen::NewWorld);
                self.hovered_landing = None;
                self.menu_dirty = true;
            }
        }
    }
    pub(crate) fn refresh_menu(&mut self) {
        let phase = self.sun_phase_label();
        let view = MenuViewState {
            lod_quality: self.lod_quality,
            cloud_mode: self.cloud_mode,
            shadows_enabled: self.shadows_enabled,
            fps_cap: self.fps_cap,
            auto_sun: self.auto_sun,
            sun_phase: phase,
            show_hud: self.show_hud,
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
            7 => self.player.fly_mode = !self.player.fly_mode,
            8 => {
                self.menu_open = false;
                self.map_open = true;
                self.map_dirty = true;
            }
            9 => self.show_hud = !self.show_hud,
            10 => {
                self.save_current_world();
                event_loop.exit();
            }
            _ => {}
        }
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
            total_naive_quads: self.total_naive_quads,
            total_greedy_quads: self.total_greedy_quads,
            vram_mb: self.vram_mb,
            weather_label: self.weather.mode.label(),
            biome_label: weather::biome_label(self.weather.active_biome),
            discovery_label,
        };
        draw_debug_hud(&mut self.hud_canvas, &view);
        if let Some((ref label, accent)) = self.look_label {
            let w = (label.chars().count() * 6 + 14).min(276);
            self.hud_canvas
                .fill_rect(0, 178, w, 18, mirugeng_render::HUD_BG);
            self.hud_canvas.fill_rect(0, 178, 3, 18, accent);
            self.hud_canvas
                .draw_text_at(7, 183, label, mirugeng_render::HUD_WHITE, 1);
        }
        crate::inventory::draw_hotbar_strip(&mut self.hud_canvas, &self.inventory);
        crate::console::draw_console_overlay(&mut self.hud_canvas, &self.console);
        if let Some(state) = self.render.as_mut() {
            state.pipeline.update_hud(self.hud_canvas.as_bytes());
        }
    }

    pub(crate) fn refresh_inventory(&mut self) {
        crate::inventory::draw_inventory_overlay(&mut self.hud_canvas, &self.inventory);
        if let Some(state) = self.render.as_mut() {
            state.pipeline.update_hud(self.hud_canvas.as_bytes());
        }
        self.menu_dirty = false;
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
