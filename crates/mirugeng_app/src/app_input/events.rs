//! Pencere olay yönlendiricisi (`handle_window_event`) ve ham fare hareketi (`handle_device_event`).

use winit::dpi::PhysicalPosition;
use winit::event::{DeviceEvent, WindowEvent};
use winit::event_loop::ActiveEventLoop;

use crate::start_menu::{landing_hit_test, start_menu_hit_test, StartScreen};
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
                self.handle_keyboard_input(event_loop, event);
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
                        if self.inventory.open && self.inventory.survival_mode {
                            if dy > 0 {
                                self.inventory.prev_recipe_page();
                            } else {
                                self.inventory.next_recipe_page();
                            }
                        } else if self.inventory.drag_place_start.is_some() {
                            self.inventory.drag_extra_y =
                                (self.inventory.drag_extra_y + dy).clamp(-12, 12);
                        } else {
                            self.inventory.scroll_slot(dy);
                        }
                        self.menu_dirty = true;
                    }
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                self.handle_mouse_input(event_loop, state, button);
            }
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
}
