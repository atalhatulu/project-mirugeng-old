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
                    self.new_world_cfg,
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
                    self.launch_random_world();
                }
                2 => {
                    self.saved_worlds = list_saved_worlds();
                    self.start_screen = Some(StartScreen::LoadWorld);
                    self.hovered_menu_idx = None;
                }
                3 => {
                    self.world_name = "SU TEST SAHNESI".to_string();
                    self.start_async_world_load(
                        mirugeng_voxel::WATER_TEST_SCENE_SEED,
                        false,
                        false,
                    );
                }
                4 => event_loop.exit(),
                _ => {}
            },
            StartScreen::NewWorld => match idx {
                0 => self.active_field = NewWorldField::Name,
                1 => self.active_field = NewWorldField::Seed,
                2 => {
                    self.new_seed_buf = self.next_random_seed().to_string();
                }
                3 => {
                    self.new_world_cfg.size_idx =
                        (self.new_world_cfg.size_idx + 1) % mirugeng_voxel::WorldGenConfig::SIZE_COUNT;
                }
                4 => {
                    self.new_world_cfg.sea_idx =
                        (self.new_world_cfg.sea_idx + 1) % mirugeng_voxel::WorldGenConfig::SEA_COUNT;
                }
                5 => {
                    self.new_world_cfg.biome_idx =
                        (self.new_world_cfg.biome_idx + 1) % mirugeng_voxel::WorldGenConfig::BIOME_COUNT;
                }
                6 => {
                    self.new_world_cfg.mountain_idx = (self.new_world_cfg.mountain_idx + 1)
                        % mirugeng_voxel::WorldGenConfig::MOUNTAIN_COUNT;
                }
                7 => {
                    mirugeng_voxel::set_active_world_gen_config(self.new_world_cfg);
                    self.begin_landing_selection();
                }
                8 => {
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
            trees_enabled: self.trees_enabled,
            plants_enabled: self.plants_enabled,
            props_enabled: self.props_enabled,
            creatures_enabled: self.creatures_enabled,
            water_enabled: self.water_enabled,
            greedy_meshing_enabled: mirugeng_voxel::greedy_mesher::greedy_meshing_enabled(),
            view_mode_label,
            show_chunk_borders: self.show_chunk_borders,
            fps_cap: self.fps_cap,
            auto_sun: self.auto_sun,
            sun_phase: phase,
            fly_mode: self.player.fly_mode,
            master_volume: self.audio.master_volume,
            sfx_volume: self.audio.sfx_volume,
            ambience_volume: self.audio.ambience_volume,
            hovered_idx: self.hovered_menu_idx,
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
            match idx {
                0 => {
                    let order = [0u32, 1, 2, 3];
                    let pos = order.iter().position(|&m| m == self.cloud_mode).unwrap_or(1) as i32;
                    self.cloud_mode = order[(pos + step).rem_euclid(order.len() as i32) as usize];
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
                }
                _ => {}
            }
            self.menu_dirty = true;
            return;
        }

        if self.menu_tab == 5 {
            match idx {
                0 => self.trees_enabled = !self.trees_enabled,
                1 => self.plants_enabled = !self.plants_enabled,
                2 => self.props_enabled = !self.props_enabled,
                3 => self.creatures_enabled = !self.creatures_enabled,
                4 => self.water_enabled = !self.water_enabled,
                5 => {
                    let next = !mirugeng_voxel::greedy_mesher::greedy_meshing_enabled();
                    mirugeng_voxel::greedy_mesher::set_greedy_meshing_enabled(next);
                    self.reload_world_at_player();
                }
                6 => self.hiz_cull_enabled = !self.hiz_cull_enabled,
                7 => {
                    if self.frozen_cull_vp.is_some() {
                        self.frozen_cull_vp = None;
                    } else {
                        self.frozen_cull_vp = Some((self.last_vp, self.player.eye_position_f64()));
                    }
                }
                8 => {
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
                9 => self.show_chunk_borders = !self.show_chunk_borders,
                10 => {
                    self.trees_enabled = true;
                    self.plants_enabled = true;
                    self.props_enabled = true;
                    self.creatures_enabled = true;
                    self.water_enabled = true;
                    self.hiz_cull_enabled = true;
                    self.frozen_cull_vp = None;
                    self.debug_lod_colors = false;
                    self.random_face_colors = false;
                    self.show_chunk_borders = false;
                    if !mirugeng_voxel::greedy_mesher::greedy_meshing_enabled() {
                        mirugeng_voxel::greedy_mesher::set_greedy_meshing_enabled(true);
                        self.reload_world_at_player();
                    }
                }
                _ => {}
            }
            self.menu_dirty = true;
            return;
        }

        if self.menu_tab == 3 {
            match idx {
                0 => self.audio.adjust_master(delta as f32 * 0.05),
                1 => {
                    self.audio.adjust_sfx(delta as f32 * 0.05);
                    self.audio.play(crate::audio::SoundId::HitWood);
                }
                2 => self.audio.adjust_ambience(delta as f32 * 0.05),
                3 => {
                    if self.audio.master_volume <= 0.001 {
                        self.audio.adjust_master(0.80);
                    } else {
                        self.audio.adjust_master(-1.0);
                    }
                }
                4 => self.audio.reset_volumes(),
                5 => {
                    self.menu_open = false;
                    self.set_cursor_lock(true);
                }
                6 => {
                    self.save_current_world();
                    event_loop.exit();
                }
                _ => {}
            }
            self.menu_dirty = true;
            return;
        }

        if self.menu_tab == 1 {
            // LOD 0..9 sınırları (Sol tık: +1, Sağ tık: -1)
            if idx < 10 {
                let cur = self.streamer.lod_radii()[idx];
                self.streamer.set_lod_radius(idx, cur + delta);
            } else if idx == 10 {
                self.render_chunks = 512;
                self.lod_quality = 1;
                self.streamer.set_render_chunks(512);
            }
            self.menu_dirty = true;
            return;
        }

        if self.menu_tab == 2 {
            match idx {
                0 => {
                    self.fog_density_mult =
                        (self.fog_density_mult + delta as f32 * 0.25).clamp(0.0, 4.0);
                }
                1 => {
                    self.forest_mist_mult =
                        (self.forest_mist_mult + delta as f32 * 0.25).clamp(0.0, 3.0);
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
                5 => {
                    self.menu_open = false;
                    self.map_open = true;
                    self.map_dirty = true;
                }
                6 => self.wireframe = !self.wireframe,
                7 => {
                    self.render_chunks = 512;
                    self.lod_quality = 1;
                    self.streamer.set_render_chunks(512);
                    self.fog_density_mult = 1.0;
                    self.forest_mist_mult = 1.0;
                    self.chunk_drain_per_frame = 16;
                    self.forward_shift_ratio = 0.35;
                    self.streamer.set_forward_shift_ratio(0.35);
                }
                8 => {
                    self.menu_open = false;
                    self.set_cursor_lock(true);
                }
                9 => {
                    self.save_current_world();
                    event_loop.exit();
                }
                _ => {}
            }
            self.menu_dirty = true;
            return;
        }

        // Sekme 0: GENEL
        match idx {
            0 => {
                self.menu_open = false;
                self.set_cursor_lock(true);
            }
            1 => {
                let next_q = (self.lod_quality as i32 + delta).rem_euclid(4) as u8;
                self.lod_quality = next_q;
                self.render_chunks = match next_q {
                    0 => 128,
                    1 => 384,
                    2 => 768,
                    _ => 1536,
                };
                self.streamer.set_render_chunks(self.render_chunks);
                self.last_flora_key = None;
            }
            2 => {
                let order = [0u32, 1, 2, 3];
                let pos = order.iter().position(|&m| m == self.cloud_mode).unwrap_or(1) as i32;
                let step = if delta >= 0 { 1 } else { -1 };
                self.cloud_mode = order[(pos + step).rem_euclid(order.len() as i32) as usize];
            }
            3 => {
                const LEVELS: [f32; 4] = [0.0, 0.45, 1.35, 3.20];
                let cur = if self.fog_density_mult <= 0.01 {
                    0i32
                } else if self.fog_density_mult < 0.85 {
                    1
                } else if self.fog_density_mult < 2.20 {
                    2
                } else {
                    3
                };
                self.fog_density_mult = LEVELS[(cur + delta).rem_euclid(4) as usize];
            }
            4 => {
                const LEVELS: [f32; 4] = [0.0, 0.50, 1.25, 2.60];
                let cur = if self.forest_mist_mult <= 0.01 {
                    0i32
                } else if self.forest_mist_mult < 0.85 {
                    1
                } else if self.forest_mist_mult < 1.90 {
                    2
                } else {
                    3
                };
                self.forest_mist_mult = LEVELS[(cur + delta).rem_euclid(4) as usize];
            }
            5 => self.shadows_enabled = !self.shadows_enabled,
            6 => {
                self.fps_cap = match self.fps_cap {
                    60 => 120,
                    120 => 0,
                    _ => 60,
                };
            }
            7 => self.auto_sun = !self.auto_sun,
            8 => {
                let sy = self.sun_direction().y;
                self.sun_angle = if sy > 0.45 {
                    0.26
                } else if sy > 0.05 {
                    -1.25
                } else {
                    1.15
                };
            }
            9 => self.player.fly_mode = !self.player.fly_mode,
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

    pub(crate) fn refresh_profiler(&mut self, extent_w: u32, extent_h: u32) {
        let mode_label = if self.player.fly_mode { "FLY" } else { "WALK" };
        let view = HudViewState {
            seed: self.seed,
            fps: self.current_fps,
            fps_cap: self.fps_cap,
            frame_ms: self.current_frame_ms,
            extent_w,
            extent_h,
            pos: self.player.feet_position_f32(),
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
            vram_mb: self.last_stats.vram_total_mb,
            weather_label: self.weather.mode.label(),
            biome_label: weather::biome_label(self.weather.active_biome),
            discovery_label: None,
        };
        let ram_mb = read_process_ram_mb();
        crate::ui_menu::draw_profiler_overlay(&mut self.hud_canvas, &view, ram_mb);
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
