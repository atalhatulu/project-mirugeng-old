//! Menü ve Debug HUD durum güncellemeleri.

use winit::event_loop::ActiveEventLoop;

use crate::ui_menu::{
    draw_debug_hud, draw_mode_wheel, draw_pause_menu, BuildPanelView, HudViewState,
    MenuViewState,
    MENU_TAB_BUILD, MENU_TAB_GENEL,
};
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
            lod_radii: self.streamer.lod_radii(),
            fog_density_mult: self.fog_density_mult,
            forest_mist_mult: self.forest_mist_mult,
            chunk_drain_per_frame: self.chunk_drain_per_frame,
            forward_shift_ratio: self.forward_shift_ratio,
            weather_label: self.weather.mode.label(),
            wireframe: self.wireframe,
            cloud_mode: self.cloud_mode,
            gi_quality: self.gi_quality,
            cloud_min_y: self.cloud_min_y,
            cloud_max_y: self.cloud_max_y,
            cloud_coverage: self.cloud_coverage,
            shadows_enabled: self.shadows_enabled,
            hiz_cull_enabled: self.hiz_cull_enabled,
            cirrus_enabled: self.cirrus_enabled,
            water_enabled: self.water_enabled,
            greedy_meshing_enabled: mirugeng_voxel::greedy_mesher::greedy_meshing_enabled(),
            view_mode_label,
            show_chunk_borders: self.show_chunk_borders,
            fsr_mode: self.fsr_mode,
            mirror_bounces: self.mirror_bounces,
            god_rays_enabled: self.god_rays_enabled,
            bloom_enabled: self.bloom_enabled,
            auto_exposure_enabled: self.auto_exposure_enabled,
            path_tracing: self.path_tracing,
            auto_sun: self.auto_sun,
            sun_phase: phase,
            fly_mode: self.player.fly_mode,
            windowed_mode: self.windowed_mode,
            window_res_label: crate::WINDOW_RESOLUTIONS
                [self.window_res_idx.min(crate::WINDOW_RESOLUTIONS.len() - 1)]
                .2,
            save_file_exists: crate::save_system::save_path().exists(),
            creative_mode: self.game_mode == crate::chat::GameMode::Creative,
            world_seed: self.seed,
            build_shape: self.build.shape,
            build_axis: self.build.axis_mode,
            build_size_idx: self.build.size_idx,
            weight_heatmap: self.show_weight_heatmap,
            carve_sphere: self.carve_sphere_mode,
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
        self.audio.play(crate::audio::SoundId::UiClick);
        if (MENU_TAB_GENEL..=MENU_TAB_BUILD).contains(&idx) {
            self.menu_tab = (idx - MENU_TAB_GENEL) as u8;
            self.menu_dirty = true;
            return;
        }
        let step = if delta >= 0 { 1 } else { -1 };
        match self.menu_tab {
            4 => match idx {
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
            },
            5 => match idx {
                0 => self.water_enabled = !self.water_enabled,
                1 => {
                    let next = !mirugeng_voxel::greedy_mesher::greedy_meshing_enabled();
                    mirugeng_voxel::greedy_mesher::set_greedy_meshing_enabled(next);
                }
                2 => self.hiz_cull_enabled = !self.hiz_cull_enabled,
                3 => {
                    self.show_weight_heatmap = !self.show_weight_heatmap;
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
                6 => self.god_rays_enabled = !self.god_rays_enabled,
                7 => self.bloom_enabled = !self.bloom_enabled,
                8 => self.auto_exposure_enabled = !self.auto_exposure_enabled,
                9 => self.toggle_path_tracing(),
                10 => {
                    self.water_enabled = true;
                    self.hiz_cull_enabled = true;
                    self.frozen_cull_vp = None;
                    self.debug_lod_colors = false;
                    self.random_face_colors = false;
                    self.show_chunk_borders = false;
                    self.god_rays_enabled = true;
                    self.bloom_enabled = true;
                    self.auto_exposure_enabled = true;
                    self.set_path_tracing(false);
                    if !mirugeng_voxel::greedy_mesher::greedy_meshing_enabled() {
                        mirugeng_voxel::greedy_mesher::set_greedy_meshing_enabled(true);
                    }
                }
                _ => {}
            },
            7 => match idx {
                0 => {
                    if self.build.shape.next() != self.build.shape {
                        self.build.shape = self.build.shape.next();
                    }
                }
                1 => {
                    self.build.axis_mode = self.build.axis_mode.step(step);
                }
                2 | 3 | 4 => {
                    let axis = idx - 2;
                    let max_i = (crate::CARVE_BOX_SIZES_M.len() - 1) as i32;
                    self.build.size_idx[axis] =
                        (self.build.size_idx[axis] as i32 + step).clamp(0, max_i) as usize;
                }
                5 => self.build.adjust_size(step, false, false, false),
                6 => self.perform_build_undo(),
                7 => self.perform_build_redo(),
                8 => {
                    self.build.drag_start = None;
                    self.build.drag_start_normal = None;
                    self.build.drag_extra_y = 0;
                    self.build.locked_preview = None;
                }
                9 => self.carve_sphere_mode = !self.carve_sphere_mode,
                10 => {
                    self.menu_open = false;
                    self.set_cursor_lock(true);
                }
                _ => {}
            },
            6 => match idx {
                0 => {
                    self.save_game_now(true);
                }
                1 => {
                    if self.load_game_from_disk() {
                        self.menu_open = false;
                        self.set_cursor_lock(true);
                    }
                }
                2 => {
                    self.regenerate_random_island();
                    self.menu_open = false;
                    self.set_cursor_lock(true);
                }
                3 => {
                    let next = if self.game_mode == crate::chat::GameMode::Creative {
                        crate::chat::GameMode::Survival
                    } else {
                        crate::chat::GameMode::Creative
                    };
                    self.set_game_mode(next);
                    self.toasts.push(
                        format!("MOD: {}", next.label()),
                        mirugeng_render::hud::HUD_CYAN,
                    );
                }
                _ => {}
            },
            3 => match idx {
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
                6 => event_loop.exit(),
                _ => {}
            },
            1 => {
                if idx < 4 {
                    let cur = self.streamer.lod_radii()[idx];
                    self.streamer.set_lod_radius(idx, cur + delta);
                } else if idx == 4 {
                    self.fsr_mode = (self.fsr_mode as i32 + step).rem_euclid(4) as u8;
                } else if idx == 5 {
                    self.lod_quality = 2;
                    self.render_chunks = 256;
                    self.streamer.set_lod_quality(2);
                    self.fsr_mode = 0;
                }
            }
            2 => match idx {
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
                    self.streamer.set_forward_shift_ratio(self.forward_shift_ratio);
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
                }
                7 => {
                    self.menu_open = false;
                    self.set_cursor_lock(true);
                }
                8 => event_loop.exit(),
                _ => {}
            },
            _ => match idx {
                0 => {
                    self.menu_open = false;
                    self.set_cursor_lock(true);
                }
                1 => {
                    self.windowed_mode = !self.windowed_mode;
                    self.apply_window_mode();
                }
                2 => {
                    let len = crate::WINDOW_RESOLUTIONS.len() as i32;
                    self.window_res_idx =
                        (self.window_res_idx as i32 + step).rem_euclid(len) as usize;
                    self.windowed_mode = true;
                    self.apply_window_mode();
                }
                3 => self.cloud_mode = if self.cloud_mode > 0 { 0 } else { 2 },
                4 => self.shadows_enabled = !self.shadows_enabled,
                5 => {
                    self.gi_quality = (self.gi_quality as i32 + step).rem_euclid(4) as u8;
                    self.gi_dirty = true;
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
                    self.mirror_bounces =
                        (self.mirror_bounces as i32 - 1 + step).rem_euclid(4) as u32 + 1;
                }
                9 => self.player.fly_mode = !self.player.fly_mode,
                10 => event_loop.exit(),
                _ => {}
            },
        }
        self.menu_dirty = true;
    }

    pub(crate) fn refresh_hud(&mut self, extent_w: u32, extent_h: u32) {
        if self.mode_wheel.open {
            self.hud_canvas.clear();
            draw_mode_wheel(
                &mut self.hud_canvas,
                self.tool_mode,
                self.mode_wheel.selected,
            );
            if let Some(state) = self.render.as_mut() {
                state.pipeline.update_hud(self.hud_canvas.as_bytes());
            }
            self.menu_dirty = false;
            return;
        }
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
        let build_hud_str = (self.tool_mode == crate::build_mode::ToolMode::Build).then(|| {
            self.build.hud_label(
                self.build_preview_extents,
                self.build_snapped,
                self.build_over_limit,
                self.build_preview_cost_units,
                self.build_preview_stock_units,
                self.build_preview_insufficient,
            )
        });
        let build_panel = (self.tool_mode == crate::build_mode::ToolMode::Build).then(|| {
            let ext = self
                .build_preview_extents
                .unwrap_or_else(|| self.build.size_m());
            let invalid = self.build_over_limit || self.build_preview_insufficient;
            let warning = self.build_preview_overlaps_player;
            let mut status = if self.build_over_limit {
                "LIMIT ASILDI - KUCULT".to_string()
            } else if self.build_preview_insufficient {
                "STOK YETERSIZ".to_string()
            } else if self.build.blueprint_active {
                let deg = self.build.blueprint.as_ref().map(|b| b.yaw_deg()).unwrap_or(0);
                if self.build.locked_preview.is_some() {
                    format!("SABLON {deg}° KILITLI | OK/PG: KAYDIR | SOL: BAS")
                } else {
                    format!("SABLON {deg}° | Q: DONDUR | SOL: BAS | ESC: CIK")
                }
            } else if self.build.locked_preview.is_some() {
                "KILITLI | OK/PGUP/DN: KAYDIR (+SHIFT INCE)".to_string()
            } else if self.build.drag_start.is_some() {
                if self.build_snapped {
                    "BITIS BEKLENIYOR (MIKNATISLI)".to_string()
                } else {
                    "BITIS BEKLENIYOR - SAG TIK: BITIR".to_string()
                }
            } else if self.build_snapped {
                "MIKNATISLI HIZALI | E: KILITLE".to_string()
            } else {
                "HAZIR | B: SEKIL | E: KILITLE | CTRL+C/V".to_string()
            };
            if warning && !invalid {
                status = "OYUNCU ALANI KORUNACAK".to_string();
            }
            let shape_lbl = if self.build.blueprint_active {
                let vox_n = self
                    .build
                    .blueprint
                    .as_ref()
                    .map(|b| b.voxels.len())
                    .unwrap_or(0);
                format!("SABLON ({vox_n} VOX)")
            } else if self.build.shape == crate::build_mode::BuildShape::Ramp {
                if self.build.ramp_inverted {
                    format!("RAMPA {} TERS", self.build.ramp_dir_label())
                } else {
                    format!("RAMPA {}", self.build.ramp_dir_label())
                }
            } else {
                self.build.shape.label().to_string()
            };
            BuildPanelView {
                title: format!(
                    "INSA | {shape_lbl} | {} | EKSEN {}",
                    mirugeng_voxel::material::tr_label(self.build.material()),
                    self.build.axis_mode.label()
                ),
                extents: if self.build.drag_start.is_some() {
                    format!(
                        "OLCU {:.2} X {:.2} X {:.2} M | TEKER:Y",
                        ext.x, ext.y, ext.z
                    )
                } else {
                    format!("OLCU {:.2} X {:.2} X {:.2} M", ext.x, ext.y, ext.z)
                },
                cost: if self.game_mode == crate::chat::GameMode::Creative {
                    let cost_vox = self.build_preview_cost_units as u64
                        * crate::inventory::INV_VOXELS_PER_ITEM;
                    format!(
                        "MALIYET {} VOX | STOK SINIRSIZ",
                        crate::inventory::format_compact_count(cost_vox)
                    )
                } else {
                    let cost_vox = self.build_preview_cost_units as u64
                        * crate::inventory::INV_VOXELS_PER_ITEM;
                    let stock_vox = self.build_preview_stock_units as u64
                        * crate::inventory::INV_VOXELS_PER_ITEM;
                    format!(
                        "MALIYET {} VOX | STOK {} VOX",
                        crate::inventory::format_compact_count(cost_vox),
                        crate::inventory::format_compact_count(stock_vox)
                    )
                },
                status,
                invalid,
                warning,
                shape: self.build.shape,
            }
        });
        let loaded_edited_keys = self.world.loaded_delta_lod0_keys();
        let view = HudViewState {
            seed: self.seed,
            fps: self.current_fps,
            fps_history: &self.fps_history,
            fps_hist_idx: self.fps_hist_idx,
            frame_ms: self.current_frame_ms,
            extent_w,
            extent_h,
            pos: p_pos,
            mode_label: &mode_label,
            stats: self.last_stats,
            stream_pending: self.stream_pending,
            frustum_frozen: self.frozen_cull_vp.is_some(),
            cpu_pct: self.sys_mon.cpu_pct,
            gpu_pct: self.sys_mon.gpu_pct,
            ram_mb: self.sys_mon.ram_mb,
            hw_vram_mb: self.sys_mon.hw_vram_mb,
            sun_angle: self.sun_angle,
            time_scale: self.time_scale,
            yaw_deg: self.player.yaw.to_degrees(),
            pitch_deg: self.player.pitch.to_degrees(),
            ground_y,
            holding_body: self.debris.has_held_body(),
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
            build_hud_invalid: self.build_over_limit || self.build_preview_insufficient,
            build_panel,
            debug_lod_colors: self.debug_lod_colors,
            show_chunk_borders: self.show_chunk_borders,
            edited_delta_chunks: self.world.delta_chunk_count(),
            loaded_edited_chunks: loaded_edited_keys.len(),
            pending_gpu_uploads: self.pending_gpu_chunk_uploads.len(),
            creative_mode: self.game_mode == crate::chat::GameMode::Creative,
        };
        draw_debug_hud(&mut self.hud_canvas, &view);
        let mode_label = format!("{} / {}", self.game_mode.label(), self.tool_mode.label());
        crate::inventory::draw_hotbar(&mut self.hud_canvas, &self.inventory, &mode_label);
        self.chat.draw(&mut self.hud_canvas);

        // Oyun içi 5 yeni HUD katmanı: Sol-Üst saat/mevsim/derece, Üst-Orta pusula,
        // Sol-Alt hayatta kalma göstergeleri ve Sağ-Üst canlı kare mini harita
        let player_pos = self.player.feet_position_f32();
        let hour_f = crate::gameplay_hud::sun_angle_to_hour(self.sun_angle);
        let temp_c = crate::gameplay_hud::compute_ambient_temp_c(
            player_pos,
            self.seed,
            hour_f,
            self.vitals.season_index(),
            &self.weather,
        );
        let starter_obj = (self.game_mode == crate::chat::GameMode::Survival)
            .then(|| {
                crate::gameplay_hud::survival_starter_objective(
                    &self.inventory,
                    !self.build.undo_stack.is_empty(),
                )
            })
            .flatten();
        crate::gameplay_hud::draw_clock_weather_hud(
            &mut self.hud_canvas,
            self.sun_angle,
            &self.vitals,
            temp_c,
            starter_obj,
        );
        crate::gameplay_hud::draw_compass_hud(&mut self.hud_canvas, self.player.yaw);
        crate::gameplay_hud::draw_survival_vitals_hud(
            &mut self.hud_canvas,
            &self.vitals,
            &self.inventory,
        );
        self.toasts.draw(&mut self.hud_canvas);
        let active_item = self.inventory.active_stack().map(|s| s.item);
        let swinging = self.mining.held || self.mouse_left_held;
        crate::gameplay_hud::write_held_viewmodel_params(
            &mut self.hud_canvas,
            active_item,
            self.player.bob_amp(),
            swinging,
        );
        let vig = self.vitals.low_vitals_vignette_u8(
            self.world_time,
            self.game_mode == crate::chat::GameMode::Creative,
        );
        crate::gameplay_hud::write_vignette_byte(&mut self.hud_canvas, vig);
        self.minimap.draw(
            &mut self.hud_canvas,
            player_pos,
            self.player.yaw,
            self.seed,
            self.flora_lists.as_slice(),
        );
        if let Some(state) = self.render.as_mut() {
            state.pipeline.update_hud(self.hud_canvas.as_bytes());
        }
    }

    pub(crate) fn refresh_inventory(&mut self) {
        let (ext_w, ext_h) = self
            .render
            .as_ref()
            .map(|s| (s.ctx.swapchain.extent.width, s.ctx.swapchain.extent.height))
            .unwrap_or((1280, 720));
        self.hud_canvas.clear();
        crate::inventory::draw_inventory_menu(
            &mut self.hud_canvas,
            &self.inventory,
            ext_w,
            ext_h,
            self.cursor_pos.0,
            self.cursor_pos.1,
        );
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
