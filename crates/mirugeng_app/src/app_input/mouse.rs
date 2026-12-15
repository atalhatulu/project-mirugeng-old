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
                }
            }
            MouseButton::Left => {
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
                        self.perform_box_break();
                    }
                }
            }
            _ => {}
        }
    }
}
