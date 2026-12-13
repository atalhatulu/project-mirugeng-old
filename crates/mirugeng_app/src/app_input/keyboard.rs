//! Klavye kısayolları, hareket tuşları, konsol metin girişi ve hata ayıklama tuşları.

use std::time::Instant;

use glam::Vec3;
use mirugeng_voxel::get_or_build_atlas;
use winit::event::{ElementState, KeyEvent};
use winit::event_loop::ActiveEventLoop;
use winit::keyboard::{KeyCode, PhysicalKey};

use crate::spawn::{find_biome_teleport_target, DISCOVERY_TARGETS};
use crate::start_menu::{LandingHit, NewWorldField, StartScreen};
use crate::{MirugengApp, DOUBLE_TAP_WINDOW_SECS};

impl MirugengApp {
    pub(super) fn handle_keyboard_input(
        &mut self,
        event_loop: &ActiveEventLoop,
        event: KeyEvent,
    ) {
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
                                        KeyCode::Digit2 | KeyCode::KeyR => {
                                            self.activate_start_menu(1, event_loop)
                                        }
                                        KeyCode::Digit3 => self.activate_start_menu(2, event_loop),
                                        KeyCode::Digit4 => self.activate_start_menu(3, event_loop),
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
                            KeyCode::F1 => {
                                self.profiler_open = !self.profiler_open;
                                self.menu_dirty = true;
                            }
                            KeyCode::F2 => self.wireframe = !self.wireframe,
                            KeyCode::F3 => self.show_hud = !self.show_hud,
                            KeyCode::F4 => self.shadows_enabled = !self.shadows_enabled,
                            KeyCode::F5 => {
                                self.cloud_mode = match self.cloud_mode {
                                    1 => 2,
                                    2 => 3,
                                    3 => 0,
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
}
