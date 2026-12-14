//! Kare-başı güncelleme, Vulkan sahne uniformları ve ekran görüntüsü alma (`MirugengApp`).

use std::thread;
use std::time::{Duration, Instant};

use glam::{DVec3, Vec3};
use mirugeng_render::{MeshSceneUniforms, SHADOW_MAP_RES};
use mirugeng_voxel::{sample_landscape_height_m, seed_planet_offset};
use winit::event_loop::ActiveEventLoop;
use winit::keyboard::KeyCode;

use crate::world_gen::compute_csm_matrices;
use crate::MirugengApp;

impl MirugengApp {
    pub(crate) fn render_frame(&mut self, event_loop: &ActiveEventLoop) {
        let now = Instant::now();
        let dt = (now - self.last_frame_time).as_secs_f32().min(0.1);
        self.last_frame_time = now;

        self.poll_async_world_load();

        let ui_blocking = self.menu_open
            || self.map_open
            || self.inventory.open
            || self.console.open
            || self.start_screen.is_some();
        if !ui_blocking {
            let prev_grounded = self.player.grounded;
            let prev_vel_y = self.player.vel_y;
            let world_ref = &self.world;
            let inv_ref = &self.inventory;
            let seed = self.seed;
            // Hayatta kalma modunda enerji 0 iken Shift sprint'i geçici olarak durdurulur
            let exhaust_block =
                self.inventory.survival_mode && self.inventory.vitals.energy <= 1.0 && !self.player.fly_mode;
            let move_keys_owned;
            let keys_ref = if exhaust_block
                && (self.pressed_keys.contains(&KeyCode::ShiftLeft)
                    || self.pressed_keys.contains(&KeyCode::ShiftRight))
            {
                move_keys_owned = self
                    .pressed_keys
                    .iter()
                    .copied()
                    .filter(|k| !matches!(k, KeyCode::ShiftLeft | KeyCode::ShiftRight))
                    .collect();
                &move_keys_owned
            } else {
                &self.pressed_keys
            };
            self.player.update_with_terrain_queries_f64(
                dt,
                keys_ref,
                |p| world_ref.is_solid_at_f64(p) || inv_ref.is_solid_at(p.as_vec3()),
                |p| world_ref.is_water_at(p),
                |x, z| sample_landscape_height_m(x, z, seed),
            );

            if self.inventory.survival_mode && !self.player.fly_mode {
                let feet_f32 = self.player.feet_position_f32();
                let deep_water_cushion = self.world.is_water_at(feet_f32)
                    && self.world.is_water_at(feet_f32 + Vec3::new(0.0, 0.75, 0.0));
                let mut fall_died = false;
                if !prev_grounded
                    && self.player.grounded
                    && !deep_water_cushion
                    && prev_vel_y < -10.5
                {
                    let dmg = self.inventory.vitals.apply_fall_damage(-prev_vel_y);
                    if dmg >= 1.0 {
                        self.audio
                            .play_scaled(crate::audio::SoundId::HitSoft, 1.05, 0.0);
                        self.inventory
                            .set_toast(format!("-{} CAN (DUSME)", dmg.round() as i32));
                        self.menu_dirty = true;
                        fall_died = self.inventory.vitals.health <= 0.01;
                    }
                }
                let moving = self.pressed_keys.contains(&KeyCode::KeyW)
                    || self.pressed_keys.contains(&KeyCode::KeyA)
                    || self.pressed_keys.contains(&KeyCode::KeyS)
                    || self.pressed_keys.contains(&KeyCode::KeyD);
                let sprinting = !exhaust_block
                    && (self.pressed_keys.contains(&KeyCode::ShiftLeft)
                        || self.pressed_keys.contains(&KeyCode::ShiftRight));
                let eye = self.player.eye_position();
                let underwater = self.world.is_water_at(eye);
                let near_camp = self.inventory.is_near_campfire(self.player.feet_pos);
                let near_heat = near_camp
                    || self.inventory.objects.iter().any(|o| {
                        o.kind == crate::inventory::ItemKind::Furnace
                            && o.pos.distance_squared(self.player.feet_pos) <= 36.0
                    })
                    || matches!(
                        self.inventory.active_item(),
                        Some(
                            crate::inventory::ItemKind::Torch
                                | crate::inventory::ItemKind::Lantern
                        )
                    );
                let sun_dir_now = self.sun_direction();
                let target_temp = compute_ambient_temperature(
                    self.weather.active_biome,
                    sun_dir_now.y,
                    self.weather.rain_intensity,
                    self.weather.snow_intensity,
                    eye.y,
                    underwater,
                );
                let vitals_died = self.inventory.vitals.update(
                    dt,
                    sprinting,
                    moving,
                    underwater,
                    near_camp,
                );
                let climate_died = self
                    .inventory
                    .vitals
                    .update_climate(dt, target_temp, near_heat);
                if fall_died || vitals_died || climate_died {
                    let death_msg = if fall_died {
                        "DUSMEDEN OLDUN - YENIDEN DOGDUN"
                    } else if climate_died && self.inventory.vitals.temperature < 12.0 {
                        "DONARAK OLDUN - YENIDEN DOGDUN"
                    } else if climate_died && self.inventory.vitals.temperature > 90.0 {
                        "SICAKTAN OLDUN - YENIDEN DOGDUN"
                    } else {
                        "OLDUN - YENIDEN DOGDUN"
                    };
                    respawn_player_at_safe_ground(
                        &mut self.player,
                        &mut self.inventory,
                        &mut self.menu_dirty,
                        self.seed,
                        death_msg,
                    );
                } else if self.inventory.vitals.temperature < 12.0
                    && self.inventory.vitals.climate_toast_cooldown <= 0.0
                {
                    self.inventory.set_toast("DONUYORSUN! KAMP ATESI YAK");
                    self.inventory.vitals.climate_toast_cooldown = 6.0;
                    self.menu_dirty = true;
                } else if self.inventory.vitals.temperature > 90.0
                    && self.inventory.vitals.climate_toast_cooldown <= 0.0
                {
                    self.inventory
                        .set_toast("ASIRI SICAK! GOLGEYE VEYA SUYA GEC");
                    self.inventory.vitals.climate_toast_cooldown = 6.0;
                    self.menu_dirty = true;
                }
            }
        }
        {
            let eye = self.player.eye_position();
            self.weather.update(dt, eye.x, eye.y, eye.z, self.seed);
        }
        let moving_for_fx = !ui_blocking
            && (self.pressed_keys.contains(&KeyCode::KeyW)
                || self.pressed_keys.contains(&KeyCode::KeyA)
                || self.pressed_keys.contains(&KeyCode::KeyS)
                || self.pressed_keys.contains(&KeyCode::KeyD));
        let sprinting_for_fx = moving_for_fx
            && (self.pressed_keys.contains(&KeyCode::ShiftLeft)
                || self.pressed_keys.contains(&KeyCode::ShiftRight));
        let effects_was_active = self.effects.has_active_fx();
        if self.left_mouse_held
            && self.cursor_locked
            && !ui_blocking
            && self.inventory.drag_break_start.is_none()
        {
            self.hold_chop_cooldown -= dt;
            if self.hold_chop_cooldown <= 0.0 {
                self.hold_chop_cooldown = 0.34;
                self.perform_hold_harvest();
            }
        } else {
            self.hold_chop_cooldown = 0.0;
        }
        let player_center = self.player.feet_pos + DVec3::new(0.0, 0.85, 0.0);
        let collected_any = if self.start_screen.is_none() {
            let (fwd, _, _) = self.player.basis();
            self.effects
                .update_grab(dt, self.player.eye_position_f64(), fwd, self.seed);
            let world_ref = &self.world;
            self.effects.update_with_solid(
                dt,
                player_center,
                moving_for_fx,
                sprinting_for_fx,
                self.seed,
                &mut self.inventory,
                |p| world_ref.is_solid_at_f64(p),
            )
        } else {
            false
        };
        if collected_any {
            self.audio.play(crate::audio::SoundId::ItemPickup);
            self.menu_dirty = true;
            self.inventory.dirty_gpu = true;
        }
        if self.start_screen.is_none() {
            let eye = self.player.eye_position();
            let underwater = self.world.is_water_at(eye);
            self.audio.set_ambience(
                self.weather.wind.length(),
                self.weather.rain_intensity,
                eye.y,
                underwater,
            );
            if self.weather.take_thunder_trigger() && !underwater {
                self.audio.play(crate::audio::SoundId::Thunder);
            }
            let cur_in_water = self.player.is_in_water();
            if cur_in_water && !self.prev_in_water {
                self.audio.play(crate::audio::SoundId::SplashEnter);
            } else if !cur_in_water && self.prev_in_water {
                self.audio.play(crate::audio::SoundId::SplashExit);
            }
            self.prev_in_water = cur_in_water;

            let cur_grounded = self.player.grounded;
            if cur_grounded
                && !self.prev_grounded
                && !self.player.fly_mode
                && !self.player.glide_mode
                && !cur_in_water
            {
                self.audio.play(crate::audio::SoundId::Land);
            }
            self.prev_grounded = cur_grounded;

            if cur_grounded && moving_for_fx && !self.player.fly_mode && !self.player.glide_mode {
                let step_idx = (self.player.bob_phase() / std::f32::consts::PI).floor() as i32;
                if step_idx != self.prev_bob_step {
                    self.prev_bob_step = step_idx;
                    let step_snd = if cur_in_water {
                        crate::audio::SoundId::FootstepWater
                    } else {
                        let fx = (self.player.feet_pos.x / 0.125).floor() as i32;
                        let fy = ((self.player.feet_pos.y - 0.18) / 0.125).floor() as i32;
                        let fz = (self.player.feet_pos.z / 0.125).floor() as i32;
                        match self.world.get_voxel(fx, fy, fz) {
                            mirugeng_voxel::material::STONE
                            | mirugeng_voxel::material::MOSS_STONE
                            | mirugeng_voxel::material::BASALT
                            | mirugeng_voxel::material::WET_GRAVEL
                            | mirugeng_voxel::material::CRYSTAL => {
                                crate::audio::SoundId::FootstepStone
                            }
                            mirugeng_voxel::material::SAND
                            | mirugeng_voxel::material::VOLCANIC_SAND => {
                                crate::audio::SoundId::FootstepSand
                            }
                            mirugeng_voxel::material::SNOW => {
                                crate::audio::SoundId::FootstepSnow
                            }
                            mirugeng_voxel::material::WOOD
                            | mirugeng_voxel::material::BIRCH_WOOD => {
                                crate::audio::SoundId::FootstepWood
                            }
                            _ => crate::audio::SoundId::FootstepGrass,
                        }
                    };
                    let gain = if sprinting_for_fx { 1.05 } else { 0.80 };
                    self.audio.play_scaled(step_snd, gain, 0.0);
                }
            }
        } else {
            self.audio.set_ambience(2.0, 0.0, 120.0, false);
        }
        self.pump_infinite_streaming();

        // 1 tam gün-gece döngüsü = 48 dakika (2880 saniye)
        const DAY_CYCLE_SECONDS: f32 = 48.0 * 60.0;
        const SUN_RAD_PER_SEC: f32 = std::f32::consts::TAU / DAY_CYCLE_SECONDS;
        if self.auto_sun {
            self.sun_angle = (self.sun_angle + dt * SUN_RAD_PER_SEC).rem_euclid(std::f32::consts::TAU);
        }
        self.world_time += dt;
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
                if self.pending_world_rebuild {
                    let s = self.seed;
                    self.rebuild_world_for_seed(s);
                } else {
                    self.set_cursor_lock(true);
                }
            } else if stage != self.map_layer {
                self.map_layer = stage;
                self.map_dirty = true;
            }
        }

        let overlay_open = self.menu_open
            || self.map_open
            || self.inventory.open
            || self.profiler_open
            || self.start_screen.is_some();
        let look_target = if !overlay_open && !self.console.open {
            self.compute_look_target()
        } else {
            None
        };
        let new_look_label = look_target
            .as_ref()
            .map(|(_, _, _, lbl, acc)| (lbl.clone(), *acc));
        if new_look_label != self.look_label {
            self.look_label = new_look_label;
            self.menu_dirty = true;
        }

        if self.start_screen.is_some() {
            if self.start_screen == Some(crate::start_menu::StartScreen::Loading)
                || self.menu_dirty
                || self.total_frames == 0
            {
                self.refresh_start_screen();
            }
        } else if self.map_open {
            if self.map_dirty || self.total_frames == 0 {
                self.refresh_map();
            }
        } else if self.inventory.open {
            if self.menu_dirty || self.total_frames == 0 {
                self.refresh_inventory();
            }
        } else if self.menu_open {
            if self.menu_dirty || self.hud_timer.elapsed().as_secs_f32() >= 0.20 {
                self.refresh_menu();
                self.hud_timer = Instant::now();
            }
        } else if self.profiler_open {
            if self.menu_dirty || self.hud_timer.elapsed().as_secs_f32() >= 0.15 {
                if let Some(state) = self.render.as_ref() {
                    let ext = state.ctx.swapchain.extent;
                    self.refresh_profiler(ext.width, ext.height);
                    self.menu_dirty = false;
                    self.hud_timer = Instant::now();
                }
            }
        } else if self.total_frames == 0
            || self.menu_dirty
            || (self.screenshot_path.is_some() && self.total_frames == 30)
            || (self.show_hud && self.hud_timer.elapsed().as_secs_f32() >= 0.12)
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
        let (_seed_ox, _seed_oz) = seed_planet_offset(self.seed);
        let (brush_sphere, preview_he) = if let Some((center, he, mode_w, _, _)) = look_target {
            if self.inventory.drag_place_start.is_some() {
                let s = self.inventory.build_scale().max(0.125);
                let dims = (
                    ((he.x * 2.0) / s).round() as i32,
                    ((he.y * 2.0) / s).round() as i32,
                    ((he.z * 2.0) / s).round() as i32,
                );
                if self.inventory.drag_dims != Some(dims) {
                    self.inventory.drag_dims = Some(dims);
                    self.menu_dirty = true;
                }
            } else if self.inventory.drag_dims.is_some() {
                self.inventory.drag_dims = None;
                self.menu_dirty = true;
            }
            let rel = (center - eye_f64).as_vec3();
            ([rel.x, rel.y, rel.z, mode_w], [he.x, he.y, he.z])
        } else {
            ([0.0; 4], [0.0; 3])
        };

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
        let ground_y = mirugeng_voxel::sample_landscape_height_m(eye.x, eye.z, self.seed);
        let (vp, inv_vp) = self.player.view_proj(aspect, ground_y);
        self.last_vp = vp;
        let (cull_vp, cull_cam) = self.frozen_cull_vp.unwrap_or((vp, eye_f64));

        let overcast = self.weather.overcast();
        let day_t = ((sun_dir.y + 0.10) / 0.34).clamp(0.0, 1.0);
        let sunset_t = ((sun_dir.y + 0.16) / 0.24).clamp(0.0, 1.0)
            * (1.0 - ((sun_dir.y - 0.14) / 0.32).clamp(0.0, 1.0));
        // Biyom-duyarlı adaptif sis rengi ve yoğunluk çarpanı (bataklık/orman daha puslu, çöl/kanyon sıcak tozlu, volkan dumanlı, tundra serin)
        let (biome_fog_tint, biome_fog_mult) = match self.weather.active_biome {
            mirugeng_voxel::biome_gen::BiomeId::Plains => (Vec3::new(1.00, 1.02, 0.96), 0.96f32),
            mirugeng_voxel::biome_gen::BiomeId::Jungle => (Vec3::new(0.88, 1.02, 0.94), 1.18f32),
            mirugeng_voxel::biome_gen::BiomeId::Swamp => (Vec3::new(0.84, 0.94, 0.86), 1.24f32),
            mirugeng_voxel::biome_gen::BiomeId::TemperateForest => {
                (Vec3::new(0.98, 1.00, 0.96), 1.08f32)
            }
            mirugeng_voxel::biome_gen::BiomeId::Taiga => (Vec3::new(0.90, 0.96, 1.05), 1.06f32),
            mirugeng_voxel::biome_gen::BiomeId::Desert => (Vec3::new(1.12, 0.98, 0.80), 0.96f32),
            mirugeng_voxel::biome_gen::BiomeId::Badlands => (Vec3::new(1.14, 0.92, 0.78), 1.00f32),
            mirugeng_voxel::biome_gen::BiomeId::Savanna => (Vec3::new(1.08, 0.98, 0.84), 0.98f32),
            mirugeng_voxel::biome_gen::BiomeId::Tundra => (Vec3::new(0.92, 0.98, 1.08), 1.02f32),
            mirugeng_voxel::biome_gen::BiomeId::Volcanic => (Vec3::new(0.92, 0.76, 0.70), 1.22f32),
        };
        let fog_day = Vec3::new(0.60, 0.72, 0.88) * biome_fog_tint;
        let fog_sunset = Vec3::new(0.94, 0.56, 0.32);
        let fog_night = Vec3::new(0.006, 0.011, 0.026);
        let base_fog =
            fog_night.lerp(fog_day.lerp(fog_sunset, sunset_t), day_t) * self.weather.fog_tint;
        let storm_fog = Vec3::new(0.008, 0.012, 0.020).lerp(Vec3::new(0.16, 0.19, 0.24), day_t);
        let mut fog_rgb = base_fog
            .lerp(storm_fog, overcast * 0.65)
            .clamp(Vec3::ZERO, Vec3::ONE);
        // Adaptive Fog: kullanıcı ayarı (KAPALI=0, DUSUK=0.45, ORTA=1.35, YUKSEK=3.20) + orman/vadi pusu + biyom
        let alt_factor = (1.0 - ((eye.y - 120.0) / 700.0).clamp(0.0, 0.65)).clamp(0.35, 1.0);
        let low_alt_mist = if eye.y < 320.0 {
            0.25 + 0.75 * self.forest_mist_mult
        } else {
            1.0
        };
        let base_lod_fog = match self.lod_quality {
            0 => 0.00062, // DUSUK
            1 => 0.00038, // ORTA
            2 => 0.00020, // YUKSEK (1 km Ada'nin tamami berrak gorunur)
            _ => 0.00014, // ULTRA
        };
        let chunk_fog = if self.render_chunks < 256 {
            let view_m = (self.render_chunks as f32 * 16.0).max(32.0);
            (2.2 / view_m).clamp(0.00088, 0.045)
        } else {
            base_lod_fog
        };
        let adaptive_fog_density = if self.fog_density_mult <= 0.001 {
            0.0
        } else {
            chunk_fog
                * biome_fog_mult
                * alt_factor
                * low_alt_mist
                * self.fog_density_mult
                * (1.0 + sunset_t * 0.20 + overcast * 0.25)
        };

        let cam_surf_y = sample_landscape_height_m(eye.x, eye.z, self.seed);
        let cam_in_water_exact = self.world.is_water_at(eye);
        let in_or_near_water = cam_in_water_exact
            || (eye.y >= 63.5
                && eye.y < 64.35
                && self.world.is_water_at(Vec3::new(eye.x, 63.5, eye.z)));
        let overhead_cover = !in_or_near_water && self.world.has_overhead_cover(eye, 48.0);
        let cam_depth = if in_or_near_water {
            let mut surf_y = mirugeng_voxel::LANDSCAPE_WATER_Y_M;
            if cam_in_water_exact && eye.y > surf_y + 0.5 {
                let mut probe_y = eye.y;
                for _ in 0..48 {
                    if !self.world.is_water_at(Vec3::new(eye.x, probe_y + 0.25, eye.z)) {
                        break;
                    }
                    probe_y += 0.25;
                }
                surf_y = probe_y + 0.125;
            }
            -(surf_y - eye.y).max(0.0) - 1.0
        } else {
            let raw_d = (cam_surf_y - eye.y).max(0.0);
            if overhead_cover {
                raw_d.max(10.0)
            } else {
                raw_d
            }
        };
        if cam_depth > 4.0 {
            let cave_fog_t = ((cam_depth - 4.0) / 16.0).clamp(0.0, 1.0);
            fog_rgb = fog_rgb.lerp(Vec3::new(0.014, 0.017, 0.024), cave_fog_t);
        }

        let (
            mut point_light_meta,
            point_lights_pos_rad,
            point_lights_col_int,
            point_lights_occ_a,
            point_lights_occ_b,
        ) = self
            .inventory
            .build_point_lights(eye_f64, elapsed, |p| self.world.is_solid_at(p));
        point_light_meta[1] = preview_he[0];
        point_light_meta[2] = preview_he[1];
        point_light_meta[3] = preview_he[2];
        let ubo = MeshSceneUniforms {
            view_proj: vp.to_cols_array_2d(),
            inv_view_proj: inv_vp.to_cols_array_2d(),
            light_vp: [
                light_vps[0].to_cols_array_2d(),
                light_vps[1].to_cols_array_2d(),
            ],
            cam_pos_time: [eye.x, eye.y, eye.z, elapsed],
            sun_dir_intensity: [sun_dir.x, sun_dir.y, sun_dir.z, 2.35 * (1.0 - overcast * 0.28)],
            fog_color_density: [fog_rgb.x, fog_rgb.y, fog_rgb.z, adaptive_fog_density],
            screen_hud_params: [
                ext.width as f32,
                ext.height as f32,
                if show_hud || overlay_open { 1.0 } else { 0.0 },
                if wireframe { 1.0 } else { 0.0 },
            ],
            shadow_params: [
                52.0,
                210.0,
                if shadows_enabled { 1.0 } else { 0.0 },
                1.0 / SHADOW_MAP_RES as f32,
            ],
            planet_seed_params: [
                mirugeng_voxel::active_world_gen_config().planet_radius_m(),
                mirugeng_voxel::active_world_gen_config().planet_equator_z_m(),
                if self.view_mode > 0 {
                    10.0 + self.view_mode as f32
                } else if self.show_chunk_borders {
                    3.0
                } else if self.random_face_colors {
                    2.0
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
            point_light_meta,
            point_lights_pos_rad,
            point_lights_col_int,
            point_lights_occ_a,
            point_lights_occ_b,
            cloud_params: [
                if self.start_screen.is_some() { 0.0 } else { self.cloud_mode as f32 },
                self.cloud_min_y,
                self.cloud_max_y,
                self.cloud_coverage,
            ],
        };
        state.pipeline.update_scene(&state.ctx, &ubo);
        state
            .pipeline
            .set_ambient_weather(self.weather.ambient_params());

        // GPU-Instanced Biyom Bitki Örtüsü (24 m'lik sabit dünya ızgarasında arka planda üretilir -> 0 ana-thread takılması)
        if let Some(rx) = self.flora_rx.take() {
            match rx.try_recv() {
                Ok((req_seed, anchor, raw_lists)) => {
                    if req_seed == self.seed {
                        let ax = anchor.x as f32;
                        let az = anchor.z as f32;
                        let gpu_lists: [Vec<mirugeng_render::flora::FloraInstance>;
                            mirugeng_render::flora::FLORA_SPECIES_COUNT] =
                            std::array::from_fn(|sp| {
                                let skip_solid_check = sp >= mirugeng_render::flora::SPECIES_TREE_BASE
                                    || matches!(
                                        sp,
                                        mirugeng_render::flora::SPECIES_BIRD
                                            | mirugeng_render::flora::SPECIES_FISH
                                            | mirugeng_render::flora::SPECIES_FIREFLY
                                            | mirugeng_render::flora::SPECIES_JUNGLE
                                            | mirugeng_render::flora::SPECIES_CACTUS
                                            | mirugeng_render::flora::SPECIES_DISTANT_TREE
                                            | mirugeng_render::flora::SPECIES_DISTANT_PINE
                                    );
                                raw_lists[sp]
                                    .iter()
                                    .filter(|r| {
                                        if skip_solid_check
                                            || (r.pos_scale[0] * r.pos_scale[0]
                                                + r.pos_scale[2] * r.pos_scale[2])
                                                >= 36.0 * 36.0
                                        {
                                            return true;
                                        }
                                        let wx = ax + r.pos_scale[0];
                                        let wy = r.pos_scale[1] - 0.14;
                                        let wz = az + r.pos_scale[2];
                                        self.world.is_solid_at(Vec3::new(wx, wy, wz))
                                    })
                                    .map(|r| mirugeng_render::flora::FloraInstance {
                                        pos_scale: r.pos_scale,
                                        rot_color: r.rot_color,
                                    })
                                    .collect()
                            });
                        self.cached_flora_anchor = anchor;
                        self.cached_base_flora = gpu_lists;
                        self.flora_static_dirty = true;
                        self.inventory.dirty_gpu = true;
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    self.flora_rx = Some(rx);
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {}
            }
        }

        let (creatures_dirty, predator_attack) =
            if self.start_screen.is_none() && self.creatures_enabled && eye_f64.y < 1550.0 {
                let world_ref = &self.world;
                let inv_ref = &self.inventory;
                let is_night = sun_dir.y < 0.04;
                let can_attack =
                    !ui_blocking && self.inventory.survival_mode && !self.player.fly_mode;
                self.creatures.update_with_combat(
                    dt,
                    self.player.feet_pos,
                    self.seed,
                    is_night,
                    can_attack,
                    |p| world_ref.is_solid_at_f64(p) || inv_ref.is_solid_at(p.as_vec3()),
                )
            } else {
                (false, crate::creatures::PredatorAttack::default())
            };
        if predator_attack.total_damage > 0.0 {
            let died = self
                .inventory
                .vitals
                .take_damage(predator_attack.total_damage);
            self.audio
                .play_scaled(crate::audio::SoundId::HitSoft, 1.15, 0.0);
            let attacker = predator_attack.attacker_label.unwrap_or("YABANI HAYVAN");
            if died {
                respawn_player_at_safe_ground(
                    &mut self.player,
                    &mut self.inventory,
                    &mut self.menu_dirty,
                    self.seed,
                    &format!("{attacker} SALDIRISINDA OLDUN - YENIDEN DOGDUN"),
                );
            } else {
                self.inventory.set_toast(format!(
                    "{attacker} SALDIRDI! -{} CAN",
                    predator_attack.total_damage.round() as i32
                ));
                self.menu_dirty = true;
            }
        }

        let was_tree_moving = self.trees.has_active_motion();
        let landed_impacts = if self.start_screen.is_none() {
            self.trees
                .update_physics(dt, self.player.feet_pos, self.seed)
        } else {
            Vec::new()
        };
        for &(pos, is_log) in &landed_impacts {
            let item = if is_log {
                crate::inventory::ItemKind::Log
            } else {
                crate::inventory::ItemKind::Stick
            };
            self.effects.spawn_drop(item, 1, pos);
        }
        let trees_dirty =
            was_tree_moving || self.trees.has_active_motion() || !landed_impacts.is_empty();

        let show_viewmodel = !overlay_open && !self.console.open;
        let active_item = self.inventory.active_item();
        let vm_state = (active_item, show_viewmodel);
        let effects_dirty =
            effects_was_active || self.effects.has_active_fx() || self.last_vm_state != vm_state;

        let chopped_changed = self.trees.chopped.len() != self.last_chopped_count;
        if chopped_changed || trees_dirty {
            self.last_chopped_count = self.trees.chopped.len();
            self.flora_static_dirty = true;
        }
        let static_refreshed = self.flora_static_dirty;
        let dyn_dirty =
            self.inventory.dirty_gpu || creatures_dirty || effects_dirty || trees_dirty || static_refreshed;

        if self.flora_static_dirty {
            self.flora_static_dirty = false;
            let anchor = self.cached_flora_anchor;
            for sp in 0..mirugeng_render::flora::SPECIES_OBJ_BASE {
                self.merged_flora_scratch[sp].clear();
                if (mirugeng_render::flora::SPECIES_TREE_BASE
                    ..mirugeng_render::flora::SPECIES_OBJ_BASE)
                    .contains(&sp)
                    && !self.trees.chopped.is_empty()
                {
                    self.merged_flora_scratch[sp].extend(
                        self.cached_base_flora[sp].iter().copied().filter(|inst| {
                            let wx = anchor.x + inst.pos_scale[0] as f64;
                            let wz = anchor.z + inst.pos_scale[2] as f64;
                            !self.trees.is_chopped(wx, wz)
                        }),
                    );
                } else {
                    self.merged_flora_scratch[sp].extend_from_slice(&self.cached_base_flora[sp]);
                }
            }
            self.trees
                .append_falling_tree_instances(anchor, &mut self.merged_flora_scratch);
            state
                .pipeline
                .update_static_flora_instances(anchor, &self.merged_flora_scratch);
        }

        if dyn_dirty || chopped_changed {
            self.inventory.dirty_gpu = false;
            self.last_vm_state = vm_state;
            let anchor = self.cached_flora_anchor;
            for sp in mirugeng_render::flora::SPECIES_OBJ_BASE
                ..mirugeng_render::flora::FLORA_SPECIES_COUNT
            {
                self.merged_flora_scratch[sp].clear();
            }
            // Statik flora üretiminden gelen nilüfer (`SPECIES_LILYPAD`) ve lale demeti (`SPECIES_TULIP_CLUSTER`) GPU'ya aktarılır
            for sp in [
                mirugeng_render::flora::SPECIES_LILYPAD,
                mirugeng_render::flora::SPECIES_TULIP_CLUSTER,
            ] {
                self.merged_flora_scratch[sp].extend_from_slice(&self.cached_base_flora[sp]);
            }
            self.inventory
                .append_flora_instances(anchor, &mut self.merged_flora_scratch);
            self.trees
                .append_flora_instances(anchor, &mut self.merged_flora_scratch);
            self.creatures
                .append_flora_instances(anchor, &mut self.merged_flora_scratch);
            self.effects.append_flora_instances(
                anchor,
                active_item,
                show_viewmodel,
                &mut self.merged_flora_scratch,
            );
            state
                .pipeline
                .update_dynamic_flora_instances(&self.merged_flora_scratch);
        }

        if self.start_screen.is_none()
            && self.frozen_cull_vp.is_none()
            && !mirugeng_voxel::is_water_test_scene(self.seed)
            && (self.trees_enabled
                || self.plants_enabled
                || self.props_enabled
                || self.creatures_enabled)
            && eye_f64.y < 1550.0
            && self.flora_rx.is_none()
        {
            let lod_q = self.lod_quality.min(3);
            let need_flora_regen = match self.last_flora_key {
                Some((_, _, prev_seed, prev_lod))
                    if prev_seed == self.seed && prev_lod == lod_q =>
                {
                    let dx = eye_f64.x - self.cached_flora_anchor.x;
                    let dz = eye_f64.z - self.cached_flora_anchor.z;
                    dx * dx + dz * dz >= 20.0 * 20.0
                }
                _ => true,
            };
            if need_flora_regen {
                let snap_x = (eye_f64.x / 24.0).floor() as i32;
                let snap_z = (eye_f64.z / 24.0).floor() as i32;
                self.last_flora_key = Some((snap_x, snap_z, self.seed, lod_q));
                let ax = eye_f64.x;
                let az = eye_f64.z;
                let req_seed = self.seed;
                let (tx, rx) = std::sync::mpsc::channel();
                self.flora_rx = Some(rx);
                std::thread::spawn(move || {
                    let raw_lists =
                        mirugeng_voxel::flora_gen::generate_flora_around_quality(
                            ax, az, req_seed, lod_q,
                        );
                    let _ = tx.send((req_seed, DVec3::new(ax, 0.0, az), raw_lists));
                });
            }
        }

        let eff_shadows = shadows_enabled && self.start_screen.is_none();
        let eff_clouds = if self.start_screen.is_some() { 0 } else { cloud_mode };
        state.pipeline.set_debug_config(mirugeng_render::RenderDebugConfig {
            cloud_min_y: self.cloud_min_y,
            cloud_max_y: self.cloud_max_y,
            cloud_coverage: self.cloud_coverage,
            hiz_cull_enabled: self.hiz_cull_enabled,
            cirrus_enabled: self.cirrus_enabled,
            trees_enabled: self.trees_enabled,
            plants_enabled: self.plants_enabled,
            props_enabled: self.props_enabled,
            creatures_enabled: self.creatures_enabled,
            water_enabled: self.water_enabled,
            suppress_weather_particles: overhead_cover,
        });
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
            eff_shadows,
            eff_clouds,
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
                thread::sleep(target - spent);
            }
        }
    }
}

fn compute_ambient_temperature(
    biome: mirugeng_voxel::biome_gen::BiomeId,
    sun_y: f32,
    rain_intensity: f32,
    snow_intensity: f32,
    altitude_y: f32,
    underwater: bool,
) -> f32 {
    use mirugeng_voxel::biome_gen::BiomeId;
    let base = match biome {
        BiomeId::Tundra => 12.0,
        BiomeId::Taiga => 26.0,
        BiomeId::Swamp => 44.0,
        BiomeId::TemperateForest => 48.0,
        BiomeId::Plains => 52.0,
        BiomeId::Jungle => 66.0,
        BiomeId::Savanna => 72.0,
        BiomeId::Badlands => 80.0,
        BiomeId::Desert => 88.0,
        BiomeId::Volcanic => 95.0,
    };
    let night_cool = if sun_y < 0.05 {
        ((-sun_y + 0.05) / 0.45).clamp(0.0, 1.0) * 18.0
    } else {
        0.0
    };
    let midday_warm = if sun_y > 0.35 {
        ((sun_y - 0.35) / 0.65).clamp(0.0, 1.0) * 8.0
    } else {
        0.0
    };
    let precip_cool = rain_intensity * 10.0 + snow_intensity * 14.0;
    let alt_cool = if altitude_y > 90.0 {
        ((altitude_y - 90.0) / 140.0).clamp(0.0, 1.0) * 20.0
    } else {
        0.0
    };
    let water_cool = if underwater { 14.0 } else { 0.0 };
    (base + midday_warm - night_cool - precip_cool - alt_cool - water_cool).clamp(0.0, 100.0)
}

fn respawn_player_at_safe_ground(
    player: &mut crate::player::PlayerController,
    inventory: &mut crate::inventory::InventoryState,
    menu_dirty: &mut bool,
    seed: u64,
    death_msg: &str,
) {
    let fx = player.feet_pos.x as f32;
    let fz = player.feet_pos.z as f32;
    let safe_y = sample_landscape_height_m(fx, fz, seed)
        .max(mirugeng_voxel::LANDSCAPE_WATER_Y_M + 1.5);
    player.feet_pos.y = safe_y as f64 + 1.0;
    player.vel_y = 0.0;
    inventory.vitals.restore_all();
    inventory.set_toast(death_msg);
    *menu_dirty = true;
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
