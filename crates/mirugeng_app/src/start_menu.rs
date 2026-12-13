//! Başlangıç menüsü (New Game / Load Game) ve Gezegen İniş Seçimi arayüzü.

use glam::Vec3;
use mirugeng_render::hud::HUD_BTN_HOVER;
use mirugeng_render::{
    DebugHudCanvas, HUD_BG, HUD_BORDER, HUD_CYAN, HUD_GOLD, HUD_GREEN, HUD_HEADER, HUD_HEIGHT,
    HUD_INPUT_BG, HUD_MUTED, HUD_RED, HUD_WHITE, HUD_WIDTH,
};
use mirugeng_voxel::biome_gen::classify_biome;
use mirugeng_voxel::greedy_mesher::sample_planet_climate;
use mirugeng_voxel::{sample_landscape_height_m, LANDSCAPE_WATER_Y_M};

use crate::ui_menu::draw_world_map_2d;
use crate::weather::biome_label;
use crate::world_save::SavedWorld;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartScreen {
    Home,
    NewWorld,
    LoadWorld,
    LandingSelect,
    Loading,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NewWorldField {
    Name,
    Seed,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LandingHit {
    MapUv(f32, f32),
    Confirm,
    Back,
}

fn hud_local(px: f32, py: f32, ext_w: u32, ext_h: u32) -> (i32, i32) {
    let ox = (ext_w as i32 - HUD_WIDTH as i32) / 2;
    let oy = (ext_h as i32 - HUD_HEIGHT as i32) / 2;
    (px as i32 - ox, py as i32 - oy)
}

pub fn start_menu_hit_test(
    screen: StartScreen,
    px: f32,
    py: f32,
    ext_w: u32,
    ext_h: u32,
    save_count: usize,
) -> Option<usize> {
    let (lx, ly) = hud_local(px, py, ext_w, ext_h);
    if !(24..488).contains(&lx) {
        return None;
    }
    match screen {
        StartScreen::Home => {
            let ys = [128, 180, 232, 284, 336];
            for (i, &y0) in ys.iter().enumerate() {
                if ly >= y0 && ly < y0 + 44 {
                    return Some(i);
                }
            }
            None
        }
        StartScreen::NewWorld => {
            let rects = [
                (68, 34),  // 0: Dünya adı
                (122, 34), // 1: Seed
                (162, 30), // 2: Rastgele seed
                (200, 32), // 3: Boyut (km)
                (238, 32), // 4: Deniz oranı
                (276, 32), // 5: Biyom modu
                (314, 32), // 6: Dağ şiddeti
                (356, 42), // 7: Dünyayı oluştur
                (406, 36), // 8: Geri
            ];
            for (i, &(y0, h)) in rects.iter().enumerate() {
                if ly >= y0 && ly < y0 + h {
                    return Some(i);
                }
            }
            None
        }
        StartScreen::LoadWorld => {
            let shown = save_count.min(6);
            for i in 0..shown {
                let y0 = 76 + i as i32 * 52;
                if ly >= y0 && ly < y0 + 42 {
                    return Some(i);
                }
            }
            if (406..444).contains(&ly) {
                return Some(6);
            }
            None
        }
        StartScreen::LandingSelect | StartScreen::Loading => None,
    }
}

pub fn landing_hit_test(px: f32, py: f32, ext_w: u32, ext_h: u32) -> Option<LandingHit> {
    let (lx, ly) = hud_local(px, py, ext_w, ext_h);
    // Harita dikdörtgeni: map_x0=16, map_y0=40, map_w=480, map_h=240
    if (16..496).contains(&lx) && (40..280).contains(&ly) {
        let u = (lx - 16) as f32 / 480.0;
        let v = (ly - 40) as f32 / 240.0;
        return Some(LandingHit::MapUv(u, v));
    }
    if (24..340).contains(&lx) && (434..476).contains(&ly) {
        return Some(LandingHit::Confirm);
    }
    if (352..488).contains(&lx) && (434..476).contains(&ly) {
        return Some(LandingHit::Back);
    }
    None
}

fn draw_dice_icon(canvas: &mut DebugHudCanvas, x0: usize, y0: usize, hovered: bool) {
    // 20x20 piksel zar ikonu (beyaz-fildişi yüz, koyu/altın kenar, 5 nokta)
    let face = if hovered { HUD_GOLD } else { HUD_WHITE };
    canvas.fill_rect(x0, y0, 20, 20, HUD_BORDER);
    canvas.fill_rect(x0 + 2, y0 + 2, 16, 16, face);
    // Köşe gölgesi
    canvas.fill_rect(x0 + 16, y0 + 2, 2, 16, HUD_MUTED);
    canvas.fill_rect(x0 + 2, y0 + 16, 16, 2, HUD_MUTED);
    // 5 zar noktası (pips)
    for &(px, py) in &[(4, 4), (12, 4), (8, 8), (4, 12), (12, 12)] {
        canvas.fill_rect(x0 + px, y0 + py, 3, 3, HUD_BG);
    }
}

pub fn draw_start_home(
    canvas: &mut DebugHudCanvas,
    hovered_idx: Option<usize>,
    save_count: usize,
) {
    canvas.clear();
    canvas.fill_rect(0, 0, HUD_WIDTH, HUD_HEIGHT, HUD_BG);
    canvas.fill_rect(0, 0, HUD_WIDTH, 114, HUD_HEADER);
    canvas.draw_rect_border(0, 0, HUD_WIDTH, HUD_HEIGHT, 2, HUD_BORDER);
    canvas.fill_rect(24, 113, HUD_WIDTH - 48, 2, HUD_BORDER);

    // Köşe süsleri
    canvas.fill_rect(6, 6, 14, 2, HUD_CYAN);
    canvas.fill_rect(6, 6, 2, 14, HUD_CYAN);
    canvas.fill_rect(HUD_WIDTH - 20, 6, 14, 2, HUD_CYAN);
    canvas.fill_rect(HUD_WIDTH - 8, 6, 2, 14, HUD_CYAN);

    canvas.draw_text_at(154, 30, "MIRUGENG", HUD_GOLD, 3);
    canvas.draw_text_at(104, 78, "MIKRO-VOKSEL GEZEGEN MOTORU", HUD_CYAN, 1);

    let save_badge = if save_count == 0 {
        "BOS".to_string()
    } else {
        format!("{save_count} KAYIT")
    };
    let btns: [(&str, Option<(&str, u8)>, u8, i32); 5] = [
        ("YENI DUNYA (NEW GAME)", Some(("OLUSTUR", HUD_GREEN)), HUD_GREEN, 128),
        ("    RASTGELE DUNYA", Some(("ZAR / HIZLI", HUD_GOLD)), HUD_GOLD, 180),
        ("KAYITLI DUNYA (LOAD)", Some((&save_badge, HUD_CYAN)), HUD_WHITE, 232),
        ("SU TEST SAHNESI", Some(("SELALE+SUALTI", HUD_CYAN)), HUD_CYAN, 284),
        ("OYUNDAN CIK", None, HUD_RED, 336),
    ];

    for (i, &(label, val, col, y0)) in btns.iter().enumerate() {
        canvas.draw_button(24, y0 as usize, 464, 44, label, val, hovered_idx == Some(i), col);
        if i == 1 {
            draw_dice_icon(canvas, 34, y0 as usize + 12, hovered_idx == Some(i));
        }
    }

    canvas.fill_rect(24, 428, 464, 1, HUD_BORDER);
    canvas.draw_text_at(48, 444, "FARE ILE SEC VEYA 1..4 / R (RASTGELE) TUSLA", HUD_MUTED, 1);
}

#[allow(clippy::too_many_arguments)]
pub fn draw_new_world_menu(
    canvas: &mut DebugHudCanvas,
    name_buf: &str,
    seed_buf: &str,
    cfg: mirugeng_voxel::WorldGenConfig,
    active_field: NewWorldField,
    hovered_idx: Option<usize>,
) {
    canvas.draw_panel_frame("YENI DUNYA OLUSTUR", Some("BOYUT, DENIZ, BIYOM VE DAG AYARLARI"));

    // 0: Dünya Adı kutusu
    canvas.draw_text_at(24, 54, "DUNYA ADI:", HUD_MUTED, 1);
    let name_focused = active_field == NewWorldField::Name;
    let name_bg = if hovered_idx == Some(0) { HUD_BTN_HOVER } else { HUD_INPUT_BG };
    canvas.fill_rect(24, 68, 464, 34, name_bg);
    canvas.draw_rect_border(
        24,
        68,
        464,
        34,
        2,
        if name_focused { HUD_CYAN } else { HUD_BORDER },
    );
    let name_disp = if name_focused {
        format!("{name_buf}_")
    } else {
        name_buf.to_string()
    };
    canvas.draw_text_at(36, 78, &name_disp, HUD_WHITE, 2);

    // 1: Seed kutusu
    canvas.draw_text_at(24, 108, "SEED (BOS = RASTGELE):", HUD_MUTED, 1);
    let seed_focused = active_field == NewWorldField::Seed;
    let seed_bg = if hovered_idx == Some(1) { HUD_BTN_HOVER } else { HUD_INPUT_BG };
    canvas.fill_rect(24, 122, 464, 34, seed_bg);
    canvas.draw_rect_border(
        24,
        122,
        464,
        34,
        2,
        if seed_focused { HUD_CYAN } else { HUD_BORDER },
    );
    let seed_disp = if seed_focused {
        format!("{seed_buf}_")
    } else if seed_buf.is_empty() {
        "(RASTGELE)".to_string()
    } else {
        seed_buf.to_string()
    };
    canvas.draw_text_at(
        36,
        132,
        &seed_disp,
        if seed_buf.is_empty() && !seed_focused { HUD_GOLD } else { HUD_WHITE },
        2,
    );

    canvas.draw_button(
        24,
        162,
        464,
        30,
        "RASTGELE SEED URET",
        None,
        hovered_idx == Some(2),
        HUD_GOLD,
    );
    canvas.draw_button(
        24,
        200,
        464,
        32,
        "DUNYA BOYUTU",
        Some((cfg.size_label(), HUD_CYAN)),
        hovered_idx == Some(3),
        HUD_WHITE,
    );
    canvas.draw_button(
        24,
        238,
        464,
        32,
        "DENIZ ORANI",
        Some((cfg.sea_label(), HUD_CYAN)),
        hovered_idx == Some(4),
        HUD_WHITE,
    );
    canvas.draw_button(
        24,
        276,
        464,
        32,
        "BIYOM MODU",
        Some((cfg.biome_label(), HUD_GREEN)),
        hovered_idx == Some(5),
        HUD_WHITE,
    );
    canvas.draw_button(
        24,
        314,
        464,
        32,
        "DAG SIDDETI",
        Some((cfg.mountain_label(), HUD_GOLD)),
        hovered_idx == Some(6),
        HUD_WHITE,
    );
    canvas.draw_button(
        24,
        356,
        464,
        42,
        "DUNYAYI OLUSTUR ->",
        Some(("INIS SEC", HUD_CYAN)),
        hovered_idx == Some(7),
        HUD_GREEN,
    );
    canvas.draw_button(
        24,
        406,
        464,
        36,
        "<< GERI",
        None,
        hovered_idx == Some(8),
        HUD_MUTED,
    );

    canvas.fill_rect(24, 446, 464, 1, HUD_BORDER);
    canvas.draw_text_at(
        48,
        454,
        "YAZMAK ICIN KUTUYA TIKLA | TAB: ALAN DEGISTIR | ENTER: OLUSTUR",
        HUD_MUTED,
        1,
    );
}

pub fn draw_load_world_menu(
    canvas: &mut DebugHudCanvas,
    saves: &[SavedWorld],
    hovered_idx: Option<usize>,
) {
    canvas.draw_panel_frame("KAYITLI DUNYALAR", Some("KAYIT SECIP KALDIGINDAN DEVAM ET"));

    if saves.is_empty() {
        canvas.draw_text_at(118, 210, "HENUZ KAYITLI DUNYA YOK", HUD_MUTED, 2);
    } else {
        for (i, w) in saves.iter().take(6).enumerate() {
            let y0 = 76 + i * 52;
            let badge = format!("SEED:{}", w.seed);
            let title = if w.name.len() > 20 {
                format!("{}...", &w.name[..17])
            } else {
                w.name.clone()
            };
            canvas.draw_button(
                24,
                y0,
                464,
                42,
                &title,
                Some((&badge, HUD_CYAN)),
                hovered_idx == Some(i),
                HUD_GREEN,
            );
        }
    }

    canvas.draw_button(
        24,
        406,
        464,
        38,
        "<< GERI",
        None,
        hovered_idx == Some(6),
        HUD_MUTED,
    );
}

pub fn draw_landing_selector(
    canvas: &mut DebugHudCanvas,
    seed: u64,
    target_wx: f32,
    target_wz: f32,
    layer: u8,
    hovered: Option<LandingHit>,
) {
    let target_pos = Vec3::new(target_wx, LANDSCAPE_WATER_Y_M, target_wz);
    draw_world_map_2d(canvas, seed, target_pos, layer, false, false);

    // Alt kontrol alanını iniş seçimi için temizle ve özelleştir
    canvas.fill_rect(12, 392, 488, 108, HUD_BG);
    let h_m = sample_landscape_height_m(target_wx, target_wz, seed);
    let (abs_lat, temp, moist, _) = sample_planet_climate(target_wx, target_wz, h_m, seed);
    let biome = biome_label(classify_biome(abs_lat, temp, moist));
    let info = if h_m < LANDSCAPE_WATER_Y_M {
        format!("HEDEF: {}  SU ALTI ({:.0}M) - KARA SECIN", biome, h_m)
    } else {
        format!(
            "HEDEF: {}  RAKIM:{:.0}M  ({:.0}, {:.0})",
            biome,
            h_m - LANDSCAPE_WATER_Y_M,
            target_wx,
            target_wz
        )
    };
    let info_col = if h_m < LANDSCAPE_WATER_Y_M {
        HUD_GOLD
    } else {
        HUD_GREEN
    };
    canvas.draw_text_at(18, 404, &info, info_col, 1);
    canvas.draw_text_at(
        18,
        418,
        "HARITAYA TIKLAYIP INIS NOKTASI SEC | 1-4: HARITA KATMANI",
        HUD_WHITE,
        1,
    );

    canvas.draw_button(
        24,
        434,
        316,
        42,
        "BURAYA IN VE BASLA",
        Some(("ENTER", HUD_GREEN)),
        hovered == Some(LandingHit::Confirm),
        HUD_GREEN,
    );
    canvas.draw_button(
        352,
        434,
        136,
        42,
        "<< GERI",
        None,
        hovered == Some(LandingHit::Back),
        HUD_WHITE,
    );
}

/// Minecraft tarzı genişleyen 7×7 chunk mozaiği ve ilerleme çubuğuna sahip asenkron yükleme ekranı.
pub fn draw_loading_screen(
    canvas: &mut DebugHudCanvas,
    world_name: &str,
    seed: u64,
    stage: u8,
    done: u32,
    total: u32,
) {
    canvas.clear();
    canvas.fill_rect(0, 0, HUD_WIDTH, HUD_HEIGHT, HUD_BG);
    canvas.draw_rect_border(0, 0, HUD_WIDTH, HUD_HEIGHT, 1, HUD_BORDER);
    canvas.fill_rect(1, 1, HUD_WIDTH - 2, 42, HUD_HEADER);

    canvas.draw_text_at(118, 13, "DUNYA OLUSTURULUYOR", HUD_GOLD, 2);

    let sub = format!("{}  |  TOHUM: {}", world_name, seed);
    let sub_x = ((HUD_WIDTH as i32 - (sub.len() as i32 * 6)) / 2).max(16) as usize;
    canvas.draw_text_at(sub_x, 54, &sub, HUD_CYAN, 1);

    // 0.0..1.0 toplam ilerleme (Aşama 0: Atlas 0..20%, Aşama 1: Konum 20..30%, Aşama 2: Chunk 30..100%)
    let frac = match stage {
        0 => 0.12f32,
        1 => 0.25f32,
        _ => {
            let t = total.max(1) as f32;
            (0.30 + 0.70 * (done.min(total) as f32 / t)).clamp(0.30, 1.0)
        }
    };
    let pct = (frac * 100.0).round() as u32;

    // 7×7 merkezden dışa genişleyen Minecraft chunk haritası mozaiği (49 kare)
    const GRID: i32 = 7;
    const CELL: usize = 22;
    const GAP: usize = 4;
    let grid_px = GRID as usize * CELL + (GRID as usize - 1) * GAP;
    let gx0 = (HUD_WIDTH - grid_px) / 2;
    let gy0 = 92usize;

    // Kareleri merkeze olan Chebyshev+Manhattan mesafesine göre sırala (spiral açılış hissi)
    let mut cells: [(i32, i32, i32); 49] = [(0, 0, 0); 49];
    let mut idx = 0usize;
    for gy in 0..GRID {
        for gx in 0..GRID {
            let dx = (gx - 3).abs();
            let dy = (gy - 3).abs();
            let ring = dx.max(dy) * 10 + (dx + dy);
            cells[idx] = (ring, gx, gy);
            idx += 1;
        }
    }
    cells.sort_by_key(|c| (c.0, c.2, c.1));

    let lit_count = ((frac * 49.0).ceil() as usize).clamp(1, 49);
    for (order, &(_ring, gx, gy)) in cells.iter().enumerate() {
        let px = gx0 + gx as usize * (CELL + GAP);
        let py = gy0 + gy as usize * (CELL + GAP);
        let col = if order + 3 < lit_count {
            HUD_GREEN
        } else if order < lit_count {
            HUD_GOLD
        } else {
            HUD_INPUT_BG
        };
        canvas.fill_rect(px, py, CELL, CELL, col);
        canvas.draw_rect_border(px, py, CELL, CELL, 1, HUD_BORDER);
    }

    let stage_text = match stage {
        0 => "1/3  GEZEGEN ATLASI & IKLIM HESAPLANIYOR...",
        1 => "2/3  BASLANGIC KONUMU & BIYOM SECILIYOR...",
        _ => "3/3  ARAZI CHUNK'LARI URETILIYOR...",
    };
    let st_x = ((HUD_WIDTH as i32 - (stage_text.len() as i32 * 6)) / 2).max(16) as usize;
    canvas.draw_text_at(st_x, 304, stage_text, HUD_WHITE, 1);

    // Yatay ilerleme çubuğu
    let bar_x = 56usize;
    let bar_y = 328usize;
    let bar_w = HUD_WIDTH - 112;
    let bar_h = 24usize;
    canvas.fill_rect(bar_x, bar_y, bar_w, bar_h, HUD_INPUT_BG);
    let fill_w = ((bar_w - 4) as f32 * frac).round() as usize;
    if fill_w > 0 {
        canvas.fill_rect(bar_x + 2, bar_y + 2, fill_w, bar_h - 4, HUD_GREEN);
    }
    canvas.draw_rect_border(bar_x, bar_y, bar_w, bar_h, 1, HUD_BORDER);

    let pct_str = if stage >= 2 && total > 0 {
        format!("%{}  ({} / {} CHUNK)", pct, done.min(total), total)
    } else {
        format!("%{}", pct)
    };
    let px_t = ((HUD_WIDTH as i32 - (pct_str.len() as i32 * 12)) / 2).max(16) as usize;
    canvas.draw_text_at(px_t, 368, &pct_str, HUD_GOLD, 2);

    canvas.draw_text_at(
        82,
        420,
        "CEVRE CHUNK'LAR OYUN ACILINCA ARKA PLANDA AKMAYA DEVAM EDER",
        HUD_MUTED,
        1,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_draw_loading_screen_renders_progress_stages() {
        let mut canvas = DebugHudCanvas::new();
        for (stage, done, total) in [(0u8, 0u32, 0u32), (1, 0, 25), (2, 12, 25), (2, 25, 25)] {
            draw_loading_screen(&mut canvas, "TEST-DUNYA", 123456789, stage, done, total);
            assert!(
                canvas.as_bytes().iter().any(|&b| b != 0),
                "Yukleme ekrani stage={stage} icin bos olmamali"
            );
        }
    }
}
