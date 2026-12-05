//! `Esc` Ayarlar Menüsü ve Debug HUD çizim modülü.

use glam::Vec3;
use mirugeng_render::hud::HUD_SHADOW;
use mirugeng_render::{
    DebugHudCanvas, MeshFrameStats, HUD_BG, HUD_BORDER, HUD_GOLD, HUD_GREEN, HUD_HEIGHT, HUD_RED,
    HUD_WHITE, HUD_WIDTH, MAP_DEEP_OCEAN, MAP_DESERT, MAP_FAULT_ORANGE, MAP_FAULT_RED, MAP_GRID,
    MAP_MOUNTAIN, MAP_PLATE_CONT, MAP_PLATE_OCEAN, MAP_POLAR_SNOW, MAP_RAINFOREST, MAP_RED_CANYON,
    MAP_RIFT_CYAN, MAP_SAVANNA, MAP_SEA_ICE, MAP_SHALLOW_OCEAN, MAP_TAIGA, MAP_TEMPERATE,
    MAP_TROPICAL_REEF, MAP_TUNDRA,
};
use mirugeng_voxel::{
    get_or_build_atlas, material, MicroRaycastHit, ATLAS_H, ATLAS_W, LANDSCAPE_WATER_Y_M,
};

pub struct MenuViewState<'a> {
    pub page: u8,
    pub lod_quality: u8,
    pub cloud_mode: u32,
    pub shadows_enabled: bool,
    pub fps_cap: u32,
    pub auto_sun: bool,
    pub sun_phase: &'a str,
    pub wireframe: bool,
    pub frustum_frozen: bool,
    pub show_hud: bool,
    pub ssr_enabled: bool,
    pub debug_lod_colors: bool,
    pub view_mode: u8,
    pub fly_mode: bool,
    pub hovered_idx: Option<usize>,
}

pub struct HudViewState<'a> {
    pub seed: u64,
    pub fps: f32,
    pub fps_cap: u32,
    pub frame_ms: f32,
    pub extent_w: u32,
    pub extent_h: u32,
    pub pos: Vec3,
    pub mode_label: &'a str,
    pub stats: MeshFrameStats,
    pub stream_loaded: usize,
    pub stream_pending: usize,
    pub frustum_frozen: bool,
    pub cloud_mode: u32,
    pub shadows_enabled: bool,
    pub wireframe: bool,
    pub cursor_locked: bool,
    pub greedy_ratio: f32,
    #[allow(dead_code)]
    pub total_naive_quads: u64,
    #[allow(dead_code)]
    pub total_greedy_quads: u64,
    pub vram_mb: f32,
    pub hit: Option<MicroRaycastHit>,
    pub total_edited_voxels: usize,
    pub selected_mat_idx: usize,
    pub brush_radius_m: f32,
    pub holding_cluster: bool,
    pub build_name: &'a str,
    pub weather_label: &'a str,
    pub biome_label: &'a str,
    pub discovery_label: Option<&'a str>,
}

pub fn menu_hit_test(px: f32, py: f32, ext_w: u32, ext_h: u32) -> Option<usize> {
    let ox = (ext_w as i32 - HUD_WIDTH as i32) / 2;
    let oy = (ext_h as i32 - HUD_HEIGHT as i32) / 2;
    let lx = px as i32 - ox;
    let ly = py as i32 - oy;
    if !(24..488).contains(&lx) {
        return None;
    }
    for i in 0..10usize {
        let y0 = 60 + i as i32 * 35;
        if ly >= y0 && ly < y0 + 31 {
            return Some(i);
        }
    }
    None
}

pub fn draw_pause_menu(canvas: &mut DebugHudCanvas, st: &MenuViewState<'_>) {
    canvas.clear();
    canvas.fill_rect(0, 0, HUD_WIDTH, HUD_HEIGHT, HUD_BG);
    canvas.draw_rect_border(0, 0, HUD_WIDTH, HUD_HEIGHT, 2, HUD_BORDER);
    let title = if st.page == 0 {
        "MIRUGENG AYARLAR"
    } else {
        "MOTOR & DENEYSEL"
    };
    canvas.draw_text_at(134, 20, title, HUD_GOLD, 2);
    canvas.fill_rect(24, 48, 464, 2, HUD_BORDER);

    let on_off = |b: bool, on_col: u8, off_col: u8| -> (&'static str, u8) {
        if b {
            ("ACIK", on_col)
        } else {
            ("KAPALI", off_col)
        }
    };

    if st.page == 0 {
        let cld_val = match st.cloud_mode {
            2 => ("ULTRA", HUD_GREEN),
            1 => ("MED", HUD_GOLD),
            _ => ("KAPALI", HUD_RED),
        };
        let csm_val = on_off(st.shadows_enabled, HUD_GREEN, HUD_RED);
        let fps_str = match st.fps_cap {
            60 => "60 FPS",
            120 => "120 FPS",
            _ => "SINIRSIZ",
        };
        let fps_val = (fps_str, if st.fps_cap == 60 { HUD_GREEN } else { HUD_GOLD });
        let auto_val = on_off(st.auto_sun, HUD_GREEN, HUD_WHITE);
        let sun_val = (st.sun_phase, HUD_GOLD);
        let lod_val = match st.lod_quality {
            0 => ("KISA (4.1KM)", HUD_WHITE),
            1 => ("ORTA (6.1KM)", HUD_GOLD),
            2 => ("YUKSEK (12.3KM)", HUD_GREEN),
            _ => ("ULTRA (24.6KM)", HUD_GREEN),
        };
        let hud_val = on_off(st.show_hud, HUD_GREEN, HUD_RED);

        let items: [(&str, Option<(&str, u8)>, u8); 10] = [
            ("DEVAM ET (ESC)", None, HUD_GREEN),
            ("LOD KALITESI", Some(lod_val), HUD_WHITE),
            ("BULUTLAR", Some(cld_val), HUD_WHITE),
            ("GOLGELER (CSM)", Some(csm_val), HUD_WHITE),
            ("FPS KILIDI", Some(fps_val), HUD_WHITE),
            ("GUN/GECE DONGUSU", Some(auto_val), HUD_WHITE),
            ("ZAMAN / GUNES", Some(sun_val), HUD_WHITE),
            ("MOTOR & DENEYSEL >>", Some(("AC", HUD_GOLD)), HUD_GOLD),
            ("DEBUG HUD", Some(hud_val), HUD_WHITE),
            ("OYUNDAN CIK", None, HUD_RED),
        ];

        for (i, (label, val, col)) in items.iter().enumerate() {
            let y0 = 60 + i * 35;
            let hovered = st.hovered_idx == Some(i);
            canvas.draw_button(24, y0, 464, 31, label, *val, hovered, *col);
        }
    } else {
        let ssr_val = on_off(st.ssr_enabled, HUD_GREEN, HUD_RED);
        let dbg_val = on_off(st.debug_lod_colors, HUD_GOLD, HUD_WHITE);
        let vm_val = match st.view_mode {
            1 => ("POZISYON", HUD_GOLD),
            2 => ("NORMAL RGB", HUD_GREEN),
            3 => ("VOKSEL UV", HUD_GOLD),
            4 => ("DERINLIK", HUD_WHITE),
            _ => ("NORMAL", HUD_WHITE),
        };
        let wire_val = on_off(st.wireframe, HUD_GOLD, HUD_WHITE);
        let frz_val = if st.frustum_frozen {
            ("DONDURULDU", HUD_GOLD)
        } else {
            ("NORMAL", HUD_WHITE)
        };
        let fly_val = on_off(st.fly_mode, HUD_GREEN, HUD_WHITE);

        let items: [(&str, Option<(&str, u8)>, u8); 9] = [
            ("<< ANA MENUYE DON", None, HUD_GOLD),
            ("SSR + SSGI YANSIMA", Some(ssr_val), HUD_WHITE),
            ("VOKSEL LOD DEBUG RENK", Some(dbg_val), HUD_WHITE),
            ("GORUNTU MODU", Some(vm_val), HUD_GOLD),
            ("TEL KAFES (WIRE)", Some(wire_val), HUD_WHITE),
            ("FRUSTUM CULLING", Some(frz_val), HUD_WHITE),
            ("UCUS MODU (FLY)", Some(fly_val), HUD_WHITE),
            ("HARITA / ATLAS (M)", Some(("AC", HUD_GREEN)), HUD_WHITE),
            ("DEVAM ET (ESC)", None, HUD_GREEN),
        ];

        for (i, (label, val, col)) in items.iter().enumerate() {
            let y0 = 60 + i * 35;
            let hovered = st.hovered_idx == Some(i);
            canvas.draw_button(24, y0, 464, 31, label, *val, hovered, *col);
        }
    }

    canvas.draw_text_at(24, 447, "1-6: BLOK PALETI   SCROLL: FIRCA BOYUTU   LMB/RMB: KAZI / GRAV-INSA", HUD_GOLD, 1);
    canvas.draw_text_at(24, 461, "F8: HAVA   F9: KESIF   G: SUZUL   2xSPC: UCUS   Z: ZOOM   M: HARITA   ESC", HUD_WHITE, 1);
}

pub fn draw_debug_hud(canvas: &mut DebugHudCanvas, h: &HudViewState<'_>) {
    let wire_str = if h.wireframe { "ON" } else { "OFF" };
    let lock_str = if h.cursor_locked { "LOCK" } else { "CLICK" };
    let cap_str = if h.fps_cap > 0 {
        format!("{}", h.fps_cap)
    } else {
        "MAX".to_string()
    };
    let frz_tag = if h.frustum_frozen { " [FRZ]" } else { "" };
    let cld_str = match h.cloud_mode {
        2 => "ULT",
        1 => "MED",
        _ => "OFF",
    };

    let l0 = format!(
        "MIRUGENG 0.4  S:{}  {:.0}/{} ({:.1}MS)",
        h.seed, h.fps, cap_str, h.frame_ms
    );
    let l1 = format!(
        "POS:{:+.0} {:+.0} {:+.0} {} {}",
        h.pos.x, h.pos.y, h.pos.z, h.mode_label, lock_str
    );
    let total_stream = h.stream_loaded + h.stream_pending;
    let load_pct = if total_stream == 0 {
        100
    } else {
        ((h.stream_loaded * 100) / total_stream).min(100)
    };
    let l2 = format!(
        "CHK:{} REN:{} Q:{} ({}%) {}X{}{}",
        h.stats.total_chunks,
        h.stats.rendered_chunks,
        h.stream_pending,
        load_pct,
        h.extent_w,
        h.extent_h,
        frz_tag
    );
    let vox_str = if h.stats.rendered_voxels >= 1_000_000 {
        format!("{:.1}M", h.stats.rendered_voxels as f64 / 1_000_000.0)
    } else {
        format!("{}K", h.stats.rendered_voxels / 1000)
    };
    let l3 = format!(
        "TRI:{}K VOX:{} GRD:{:.1}X {:.0}MB",
        h.stats.rendered_triangles / 1000,
        vox_str,
        h.greedy_ratio,
        h.vram_mb
    );
    let l4 = match h.hit {
        Some(hit) => format!(
            "AIM: {} ({:.1}M)  EDIT:{}",
            material::name(hit.material),
            hit.distance_m,
            h.total_edited_voxels
        ),
        None => format!("AIM: NONE  EDIT:{}", h.total_edited_voxels),
    };
    let l5 = if let Some(tp_label) = h.discovery_label {
        format!("KESIF (F9): {}", tp_label)
    } else {
        format!(
            "WTH:{} [{}] CSM:{} CLD:{} W:{}",
            h.weather_label,
            h.biome_label,
            if h.shadows_enabled { "ON" } else { "OFF" },
            cld_str,
            wire_str
        )
    };

    canvas.clear();
    canvas.draw_line(0, &l0, HUD_GOLD);
    canvas.draw_line(1, &l1, HUD_GREEN);
    canvas.draw_line(2, &l2, HUD_WHITE);
    canvas.draw_line(3, &l3, HUD_GOLD);
    canvas.draw_line(4, &l4, HUD_GOLD);
    canvas.draw_line(
        5,
        &l5,
        if h.discovery_label.is_some() {
            HUD_GREEN
        } else {
            HUD_WHITE
        },
    );

    // Aktif arac + firca boyutu cubugu (y = 116..132)
    canvas.fill_rect(6, 116, 500, 16, HUD_BG);
    let tool_line = if h.holding_cluster {
        "TOOL:GRAV-GUN [HOLD]".to_string()
    } else {
        format!("TOOL:BUILD [{}]", h.build_name)
    };
    let brush_norm = ((h.brush_radius_m - 0.125) / (5.0 - 0.125)).clamp(0.0, 1.0);
    let filled_segs = ((brush_norm * 8.0).round() as usize).clamp(1, 8);
    let mut gauge = String::with_capacity(10);
    gauge.push('[');
    for s in 0..8 {
        gauge.push(if s < filled_segs { '#' } else { '.' });
    }
    gauge.push(']');
    let brush_line = format!("BRUSH:{:.2}M {}", h.brush_radius_m, gauge);
    canvas.draw_text_at(10, 120, &tool_line, HUD_GREEN, 1);
    canvas.draw_text_at(170, 120, &brush_line, HUD_GOLD, 1);
    canvas.draw_text_at(348, 120, "LMB:CARVE RMB:GRAV/BUILD", HUD_WHITE, 1);

    // 1..6 Materyal Hotbar (y = 134..158)
    const HOTBAR_LABELS: [&str; 6] = [
        "1:STONE", "2:WOOD", "3:GRASS", "4:SAND", "5:CRYST", "6:WATER",
    ];
    for (i, label) in HOTBAR_LABELS.iter().enumerate() {
        let sx = 6 + i * 84;
        let sy = 134;
        let sw = 80;
        let sh = 24;
        let active = h.selected_mat_idx == i;
        canvas.fill_rect(sx, sy, sw, sh, if active { HUD_SHADOW } else { HUD_BG });
        canvas.draw_rect_border(sx, sy, sw, sh, 2, if active { HUD_GOLD } else { HUD_SHADOW });
        let text_col = if active { HUD_GOLD } else { HUD_WHITE };
        let tx = sx + (sw.saturating_sub(label.len() * 6)) / 2;
        canvas.draw_text_at(tx, sy + 7, label, text_col, 1);
        if active {
            canvas.fill_rect(sx + 6, sy + sh - 4, sw - 12, 2, HUD_GOLD);
        }
    }

    // Alt kontrol ipucu seridi (y = 161..174, sky_hud.frag 512x176 siniri icinde)
    canvas.fill_rect(6, 161, 500, 13, HUD_BG);
    canvas.draw_text_at(
        10,
        164,
        "1-6:PALET SCRL:FIRCA F8:HAVA F9:KESIF G:SUZUL 2xSPC:UCUS T:ZMN M:MAP ESC:MNU",
        HUD_WHITE,
        1,
    );
}

/// 2B Dünya Haritası (`M` tuşu + Başlangıç 4 Aşamalı Oluşum Sekansı):
/// `layer = 0`: Tektonik Levhalar & Fay/Deprem Hatları
/// `layer = 1`: Orojenez (Dağlar, Kanyonlar, Ovalar & Okyanus)
/// `layer = 2`: Atmosfer Rüzgarları, Yağmur Gölgesi & Sıcaklık
/// `layer = 3`: Nihai Biyomlar & Gezegen Haritası
pub fn draw_world_map_2d(
    canvas: &mut DebugHudCanvas,
    seed: u64,
    player_pos: Vec3,
    layer: u8,
    genesis_active: bool,
    pending_rebuild: bool,
) {
    let atlas = get_or_build_atlas(seed);

    canvas.clear();
    canvas.fill_rect(0, 0, HUD_WIDTH, HUD_HEIGHT, HUD_BG);
    canvas.draw_rect_border(0, 0, HUD_WIDTH, HUD_HEIGHT, 2, HUD_BORDER);

    // Başlık + Aşama/Katman + Seed
    let title = match layer {
        0 => "1/4 TEKTONIK & FAY",
        1 => "2/4 OROJENEZ & KARA",
        2 => "3/4 IKLIM & NEM",
        _ => "4/4 DUNYA BIYOMLARI",
    };
    canvas.draw_text_at(16, 14, title, HUD_GOLD, 2);
    let seed_str = format!("S:{}", seed);
    let seed_x = HUD_WIDTH.saturating_sub(seed_str.len() * 12 + 16);
    canvas.draw_text_at(seed_x, 14, &seed_str, HUD_GREEN, 2);

    // 480x240 (2:1) Gezegen Haritası (doğrudan 512x256 PlanetAtlas'tan < 2 ms örnekleme!)
    let map_x0 = 16usize;
    let map_y0 = 40usize;
    let map_w = 480usize;
    let map_h = 240usize;
    let grid_w = 240usize;
    let grid_h = 120usize;

    let mut w_total = 0.0f64;
    let mut w_water = 0.0f64;
    let mut w_polar_snow = 0.0f64;
    let mut w_forest = 0.0f64;
    let mut w_desert = 0.0f64;
    let mut w_mountain = 0.0f64;

    for gy in 0..grid_h {
        let v = (gy as f32 + 0.5) / grid_h as f32;
        let lat_rad = (v - 0.5) * std::f32::consts::PI;
        let abs_lat = lat_rad.sin().abs();
        let area_w = lat_rad.cos().max(0.05) as f64;
        let ay = ((v * ATLAS_H as f32) as usize).min(ATLAS_H - 1);

        for gx in 0..grid_w {
            let u = (gx as f32 + 0.5) / grid_w as f32;
            let ax = ((u * ATLAS_W as f32) as usize).min(ATLAS_W - 1);
            let idx = ay * ATLAS_W + ax;

            let h = atlas.elevation_m[idx];
            let up = atlas.uplift[idx];
            let can = atlas.canyon[idx];
            let temp = atlas.temperature[idx];
            let moist = atlas.moisture[idx];
            let stress = atlas.fault_stress[idx];
            let pid = atlas.plate_id[idx];

            // Biyom yüzdeleri her katmanda tutarlı hesaplanır
            let biome_code = if h < LANDSCAPE_WATER_Y_M {
                if abs_lat > 0.955 {
                    w_polar_snow += area_w;
                    MAP_SEA_ICE
                } else {
                    w_water += area_w;
                    if h > 44.0 && abs_lat < 0.34 {
                        MAP_TROPICAL_REEF
                    } else if h > 40.0 {
                        MAP_SHALLOW_OCEAN
                    } else {
                        MAP_DEEP_OCEAN
                    }
                }
            } else if temp < 0.13 {
                w_polar_snow += area_w;
                MAP_POLAR_SNOW
            } else if h > 420.0 || up > 0.38 {
                w_mountain += area_w;
                if moist < 0.34 && temp > 0.42 {
                    MAP_RED_CANYON
                } else {
                    MAP_MOUNTAIN
                }
            } else if moist < 0.34 && temp > 0.42 {
                w_desert += area_w;
                MAP_DESERT
            } else if moist < 0.46 && temp > 0.44 {
                w_desert += area_w;
                MAP_SAVANNA
            } else if temp < 0.22 {
                w_desert += area_w;
                MAP_TUNDRA
            } else if temp < 0.36 {
                w_forest += area_w;
                MAP_TAIGA
            } else if temp > 0.62 && moist > 0.54 {
                w_forest += area_w;
                MAP_RAINFOREST
            } else {
                w_forest += area_w;
                MAP_TEMPERATE
            };
            w_total += area_w;

            let code = match layer {
                0 => {
                    // AŞAMA 1: TEKTONİK LEVHALAR & DEPREM / FAY HATLARI
                    let ax_r = (ax + 1) % ATLAS_W;
                    let ay_d = (ay + 1).min(ATLAS_H - 1);
                    let is_border = atlas.plate_id[ay * ATLAS_W + ax_r] != pid
                        || atlas.plate_id[ay_d * ATLAS_W + ax] != pid;
                    if stress > 0.36 {
                        MAP_FAULT_RED
                    } else if stress > 0.16 {
                        MAP_FAULT_ORANGE
                    } else if stress < -0.18 {
                        MAP_RIFT_CYAN
                    } else if is_border {
                        MAP_GRID
                    } else if atlas.continental[idx] != 0 {
                        if pid % 2 == 0 { MAP_PLATE_CONT } else { MAP_TAIGA }
                    } else if pid % 2 == 0 {
                        MAP_PLATE_OCEAN
                    } else {
                        MAP_DEEP_OCEAN
                    }
                }
                1 => {
                    // AŞAMA 2: OROJENEZ (OKYANUS ÇUKURLARI, OVALAR, RİFT KANYONLARI VE 3KM DAĞLAR)
                    if h < LANDSCAPE_WATER_Y_M {
                        if h < 22.0 { MAP_DEEP_OCEAN } else { MAP_SHALLOW_OCEAN }
                    } else if h > 900.0 || up > 0.55 {
                        MAP_POLAR_SNOW
                    } else if h > 420.0 || up > 0.26 {
                        MAP_MOUNTAIN
                    } else if can > 0.24 {
                        MAP_RED_CANYON
                    } else if h > 165.0 {
                        MAP_SAVANNA
                    } else {
                        MAP_TEMPERATE
                    }
                }
                2 => {
                    // AŞAMA 3: ATMOSFER RÜZGARLARI, YAĞMUR GÖLGESİ VE SICAKLIK
                    if h < LANDSCAPE_WATER_Y_M {
                        if abs_lat > 0.955 { MAP_SEA_ICE } else if temp > 0.65 { MAP_TROPICAL_REEF } else { MAP_DEEP_OCEAN }
                    } else if temp < 0.16 {
                        MAP_POLAR_SNOW
                    } else if moist > 0.65 {
                        MAP_RIFT_CYAN
                    } else if moist > 0.45 {
                        MAP_RAINFOREST
                    } else if moist > 0.30 {
                        MAP_SAVANNA
                    } else if temp > 0.55 {
                        MAP_FAULT_ORANGE
                    } else {
                        MAP_DESERT
                    }
                }
                _ => biome_code,
            };

            let px = map_x0 + gx * 2;
            let py = map_y0 + gy * 2;
            canvas.set_pixel(px, py, code);
            canvas.set_pixel(px + 1, py, code);
            canvas.set_pixel(px, py + 1, code);
            canvas.set_pixel(px + 1, py + 1, code);
        }
    }

    // Ekvator kesikli çizgisi + Harita çerçevesi
    let eq_y = map_y0 + map_h / 2;
    for x in (map_x0..map_x0 + map_w).step_by(6) {
        canvas.set_pixel(x, eq_y, MAP_GRID);
        canvas.set_pixel(x + 1, eq_y, MAP_GRID);
        canvas.set_pixel(x + 2, eq_y, MAP_GRID);
    }
    canvas.draw_rect_border(map_x0 - 1, map_y0 - 1, map_w + 2, map_h + 2, 1, HUD_BORDER);

    canvas.draw_text_at(map_x0 + 5, map_y0 + 4, "N", HUD_WHITE, 1);
    canvas.draw_text_at(map_x0 + 5, eq_y - 4, "EQ", HUD_GOLD, 1);
    canvas.draw_text_at(map_x0 + 5, map_y0 + map_h - 11, "S", HUD_WHITE, 1);

    // Oyuncu konumu (+) işareti (`planet_sim` & `sky_hud.frag` ile %100 aynı 3B küre koordinatı!)
    let (pu, pv) = mirugeng_voxel::planet_sim::world_xz_to_atlas_uv(player_pos.x, player_pos.z);
    let mx = map_x0 + ((pu * map_w as f32) as usize).min(map_w - 1);
    let my = map_y0 + ((pv * map_h as f32) as usize).min(map_h - 1);
    for d in -4i32..=4i32 {
        let cx = (mx as i32 + d).clamp(map_x0 as i32, (map_x0 + map_w - 1) as i32) as usize;
        let cy = (my as i32 + d).clamp(map_y0 as i32, (map_y0 + map_h - 1) as i32) as usize;
        canvas.set_pixel(cx, my, HUD_RED);
        canvas.set_pixel(mx, cy, HUD_RED);
    }
    canvas.set_pixel(mx, my, HUD_WHITE);

    // Yüzde hesaplamaları
    let inv_t = 100.0 / w_total.max(1.0);
    let p_water = (w_water * inv_t) as f32;
    let p_polar = (w_polar_snow * inv_t) as f32;
    let p_forest = (w_forest * inv_t) as f32;
    let p_desert = (w_desert * inv_t) as f32;
    let p_mtn = (w_mountain * inv_t) as f32;
    let p_land = (100.0 - p_water).max(0.0);

    // Yatay oran çubuğu (veya başlangıç oluşum ilerleme çubuğu)
    let bar_y = 288usize;
    let bar_h = 12usize;
    let w1 = ((p_water / 100.0) * map_w as f32).round() as usize;
    let w2 = ((p_polar / 100.0) * map_w as f32).round() as usize;
    let w3 = ((p_forest / 100.0) * map_w as f32).round() as usize;
    let w4 = ((p_desert / 100.0) * map_w as f32).round() as usize;
    let mut bx = map_x0;
    canvas.fill_rect(bx, bar_y, w1, bar_h, MAP_SHALLOW_OCEAN);
    bx += w1;
    canvas.fill_rect(bx, bar_y, w2, bar_h, MAP_POLAR_SNOW);
    bx += w2;
    canvas.fill_rect(bx, bar_y, w3, bar_h, MAP_TEMPERATE);
    bx += w3;
    canvas.fill_rect(bx, bar_y, w4, bar_h, MAP_DESERT);
    bx += w4;
    let rem = (map_x0 + map_w).saturating_sub(bx);
    canvas.fill_rect(bx, bar_y, rem, bar_h, MAP_MOUNTAIN);
    canvas.draw_rect_border(map_x0 - 1, bar_y - 1, map_w + 2, bar_h + 2, 1, HUD_BORDER);

    // İki sütunlu biyom yüzde tablosu
    let draw_stat = |c: &mut DebugHudCanvas, x: usize, y: usize, swatch: u8, text: &str| {
        c.fill_rect(x, y + 1, 12, 12, swatch);
        c.draw_rect_border(x, y + 1, 12, 12, 1, HUD_WHITE);
        c.draw_text_at(x + 18, y, text, HUD_WHITE, 2);
    };
    if layer == 0 {
        draw_stat(canvas, 16, 312, MAP_FAULT_RED, "CARPISMA / DEPREM");
        draw_stat(canvas, 256, 312, MAP_RIFT_CYAN, "AYRILMA / RIFT");
        draw_stat(canvas, 16, 336, MAP_PLATE_CONT, "KITASAL LEVHA");
        draw_stat(canvas, 256, 336, MAP_PLATE_OCEAN, "OKYANUSAL LEVHA");
        canvas.draw_text_at(16, 360, "16 LEVHA SIMULE EDILDI", HUD_GOLD, 2);
    } else if layer == 1 {
        draw_stat(canvas, 16, 312, MAP_POLAR_SNOW, "HIMALAYA / ALP");
        draw_stat(canvas, 256, 312, MAP_RED_CANYON, "RIFT KANYONU");
        draw_stat(canvas, 16, 336, MAP_TEMPERATE, "LEVHA ICI OVA");
        draw_stat(canvas, 256, 336, MAP_DEEP_OCEAN, "OKYANUS CUKURU");
        canvas.draw_text_at(16, 360, &format!("KARA:{:4.1}%  SU:{:4.1}%", p_land, p_water), HUD_GOLD, 2);
    } else if layer == 2 {
        draw_stat(canvas, 16, 312, MAP_RIFT_CYAN, "YOGUN YAGIS");
        draw_stat(canvas, 256, 312, MAP_FAULT_ORANGE, "YAGMUR GOLGESI");
        draw_stat(canvas, 16, 336, MAP_POLAR_SNOW, "KUTUP SOGUGU");
        draw_stat(canvas, 256, 336, MAP_RAINFOREST, "NEMLI ORMAN");
        canvas.draw_text_at(16, 360, "ALIZE & BATI RUZGARLARI", HUD_GOLD, 2);
    } else {
        draw_stat(canvas, 16, 312, MAP_SHALLOW_OCEAN, &format!("SU/OKY:{:4.1}%", p_water));
        draw_stat(canvas, 256, 312, MAP_POLAR_SNOW, &format!("KUTUP/KAR:{:4.1}%", p_polar));
        draw_stat(canvas, 16, 336, MAP_TEMPERATE, &format!("ORMAN: {:4.1}%", p_forest));
        draw_stat(canvas, 256, 336, MAP_DESERT, &format!("COL/SAVAN:{:4.1}%", p_desert));
        draw_stat(canvas, 16, 360, MAP_MOUNTAIN, &format!("DAG:   {:4.1}%", p_mtn));
        canvas.draw_text_at(256, 360, &format!("KARA TOPLAM:{:4.1}%", p_land), HUD_GOLD, 2);
    }

    // Katman sekmeleri (1..4) veya oluşum durumu
    let tabs = "1:TEKTONIK 2:DAG 3:IKLIM 4:BIYOM";
    let tx = HUD_WIDTH.saturating_sub(tabs.len() * 12) / 2;
    canvas.draw_text_at(tx, 396, tabs, HUD_GOLD, 2);

    // Alt kontrol şeridi
    canvas.fill_rect(16, 426, 480, 2, HUD_BORDER);
    let footer = if genesis_active {
        "GEZEGEN OLUSUYOR... (SPACE:ATLA)"
    } else if pending_rebuild {
        "R:YENI SEED  M/ESC:YUKLE VE KAPAT"
    } else {
        "1-4:KATMAN  R:YENI SEED  M:KAPAT"
    };
    let fx = HUD_WIDTH.saturating_sub(footer.len() * 12) / 2;
    canvas.draw_text_at(fx, 440, footer, HUD_GREEN, 2);
}
