//! Sıfır bağımlılıklı 5x7 bitmap Debug HUD (Minecraft F3 tarzı).
//!
//! Sol üst köşeye doğrudan compute shader tarafından bindirilen 1 bayt/piksel
//! (0 = şeffaf, 1 = koyu kutu, 2 = gölge, 3 = beyaz, 4 = altın, 5 = yeşil) katman üretir.

pub const HUD_WIDTH: usize = 512;
pub const HUD_HEIGHT: usize = 480;
/// Sağ üst debug HUD sütunu için ek şerit alanı (`y = 480..656`, menü ve hotbar'la sıfır çakışma).
pub const HUD_RIGHT_Y: usize = HUD_HEIGHT;
/// Oyun içi üst HUD şeridi (`y = 656..720`: x=0..224 saat/mevsim/derece, x=224..512 üst-orta pusula).
pub const HUD_GAME_TOP_Y: usize = HUD_RIGHT_Y + 176;
/// Oyun içi sol-alt hayatta kalma göstergeleri (`y = 720..792`: susuzluk/açlık/ağırlık + sağlık/enerji).
pub const HUD_SURVIVAL_Y: usize = HUD_GAME_TOP_Y + 64;
/// Oyun içi sağ-üst kare mini harita (`y = 792..952`, 152x160).
pub const HUD_MINIMAP_Y: usize = HUD_SURVIVAL_Y + 72;
pub const HUD_TOTAL_HEIGHT: usize = HUD_MINIMAP_Y + 160;
pub const HUD_BYTES: usize = HUD_WIDTH * HUD_TOTAL_HEIGHT;

pub const HUD_TRANSPARENT: u8 = 0;
pub const HUD_BG: u8 = 1;
pub const HUD_SHADOW: u8 = 2;
pub const HUD_WHITE: u8 = 3;
pub const HUD_GOLD: u8 = 4;
pub const HUD_GREEN: u8 = 5;
pub const HUD_BTN: u8 = 6;
pub const HUD_BTN_HOVER: u8 = 7;
pub const HUD_BORDER: u8 = 8;
pub const HUD_RED: u8 = 9;
pub const HUD_HEADER: u8 = 10;
pub const HUD_CYAN: u8 = 11;
pub const HUD_MUTED: u8 = 12;
pub const HUD_INPUT_BG: u8 = 13;

// Envanter / Hotbar 12x12 voksel piksel-sanat ikon palet kodları (sky_hud.frag 40..52 ile birebir eşleşir; MAP_PAL 16..35 ile çakışmaz)
pub const HUD_ICON_WOOD: u8 = 40;
pub const HUD_ICON_BARK: u8 = 41;
pub const HUD_ICON_STONE: u8 = 42;
pub const HUD_ICON_STONE_DARK: u8 = 43;
pub const HUD_ICON_GRASS: u8 = 44;
pub const HUD_ICON_SAND: u8 = 45;
pub const HUD_ICON_BASALT: u8 = 46;
pub const HUD_ICON_SNOW: u8 = 47;
pub const HUD_ICON_FLAME: u8 = 48;
pub const HUD_ICON_YELLOW: u8 = 49;
pub const HUD_ICON_EMERALD: u8 = 50;
pub const HUD_ICON_CRYSTAL: u8 = 51;
pub const HUD_ICON_STEEL: u8 = 52;

// 2B Dünya Haritası (M tuşu) kartografik biyom renk kodları (sky_hud.frag MAP_PAL ile birebir eşleşir)
pub const MAP_DEEP_OCEAN: u8 = 16;
pub const MAP_SHALLOW_OCEAN: u8 = 17;
pub const MAP_TROPICAL_REEF: u8 = 18;
pub const MAP_SEA_ICE: u8 = 19;
pub const MAP_POLAR_SNOW: u8 = 20;
pub const MAP_TUNDRA: u8 = 21;
pub const MAP_TAIGA: u8 = 22;
pub const MAP_TEMPERATE: u8 = 23;
pub const MAP_RAINFOREST: u8 = 24;
pub const MAP_SAVANNA: u8 = 25;
pub const MAP_DESERT: u8 = 26;
pub const MAP_RED_CANYON: u8 = 27;
pub const MAP_MOUNTAIN: u8 = 28;
pub const MAP_GRID: u8 = 29;
pub const MAP_FAULT_RED: u8 = 30;
pub const MAP_FAULT_ORANGE: u8 = 31;
pub const MAP_RIFT_CYAN: u8 = 32;
pub const MAP_PLATE_OCEAN: u8 = 33;
pub const MAP_PLATE_CONT: u8 = 34;
pub const MAP_PURPLE: u8 = 35;

pub struct DebugHudCanvas {
    pixels: Vec<u8>,
}

impl Default for DebugHudCanvas {
    fn default() -> Self {
        Self::new()
    }
}

impl DebugHudCanvas {
    pub fn new() -> Self {
        Self {
            pixels: vec![HUD_TRANSPARENT; HUD_BYTES],
        }
    }

    pub fn clear(&mut self) {
        self.pixels.fill(HUD_TRANSPARENT);
    }

    #[inline]
    pub fn as_bytes(&self) -> &[u8] {
        &self.pixels
    }

    #[inline]
    pub fn set_pixel(&mut self, x: usize, y: usize, val: u8) {
        self.set_px(x, y, val);
    }

    #[inline]
    fn set_px(&mut self, x: usize, y: usize, val: u8) {
        if x < HUD_WIDTH && y < HUD_TOTAL_HEIGHT {
            self.pixels[y * HUD_WIDTH + x] = val;
        }
    }

    fn draw_hud_bar_at_scaled(
        &mut self,
        x0: usize,
        y0: usize,
        text: &str,
        max_chars: usize,
        color: u8,
        scale: usize,
    ) {
        let char_adv = 6 * scale;
        let pad_x = 5usize;
        let pad_y = 2usize;
        let visible_len = text.chars().count().min(max_chars);
        let box_w = visible_len * char_adv + pad_x * 2 - scale;
        let box_h = 7 * scale + pad_y * 2;
        for py in y0..(y0 + box_h) {
            for px in x0..(x0 + box_w).min(HUD_WIDTH) {
                self.set_px(px, py, HUD_BG);
            }
        }
        let tx = x0 + pad_x;
        let ty = y0 + pad_y;
        for (i, ch) in text.chars().take(visible_len).enumerate() {
            let glyph = glyph_5x7(ch.to_ascii_uppercase());
            let cx = tx + i * char_adv;
            for (gy, &row_bits) in glyph.iter().enumerate() {
                for gx in 0..5usize {
                    if (row_bits & (1 << (4 - gx))) != 0 {
                        let px = cx + gx * scale;
                        let py = ty + gy * scale;
                        for sy in 0..scale {
                            for sx in 0..scale {
                                self.set_px(px + sx + 1, py + sy + 1, HUD_SHADOW);
                            }
                        }
                    }
                }
            }
            for (gy, &row_bits) in glyph.iter().enumerate() {
                for gx in 0..5usize {
                    if (row_bits & (1 << (4 - gx))) != 0 {
                        let px = cx + gx * scale;
                        let py = ty + gy * scale;
                        for sy in 0..scale {
                            for sx in 0..scale {
                                self.set_px(px + sx, py + sy, color);
                            }
                        }
                    }
                }
            }
        }
    }

    fn draw_hud_bar_at(&mut self, x0: usize, y0: usize, text: &str, max_chars: usize, color: u8) {
        self.draw_hud_bar_at_scaled(x0, y0, text, max_chars, color, 2);
    }

    /// Sol üst sütuna 1x küçük fontla bağlamsal tuş ipucu şeridi çizer.
    pub fn draw_hud_bar_left_small(&mut self, y: usize, text: &str, color: u8) {
        if text.is_empty() || y + 12 > 176 {
            return;
        }
        let max_chars = (HUD_WIDTH.saturating_sub(16)) / 6;
        self.draw_hud_bar_at_scaled(8, y, text, max_chars, color, 1);
    }

    /// Sol üst sütuna (y = 0..176) metin genişliğine tam oturan yarı saydam koyu şerit + gölgeli metin çizer.
    pub fn draw_hud_bar_left(&mut self, y: usize, text: &str, color: u8) {
        if text.is_empty() || y + 18 > 176 {
            return;
        }
        let max_chars = (HUD_WIDTH.saturating_sub(22)) / 12;
        self.draw_hud_bar_at(8, y, text, max_chars, color);
    }

    /// Sağ üst sütuna (`y_buf = 480 + y`, sağa yaslı) metin genişliğine tam oturan yarı saydam şerit + gölgeli metin çizer.
    pub fn draw_hud_bar_right(&mut self, y: usize, text: &str, color: u8) {
        if text.is_empty() || y + 18 > 176 {
            return;
        }
        let max_chars = (HUD_WIDTH.saturating_sub(22)) / 12;
        let visible_len = text.chars().count().min(max_chars);
        let box_w = visible_len * 12 + 8;
        let x0 = HUD_WIDTH.saturating_sub(8 + box_w);
        self.draw_hud_bar_at(x0, HUD_RIGHT_Y + y, text, max_chars, color);
    }

    /// Sağ üst sütuna 1x kompakt fontla sağa yaslı şerit + gölgeli metin çizer.
    pub fn draw_hud_bar_right_small(&mut self, y: usize, text: &str, color: u8) {
        if text.is_empty() || y + 12 > 176 {
            return;
        }
        let max_chars = (HUD_WIDTH.saturating_sub(16)) / 6;
        let visible_len = text.chars().count().min(max_chars);
        let box_w = visible_len * 6 + 7;
        let x0 = HUD_WIDTH.saturating_sub(8 + box_w);
        self.draw_hud_bar_at_scaled(x0, HUD_RIGHT_Y + y, text, max_chars, color, 1);
    }

    /// Crosshair sağ kenarına (`hud.frag` 3b slotu: `y = 176..200`, `x = 0..380`) kompakt F3 HUD şeridi çizer.
    pub fn draw_crosshair_bar(&mut self, text: &str, color: u8) {
        if text.is_empty() {
            return;
        }
        self.draw_hud_bar_at_scaled(0, 179, text, 48, color, 1);
    }

    /// Belirtilen satıra (`0..9`) yarı saydam koyu şerit + gölgeli metin çizer (2x piksel ölçeği).
    pub fn draw_line(&mut self, row: usize, text: &str, color: u8) {
        if text.is_empty() {
            return;
        }
        let scale = 2usize;
        let char_adv = 6 * scale; // 12 px
        let line_h = 9 * scale; // 18 px
        let margin_x = 10usize;
        let margin_y = 8usize;

        let y0 = margin_y + row * line_h;
        if y0 + line_h > HUD_HEIGHT {
            return;
        }

        let max_chars = (HUD_WIDTH.saturating_sub(margin_x + 8)) / char_adv;
        let visible_len = text.chars().count().min(max_chars);
        let box_w = visible_len * char_adv + 10;

        // Yarı saydam koyu arka plan şeridi
        let bg_x0 = margin_x.saturating_sub(4);
        let bg_x1 = (bg_x0 + box_w).min(HUD_WIDTH);
        let bg_y0 = y0.saturating_sub(2);
        let bg_y1 = (y0 + 7 * scale + 2).min(HUD_HEIGHT);
        for py in bg_y0..bg_y1 {
            for px in bg_x0..bg_x1 {
                self.set_px(px, py, HUD_BG);
            }
        }

        // Karakterleri gölgeli çiz
        for (i, ch) in text.chars().take(visible_len).enumerate() {
            let glyph = glyph_5x7(ch.to_ascii_uppercase());
            let cx = margin_x + i * char_adv;
            for (gy, &row_bits) in glyph.iter().enumerate() {
                for gx in 0..5usize {
                    if (row_bits & (1 << (4 - gx))) != 0 {
                        let px = cx + gx * scale;
                        let py = y0 + gy * scale;
                        // 1 px sağ-alt gölge
                        for sy in 0..scale {
                            for sx in 0..scale {
                                self.set_px(px + sx + 1, py + sy + 1, HUD_SHADOW);
                            }
                        }
                    }
                }
            }
            for (gy, &row_bits) in glyph.iter().enumerate() {
                for gx in 0..5usize {
                    if (row_bits & (1 << (4 - gx))) != 0 {
                        let px = cx + gx * scale;
                        let py = y0 + gy * scale;
                        for sy in 0..scale {
                            for sx in 0..scale {
                                self.set_px(px + sx, py + sy, color);
                            }
                        }
                    }
                }
            }
        }
    }

    pub fn fill_rect(&mut self, x: usize, y: usize, w: usize, h: usize, val: u8) {
        let x1 = (x + w).min(HUD_WIDTH);
        let y1 = (y + h).min(HUD_TOTAL_HEIGHT);
        for py in y..y1 {
            for px in x..x1 {
                self.pixels[py * HUD_WIDTH + px] = val;
            }
        }
    }

    pub fn draw_rect_border(&mut self, x: usize, y: usize, w: usize, h: usize, t: usize, val: u8) {
        self.fill_rect(x, y, w, t, val);
        self.fill_rect(x, y + h.saturating_sub(t), w, t, val);
        self.fill_rect(x, y, t, h, val);
        self.fill_rect(x + w.saturating_sub(t), y, t, h, val);
    }

    /// Dört köşeye modern nişangah/çerçeve braketi (`┌ ┐ └ ┘`) çizer.
    pub fn draw_corner_brackets(
        &mut self,
        x: usize,
        y: usize,
        w: usize,
        h: usize,
        arm: usize,
        t: usize,
        val: u8,
    ) {
        let a = arm.min(w / 2).min(h / 2).max(t);
        // Sol-üst
        self.fill_rect(x, y, a, t, val);
        self.fill_rect(x, y, t, a, val);
        // Sağ-üst
        self.fill_rect(x + w.saturating_sub(a), y, a, t, val);
        self.fill_rect(x + w.saturating_sub(t), y, t, a, val);
        // Sol-alt
        self.fill_rect(x, y + h.saturating_sub(t), a, t, val);
        self.fill_rect(x, y + h.saturating_sub(a), t, a, val);
        // Sağ-alt
        self.fill_rect(x + w.saturating_sub(a), y + h.saturating_sub(t), a, t, val);
        self.fill_rect(x + w.saturating_sub(t), y + h.saturating_sub(a), t, a, val);
    }

    pub fn draw_text_at(&mut self, x: usize, y: usize, text: &str, color: u8, scale: usize) {
        let char_adv = 6 * scale;
        for (i, ch) in text.chars().enumerate() {
            let glyph = glyph_5x7(ch.to_ascii_uppercase());
            let cx = x + i * char_adv;
            if cx + 5 * scale >= HUD_WIDTH {
                break;
            }
            for (gy, &row_bits) in glyph.iter().enumerate() {
                for gx in 0..5usize {
                    if (row_bits & (1 << (4 - gx))) != 0 {
                        let px = cx + gx * scale;
                        let py = y + gy * scale;
                        for sy in 0..scale {
                            for sx in 0..scale {
                                self.set_px(px + sx + 1, py + sy + 1, HUD_SHADOW);
                            }
                        }
                    }
                }
            }
            for (gy, &row_bits) in glyph.iter().enumerate() {
                for gx in 0..5usize {
                    if (row_bits & (1 << (4 - gx))) != 0 {
                        let px = cx + gx * scale;
                        let py = y + gy * scale;
                        for sy in 0..scale {
                            for sx in 0..scale {
                                self.set_px(px + sx, py + sy, color);
                            }
                        }
                    }
                }
            }
        }
    }

    /// Tıklanabilir menü butonu çizer (Minimalist Translucent Glass: 1px keyline çerçeve).
    pub fn draw_button(
        &mut self,
        x: usize,
        y: usize,
        w: usize,
        h: usize,
        label: &str,
        value: Option<(&str, u8)>,
        hovered: bool,
        label_color: u8,
    ) {
        let bg = if hovered { HUD_BTN_HOVER } else { HUD_BTN };
        self.fill_rect(x, y, w, h, bg);
        self.draw_rect_border(x, y, w, h, 1, if hovered { HUD_CYAN } else { HUD_BORDER });

        let text_y = y + h.saturating_sub(14) / 2;
        if let Some((val_str, val_col)) = value {
            self.draw_text_at(x + 14, text_y, label, label_color, 2);
            let val_w = val_str.chars().count() * 12;
            let val_x = (x + w).saturating_sub(val_w + 14);
            self.draw_text_at(val_x, text_y, val_str, val_col, 2);
        } else {
            let lbl_w = label.chars().count() * 12;
            let lbl_x = x + w.saturating_sub(lbl_w) / 2;
            self.draw_text_at(lbl_x, text_y, label, label_color, 2);
        }
    }

    /// Ortak menü paneli çerçevesi (Minimalist Translucent Glass: 1px keyline + 4 köşede 1px '+' tick).
    pub fn draw_panel_frame(&mut self, title: &str, subtitle: Option<&str>) {
        self.clear();
        self.fill_rect(0, 0, HUD_WIDTH, HUD_HEIGHT, HUD_BG);
        self.draw_rect_border(0, 0, HUD_WIDTH, HUD_HEIGHT, 1, HUD_BORDER);

        // 4 köşeye 1px '+' crosshair tick
        for &(cx, cy) in &[
            (10usize, 10usize),
            (HUD_WIDTH - 11, 10),
            (10, HUD_HEIGHT - 11),
            (HUD_WIDTH - 11, HUD_HEIGHT - 11),
        ] {
            self.fill_rect(cx - 3, cy, 7, 1, HUD_BORDER);
            self.fill_rect(cx, cy - 3, 1, 7, HUD_BORDER);
        }

        let title_x = HUD_WIDTH.saturating_sub(title.chars().count() * 12) / 2;
        self.draw_text_at(title_x, 14, title, HUD_WHITE, 2);
        if let Some(sub) = subtitle {
            let sub_x = HUD_WIDTH.saturating_sub(sub.chars().count() * 6) / 2;
            self.draw_text_at(sub_x, 36, sub, HUD_MUTED, 1);
        }
    }
}

/// 5x7 piksel temel ASCII fontu (her satırda 5 bit: bit 4 = sol, bit 0 = sağ).
fn glyph_5x7(c: char) -> [u8; 7] {
    match c {
        'A' => [0x0E, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'B' => [0x1E, 0x11, 0x11, 0x1E, 0x11, 0x11, 0x1E],
        'C' => [0x0E, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0E],
        'D' => [0x1C, 0x12, 0x11, 0x11, 0x11, 0x12, 0x1C],
        'E' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x1F],
        'F' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x10],
        'G' => [0x0E, 0x11, 0x10, 0x17, 0x11, 0x11, 0x0F],
        'H' => [0x11, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'I' => [0x0E, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0E],
        'J' => [0x07, 0x02, 0x02, 0x02, 0x12, 0x12, 0x0C],
        'K' => [0x11, 0x12, 0x14, 0x18, 0x14, 0x12, 0x11],
        'L' => [0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x1F],
        'M' => [0x11, 0x1B, 0x15, 0x15, 0x11, 0x11, 0x11],
        'N' => [0x11, 0x19, 0x15, 0x13, 0x11, 0x11, 0x11],
        'O' => [0x0E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'P' => [0x1E, 0x11, 0x11, 0x1E, 0x10, 0x10, 0x10],
        'Q' => [0x0E, 0x11, 0x11, 0x11, 0x15, 0x12, 0x0D],
        'R' => [0x1E, 0x11, 0x11, 0x1E, 0x14, 0x12, 0x11],
        'S' => [0x0F, 0x10, 0x10, 0x0E, 0x01, 0x01, 0x1E],
        'T' => [0x1F, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04],
        'U' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'V' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x0A, 0x04],
        'W' => [0x11, 0x11, 0x11, 0x15, 0x15, 0x1B, 0x11],
        'X' => [0x11, 0x11, 0x0A, 0x04, 0x0A, 0x11, 0x11],
        'Y' => [0x11, 0x11, 0x0A, 0x04, 0x04, 0x04, 0x04],
        'Z' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x10, 0x1F],
        '0' => [0x0E, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0E],
        '1' => [0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E],
        '2' => [0x0E, 0x11, 0x01, 0x06, 0x08, 0x10, 0x1F],
        '3' => [0x1E, 0x01, 0x01, 0x0E, 0x01, 0x01, 0x1E],
        '4' => [0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02],
        '5' => [0x1F, 0x10, 0x1E, 0x01, 0x01, 0x11, 0x0E],
        '6' => [0x06, 0x08, 0x10, 0x1E, 0x11, 0x11, 0x0E],
        '7' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08],
        '8' => [0x0E, 0x11, 0x11, 0x0E, 0x11, 0x11, 0x0E],
        '9' => [0x0E, 0x11, 0x11, 0x0F, 0x01, 0x02, 0x0C],
        '.' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x0C, 0x0C],
        ',' => [0x00, 0x00, 0x00, 0x00, 0x04, 0x04, 0x08],
        ':' => [0x00, 0x0C, 0x0C, 0x00, 0x0C, 0x0C, 0x00],
        '/' => [0x01, 0x02, 0x02, 0x04, 0x08, 0x08, 0x10],
        '-' => [0x00, 0x00, 0x00, 0x1F, 0x00, 0x00, 0x00],
        '+' => [0x00, 0x04, 0x04, 0x1F, 0x04, 0x04, 0x00],
        '(' => [0x02, 0x04, 0x08, 0x08, 0x08, 0x04, 0x02],
        ')' => [0x08, 0x04, 0x02, 0x02, 0x02, 0x04, 0x08],
        '[' => [0x0E, 0x08, 0x08, 0x08, 0x08, 0x08, 0x0E],
        ']' => [0x0E, 0x02, 0x02, 0x02, 0x02, 0x02, 0x0E],
        '|' => [0x04, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04],
        '%' => [0x19, 0x1A, 0x02, 0x04, 0x08, 0x0B, 0x13],
        '>' => [0x10, 0x08, 0x04, 0x02, 0x04, 0x08, 0x10],
        '<' => [0x02, 0x04, 0x08, 0x10, 0x08, 0x04, 0x02],
        '&' => [0x0C, 0x12, 0x14, 0x08, 0x15, 0x12, 0x0D],
        _ => [0x00; 7],
    }
}
