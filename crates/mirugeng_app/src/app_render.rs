//! Kare-başı güncelleme, Vulkan sahne uniformları ve ekran görüntüsü alma (`MirugengApp`).

use std::thread;
use std::time::{Duration, Instant};

use glam::Vec3;
use mirugeng_render::{MeshSceneUniforms, SHADOW_MAP_RES};

/// Bitki/çimen yumuşak gölgelendirme config'i (shader `scene.foliage_params` bloğu; pasif).
const FOLIAGE_WRAP_DIFFUSE: f32 = 0.65;
const FOLIAGE_THIN_SSS: f32 = 0.55;
const FOLIAGE_ALBEDO_DESAT: f32 = 0.18;
use mirugeng_voxel::sample_landscape_height_m;
use winit::event_loop::ActiveEventLoop;
use winit::keyboard::KeyCode;

use crate::world_gen::compute_csm_matrices;
use crate::MirugengApp;

impl MirugengApp {
    pub(crate) fn set_path_tracing(&mut self, enabled: bool) {
        if self.path_tracing != enabled {
            self.path_tracing = enabled;
            if let Some(state) = self.render.as_mut() {
                state.pipeline.reset_path_tracing_history();
            }
            println!(
                "[Mirugeng] Path Tracing: {}",
                if enabled { "ACIK" } else { "KAPALI" }
            );
        }
        self.menu_dirty = true;
    }

    pub(crate) fn toggle_path_tracing(&mut self) {
        self.set_path_tracing(!self.path_tracing);
    }

    pub(crate) fn render_frame(&mut self, event_loop: &ActiveEventLoop) {
        let now = Instant::now();
        let raw_dt = (now - self.last_frame_time).as_secs_f32().max(0.0005);
        let dt = raw_dt.min(0.1);
        self.last_frame_time = now;
        if self.total_frames > 0 {
            self.fps_history[self.fps_hist_idx] = (1.0 / raw_dt).clamp(1.0, 999.0);
            self.fps_hist_idx = (self.fps_hist_idx + 1) % self.fps_history.len();
        }

        if !self.chat.open && self.chat.show_timer > 0.0 {
            let before = self.chat.show_timer;
            self.chat.show_timer = (before - dt).max(0.0);
            if before > 0.0 && self.chat.show_timer <= 0.0 {
                self.menu_dirty = true;
            }
        }
        let ui_blocking = self.menu_open || self.inventory.open || self.chat.open;
        let can_sprint = self.game_mode == crate::chat::GameMode::Creative
            || self.vitals.energy > 1.0;
        if !ui_blocking {
            let world_ref = &self.world;
            let debris_ref = &self.debris;
            let flora_colliders_ref = &self.static_flora_colliders;
            let seed = self.seed;
            let sprint_blocked = !can_sprint
                && (self.pressed_keys.contains(&KeyCode::ShiftLeft)
                    || self.pressed_keys.contains(&KeyCode::ShiftRight));
            let filtered_keys;
            let move_keys = if sprint_blocked {
                filtered_keys = self
                    .pressed_keys
                    .iter()
                    .copied()
                    .filter(|&k| k != KeyCode::ShiftLeft && k != KeyCode::ShiftRight)
                    .collect();
                &filtered_keys
            } else {
                &self.pressed_keys
            };
            self.player.update_with_terrain_queries_f64(
                dt,
                move_keys,
                |p| {
                    world_ref.is_solid_at_f64(p)
                        || debris_ref.is_point_in_resting_body(p.x, p.y, p.z)
                        || flora_colliders_ref.is_solid_point(p)
                },
                |p| world_ref.is_water_at(p),
                |x, z| sample_landscape_height_m(x, z, seed),
            );
            let eye_now = self.player.eye_position();
            let (fwd_now, right_now, up_now) = self.player.basis();
            // Elde tutulan bloğu klavyeyle pürüzsüz 3B döndürme (Ok tuşları: ileri/geri/sağ/sol/çapraz)
            // Döndürme artık Q + fare ile yapılıyor; Q'nun eski ayrı roll ekseni kaldırıldı.
            if self.debris.has_held_body() {
                let mut yaw_in = 0.0f32;
                let mut pitch_in = 0.0f32;
                if self.pressed_keys.contains(&KeyCode::ArrowRight) {
                    yaw_in += 1.0;
                }
                if self.pressed_keys.contains(&KeyCode::ArrowLeft) {
                    yaw_in -= 1.0;
                }
                if self.pressed_keys.contains(&KeyCode::ArrowUp) {
                    pitch_in -= 1.0;
                }
                if self.pressed_keys.contains(&KeyCode::ArrowDown) {
                    pitch_in += 1.0;
                }
                if yaw_in != 0.0 || pitch_in != 0.0 {
                    let rate = 2.2 * dt;
                    let dq = glam::Quat::from_axis_angle(up_now, yaw_in * rate)
                        * glam::Quat::from_axis_angle(right_now, pitch_in * rate);
                    self.debris.rotate_held_body(dq);
                }
            }
            if self.build.paint_cooldown > 0.0 {
                self.build.paint_cooldown = (self.build.paint_cooldown - dt).max(0.0);
            }
            if self.build.paint_held
                && self.tool_mode == crate::build_mode::ToolMode::Build
                && self.cursor_locked
                && !self.mode_wheel.open
                && self.build.drag_start.is_none()
                && self.build.paint_cooldown <= 0.0
            {
                if let Some((hp, hn)) = self.raycast_break_target().map(|(p, n, _)| (p, n)) {
                    let (bmin, bmax, _) = self.resolve_single_build_box(hp, hn);
                    let center = (bmin + bmax) * 0.5;
                    let min_step = (self.build.size_m().min_element() as f64) * 0.75;
                    let moved_enough = self
                        .build
                        .last_paint_pos
                        .map_or(true, |prev| (center - prev).length() >= min_step);
                    if moved_enough {
                        self.perform_build_single_place();
                    }
                }
            }
            if self.tool_mode == crate::build_mode::ToolMode::DestroyPhysics {
                if !self.mode_wheel.open {
                    self.update_hold_mining(dt);
                } else {
                    self.stop_hold_mining();
                }
            } else {
                self.stop_hold_mining();
                // Kesim eli boştayken de ağaç yavaşça iyileşmeye devam etsin.
                self.update_hold_mining(dt);
            }
            self.update_pending_voxel_damages(dt);
            let flora_solid_ref = &self.static_flora_colliders;
            let (moved_bodies, cluster_impacts, scrape_events) = self.debris.update_falling_bodies(
                dt,
                eye_now,
                fwd_now,
                |p| self.world.is_solid_at_f64(p) || flora_solid_ref.is_solid_point(p),
                |p| self.world.sample_contact_material_f64(p.x, p.y, p.z),
            );
            let mut debris_dirty = self.debris.update(dt, |p| {
                self.world.is_solid_at_f64(p) || flora_solid_ref.is_solid_point(p)
            });
            // Dünyadaki dikili meşalelerden (tam alev ucundan) canlı 3B ateş + kıvılcım + duman fiziği
            self.torch_fx_accum += dt;
            if self.torch_fx_accum >= 0.048 {
                self.torch_fx_accum = 0.0;
                let wind_v = Vec3::new(self.weather.wind.x, 0.0, self.weather.wind.y);
                for t in self.placed_torches.iter().take(24) {
                    if (t.flame_pos - eye_now).length_squared() <= 32.0 * 32.0 {
                        self.debris.spawn_torch_flame(t.flame_pos, wind_v);
                        debris_dirty = true;
                    }
                }
            }
            if self.debris.update_item_drops(dt, |p| {
                self.world.is_solid_at_f64(p) || flora_solid_ref.is_solid_point(p)
            }) {
                debris_dirty = true;
            }
            let picked_drops = self.debris.collect_nearby_drops(
                self.player.feet_position_f32() + Vec3::new(0.0, 0.8, 0.0),
                1.8,
            );
            if !picked_drops.is_empty() {
                debris_dirty = true;
                let mut any_picked = false;
                for (item, count) in picked_drops {
                    let leftover = self.inventory.add_item(item, count);
                    let got = count.saturating_sub(leftover);
                    if got > 0 {
                        any_picked = true;
                        let tag = crate::catalog::CATALOG_ITEMS
                            .get(item)
                            .map(|e| e.short)
                            .unwrap_or("ESYA");
                        let qty_s = crate::inventory::format_compact_count(got as u64);
                        self.toasts.push(
                            format!("+{qty_s} {tag}"),
                            mirugeng_render::hud::HUD_GREEN,
                        );
                        self.chat.push_line(
                            &format!("+{qty_s} {tag}"),
                            crate::chat::ChatLineKind::Success,
                        );
                        self.chat.show_timer = self.chat.show_timer.max(2.0);
                    }
                    if leftover > 0 {
                        let drop_mat = crate::inventory::material_for_item(item);
                        self.debris.spawn_item_drop_with_delay(
                            self.player.feet_position_f32(),
                            None,
                            drop_mat,
                            item,
                            leftover,
                            1.5,
                        );
                    }
                }
                if any_picked {
                    self.apply_active_hotbar_item();
                    self.menu_dirty = true;
                    self.audio.play(crate::audio::SoundId::ItemPickup);
                }
            }
            if let Some(state) = self.render.as_mut() {
                for m in moved_bodies {
                    state.pipeline.set_dynamic_chunk_transform(
                        m.key,
                        m.origin,
                        m.aabb_min,
                        m.aabb_max,
                        m.rot_quat,
                        m.pivot_local,
                    );
                }
                if !cluster_impacts.is_empty() || !scrape_events.is_empty() {
                    let evict_keys: Vec<_> = cluster_impacts
                        .iter()
                        .flat_map(|im| im.evict_keys.iter().copied())
                        .chain(scrape_events.iter().flat_map(|sc| sc.evict_keys.iter().copied()))
                        .collect();
                    if !evict_keys.is_empty() {
                        state.pipeline.evict_chunks(&state.ctx, &evict_keys);
                    }
                }
                if debris_dirty || !cluster_impacts.is_empty() || !scrape_events.is_empty() {
                    let p_slot = mirugeng_render::flora::SPECIES_PARTICLE_CUBE;
                    self.debris.write_instances(&mut self.flora_lists[p_slot]);
                    state
                        .pipeline
                        .update_dynamic_flora_instances(&self.flora_lists);
                }
            }
            for sc in scrape_events {
                let mut terrain_eroded = false;
                if sc.ground_erode_vox > 0 {
                    let eroded = if let Some(ref occ) = sc.ground_occ {
                        self.world.erode_rotated_scrape_f64(
                            sc.origin,
                            sc.size_m,
                            sc.com_local,
                            sc.rot_quat,
                            sc.ground_erode_vox,
                            sc.can_erode_stone,
                            |lx, ly, lz| occ.contains(lx, ly, lz),
                        )
                    } else {
                        self.world.erode_footprint_scrape_f64(
                            sc.ground_erode_origin,
                            sc.ground_erode_size,
                            sc.ground_erode_vox,
                            sc.can_erode_stone,
                        )
                    };
                    if eroded.carved_voxels > 0 {
                        terrain_eroded = true;
                        self.apply_carve_result(
                            eroded,
                            sc.ground_erode_origin
                                + Vec3::new(sc.ground_erode_size.x * 0.5, 0.0, sc.ground_erode_size.z * 0.5),
                        );
                    }
                }
                if let Some(dir_xz) = sc.side_dir_xz {
                    if sc.side_erode_vox > 0 {
                        let eroded = self.world.erode_side_face_f64(
                            sc.origin,
                            sc.size_m,
                            dir_xz,
                            sc.side_erode_vox,
                            sc.side_can_erode_stone,
                        );
                        if eroded.carved_voxels > 0 {
                            terrain_eroded = true;
                            let hit_c = sc.origin
                                + sc.size_m * 0.5
                                + dir_xz * (sc.size_m.x.max(sc.size_m.z) * 0.5);
                            self.apply_carve_result(eroded, hit_c);
                        }
                    }
                }
                if sc.remesh_body {
                    self.remesh_settled_body(sc.body_id, sc.origin, true, true);
                }
                if !terrain_eroded && sc.remesh_body {
                    let sfx = if matches!(
                        sc.dominant_material,
                        mirugeng_voxel::material::STONE
                            | mirugeng_voxel::material::MOSS_STONE
                            | mirugeng_voxel::material::BASALT
                    ) {
                        crate::audio::SoundId::HitStone
                    } else {
                        crate::audio::SoundId::HitDirt
                    };
                    self.audio.play(sfx);
                }
            }
            // Kare başına en fazla 2 zemin/duvar krater işlemi ve 1 gövde remesh çalıştır:
            // büyük çökmede yığılan bloklar aynı karede CPU'yu kilitlemesin.
            let mut impact_erode_budget = 2usize;
            let mut impact_remesh_budget = 1usize;
            for im in cluster_impacts {
                if im.erode_depth_vox > 0 && impact_erode_budget > 0 {
                    impact_erode_budget -= 1;
                    let eroded = if let Some(ref occ) = im.footprint_occ {
                        self.world.erode_rotated_footprint_f64(
                            im.land_origin,
                            im.size_m,
                            im.com_local,
                            im.rot_quat,
                            im.erode_depth_vox,
                            im.can_erode_stone,
                            |lx, ly, lz| occ.contains(lx, ly, lz),
                        )
                    } else {
                        self.world.erode_rotated_footprint_f64(
                            im.land_origin,
                            im.size_m,
                            im.com_local,
                            im.rot_quat,
                            im.erode_depth_vox,
                            im.can_erode_stone,
                            |_, _, _| true,
                        )
                    };
                    if eroded.carved_voxels > 0 {
                        self.apply_carve_result(eroded, im.impact_center.as_vec3());
                    }
                }
                if let Some(dir_xz) = im.side_impact_dir {
                    if im.side_erode_vox > 0 && impact_erode_budget > 0 {
                        impact_erode_budget -= 1;
                        let eroded = self.world.erode_side_face_f64(
                            im.land_origin,
                            im.size_m,
                            dir_xz,
                            im.side_erode_vox,
                            im.can_erode_stone,
                        );
                        if eroded.carved_voxels > 0 {
                            let hit_c = im.land_origin
                                + im.size_m * 0.5
                                + dir_xz * (im.size_m.x.max(im.size_m.z) * 0.5);
                            self.apply_carve_result(eroded, hit_c);
                        }
                    }
                }
                if let Some((pile_c, pile_vel_xz, pile_vox)) = im.granular_pile {
                    let dirty = self
                        .world
                        .deposit_granular_pile_f64(pile_c, pile_vel_xz, &pile_vox);
                    self.upload_dirty_world_chunks(dirty);
                } else if !im.shatter_shards.is_empty() {
                    for (s_orig, s_size, s_vox, s_rot, s_vel, fgen, drop_items) in im.shatter_shards {
                        self.spawn_shatter_shard(
                            s_orig,
                            s_size,
                            s_vox,
                            s_rot,
                            s_vel,
                            fgen,
                            drop_items,
                        );
                    }
                } else if !im.shatter_all && im.remesh_body && impact_remesh_budget > 0 {
                    impact_remesh_budget -= 1;
                    let mut settled = im.land_origin;
                    // Aşınan taban izin içine tam otursun (havada kalma 0!)
                    settled.y -= (im.erode_depth_vox.max(0) as f32) * mirugeng_voxel::MICRO_VOXEL_M * 0.5;
                    self.remesh_settled_body(im.body_id, settled, false, true);
                }
                if im.erode_depth_vox == 0 {
                    let sfx = if matches!(
                        im.dominant_material,
                        mirugeng_voxel::material::STONE
                            | mirugeng_voxel::material::MOSS_STONE
                            | mirugeng_voxel::material::BASALT
                    ) {
                        crate::audio::SoundId::HitStone
                    } else {
                        crate::audio::SoundId::HitDirt
                    };
                    self.audio.play(sfx);
                }
            }
            self.update_distant_phys_lod(self.player.eye_position_f64().as_vec3());
            if self.total_frames % 4 == 0 && self.debris.active_moving_body_count() < 8 {
                if let Some(collapse_res) = self.world.step_pending_collapse() {
                    let center = collapse_res
                        .detached_clusters
                        .first()
                        .map(|c| Vec3::from_array(c.origin))
                        .unwrap_or_else(|| self.player.eye_position());
                    self.apply_carve_result(collapse_res, center);
                }
            }
        }
        if self.coarse_remesh_timer > 0.0 {
            self.coarse_remesh_timer -= dt;
            if self.coarse_remesh_timer <= 0.0 {
                self.coarse_remesh_timer = 0.0;
                self.flush_pending_coarse_lod_remesh();
            }
        }
        self.poll_async_world_jobs();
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
            && can_sprint
            && (self.pressed_keys.contains(&KeyCode::ShiftLeft)
                || self.pressed_keys.contains(&KeyCode::ShiftRight));
        {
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
                        let vox_d = mirugeng_voxel::MICRO_VOXEL_M as f64;
                        let fx = (self.player.feet_pos.x / vox_d).floor() as i32;
                        let fy = ((self.player.feet_pos.y - 0.18) / vox_d).floor() as i32;
                        let fz = (self.player.feet_pos.z / vox_d).floor() as i32;
                        match self.world.get_voxel(fx, fy, fz) {
                            mirugeng_voxel::material::STONE
                            | mirugeng_voxel::material::MOSS_STONE
                            | mirugeng_voxel::material::BASALT
                            | mirugeng_voxel::material::WET_GRAVEL
                            | mirugeng_voxel::material::CRYSTAL
                            | mirugeng_voxel::material::PRISM => {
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
        }
        self.pump_infinite_streaming();

        // 1 tam gün-gece döngüsü = 48 dakika (2880 saniye), T tuşuyla 1x / 2x / 5x / 10x hızlanır
        const DAY_CYCLE_SECONDS: f32 = 48.0 * 60.0;
        const SUN_RAD_PER_SEC: f32 = std::f32::consts::TAU / DAY_CYCLE_SECONDS;
        if self.auto_sun {
            self.sun_angle =
                (self.sun_angle + dt * SUN_RAD_PER_SEC * self.time_scale).rem_euclid(std::f32::consts::TAU);
        }
        self.world_time += dt * self.time_scale;
        if !ui_blocking && self.pressed_keys.contains(&KeyCode::BracketLeft) {
            self.sun_angle -= dt * 0.9;
            self.world_time -= dt * 55.0;
        }
        if !ui_blocking && self.pressed_keys.contains(&KeyCode::BracketRight) {
            self.sun_angle += dt * 0.9;
            self.world_time += dt * 55.0;
        }
        let sprinting_now = !ui_blocking
            && can_sprint
            && (self.pressed_keys.contains(&KeyCode::ShiftLeft)
                || self.pressed_keys.contains(&KeyCode::ShiftRight));
        let moving_now = !ui_blocking
            && (self.pressed_keys.contains(&KeyCode::KeyW)
                || self.pressed_keys.contains(&KeyCode::KeyA)
                || self.pressed_keys.contains(&KeyCode::KeyS)
                || self.pressed_keys.contains(&KeyCode::KeyD));
        self.vitals.update(
            dt,
            self.sun_angle,
            sprinting_now,
            moving_now,
            self.prev_in_water,
            self.game_mode == crate::chat::GameMode::Creative,
        );
        if self.toasts.update(dt) {
            self.menu_dirty = true;
        }
        // Survival yüksekten düşüş hasarı ve gerçek ölüm / başlangıca dönüş
        let fall_impact = self.player.take_fall_impact_mps();
        if self.game_mode == crate::chat::GameMode::Survival
            && !self.player.fly_mode
            && !self.player.glide_mode
            && !self.player.is_in_water()
            && fall_impact > 10.5
        {
            let dmg = ((fall_impact - 10.5) * 6.5).clamp(4.0, 95.0);
            let _ = self.vitals.apply_damage(dmg);
            self.audio.play_scaled(crate::audio::SoundId::Land, 1.15, 0.0);
            self.toasts.push(
                format!("-{} DUSUS HASARI", dmg.round() as i32),
                mirugeng_render::hud::HUD_RED,
            );
            self.menu_dirty = true;
        }
        if self.game_mode == crate::chat::GameMode::Survival && self.vitals.health <= 0.0 {
            let (scenic_feet, _) = crate::spawn::find_scenic_spawn(self.seed);
            let safe_feet = crate::spawn::ensure_safe_spawn_above_world(&self.world, scenic_feet);
            self.player.feet_pos = safe_feet.as_dvec3();
            self.player.vel_y = 0.0;
            self.player.glide_vel = Vec3::ZERO;
            self.player.grounded = false;
            self.player.glide_mode = false;
            self.vitals.respawn_restore();
            self.audio.play(crate::audio::SoundId::Land);
            self.toasts.push(
                "OLDUN - BASLANGICA DONDUN",
                mirugeng_render::hud::HUD_RED,
            );
            self.chat.push_line(
                "HAYATTA KALMA: OLDUN, BASLANGIC NOKTASINA DONDUN.",
                crate::chat::ChatLineKind::Error,
            );
            self.chat.show_timer = self.chat.show_timer.max(5.0);
            self.menu_dirty = true;
        }

        let overlay_open = self.menu_open
            || self.inventory.open
            || self.chat.open
            || self.chat.show_timer > 0.0;

        if self.menu_open {
            if self.menu_dirty || self.hud_timer.elapsed().as_secs_f32() >= 0.20 {
                self.refresh_menu();
                self.hud_timer = Instant::now();
            }
        } else if self.inventory.open {
            if self.menu_dirty {
                self.refresh_inventory();
                self.menu_dirty = false;
            }
        } else if self.total_frames == 0
            || self.menu_dirty
            || self.mode_wheel.open
            || (self.screenshot_path.is_some() && self.total_frames == 30)
            || self.hud_timer.elapsed().as_secs_f32() >= 0.05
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
        let mut brush_sphere = [0.0f32; 4];
        let mut brush_half_ext = [0.0f32; 3];
        let mut hovered_keys: Vec<(u8, i32, i32, i32)> = Vec::new();
        self.inspected_body_info = None;
        self.build_preview_extents = None;
        self.build_snapped = false;
        self.build_over_limit = false;
        self.build_preview_cost_units = 0;
        self.build_preview_stock_units = 0;
        self.build_preview_insufficient = false;
        self.build_preview_overlaps_player = false;
        let interact_reach = if self.tool_mode == crate::build_mode::ToolMode::Build {
            18.0
        } else {
            crate::PLAYER_HIT_REACH_M
        };
        let frame_world_hit = if self.cursor_locked {
            self.raycast_break_target_with_reach(interact_reach)
        } else {
            None
        };
        if self.cursor_locked
            && !self.menu_open
            && !self.inventory.open
            && !self.mode_wheel.open
            && self.tool_mode == crate::build_mode::ToolMode::Build
        {
            let (fwd_b, _, _) = self.player.basis();
            let hit = frame_world_hit.map(|(p, n, _)| (p, n));
            if let Some((bmin, bmax, snapped)) = self.resolve_build_box(eye_f64, fwd_b, hit) {
                let center = (bmin + bmax) * 0.5;
                let half = ((bmax - bmin) * 0.5).as_vec3();
                let rel = (center - eye_f64).as_vec3();
                let dragging = self.build.drag_start.is_some();
                let bp_active = self.build.blueprint_active && self.build.blueprint.is_some();
                let use_sphere = !bp_active && self.build.shape == crate::build_mode::BuildShape::Sphere;
                let est_voxels = if bp_active {
                    self.build
                        .blueprint
                        .as_ref()
                        .map(|bp| bp.voxels.len())
                        .unwrap_or(0)
                        .min(mirugeng_voxel::EditableMicroWorld::MAX_BUILD_VOXELS + 1)
                } else {
                    self.build
                        .estimate_preview_voxels(bmin, bmax, use_sphere, dragging)
                        .min(mirugeng_voxel::EditableMicroWorld::MAX_BUILD_VOXELS + 1)
                };
                let over_limit =
                    est_voxels > mirugeng_voxel::EditableMicroWorld::MAX_BUILD_VOXELS;
                let cost_units = crate::inventory::item_amount_for_voxels(est_voxels);
                let active_item_idx = self.build.active_item_idx();
                let total_stock_voxels = active_item_idx
                    .map(|idx| self.inventory.total_voxels_for_item(idx))
                    .unwrap_or(0);
                let stock_units =
                    crate::inventory::item_amount_for_voxels(total_stock_voxels as usize);
                let is_creative = self.game_mode == crate::chat::GameMode::Creative;
                let insufficient = if is_creative {
                    false
                } else {
                    est_voxels as u64 > total_stock_voxels
                };
                let invalid = over_limit || insufficient;
                let locked = self.build.locked_preview.is_some();
                // hud.frag 3B hologram paketleme: w = 1.0 + packed_u * 0.0001 (1.0000..=1.4095)
                // bits 0..2 : shape_id (0=Kutu, 1=Küre, 2=Boş Kutu, 3=Rampa, 4=Silindir, 5=Boş Silindir, 6=Koni)
                // bits 3..4 : ramp_yaw (0=+X, 1=-X, 2=+Z, 3=-Z)
                // bit  5    : ramp_inverted (0=normal, 1=ters)
                // bits 6..7 : durum (0=canlı malzeme, 1=çek-doldur/kilitli/şablon, 2=geçersiz kırmızı)
                // bits 8..11: mat_idx (0..=11 BUILD_MATERIALS indeksi)
                let state_code: u32 = if invalid {
                    2
                } else if dragging || locked || bp_active {
                    1
                } else {
                    0
                };
                let shape_id: u32 = if bp_active {
                    0
                } else {
                    self.build.shape.shader_id() & 7
                };
                let mat_code: u32 = (self.build.mat_idx as u32) & 15;
                let packed_u: u32 = shape_id
                    | (((self.build.ramp_yaw as u32) & 3) << 3)
                    | ((self.build.ramp_inverted as u32) << 5)
                    | ((state_code & 3) << 6)
                    | (mat_code << 8);
                brush_sphere = [rel.x, rel.y, rel.z, 1.0 + (packed_u as f32) * 0.0001];
                brush_half_ext = [half.x, half.y, half.z];
                self.build_preview_extents = Some(half * 2.0);
                self.build_snapped = snapped;
                self.build_over_limit = over_limit;
                self.build_preview_cost_units = cost_units;
                self.build_preview_stock_units = stock_units;
                self.build_preview_insufficient = insufficient;
                let feet_p = self.player.feet_position_f32().as_dvec3();
                let p_min = glam::DVec3::new(feet_p.x - 0.42, feet_p.y + 0.02, feet_p.z - 0.42);
                let p_max = glam::DVec3::new(feet_p.x + 0.42, feet_p.y + 1.85, feet_p.z + 0.42);
                self.build_preview_overlaps_player = bmax.x > p_min.x
                    && bmin.x < p_max.x
                    && bmax.y > p_min.y
                    && bmin.y < p_max.y
                    && bmax.z > p_min.z
                    && bmin.z < p_max.z;
            }
        } else if self.cursor_locked
            && !self.menu_open
            && !self.inventory.open
        {
            let (cy, sy) = (self.player.yaw.cos() as f64, self.player.yaw.sin() as f64);
            let (cp, sp) = (self.player.pitch.cos() as f64, self.player.pitch.sin() as f64);
            let fwd_f64 = glam::DVec3::new(cy * cp, sp, sy * cp).normalize_or_zero();
            let world_hit = frame_world_hit;
            let world_t = world_hit
                .as_ref()
                .map(|(p, _, _)| (*p - eye_f64).length())
                .unwrap_or(19.0);
            if let Some((ivox, ikg, imat, ikeys, it)) =
                self.debris.inspect_body_ray(eye_f64, fwd_f64, interact_reach)
            {
                if it <= world_t + 0.05 {
                    hovered_keys = ikeys;
                    self.inspected_body_info = Some((ivox, ikg, imat));
                }
            }
            // Normal modda sol tık kırma alanı:
            // - Tek bütün nesneye (dikili meşale) bakarken: voksel kırma debug ızgarası ÇİZİLMEZ,
            //   yalnızca temiz dış kutu çerçevesi (`w = 2.5`) gösterilir.
            // - Araziye boşta bakarken: hangi voksellerin kırılacağını gösteren şeffaf turuncu önizleme (`w = 3.0 / 4.0`).
            // - Basılı tutarak kırarken (`mining.held && target_center.is_some()`): kilitli hedefte yalnız
            //   dış hat (outline) + %0..%100 ilerleyen çatlak dokusu (`w = base + prog * 0.46`).
            if hovered_keys.is_empty() && !self.debris.has_held_body() {
                if let Some((t_idx, tt)) =
                    self.raycast_placed_torch(eye_f64, fwd_f64, interact_reach)
                {
                    if tt <= world_t + 0.12 {
                        let t = &self.placed_torches[t_idx];
                        let center = (t.aabb_min + t.aabb_max) * 0.5;
                        let half = ((t.aabb_max - t.aabb_min) * 0.5).as_vec3();
                        let rel = (center - eye_f64).as_vec3();
                        // w = 2.6: voxel_mesh.frag bu AABB içindeki gerçek meşale voksellerine out_alpha = 30.0 yazar ->
                        // post_process.frag tam 3B meşale silüetini fiziksel obje tutarkenki gibi beyaz tek outline çizer!
                        brush_sphere = [rel.x, rel.y, rel.z, 2.6];
                        brush_half_ext = [half.x, half.y, half.z];
                    }
                }
                if brush_sphere[3] <= 0.01 {
                    let locked_active = if self.mining.held
                        && self.tree_chop.is_none()
                        && self.log_chop.is_none()
                    {
                        self.mining.target_center
                    } else {
                        None
                    };
                    if let Some(locked_center) = locked_active {
                        let rel = (locked_center - self.player.eye_position_f64()).as_vec3();
                        let base = if self.mining.target_sphere { 4.0 } else { 3.0 };
                        let prog = self.mining.progress_01().clamp(0.02, 1.0);
                        brush_sphere = [rel.x, rel.y, rel.z, base + prog * 0.46];
                        let h = self.mining.target_half_m;
                        brush_half_ext = [h, h, h];
                    } else {
                        let body_hit =
                            self.debris.raycast_resting_body(eye_f64, fwd_f64, interact_reach);
                        let chosen = match (body_hit, world_hit) {
                            (Some((_, bp, bn, bt)), _) if bt < world_t => Some((bp, bn, false)),
                            (_, Some((wp, wn, th))) => Some((wp, wn, th.is_some())),
                            _ => None,
                        };
                        if let Some((hit_pos, hit_normal, is_tree)) = chosen {
                            if is_tree {
                                // Dikili ağaç (tek bütün nesne): voksel kırma debug ızgarası yerine temiz ince dış çerçeve
                                let rel = (hit_pos - eye_f64).as_vec3();
                                brush_sphere = [rel.x, rel.y, rel.z, 2.5];
                                brush_half_ext = [0.36, 0.55, 0.36];
                            } else {
                                let sz = self.mining_carve_size_m();
                                let center = Self::compute_mining_center(hit_pos, hit_normal, sz, false);
                                let rel = (center - self.player.eye_position_f64()).as_vec3();
                                brush_sphere = [
                                    rel.x,
                                    rel.y,
                                    rel.z,
                                    if self.carve_sphere_mode { 4.0 } else { 3.0 },
                                ];
                                let h = sz * 0.5;
                                brush_half_ext = [h, h, h];
                            }
                        }
                    }
                }
            }
        }

        let held_keys = self.debris.held_chunk_keys();
        let active_keys = self.debris.active_chunk_keys();
        // Aktif planar ayna düzlemi tespiti: baktığımız yüzey AYNA (CRYSTAL) ise gerçek ayna kamerasını ona kilitle!
        let (fwd_m, _, _) = self.player.basis();
        if let Some((hp, hn, _)) = frame_world_hit {
            let probe = hp - hn.as_dvec3() * (mirugeng_voxel::MICRO_VOXEL_M as f64 * 0.5);
            let vx = (probe.x / mirugeng_voxel::MICRO_VOXEL_M as f64).floor() as i32;
            let vy = (probe.y / mirugeng_voxel::MICRO_VOXEL_M as f64).floor() as i32;
            let vz = (probe.z / mirugeng_voxel::MICRO_VOXEL_M as f64).floor() as i32;
            if self.world.get_voxel(vx, vy, vz) == mirugeng_voxel::material::CRYSTAL {
                self.last_mirror_plane = Some((hp, hn.normalize_or_zero()));
            }
        }
        let mut mirror_plane = [0.0f32; 4];
        if let Some((mp, mn)) = self.last_mirror_plane {
            let rel_p = (mp - eye_f64).as_vec3();
            let front_dist = (-rel_p).dot(mn);
            if front_dist > 0.05 && rel_p.length_squared() < 36.0 * 36.0 && fwd_m.dot(mn) < 0.35 {
                let d_rel = rel_p.dot(mn);
                mirror_plane = [mn.x, mn.y, mn.z, d_rel];
            } else if rel_p.length_squared() >= 40.0 * 40.0 {
                self.last_mirror_plane = None;
            }
        }

        let Some(state) = self.render.as_mut() else {
            return;
        };
        state.pipeline.set_held_dynamic_chunks(&held_keys);
        state.pipeline.set_hovered_dynamic_chunks(&hovered_keys);
        state.pipeline.set_active_dynamic_chunks(&active_keys);
        let edited_keys: Vec<(u8, i32, i32, i32)> = if self.show_chunk_borders {
            self.world.loaded_delta_lod0_keys()
        } else {
            Vec::new()
        };
        state.pipeline.set_edited_chunk_keys(&edited_keys);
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
            0 => 0.00038,
            1 => 0.00030,
            _ => 0.00022, // Berrak Alp atmosferi (uzak dağları griye boğmadan derinlik verir)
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
            let time_fog_mult = 1.0 + sunset_t * 0.25 + overcast * 0.35 - (day_t * (1.0 - sunset_t)) * 0.10;
            chunk_fog
                * biome_fog_mult
                * alt_factor
                * low_alt_mist
                * self.fog_density_mult
                * time_fog_mult
        };

        let cam_surf_y = sample_landscape_height_m(eye.x, eye.z, self.seed);
        let cam_in_water_exact = self.world.is_water_at(eye);
        let in_or_near_water = cam_in_water_exact
            || (eye.y >= 63.5
                && eye.y < 64.35
                && self.world.is_water_at(Vec3::new(eye.x, 63.5, eye.z)));
        let overhead_cover = !in_or_near_water && self.world.has_overhead_cover(eye, 48.0);
        // Yapay kamera-tabanlı karartma kaldırıldı: kapalı oda / pencere ışığı artık gerçek 3B Voksel GI
        // (GPU Radiance Volume) ile her pikselin kendi konumunda hesaplanıyor.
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
                surf_y = probe_y + mirugeng_voxel::MICRO_VOXEL_M;
            }
            -(surf_y - eye.y).max(0.0) - 1.0
        } else {
            (cam_surf_y - eye.y).max(0.0)
        };

        self.gi_sync_cd = (self.gi_sync_cd - dt).max(0.0);
        self.gi_emissive_cd = (self.gi_emissive_cd - dt).max(0.0);
        let need_rt = self.path_tracing || self.last_mirror_plane.is_some();
        let gi_out = crate::gi_sync::sync_voxel_gi_and_lights(
            &self.world,
            self.flora_lists.as_slice(),
            &mut state.pipeline,
            self.gi_quality,
            &mut self.gi_occ_buf,
            &mut self.gi_last_origin,
            &mut self.gi_dirty,
            &mut self.gi_sync_cd,
            &mut self.gi_emissive_cd,
            &mut self.gi_last_sun_y,
            &mut self.gi_last_lod0_gen,
            &mut self.cached_emissive_lights,
            &mut self.gi_nearby_trees,
            &mut self.gi_trees_eye,
            &mut self.gi_trees_count,
            &mut self.rt_grid_buf,
            &mut self.rt_pool_buf,
            &mut self.rt_last_origin,
            &mut self.rt_pending_dirty,
            need_rt,
            eye,
            sun_dir.y,
        );
        let gi_origin_cell = gi_out.gi_origin_cell;
        let rt_origin_cell = gi_out.rt_origin_cell;
        if cam_depth > 4.0 {
            let cave_fog_t = ((cam_depth - 4.0) / 16.0).clamp(0.0, 1.0);
            fog_rgb = fog_rgb.lerp(Vec3::new(0.014, 0.017, 0.024), cave_fog_t);
        }

        let mut point_lights_pos_rad = gi_out.pos_rad;
        let mut point_lights_col_int = gi_out.col_int;
        let mut point_lights_occ_a = gi_out.occ_a;
        let mut point_lights_occ_b = gi_out.occ_b;
        let mut active_pl = gi_out.active_pl as u32;
        // Dikili meşalelerin (placed_torches) doğrudan anlık sıcak titreşen nokta ışığı
        for (ti, t) in self.placed_torches.iter().enumerate() {
            if (active_pl as usize) >= point_lights_pos_rad.len() {
                break;
            }
            let rel = t.flame_pos - eye;
            if rel.length_squared() > 36.0 * 36.0 {
                continue;
            }
            let flk = 1.0
                + 0.08 * (elapsed * 12.1 + ti as f32 * 1.7).sin()
                + 0.05 * (elapsed * 19.3 + ti as f32 * 2.9).cos();
            let slot = active_pl as usize;
            point_lights_pos_rad[slot] = [rel.x, rel.y, rel.z, 12.5];
            point_lights_col_int[slot] = [1.0, 0.58, 0.18, 2.25 * flk];
            point_lights_occ_a[slot] = [0.0; 4];
            point_lights_occ_b[slot] = [0.0; 4];
            active_pl += 1;
        }
        // Elde Meşale / Işık Küresi (CatalogKind::LightOrb) tutulduğunda canlı sıcak nokta ışığı yay
        let holding_torch = self
            .inventory
            .active_stack()
            .and_then(|s| crate::catalog::CATALOG_ITEMS.get(s.item))
            .is_some_and(|e| e.kind == crate::catalog::CatalogKind::LightOrb);
        if holding_torch && !point_lights_pos_rad.is_empty() {
            let (fwd_t, right_t, up_t) = self.player.basis();
            let rel_pos = right_t * 0.28 + fwd_t * 0.48 - up_t * 0.16;
            let flicker = 1.0
                + 0.07 * (elapsed * 11.3).sin()
                + 0.04 * (elapsed * 19.7).cos();
            let slot = (active_pl as usize).min(point_lights_pos_rad.len() - 1);
            point_lights_pos_rad[slot] = [rel_pos.x, rel_pos.y, rel_pos.z, 13.5];
            point_lights_col_int[slot] = [1.0, 0.62, 0.24, 2.35 * flicker];
            point_lights_occ_a[slot] = [0.0; 4];
            point_lights_occ_b[slot] = [0.0; 4];
            if (active_pl as usize) < point_lights_pos_rad.len() {
                active_pl += 1;
            }
        }
        let point_light_meta = [
            active_pl as f32,
            brush_half_ext[0],
            brush_half_ext[1],
            brush_half_ext[2],
        ];
        let (chop_params, chop_hit) = match self.tree_chop {
            Some(c) => (
                [
                    c.tree_pos.x,
                    c.tree_pos.y,
                    c.tree_pos.z,
                    (c.progress / crate::mining::TREE_CHOP_TIME_S).clamp(0.0, 1.0),
                ],
                [c.hit_point.x, c.hit_point.y, c.hit_point.z, 0.0],
            ),
            None => ([0.0; 4], [0.0; 4]),
        };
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
                if self.shadows_enabled {
                    self.mirror_bounces.clamp(1, 4) as f32
                } else {
                    -(self.mirror_bounces.clamp(1, 4) as f32)
                },
                1.0 / SHADOW_MAP_RES as f32,
            ],
            planet_seed_params: [
                mirugeng_voxel::active_world_gen_config().planet_radius_m(),
                mirugeng_voxel::active_world_gen_config().planet_equator_z_m(),
                if self.view_mode > 0 {
                    10.0 + self.view_mode as f32
                } else if self.show_weight_heatmap {
                    4.0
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
                self.cloud_mode as f32,
                self.cloud_min_y,
                self.cloud_max_y,
                self.cloud_coverage,
            ],
            gi_origin_cell,
            mirror_plane,
            rt_origin_cell,
            foliage_params: [
                0.0,
                FOLIAGE_WRAP_DIFFUSE,
                FOLIAGE_THIN_SSS,
                FOLIAGE_ALBEDO_DESAT,
            ],
            chop_params,
            chop_hit,
        };
        state.pipeline.update_scene(&state.ctx, &ubo);
        state
            .pipeline
            .set_ambient_weather({
                // Soğuk Kuzey ormanı (Taiga/Tundra) kırağı zerreleri + yüksek sırt (y > 126 m) kar tozu.
                // Yağmur/kar yağarken ortam zerreleri sönümlenir; hava açıkken seyrek kalır.
                use mirugeng_voxel::biome_gen::BiomeId;
                let cold = matches!(
                    self.weather.active_biome,
                    BiomeId::Taiga | BiomeId::Tundra
                );
                let alpine = ((eye.y - 120.0) / 8.0).clamp(0.0, 1.0);
                let precip = self.weather.rain_intensity.max(self.weather.snow_intensity);
                let ug_fade = if cam_depth > 1.5 {
                    (1.0 - (cam_depth - 1.5) / 2.0).clamp(0.0, 1.0)
                } else {
                    1.0
                };
                let dens = (if cold { 0.42f32 } else { 0.34f32 }).max(0.38 * alpine)
                    * (1.0 - precip).clamp(0.0, 1.0)
                    * ug_fade;
                let twig_ratio = 0.30 * (1.0 - alpine);
                if dens > 0.001 {
                    [dens, twig_ratio, 0.0, 1.0]
                } else {
                    let mut ap = self.weather.ambient_params();
                    ap[0] *= ug_fade;
                    ap
                }
            });

        let eff_shadows = shadows_enabled;
        let eff_clouds = cloud_mode;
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
            suppress_weather_particles: overhead_cover || cam_depth > 2.2,
            fsr_mode: self.fsr_mode,
            bloom_enabled: self.bloom_enabled,
            god_rays_enabled: self.god_rays_enabled,
            auto_exposure_enabled: self.auto_exposure_enabled,
            mirror_bounces: self.mirror_bounces,
            path_tracing: self.path_tracing,
            soft_voxels: self.foliage_soft,
        });
        let center_overlay_open = self.menu_open || self.inventory.open || self.mode_wheel.open;
        let _ = state.pipeline.ensure_extent(&state.ctx);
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
            center_overlay_open,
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
            let shot_frame = std::env::var("MIRUGENG_SCREENSHOT_FRAME")
                .ok()
                .and_then(|v| v.parse::<u64>().ok())
                .unwrap_or(50);
            if self.total_frames == shot_frame {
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
