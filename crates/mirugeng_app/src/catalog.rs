//! Ekran Altı 9-Slotlu Hotbar (`1–9`) ve `Tab` Yaratıcı Eşya Kataloğu Menüsü.
//! Mevcut `DebugHudCanvas` (512×480 panel + y=380..480 hotbar bandı) üzerine çizilir.

use mirugeng_render::hud::{
    DebugHudCanvas, HUD_BG, HUD_BORDER, HUD_BTN, HUD_BTN_HOVER, HUD_CYAN, HUD_GOLD, HUD_GREEN,
    HUD_HEIGHT, HUD_ICON_BARK, HUD_ICON_BASALT, HUD_ICON_CRYSTAL, HUD_ICON_FLAME, HUD_ICON_GRASS,
    HUD_ICON_SAND, HUD_ICON_SNOW, HUD_ICON_STEEL, HUD_ICON_STONE, HUD_ICON_STONE_DARK,
    HUD_ICON_WOOD, HUD_ICON_YELLOW, HUD_INPUT_BG, HUD_MUTED, HUD_WHITE, HUD_WIDTH,
};
use mirugeng_voxel::material;

use crate::build_mode::ToolMode;
use crate::MirugengApp;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CatalogKind {
    DestroyPhysics,
    Block(u8),
    LightOrb,
    MirrorBlock,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CatalogCategory {
    Tools,
    Blocks,
    Special,
}

#[derive(Debug, Clone, Copy)]
pub struct CatalogEntry {
    pub name: &'static str,
    pub short: &'static str,
    pub subtitle: &'static str,
    pub kind: CatalogKind,
    pub category: CatalogCategory,
    pub primary_col: u8,
    pub accent_col: u8,
}

pub const CATALOG_ITEMS: [CatalogEntry; 13] = [
    CatalogEntry {
        name: "YIKIM / FIZIK",
        short: "YIKIM",
        subtitle: "GRAVITY GUN",
        kind: CatalogKind::DestroyPhysics,
        category: CatalogCategory::Tools,
        primary_col: HUD_ICON_STEEL,
        accent_col: HUD_CYAN,
    },
    CatalogEntry {
        name: "TAS BLOK",
        short: "TAS",
        subtitle: "2600 KG/M3",
        kind: CatalogKind::Block(material::STONE),
        category: CatalogCategory::Blocks,
        primary_col: HUD_ICON_STONE,
        accent_col: HUD_ICON_STONE_DARK,
    },
    CatalogEntry {
        name: "AHSAP BLOK",
        short: "AHSAP",
        subtitle: "680 KG/M3",
        kind: CatalogKind::Block(material::WOOD),
        category: CatalogCategory::Blocks,
        primary_col: HUD_ICON_WOOD,
        accent_col: HUD_ICON_BARK,
    },
    CatalogEntry {
        name: "KIZIL KUMTASI",
        short: "KUMTS",
        subtitle: "2250 KG/M3",
        kind: CatalogKind::Block(material::RED_SANDSTONE),
        category: CatalogCategory::Blocks,
        primary_col: HUD_ICON_FLAME,
        accent_col: HUD_ICON_BARK,
    },
    CatalogEntry {
        name: "BAZALT KAYA",
        short: "BAZLT",
        subtitle: "2900 KG/M3",
        kind: CatalogKind::Block(material::BASALT),
        category: CatalogCategory::Blocks,
        primary_col: HUD_ICON_BASALT,
        accent_col: HUD_ICON_STONE_DARK,
    },
    CatalogEntry {
        name: "TOPRAK",
        short: "TOPRA",
        subtitle: "1500 KG/M3",
        kind: CatalogKind::Block(material::DIRT),
        category: CatalogCategory::Blocks,
        primary_col: HUD_ICON_BARK,
        accent_col: HUD_ICON_WOOD,
    },
    CatalogEntry {
        name: "CIMEN",
        short: "CIMEN",
        subtitle: "1450 KG/M3",
        kind: CatalogKind::Block(material::GRASS),
        category: CatalogCategory::Blocks,
        primary_col: HUD_ICON_GRASS,
        accent_col: HUD_ICON_BARK,
    },
    CatalogEntry {
        name: "KUM",
        short: "KUM",
        subtitle: "1650 KG/M3",
        kind: CatalogKind::Block(material::SAND),
        category: CatalogCategory::Blocks,
        primary_col: HUD_ICON_SAND,
        accent_col: HUD_ICON_WOOD,
    },
    CatalogEntry {
        name: "KAR",
        short: "KAR",
        subtitle: "450 KG/M3",
        kind: CatalogKind::Block(material::SNOW),
        category: CatalogCategory::Blocks,
        primary_col: HUD_ICON_SNOW,
        accent_col: HUD_CYAN,
    },
    CatalogEntry {
        name: "BUZ BLOK",
        short: "BUZ",
        subtitle: "920 KG/M3",
        kind: CatalogKind::Block(material::PACKED_ICE),
        category: CatalogCategory::Blocks,
        primary_col: HUD_ICON_CRYSTAL,
        accent_col: HUD_ICON_SNOW,
    },
    CatalogEntry {
        name: "ISIK KURESI",
        short: "ISIK",
        subtitle: "LUMEN GI ISIK",
        kind: CatalogKind::LightOrb,
        category: CatalogCategory::Special,
        primary_col: HUD_ICON_YELLOW,
        accent_col: HUD_ICON_FLAME,
    },
    CatalogEntry {
        name: "AYNA / KROM",
        short: "AYNA",
        subtitle: "PARLAK YANSIMA",
        kind: CatalogKind::MirrorBlock,
        category: CatalogCategory::Special,
        primary_col: HUD_ICON_CRYSTAL,
        accent_col: HUD_WHITE,
    },
    CatalogEntry {
        name: "PRIZMA BLOK",
        short: "PRIZMA",
        subtitle: "KOZMIK KIRILMA",
        kind: CatalogKind::Block(material::PRISM),
        category: CatalogCategory::Special,
        primary_col: HUD_ICON_CRYSTAL,
        accent_col: HUD_CYAN,
    },
];

pub struct HotbarState {
    /// 9 hotbar slotundaki `CATALOG_ITEMS` indeksleri.
    pub slots: [usize; 9],
    /// Aktif seçili slot (`0..9`).
    pub active_slot: usize,
    /// `Tab` tuşuyla açılan Eşya Kataloğu açık mı?
    pub catalog_open: bool,
    /// Katalog sekmesi: `0 = TUMU`, `1 = YAPI`, `2 = ISIK & OZEL`
    pub catalog_tab: u8,
    /// Katalog üzerinde fare ile gelinen öğe (`0..12`: kart, `100..103`: sekme)
    pub catalog_hover: Option<usize>,
}

impl Default for HotbarState {
    fn default() -> Self {
        Self {
            // 1: YIKIM, 2: TAS, 3: AHSAP, 4: KUMTASI, 5: BAZALT, 6: TOPRAK, 7: ISIK KURESI, 8: AYNA, 9: BUZ
            slots: [0, 1, 2, 3, 4, 5, 10, 11, 9],
            active_slot: 0,
            catalog_open: false,
            catalog_tab: 0,
            catalog_hover: None,
        }
    }
}

impl HotbarState {
    pub fn active_entry(&self) -> &'static CatalogEntry {
        let idx = self.slots[self.active_slot.min(8)].min(CATALOG_ITEMS.len() - 1);
        &CATALOG_ITEMS[idx]
    }

    pub fn filtered_indices(&self) -> Vec<usize> {
        CATALOG_ITEMS
            .iter()
            .enumerate()
            .filter(|(_, it)| match self.catalog_tab {
                1 => it.category == CatalogCategory::Blocks,
                2 => {
                    it.category == CatalogCategory::Special
                        || it.category == CatalogCategory::Tools
                }
                _ => true,
            })
            .map(|(i, _)| i)
            .collect()
    }
}

/// 22×22 veya 28×28 küçük piksel-sanat eşya ikonu (blok, parlayan küre, ayna veya araç).
fn draw_item_icon(canvas: &mut DebugHudCanvas, x: usize, y: usize, size: usize, entry: &CatalogEntry) {
    match entry.kind {
        CatalogKind::LightOrb => {
            // Parlayan güneş/Lumen küresi: dış turuncu hale + iç parlak sarı + merkez beyaz çekirdek
            let cx = x as f32 + size as f32 * 0.5;
            let cy = y as f32 + size as f32 * 0.5;
            let r = size as f32 * 0.46;
            for py in y..(y + size) {
                for px in x..(x + size) {
                    let dx = px as f32 + 0.5 - cx;
                    let dy = py as f32 + 0.5 - cy;
                    let d = (dx * dx + dy * dy).sqrt();
                    if d <= r * 0.45 {
                        canvas.set_pixel(px, py, HUD_WHITE);
                    } else if d <= r * 0.78 {
                        canvas.set_pixel(px, py, HUD_ICON_YELLOW);
                    } else if d <= r {
                        canvas.set_pixel(px, py, HUD_ICON_FLAME);
                    }
                }
            }
        }
        CatalogKind::MirrorBlock => {
            // Parlak ayna/krom blok: parlak çerçeve + çapraz ışık yansıma şeritleri
            canvas.fill_rect(x + 2, y + 2, size - 4, size - 4, HUD_ICON_CRYSTAL);
            canvas.draw_rect_border(x + 2, y + 2, size - 4, size - 4, 2, HUD_WHITE);
            for i in 4..(size - 4) {
                let px = x + i;
                let py = y + size - 1 - i;
                canvas.set_pixel(px, py, HUD_WHITE);
                if px + 1 < x + size - 3 {
                    canvas.set_pixel(px + 1, py, HUD_WHITE);
                }
                if i + 4 < size - 4 {
                    canvas.set_pixel(x + i + 4, y + size - 1 - i, HUD_ICON_SNOW);
                }
            }
        }
        CatalogKind::DestroyPhysics => {
            // Çelik kazma / Gravity Gun enerji ikonu
            let mid = size / 2;
            // Çapraz sap
            for i in 3..(size - 3) {
                let px = x + i;
                let py = y + size - 1 - i;
                canvas.fill_rect(px, py.saturating_sub(1), 2, 2, HUD_ICON_WOOD);
            }
            // Üst çelik baş + cyan enerji ucu
            canvas.fill_rect(x + 3, y + 3, size - 7, 4, HUD_ICON_STEEL);
            canvas.fill_rect(x + size - 7, y + 3, 4, size - 8, HUD_ICON_STEEL);
            canvas.fill_rect(x + mid - 2, y + mid - 2, 4, 4, HUD_CYAN);
        }
        CatalogKind::Block(mat) if mat == material::PRISM => {
            // Prizma blok için çok renkli kozmik kırılma / elmas ikonu (Ayna bloğundan net ayrım)
            let pad = 2;
            let s = size - pad * 2;
            canvas.fill_rect(x + pad, y + pad, s, s, HUD_CYAN);
            let band = (s / 3).max(3);
            canvas.fill_rect(x + pad, y + pad, s, band, HUD_GOLD);
            canvas.fill_rect(x + pad + band, y + pad + band, s - band, band, HUD_GREEN);
            canvas.fill_rect(x + pad + 2, y + pad + 2, (s / 2).max(3), 2, HUD_WHITE);
            canvas.draw_rect_border(x + pad, y + pad, s, s, 1, HUD_WHITE);
        }
        CatalogKind::Block(_) => {
            // Şık 3B gölgeli voksel blok ikonu (üst açık, orta ana renk, alt/sağ koyu gölge)
            let pad = 2;
            let s = size - pad * 2;
            canvas.fill_rect(x + pad, y + pad, s, s, entry.primary_col);
            // Üst kenar ışık vurgusu
            canvas.fill_rect(x + pad, y + pad, s, (s / 4).max(2), entry.primary_col);
            canvas.fill_rect(x + pad, y + pad, s, 2, HUD_WHITE);
            // Sağ ve alt gölge yüzü
            let sh = (s / 4).max(3);
            canvas.fill_rect(x + pad + s - sh, y + pad + 2, sh, s - 2, entry.accent_col);
            canvas.fill_rect(x + pad, y + pad + s - sh, s, sh, entry.accent_col);
            canvas.draw_rect_border(x + pad, y + pad, s, s, 1, HUD_INPUT_BG);
        }
    }
}

/// Ekranın alt ortasına (`hud_data` y = 380..480) 9-slotlu şık Hotbar çizer.
pub fn draw_hotbar(canvas: &mut DebugHudCanvas, hb: &HotbarState) {
    // Temizle (y = 380..480)
    canvas.fill_rect(0, 380, HUD_WIDTH, 100, 0);

    let active = hb.active_entry();
    let banner = format!("{}: {}  [TAB: KATALOG]", hb.active_slot + 1, active.name);
    let bw = (banner.chars().count() * 6 + 12).min(HUD_WIDTH - 16);
    let bx = (HUD_WIDTH - bw) / 2;
    canvas.draw_text_at(bx + 6, 396, &banner, HUD_WHITE, 1);

    let slot_w = 46usize;
    let slot_h = 46usize;
    let gap = 4usize;
    let total_w = 9 * slot_w + 8 * gap;
    let x_start = (HUD_WIDTH - total_w) / 2;
    canvas.fill_rect(x_start, 412, total_w, 1, HUD_BORDER);
    let y0 = 420usize;

    for i in 0..9usize {
        let sx = x_start + i * (slot_w + gap);
        let is_act = i == hb.active_slot;
        let entry = &CATALOG_ITEMS[hb.slots[i].min(CATALOG_ITEMS.len() - 1)];

        canvas.fill_rect(sx, y0, slot_w, slot_h, if is_act { HUD_BTN_HOVER } else { HUD_BG });
        if is_act {
            canvas.draw_rect_border(sx, y0, slot_w, slot_h, 2, HUD_WHITE);
        } else {
            canvas.draw_rect_border(sx, y0, slot_w, slot_h, 1, HUD_BORDER);
        }

        let num_s = format!("{}", i + 1);
        canvas.draw_text_at(sx + 4, y0 + 3, &num_s, if is_act { HUD_WHITE } else { HUD_MUTED }, 1);
        draw_item_icon(canvas, sx + (slot_w - 22) / 2, y0 + 10, 22, entry);

        let lbl_w = entry.short.chars().count() * 6;
        let lx = sx + slot_w.saturating_sub(lbl_w) / 2;
        canvas.draw_text_at(
            lx,
            y0 + slot_h - 10,
            entry.short,
            if is_act { HUD_WHITE } else { HUD_MUTED },
            1,
        );
    }
}

pub const CATALOG_TAB_BASE: usize = 100;

/// `Tab` tuşuyla açılan 512×480 Eşya & Blok Kataloğu menüsünü çizer.
pub fn draw_catalog_menu(canvas: &mut DebugHudCanvas, hb: &HotbarState) {
    let sub = format!(
        "AKTIF SLOT: {} ({})   |   1-9 ILE SLOT SEC",
        hb.active_slot + 1,
        hb.active_entry().name
    );
    canvas.draw_panel_frame("ESYA & BLOK KATALOGU", Some(&sub));

    // 3 Üst Sekme: TUMU | YAPI BLOKLARI | ISIK & OZEL
    let all_label = format!("TUMU ({})", CATALOG_ITEMS.len());
    let tabs = [
        (all_label.as_str(), 0u8),
        ("YAPI BLOKLARI", 1u8),
        ("ISIK & OZEL", 2u8),
    ];
    let tab_w = 150usize;
    for (ti, &(lbl, tid)) in tabs.iter().enumerate() {
        let x0 = 24 + ti * (tab_w + 7);
        let active = hb.catalog_tab == tid;
        let hov = hb.catalog_hover == Some(CATALOG_TAB_BASE + ti);
        canvas.draw_button(
            x0,
            60,
            tab_w,
            24,
            lbl,
            None,
            active || hov,
            if active { HUD_CYAN } else { HUD_WHITE },
        );
    }

    // 3 sütun × 5 satır kart ızgarası (x = 24..488, y = 96..428)
    let items = hb.filtered_indices();
    let card_w = 148usize;
    let card_h = 60usize;
    let gap_x = 10usize;
    let gap_y = 6usize;

    for (pos, &item_idx) in items.iter().take(15).enumerate() {
        let col = pos % 3;
        let row = pos / 3;
        let cx = 24 + col * (card_w + gap_x);
        let cy = 96 + row * (card_h + gap_y);
        let entry = &CATALOG_ITEMS[item_idx];
        let is_hov = hb.catalog_hover == Some(pos);
        let is_selected = hb.slots[hb.active_slot] == item_idx;

        canvas.fill_rect(
            cx,
            cy,
            card_w,
            card_h,
            if is_hov { HUD_BTN_HOVER } else { HUD_BTN },
        );
        if is_selected {
            canvas.draw_rect_border(cx, cy, card_w, card_h, 2, HUD_GOLD);
        } else if is_hov {
            canvas.draw_rect_border(cx, cy, card_w, card_h, 2, HUD_CYAN);
        } else {
            canvas.draw_rect_border(cx, cy, card_w, card_h, 1, HUD_BORDER);
        }

        // Sol tarafta 36×36 ikon kutusu
        canvas.fill_rect(cx + 8, cy + 19, 36, 36, HUD_INPUT_BG);
        draw_item_icon(canvas, cx + 10, cy + 21, 32, entry);

        // Sağda isim + alt etiket
        let name_col = match entry.kind {
            CatalogKind::LightOrb => HUD_GOLD,
            CatalogKind::MirrorBlock => HUD_CYAN,
            CatalogKind::DestroyPhysics => HUD_GREEN,
            CatalogKind::Block(_) => HUD_WHITE,
        };
        canvas.draw_text_at(cx + 50, cy + 18, entry.name, name_col, 1);
        canvas.draw_text_at(cx + 50, cy + 34, entry.subtitle, HUD_MUTED, 1);
        if is_selected {
            canvas.draw_text_at(cx + 50, cy + 50, "[AKTIF]", HUD_GOLD, 1);
        }
    }

    canvas.fill_rect(24, 442, 464, 1, HUD_BORDER);
    canvas.draw_text_at(
        24,
        454,
        "SOL TIK: SEC & KAPAT   SAG TIK: SLOTA ATA   TAB/ESC: KAPAT",
        HUD_MUTED,
        1,
    );
}

pub fn catalog_hit_test(px: f32, py: f32, ext_w: u32, ext_h: u32, item_count: usize) -> Option<usize> {
    let ox = (ext_w as i32 - HUD_WIDTH as i32) / 2;
    let oy = (ext_h as i32 - HUD_HEIGHT as i32) / 2;
    let lx = px as i32 - ox;
    let ly = py as i32 - oy;
    if !(24..488).contains(&lx) {
        return None;
    }
    // 3 sekme (y = 60..84)
    if (60..84).contains(&ly) {
        let tab_w = 150i32;
        for ti in 0..3usize {
            let x0 = 24 + (ti as i32) * (tab_w + 7);
            if lx >= x0 && lx < x0 + tab_w {
                return Some(CATALOG_TAB_BASE + ti);
            }
        }
        return None;
    }
    // 3×5 kart ızgarası (y = 96..428)
    let card_w = 148i32;
    let card_h = 60i32;
    let gap_x = 10i32;
    let gap_y = 6i32;
    for pos in 0..item_count.min(15) {
        let col = (pos % 3) as i32;
        let row = (pos / 3) as i32;
        let cx = 24 + col * (card_w + gap_x);
        let cy = 96 + row * (card_h + gap_y);
        if lx >= cx && lx < cx + card_w && ly >= cy && ly < cy + card_h {
            return Some(pos);
        }
    }
    None
}

impl MirugengApp {
    /// Hotbar slotunu (`0..9`) seçer ve ilgili aracı/malzemeyi anında aktif eder.
    pub(crate) fn select_hotbar_slot(&mut self, slot: usize) {
        let s = slot.min(8);
        self.hotbar.active_slot = s;
        self.apply_active_hotbar_item();
        self.menu_dirty = true;
    }

    pub(crate) fn apply_active_hotbar_item(&mut self) {
        let entry = self.hotbar.active_entry();
        match entry.kind {
            CatalogKind::DestroyPhysics => {
                self.tool_mode = ToolMode::DestroyPhysics;
                self.build.drag_start = None;
                self.build.paint_held = false;
            }
            CatalogKind::Block(mat) => {
                self.tool_mode = ToolMode::Build;
                self.build.set_material(mat);
                self.build.shape = crate::build_mode::BuildShape::Box;
                self.build.drag_start = None;
                self.build.paint_held = false;
            }
            CatalogKind::LightOrb => {
                self.tool_mode = ToolMode::Build;
                self.build.set_material(material::CAMPFIRE_EMBER);
                self.build.shape = crate::build_mode::BuildShape::Sphere;
                self.build.drag_start = None;
                self.build.paint_held = false;
            }
            CatalogKind::MirrorBlock => {
                self.tool_mode = ToolMode::Build;
                self.build.set_material(material::CRYSTAL);
                self.build.shape = crate::build_mode::BuildShape::Box;
                self.build.drag_start = None;
                self.build.paint_held = false;
            }
        }
    }

    pub(crate) fn toggle_catalog_menu(&mut self) {
        if self.menu_open {
            self.menu_open = false;
        }
        self.hotbar.catalog_open = !self.hotbar.catalog_open;
        self.hotbar.catalog_hover = None;
        self.build.paint_held = false;
        self.set_cursor_lock(!self.hotbar.catalog_open);
        self.menu_dirty = true;
        self.audio.play(crate::audio::SoundId::UiClick);
    }

    pub(crate) fn handle_catalog_click(&mut self, idx: usize, close_after: bool) {
        self.audio.play(crate::audio::SoundId::UiClick);
        if idx >= CATALOG_TAB_BASE {
            self.hotbar.catalog_tab = (idx - CATALOG_TAB_BASE).min(2) as u8;
            self.menu_dirty = true;
            return;
        }
        let filtered = self.hotbar.filtered_indices();
        if let Some(&item_idx) = filtered.get(idx) {
            let slot = self.hotbar.active_slot.min(8);
            self.hotbar.slots[slot] = item_idx;
            self.apply_active_hotbar_item();
            if close_after {
                self.hotbar.catalog_open = false;
                self.hotbar.catalog_hover = None;
                self.set_cursor_lock(true);
            }
            self.menu_dirty = true;
        }
    }
}
