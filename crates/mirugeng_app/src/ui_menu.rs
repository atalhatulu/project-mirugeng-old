//! `Esc` Ayarlar Menüsü ve Debug HUD çizim modülü.

use glam::Vec3;
use mirugeng_render::{
    DebugHudCanvas, MeshFrameStats, HUD_BG, HUD_BORDER, HUD_CYAN, HUD_GOLD, HUD_GREEN, HUD_HEIGHT,
    HUD_MUTED, HUD_RED, HUD_WHITE, HUD_WIDTH, MAP_DEEP_OCEAN, MAP_DESERT, MAP_FAULT_ORANGE,
    MAP_FAULT_RED, MAP_GRID, MAP_MOUNTAIN, MAP_PLATE_CONT, MAP_PLATE_OCEAN, MAP_POLAR_SNOW,
    MAP_PURPLE, MAP_RAINFOREST, MAP_RED_CANYON, MAP_RIFT_CYAN, MAP_SAVANNA, MAP_SEA_ICE,
    MAP_SHALLOW_OCEAN, MAP_TAIGA, MAP_TEMPERATE, MAP_TROPICAL_REEF, MAP_TUNDRA,
};
use mirugeng_voxel::{get_or_build_atlas, ATLAS_H, ATLAS_W, LANDSCAPE_WATER_Y_M};

pub const MENU_TAB_GENEL: usize = 100;
pub const MENU_TAB_LOD: usize = 101;
pub const MENU_TAB_SIS_CHUNK: usize = 102;
pub const MENU_TAB_SES: usize = 103;
pub const MENU_TAB_BULUT: usize = 104;
pub const MENU_TAB_DEBUG: usize = 105;

pub struct MenuViewState<'a> {
    pub tab: u8,
    pub lod_quality: u8,
    pub lod_radii: [i32; 10],
    pub fog_density_mult: f32,
    pub forest_mist_mult: f32,
    pub chunk_drain_per_frame: usize,
    pub forward_shift_ratio: f32,
    pub weather_label: &'a str,
    pub wireframe: bool,
    pub cloud_mode: u32,
    pub cloud_min_y: f32,
    pub cloud_max_y: f32,
    pub cloud_coverage: f32,
    pub shadows_enabled: bool,
    pub hiz_cull_enabled: bool,
    pub cirrus_enabled: bool,
    pub frustum_frozen: bool,
    pub trees_enabled: bool,
    pub plants_enabled: bool,
    pub props_enabled: bool,
    pub creatures_enabled: bool,
    pub water_enabled: bool,
    pub greedy_meshing_enabled: bool,
    pub view_mode_label: &'a str,
    pub show_chunk_borders: bool,
    pub fps_cap: u32,
    pub auto_sun: bool,
    pub sun_phase: &'a str,
    pub fly_mode: bool,
    pub master_volume: f32,
    pub sfx_volume: f32,
    pub ambience_volume: f32,
    pub hovered_idx: Option<usize>,
    pub fps: f32,
    pub cpu_pct: f32,
    pub gpu_pct: Option<u32>,
    pub ram_mb: f32,
    pub vram_mb: f32,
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
    pub stream_vis_loaded: usize,
    pub stream_vis_pending: usize,
    pub stream_unseen_loaded: usize,
    pub stream_unseen_pending: usize,
    pub frustum_frozen: bool,
    pub cloud_mode: u32,
    pub shadows_enabled: bool,
    pub wireframe: bool,
    pub cursor_locked: bool,
    pub greedy_ratio: f32,
    pub weather_label: &'a str,
    pub biome_label: &'a str,
    pub discovery_label: Option<&'a str>,
    pub starter_hint: Option<&'a str>,
    pub cpu_pct: f32,
    pub gpu_pct: Option<u32>,
    pub ram_mb: f32,
    pub hw_vram_mb: Option<f32>,
}

pub fn menu_hit_test(px: f32, py: f32, ext_w: u32, ext_h: u32) -> Option<usize> {
    let ox = (ext_w as i32 - HUD_WIDTH as i32) / 2;
    let oy = (ext_h as i32 - HUD_HEIGHT as i32) / 2;
    let lx = px as i32 - ox;
    let ly = py as i32 - oy;
    if !(24..488).contains(&lx) {
        return None;
    }
    // Üst sekme çubuğu (y = 58..82): 6 sekme
    if (58..82).contains(&ly) {
        let tab_w = (488 - 24) / 6;
        let t = ((lx - 24) / tab_w).clamp(0, 5) as usize;
        return Some(MENU_TAB_GENEL + t);
    }
    for i in 0..11usize {
        let y0 = 88 + i as i32 * 32;
        if ly >= y0 && ly < y0 + 28 {
            return Some(i);
        }
    }
    None
}

fn format_lod_range_label(lod: usize, r: i32) -> String {
    let vox_m = mirugeng_voxel::LOD_VOXEL_M[lod];
    let span = 32.0 * vox_m;
    let meters = if lod < 9 {
        (r as f32 + 0.5) * 2.0 * span
    } else {
        r as f32 * span
    };
    if meters >= 1000.0 {
        format!("R:{} (~{:.1}KM)", r, meters / 1000.0)
    } else {
        format!("R:{} (~{:.0}M)", r, meters)
    }
}

pub fn draw_pause_menu(canvas: &mut DebugHudCanvas, st: &MenuViewState<'_>) {
    let gpu_s = st
        .gpu_pct
        .map(|g| format!("{g}%"))
        .unwrap_or_else(|| "N/A".to_string());
    let sys_sub = format!(
        "FPS:{:.0} | CPU:{:.0}% | GPU:{} | RAM:{:.0}MB | VRAM:{:.0}MB",
        st.fps, st.cpu_pct, gpu_s, st.ram_mb, st.vram_mb
    );
    canvas.draw_panel_frame("MIRUGENG AYARLAR", Some(&sys_sub));

    // 6 Üst Sekme: GENEL | LOD | SIS/CHK | SES | BULUT | DEBUG
    let tabs = [
        ("GENEL", 0u8),
        ("LOD", 1u8),
        ("SIS/CHK", 2u8),
        ("SES", 3u8),
        ("BULUT", 4u8),
        ("DEBUG", 5u8),
    ];
    let tab_w = 74usize;
    for (ti, &(t_lbl, t_id)) in tabs.iter().enumerate() {
        let x0 = 24 + ti * (tab_w + 4);
        let active = st.tab == t_id;
        let hovered = st.hovered_idx == Some(MENU_TAB_GENEL + ti);
        let col = if active { HUD_CYAN } else { HUD_WHITE };
        canvas.draw_button(x0, 58, tab_w, 24, t_lbl, None, active || hovered, col);
    }

    let on_off = |b: bool, on_col: u8, off_col: u8| -> (&'static str, u8) {
        if b {
            ("ACIK", on_col)
        } else {
            ("KAPALI", off_col)
        }
    };

    if st.tab == 1 {
        const VOX_TAGS: [&str; 10] = [
            "L0 (12.5CM)",
            "L1 (25CM)",
            "L2 (50CM)",
            "L3 (1.0M)",
            "L4 (2.0M)",
            "L5 (4.0M)",
            "L6 (8.0M)",
            "L7 (16M)",
            "L8 (32M)",
            "L9 (64M)",
        ];
        for lod in 0..10usize {
            let y0 = 88 + lod * 32;
            let val_s = format_lod_range_label(lod, st.lod_radii[lod]);
            let val_col = if lod == 0 {
                HUD_CYAN
            } else if lod <= 3 {
                HUD_GREEN
            } else {
                HUD_GOLD
            };
            canvas.draw_button(
                24,
                y0,
                464,
                28,
                VOX_TAGS[lod],
                Some((&val_s, val_col)),
                st.hovered_idx == Some(lod),
                HUD_WHITE,
            );
        }
        canvas.draw_button(
            24,
            88 + 10 * 32,
            464,
            28,
            "VARSAYILANA SIFIRLA (ORTA)",
            None,
            st.hovered_idx == Some(10),
            HUD_GOLD,
        );
    } else if st.tab == 3 {
        let master_pct = format!("{}%", (st.master_volume * 100.0).round() as i32);
        let sfx_pct = format!("{}%", (st.sfx_volume * 100.0).round() as i32);
        let amb_pct = format!("{}%", (st.ambience_volume * 100.0).round() as i32);
        let mute_val = if st.master_volume <= 0.001 {
            ("SESSIZ", HUD_RED)
        } else {
            ("ACIK", HUD_GREEN)
        };
        let rows: [(&str, Option<(&str, u8)>, u8); 7] = [
            (
                "ANA SES (MASTER)",
                Some((&master_pct, if st.master_volume > 0.01 { HUD_GREEN } else { HUD_RED })),
                HUD_WHITE,
            ),
            (
                "EFEKT SESI (SFX)",
                Some((&sfx_pct, if st.sfx_volume > 0.01 { HUD_CYAN } else { HUD_RED })),
                HUD_WHITE,
            ),
            (
                "ORTAM SESI (RUZGAR/YAGMUR)",
                Some((&amb_pct, if st.ambience_volume > 0.01 { HUD_GOLD } else { HUD_RED })),
                HUD_WHITE,
            ),
            ("SES DURUMU", Some(mute_val), HUD_WHITE),
            ("SESI SIFIRLA", None, HUD_GOLD),
            ("DEVAM ET (ESC)", None, HUD_GREEN),
            ("OYUNDAN CIK", None, HUD_RED),
        ];
        for (i, (label, val, col)) in rows.iter().enumerate() {
            let y0 = 88 + i * 32;
            canvas.draw_button(24, y0, 464, 28, label, *val, st.hovered_idx == Some(i), *col);
        }
    } else if st.tab == 2 {
        let fog_pct = format!("{}%", (st.fog_density_mult * 100.0).round() as i32);
        let mist_pct = format!("{}%", (st.forest_mist_mult * 100.0).round() as i32);
        let chunk_spd = format!("{} / KARE", st.chunk_drain_per_frame);
        let shift_pct = format!("{}%", (st.forward_shift_ratio * 100.0).round() as i32);
        let wire_val = on_off(st.wireframe, HUD_GOLD, HUD_WHITE);
        let rows: [(&str, Option<(&str, u8)>, u8); 10] = [
            (
                "SIS YOGUNLUGU",
                Some((&fog_pct, if st.fog_density_mult > 0.01 { HUD_CYAN } else { HUD_RED })),
                HUD_WHITE,
            ),
            (
                "ORMAN PUSU",
                Some((&mist_pct, if st.forest_mist_mult > 0.01 { HUD_GREEN } else { HUD_RED })),
                HUD_WHITE,
            ),
            ("CHUNK HIZI", Some((&chunk_spd, HUD_GOLD)), HUD_WHITE),
            ("CHUNK ON KAYDIRMA", Some((&shift_pct, HUD_CYAN)), HUD_WHITE),
            ("HAVA DURUMU (F8)", Some((st.weather_label, HUD_GOLD)), HUD_WHITE),
            ("HARITA / ATLAS (M)", Some(("AC", HUD_CYAN)), HUD_WHITE),
            ("TELKAFES (WIREFRAME)", Some(wire_val), HUD_WHITE),
            ("VARSAYILANA SIFIRLA", None, HUD_GOLD),
            ("DEVAM ET (ESC)", None, HUD_GREEN),
            ("OYUNDAN CIK", None, HUD_RED),
        ];
        for (i, (label, val, col)) in rows.iter().enumerate() {
            let y0 = 88 + i * 32;
            canvas.draw_button(24, y0, 464, 28, label, *val, st.hovered_idx == Some(i), *col);
        }
    } else if st.tab == 4 {
        let cld_val = match st.cloud_mode {
            3 => ("YUKSEK", HUD_GREEN),
            2 => ("ORTA", HUD_GOLD),
            1 => ("DUSUK", HUD_CYAN),
            _ => ("KAPALI", HUD_RED),
        };
        let min_y_str = format!("{} M", st.cloud_min_y.round() as i32);
        let max_y_str = format!("{} M", st.cloud_max_y.round() as i32);
        let cov_str = format!("{}%", (st.cloud_coverage * 100.0).round() as i32);
        let cir_val = on_off(st.cirrus_enabled, HUD_GREEN, HUD_RED);
        let auto_val = on_off(st.auto_sun, HUD_GREEN, HUD_WHITE);
        let rows: [(&str, Option<(&str, u8)>, u8); 9] = [
            ("BULUT MODU (F5)", Some(cld_val), HUD_WHITE),
            ("BULUT TABANI (Y)", Some((&min_y_str, HUD_CYAN)), HUD_WHITE),
            ("BULUT TAVANI (Y)", Some((&max_y_str, HUD_CYAN)), HUD_WHITE),
            ("BULUT ORTUSU", Some((&cov_str, HUD_GOLD)), HUD_WHITE),
            ("SIRUS BULUT (9-10KM)", Some(cir_val), HUD_WHITE),
            ("HAVA DURUMU (F8)", Some((st.weather_label, HUD_GOLD)), HUD_WHITE),
            ("GUN/GECE DONGUSU", Some(auto_val), HUD_WHITE),
            ("ZAMAN / GUNES", Some((st.sun_phase, HUD_GOLD)), HUD_WHITE),
            ("BULUTLARI SIFIRLA", None, HUD_GOLD),
        ];
        for (i, (label, val, col)) in rows.iter().enumerate() {
            let y0 = 88 + i * 32;
            canvas.draw_button(24, y0, 464, 28, label, *val, st.hovered_idx == Some(i), *col);
        }
    } else if st.tab == 5 {
        let tree_val = on_off(st.trees_enabled, HUD_GREEN, HUD_RED);
        let plant_val = on_off(st.plants_enabled, HUD_GREEN, HUD_RED);
        let prop_val = on_off(st.props_enabled, HUD_GREEN, HUD_RED);
        let creat_val = on_off(st.creatures_enabled, HUD_GREEN, HUD_RED);
        let water_val = on_off(st.water_enabled, HUD_GREEN, HUD_RED);
        let greedy_val = on_off(st.greedy_meshing_enabled, HUD_GREEN, HUD_RED);
        let hiz_val = on_off(st.hiz_cull_enabled, HUD_GREEN, HUD_RED);
        let frz_val = on_off(st.frustum_frozen, HUD_GOLD, HUD_WHITE);
        let chk_val = on_off(st.show_chunk_borders, HUD_CYAN, HUD_WHITE);
        let rows: [(&str, Option<(&str, u8)>, u8); 11] = [
            ("AGACLAR", Some(tree_val), HUD_WHITE),
            ("BITKILER (CIM/CICEK)", Some(plant_val), HUD_WHITE),
            ("NESNELER (KAYA/MANTAR)", Some(prop_val), HUD_WHITE),
            ("HAYVANLAR / CANLILAR", Some(creat_val), HUD_WHITE),
            ("SU YUZEYI", Some(water_val), HUD_WHITE),
            ("GREEDY MESHING", Some(greedy_val), HUD_WHITE),
            ("GPU HI-Z CULLING", Some(hiz_val), HUD_WHITE),
            ("FRUSTUM DONDUR (F7)", Some(frz_val), HUD_WHITE),
            ("GORUNUM (V / C)", Some((st.view_mode_label, HUD_GOLD)), HUD_WHITE),
            ("CHUNK SINIRI (F10)", Some(chk_val), HUD_WHITE),
            ("HEPSINI AC / SIFIRLA", None, HUD_GOLD),
        ];
        for (i, (label, val, col)) in rows.iter().enumerate() {
            let y0 = 88 + i * 32;
            canvas.draw_button(24, y0, 464, 28, label, *val, st.hovered_idx == Some(i), *col);
        }
    } else {
        let cld_val = match st.cloud_mode {
            3 => ("YUKSEK", HUD_GREEN),
            2 => ("ORTA", HUD_GOLD),
            1 => ("DUSUK", HUD_CYAN),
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
            0 => ("DUSUK", HUD_CYAN),
            1 => ("ORTA", HUD_GOLD),
            2 => ("YUKSEK", HUD_GREEN),
            _ => ("COK YUKSEK", HUD_GREEN),
        };
        let fog_val = if st.fog_density_mult <= 0.01 {
            ("KAPALI", HUD_RED)
        } else if st.fog_density_mult < 0.85 {
            ("DUSUK", HUD_CYAN)
        } else if st.fog_density_mult < 2.20 {
            ("ORTA", HUD_GOLD)
        } else {
            ("YUKSEK", HUD_GREEN)
        };
        let mist_val = if st.forest_mist_mult <= 0.01 {
            ("KAPALI", HUD_RED)
        } else if st.forest_mist_mult < 0.85 {
            ("DUSUK", HUD_CYAN)
        } else if st.forest_mist_mult < 1.90 {
            ("ORTA", HUD_GOLD)
        } else {
            ("YUKSEK", HUD_GREEN)
        };
        let fly_val = on_off(st.fly_mode, HUD_GREEN, HUD_WHITE);

        let items: [(&str, Option<(&str, u8)>, u8); 11] = [
            ("DEVAM ET (ESC)", None, HUD_GREEN),
            ("DETAY / LOD", Some(lod_val), HUD_WHITE),
            ("BULUT KALITESI", Some(cld_val), HUD_WHITE),
            ("SIS KALITESI", Some(fog_val), HUD_WHITE),
            ("ORMAN PUSU", Some(mist_val), HUD_WHITE),
            ("GOLGELER (CSM)", Some(csm_val), HUD_WHITE),
            ("FPS KILIDI", Some(fps_val), HUD_WHITE),
            ("GUN/GECE DONGUSU", Some(auto_val), HUD_WHITE),
            ("ZAMAN / GUNES", Some(sun_val), HUD_WHITE),
            ("UCUS MODU (FLY)", Some(fly_val), HUD_WHITE),
            ("OYUNDAN CIK", None, HUD_RED),
        ];

        for (i, (label, val, col)) in items.iter().enumerate() {
            let y0 = 88 + i * 32;
            canvas.draw_button(24, y0, 464, 28, label, *val, st.hovered_idx == Some(i), *col);
        }
    }

    canvas.fill_rect(24, 446, 464, 1, HUD_BORDER);
    canvas.draw_text_at(
        24,
        458,
        "SOL TIK: ARTTIR / SEC   SAG TIK: AZALT   ESC: KAPAT",
        HUD_MUTED,
        1,
    );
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
        3 => "HI",
        2 => "MED",
        1 => "LOW",
        _ => "OFF",
    };

    let l0 = format!(
        "FPS:{:.0} [KILIT:{}] ({:.1}MS) S:{}",
        h.fps, cap_str, h.frame_ms, h.seed
    );
    let alt_msl = h.pos.y - mirugeng_voxel::LANDSCAPE_WATER_Y_M;
    let l1 = format!(
        "POS:{:+.0} {:+.0} {:+.0} {} {}",
        h.pos.x, alt_msl, h.pos.z, h.mode_label, lock_str
    );
    let vis_total = h.stream_vis_loaded + h.stream_vis_pending;
    let vis_pct = if vis_total == 0 {
        100
    } else {
        ((h.stream_vis_loaded * 100) / vis_total).min(100)
    };
    let unseen_total = h.stream_unseen_loaded + h.stream_unseen_pending;
    let unseen_pct = if unseen_total == 0 {
        100
    } else {
        ((h.stream_unseen_loaded * 100) / unseen_total).min(100)
    };
    let _ = (h.stream_loaded, h.stream_pending);
    let l2 = format!(
        "CHK:{} REN:{} HIZ:-{} Q:{} (GOR:{}% DIS:{}%) {}X{}{}",
        h.stats.total_chunks,
        h.stats.rendered_chunks,
        h.stats.hiz_culled_draws,
        h.stream_pending,
        vis_pct,
        unseen_pct,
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
        "TRI:{}K VOX:{} GRD:{:.1}X VRAM:{:.0}MB",
        h.stats.rendered_triangles / 1000,
        vox_str,
        h.greedy_ratio,
        h.stats.vram_total_mb
    );
    let l4 = if let Some(tp_label) = h.discovery_label {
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

    let fmt_cubes = |n: u64| -> String {
        if n >= 1_000_000 {
            format!("{:.1}M", n as f64 / 1_000_000.0)
        } else if n >= 1_000 {
            format!("{:.1}K", n as f64 / 1_000.0)
        } else {
            format!("{}", n)
        }
    };
    let lv = &h.stats.lod_voxels;
    let lod_row0 = format!(
        "KUP L0:{} L1:{} L2:{} L3:{}",
        fmt_cubes(lv[0]),
        fmt_cubes(lv[1]),
        fmt_cubes(lv[2]),
        fmt_cubes(lv[3]),
    );
    let gpu_pct_str = h
        .gpu_pct
        .map(|g| format!("{g}%"))
        .unwrap_or_else(|| "N/A".to_string());
    let vram_disp = h.hw_vram_mb.unwrap_or(h.stats.vram_total_mb);
    let sys_row = format!(
        "SYS CPU:{:.0}% GPU:{} RAM:{:.0}MB VRAM:{:.0}MB",
        h.cpu_pct, gpu_pct_str, h.ram_mb, vram_disp
    );
    let max_load = h.cpu_pct.max(h.gpu_pct.unwrap_or(0) as f32);
    let sys_col = if max_load >= 85.0 {
        HUD_RED
    } else if max_load >= 65.0 {
        HUD_GOLD
    } else {
        HUD_GREEN
    };

    canvas.clear();
    canvas.draw_line(0, &l0, HUD_GOLD);
    canvas.draw_line(1, &l1, HUD_GREEN);
    canvas.draw_line(2, &l2, HUD_WHITE);
    canvas.draw_line(3, &l3, HUD_GOLD);
    canvas.draw_line(
        4,
        &l4,
        if h.discovery_label.is_some() {
            HUD_GREEN
        } else {
            HUD_WHITE
        },
    );

    let gpu_row = format!(
        "GPU:{:.1} SH:{:.1} TR:{:.1} FL:{:.1} WT:{:.1} CL:{:.1} PT:{:.1}",
        h.stats.gpu_ms_total,
        h.stats.gpu_ms_shadow,
        h.stats.gpu_ms_terrain,
        h.stats.gpu_ms_flora,
        h.stats.gpu_ms_water,
        h.stats.gpu_ms_clouds,
        h.stats.gpu_ms_post,
    );

    if let Some(hint) = h.starter_hint {
        canvas.fill_rect(6, 100, 500, 13, HUD_BG);
        canvas.draw_text_at(10, 103, &lod_row0, HUD_WHITE, 1);
        canvas.fill_rect(6, 115, 500, 13, HUD_BG);
        canvas.draw_text_at(10, 118, &sys_row, sys_col, 1);
        canvas.fill_rect(6, 130, 500, 13, HUD_BG);
        canvas.draw_text_at(10, 133, &gpu_row, HUD_GOLD, 1);
        canvas.fill_rect(6, 145, 500, 13, HUD_BG);
        canvas.draw_text_at(
            10,
            148,
            "F1:PROFIL F8:HAVA F9:KESIF G:SUZUL T:ZAMAN M:HARITA ESC:MENU",
            HUD_WHITE,
            1,
        );
        // 5-adimli hayatta kalma baslangic rehberi (y = 160..174, sky_hud.frag 512x176 siniri icinde)
        let box_w = (hint.chars().count() * 6 + 16).min(500);
        canvas.fill_rect(6, 160, box_w, 14, HUD_BG);
        canvas.fill_rect(6, 160, 3, 14, HUD_GOLD);
        canvas.draw_text_at(13, 164, hint, HUD_GOLD, 1);
    } else {
        canvas.fill_rect(6, 106, 500, 14, HUD_BG);
        canvas.draw_text_at(10, 110, &lod_row0, HUD_CYAN, 1);
        canvas.fill_rect(6, 122, 500, 14, HUD_BG);
        canvas.draw_text_at(10, 126, &sys_row, sys_col, 1);
        canvas.fill_rect(6, 140, 500, 14, HUD_BG);
        canvas.draw_text_at(10, 144, &gpu_row, HUD_GOLD, 1);

        // Alt kontrol ipucu seridi (y = 161..174, sky_hud.frag 512x176 siniri icinde)
        canvas.fill_rect(6, 161, 500, 13, HUD_BG);
        canvas.draw_text_at(
            10,
            164,
            "F1:PROFIL F8:HAVA F9:KESIF G:SUZUL T:ZAMAN M:HARITA ESC:MENU",
            HUD_WHITE,
            1,
        );
    }
}

/// `F1` tuşuyla açılan canlı GPU zamanlama (ms & %) + sistem bazlı VRAM/RAM (MB) profil paneli.
pub fn draw_profiler_overlay(canvas: &mut DebugHudCanvas, h: &HudViewState<'_>) {
    canvas.clear();
    let gpu_tot = h.stats.gpu_ms_total.max(0.05);
    let gpu_pct_s = h
        .gpu_pct
        .map(|g| format!("{g}%"))
        .unwrap_or_else(|| "N/A".to_string());
    let sub = format!(
        "FPS:{:.0} | CPU:{:.0}% | GPU:{} | RAM:{:.0}MB | F1:KAPAT",
        h.fps, h.cpu_pct, gpu_pct_s, h.ram_mb
    );
    canvas.draw_panel_frame("CANLI PERFORMANS & BELLEK PROFILI (F1)", Some(&sub));

    // 1. GPU Gecis Zamanlari (ms ve % cubuk grafik)
    canvas.fill_rect(14, 62, 484, 152, HUD_BG);
    canvas.draw_rect_border(14, 62, 484, 152, 1, HUD_BORDER);
    canvas.draw_text_at(
        22,
        68,
        &format!("GPU GECISLERI (TOPLAM: {:.2} MS)", h.stats.gpu_ms_total),
        HUD_GOLD,
        1,
    );
    let passes: [(&str, f32, u8); 6] = [
        ("GOLGE (CSM)", h.stats.gpu_ms_shadow, HUD_GOLD),
        ("ARAZI (VOXEL)", h.stats.gpu_ms_terrain, HUD_GREEN),
        ("FLORA / AGAC", h.stats.gpu_ms_flora, HUD_CYAN),
        ("SU + HAVA", h.stats.gpu_ms_water, HUD_CYAN),
        ("BULUTLAR", h.stats.gpu_ms_clouds, HUD_WHITE),
        ("POST / FXAA", h.stats.gpu_ms_post, HUD_GOLD),
    ];
    for (i, &(name, ms, col)) in passes.iter().enumerate() {
        let y = 86 + i * 20;
        let pct = ((ms / gpu_tot) * 100.0).clamp(0.0, 100.0);
        canvas.draw_text_at(22, y + 3, name, HUD_WHITE, 1);
        let bar_x = 138usize;
        let bar_w = 210usize;
        canvas.fill_rect(bar_x, y + 2, bar_w, 10, mirugeng_render::HUD_HEADER);
        let fill_w = ((bar_w as f32) * (pct / 100.0)).round() as usize;
        if fill_w > 0 {
            canvas.fill_rect(bar_x, y + 2, fill_w.min(bar_w), 10, col);
        }
        canvas.draw_rect_border(bar_x, y + 2, bar_w, 10, 1, HUD_BORDER);
        let val = format!("{:5.2} MS ({:4.1}%)", ms, pct);
        canvas.draw_text_at(356, y + 3, &val, col, 1);
    }

    // 2. Sistem Bazli VRAM & CPU RAM (MB)
    canvas.fill_rect(14, 222, 484, 174, HUD_BG);
    canvas.draw_rect_border(14, 222, 484, 174, 1, HUD_BORDER);
    let mem_hdr = if let Some(hw) = h.hw_vram_mb {
        format!(
            "BELLEK (VRAM:{:.0}MB HW:{:.0}MB | RAM:{:.0}MB)",
            h.stats.vram_total_mb, hw, h.ram_mb
        )
    } else {
        format!(
            "BELLEK DAGILIMI (VRAM: {:.1} MB | CPU RAM: {:.0} MB)",
            h.stats.vram_total_mb, h.ram_mb
        )
    };
    canvas.draw_text_at(22, 228, &mem_hdr, HUD_CYAN, 1);
    let terrain_lbl = format!(
        "{:.1} / {:.0} MB",
        h.stats.vram_terrain_used_mb, h.stats.vram_terrain_alloc_mb
    );
    let mem_rows: [(&str, String, u8); 7] = [
        ("ARAZI ARENA (KULL/AYR)", terrain_lbl, HUD_GREEN),
        ("FLORA / AGAC / CANLI", format!("{:.1} MB", h.stats.vram_flora_mb), HUD_CYAN),
        ("GOLGE HARITASI (CSM)", format!("{:.1} MB", h.stats.vram_shadow_mb), HUD_GOLD),
        ("HDR + DEPTH + SU KIRILMA", format!("{:.1} MB", h.stats.vram_hdr_water_mb), HUD_CYAN),
        ("BULUT + BLOOM + POST + HIZ", format!("{:.1} MB", h.stats.vram_cloud_post_mb), HUD_WHITE),
        ("DOKU + ATLAS + STAGING", format!("{:.1} MB", h.stats.vram_textures_mb), HUD_WHITE),
        ("ISLEM CPU RAM (RSS)", format!("{:.1} MB", h.ram_mb), HUD_GOLD),
    ];
    for (i, (label, val, col)) in mem_rows.iter().enumerate() {
        let y = 248 + i * 20;
        canvas.draw_text_at(22, y + 2, label, HUD_WHITE, 1);
        canvas.draw_text_at(310, y + 2, val, *col, 1);
    }

    // 3. Alt Ozet
    canvas.fill_rect(14, 404, 484, 46, HUD_BG);
    canvas.draw_rect_border(14, 404, 484, 46, 1, HUD_BORDER);
    let s1 = format!(
        "CHUNK:{}  CIZILEN:{}  HIZ-ELENEN:{}  UCGEN:{}K",
        h.stats.total_chunks,
        h.stats.rendered_chunks,
        h.stats.hiz_culled_draws,
        h.stats.rendered_triangles / 1000
    );
    let cld_str = match h.cloud_mode {
        3 => "YUKSEK",
        2 => "ORTA",
        1 => "DUSUK",
        _ => "KAPALI",
    };
    let s2 = format!(
        "COZUNURLUK:{}X{}  BULUT:{}  GOLGE:{}",
        h.extent_w,
        h.extent_h,
        cld_str,
        if h.shadows_enabled { "ACIK" } else { "KAPALI" }
    );
    canvas.draw_text_at(22, 412, &s1, HUD_WHITE, 1);
    canvas.draw_text_at(22, 430, &s2, HUD_CYAN, 1);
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

            let cfg = mirugeng_voxel::active_world_gen_config();
            let mut h = atlas.elevation_m[idx];
            if !cfg.is_default() {
                let m_scale = cfg.mountain_scale();
                if (m_scale - 1.0).abs() > 0.001 && h > LANDSCAPE_WATER_Y_M {
                    h = LANDSCAPE_WATER_Y_M + (h - LANDSCAPE_WATER_Y_M) * m_scale;
                }
                h = (h + cfg.terrain_sea_offset_m()).clamp(4.0, LANDSCAPE_WATER_Y_M + 360.0);
            }
            let up = atlas.uplift[idx];
            let can = atlas.canyon[idx];
            let temp = atlas.temperature[idx];
            let moist = atlas.moisture[idx];
            let stress = atlas.fault_stress[idx];
            let pid = atlas.plate_id[idx];

            // Biyom yüzdeleri ve renkleri gerçek 3B dünya (`classify_biome`) ile %100 senkron!
            let biome_code = if h < LANDSCAPE_WATER_Y_M {
                if abs_lat > 0.955 {
                    w_polar_snow += area_w;
                    MAP_SEA_ICE
                } else {
                    w_water += area_w;
                    if h > 52.0 && temp > 0.66 {
                        MAP_TROPICAL_REEF
                    } else if h > 42.0 {
                        MAP_SHALLOW_OCEAN
                    } else {
                        MAP_DEEP_OCEAN
                    }
                }
            } else if h > 300.0 || up > 0.42 {
                w_mountain += area_w;
                if moist < 0.24 && temp > 0.56 {
                    MAP_RED_CANYON
                } else {
                    MAP_MOUNTAIN
                }
            } else {
                match mirugeng_voxel::biome_gen::classify_biome(abs_lat, temp, moist) {
                    mirugeng_voxel::biome_gen::BiomeId::Tundra => {
                        w_polar_snow += area_w;
                        if temp < 0.12 {
                            MAP_POLAR_SNOW
                        } else {
                            MAP_TUNDRA
                        }
                    }
                    mirugeng_voxel::biome_gen::BiomeId::Desert => {
                        w_desert += area_w;
                        MAP_DESERT
                    }
                    mirugeng_voxel::biome_gen::BiomeId::Badlands => {
                        w_desert += area_w;
                        MAP_RED_CANYON
                    }
                    mirugeng_voxel::biome_gen::BiomeId::Savanna => {
                        w_desert += area_w;
                        MAP_SAVANNA
                    }
                    mirugeng_voxel::biome_gen::BiomeId::Taiga => {
                        w_forest += area_w;
                        MAP_TAIGA
                    }
                    mirugeng_voxel::biome_gen::BiomeId::Jungle => {
                        w_forest += area_w;
                        MAP_RAINFOREST
                    }
                    mirugeng_voxel::biome_gen::BiomeId::Swamp => {
                        w_forest += area_w;
                        MAP_PLATE_OCEAN
                    }
                    mirugeng_voxel::biome_gen::BiomeId::Plains => {
                        w_forest += area_w;
                        MAP_PLATE_CONT
                    }
                    mirugeng_voxel::biome_gen::BiomeId::TemperateForest => {
                        w_forest += area_w;
                        MAP_TEMPERATE
                    }
                    mirugeng_voxel::biome_gen::BiomeId::Volcanic => {
                        w_mountain += area_w;
                        MAP_PURPLE
                    }
                }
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
        draw_stat(canvas, 16, 336, MAP_TEMPERATE, &format!("ORMAN/OVA:{:4.1}%", p_forest));
        draw_stat(canvas, 256, 336, MAP_DESERT, &format!("COL/SAVAN:{:4.1}%", p_desert));
        draw_stat(canvas, 16, 360, MAP_MOUNTAIN, &format!("DAG/VOLK: {:4.1}%", p_mtn));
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
