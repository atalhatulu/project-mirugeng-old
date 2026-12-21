//! Klavye kısayolları, hareket tuşları ve hata ayıklama tuşları.

use std::time::Instant;

use winit::event::{ElementState, KeyEvent};
use winit::event_loop::ActiveEventLoop;
use winit::keyboard::{KeyCode, PhysicalKey};

use crate::{MirugengApp, DOUBLE_TAP_WINDOW_SECS};

impl MirugengApp {
    pub(super) fn handle_keyboard_input(
        &mut self,
        _event_loop: &ActiveEventLoop,
        event: KeyEvent,
    ) {
        if let PhysicalKey::Code(code) = event.physical_key {
            if self.chat.open {
                if event.state == ElementState::Pressed {
                    if code == KeyCode::Escape {
                        if !event.repeat {
                            self.close_chat();
                        }
                        return;
                    }
                    if code == KeyCode::Enter {
                        if !event.repeat {
                            self.submit_chat_input();
                        }
                        return;
                    }
                    if code == KeyCode::Tab {
                        if !event.repeat && self.chat.apply_first_suggestion() {
                            self.menu_dirty = true;
                        }
                        return;
                    }
                    if code == KeyCode::Backspace {
                        if self.chat.input.pop().is_some() {
                            self.menu_dirty = true;
                        }
                        return;
                    }
                    if code == KeyCode::Delete {
                        self.chat.input.clear();
                        self.menu_dirty = true;
                        return;
                    }
                    if code == KeyCode::ArrowUp {
                        self.chat.recall_history(-1);
                        self.menu_dirty = true;
                        return;
                    }
                    if code == KeyCode::ArrowDown {
                        self.chat.recall_history(1);
                        self.menu_dirty = true;
                        return;
                    }
                    if let Some(text) = event.text.as_ref() {
                        let mut changed = false;
                        for ch in text.chars() {
                            if !ch.is_control() && self.chat.input.chars().count() < 180 {
                                self.chat.input.push(ch);
                                changed = true;
                            }
                        }
                        if changed {
                            self.menu_dirty = true;
                        }
                    }
                }
                return;
            }
            match event.state {
                ElementState::Pressed => {
                    if code == KeyCode::Escape {
                        if !event.repeat {
                            if self.tool_mode == crate::build_mode::ToolMode::Build
                                && (self.build.drag_start.is_some()
                                    || self.build.locked_preview.is_some()
                                    || self.build.blueprint_active)
                            {
                                if self.build.blueprint_active {
                                    self.build.blueprint_active = false;
                                    self.build.locked_preview = None;
                                } else {
                                    self.build.drag_start = None;
                                    self.build.drag_start_normal = None;
                                    self.build.drag_extra_y = 0;
                                    self.build.locked_preview = None;
                                }
                                self.menu_dirty = true;
                                self.audio.play(crate::audio::SoundId::UiClick);
                                return;
                            }
                            if self.mode_wheel.open {
                                self.close_mode_wheel(false);
                                return;
                            }
                            if self.inventory.open {
                                if !self.close_inventory() {
                                    return;
                                }
                            } else if self.menu_open {
                                self.menu_open = false;
                            } else {
                                self.menu_open = true;
                                self.hovered_menu_idx = None;
                                self.pressed_keys.clear();
                                self.build.paint_held = false;
                                self.build.last_paint_pos = None;
                                self.set_cursor_lock(false);
                            }
                            self.menu_dirty = true;
                            if !self.menu_open {
                                self.set_cursor_lock(true);
                            }
                        }
                        return;
                    }
                    if !event.repeat {
                        if code == KeyCode::KeyF && !self.menu_open && !self.inventory.open {
                            self.open_mode_wheel();
                            return;
                        }
                        if self.mode_wheel.open {
                            return;
                        }
                        if code == KeyCode::Tab && !self.menu_open {
                            self.toggle_inventory();
                            return;
                        }
                        if self.inventory.open {
                            if code == KeyCode::ShiftLeft || code == KeyCode::ShiftRight {
                                self.pressed_keys.insert(code);
                                return;
                            }
                            let slot_opt = match code {
                                KeyCode::Digit1 => Some(0),
                                KeyCode::Digit2 => Some(1),
                                KeyCode::Digit3 => Some(2),
                                KeyCode::Digit4 => Some(3),
                                KeyCode::Digit5 => Some(4),
                                KeyCode::Digit6 => Some(5),
                                KeyCode::Digit7 => Some(6),
                                KeyCode::Digit8 => Some(7),
                                KeyCode::Digit9 => Some(8),
                                _ => None,
                            };
                            if let Some(s) = slot_opt {
                                self.select_hotbar_slot(s);
                                self.audio.play(crate::audio::SoundId::UiClick);
                            }
                            return;
                        }
                        if self.menu_open {
                            if code == KeyCode::F11 {
                                self.toggle_fullscreen();
                            }
                            return;
                        }
                        let ctrl_held = self.pressed_keys.contains(&KeyCode::ControlLeft)
                            || self.pressed_keys.contains(&KeyCode::ControlRight);
                        let shift_held = self.pressed_keys.contains(&KeyCode::ShiftLeft)
                            || self.pressed_keys.contains(&KeyCode::ShiftRight);
                        match code {
                            KeyCode::Space => {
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
                                    // Ilk dokunus suzulmeyi acar; cift dokunus ayni pencerede
                                    // ucusu (FLY) acabilmeli diye zaman damgasini koruyoruz.
                                    self.last_space_press = Some(now);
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
                            KeyCode::Enter => {
                                self.open_chat();
                            }
                            KeyCode::KeyG => {
                                self.player.toggle_glide();
                                self.menu_dirty = true;
                            }
                            KeyCode::KeyI => {
                                // Ayrı inşa tuşu: Normal ↔ İnşa modu.
                                self.toggle_build_mode();
                            }
                            KeyCode::KeyB => {
                                if self.tool_mode == crate::build_mode::ToolMode::Build {
                                    self.build.shape = self.build.shape.next();
                                    self.menu_dirty = true;
                                    self.audio.play(crate::audio::SoundId::UiClick);
                                }
                            }
                            KeyCode::KeyE => {
                                if self.tool_mode == crate::build_mode::ToolMode::Build {
                                    self.toggle_build_lock_preview();
                                }
                            }
                            KeyCode::KeyX => {
                                if self.tool_mode == crate::build_mode::ToolMode::Build {
                                    self.build.x_wheel_used = false;
                                }
                            }
                            KeyCode::KeyQ => {
                                if self.tool_mode == crate::build_mode::ToolMode::Build {
                                    if self.build.blueprint_active {
                                        if let Some(bp) = self.build.blueprint.as_mut() {
                                            bp.rotate_yaw();
                                            let sz = bp.rotated_size_m();
                                            if let Some((bmin, _)) = self.build.locked_preview {
                                                self.build.locked_preview = Some((bmin, bmin + sz));
                                            }
                                            self.menu_dirty = true;
                                            self.audio.play(crate::audio::SoundId::UiClick);
                                        }
                                    } else {
                                        if shift_held {
                                            self.build.ramp_inverted = !self.build.ramp_inverted;
                                        } else {
                                            self.build.ramp_yaw = (self.build.ramp_yaw + 1) % 4;
                                        }
                                        self.menu_dirty = true;
                                        self.audio.play(crate::audio::SoundId::UiClick);
                                    }
                                } else if self.tool_mode
                                    == crate::build_mode::ToolMode::DestroyPhysics
                                    && !self.debris.has_held_body()
                                {
                                    self.drop_active_hotbar_item();
                                }
                            }
                            KeyCode::KeyC => {
                                if self.tool_mode == crate::build_mode::ToolMode::Build {
                                    if ctrl_held {
                                        self.perform_build_copy_blueprint();
                                    } else {
                                        self.perform_build_eyedropper();
                                    }
                                }
                            }
                            KeyCode::KeyV => {
                                if ctrl_held
                                    && self.tool_mode == crate::build_mode::ToolMode::Build
                                {
                                    self.toggle_build_blueprint();
                                }
                            }
                            KeyCode::KeyZ => {
                                if ctrl_held
                                    && self.tool_mode == crate::build_mode::ToolMode::Build
                                {
                                    if shift_held {
                                        self.perform_build_redo();
                                    } else {
                                        self.perform_build_undo();
                                    }
                                }
                            }
                            KeyCode::KeyY => {
                                if ctrl_held
                                    && self.tool_mode == crate::build_mode::ToolMode::Build
                                {
                                    self.perform_build_redo();
                                }
                            }
                            KeyCode::F8 => {
                                self.weather.cycle_mode();
                                self.menu_dirty = true;
                            }
                            KeyCode::KeyR => self.regenerate_random_island(),
                            KeyCode::KeyP => self.toggle_path_tracing(),
                            KeyCode::KeyT => {
                                self.auto_sun = true;
                                self.time_scale = if self.time_scale < 1.5 {
                                    2.0
                                } else if self.time_scale < 4.5 {
                                    5.0
                                } else if self.time_scale < 9.5 {
                                    10.0
                                } else if self.time_scale < 49.5 {
                                    50.0
                                } else if self.time_scale < 99.5 {
                                    100.0
                                } else {
                                    1.0
                                };
                                self.menu_dirty = true;
                                println!("[Mirugeng] Zaman hizi: {:.0}x (1 gun = 48 dk)", self.time_scale);
                            }
                            KeyCode::Digit1
                            | KeyCode::Digit2
                            | KeyCode::Digit3
                            | KeyCode::Digit4
                            | KeyCode::Digit5
                            | KeyCode::Digit6
                            | KeyCode::Digit7
                            | KeyCode::Digit8
                            | KeyCode::Digit9 => {
                                let slot = match code {
                                    KeyCode::Digit1 => 0,
                                    KeyCode::Digit2 => 1,
                                    KeyCode::Digit3 => 2,
                                    KeyCode::Digit4 => 3,
                                    KeyCode::Digit5 => 4,
                                    KeyCode::Digit6 => 5,
                                    KeyCode::Digit7 => 6,
                                    KeyCode::Digit8 => 7,
                                    _ => 8,
                                };
                                if slot != 0 && self.debris.has_held_body() {
                                    let _ = self.debris.release_held_body();
                                }
                                self.select_hotbar_slot(slot);
                                self.audio.play(crate::audio::SoundId::UiClick);
                            }
                            KeyCode::KeyK => {
                                if self.game_mode == crate::chat::GameMode::Creative
                                    && self.tool_mode == crate::build_mode::ToolMode::DestroyPhysics
                                    && self.debris.has_held_body()
                                {
                                    self.perform_weld_held_body();
                                }
                            }
                            KeyCode::F2 => self.wireframe = !self.wireframe,
                            KeyCode::F3 => self.show_hud = !self.show_hud,
                            KeyCode::F5 => {
                                self.cloud_mode = if self.cloud_mode > 0 { 0 } else { 2 };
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
                            KeyCode::F11 => self.toggle_fullscreen(),
                            KeyCode::Tab => {}
                            KeyCode::ArrowUp => {
                                if self.tool_mode == crate::build_mode::ToolMode::Build
                                    && self.build.locked_preview.is_some()
                                {
                                    self.nudge_locked_preview(1, 0, 0, shift_held);
                                }
                            }
                            KeyCode::ArrowDown => {
                                if self.tool_mode == crate::build_mode::ToolMode::Build
                                    && self.build.locked_preview.is_some()
                                {
                                    self.nudge_locked_preview(-1, 0, 0, shift_held);
                                }
                            }
                            KeyCode::ArrowRight => {
                                if self.tool_mode == crate::build_mode::ToolMode::Build
                                    && self.build.locked_preview.is_some()
                                {
                                    self.nudge_locked_preview(0, 1, 0, shift_held);
                                }
                            }
                            KeyCode::ArrowLeft => {
                                if self.tool_mode == crate::build_mode::ToolMode::Build
                                    && self.build.locked_preview.is_some()
                                {
                                    self.nudge_locked_preview(0, -1, 0, shift_held);
                                }
                            }
                            KeyCode::PageUp => {
                                if self.tool_mode == crate::build_mode::ToolMode::Build
                                    && self.build.locked_preview.is_some()
                                {
                                    self.nudge_locked_preview(0, 0, 1, shift_held);
                                } else {
                                    self.player.adjust_fly_speed(2.0);
                                }
                            }
                            KeyCode::Equal => {
                                self.player.adjust_fly_speed(2.0);
                            }
                            KeyCode::PageDown => {
                                if self.tool_mode == crate::build_mode::ToolMode::Build
                                    && self.build.locked_preview.is_some()
                                {
                                    self.nudge_locked_preview(0, 0, -1, shift_held);
                                } else {
                                    self.player.adjust_fly_speed(-2.0);
                                }
                            }
                            KeyCode::Minus => {
                                self.player.adjust_fly_speed(-2.0);
                            }
                            _ => {}
                        }
                    }
                    self.pressed_keys.insert(code);
                }
                ElementState::Released => {
                    if code == KeyCode::KeyF && self.mode_wheel.open {
                        self.close_mode_wheel(true);
                    }
                    if code == KeyCode::KeyX {
                        if self.tool_mode == crate::build_mode::ToolMode::Build
                            && !self.menu_open
                            && !self.inventory.open
                            && !self.mode_wheel.open
                            && !self.build.x_wheel_used
                        {
                            self.build.axis_mode = self.build.axis_mode.next();
                            self.menu_dirty = true;
                            self.audio.play(crate::audio::SoundId::UiClick);
                        }
                        self.build.x_wheel_used = false;
                    }
                    self.pressed_keys.remove(&code);
                }
            }
        }
    }

    fn toggle_fullscreen(&mut self) {
        self.windowed_mode = !self.windowed_mode;
        self.apply_window_mode();
        self.menu_dirty = true;
    }
}
