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
                self.inventory.return_all_tray_items();
                self.inventory.using_workbench = false;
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
                if self.inventory.open {
                    if let Some(state) = self.render.as_ref() {
                        let ext = state.ctx.swapchain.extent;
                        self.inventory.update_ui_drag_cursor(
                            self.cursor_pos.0,
                            self.cursor_pos.1,
                            ext.width,
                            ext.height,
                        );
                        let hit = crate::inventory::inventory_hit_test(
                            self.cursor_pos.0,
                            self.cursor_pos.1,
                            ext.width,
                            ext.height,
                            self.inventory.survival_mode,
                        );
                        let (hover_idx, hover_tray, hover_recipe) = match hit {
                            Some(crate::inventory::InventoryHit::BagSlot(slot)) => {
                                (Some(slot), None, None)
                            }
                            Some(crate::inventory::InventoryHit::CatalogItem(item)) => (
                                crate::inventory::ALL_ITEMS.iter().position(|&k| k == item),
                                None,
                                None,
                            ),
                            Some(crate::inventory::InventoryHit::TraySlot(t)) => {
                                (None, Some(t), None)
                            }
                            Some(crate::inventory::InventoryHit::TrayCraft(r)) => {
                                (None, None, Some(r))
                            }
                            _ => (None, None, None),
                        };
                        if hover_idx != self.inventory.hovered_item
                            || hover_tray != self.inventory.hovered_tray
                            || hover_recipe != self.inventory.hovered_recipe
                            || self.inventory.dragging.is_some()
                        {
                            self.inventory.hovered_item = hover_idx;
                            self.inventory.hovered_tray = hover_tray;
                            self.inventory.hovered_recipe = hover_recipe;
                            self.menu_dirty = true;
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
                                            self.activate_start_menu(8, event_loop);
                                        } else if code == KeyCode::Tab && !event.repeat {
                                            self.active_field = match self.active_field {
                                                NewWorldField::Name => NewWorldField::Seed,
                                                NewWorldField::Seed => NewWorldField::Name,
                                            };
                                            self.menu_dirty = true;
                                        } else if code == KeyCode::Enter && !event.repeat {
                                            mirugeng_voxel::set_active_world_gen_config(
                                                self.new_world_cfg,
                                            );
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
                            // Minecraft tarzı komut/sohbet konsolu açıkken tüm klavye metin girişine gider
                            if self.console.open {
                                if event.state == ElementState::Pressed {
                                    match code {
                                        KeyCode::Escape => {
                                            self.console.close();
                                            self.set_cursor_lock(true);
                                            self.menu_dirty = true;
                                        }
                                        KeyCode::Enter | KeyCode::NumpadEnter => {
                                            if let Some(act) = self.console.submit() {
                                                self.execute_console_action(act);
                                            }
                                            self.set_cursor_lock(true);
                                            self.menu_dirty = true;
                                        }
                                        KeyCode::Backspace => {
                                            self.console.backspace();
                                            self.menu_dirty = true;
                                        }
                                        KeyCode::Tab => {
                                            if self.console.autocomplete() {
                                                self.menu_dirty = true;
                                            }
                                        }
                                        KeyCode::ArrowUp => {
                                            self.console.history_up();
                                            self.menu_dirty = true;
                                        }
                                        KeyCode::ArrowDown => {
                                            self.console.history_down();
                                            self.menu_dirty = true;
                                        }
                                        _ => {
                                            if let Some(txt) = event.text.as_ref() {
                                                for ch in txt.chars() {
                                                    self.console.push_char(ch);
                                                }
                                                self.menu_dirty = true;
                                            }
                                        }
                                    }
                                }
                                return;
                            }
                            // Komut satırını aç (`/` veya `Enter` — Türkçe Q klavyede Shift+7 dahil!)
                            if event.state == ElementState::Pressed
                                && !event.repeat
                                && !self.menu_open
                                && !self.map_open
                                && !self.inventory.open
                            {
                                let is_slash = code == KeyCode::Slash
                                    || code == KeyCode::NumpadDivide
                                    || event.text.as_deref() == Some("/");
                                let is_enter =
                                    code == KeyCode::Enter || code == KeyCode::NumpadEnter;
                                if is_slash || is_enter {
                                    self.console.open_with(if is_slash { "/" } else { "" });
                                    self.pressed_keys.clear();
                                    self.set_cursor_lock(false);
                                    self.menu_dirty = true;
                                    return;
                                }
                            }
                            if code == KeyCode::Escape {
                                if !event.repeat {
                                    if self.inventory.open {
                                        self.inventory.dragging = None;
                                        self.inventory.drag_cursor_hud = None;
                                        self.inventory.return_all_tray_items();
                                        self.inventory.using_workbench = false;
                                        self.inventory.open = false;
                                        self.menu_dirty = true;
                                        self.set_cursor_lock(true);
                                    } else if self.map_open {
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
                                if self.map_open {
                                    match code {
                                        KeyCode::KeyM => {
                                            self.map_open = false;
                                            self.genesis_active = false;
                                            self.menu_dirty = true;
                                            if self.pending_world_rebuild {
                                                let s = self.seed;
                                                self.rebuild_world_for_seed(s);
                                            }
                                            self.set_cursor_lock(true);
                                        }
                                        KeyCode::KeyR => {
                                            let new_seed = self.next_random_seed();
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
                                        }
                                        KeyCode::Space if self.genesis_active => {
                                            self.genesis_active = false;
                                            self.map_open = false;
                                            self.map_layer = 3;
                                            self.menu_dirty = true;
                                            if self.pending_world_rebuild {
                                                let s = self.seed;
                                                self.rebuild_world_for_seed(s);
                                            }
                                        }
                                        KeyCode::Digit1 => {
                                            self.genesis_active = false;
                                            self.map_layer = 0;
                                            self.map_dirty = true;
                                        }
                                        KeyCode::Digit2 => {
                                            self.genesis_active = false;
                                            self.map_layer = 1;
                                            self.map_dirty = true;
                                        }
                                        KeyCode::Digit3 => {
                                            self.genesis_active = false;
                                            self.map_layer = 2;
                                            self.map_dirty = true;
                                        }
                                        KeyCode::Digit4 => {
                                            self.genesis_active = false;
                                            self.map_layer = 3;
                                            self.map_dirty = true;
                                        }
                                        KeyCode::F11 => {
                                            if let Some(st) = self.render.as_ref() {
                                                if st.window.fullscreen().is_some() {
                                                    st.window.set_fullscreen(None);
                                                    let _ = st.window.request_inner_size(
                                                        winit::dpi::LogicalSize::new(1920, 1080),
                                                    );
                                                } else {
                                                    st.window.set_fullscreen(Some(
                                                        winit::window::Fullscreen::Borderless(None),
                                                    ));
                                                }
                                            }
                                        }
                                        _ => {}
                                    }
                                    return;
                                }
                                if self.menu_open || self.inventory.open {
                                    match code {
                                        KeyCode::KeyE if self.inventory.open => {
                                            self.inventory.open = false;
                                            self.inventory.dragging = None;
                                            self.inventory.drag_cursor_hud = None;
                                            self.inventory.return_all_tray_items();
                                            self.inventory.using_workbench = false;
                                            self.set_cursor_lock(true);
                                            self.menu_dirty = true;
                                        }
                                        KeyCode::KeyH if self.inventory.open => {
                                            self.inventory.toggle_survival_mode();
                                            self.menu_dirty = true;
                                        }
                                        KeyCode::F11 => {
                                            if let Some(st) = self.render.as_ref() {
                                                if st.window.fullscreen().is_some() {
                                                    st.window.set_fullscreen(None);
                                                    let _ = st.window.request_inner_size(
                                                        winit::dpi::LogicalSize::new(1920, 1080),
                                                    );
                                                } else {
                                                    st.window.set_fullscreen(Some(
                                                        winit::window::Fullscreen::Borderless(None),
                                                    ));
                                                }
                                            }
                                        }
                                        _ => {}
                                    }
                                    return;
                                }
                                match code {
                                    KeyCode::KeyM => {
                                        self.menu_open = false;
                                        self.map_open = true;
                                        self.map_dirty = true;
                                        self.pressed_keys.clear();
                                        self.set_cursor_lock(false);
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
                                        if self.player.grounded
                                            && !self.player.fly_mode
                                            && !self.player.glide_mode
                                        {
                                            self.audio.play(crate::audio::SoundId::Jump);
                                        }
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
                                            self.inventory.select_slot(0);
                                            self.menu_dirty = true;
                                        }
                                    }
                                    KeyCode::Digit2 => {
                                        if self.map_open {
                                            self.genesis_active = false;
                                            self.map_layer = 1;
                                            self.map_dirty = true;
                                        } else {
                                            self.inventory.select_slot(1);
                                            self.menu_dirty = true;
                                        }
                                    }
                                    KeyCode::Digit3 => {
                                        if self.map_open {
                                            self.genesis_active = false;
                                            self.map_layer = 2;
                                            self.map_dirty = true;
                                        } else {
                                            self.inventory.select_slot(2);
                                            self.menu_dirty = true;
                                        }
                                    }
                                    KeyCode::Digit4 => {
                                        if self.map_open {
                                            self.genesis_active = false;
                                            self.map_layer = 3;
                                            self.map_dirty = true;
                                        } else {
                                            self.inventory.select_slot(3);
                                            self.menu_dirty = true;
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
                                                self.reload_world_at_player();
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
                                    KeyCode::KeyE => {
                                        self.inventory.open = !self.inventory.open;
                                        self.audio.play(crate::audio::SoundId::UiOpen);
                                        if self.inventory.open {
                                            self.menu_open = false;
                                            self.map_open = false;
                                            self.set_cursor_lock(false);
                                        } else {
                                            self.inventory.dragging = None;
                                            self.inventory.drag_cursor_hud = None;
                                            self.inventory.return_all_tray_items();
                                            self.inventory.using_workbench = false;
                                            self.set_cursor_lock(true);
                                        }
                                        self.menu_dirty = true;
                                    }
                                    KeyCode::Digit5 => {
                                        self.inventory.select_slot(4);
                                        self.menu_dirty = true;
                                    }
                                    KeyCode::Digit6 => {
                                        self.inventory.select_slot(5);
                                        self.menu_dirty = true;
                                    }
                                    KeyCode::Digit7 => {
                                        self.inventory.select_slot(6);
                                        self.menu_dirty = true;
                                    }
                                    KeyCode::Digit8 => {
                                        self.inventory.select_slot(7);
                                        self.menu_dirty = true;
                                    }
                                    KeyCode::Digit9 => {
                                        self.inventory.select_slot(8);
                                        self.menu_dirty = true;
                                    }
                                    KeyCode::KeyB => {
                                        self.inventory.cycle_build_scale();
                                        self.menu_dirty = true;
                                    }
                                    KeyCode::KeyX => {
                                        self.inventory.cycle_build_axis();
                                        self.menu_dirty = true;
                                    }
                                    KeyCode::KeyH => {
                                        self.inventory.toggle_survival_mode();
                                        self.menu_dirty = true;
                                    }
                                    KeyCode::KeyQ => {
                                        self.inventory.place_rot_steps =
                                            (self.inventory.place_rot_steps + 1) & 3;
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
                                    KeyCode::F10 => {
                                        self.show_chunk_borders = !self.show_chunk_borders;
                                    }
                                    KeyCode::F11 => {
                                        if let Some(st) = self.render.as_ref() {
                                            if st.window.fullscreen().is_some() {
                                                st.window.set_fullscreen(None);
                                                let _ = st.window.request_inner_size(
                                                    winit::dpi::LogicalSize::new(1920, 1080),
                                                );
                                            } else {
                                                st.window.set_fullscreen(Some(
                                                    winit::window::Fullscreen::Borderless(None),
                                                ));
                                            }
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
                if self.start_screen.is_none() && !self.menu_open && !self.map_open {
                    let dy = match delta {
                        winit::event::MouseScrollDelta::LineDelta(_, y) => {
                            if y > 0.0 {
                                1
                            } else if y < 0.0 {
                                -1
                            } else {
                                0
                            }
                        }
                        winit::event::MouseScrollDelta::PixelDelta(p) => {
                            if p.y > 0.0 {
                                1
                            } else if p.y < 0.0 {
                                -1
                            } else {
                                0
                            }
                        }
                    };
                    if dy != 0 {
                        if self.inventory.drag_place_start.is_some() {
                            self.inventory.drag_extra_y =
                                (self.inventory.drag_extra_y + dy).clamp(-12, 12);
                        } else {
                            self.inventory.scroll_slot(dy);
                        }
                        self.menu_dirty = true;
                    }
                }
            }
            WindowEvent::MouseInput { state, button, .. } => match button {
                MouseButton::Right => {
                    if self.inventory.open {
                        if state == ElementState::Pressed {
                            if let Some(st) = self.render.as_ref() {
                                let ext = st.ctx.swapchain.extent;
                                if let Some(hit) = crate::inventory::inventory_hit_test(
                                    self.cursor_pos.0,
                                    self.cursor_pos.1,
                                    ext.width,
                                    ext.height,
                                    self.inventory.survival_mode,
                                ) {
                                    match hit {
                                        crate::inventory::InventoryHit::BagSlot(slot) => {
                                            if let Some(item) = self.inventory.bag_item_at(slot) {
                                                self.inventory.assign_item_to_active(item);
                                                self.menu_dirty = true;
                                            }
                                        }
                                        crate::inventory::InventoryHit::CatalogItem(item) => {
                                            self.inventory.assign_item_to_active(item);
                                            self.menu_dirty = true;
                                        }
                                        crate::inventory::InventoryHit::TraySlot(slot) => {
                                            self.inventory.return_tray_slot(slot);
                                            self.menu_dirty = true;
                                        }
                                        crate::inventory::InventoryHit::HotbarSlot(slot) => {
                                            self.inventory.select_slot(slot);
                                            self.menu_dirty = true;
                                        }
                                        crate::inventory::InventoryHit::TrayCraft(_)
                                        | crate::inventory::InventoryHit::BagArea
                                        | crate::inventory::InventoryHit::TrayArea => {}
                                    }
                                }
                            }
                        }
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
                                    self.activate_menu_item(idx, -1, event_loop);
                                }
                            }
                        }
                        return;
                    }
                    if !self.cursor_locked {
                        self.right_mouse_looking = state == ElementState::Pressed;
                    } else if self.start_screen.is_none()
                        && !self.menu_open
                        && !self.map_open
                    {
                        if state == ElementState::Pressed {
                            // 1. Half-Life tarzı taşıma: elde tutulan varsa nazikçe bırak, yoksa bakılan eşyayı yakala
                            if let Some(kind) = self.effects.release_grab() {
                                self.inventory
                                    .set_toast(format!("BIRAKILDI: {}", kind.short_label()));
                                self.menu_dirty = true;
                                return;
                            }
                            let eye = self.player.eye_position_f64();
                            let (fwd, _, _) = self.player.basis();
                            if let Some((d_idx, _, _)) = self.effects.raycast_drop(eye, fwd, 4.8) {
                                if let Some(kind) = self.effects.grab_drop(d_idx) {
                                    self.inventory.set_toast(format!(
                                        "TASIYOR: {} (SOL:FIRLAT SAG:BIRAK)",
                                        kind.short_label()
                                    ));
                                    self.menu_dirty = true;
                                    return;
                                }
                            }
                            // 1b. Yere konmuş Çalışma Masası veya Taş Fırın'a sağ tık etkileşimi!
                            if let Some((o_idx, _, _)) =
                                self.inventory.raycast_objects(eye, fwd, 4.0)
                            {
                                let obj_kind = self.inventory.objects[o_idx].kind;
                                if obj_kind == crate::inventory::ItemKind::Workbench {
                                    self.inventory.using_workbench = true;
                                    self.inventory.open = true;
                                    self.audio.play(crate::audio::SoundId::UiOpen);
                                    self.set_cursor_lock(false);
                                    self.inventory
                                        .set_toast("CALISMA MASASI ACIK (TUM TARIFLER)");
                                    self.menu_dirty = true;
                                    return;
                                }
                                if obj_kind == crate::inventory::ItemKind::Furnace {
                                    let furn_pos = self.inventory.objects[o_idx].pos
                                        + glam::DVec3::new(0.0, 0.75, 0.0);
                                    if let Some(held) = self.inventory.active_item() {
                                        let smelted = match held {
                                            crate::inventory::ItemKind::IronOre => Some((
                                                crate::inventory::ItemKind::IronIngot,
                                                "ERITILDI: DEMIR KULCE!",
                                            )),
                                            crate::inventory::ItemKind::RawMeat => Some((
                                                crate::inventory::ItemKind::CookedMeat,
                                                "PISIRILDI: PISMIS ET!",
                                            )),
                                            _ => None,
                                        };
                                        if let Some((out_item, msg)) = smelted {
                                            if self.inventory.consume_item(held, 1) {
                                                self.effects.trigger_swing_styled(
                                                    crate::drops::SwingStyle::PlaceBlock,
                                                );
                                                self.effects.spawn_layered_burst(
                                                    furn_pos,
                                                    [1.0, 0.52, 0.14],
                                                    [1.0, 0.88, 0.34],
                                                    8,
                                                );
                                                self.effects.spawn_drop(out_item, 1, furn_pos);
                                                self.audio
                                                    .play(crate::audio::SoundId::CraftSuccess);
                                                self.inventory.set_toast(msg);
                                                self.menu_dirty = true;
                                                return;
                                            }
                                        }
                                    }
                                    self.inventory.set_toast(
                                        "FIRIN: DEMIR CEVHERI / CIG ET TUTUP SAG TIKLA!",
                                    );
                                    self.menu_dirty = true;
                                    return;
                                }
                            }
                            if let Some(item) = self.inventory.active_item() {
                                // 2. Kamp ateşinde Çiğ Et pişirme (sağ tıkla ateşe tut -> Pişmiş Et!)
                                if item == crate::inventory::ItemKind::RawMeat {
                                    if let Some((o_idx, _, _)) =
                                        self.inventory.raycast_objects(eye, fwd, 4.0)
                                    {
                                        if self.inventory.objects[o_idx].kind
                                            == crate::inventory::ItemKind::Campfire
                                        {
                                            let fire_pos = self.inventory.objects[o_idx].pos
                                                + glam::DVec3::new(0.0, 0.55, 0.0);
                                            if self.inventory.consume_item(item, 1) {
                                                self.effects.trigger_swing_styled(
                                                    crate::drops::SwingStyle::PlaceBlock,
                                                );
                                                self.effects.spawn_layered_burst(
                                                    fire_pos,
                                                    [1.0, 0.56, 0.16],
                                                    [1.0, 0.90, 0.36],
                                                    8,
                                                );
                                                self.effects.spawn_drop(
                                                    crate::inventory::ItemKind::CookedMeat,
                                                    1,
                                                    fire_pos,
                                                );
                                                self.audio
                                                    .play(crate::audio::SoundId::CraftSuccess);
                                                self.inventory
                                                    .set_toast("PISIRILDI: PISMIS ET!");
                                                self.menu_dirty = true;
                                                return;
                                            }
                                        }
                                    }
                                }
                                // 3. Yiyecek yeme (Çiğ Et / Pişmiş Et -> Açlık + Can yenile!)
                                if let Some((h_gain, hp_gain)) = item.food_value() {
                                    if self.inventory.vitals.hunger >= 99.5
                                        && self.inventory.vitals.health >= 99.5
                                    {
                                        self.inventory.set_toast("KARNIN TOK!");
                                        self.menu_dirty = true;
                                        return;
                                    }
                                    if self.inventory.consume_item(item, 1) {
                                        self.inventory.vitals.feed(h_gain, hp_gain);
                                        self.effects.trigger_swing_styled(
                                            crate::drops::SwingStyle::PlaceBlock,
                                        );
                                        self.inventory.set_toast(format!(
                                            "YENDI: {} (+{} ACLIK)",
                                            item.short_label(),
                                            h_gain as i32
                                        ));
                                        self.menu_dirty = true;
                                    }
                                    return;
                                }
                                if !item.is_placeable() {
                                    return;
                                }
                                if item.species_idx() == mirugeng_render::flora::SPECIES_OBJ_CUBE {
                                    if let Some((pos, _)) = self.compute_place_target() {
                                        self.inventory.drag_place_start = Some(pos);
                                        self.inventory.drag_extra_y = 0;
                                        self.menu_dirty = true;
                                    }
                                } else {
                                    self.try_place_active_item();
                                }
                            }
                        } else if state == ElementState::Released {
                            self.finish_drag_place();
                        }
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
                    if self.inventory.open {
                        if let Some(st) = self.render.as_ref() {
                            let ext = st.ctx.swapchain.extent;
                            let hit = crate::inventory::inventory_hit_test(
                                self.cursor_pos.0,
                                self.cursor_pos.1,
                                ext.width,
                                ext.height,
                                self.inventory.survival_mode,
                            );
                            if state == ElementState::Pressed {
                                self.inventory.update_ui_drag_cursor(
                                    self.cursor_pos.0,
                                    self.cursor_pos.1,
                                    ext.width,
                                    ext.height,
                                );
                                if let Some(h) = hit {
                                    self.inventory.begin_ui_drag(h);
                                    if matches!(h, crate::inventory::InventoryHit::TrayCraft(_)) {
                                        self.audio.play(crate::audio::SoundId::CraftSuccess);
                                    } else {
                                        self.audio.play(crate::audio::SoundId::UiClick);
                                    }
                                    self.menu_dirty = true;
                                }
                            } else if state == ElementState::Released
                                && self.inventory.dragging.is_some()
                            {
                                self.inventory.finish_ui_drag(hit);
                                self.menu_dirty = true;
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
                                    self.activate_menu_item(idx, 1, event_loop);
                                }
                            }
                        }
                        return;
                    }
                    if state == ElementState::Pressed {
                        if !self.cursor_locked {
                            self.set_cursor_lock(true);
                        } else if self.inventory.drag_place_start.is_some() {
                            // Sağ tık sürüklerken sol tıka basılırsa inşa sürüklemesi iptal edilir
                            self.inventory.drag_place_start = None;
                            self.inventory.drag_extra_y = 0;
                            self.inventory.drag_dims = None;
                            self.menu_dirty = true;
                        } else if self.effects.is_holding_grab() {
                            // Taşınan eşyayı bakış yönünde Half-Life tarzı fırlat!
                            let (fwd, _, _) = self.player.basis();
                            if let Some(kind) = self.effects.throw_grab(fwd, 13.5) {
                                self.effects
                                    .trigger_swing_styled(crate::drops::SwingStyle::BarePunch);
                                self.inventory
                                    .set_toast(format!("FIRLATILDI: {}", kind.short_label()));
                                self.menu_dirty = true;
                            }
                        } else {
                            self.left_mouse_held = true;
                            self.hold_chop_cooldown = 0.34;
                            self.begin_drag_break();
                        }
                    } else if state == ElementState::Released {
                        self.left_mouse_held = false;
                        if self.cursor_locked {
                            self.finish_drag_break();
                        }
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
                && !self.inventory.open
                && !self.console.open
                && (self.cursor_locked || self.right_mouse_looking)
            {
                self.saw_raw_motion = true;
                self.player.rotate(dx as f32, dy as f32);
                self.effects.viewmodel.add_sway(dx as f32, dy as f32);
            }
        }
    }

    fn current_swing_style(&self) -> crate::drops::SwingStyle {
        match self.inventory.active_item() {
            Some(
                crate::inventory::ItemKind::WoodAxe
                | crate::inventory::ItemKind::StoneAxe
                | crate::inventory::ItemKind::IronAxe
                | crate::inventory::ItemKind::WoodPickaxe
                | crate::inventory::ItemKind::StonePickaxe
                | crate::inventory::ItemKind::IronPickaxe
                | crate::inventory::ItemKind::Stick,
            ) => crate::drops::SwingStyle::ToolChop,
            Some(_) | None => crate::drops::SwingStyle::BarePunch,
        }
    }

    #[inline]
    fn tree_bite_radius(&self) -> f32 {
        match self
            .inventory
            .active_item()
            .map(|k| k.tree_chop_power())
            .unwrap_or(0)
        {
            6.. => 0.42,
            4..=5 => 0.34,
            2..=3 => 0.26,
            _ => 0.20,
        }
    }

    pub(crate) fn perform_hold_harvest(&mut self) {
        let eye = self.player.eye_position_f64();
        let (fwd, _, _) = self.player.basis();
        let fwd_xz = glam::Vec2::new(fwd.x, fwd.z);
        let style = self.current_swing_style();

        const HARVEST_REACH_M: f32 = 3.6;

        // 1. Öncelik: Canlılara yumruk / darbe (3.6 m menzil)
        if let Some((c_idx, _, _)) = self.creatures.raycast_creature(eye, fwd, HARVEST_REACH_M) {
            self.effects.trigger_swing_styled(style);
            let dmg = if self
                .inventory
                .active_item()
                .is_some_and(|k| !k.is_placeable())
            {
                2
            } else {
                1
            };
            if let Some((kind, hit_pos, hp, max_hp, killed)) =
                self.creatures.hit_creature(c_idx, fwd_xz, dmg)
            {
                if killed {
                    self.effects
                        .spawn_break_burst(hit_pos, [0.92, 0.24, 0.20], 16);
                    let meat_count = match kind {
                        crate::creatures::CreatureKind::Deer => 2,
                        crate::creatures::CreatureKind::Rabbit
                        | crate::creatures::CreatureKind::Duck
                        | crate::creatures::CreatureKind::Fox => 1,
                        crate::creatures::CreatureKind::Butterfly => 0,
                    };
                    if meat_count > 0 && self.inventory.survival_mode {
                        for _ in 0..meat_count {
                            self.effects.spawn_drop(
                                crate::inventory::ItemKind::RawMeat,
                                1,
                                hit_pos + glam::DVec3::new(0.0, 0.25, 0.0),
                            );
                        }
                        self.inventory.set_toast(format!(
                            "{} AVLANDI! (+{} CIG ET)",
                            kind.label_tr(),
                            meat_count
                        ));
                    } else {
                        self.inventory
                            .set_toast(format!("{} AVLANDI!", kind.label_tr()));
                    }
                } else {
                    self.effects
                        .spawn_break_burst(hit_pos, [0.95, 0.34, 0.26], 10);
                    self.inventory
                        .set_toast(format!("{} [{}/{}]", kind.label_tr(), hp, max_hp));
                }
                self.inventory.dirty_gpu = true;
                self.menu_dirty = true;
            }
            return;
        }

        // 2. Öncelik: Yerdeki yatay ağaç gövdesini parçalama (2.0 m menzil)
        if let Some((log_idx, _, hit_pos)) =
            self.trees.raycast_rolling_log(eye, fwd, HARVEST_REACH_M)
        {
            self.effects.trigger_swing_styled(style);
            let power = self
                .inventory
                .active_item()
                .map_or(1, |k| k.tree_chop_power());
            if let Some((log_pos, sp, rem_hp, broken)) = self.trees.hit_rolling_log(log_idx, power)
            {
                let (bark_rgb, _) = crate::tree_harvest::tree_species_colors(sp);
                let inner_wood = [0.76, 0.60, 0.38];
                if broken {
                    self.effects
                        .spawn_layered_burst(hit_pos, bark_rgb, inner_wood, 26);
                    for _ in 0..3 {
                        self.effects.spawn_drop(
                            crate::inventory::ItemKind::Log,
                            1,
                            log_pos + glam::DVec3::new(0.0, 0.25, 0.0),
                        );
                    }
                    self.inventory.set_toast("KUTUK PARCALANDI! (+3 KUTUK)");
                } else {
                    self.effects
                        .spawn_layered_burst(hit_pos, bark_rgb, inner_wood, 18);
                    self.inventory.set_toast(format!(
                        "KUTUK [{}/{}]",
                        crate::tree_harvest::ROLLING_LOG_MAX_HP - rem_hp,
                        crate::tree_harvest::ROLLING_LOG_MAX_HP
                    ));
                }
                self.inventory.dirty_gpu = true;
                self.menu_dirty = true;
            }
            return;
        }

        // 3. Öncelik: Yere devrilmiş ağacın dallarını ve yapraklarını kırpma (2.0 m menzil)
        if let Some((ft_idx, _, hit_pos)) = self.trees.raycast_fallen_tree(eye, fwd, HARVEST_REACH_M)
        {
            self.effects.trigger_swing_styled(style);
            let power = self
                .inventory
                .active_item()
                .map_or(1, |k| k.tree_chop_power());
            if let Some((center_pos, sp, rem_hp, trimmed)) =
                self.trees.trim_fallen_tree(ft_idx, power, self.seed)
            {
                let (bark_rgb, leaf_rgb) = crate::tree_harvest::tree_species_colors(sp);
                if trimmed {
                    self.effects
                        .spawn_layered_burst(hit_pos, leaf_rgb, bark_rgb, 26);
                    self.effects.spawn_break_burst(center_pos, bark_rgb, 14);
                    for _ in 0..2 {
                        self.effects.spawn_drop(
                            crate::inventory::ItemKind::Stick,
                            1,
                            hit_pos + glam::DVec3::new(0.0, 0.2, 0.0),
                        );
                    }
                    self.inventory
                        .set_toast("DALLAR KIRPILDI! (GOVDE KALDI)");
                } else {
                    self.effects
                        .spawn_layered_burst(hit_pos, leaf_rgb, bark_rgb, 20);
                    self.effects.spawn_drop(
                        crate::inventory::ItemKind::Stick,
                        1,
                        hit_pos + glam::DVec3::new(0.0, 0.2, 0.0),
                    );
                    self.inventory.set_toast(format!(
                        "DALLAR KIRPILIYOR [{}/{}]",
                        crate::tree_harvest::FALLEN_BRANCH_MAX_HP - rem_hp,
                        crate::tree_harvest::FALLEN_BRANCH_MAX_HP
                    ));
                }
                self.inventory.dirty_gpu = true;
                self.menu_dirty = true;
            }
            return;
        }

        // 4. Öncelik: Dikili ağaç gövdesine ilk vuruş -> gerçek 12.5 cm voksellere dönüştür + ilk yatay kesiği aç! (2.0 m menzil)
        if let Some(hit) = crate::tree_harvest::raycast_tree_trunk(
            eye,
            fwd,
            HARVEST_REACH_M,
            self.cached_flora_anchor,
            &self.cached_base_flora,
            &self.trees.chopped,
        ) {
            let tree_hit_pos = eye + fwd.as_dvec3() * hit.dist as f64;
            self.effects.trigger_swing_styled(style);
            // Statik GPU örneğini gizle, yerine birebir aynı konum/açı/ölçekte 12.5 cm düzenlenebilir vokselleri bas!
            self.trees.chopped.insert(hit.key);
            let kind_idx = hit
                .species_idx
                .saturating_sub(mirugeng_render::flora::SPECIES_TREE_BASE)
                / mirugeng_render::flora::TREE_LOD_COUNT;
            let bite_r = self.tree_bite_radius();
            // Ağacı pişirilmiş kanonik voksel ızgarasından f64 hassasiyetle bas + ilk ısırığı TEK geçişte oy!
            let (stamped, carved_voxels, stamp_dirty) = self.world.stamp_tree_voxels(
                hit.base_pos,
                hit.yaw,
                hit.scale,
                kind_idx,
                Some((tree_hit_pos, bite_r)),
            );
            self.upload_carved_chunks(&stamp_dirty);
            self.inventory.dirty_gpu = true;
            let (bark_rgb, _) = crate::tree_harvest::tree_species_colors(hit.species_idx);
            self.effects.spawn_layered_burst(
                tree_hit_pos,
                bark_rgb,
                [0.74, 0.58, 0.36],
                6,
            );

            let (severed, rem_slice) = self.world.check_tree_severed(
                &stamped,
                hit.base_pos.y as f32,
                tree_hit_pos.y as f32,
            );
            if let Some((sever_y, floating)) = severed {
                let tree = crate::tree_harvest::ActiveVoxelTree {
                    base_pos: hit.base_pos,
                    scale: hit.scale,
                    species_idx: hit.species_idx,
                    voxels: stamped,
                    carved_wood: carved_voxels,
                    sever_threshold: 1,
                };
                self.topple_severed_voxel_tree(tree, sever_y, &floating, fwd_xz);
            } else {
                let _ = self.trees.register_voxel_tree(
                    hit.base_pos,
                    hit.scale,
                    hit.species_idx,
                    stamped,
                    carved_voxels,
                );
                self.inventory
                    .set_toast(format!("YARIK ACILIYOR (KALAN: {})", rem_slice));
            }
            self.menu_dirty = true;
        } else {
            // 5. Öncelik: Doğal araziyi veya vokselleştirilmiş ağaç gövdesini oyma
            self.try_gather_terrain_resource();
        }
    }

    /// Yarığı tamamen açılıp kopan ağacın yalnızca havada kalan voksellerini kaldırır (kütük/dip yerde kalır!)
    /// ve üst ağacı fiziksel olarak oyuncudan uzağa doğru devirir; yere çarpınca fiziksel kütük + çubuk düşer.
    fn topple_severed_voxel_tree(
        &mut self,
        tree: crate::tree_harvest::ActiveVoxelTree,
        cut_y: f32,
        floating_voxels: &[(i32, i32, i32)],
        fall_dir_xz: glam::Vec2,
    ) {
        let (_, clear_dirty) = self.world.clear_voxels(floating_voxels);
        self.upload_carved_chunks(&clear_dirty);
        let pivot = glam::DVec3::new(tree.base_pos.x, cut_y as f64, tree.base_pos.z);
        self.trees.spawn_falling_tree(
            pivot,
            fall_dir_xz,
            tree.scale,
            tree.species_idx,
            [1.0, 1.0, 1.0],
        );
        self.inventory.dirty_gpu = true;
        self.audio.play(crate::audio::SoundId::TreeFall);
        self.inventory.set_toast("AGAC DEVRILIYOR!");
        self.menu_dirty = true;
    }

    fn begin_drag_break(&mut self) {
        let eye = self.player.eye_position_f64();
        let (fwd, _, _) = self.player.basis();
        if let Some((idx, _, _)) = self.inventory.raycast_objects(eye, fwd, 24.0) {
            let obj = self.inventory.objects[idx];
            if obj.kind.species_idx() == mirugeng_render::flora::SPECIES_OBJ_CUBE
                && !self.inventory.survival_mode
            {
                self.inventory.drag_break_start = Some(obj.pos);
            } else {
                let style = self.current_swing_style();
                self.effects.trigger_swing_styled(style);
                let hits_needed = if !self.inventory.survival_mode {
                    1
                } else if matches!(
                    obj.kind,
                    crate::inventory::ItemKind::StoneBlock
                        | crate::inventory::ItemKind::BasaltBlock
                        | crate::inventory::ItemKind::SandstoneBlock
                ) {
                    match self.inventory.active_item() {
                        Some(crate::inventory::ItemKind::IronPickaxe) => 1,
                        Some(crate::inventory::ItemKind::StonePickaxe) => 2,
                        _ => 3,
                    }
                } else {
                    2
                };
                let key = [
                    (obj.pos.x * 2.0).round() as i32,
                    (obj.pos.y * 2.0).round() as i32,
                    (obj.pos.z * 2.0).round() as i32,
                ];
                let drop_pos = obj.pos + glam::DVec3::new(0.0, obj.half_extents().y as f64, 0.0);
                let (done, broken) = self.effects.record_break_hit(key, hits_needed);
                if broken {
                    if let Some(removed) = self.inventory.remove(idx) {
                        self.audio.play(crate::audio::SoundId::BlockBreak);
                        self.effects
                            .spawn_break_burst(drop_pos, removed.kind.rgb(), 10);
                        if self.inventory.survival_mode {
                            self.effects.spawn_drop(removed.kind, 1, drop_pos);
                        }
                    }
                } else {
                    self.audio.play(crate::audio::SoundId::HitWood);
                    self.effects.spawn_break_burst(drop_pos, obj.kind.rgb(), 4);
                    self.inventory
                        .set_toast(format!("KIRILIYOR [{}/{}]", done, hits_needed));
                }
                self.menu_dirty = true;
            }
        } else {
            self.perform_hold_harvest();
        }
    }

    /// Doğal araziye sol tıklandığında ~1.1 m çaplı gerçek voksel küre oyuğu açar,
    /// etkilenen chunk'ları GPU'ya yükler, parçacık patlatır ve fiziksel eşya düşürür.
    fn try_gather_terrain_resource(&mut self) {
        let eye = self.player.eye_position_f64();
        let (fwd, _, _) = self.player.basis();
        let style = self.current_swing_style();
        self.effects.trigger_swing_styled(style);
        let mut t = 0.15f32;
        while t <= 3.6 {
            let p = eye + fwd.as_dvec3() * t as f64;
            if self.world.is_solid_at_f64(p) {
                let drop_pos = p - fwd.as_dvec3() * 0.15 + glam::DVec3::new(0.0, 0.25, 0.0);
                use crate::inventory::ItemKind;
                use mirugeng_voxel::material;
                let can_mine_stone = !self.inventory.survival_mode
                    || self
                        .inventory
                        .active_item()
                        .is_some_and(|k| k.can_mine_stone());
                let vx0 = (p.x / 0.125).floor() as i32;
                let vy0 = (p.y / 0.125).floor() as i32;
                let vz0 = (p.z / 0.125).floor() as i32;
                let hit_mat = self.world.get_voxel(vx0, vy0, vz0);
                let is_wood_hit = matches!(
                    hit_mat,
                    material::WOOD
                        | material::BIRCH_WOOD
                        | material::LEAVES
                        | material::BIRCH_LEAVES
                        | material::AUTUMN_LEAVES
                );
                let is_hard_rock_hit = matches!(
                    hit_mat,
                    material::STONE
                        | material::MOSS_STONE
                        | material::WET_GRAVEL
                        | material::BASALT
                        | material::VOLCANIC_SAND
                        | material::CRYSTAL
                );
                // Kıramayacağımız sert taşa elle vurunca parça çıkmasın, yalnızca uyarı göster!
                if is_hard_rock_hit && !can_mine_stone {
                    self.inventory.set_toast("TAS ICIN KAZMA GEREKLI!");
                    self.menu_dirty = true;
                    return;
                }
                // Arazi blokları Hayatta Kalma modunda tek vuruşta kırılmasın (toprak 2; taş Wood=3, Stone=2, Iron=1!)
                if !is_wood_hit && self.inventory.survival_mode {
                    let hits_needed = if is_hard_rock_hit {
                        match self.inventory.active_item() {
                            Some(crate::inventory::ItemKind::IronPickaxe) => 1,
                            Some(crate::inventory::ItemKind::StonePickaxe) => 2,
                            _ => 3,
                        }
                    } else {
                        2
                    };
                    let cell_key = [vx0.div_euclid(4), vy0.div_euclid(4), vz0.div_euclid(4)];
                    let (done, broken) = self.effects.record_break_hit(cell_key, hits_needed);
                    if !broken {
                        let chip_rgb = match hit_mat {
                            material::STONE | material::MOSS_STONE | material::WET_GRAVEL => {
                                ItemKind::StoneBlock.rgb()
                            }
                            material::BASALT | material::VOLCANIC_SAND => {
                                ItemKind::BasaltBlock.rgb()
                            }
                            material::SAND => ItemKind::SandstoneBlock.rgb(),
                            material::SNOW => ItemKind::SnowBlock.rgb(),
                            _ => ItemKind::GrassBlock.rgb(),
                        };
                        self.effects.spawn_break_burst(drop_pos, chip_rgb, 4);
                        let chip_snd = if is_wood_hit {
                            crate::audio::SoundId::HitWood
                        } else if matches!(
                            hit_mat,
                            material::STONE
                                | material::MOSS_STONE
                                | material::BASALT
                                | material::WET_GRAVEL
                                | material::CRYSTAL
                        ) {
                            crate::audio::SoundId::HitStone
                        } else {
                            crate::audio::SoundId::HitDirt
                        };
                        self.audio.play(chip_snd);
                        self.inventory
                            .set_toast(format!("KIRILIYOR [{}/{}]", done, hits_needed));
                        self.menu_dirty = true;
                        return;
                    }
                }
                let res = if is_wood_hit {
                    let bite_r = self.tree_bite_radius();
                    self.world.carve_sphere_f64(p, bite_r, true)
                } else {
                    let dig_r = match self.inventory.active_item() {
                        Some(crate::inventory::ItemKind::IronPickaxe) => 0.65,
                        _ => 0.55,
                    };
                    self.world.carve_sphere_f64(p, dig_r, can_mine_stone)
                };
                if res.carved_voxels > 0 {
                    self.upload_carved_chunks(&res.dirty_chunks);
                    let carve_snd = if is_wood_hit {
                        crate::audio::SoundId::HitWood
                    } else if matches!(
                        res.dominant_material,
                        material::STONE
                            | material::MOSS_STONE
                            | material::BASALT
                            | material::WET_GRAVEL
                            | material::CRYSTAL
                    ) {
                        crate::audio::SoundId::HitStone
                    } else {
                        crate::audio::SoundId::BlockBreak
                    };
                    self.audio.play(carve_snd);
                    if is_wood_hit {
                        let bark_rgb = if hit_mat == material::BIRCH_WOOD {
                            [0.82, 0.80, 0.76]
                        } else {
                            [0.42, 0.28, 0.16]
                        };
                        self.effects.spawn_layered_burst(
                            drop_pos,
                            bark_rgb,
                            [0.74, 0.58, 0.36],
                            6,
                        );
                    }
                    // Yakındaki vokselleştirilmiş ağacın bağlantısını HER oymada (odun veya dip zemin) 3B BFS ile kontrol et!
                    if let Some(t_idx) = self.trees.find_active_voxel_tree_near(p) {
                        let (severed, rem) = {
                            let tr = &self.trees.active_voxel_trees[t_idx];
                            self.world.check_tree_severed(
                                &tr.voxels,
                                tr.base_pos.y as f32,
                                p.y as f32,
                            )
                        };
                        if let Some((sever_y, floating)) = severed {
                            let collapsed = self.trees.take_active_voxel_tree(t_idx);
                            self.topple_severed_voxel_tree(
                                collapsed,
                                sever_y,
                                &floating,
                                glam::Vec2::new(fwd.x, fwd.z),
                            );
                            if is_wood_hit {
                                return;
                            }
                        } else if is_wood_hit {
                            self.inventory
                                .set_toast(format!("YARIK ACILIYOR (KALAN: {})", rem));
                            self.menu_dirty = true;
                            return;
                        }
                    } else if is_wood_hit {
                        return;
                    }
                    let (drop_item, drop_count, pri_rgb, sec_rgb) = match res.dominant_material {
                        material::STONE | material::MOSS_STONE | material::WET_GRAVEL => (
                            ItemKind::StoneBlock,
                            1,
                            ItemKind::StoneBlock.rgb(),
                            [0.34, 0.36, 0.40],
                        ),
                        material::BASALT | material::VOLCANIC_SAND => (
                            ItemKind::BasaltBlock,
                            1,
                            ItemKind::BasaltBlock.rgb(),
                            [0.16, 0.17, 0.21],
                        ),
                        material::SAND => (
                            ItemKind::SandstoneBlock,
                            1,
                            ItemKind::SandstoneBlock.rgb(),
                            [0.72, 0.62, 0.38],
                        ),
                        material::SNOW => (
                            ItemKind::SnowBlock,
                            1,
                            ItemKind::SnowBlock.rgb(),
                            [0.76, 0.86, 0.96],
                        ),
                        material::CRYSTAL => (
                            ItemKind::CoolLightBlock,
                            1,
                            ItemKind::CoolLightBlock.rgb(),
                            [0.65, 0.95, 1.0],
                        ),
                        _ => (
                            ItemKind::GrassBlock,
                            1,
                            ItemKind::GrassBlock.rgb(),
                            [0.38, 0.25, 0.14],
                        ),
                    };
                    self.effects
                        .spawn_layered_burst(drop_pos, pri_rgb, sec_rgb, 14);
                    if self.inventory.survival_mode {
                        for _ in 0..drop_count {
                            self.effects.spawn_drop(drop_item, 1, drop_pos);
                        }
                        // Taş/Bazalt kazarken %25 olasılıkla bonus Demir Cevheri düşer!
                        if is_hard_rock_hit {
                            let ore_h = ((vx0 as u32).wrapping_mul(73856093)
                                ^ (vy0 as u32).wrapping_mul(19349663)
                                ^ (vz0 as u32).wrapping_mul(83492791))
                                & 3;
                            if ore_h == 0 {
                                self.effects.spawn_drop(ItemKind::IronOre, 1, drop_pos);
                                self.inventory.set_toast("+1 DEMIR CEVHERI BULDUN!");
                            }
                        }
                    }
                    // Altındaki zemin oyulan çiçek, mantar, çimen ve çalılar havada kalmasın -> sökülüp eşya düşsün!
                    let anchor = self.cached_flora_anchor;
                    let ground_flora_species = [
                        mirugeng_render::flora::SPECIES_GRASS,
                        mirugeng_render::flora::SPECIES_FLOWER,
                        mirugeng_render::flora::SPECIES_BUSH,
                        mirugeng_render::flora::SPECIES_OAK,
                        mirugeng_render::flora::SPECIES_TULIP_CLUSTER,
                    ];
                    let mut uprooted_any = false;
                    let mut uprooted_drops: Vec<(ItemKind, glam::DVec3, [f32; 3])> = Vec::new();
                    for sp in ground_flora_species {
                        let list = &mut self.cached_base_flora[sp];
                        let mut i = 0;
                        while i < list.len() {
                            let inst = list[i];
                            let wx = anchor.x + inst.pos_scale[0] as f64;
                            let wy = anchor.y + inst.pos_scale[1] as f64;
                            let wz = anchor.z + inst.pos_scale[2] as f64;
                            let dx = wx - p.x;
                            let dz = wz - p.z;
                            if dx * dx + dz * dz <= 0.95 * 0.95
                                && (wy - p.y).abs() <= 1.25
                                && !self.world.is_solid_at_f64(glam::DVec3::new(
                                    wx,
                                    wy - 0.08,
                                    wz,
                                ))
                            {
                                list.swap_remove(i);
                                uprooted_any = true;
                                if sp != mirugeng_render::flora::SPECIES_GRASS {
                                    let drop_k = if sp == mirugeng_render::flora::SPECIES_BUSH
                                        || sp == mirugeng_render::flora::SPECIES_OAK
                                    {
                                        ItemKind::Stick
                                    } else {
                                        ItemKind::GrassBlock
                                    };
                                    uprooted_drops.push((
                                        drop_k,
                                        glam::DVec3::new(wx, wy + 0.15, wz),
                                        [
                                            inst.rot_color[1].clamp(0.1, 1.0),
                                            inst.rot_color[2].clamp(0.1, 1.0),
                                            inst.rot_color[3].clamp(0.1, 1.0),
                                        ],
                                    ));
                                }
                            } else {
                                i += 1;
                            }
                        }
                    }
                    if uprooted_any {
                        self.inventory.dirty_gpu = true;
                        for (dk, dpos, drgb) in uprooted_drops {
                            self.effects.spawn_break_burst(dpos, drgb, 4);
                            if self.inventory.survival_mode {
                                self.effects.spawn_drop(dk, 1, dpos);
                            }
                        }
                    }
                } else if res.hit_hard_rock {
                    self.inventory.set_toast("TAS ICIN KAZMA GEREKLI!");
                }
                self.menu_dirty = true;
                return;
            }
            t += 0.04;
        }
    }

    fn finish_drag_break(&mut self) {
        let Some(start) = self.inventory.drag_break_start.take() else {
            return;
        };
        let eye = self.player.eye_position_f64();
        let (fwd, _, _) = self.player.basis();
        let end = self
            .inventory
            .raycast_objects(eye, fwd, 24.0)
            .map(|(idx, _, _)| self.inventory.objects[idx].pos)
            .unwrap_or(start);
        let step = self.inventory.build_scale() as f64;
        let max_span = if step <= 0.25 { 16 } else { 12 };
        let (center, he, _) =
            crate::inventory::InventoryState::compute_drag_cells(start, end, step, max_span);
        let eps = 0.02f64;
        let bmin = glam::DVec3::new(
            center.x - he.x as f64 - eps,
            center.y - he.y as f64 - eps,
            center.z - he.z as f64 - eps,
        );
        let bmax = glam::DVec3::new(
            center.x + he.x as f64 + eps,
            center.y + he.y as f64 + eps,
            center.z + he.z as f64 + eps,
        );
        let mut broken = Vec::new();
        for obj in &self.inventory.objects {
            let ohe = obj.half_extents();
            let c = glam::DVec3::new(obj.pos.x, obj.pos.y + ohe.y as f64, obj.pos.z);
            if c.x >= bmin.x
                && c.x <= bmax.x
                && c.y >= bmin.y
                && c.y <= bmax.y
                && c.z >= bmin.z
                && c.z <= bmax.z
            {
                broken.push((obj.kind, c));
            }
        }
        let was_survival = self.inventory.survival_mode;
        self.inventory.survival_mode = false;
        let removed = self.inventory.remove_in_box(center, he);
        self.inventory.survival_mode = was_survival;
        if removed > 0 {
            self.effects.trigger_swing();
            let burst_per = if broken.len() <= 3 { 12 } else { 4 };
            let bulk = broken.len() > 4;
            let mut grouped: Vec<(crate::inventory::ItemKind, u32, glam::DVec3)> = Vec::new();
            for (idx, (kind, pos)) in broken.into_iter().enumerate() {
                if idx < 14 {
                    self.effects.spawn_break_burst(pos, kind.rgb(), burst_per);
                }
                if was_survival {
                    if bulk {
                        if let Some(entry) = grouped.iter_mut().find(|(k, _, _)| *k == kind) {
                            entry.1 += 1;
                            entry.2 += pos;
                        } else {
                            grouped.push((kind, 1, pos));
                        }
                    } else {
                        self.effects.spawn_drop(kind, 1, pos);
                    }
                }
            }
            for (kind, count, sum_pos) in grouped {
                self.effects
                    .spawn_drop(kind, count, sum_pos / count as f64);
            }
        }
    }

    fn compute_drag_place_end(&self, start: glam::DVec3) -> glam::DVec3 {
        let eye = self.player.eye_position_f64();
        let (fwd, _, _) = self.player.basis();
        let step = self.inventory.build_scale() as f64;
        let fallback = if self.inventory.build_axis == crate::inventory::BuildAxisMode::Auto {
            self.compute_place_target().map(|(p, _)| p)
        } else {
            None
        };
        crate::inventory::InventoryState::project_drag_end(
            start,
            eye,
            fwd,
            self.inventory.build_axis,
            fallback,
            step,
            self.inventory.drag_extra_y,
        )
    }

    fn finish_drag_place(&mut self) {
        let Some(start) = self.inventory.drag_place_start.take() else {
            return;
        };
        let end = self.compute_drag_place_end(start);
        self.inventory.drag_extra_y = 0;
        self.inventory.drag_dims = None;
        self.menu_dirty = true;
        let scale = self.inventory.build_scale();
        let step = scale as f64;
        let max_span = if scale <= 0.25 { 16 } else { 12 };
        let (_, _, cells) =
            crate::inventory::InventoryState::compute_drag_cells(start, end, step, max_span);
        let Some(item) = self.inventory.active_item() else {
            return;
        };
        let he = item.half_extents() * scale;
        let pf = self.player.feet_pos;
        let pr = 0.30f64;
        let mut placed_any = false;
        for pos in cells {
            if self.inventory.overlaps_any(pos, he) {
                continue;
            }
            let bmin = glam::DVec3::new(pos.x - he.x as f64, pos.y, pos.z - he.z as f64);
            let bmax = glam::DVec3::new(
                pos.x + he.x as f64,
                pos.y + (he.y * 2.0) as f64,
                pos.z + he.z as f64,
            );
            if pf.x + pr > bmin.x
                && pf.x - pr < bmax.x
                && pf.y + 1.95 > bmin.y
                && pf.y < bmax.y
                && pf.z + pr > bmin.z
                && pf.z - pr < bmax.z
            {
                continue;
            }
            if !self.inventory.consume_item(item, 1) {
                self.inventory
                    .set_toast(format!("YETERSIZ: {}", item.short_label()));
                self.menu_dirty = true;
                break;
            }
            self.inventory.place(item, pos, 0.0, scale);
            placed_any = true;
        }
        if placed_any {
            self.audio.play(crate::audio::SoundId::BlockPlace);
            self.effects
                .trigger_swing_styled(crate::drops::SwingStyle::PlaceBlock);
        }
    }

    /// Crosshair altındaki hedefi (canlı, yerleştirilmiş blok, devrik gövde/ağaç, dikili ağaç,
    /// düşmüş eşya veya doğal arazi) tespit edip 3B outline kutusu + Türkçe etiketi döndürür.
    /// `(merkez, yarı_boyutlar, mode_w [1=inşa, 2=kır, 3=hedef], etiket, vurgu_renk_kodu)`.
    pub(crate) fn compute_look_target(&self) -> Option<(glam::DVec3, glam::Vec3, f32, String, u8)> {
        use mirugeng_render::{HUD_CYAN, HUD_GOLD, HUD_GREEN, HUD_RED};
        let step = self.inventory.build_scale() as f64;
        let max_span = if step <= 0.25 { 16 } else { 12 };
        if let Some(start) = self.inventory.drag_break_start {
            let eye = self.player.eye_position_f64();
            let (fwd, _, _) = self.player.basis();
            let end = self
                .inventory
                .raycast_objects(eye, fwd, 24.0)
                .map(|(idx, _, _)| self.inventory.objects[idx].pos)
                .unwrap_or(start);
            let (center, he, _) =
                crate::inventory::InventoryState::compute_drag_cells(start, end, step, max_span);
            return Some((center, he, 2.0, "KIRMA ALANI".to_string(), HUD_RED));
        }
        if let Some(start) = self.inventory.drag_place_start {
            let end = self.compute_drag_place_end(start);
            let (center, he, _) =
                crate::inventory::InventoryState::compute_drag_cells(start, end, step, max_span);
            return Some((center, he, 1.0, "INSA ALANI".to_string(), HUD_CYAN));
        }

        let eye = self.player.eye_position_f64();
        let (fwd, _, _) = self.player.basis();
        let holding_placeable = self
            .inventory
            .active_item()
            .is_some_and(|k| k.is_placeable());

        if let Some(kind) = self.effects.grabbed_item_kind() {
            if let Some(idx) = self.effects.grabbed_drop {
                if let Some(d) = self.effects.drops.get(idx) {
                    return Some((
                        d.pos,
                        glam::Vec3::splat(0.45),
                        6.0,
                        format!("TASIYOR: {} (SOL:FIRLAT)", kind.short_label()),
                        HUD_GOLD,
                    ));
                }
            }
        }

        const HARVEST_REACH_M: f32 = 3.6;

        // 1. Canlılar (3.6 m)
        if let Some((c_idx, _, _)) = self.creatures.raycast_creature(eye, fwd, HARVEST_REACH_M) {
            if let Some(c) = self.creatures.creatures.get(c_idx) {
                let r = match c.kind {
                    crate::creatures::CreatureKind::Butterfly => 0.45,
                    crate::creatures::CreatureKind::Rabbit
                    | crate::creatures::CreatureKind::Duck => 0.58,
                    crate::creatures::CreatureKind::Fox => 0.82,
                    crate::creatures::CreatureKind::Deer => 1.15,
                } * c.scale;
                let h = match c.kind {
                    crate::creatures::CreatureKind::Butterfly => 0.40,
                    crate::creatures::CreatureKind::Rabbit
                    | crate::creatures::CreatureKind::Duck => 0.55,
                    crate::creatures::CreatureKind::Fox => 0.72,
                    crate::creatures::CreatureKind::Deer => 1.25,
                } * c.scale;
                let center = glam::DVec3::new(c.pos.x, c.pos.y + h as f64 * 0.75, c.pos.z);
                return Some((
                    center,
                    glam::Vec3::new(r, h, r),
                    5.0,
                    format!("{} {}/{}", c.kind.label_tr(), c.hp, c.max_hp),
                    HUD_RED,
                ));
            }
        }

        // 2. Yerdeki yatay ağaç gövdesi (2.0 m)
        if let Some((log_idx, _, _)) = self.trees.raycast_rolling_log(eye, fwd, HARVEST_REACH_M) {
            if let Some(log) = self.trees.rolling_logs.get(log_idx) {
                let hx = (log.axis_dir.x.abs() * log.length * 0.55).max(0.55);
                let hz = (log.axis_dir.y.abs() * log.length * 0.55).max(0.55);
                return Some((
                    log.pos,
                    glam::Vec3::new(hx, 0.55, hz),
                    6.0,
                    format!("AGAC GOVDESI {}/{}", log.hp, log.max_hp),
                    HUD_GOLD,
                ));
            }
        }

        // 3. Yerdeki devrik ağaç (dalları kırpılmamış, 2.0 m)
        if let Some((ft_idx, _, hit_pos)) = self.trees.raycast_fallen_tree(eye, fwd, HARVEST_REACH_M)
        {
            if let Some(ft) = self.trees.falling.get(ft_idx) {
                return Some((
                    hit_pos,
                    glam::Vec3::splat(3.5 * ft.scale),
                    4.0,
                    format!(
                        "{} (DAL {}/{})",
                        crate::tree_harvest::tree_species_label(ft.species_idx),
                        ft.branch_hp,
                        crate::tree_harvest::FALLEN_BRANCH_MAX_HP
                    ),
                    HUD_GREEN,
                ));
            }
        }

        // 4. Dikili ağaç gövdesi (2.0 m) — tam vurulacak noktada %100 tam voksel-kutu önizlemesi!
        if let Some(hit) = crate::tree_harvest::raycast_tree_trunk(
            eye,
            fwd,
            HARVEST_REACH_M,
            self.cached_flora_anchor,
            &self.cached_base_flora,
            &self.trees.chopped,
        ) {
            let hit_p = eye + fwd.as_dvec3() * hit.dist as f64;
            let bite_r = self.tree_bite_radius();
            return Some((
                hit_p,
                glam::Vec3::splat(bite_r),
                3.0,
                crate::tree_harvest::tree_species_label(hit.species_idx).to_string(),
                HUD_GREEN,
            ));
        }

        // 5. Yerdeki düşmüş 3B eşyalar (4.5 m) — MC tarzı ince çerçeve!
        if let Some((d_idx, _, d_pos)) = self.effects.raycast_drop(eye, fwd, 4.5) {
            if let Some(drop) = self.effects.drops.get(d_idx) {
                return Some((
                    d_pos,
                    glam::Vec3::splat(0.22),
                    2.5,
                    format!("{} X{}", drop.kind.short_label(), drop.count),
                    HUD_GOLD,
                ));
            }
        }

        // 6. Oyuncunun yerleştirdiği blok / cisim (8.0 m) — MC tarzı keskin blok dış hattı!
        if let Some((o_idx, _, _)) = self.inventory.raycast_objects(eye, fwd, 8.0) {
            if let Some(obj) = self.inventory.objects.get(o_idx) {
                let lbl = obj.kind.short_label().to_string();
                if holding_placeable {
                    if let Some((pos, he)) = self.compute_place_target() {
                        return Some((
                            glam::DVec3::new(pos.x, pos.y + he.y as f64, pos.z),
                            he,
                            1.0,
                            lbl,
                            HUD_CYAN,
                        ));
                    }
                }
                let ohe = obj.half_extents();
                return Some((
                    glam::DVec3::new(obj.pos.x, obj.pos.y + ohe.y as f64, obj.pos.z),
                    ohe + glam::Vec3::splat(0.008),
                    2.5,
                    lbl,
                    HUD_CYAN,
                ));
            }
        }

        // 7. Doğal arazi veya vokselleştirilmiş ağaç (3.6 m) — %100 tam voksel-kutu önizlemesi!
        let mut t = 0.15f32;
        while t <= 3.6 {
            let p = eye + fwd.as_dvec3() * t as f64;
            if self.world.is_solid_at_f64(p) {
                let [vx, vy, vz] = mirugeng_voxel::EditableMicroWorld::world_to_voxel_f64(p);
                let mat = self.world.get_voxel(vx, vy, vz);
                use mirugeng_voxel::material;
                let is_wood = matches!(
                    mat,
                    material::WOOD
                        | material::BIRCH_WOOD
                        | material::LEAVES
                        | material::BIRCH_LEAVES
                        | material::AUTUMN_LEAVES
                );
                let (lbl, accent) = match mat {
                    material::STONE | material::MOSS_STONE | material::WET_GRAVEL => {
                        ("TAS (KAZMA)", HUD_GOLD)
                    }
                    material::BASALT | material::VOLCANIC_SAND => ("BAZALT (KAZMA)", HUD_GOLD),
                    material::CRYSTAL => ("KRISTAL (KAZMA)", HUD_CYAN),
                    material::SAND => ("KUM", HUD_GOLD),
                    material::SNOW => ("KAR", HUD_CYAN),
                    material::BIRCH_WOOD => ("HUS GOVDESI", HUD_GREEN),
                    material::WOOD => ("AGAC GOVDESI", HUD_GREEN),
                    material::LEAVES | material::BIRCH_LEAVES | material::AUTUMN_LEAVES => {
                        ("YAPRAK", HUD_GREEN)
                    }
                    material::DIRT => ("TOPRAK", HUD_GREEN),
                    _ => ("CIMEN / TOPRAK", HUD_GREEN),
                };
                if holding_placeable && !is_wood {
                    if let Some((pos, he)) = self.compute_place_target() {
                        return Some((
                            glam::DVec3::new(pos.x, pos.y + he.y as f64, pos.z),
                            he,
                            1.0,
                            lbl.to_string(),
                            accent,
                        ));
                    }
                }
                let sphere_r = if is_wood {
                    if self
                        .inventory
                        .active_item()
                        .is_some_and(|k| k.tree_chop_power() >= 2)
                    {
                        0.30
                    } else {
                        0.22
                    }
                } else {
                    0.55
                };
                return Some((p, glam::Vec3::splat(sphere_r), 3.0, lbl.to_string(), accent));
            }
            t += 0.04;
        }

        if holding_placeable {
            return self.compute_place_target().map(|(pos, he)| {
                (
                    glam::DVec3::new(pos.x, pos.y + he.y as f64, pos.z),
                    he,
                    1.0,
                    "YERLESTIR".to_string(),
                    HUD_CYAN,
                )
            });
        }
        None
    }

    /// Aktif hotbar öğesinin nereye koyulacağını hesaplar (sağ tık ve 3B yerleştirme outline önizlemesi paylaşır).
    pub(crate) fn compute_place_target(&self) -> Option<(glam::DVec3, glam::Vec3)> {
        let eye = self.player.eye_position_f64();
        let (fwd, _, _) = self.player.basis();
        let item = self.inventory.active_item()?;
        if !item.is_placeable() {
            return None;
        }
        let is_cube = item.species_idx() == mirugeng_render::flora::SPECIES_OBJ_CUBE;
        let scale = if is_cube { self.inventory.build_scale() } else { 1.0 };
        let step_d = scale as f64;
        let half_d = step_d * 0.5;
        let he = item.half_extents() * scale;

        // 1. Önce yerleştirilmiş mevcut atomik nesnelere çarpma kontrolü
        let obj_hit = self.inventory.raycast_objects(eye, fwd, 24.0);

        // 2. Arazi voksellerine (12.5 cm hassasiyetli adım) ışın taraması
        let mut terrain_hit: Option<(f32, glam::DVec3, glam::Vec3)> = None;
        let max_t = obj_hit.map_or(24.0f32, |(_, d, _)| d);
        let ray_step = 0.06f32;
        let mut t = 0.4f32;
        let mut prev_p = eye + fwd.as_dvec3() * 0.34;
        while t < max_t {
            let p = eye + fwd.as_dvec3() * t as f64;
            if self.world.is_solid_at_f64(p) {
                let d = (prev_p - p).as_vec3();
                let n = if d.y.abs() >= d.x.abs() && d.y.abs() >= d.z.abs() {
                    glam::Vec3::new(0.0, d.y.signum(), 0.0)
                } else if d.x.abs() >= d.z.abs() {
                    glam::Vec3::new(d.x.signum(), 0.0, 0.0)
                } else {
                    glam::Vec3::new(0.0, 0.0, d.z.signum())
                };
                terrain_hit = Some((t, p, n));
                break;
            }
            prev_p = p;
            t += ray_step;
        }

        let place_pos = if let Some((_, hit_p, norm)) = terrain_hit {
            let raw = hit_p + norm.as_dvec3() * 0.02;
            let raw_cx = raw.x + (norm.x * he.x) as f64;
            let raw_cz = raw.z + (norm.z * he.z) as f64;
            let (cx, cz) = if is_cube {
                // Seçili ölçek (1.0 / 0.5 / 0.25 / 0.125 m) dünya ızgarasına milimetrik kilit!
                (
                    (raw_cx / step_d).floor() * step_d + half_d,
                    (raw_cz / step_d).floor() * step_d + half_d,
                )
            } else {
                (raw_cx, raw_cz)
            };

            let bottom_y = if norm.y < -0.5 {
                if matches!(
            item.species_idx(),
            mirugeng_render::flora::SPECIES_OBJ_CUBE
                | mirugeng_render::flora::SPECIES_OBJ_WORKBENCH
                | mirugeng_render::flora::SPECIES_OBJ_FURNACE
        ) {
                    (raw.y / step_d).floor() * step_d - step_d
                } else {
                    (raw.y / 0.125).floor() * 0.125 - (he.y * 2.0) as f64
                }
            } else if is_cube {
                let mut by = (raw.y / step_d).floor() * step_d;
                for _ in 0..8 {
                    if !self.world.is_solid_at(glam::Vec3::new(
                        cx as f32,
                        (by + half_d * 0.5) as f32,
                        cz as f32,
                    )) {
                        break;
                    }
                    by += step_d;
                }
                by
            } else {
                let mut by = (raw.y / 0.125).ceil() * 0.125;
                for _ in 0..16 {
                    if !self
                        .world
                        .is_solid_at(glam::Vec3::new(cx as f32, (by + 0.06) as f32, cz as f32))
                    {
                        break;
                    }
                    by += 0.125;
                }
                by
            };
            glam::DVec3::new(cx, bottom_y, cz)
        } else if let Some((idx, _, norm)) = obj_hit {
            let target = self.inventory.objects[idx];
            let the = target.half_extents();
            let nx = target.pos.x + norm.x as f64 * (the.x + he.x) as f64;
            let nz = target.pos.z + norm.z as f64 * (the.z + he.z) as f64;
            let ny = if norm.y > 0.5 {
                target.pos.y + (the.y * 2.0) as f64
            } else if norm.y < -0.5 {
                target.pos.y - (he.y * 2.0) as f64
            } else {
                target.pos.y
            };
            if matches!(
            item.species_idx(),
            mirugeng_render::flora::SPECIES_OBJ_CUBE
                | mirugeng_render::flora::SPECIES_OBJ_WORKBENCH
                | mirugeng_render::flora::SPECIES_OBJ_FURNACE
        ) {
                glam::DVec3::new(
                    ((nx - half_d) / step_d).round() * step_d + half_d,
                    (ny / step_d).round() * step_d,
                    ((nz - half_d) / step_d).round() * step_d + half_d,
                )
            } else {
                glam::DVec3::new(nx, ny, nz)
            }
        } else {
            return None;
        };

        // Çakışma koruması: zaten dolu hücreye veya oyuncunun kendi gövdesine blok koyulmaz
        if self.inventory.overlaps_any(place_pos, he) {
            return None;
        }
        if matches!(
            item.species_idx(),
            mirugeng_render::flora::SPECIES_OBJ_CUBE
                | mirugeng_render::flora::SPECIES_OBJ_WORKBENCH
                | mirugeng_render::flora::SPECIES_OBJ_FURNACE
        ) {
            let pf = self.player.feet_pos;
            let pr = 0.30f64;
            let bmin = glam::DVec3::new(place_pos.x - he.x as f64, place_pos.y, place_pos.z - he.z as f64);
            let bmax = glam::DVec3::new(
                place_pos.x + he.x as f64,
                place_pos.y + (he.y * 2.0) as f64,
                place_pos.z + he.z as f64,
            );
            if pf.x + pr > bmin.x
                && pf.x - pr < bmax.x
                && pf.y + 1.95 > bmin.y
                && pf.y < bmax.y
                && pf.z + pr > bmin.z
                && pf.z - pr < bmax.z
            {
                return None;
            }
        }

        Some((place_pos, he))
    }

    fn try_place_active_item(&mut self) {
        if let Some((place_pos, _)) = self.compute_place_target() {
            let Some(item) = self.inventory.active_item() else {
                return;
            };
            let scale = if item.species_idx() == mirugeng_render::flora::SPECIES_OBJ_CUBE {
                self.inventory.build_scale()
            } else {
                1.0
            };
            let yaw = if item.species_idx() == mirugeng_render::flora::SPECIES_OBJ_CUBE {
                0.0
            } else {
                self.inventory.place_rot_steps as f32 * std::f32::consts::FRAC_PI_2
            };
            if !self.inventory.consume_item(item, 1) {
                self.inventory
                    .set_toast(format!("YETERSIZ: {}", item.short_label()));
                self.menu_dirty = true;
                return;
            }
            self.inventory.place(item, place_pos, yaw, scale);
            self.audio.play(crate::audio::SoundId::BlockPlace);
            self.effects
                .trigger_swing_styled(crate::drops::SwingStyle::PlaceBlock);
            self.menu_dirty = true;
        }
    }

    fn execute_console_action(&mut self, action: crate::console::ConsoleAction) {
        use crate::console::ConsoleAction;
        match action {
            ConsoleAction::SetGameMode { survival } => {
                self.inventory.survival_mode = survival;
                if !survival {
                    self.console
                        .push_log("OYUN MODU: YARATICI (CREATIVE - SINIRSIZ)", false);
                    self.inventory.set_toast("MOD: YARATICI");
                } else {
                    self.player.fly_mode = false;
                    self.console
                        .push_log("OYUN MODU: HAYATTA KALMA (SURVIVAL)", false);
                    self.inventory.set_toast("MOD: HAYATTA KALMA");
                }
            }
            ConsoleAction::SetTime(ang) => {
                self.sun_angle = ang;
                self.console
                    .push_log(format!("SAAT GUNCELLENDI (GUNES={:.2})", ang), false);
            }
            ConsoleAction::SetWeather(mode) => {
                self.weather.mode = mode;
                self.console
                    .push_log(format!("HAVA DURUMU: {}", mode.label()), false);
            }
            ConsoleAction::GiveItem { item, count } => {
                if let Some(kind) = item {
                    self.inventory.add_item(kind, count);
                    self.console.push_log(
                        format!("VERILDI: {} X{}", kind.short_label(), count),
                        false,
                    );
                    self.inventory
                        .set_toast(format!("+{} {}", count, kind.short_label()));
                } else {
                    for &kind in &crate::inventory::ALL_ITEMS {
                        self.inventory.add_item(kind, count);
                    }
                    self.console
                        .push_log(format!("TUM ESYALARDAN X{} VERILDI", count), false);
                    self.inventory.set_toast(format!("+{} TUM ESYALAR", count));
                }
            }
            ConsoleAction::Teleport(x, y, z) => {
                self.player.feet_pos = glam::DVec3::new(x, y, z);
                self.player.vel_y = 0.0;
                self.player.grounded = false;
                self.console
                    .push_log(format!("ISINLANDI: {:.1}, {:.1}, {:.1}", x, y, z), false);
            }
            ConsoleAction::ToggleFly => {
                self.player.fly_mode = !self.player.fly_mode;
                self.player.vel_y = 0.0;
                self.console.push_log(
                    if self.player.fly_mode {
                        "UCUS MODU: ACIK"
                    } else {
                        "UCUS MODU: KAPALI"
                    },
                    false,
                );
            }
            ConsoleAction::Heal => {
                self.inventory.vitals.restore_all();
                self.console
                    .push_log("CAN, ACLIK VE ENERJI FULLENDI", false);
                self.inventory.set_toast("CAN + ACLIK + ENERJI FULL");
            }
            ConsoleAction::ClearLog => {
                self.console.log.clear();
            }
            ConsoleAction::Help => {
                self.console.push_log(
                    "/GAMEMODE CREATIVE|SURVIVAL (/GM C|S|0|1)",
                    false,
                );
                self.console
                    .push_log("/GIVE TAS|AHSAP|FENER|ALL [ADET]  |  /FLY", false);
                self.console.push_log(
                    "/TIME SET DAY|NOON|SUNSET|NIGHT  |  /WEATHER CLEAR|RAIN|SNOW",
                    false,
                );
                self.console.push_log("/TP X Y Z  |  /CLEAR", false);
            }
            ConsoleAction::Chat(msg) => {
                self.console.push_log(format!("SEN: {}", msg), false);
            }
            ConsoleAction::Error(err) => {
                self.console.push_log(err, true);
            }
        }
    }
}
