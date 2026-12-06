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
            let ys = [148, 212, 276];
            for (i, &y0) in ys.iter().enumerate() {
                if ly >= y0 && ly < y0 + 46 {
                    return Some(i);
                }
            }
            None
        }
        StartScreen::NewWorld => {
            let rects = [(94, 42), (166, 42), (226, 38), (292, 46), (354, 40)];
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
            if ly >= 406 && ly < 444 {
                return Some(6);
            }
            None
        }
        StartScreen::LandingSelect => None,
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
    let btns: [(&str, Option<(&str, u8)>, u8, i32); 3] = [
        ("YENI DUNYA (NEW GAME)", Some(("OLUSTUR", HUD_GREEN)), HUD_GREEN, 148),
        ("KAYITLI DUNYA (LOAD)", Some((&save_badge, HUD_CYAN)), HUD_WHITE, 212),
        ("OYUNDAN CIK", None, HUD_RED, 276),
    ];

    for (i, &(label, val, col, y0)) in btns.iter().enumerate() {
        canvas.draw_button(24, y0 as usize, 464, 46, label, val, hovered_idx == Some(i), col);
    }

    canvas.fill_rect(24, 428, 464, 1, HUD_BORDER);
    canvas.draw_text_at(82, 444, "FARE ILE SEC VEYA 1 / 2 TUSUNA BAS", HUD_MUTED, 1);
}

#[allow(clippy::too_many_arguments)]
pub fn draw_new_world_menu(
    canvas: &mut DebugHudCanvas,
    name_buf: &str,
    seed_buf: &str,
    active_field: NewWorldField,
    hovered_idx: Option<usize>,
) {
    canvas.draw_panel_frame("YENI DUNYA OLUSTUR", Some("GEZEGEN ADI VE TOHUM BELIRLE"));

    // 0: Dünya Adı kutusu
    canvas.draw_text_at(24, 76, "DUNYA ADI:", HUD_MUTED, 1);
    let name_focused = active_field == NewWorldField::Name;
    let name_bg = if hovered_idx == Some(0) { HUD_BTN_HOVER } else { HUD_INPUT_BG };
    canvas.fill_rect(24, 94, 464, 42, name_bg);
    canvas.draw_rect_border(
        24,
        94,
        464,
        42,
        2,
        if name_focused { HUD_CYAN } else { HUD_BORDER },
    );
    let name_disp = if name_focused {
        format!("{name_buf}_")
    } else {
        name_buf.to_string()
    };
    canvas.draw_text_at(38, 107, &name_disp, HUD_WHITE, 2);

    // 1: Seed kutusu
    canvas.draw_text_at(24, 148, "SEED (BOS = RASTGELE):", HUD_MUTED, 1);
    let seed_focused = active_field == NewWorldField::Seed;
    let seed_bg = if hovered_idx == Some(1) { HUD_BTN_HOVER } else { HUD_INPUT_BG };
    canvas.fill_rect(24, 166, 464, 42, seed_bg);
    canvas.draw_rect_border(
        24,
        166,
        464,
        42,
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
        38,
        179,
        &seed_disp,
        if seed_buf.is_empty() && !seed_focused { HUD_GOLD } else { HUD_WHITE },
        2,
    );

    canvas.draw_button(
        24,
        226,
        464,
        38,
        "RASTGELE SEED URET",
        None,
        hovered_idx == Some(2),
        HUD_GOLD,
    );
    canvas.draw_button(
        24,
        292,
        464,
        46,
        "DUNYAYI OLUSTUR ->",
        Some(("INIS SEC", HUD_CYAN)),
        hovered_idx == Some(3),
        HUD_GREEN,
    );
    canvas.draw_button(
        24,
        354,
        464,
        40,
        "<< GERI",
        None,
        hovered_idx == Some(4),
        HUD_MUTED,
    );

    canvas.fill_rect(24, 428, 464, 1, HUD_BORDER);
    canvas.draw_text_at(
        48,
        444,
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
