//! Envanter eşya tanımları ve 2B piksel-sanat ikon çizimleri.

use mirugeng_render::hud::{
    DebugHudCanvas, HUD_CYAN, HUD_GOLD, HUD_GREEN, HUD_ICON_BARK, HUD_ICON_BASALT,
    HUD_ICON_CRYSTAL, HUD_ICON_FLAME, HUD_ICON_GRASS, HUD_ICON_SAND, HUD_ICON_SNOW,
    HUD_ICON_STEEL, HUD_ICON_STONE, HUD_ICON_STONE_DARK, HUD_ICON_WOOD, HUD_ICON_YELLOW,
    HUD_INPUT_BG, HUD_RED, HUD_WHITE,
};
use mirugeng_voxel::material;

pub const ITEM_STONE_AXE: usize = 13;
pub const ITEM_STONE_PICKAXE: usize = 14;
pub const ITEM_BERRY: usize = 15;
pub const ITEM_WOOD_AXE: usize = 16;
pub const ITEM_WOOD_PICKAXE: usize = 17;
pub const ITEM_WOOD_SHOVEL: usize = 18;
pub const ITEM_STONE_SHOVEL: usize = 19;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CatalogKind {
    DestroyPhysics,
    Block(u8),
    LightOrb,
    MirrorBlock,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemRole {
    Standard,
    WoodAxe,
    WoodPickaxe,
    WoodShovel,
    StoneAxe,
    StonePickaxe,
    StoneShovel,
    ConsumableFood,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CatalogCategory {
    Tools,
    Blocks,
    Special,
    Consumables,
}

#[derive(Debug, Clone, Copy)]
pub struct CatalogEntry {
    pub name: &'static str,
    pub short: &'static str,
    pub subtitle: &'static str,
    pub kind: CatalogKind,
    pub role: ItemRole,
    pub category: CatalogCategory,
    pub primary_col: u8,
    pub accent_col: u8,
}

pub const CATALOG_ITEMS: [CatalogEntry; 20] = [
    CatalogEntry {
        name: "YIKIM / FIZIK",
        short: "YIKIM",
        subtitle: "GRAVITY GUN",
        kind: CatalogKind::DestroyPhysics,
        role: ItemRole::Standard,
        category: CatalogCategory::Tools,
        primary_col: HUD_ICON_STEEL,
        accent_col: HUD_CYAN,
    },
    CatalogEntry {
        name: "TAS BLOK",
        short: "TAS",
        subtitle: "2600 KG/M3",
        kind: CatalogKind::Block(material::STONE),
        role: ItemRole::Standard,
        category: CatalogCategory::Blocks,
        primary_col: HUD_ICON_STONE,
        accent_col: HUD_ICON_STONE_DARK,
    },
    CatalogEntry {
        name: "AHSAP BLOK",
        short: "AHSAP",
        subtitle: "680 KG/M3",
        kind: CatalogKind::Block(material::WOOD),
        role: ItemRole::Standard,
        category: CatalogCategory::Blocks,
        primary_col: HUD_ICON_WOOD,
        accent_col: HUD_ICON_BARK,
    },
    CatalogEntry {
        name: "KIZIL KUMTASI",
        short: "KUMTS",
        subtitle: "2250 KG/M3",
        kind: CatalogKind::Block(material::RED_SANDSTONE),
        role: ItemRole::Standard,
        category: CatalogCategory::Blocks,
        primary_col: HUD_ICON_FLAME,
        accent_col: HUD_ICON_BARK,
    },
    CatalogEntry {
        name: "BAZALT KAYA",
        short: "BAZLT",
        subtitle: "2900 KG/M3",
        kind: CatalogKind::Block(material::BASALT),
        role: ItemRole::Standard,
        category: CatalogCategory::Blocks,
        primary_col: HUD_ICON_BASALT,
        accent_col: HUD_ICON_STONE_DARK,
    },
    CatalogEntry {
        name: "TOPRAK",
        short: "TOPRA",
        subtitle: "1500 KG/M3",
        kind: CatalogKind::Block(material::DIRT),
        role: ItemRole::Standard,
        category: CatalogCategory::Blocks,
        primary_col: HUD_ICON_BARK,
        accent_col: HUD_ICON_WOOD,
    },
    CatalogEntry {
        name: "CIMEN",
        short: "CIMEN",
        subtitle: "1450 KG/M3",
        kind: CatalogKind::Block(material::GRASS),
        role: ItemRole::Standard,
        category: CatalogCategory::Blocks,
        primary_col: HUD_ICON_GRASS,
        accent_col: HUD_ICON_BARK,
    },
    CatalogEntry {
        name: "KUM",
        short: "KUM",
        subtitle: "1650 KG/M3",
        kind: CatalogKind::Block(material::SAND),
        role: ItemRole::Standard,
        category: CatalogCategory::Blocks,
        primary_col: HUD_ICON_SAND,
        accent_col: HUD_ICON_WOOD,
    },
    CatalogEntry {
        name: "KAR",
        short: "KAR",
        subtitle: "450 KG/M3",
        kind: CatalogKind::Block(material::SNOW),
        role: ItemRole::Standard,
        category: CatalogCategory::Blocks,
        primary_col: HUD_ICON_SNOW,
        accent_col: HUD_CYAN,
    },
    CatalogEntry {
        name: "BUZ BLOK",
        short: "BUZ",
        subtitle: "920 KG/M3",
        kind: CatalogKind::Block(material::PACKED_ICE),
        role: ItemRole::Standard,
        category: CatalogCategory::Blocks,
        primary_col: HUD_ICON_CRYSTAL,
        accent_col: HUD_ICON_SNOW,
    },
    CatalogEntry {
        name: "MESALE",
        short: "MESALE",
        subtitle: "SICAK ATES ISIGI",
        kind: CatalogKind::LightOrb,
        role: ItemRole::Standard,
        category: CatalogCategory::Special,
        primary_col: HUD_ICON_WOOD,
        accent_col: HUD_ICON_FLAME,
    },
    CatalogEntry {
        name: "AYNA / KROM",
        short: "AYNA",
        subtitle: "PARLAK YANSIMA",
        kind: CatalogKind::MirrorBlock,
        role: ItemRole::Standard,
        category: CatalogCategory::Special,
        primary_col: HUD_ICON_CRYSTAL,
        accent_col: HUD_WHITE,
    },
    CatalogEntry {
        name: "PRIZMA BLOK",
        short: "PRIZMA",
        subtitle: "KOZMIK KIRILMA",
        kind: CatalogKind::Block(material::PRISM),
        role: ItemRole::Standard,
        category: CatalogCategory::Special,
        primary_col: HUD_ICON_CRYSTAL,
        accent_col: HUD_CYAN,
    },
    CatalogEntry {
        name: "TAS BALTA",
        short: "BALTA",
        subtitle: "ODUN 3.0X HIZ",
        kind: CatalogKind::DestroyPhysics,
        role: ItemRole::StoneAxe,
        category: CatalogCategory::Tools,
        primary_col: HUD_ICON_STONE,
        accent_col: HUD_ICON_WOOD,
    },
    CatalogEntry {
        name: "TAS KAZMA",
        short: "KAZMA",
        subtitle: "KAYA 2.5X HIZ",
        kind: CatalogKind::DestroyPhysics,
        role: ItemRole::StonePickaxe,
        category: CatalogCategory::Tools,
        primary_col: HUD_ICON_STONE,
        accent_col: HUD_ICON_STONE_DARK,
    },
    CatalogEntry {
        name: "ORMAN MEYVESI",
        short: "MEYVE",
        subtitle: "+35 ACLIK +15 SU",
        kind: CatalogKind::DestroyPhysics,
        role: ItemRole::ConsumableFood,
        category: CatalogCategory::Consumables,
        primary_col: HUD_RED,
        accent_col: HUD_GREEN,
    },
    CatalogEntry {
        name: "AHSAP BALTA",
        short: "A.BLT",
        subtitle: "ODUN 1.8X HIZ",
        kind: CatalogKind::DestroyPhysics,
        role: ItemRole::WoodAxe,
        category: CatalogCategory::Tools,
        primary_col: HUD_ICON_WOOD,
        accent_col: HUD_ICON_BARK,
    },
    CatalogEntry {
        name: "AHSAP KAZMA",
        short: "A.KZM",
        subtitle: "KAYA 1.8X HIZ",
        kind: CatalogKind::DestroyPhysics,
        role: ItemRole::WoodPickaxe,
        category: CatalogCategory::Tools,
        primary_col: HUD_ICON_WOOD,
        accent_col: HUD_ICON_BARK,
    },
    CatalogEntry {
        name: "AHSAP KUREK",
        short: "A.KRK",
        subtitle: "GENIS KAZI 1.0M",
        kind: CatalogKind::DestroyPhysics,
        role: ItemRole::WoodShovel,
        category: CatalogCategory::Tools,
        primary_col: HUD_ICON_WOOD,
        accent_col: HUD_ICON_BARK,
    },
    CatalogEntry {
        name: "TAS KUREK",
        short: "T.KRK",
        subtitle: "GENIS KAZI 1.5M",
        kind: CatalogKind::DestroyPhysics,
        role: ItemRole::StoneShovel,
        category: CatalogCategory::Tools,
        primary_col: HUD_ICON_STONE,
        accent_col: HUD_ICON_STONE_DARK,
    },
];

/// 22×22 veya 28×28 küçük piksel-sanat eşya ikonu (blok, parlayan küre, ayna, araç veya meyve).
pub(crate) fn draw_item_icon(canvas: &mut DebugHudCanvas, x: usize, y: usize, size: usize, entry: &CatalogEntry) {
    match entry.role {
        ItemRole::WoodAxe | ItemRole::StoneAxe => {
            let is_wood = entry.role == ItemRole::WoodAxe;
            let head_col = if is_wood { HUD_ICON_WOOD } else { HUD_ICON_STONE };
            let dark_col = if is_wood { HUD_ICON_BARK } else { HUD_ICON_STONE_DARK };
            let edge_col = if is_wood { HUD_ICON_YELLOW } else { HUD_WHITE };
            // Çapraz ahşap sap + üst-sağda geniş balta ağzı
            for i in 3..(size.saturating_sub(3)) {
                let px = x + i;
                let py = y + size - 1 - i;
                canvas.fill_rect(px, py.saturating_sub(1), 2, 2, HUD_ICON_BARK);
            }
            let head_w = (size * 5 / 11).max(6);
            let head_h = (size * 4 / 9).max(6);
            let hx = x + size.saturating_sub(head_w + 2);
            let hy = y + 2;
            canvas.fill_rect(hx, hy, head_w, head_h, head_col);
            canvas.fill_rect(hx, hy + head_h - 2, head_w.saturating_sub(2), 2, dark_col);
            canvas.fill_rect(hx + head_w - 2, hy + 1, 2, head_h.saturating_sub(2), edge_col);
            canvas.draw_rect_border(hx, hy, head_w, head_h, 1, dark_col);
            return;
        }
        ItemRole::WoodPickaxe | ItemRole::StonePickaxe => {
            let is_wood = entry.role == ItemRole::WoodPickaxe;
            let head_col = if is_wood { HUD_ICON_WOOD } else { HUD_ICON_STONE };
            let dark_col = if is_wood { HUD_ICON_BARK } else { HUD_ICON_STONE_DARK };
            let edge_col = if is_wood { HUD_ICON_YELLOW } else { HUD_WHITE };
            // Çapraz ahşap sap + üstte kavisli kazma başı
            for i in 3..(size.saturating_sub(4)) {
                let px = x + i;
                let py = y + size - 1 - i;
                canvas.fill_rect(px, py.saturating_sub(1), 2, 2, HUD_ICON_BARK);
            }
            let top_w = size.saturating_sub(6).max(8);
            canvas.fill_rect(x + 3, y + 3, top_w, 3, head_col);
            canvas.fill_rect(x + size.saturating_sub(6), y + 3, 3, top_w, head_col);
            canvas.fill_rect(x + 2, y + 5, 3, 3, dark_col);
            canvas.fill_rect(x + size.saturating_sub(8), y + size.saturating_sub(5), 3, 3, dark_col);
            canvas.fill_rect(x + 5, y + 3, top_w.saturating_sub(4), 1, edge_col);
            return;
        }
        ItemRole::WoodShovel | ItemRole::StoneShovel => {
            let is_wood = entry.role == ItemRole::WoodShovel;
            let head_col = if is_wood { HUD_ICON_WOOD } else { HUD_ICON_STONE };
            let dark_col = if is_wood { HUD_ICON_BARK } else { HUD_ICON_STONE_DARK };
            let edge_col = if is_wood { HUD_ICON_YELLOW } else { HUD_WHITE };
            // Çapraz ahşap sap (sol-alttan orta-sağa)
            let stick_end = (size * 62 / 100).max(8);
            for i in 3..stick_end {
                let px = x + i;
                let py = y + size - 1 - i;
                canvas.fill_rect(px, py.saturating_sub(1), 2, 2, HUD_ICON_BARK);
            }
            // Geniş yuvarlatılmış kürek kepçesi (sağ-üstte)
            let sw = (size * 42 / 100).max(7);
            let sh = (size * 42 / 100).max(7);
            let sx = x + size.saturating_sub(sw + 2);
            let sy = y + 2;
            canvas.fill_rect(sx, sy + 1, sw, sh.saturating_sub(1), head_col);
            canvas.fill_rect(sx + 1, sy, sw.saturating_sub(2), 2, edge_col);
            canvas.fill_rect(sx + sw - 2, sy + 2, 2, sh.saturating_sub(3), dark_col);
            canvas.fill_rect(sx + 1, sy + sh - 1, sw.saturating_sub(2), 1, dark_col);
            return;
        }
        ItemRole::ConsumableFood => {
            // Orman meyvesi salkımı: üstte yeşil yaprak + 3 kırmızı meyve + beyaz parlama
            let mid = size / 2;
            canvas.fill_rect(x + mid - 4, y + 3, 8, 3, HUD_GREEN);
            canvas.fill_rect(x + mid - 1, y + 2, 2, 3, HUD_ICON_GRASS);
            let r = (size as f32 * 0.22).max(3.0);
            let centers = [
                (x as f32 + size as f32 * 0.36, y as f32 + size as f32 * 0.56),
                (x as f32 + size as f32 * 0.64, y as f32 + size as f32 * 0.56),
                (x as f32 + size as f32 * 0.50, y as f32 + size as f32 * 0.72),
            ];
            for &(cx, cy) in &centers {
                for py in y..(y + size) {
                    for px in x..(x + size) {
                        let dx = px as f32 + 0.5 - cx;
                        let dy = py as f32 + 0.5 - cy;
                        let d2 = dx * dx + dy * dy;
                        if d2 <= r * r {
                            canvas.set_pixel(px, py, HUD_RED);
                        }
                    }
                }
                let sx = (cx - r * 0.35).round().max(x as f32) as usize;
                let sy = (cy - r * 0.35).round().max(y as f32) as usize;
                canvas.set_pixel(sx, sy, HUD_WHITE);
            }
            return;
        }
        ItemRole::Standard => {}
    }
    match entry.kind {
        CatalogKind::LightOrb => {
            // Minecraft tarzı Meşale ikonu: dikey ahşap çubuk + üstte sıcak alev başı
            let cx = x + size / 2;
            let stick_w = (size / 5).max(3);
            let sx = cx.saturating_sub(stick_w / 2);
            let stick_top = y + (size * 42 / 100);
            let stick_h = (y + size - 2).saturating_sub(stick_top);
            // Ahşap gövde + kenar gölgesi
            canvas.fill_rect(sx, stick_top, stick_w, stick_h, HUD_ICON_WOOD);
            canvas.fill_rect(sx + stick_w - 1, stick_top, 1, stick_h, HUD_ICON_BARK);
            // Kömürleşmiş boyun
            canvas.fill_rect(sx, stick_top, stick_w, 2, HUD_ICON_BASALT);
            // Alev başı (turuncu dış + sarı orta + beyaz çekirdek)
            let fw = (stick_w + 4).min(size - 4);
            let fx = cx.saturating_sub(fw / 2);
            let fy = stick_top.saturating_sub(fw.min(stick_top - y));
            canvas.fill_rect(fx, fy + 1, fw, fw.saturating_sub(1), HUD_ICON_FLAME);
            if fw >= 5 {
                canvas.fill_rect(fx + 1, fy + 2, fw - 2, fw - 3, HUD_ICON_YELLOW);
            }
            if fw >= 7 {
                canvas.fill_rect(fx + 2, fy + 3, fw - 4, fw - 5, HUD_WHITE);
            }
            canvas.set_pixel(cx, fy, HUD_ICON_YELLOW);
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

