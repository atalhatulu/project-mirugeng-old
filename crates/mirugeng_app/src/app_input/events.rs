//! Pencere olay yönlendiricisi (`handle_window_event`) ve ham fare hareketi (`handle_device_event`).

use winit::dpi::PhysicalPosition;
use winit::event::{DeviceEvent, WindowEvent};
use winit::event_loop::ActiveEventLoop;

use crate::ui_menu::menu_hit_test;
use crate::MirugengApp;

impl MirugengApp {
    pub(crate) fn handle_window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        event: WindowEvent,
    ) {
        match event {
            WindowEvent::CloseRequested => {
                event_loop.exit();
            }
            WindowEvent::Focused(false) => {
                self.set_cursor_lock(false);
                self.pressed_keys.clear();
                self.right_mouse_looking = false;
                self.build.paint_held = false;
                self.build.last_paint_pos = None;
            }
            WindowEvent::Resized(_) => {
                if let Some(state) = self.render.as_mut() {
                    state.ctx.resized = true;
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor_pos = (position.x as f32, position.y as f32);
                if self.render_panel.open {
                    if let Some(state) = self.render.as_ref() {
                        let ext = state.ctx.swapchain.extent;
                        let hit = crate::render_panel::panel_hit_test(
                            self.cursor_pos.0,
                            self.cursor_pos.1,
                            ext.width,
                            ext.height,
                        );
                        if hit != self.render_panel.hovered_idx {
                            self.render_panel.hovered_idx = hit;
                            self.menu_dirty = true;
                        }
                    }
                    return;
                }
                if self.hotbar.catalog_open {
                    if let Some(state) = self.render.as_ref() {
                        let ext = state.ctx.swapchain.extent;
                        let cnt = self.hotbar.filtered_indices().len();
                        let hit = crate::catalog::catalog_hit_test(
                            self.cursor_pos.0,
                            self.cursor_pos.1,
                            ext.width,
                            ext.height,
                            cnt,
                        );
                        if hit != self.hotbar.catalog_hover {
                            self.hotbar.catalog_hover = hit;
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
                self.handle_keyboard_input(event_loop, event);
            }
            WindowEvent::MouseInput { state, button, .. } => {
                self.handle_mouse_input(event_loop, state, button);
            }
            WindowEvent::MouseWheel { delta, .. } => {
                if !self.menu_open && !self.hotbar.catalog_open && !self.render_panel.open && self.cursor_locked {
                    let dy = match delta {
                        winit::event::MouseScrollDelta::LineDelta(_, y) => y,
                        winit::event::MouseScrollDelta::PixelDelta(p) => (p.y as f32) * 0.05,
                    };
                    if self.tool_mode == crate::build_mode::ToolMode::Build {
                        if dy.abs() > 0.05 {
                            let step = if dy > 0.0 { 1 } else { -1 };
                            if self.build.drag_start.is_some() {
                                // 2-nokta sürüklerken tekerlek katman yüksekliğini (Y) artırır/azaltır (planet modu!)
                                self.build.drag_extra_y = (self.build.drag_extra_y + step).clamp(-12, 24);
                            } else {
                                let hx = self.pressed_keys.contains(&winit::keyboard::KeyCode::KeyX);
                                let hy = self.pressed_keys.contains(&winit::keyboard::KeyCode::KeyY);
                                let hz = self.pressed_keys.contains(&winit::keyboard::KeyCode::KeyZ);
                                self.build.adjust_size(step, hx, hy, hz);
                            }
                        }
                    } else if self.debris.has_held_body() {
                        if dy.abs() > 0.05 {
                            self.debris.adjust_hold_dist(dy.signum() as f64 * 0.55);
                        }
                    } else if dy > 0.05 && self.carve_size_idx + 1 < crate::CARVE_BOX_SIZES_M.len() {
                        self.carve_size_idx += 1;
                        println!("[Mirugeng] Kirma kutu boyutu: {:.2} m", self.carve_size_m());
                    } else if dy < -0.05 && self.carve_size_idx > 0 {
                        self.carve_size_idx -= 1;
                        println!("[Mirugeng] Kirma kutu boyutu: {:.2} m", self.carve_size_m());
                    }
                }
            }
            WindowEvent::RedrawRequested => self.render_frame(event_loop),
            _ => {}
        }
    }

    pub(crate) fn handle_device_event(&mut self, event: DeviceEvent) {
        if let DeviceEvent::MouseMotion { delta: (dx, dy) } = event {
            if !self.menu_open
                && !self.hotbar.catalog_open
                && !self.render_panel.open
                && (self.cursor_locked || self.right_mouse_looking)
            {
                self.saw_raw_motion = true;
                // E tuşuna basılı tutarken fareyle tutulan bloğu her yöne (sağa/sola, ileri/geri, çapraz) 3B döndür!
                if self.debris.has_held_body()
                    && self.pressed_keys.contains(&winit::keyboard::KeyCode::KeyE)
                {
                    let (_, right, up) = self.player.basis();
                    let sens = 0.0085f32;
                    let q_yaw = glam::Quat::from_axis_angle(up, (dx as f32) * sens);
                    let q_pitch = glam::Quat::from_axis_angle(right, (dy as f32) * sens);
                    self.debris.rotate_held_body(q_yaw * q_pitch);
                } else {
                    self.player.rotate(dx as f32, dy as f32);
                }
            }
        }
    }
}
