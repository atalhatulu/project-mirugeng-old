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
            match event.state {
                ElementState::Pressed => {
                    if code == KeyCode::Escape {
                        if !event.repeat {
                            if self.menu_open {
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
                        if self.menu_open {
                            if code == KeyCode::F11 {
                                self.toggle_fullscreen();
                            }
                            return;
                        }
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
                            KeyCode::F8 => {
                                self.weather.cycle_mode();
                                self.menu_dirty = true;
                            }
                            KeyCode::KeyR => self.regenerate_random_island(),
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
                            KeyCode::Digit1 => {
                                self.tool_mode = crate::build_mode::ToolMode::DestroyPhysics;
                                self.build.drag_start = None;
                                self.build.paint_held = false;
                                self.audio.play(crate::audio::SoundId::UiClick);
                            }
                            KeyCode::Digit2 => {
                                if self.debris.has_held_body() {
                                    let _ = self.debris.release_held_body();
                                }
                                self.tool_mode = crate::build_mode::ToolMode::Build;
                                self.build.drag_start = None;
                                self.audio.play(crate::audio::SoundId::UiClick);
                            }
                            KeyCode::KeyQ => {
                                if self.tool_mode == crate::build_mode::ToolMode::Build {
                                    self.build.cycle_material(-1);
                                    self.audio.play(crate::audio::SoundId::UiClick);
                                }
                            }
                            KeyCode::KeyE => {
                                if self.tool_mode == crate::build_mode::ToolMode::Build {
                                    self.build.cycle_material(1);
                                    self.audio.play(crate::audio::SoundId::UiClick);
                                }
                            }
                            KeyCode::KeyU => {
                                if self.tool_mode == crate::build_mode::ToolMode::Build {
                                    self.perform_build_undo();
                                }
                            }
                            KeyCode::KeyF => {
                                if self.tool_mode == crate::build_mode::ToolMode::DestroyPhysics
                                    && self.debris.has_held_body()
                                {
                                    self.perform_weld_held_body();
                                }
                            }
                            KeyCode::KeyB => {
                                if self.tool_mode == crate::build_mode::ToolMode::Build {
                                    self.build.sphere_mode = !self.build.sphere_mode;
                                    self.build.drag_start = None;
                                    self.audio.play(crate::audio::SoundId::UiClick);
                                } else if !self.debris.has_held_body() {
                                    self.carve_sphere_mode = !self.carve_sphere_mode;
                                    let shape = if self.carve_sphere_mode { "KURE" } else { "KUP" };
                                    println!(
                                        "[Mirugeng] Kirma sekli: {} ({:.4} m)",
                                        shape,
                                        self.carve_size_m()
                                    );
                                }
                            }
                            KeyCode::KeyH => {
                                self.show_weight_heatmap = !self.show_weight_heatmap;
                                println!(
                                    "[Mirugeng] Agirlik/Sertlik Isı Haritasi: {}",
                                    if self.show_weight_heatmap { "ACIK" } else { "KAPALI" }
                                );
                            }
                            KeyCode::KeyX => {
                                if self.tool_mode == crate::build_mode::ToolMode::Build {
                                    if self.build.drag_start.is_some() {
                                        self.build.drag_start = None;
                                    } else {
                                        let base = self.build.size_idx[0];
                                        self.build.size_idx = [base, base, base];
                                    }
                                } else if self.debris.has_held_body() {
                                    self.debris.reset_held_rotation();
                                }
                            }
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
                            KeyCode::F10 => {
                                self.show_chunk_borders = !self.show_chunk_borders;
                            }
                            KeyCode::F11 => self.toggle_fullscreen(),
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

    fn toggle_fullscreen(&mut self) {
        self.windowed_mode = !self.windowed_mode;
        self.apply_window_mode();
        self.menu_dirty = true;
    }
}
