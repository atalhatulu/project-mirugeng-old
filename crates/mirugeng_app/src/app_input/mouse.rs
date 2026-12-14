//! Fare düğmesi etkileşimleri (menü/envanter tıklamaları, kazma, yerleştirme).

use winit::event::{ElementState, MouseButton};
use winit::event_loop::ActiveEventLoop;

use crate::start_menu::{landing_hit_test, start_menu_hit_test, StartScreen};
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
                                    | crate::inventory::InventoryHit::RecipePrevPage
                                    | crate::inventory::InventoryHit::RecipeNextPage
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
                        if let Some((d_idx, d_dist, _)) = self.effects.raycast_drop(eye, fwd, 4.8) {
                            // Duvar arkasından grab engeli: görüş hattında katı blok var mı?
                            let fwd_d = fwd.normalize_or_zero().as_dvec3();
                            let steps = ((d_dist / 0.25).ceil() as usize).clamp(1, 20);
                            let mut occluded = false;
                            for s in 1..steps {
                                let p = eye + fwd_d * (s as f64 * (d_dist as f64 / steps as f64));
                                if self.world.is_solid_at_f64(p)
                                    || self.inventory.is_solid_at(p.as_vec3())
                                {
                                    occluded = true;
                                    break;
                                }
                            }
                            if !occluded {
                                if let Some(kind) = self.effects.grab_drop(d_idx) {
                                    self.inventory.set_toast(format!(
                                        "TASIYOR: {} (SOL:FIRLAT SAG:BIRAK)",
                                        kind.short_label()
                                    ));
                                    self.menu_dirty = true;
                                    return;
                                }
                            }
                        }
                        // 1b. Yere konmuş Çalışma Masası, Taş Fırın veya Kamp Ateşi sağ tık etkileşimi!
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
                                            "FIRIN: DEMIR KULCE ERITILDI!",
                                        )),
                                        crate::inventory::ItemKind::RawMeat => Some((
                                            crate::inventory::ItemKind::CookedMeat,
                                            "FIRIN: PISMIS ET HAZIR!",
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
                                    } else {
                                        self.audio.play(crate::audio::SoundId::UiClick);
                                        self.inventory.set_toast(format!(
                                            "FIRIN: {} ERITILEMEZ (DEMIR CEVHERI / CIG ET TUT)",
                                            held.short_label()
                                        ));
                                        self.menu_dirty = true;
                                        return;
                                    }
                                }
                                self.audio.play(crate::audio::SoundId::UiClick);
                                self.inventory.set_toast(
                                    "FIRIN: DEMIR CEVHERI VEYA CIG ET TUTUP SAG TIKLA!",
                                );
                                self.menu_dirty = true;
                                return;
                            }
                            if obj_kind == crate::inventory::ItemKind::Campfire {
                                let fire_pos = self.inventory.objects[o_idx].pos
                                    + glam::DVec3::new(0.0, 0.55, 0.0);
                                match self.inventory.active_item() {
                                    Some(crate::inventory::ItemKind::RawMeat) => {
                                        if self.inventory.consume_item(
                                            crate::inventory::ItemKind::RawMeat,
                                            1,
                                        ) {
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
                                                .set_toast("KAMP ATESI: PISMIS ET HAZIR!");
                                            self.menu_dirty = true;
                                            return;
                                        }
                                    }
                                    Some(crate::inventory::ItemKind::IronOre) => {
                                        self.audio.play(crate::audio::SoundId::UiClick);
                                        self.inventory.set_toast(
                                            "KAMP ATESI YETERSIZ! DEMIR ICIN TAS FIRIN GEREKLI",
                                        );
                                        self.menu_dirty = true;
                                        return;
                                    }
                                    Some(held) => {
                                        self.audio.play(crate::audio::SoundId::UiClick);
                                        self.inventory.set_toast(format!(
                                            "KAMP ATESI: {} PISIRILEMEZ (CIG ET TUT)",
                                            held.short_label()
                                        ));
                                        self.menu_dirty = true;
                                        return;
                                    }
                                    None => {
                                        self.audio.play(crate::audio::SoundId::UiClick);
                                        self.inventory.set_toast(
                                            "KAMP ATESI: CIG ET TUTUP SAG TIKLA!",
                                        );
                                        self.menu_dirty = true;
                                        return;
                                    }
                                }
                            }
                        }
                        if let Some(item) = self.inventory.active_item() {
                            // 2. Yiyecek yeme (Çiğ Et / Pişmiş Et -> Açlık + Can yenile!)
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
                                match h {
                                    crate::inventory::InventoryHit::TrayCraft(row_idx) => {
                                        if self.inventory.click_recipe_row(row_idx) {
                                            self.audio.play(crate::audio::SoundId::CraftSuccess);
                                        } else {
                                            self.audio.play(crate::audio::SoundId::UiClick);
                                        }
                                    }
                                    _ => {
                                        self.inventory.begin_ui_drag(h);
                                        self.audio.play(crate::audio::SoundId::UiClick);
                                    }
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
                            self.audio.play(crate::audio::SoundId::HitSoft);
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
        }
    }
}
