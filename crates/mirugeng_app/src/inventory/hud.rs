//! Hotbar, hayatta kalma barları, `E` envanter arayüzü ve tıklama testi (`inventory_hit_test`).

use mirugeng_render::hud::{HUD_BTN_HOVER, HUD_SHADOW};
use mirugeng_render::{
    DebugHudCanvas, HUD_BG, HUD_BORDER, HUD_CYAN, HUD_GOLD, HUD_GREEN, HUD_HEADER, HUD_HEIGHT,
    HUD_MUTED, HUD_RED, HUD_WHITE, HUD_WIDTH,
};

use super::icons::draw_item_icon;
use super::items::{ItemKind, ALL_ITEMS};
use super::recipes::CRAFTING_RECIPES;
use super::state::{DragSource, InventoryState};

fn draw_vital_bar(
    canvas: &mut DebugHudCanvas,
    x: usize,
    y: usize,
    w: usize,
    h: usize,
    pct: f32,
    fill_col: u8,
    label: &str,
) {
    canvas.fill_rect(x, y, w, h, HUD_BG);
    let inner_w = w.saturating_sub(2);
    let fill_w = ((inner_w as f32) * (pct / 100.0).clamp(0.0, 1.0)).round() as usize;
    if fill_w > 0 {
        canvas.fill_rect(x + 1, y + 1, fill_w, h.saturating_sub(2), fill_col);
    }
    canvas.draw_rect_border(x, y, w, h, 1, HUD_BORDER);
    canvas.draw_text_at(x + 4, y + 2, label, HUD_WHITE, 1);
}

/// Ekranın altında 9-slotlu hotbar'ı ve hayatta kalma barlarını çizer (`sky_hud.frag` satır `380..480`).
pub fn draw_hotbar_strip(canvas: &mut DebugHudCanvas, inv: &InventoryState) {
    let slot_w = 50usize;
    let gap = 4usize;
    let total_w = 9 * slot_w + 8 * gap; // 482 px
    let x0 = (HUD_WIDTH - total_w) / 2;
    let y0 = HUD_HEIGHT - 50; // 430..472 (slotlar)

    if inv.break_progress > 0.01 {
        let pct = (inv.break_progress.clamp(0.0, 1.0) * 100.0).round() as u32;
        let bw = 240usize;
        let bx = (HUD_WIDTH - bw) / 2;
        let by = 381usize;
        let bh = 15usize;
        canvas.fill_rect(bx, by, bw, bh, HUD_BG);
        let inner_w = bw.saturating_sub(4);
        let fill_w = ((inner_w as f32) * inv.break_progress.clamp(0.0, 1.0)).round() as usize;
        if fill_w > 0 {
            let fill_col = if inv.break_progress >= 0.75 {
                HUD_GREEN
            } else if inv.break_progress >= 0.35 {
                HUD_GOLD
            } else {
                HUD_CYAN
            };
            canvas.fill_rect(bx + 2, by + 2, fill_w, bh.saturating_sub(4), fill_col);
        }
        canvas.draw_rect_border(bx, by, bw, bh, 1, HUD_GOLD);
        let label = if let Some(target) = inv.break_target_label.as_deref() {
            format!("{} {}%", target, pct)
        } else {
            format!("KIRILIYOR {}%", pct)
        };
        canvas.draw_text_at(bx + 6, by + 4, &label, HUD_WHITE, 1);
    } else if let Some(toast) = inv.active_toast() {
        let tw = (toast.len() * 6 + 16).clamp(120, 380);
        let tx = (HUD_WIDTH - tw) / 2;
        canvas.fill_rect(tx, 381, tw, 15, HUD_BG);
        canvas.draw_rect_border(tx, 381, tw, 15, 1, HUD_CYAN);
        canvas.draw_text_at(tx + 8, 385, toast, HUD_CYAN, 1);
    }

    // Hayatta kalma modunda: CAN, ACLIK ve ENERJI (su altinda NEFES) barları
    if inv.survival_mode {
        let bar_y = 398usize;
        let bar_h = 11usize;
        let bar_w = 156usize;
        let temp_tag = if inv.vitals.temperature < 15.0 {
            " [DON!]"
        } else if inv.vitals.temperature < 26.0 {
            " [SOGUK]"
        } else if inv.vitals.temperature > 86.0 {
            " [YAN!]"
        } else if inv.vitals.temperature > 76.0 {
            " [SICAK]"
        } else {
            ""
        };
        let hp_lbl = format!("CAN {}{}", inv.vitals.health.ceil() as i32, temp_tag);
        let hu_lbl = format!("ACLIK {}", inv.vitals.hunger.ceil() as i32);
        draw_vital_bar(canvas, x0 - 4, bar_y, bar_w, bar_h, inv.vitals.health, HUD_RED, &hp_lbl);
        if inv.vitals.damage_flash > 0.05 {
            canvas.draw_rect_border(x0 - 5, bar_y.saturating_sub(1), bar_w + 2, bar_h + 2, 1, HUD_RED);
        }
        draw_vital_bar(
            canvas,
            x0 - 4 + bar_w + 11,
            bar_y,
            bar_w,
            bar_h,
            inv.vitals.hunger,
            HUD_GOLD,
            &hu_lbl,
        );
        if inv.vitals.underwater || inv.vitals.oxygen < 99.0 {
            let o2_lbl = format!("NEFES {}", inv.vitals.oxygen.ceil() as i32);
            draw_vital_bar(
                canvas,
                x0 - 4 + (bar_w + 11) * 2,
                bar_y,
                bar_w,
                bar_h,
                inv.vitals.oxygen,
                HUD_CYAN,
                &o2_lbl,
            );
        } else {
            let en_lbl = format!("ENERJI {}", inv.vitals.energy.ceil() as i32);
            draw_vital_bar(
                canvas,
                x0 - 4 + (bar_w + 11) * 2,
                bar_y,
                bar_w,
                bar_h,
                inv.vitals.energy,
                HUD_GREEN,
                &en_lbl,
            );
        }
    }

    let mode_tag = if inv.survival_mode { "HK" } else { "YR" };
    let title = if let Some((w, h, d)) = inv.drag_dims {
        format!(
            "INSA {}X{}X{} [{}] X:{} (TEKER:+Y)",
            w,
            h,
            d,
            inv.build_scale_label(),
            inv.build_axis.label()
        )
    } else if let Some(item) = inv.active_item() {
        let scale = inv.build_scale();
        let cost = item.piece_cost_for_scale(scale);
        let kg = item.unit_weight_kg();
        if item.species_idx() == mirugeng_render::flora::SPECIES_OBJ_CUBE {
            format!(
                "[{}] {} [{}:{}P {:.1}KG] X:{}",
                mode_tag,
                item.label(),
                inv.build_scale_label(),
                cost,
                kg * cost as f32,
                inv.build_axis.label()
            )
        } else {
            format!(
                "[{}] {} [{:.1}KG] X:{} (ENTER:KOMUT)",
                mode_tag,
                item.label(),
                kg,
                inv.build_axis.label()
            )
        }
    } else {
        format!(
            "[{}] BOS SLOT (SOL TIK: TOPLA | E: ENVANTER | ENTER: KOMUT)",
            mode_tag
        )
    };
    let dragging_to_hotbar = inv.dragging.is_some();
    canvas.fill_rect(x0 - 4, y0 - 18, total_w + 8, 14, HUD_BG);
    canvas.draw_text_at(x0, y0 - 14, &title, HUD_GOLD, 1);
    canvas.fill_rect(x0 - 4, y0 - 4, total_w + 8, 48, HUD_BG);
    canvas.draw_rect_border(
        x0 - 4,
        y0 - 4,
        total_w + 8,
        48,
        1,
        if dragging_to_hotbar { HUD_CYAN } else { HUD_BORDER },
    );

    for i in 0..9 {
        let sx = x0 + i * (slot_w + gap);
        let active = i == inv.active_slot;
        let being_dragged = matches!(inv.dragging, Some((DragSource::Hotbar(s), _, _)) if s == i);
        let bg = if active { HUD_BTN_HOVER } else { HUD_HEADER };
        let border = if being_dragged {
            HUD_CYAN
        } else if active {
            HUD_GOLD
        } else {
            HUD_BORDER
        };
        canvas.fill_rect(sx, y0, slot_w, 40, bg);
        canvas.draw_rect_border(
            sx,
            y0,
            slot_w,
            40,
            if active || being_dragged { 2 } else { 1 },
            border,
        );

        let num = format!("{}", i + 1);
        canvas.draw_text_at(sx + 3, y0 + 2, &num, if active { HUD_GOLD } else { HUD_MUTED }, 1);

        if let Some(item) = inv.hotbar[i] {
            let count = inv.count_of(item);
            if !inv.survival_mode || count > 0 {
                draw_item_icon(canvas, sx + slot_w - 17, y0 + 2, item);
                canvas.draw_text_at(sx + 3, y0 + 18, item.short_label(), HUD_WHITE, 1);
                let qty = if inv.survival_mode {
                    format!("X{}", count)
                } else {
                    "INF".to_string()
                };
                canvas.draw_text_at(
                    sx + 3,
                    y0 + 29,
                    &qty,
                    if inv.survival_mode { HUD_CYAN } else { HUD_GOLD },
                    1,
                );
            }
        }
    }
}

const CREATIVE_COLS: usize = 6;
const CREATIVE_CARD_W: usize = 75;
const CREATIVE_CARD_H: usize = 38;
const CREATIVE_GAP_X: usize = 5;
const CREATIVE_GAP_Y: usize = 3;
const CREATIVE_START_X: usize = 18;
const CREATIVE_START_Y: usize = 78;

const BAG_BOX_X: usize = 12;
const BAG_BOX_Y: usize = 60;
const BAG_BOX_W: usize = 488;
const BAG_BOX_H: usize = 150;

const BAG_COLS: usize = 6;
const BAG_SLOTS: usize = 30;
const BAG_CARD_W: usize = 75;
const BAG_CARD_H: usize = 23;
const BAG_GAP_X: usize = 5;
const BAG_GAP_Y: usize = 3;
const BAG_START_X: usize = 18;
const BAG_START_Y: usize = 78;

const TRAY_BOX_X: usize = 12;
const TRAY_BOX_Y: usize = 212;
const TRAY_BOX_W: usize = 214;
const TRAY_BOX_H: usize = 182;

const TRAY_COLS: usize = 2;
const TRAY_CARD_W: usize = 98;
const TRAY_CARD_H: usize = 54;
const TRAY_GAP_X: usize = 6;
const TRAY_GAP_Y: usize = 8;
const TRAY_START_X: usize = 18;
const TRAY_START_Y: usize = 232;

const RECIPE_BOX_X: usize = 230;
const RECIPE_BOX_Y: usize = 212;
const RECIPE_BOX_W: usize = 270;
const RECIPE_BOX_H: usize = 182;

const TRAY_RECIPE_X: usize = 236;
const TRAY_RECIPE_Y: usize = 232;
const TRAY_RECIPE_W: usize = 258;
const TRAY_RECIPE_H: usize = 24;
const TRAY_RECIPE_GAP_Y: usize = 2;
pub const MAX_TRAY_RECIPE_ROWS: usize = 6;

const RECIPE_PREV_X: usize = 426;
const RECIPE_NEXT_X: usize = 478;
const RECIPE_NAV_Y: usize = 213;
const RECIPE_NAV_W: usize = 18;
const RECIPE_NAV_H: usize = 13;

fn draw_section_box(
    canvas: &mut DebugHudCanvas,
    x: usize,
    y: usize,
    w: usize,
    h: usize,
    title: &str,
    title_col: u8,
    border_col: u8,
) {
    canvas.fill_rect(x, y, w, h, HUD_BG);
    canvas.fill_rect(x + 1, y + 1, w.saturating_sub(2), 14, HUD_HEADER);
    // İnce iç gölge çerçevesi (derinlik hissi)
    canvas.fill_rect(x + 1, y + h.saturating_sub(2), w.saturating_sub(2), 1, HUD_SHADOW);
    canvas.fill_rect(x + w.saturating_sub(2), y + 16, 1, h.saturating_sub(17), HUD_SHADOW);
    canvas.draw_rect_border(x, y, w, h, 1, border_col);
    canvas.fill_rect(x + 1, y + 15, w.saturating_sub(2), 1, border_col);
    // Sol başlık vurgu çubuğu (pill)
    canvas.fill_rect(x + 3, y + 3, 3, 10, title_col);
    canvas.draw_text_at(x + 9, y + 4, title, title_col, 1);
}

fn draw_drag_ghost(canvas: &mut DebugHudCanvas, inv: &InventoryState) {
    let Some((_, item, qty)) = inv.dragging else {
        return;
    };
    let Some((cx, cy)) = inv.drag_cursor_hud else {
        return;
    };
    let w = 68usize;
    let h = 24usize;
    let fx = cx.saturating_sub(w / 2).min(HUD_WIDTH.saturating_sub(w + 2));
    let fy = cy.saturating_sub(h / 2).min(HUD_HEIGHT.saturating_sub(h + 2));
    canvas.fill_rect(fx + 2, fy + 2, w, h, HUD_SHADOW);
    canvas.fill_rect(fx, fy, w, h, HUD_BTN_HOVER);
    canvas.draw_rect_border(fx, fy, w, h, 1, HUD_GOLD);
    draw_item_icon(canvas, fx + 3, fy + 5, item);
    canvas.draw_text_at(fx + 20, fy + 4, item.short_label(), HUD_WHITE, 1);
    let badge = if inv.survival_mode {
        format!("X{}", qty)
    } else {
        "INF".to_string()
    };
    canvas.draw_text_at(
        fx + 20,
        fy + 14,
        &badge,
        if inv.survival_mode { HUD_CYAN } else { HUD_GOLD },
        1,
    );
}

/// `E` tuşu ile açılan Envanter ve Birleştirme Tezgahı (Crafting) menüsünü çizer.
pub fn draw_inventory_overlay(canvas: &mut DebugHudCanvas, inv: &InventoryState) {
    canvas.clear();
    let header = if inv.survival_mode {
        "ENVANTER & BIRLESTIRME TEZGAHI (E)"
    } else {
        "ENVANTER (E) - YARATICI MOD (SINIRSIZ)"
    };
    let subtitle = if inv.survival_mode {
        "SURUKLE-BIRAK | SOL: TEZGAH/URET | SAG: HOTBAR | H: MOD"
    } else {
        "SURUKLE VEYA TIKLA: HOTBARA ATA | H: MOD | E: KAPAT"
    };
    canvas.draw_panel_frame(header, Some(subtitle));

    if !inv.survival_mode {
        draw_section_box(
            canvas,
            12,
            60,
            488,
            228,
            "YARATICI KATALOG (SURUKLE -> HOTBAR)",
            HUD_GOLD,
            HUD_BORDER,
        );
        // Yaratıcı Mod: Tüm 26 eşya 6x5 ızgarada (SINIRSIZ)
        for (idx, &item) in ALL_ITEMS.iter().enumerate() {
            let col = idx % CREATIVE_COLS;
            let row = idx / CREATIVE_COLS;
            let x = CREATIVE_START_X + col * (CREATIVE_CARD_W + CREATIVE_GAP_X);
            let y = CREATIVE_START_Y + row * (CREATIVE_CARD_H + CREATIVE_GAP_Y);
            let hovered = inv.hovered_item == Some(idx);
            let selected = inv.active_item() == Some(item);
            let bg = if hovered { HUD_BTN_HOVER } else { HUD_HEADER };
            let border = if selected {
                HUD_GOLD
            } else if hovered {
                HUD_CYAN
            } else {
                HUD_BORDER
            };
            canvas.fill_rect(x, y, CREATIVE_CARD_W, CREATIVE_CARD_H, bg);
            canvas.draw_rect_border(
                x,
                y,
                CREATIVE_CARD_W,
                CREATIVE_CARD_H,
                if selected || hovered { 2 } else { 1 },
                border,
            );
            draw_item_icon(canvas, x + 3, y + 4, item);
            canvas.draw_text_at(x + 20, y + 6, item.short_label(), HUD_WHITE, 1);
            canvas.draw_text_at(x + 5, y + 25, "SINIRSIZ", HUD_GOLD, 1);
        }

        canvas.fill_rect(12, 296, 488, 42, HUD_BG);
        canvas.draw_rect_border(12, 296, 488, 42, 1, HUD_BORDER);
        canvas.draw_text_at(
            22,
            305,
            "YARATICI MOD: ESYAYI HOTBAR SLOTUNA SURUKLE VEYA TIKLA",
            HUD_CYAN,
            1,
        );
        canvas.draw_text_at(
            22,
            321,
            "HAYATTA KALMA VE BIRLESTIRME TEZGAHI ICIN 'H' TUSUNA BAS",
            HUD_MUTED,
            1,
        );
        draw_hotbar_strip(canvas, inv);
        draw_drag_ghost(canvas, inv);
        return;
    }

    let dragging_to_tray = matches!(
        inv.dragging,
        Some((DragSource::Bag(_) | DragSource::Hotbar(_), _, _))
    );
    let dragging_to_bag = matches!(inv.dragging, Some((DragSource::Tray(_), _, _)));

    // 1. Üst Bölüm: CANTA (30 slot, 6x5) - yalnızca sahip olunan (count > 0) eşyalar
    let owned = inv.owned_bag_items();
    let bag_title = format!(
        "CANTA ({:.1} KG) | SURUKLE -> TEZGAH/HOTBAR | TIKLA: TEZGAH",
        inv.total_weight_kg()
    );
    draw_section_box(
        canvas,
        BAG_BOX_X,
        BAG_BOX_Y,
        BAG_BOX_W,
        BAG_BOX_H,
        &bag_title,
        HUD_GOLD,
        if dragging_to_bag { HUD_GOLD } else { HUD_BORDER },
    );

    for slot in 0..BAG_SLOTS {
        let col = slot % BAG_COLS;
        let row = slot / BAG_COLS;
        let x = BAG_START_X + col * (BAG_CARD_W + BAG_GAP_X);
        let y = BAG_START_Y + row * (BAG_CARD_H + BAG_GAP_Y);
        let hovered = inv.hovered_item == Some(slot);
        let being_dragged = matches!(inv.dragging, Some((DragSource::Bag(s), _, _)) if s == slot);

        if let Some(&(item, count)) = owned.get(slot) {
            let selected = inv.active_item() == Some(item);
            let bg = if hovered { HUD_BTN_HOVER } else { HUD_HEADER };
            let border = if being_dragged {
                HUD_CYAN
            } else if selected {
                HUD_GOLD
            } else if hovered {
                HUD_CYAN
            } else {
                HUD_BORDER
            };
            canvas.fill_rect(x, y, BAG_CARD_W, BAG_CARD_H, bg);
            canvas.draw_rect_border(
                x,
                y,
                BAG_CARD_W,
                BAG_CARD_H,
                if selected || hovered || being_dragged { 2 } else { 1 },
                border,
            );
            draw_item_icon(canvas, x + 3, y + 4, item);
            canvas.draw_text_at(x + 20, y + 3, item.short_label(), HUD_WHITE, 1);
            let qty = format!("X{}", count);
            canvas.draw_text_at(x + 20, y + 13, &qty, HUD_CYAN, 1);
        } else {
            canvas.fill_rect(x, y, BAG_CARD_W, BAG_CARD_H, HUD_BG);
            canvas.draw_rect_border(x, y, BAG_CARD_W, BAG_CARD_H, 1, HUD_BORDER);
        }
    }

    // 2. Orta Bölüm Sol: BIRLESTIRME TEZGAHI (4 tezgah slotu)
    draw_section_box(
        canvas,
        TRAY_BOX_X,
        TRAY_BOX_Y,
        TRAY_BOX_W,
        TRAY_BOX_H,
        "BIRLESTIRME TEZGAHI",
        HUD_GOLD,
        if dragging_to_tray { HUD_GOLD } else { HUD_BORDER },
    );

    for slot in 0..inv.craft_tray.len() {
        let col = slot % TRAY_COLS;
        let row = slot / TRAY_COLS;
        let x = TRAY_START_X + col * (TRAY_CARD_W + TRAY_GAP_X);
        let y = TRAY_START_Y + row * (TRAY_CARD_H + TRAY_GAP_Y);
        let hovered = inv.hovered_tray == Some(slot);
        let being_dragged = matches!(inv.dragging, Some((DragSource::Tray(s), _, _)) if s == slot);

        if let Some((item, qty)) = inv.craft_tray[slot] {
            let bg = if hovered { HUD_BTN_HOVER } else { HUD_HEADER };
            let border = if hovered || being_dragged {
                HUD_GOLD
            } else {
                HUD_CYAN
            };
            canvas.fill_rect(x, y, TRAY_CARD_W, TRAY_CARD_H, bg);
            canvas.draw_rect_border(x, y, TRAY_CARD_W, TRAY_CARD_H, 2, border);
            draw_item_icon(canvas, x + 5, y + 8, item);
            canvas.draw_text_at(x + 22, y + 10, item.short_label(), HUD_WHITE, 1);
            let qty_txt = format!("X{}", qty);
            canvas.draw_text_at(x + 22, y + 32, &qty_txt, HUD_GOLD, 1);
        } else {
            canvas.fill_rect(x, y, TRAY_CARD_W, TRAY_CARD_H, HUD_BG);
            canvas.draw_rect_border(
                x,
                y,
                TRAY_CARD_W,
                TRAY_CARD_H,
                1,
                if dragging_to_tray && hovered {
                    HUD_GOLD
                } else {
                    HUD_BORDER
                },
            );
            let slot_lbl = format!("SLOT {}", slot + 1);
            canvas.draw_text_at(x + 26, y + 23, &slot_lbl, HUD_MUTED, 1);
        }
    }
    canvas.draw_text_at(18, 376, "SURUKLE/TIKLA: CANTAYA IADE", HUD_MUTED, 1);

    // 3. Orta Bölüm Sağ: TARIF KITABI (Sayfalı, tüm 16 tarif görünür)
    let total_pages = InventoryState::recipe_page_count();
    let cur_page = inv.recipe_page.min(total_pages.saturating_sub(1));
    let recipe_title = if inv.using_workbench {
        "TARIF KITABI [MASA]"
    } else {
        "TARIF KITABI"
    };
    draw_section_box(
        canvas,
        RECIPE_BOX_X,
        RECIPE_BOX_Y,
        RECIPE_BOX_W,
        RECIPE_BOX_H,
        recipe_title,
        if inv.using_workbench { HUD_GREEN } else { HUD_CYAN },
        HUD_BORDER,
    );

    // Sayfa geçiş butonları (< 1/3 >)
    let can_prev = cur_page > 0;
    let can_next = cur_page + 1 < total_pages;
    canvas.fill_rect(
        RECIPE_PREV_X,
        RECIPE_NAV_Y,
        RECIPE_NAV_W,
        RECIPE_NAV_H,
        if can_prev { HUD_BTN_HOVER } else { HUD_BG },
    );
    canvas.draw_rect_border(
        RECIPE_PREV_X,
        RECIPE_NAV_Y,
        RECIPE_NAV_W,
        RECIPE_NAV_H,
        1,
        if can_prev { HUD_CYAN } else { HUD_BORDER },
    );
    canvas.draw_text_at(
        RECIPE_PREV_X + 6,
        RECIPE_NAV_Y + 3,
        "<",
        if can_prev { HUD_WHITE } else { HUD_MUTED },
        1,
    );

    let page_lbl = format!("{}/{}", cur_page + 1, total_pages);
    canvas.draw_text_at(RECIPE_PREV_X + RECIPE_NAV_W + 7, RECIPE_NAV_Y + 3, &page_lbl, HUD_GOLD, 1);

    canvas.fill_rect(
        RECIPE_NEXT_X,
        RECIPE_NAV_Y,
        RECIPE_NAV_W,
        RECIPE_NAV_H,
        if can_next { HUD_BTN_HOVER } else { HUD_BG },
    );
    canvas.draw_rect_border(
        RECIPE_NEXT_X,
        RECIPE_NAV_Y,
        RECIPE_NAV_W,
        RECIPE_NAV_H,
        1,
        if can_next { HUD_CYAN } else { HUD_BORDER },
    );
    canvas.draw_text_at(
        RECIPE_NEXT_X + 6,
        RECIPE_NAV_Y + 3,
        ">",
        if can_next { HUD_WHITE } else { HUD_MUTED },
        1,
    );

    let matching = inv.matching_tray_recipes();
    let visible = inv.visible_recipe_range();
    for (row_idx, recipe_idx) in visible.enumerate() {
        let recipe = CRAFTING_RECIPES[recipe_idx];
        let x = TRAY_RECIPE_X;
        let y = TRAY_RECIPE_Y + row_idx * (TRAY_RECIPE_H + TRAY_RECIPE_GAP_Y);
        let hovered = inv.hovered_recipe == Some(row_idx);
        let needs_wb = inv.survival_mode && recipe.requires_workbench && !inv.using_workbench;
        let craftable = inv.can_craft(recipe_idx) || matching.contains(&recipe_idx);

        let (bg, border, title_col, summary_col) = if craftable {
            (
                if hovered { HUD_BTN_HOVER } else { HUD_HEADER },
                if hovered { HUD_GOLD } else { HUD_GREEN },
                HUD_WHITE,
                HUD_GOLD,
            )
        } else {
            (
                if hovered { HUD_HEADER } else { HUD_BG },
                if hovered { HUD_MUTED } else { HUD_BORDER },
                HUD_MUTED,
                HUD_MUTED,
            )
        };

        canvas.fill_rect(x, y, TRAY_RECIPE_W, TRAY_RECIPE_H, bg);
        if craftable {
            canvas.fill_rect(x + 1, y + 1, 2, TRAY_RECIPE_H.saturating_sub(2), HUD_GREEN);
        }
        canvas.draw_rect_border(
            x,
            y,
            TRAY_RECIPE_W,
            TRAY_RECIPE_H,
            if hovered { 2 } else { 1 },
            border,
        );
        draw_item_icon(canvas, x + 5, y + 5, recipe.output);
        let title = format!("{} X{}", recipe.output.label(), recipe.output_qty);
        canvas.draw_text_at(x + 22, y + 4, &title, title_col, 1);
        canvas.draw_text_at(x + 22, y + 15, recipe.summary, summary_col, 1);

        if needs_wb {
            canvas.draw_text_at(x + TRAY_RECIPE_W - 40, y + 4, "[MASA]", HUD_GOLD, 1);
        } else if craftable {
            canvas.draw_text_at(x + TRAY_RECIPE_W - 40, y + 4, "[URET]", HUD_GREEN, 1);
        }
    }

    draw_hotbar_strip(canvas, inv);
    draw_drag_ghost(canvas, inv);
}

/// `E` menüsünde tıklanan veya üzerine bırakılan öğe, bölge, tezgah slotu, dinamik üretim satırı veya alt hotbar slotunu döndürür.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InventoryHit {
    BagSlot(usize),
    BagArea,
    TraySlot(usize),
    TrayArea,
    TrayCraft(usize),
    RecipePrevPage,
    RecipeNextPage,
    CatalogItem(ItemKind),
    HotbarSlot(usize),
}

pub fn inventory_hit_test(
    px: f32,
    py: f32,
    ext_w: u32,
    ext_h: u32,
    survival_mode: bool,
) -> Option<InventoryHit> {
    let ox = (ext_w as i32 - HUD_WIDTH as i32) / 2;
    let oy = (ext_h as i32 - HUD_HEIGHT as i32) / 2;
    let lx = px as i32 - ox;
    let ly = py as i32 - oy;

    if !survival_mode {
        // Yaratıcı mod 6x3 katalog kartları
        for (idx, &item) in ALL_ITEMS.iter().enumerate() {
            let col = (idx % CREATIVE_COLS) as i32;
            let row = (idx / CREATIVE_COLS) as i32;
            let x = CREATIVE_START_X as i32 + col * (CREATIVE_CARD_W + CREATIVE_GAP_X) as i32;
            let y = CREATIVE_START_Y as i32 + row * (CREATIVE_CARD_H + CREATIVE_GAP_Y) as i32;
            if lx >= x
                && lx < x + CREATIVE_CARD_W as i32
                && ly >= y
                && ly < y + CREATIVE_CARD_H as i32
            {
                return Some(InventoryHit::CatalogItem(item));
            }
        }
    } else {
        // 1. Hayatta kalma çantası (6x3, 18 slot)
        for slot in 0..BAG_SLOTS {
            let col = (slot % BAG_COLS) as i32;
            let row = (slot / BAG_COLS) as i32;
            let x = BAG_START_X as i32 + col * (BAG_CARD_W + BAG_GAP_X) as i32;
            let y = BAG_START_Y as i32 + row * (BAG_CARD_H + BAG_GAP_Y) as i32;
            if lx >= x && lx < x + BAG_CARD_W as i32 && ly >= y && ly < y + BAG_CARD_H as i32 {
                return Some(InventoryHit::BagSlot(slot));
            }
        }

        // 2. Birleştirme Tezgahı (2x2, 4 slot)
        for slot in 0..4usize {
            let col = (slot % TRAY_COLS) as i32;
            let row = (slot / TRAY_COLS) as i32;
            let x = TRAY_START_X as i32 + col * (TRAY_CARD_W + TRAY_GAP_X) as i32;
            let y = TRAY_START_Y as i32 + row * (TRAY_CARD_H + TRAY_GAP_Y) as i32;
            if lx >= x && lx < x + TRAY_CARD_W as i32 && ly >= y && ly < y + TRAY_CARD_H as i32 {
                return Some(InventoryHit::TraySlot(slot));
            }
        }

        // 3a. Tarif kitabı sayfa geçiş butonları (< / >)
        if lx >= RECIPE_PREV_X as i32
            && lx < (RECIPE_PREV_X + RECIPE_NAV_W) as i32
            && ly >= RECIPE_NAV_Y as i32
            && ly < (RECIPE_NAV_Y + RECIPE_NAV_H) as i32
        {
            return Some(InventoryHit::RecipePrevPage);
        }
        if lx >= RECIPE_NEXT_X as i32
            && lx < (RECIPE_NEXT_X + RECIPE_NAV_W) as i32
            && ly >= RECIPE_NAV_Y as i32
            && ly < (RECIPE_NAV_Y + RECIPE_NAV_H) as i32
        {
            return Some(InventoryHit::RecipeNextPage);
        }

        // 3b. Tarif kitabı / üretilebilenler listesi (sağ kolon, en fazla MAX_TRAY_RECIPE_ROWS satır)
        for row_idx in 0..MAX_TRAY_RECIPE_ROWS {
            let x = TRAY_RECIPE_X as i32;
            let y =
                TRAY_RECIPE_Y as i32 + row_idx as i32 * (TRAY_RECIPE_H + TRAY_RECIPE_GAP_Y) as i32;
            if lx >= x
                && lx < x + TRAY_RECIPE_W as i32
                && ly >= y
                && ly < y + TRAY_RECIPE_H as i32
            {
                return Some(InventoryHit::TrayCraft(row_idx));
            }
        }

        // 4. Yumuşak sürükle-bırak bölge yakalaması (Çanta kutusu / Tezgah kutusu içi)
        if lx >= BAG_BOX_X as i32
            && lx < (BAG_BOX_X + BAG_BOX_W) as i32
            && ly >= BAG_BOX_Y as i32
            && ly < (BAG_BOX_Y + BAG_BOX_H) as i32
        {
            return Some(InventoryHit::BagArea);
        }
        if lx >= TRAY_BOX_X as i32
            && lx < (TRAY_BOX_X + TRAY_BOX_W) as i32
            && ly >= TRAY_BOX_Y as i32
            && ly < (TRAY_BOX_Y + TRAY_BOX_H) as i32
        {
            return Some(InventoryHit::TrayArea);
        }
    }

    // Alt 9-slotlu hotbar
    let slot_w = 50i32;
    let gap = 4i32;
    let total_w = 9 * slot_w + 8 * gap;
    let x0 = (HUD_WIDTH as i32 - total_w) / 2;
    let y0 = HUD_HEIGHT as i32 - 50;
    for i in 0..9i32 {
        let sx = x0 + i * (slot_w + gap);
        if lx >= sx && lx < sx + slot_w && ly >= y0 && ly < y0 + 42 {
            return Some(InventoryHit::HotbarSlot(i as usize));
        }
    }
    None
}
