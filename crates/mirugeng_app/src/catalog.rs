//! Envanter eşya tanımları ve 2B piksel-sanat ikon çizimleri.

use mirugeng_render::hud::{
    DebugHudCanvas, HUD_CYAN, HUD_GOLD, HUD_GREEN, HUD_ICON_BARK, HUD_ICON_BASALT,
    HUD_ICON_CRYSTAL, HUD_ICON_FLAME, HUD_ICON_GRASS, HUD_ICON_SAND, HUD_ICON_SNOW,
    HUD_ICON_STEEL, HUD_ICON_STONE, HUD_ICON_STONE_DARK, HUD_ICON_WOOD, HUD_ICON_YELLOW,
    HUD_INPUT_BG, HUD_WHITE,
};
use mirugeng_voxel::material;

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

/// 22×22 veya 28×28 küçük piksel-sanat eşya ikonu (blok, parlayan küre, ayna veya araç).
pub(crate) fn draw_item_icon(canvas: &mut DebugHudCanvas, x: usize, y: usize, size: usize, entry: &CatalogEntry) {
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

