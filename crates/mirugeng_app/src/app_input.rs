//! Pencere, klavye ve fare girdi olayları (`MirugengApp`).

use std::time::Instant;

use glam::Vec3;
use mirugeng_voxel::get_or_build_atlas;
use winit::dpi::PhysicalPosition;
use winit::event::{DeviceEvent, ElementState, MouseButton, WindowEvent};
use winit::event_loop::ActiveEventLoop;
use winit::keyboard::{KeyCode, PhysicalKey};

use crate::spawn::{find_biome_teleport_target, DISCOVERY_TARGETS};
use crate::start_menu::{landing_hit_test, start_menu_hit_test, LandingHit, NewWorldField, StartScreen};
use crate::ui_menu::menu_hit_test;
use crate::{MirugengApp, DOUBLE_TAP_WINDOW_SECS};

impl MirugengApp {
    pub(crate) fn handle_window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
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
                                                KeyCode::Digit3 => self.activate_start_menu(2, event_loop),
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
                                    StartScreen::Loading => {}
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
                                    KeyCode::KeyC => {
                                        self.random_face_colors = !self.random_face_colors
                                    }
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

    pub(crate) fn handle_device_event(&mut self, event: DeviceEvent) {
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
}
