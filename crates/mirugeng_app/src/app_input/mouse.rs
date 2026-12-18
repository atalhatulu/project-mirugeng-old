//! Fare düğmesi etkileşimleri (menü tıklamaları ve imleç kilidi).

use winit::event::{ElementState, MouseButton};
use winit::event_loop::ActiveEventLoop;

use crate::ui_menu::menu_hit_test;
use crate::MirugengApp;

impl MirugengApp {
    pub(super) fn handle_mouse_input(
        &mut self,
        event_loop: &ActiveEventLoop,
        state: ElementState,
        button: MouseButton,
    ) {
        match button {
            MouseButton::Right => {
                if self.render_panel.open {
                    if state == ElementState::Pressed {
                        if let Some(st) = self.render.as_ref() {
                            let ext = st.ctx.swapchain.extent;
                            if let Some(idx) = crate::render_panel::panel_hit_test(
                                self.cursor_pos.0,
                                self.cursor_pos.1,
                                ext.width,
                                ext.height,
                            ) {
                                self.activate_render_panel_item(idx, -1);
                            }
                        }
                    }
                    return;
                }
                if self.hotbar.catalog_open {
                    if state == ElementState::Pressed {
                        if let Some(st) = self.render.as_ref() {
                            let ext = st.ctx.swapchain.extent;
                            let cnt = self.hotbar.filtered_indices().len();
                            if let Some(idx) = crate::catalog::catalog_hit_test(
                                self.cursor_pos.0,
                                self.cursor_pos.1,
                                ext.width,
                                ext.height,
                                cnt,
                            ) {
                                self.handle_catalog_click(idx, false);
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
                } else if state == ElementState::Pressed {
                    match self.tool_mode {
                        crate::build_mode::ToolMode::DestroyPhysics => {
                            self.perform_gravity_grab_or_drop();
                        }
                        crate::build_mode::ToolMode::Build => {
                            self.perform_build_drag_click();
                        }
                    }
                }
            }
            MouseButton::Left => {
                if self.render_panel.open {
                    if state == ElementState::Pressed {
                        if let Some(st) = self.render.as_ref() {
                            let ext = st.ctx.swapchain.extent;
                            if let Some(idx) = crate::render_panel::panel_hit_test(
                                self.cursor_pos.0,
                                self.cursor_pos.1,
                                ext.width,
                                ext.height,
                            ) {
                                self.activate_render_panel_item(idx, 1);
                            }
                        }
                    }
                    return;
                }
                if self.hotbar.catalog_open {
                    if state == ElementState::Pressed {
                        if let Some(st) = self.render.as_ref() {
                            let ext = st.ctx.swapchain.extent;
                            let cnt = self.hotbar.filtered_indices().len();
                            if let Some(idx) = crate::catalog::catalog_hit_test(
                                self.cursor_pos.0,
                                self.cursor_pos.1,
                                ext.width,
                                ext.height,
                                cnt,
                            ) {
                                self.handle_catalog_click(idx, true);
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
                                self.activate_menu_item(idx, 1, event_loop);
                            }
                        }
                    }
                    return;
                }
                if state == ElementState::Pressed {
                    if !self.cursor_locked {
                        self.set_cursor_lock(true);
                    } else {
                        match self.tool_mode {
                            crate::build_mode::ToolMode::DestroyPhysics => {
                                if self.debris.has_held_body() {
                                    self.perform_gravity_throw();
                                } else {
                                    self.perform_box_break();
                                }
                            }
                            crate::build_mode::ToolMode::Build => {
                                self.build.paint_held = true;
                                self.build.last_paint_pos = None;
                                self.perform_build_place(false);
                            }
                        }
                    }
                } else if state == ElementState::Released {
                    self.build.paint_held = false;
                    self.build.last_paint_pos = None;
                }
            }
            _ => {}
        }
    }
}
