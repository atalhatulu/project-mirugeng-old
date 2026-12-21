//! `Esc` Ayarlar Menüsü ve Debug HUD çizim modülü.

use glam::Vec3;
use mirugeng_render::hud::{HUD_BG, HUD_BORDER, HUD_BTN, HUD_BTN_HOVER, HUD_SHADOW};
use mirugeng_render::{
    DebugHudCanvas, MeshFrameStats, HUD_CYAN, HUD_GOLD, HUD_GREEN, HUD_HEIGHT, HUD_MUTED, HUD_RED,
    HUD_WHITE, HUD_WIDTH,
};

pub const MENU_TAB_GENEL: usize = 100;
#[allow(dead_code)]
pub const MENU_TAB_DEBUG: usize = 105;
#[allow(dead_code)]
pub const MENU_TAB_SAVE: usize = 106;
pub const MENU_TAB_BUILD: usize = 107;
const MENU_TAB_COUNT: usize = 8;

fn menu_tab_width() -> i32 {
    (488 - 24 - (MENU_TAB_COUNT as i32 - 1) * 4) / MENU_TAB_COUNT as i32
}

pub struct MenuViewState<'a> {
    pub tab: u8,
    pub lod_radii: [i32; mirugeng_voxel::LOD_COUNT],
    pub fog_density_mult: f32,
    pub forest_mist_mult: f32,
    pub chunk_drain_per_frame: usize,
    pub forward_shift_ratio: f32,
    pub weather_label: &'a str,
    pub wireframe: bool,
    pub cloud_mode: u32,
    pub gi_quality: u8,
    pub cloud_min_y: f32,
    pub cloud_max_y: f32,
    pub cloud_coverage: f32,
    pub shadows_enabled: bool,
    pub hiz_cull_enabled: bool,
    pub cirrus_enabled: bool,
    pub water_enabled: bool,
    pub greedy_meshing_enabled: bool,
    pub view_mode_label: &'a str,
    pub show_chunk_borders: bool,
    pub fsr_mode: u8,
    pub mirror_bounces: u32,
    pub god_rays_enabled: bool,
    pub bloom_enabled: bool,
    pub auto_exposure_enabled: bool,
    pub path_tracing: bool,
    pub auto_sun: bool,
    pub sun_phase: &'a str,
    pub fly_mode: bool,
    pub windowed_mode: bool,
    pub window_res_label: &'a str,
    pub save_file_exists: bool,
    pub creative_mode: bool,
    pub world_seed: u64,
    pub build_shape: crate::build_mode::BuildShape,
    pub build_axis: crate::build_mode::BuildAxisMode,
    pub build_size_idx: [usize; 3],
    pub weight_heatmap: bool,
    pub carve_sphere: bool,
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

#[derive(Clone)]
pub struct BuildPanelView {
    pub title: String,
    pub extents: String,
    pub cost: String,
    pub status: String,
    pub invalid: bool,
    pub warning: bool,
    pub shape: crate::build_mode::BuildShape,
}

pub struct HudViewState<'a> {
    pub seed: u64,
    pub fps: f32,
    pub fps_history: &'a [f32; 96],
    pub fps_hist_idx: usize,
    pub frame_ms: f32,
    pub extent_w: u32,
    pub extent_h: u32,
    pub pos: Vec3,
    pub mode_label: &'a str,
    pub stats: MeshFrameStats,
    pub stream_pending: usize,
    pub frustum_frozen: bool,
    pub cpu_pct: f32,
    pub gpu_pct: Option<u32>,
    pub ram_mb: f32,
    pub hw_vram_mb: Option<f32>,
    pub sun_angle: f32,
    pub time_scale: f32,
    pub yaw_deg: f32,
    pub pitch_deg: f32,
    pub ground_y: f32,
    pub holding_body: bool,
    pub held_voxels: Option<usize>,
    pub held_mass_kg: Option<f32>,
    pub held_mat_label: Option<&'a str>,
    pub build_hud_label: Option<&'a str>,
    pub build_hud_invalid: bool,
    pub build_panel: Option<BuildPanelView>,
    pub debug_lod_colors: bool,
    pub show_chunk_borders: bool,
    pub edited_delta_chunks: usize,
    pub loaded_edited_chunks: usize,
    pub pending_gpu_uploads: usize,
    pub creative_mode: bool,
}

pub fn menu_row_count(tab: u8) -> usize {
    match tab {
        1 => 6,  // LOD: 4 kademe + FSR + sıfırla
        2 => 9,  // SIS/CHK
        3 => 7,  // SES
        4 => 9,  // BULUT
        5 => 11, // DEBUG + render anahtarları
        6 => 6,  // KAYIT / DUNYA
        7 => 11, // INSA
        _ => 11, // GENEL
    }
}

pub fn menu_hit_test(px: f32, py: f32, ext_w: u32, ext_h: u32, tab: u8) -> Option<usize> {
    let ox = (ext_w as i32 - HUD_WIDTH as i32) / 2;
    let oy = (ext_h as i32 - HUD_HEIGHT as i32) / 2;
    let lx = px as i32 - ox;
    let ly = py as i32 - oy;
    if !(24..488).contains(&lx) {
        return None;
    }
    // Üst sekme çubuğu (y = 58..82): 7 sekme (GENEL..KAYIT)
    if (58..82).contains(&ly) {
        let tab_w = menu_tab_width();
        let stride = tab_w + 4;
        let rel = lx - 24;
        let t = (rel / stride).clamp(0, (MENU_TAB_COUNT as i32) - 1);
        if rel - t * stride < tab_w {
            return Some(MENU_TAB_GENEL + t as usize);
        }
        return None;
    }
    for i in 0..menu_row_count(tab) {
        let y0 = 88 + i as i32 * 32;
        if ly >= y0 && ly < y0 + 28 {
            return Some(i);
        }
    }
    None
}

fn draw_menu_rows(
    canvas: &mut DebugHudCanvas,
    rows: &[(&str, Option<(&str, u8)>, u8)],
    hovered: Option<usize>,
) {
    for (i, (label, val, col)) in rows.iter().enumerate() {
        let y0 = 88 + i * 32;
        canvas.draw_button(24, y0, 464, 28, label, *val, hovered == Some(i), *col);
    }
}

fn format_lod_range_label(lod: usize, r: i32) -> String {
    let vox_m = mirugeng_voxel::LOD_VOXEL_M[lod.min(mirugeng_voxel::LOD_COUNT - 1)];
    let span = 32.0 * vox_m;
    let meters = (r as f32 + 0.5) * 2.0 * span;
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

    // 8 Üst Sekme: GENEL | LOD | SIS/CHK | SES | BULUT | DEBUG | KAYIT | INSA
    let tabs = [
        ("GENEL", 0u8),
        ("LOD", 1u8),
        ("SIS/CHK", 2u8),
        ("SES", 3u8),
        ("BULUT", 4u8),
        ("DEBUG", 5u8),
        ("KAYIT", 6u8),
        ("INSA", 7u8),
    ];
    let tab_w = menu_tab_width() as usize;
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
        const VOX_TAGS: [&str; 4] = [
            "L0 (12.5CM MIKRO)",
            "L1 (25CM YAKIN)",
            "L2 (50CM ORTA)",
            "L3 (1.0M UZAK UFUK)",
        ];
        for lod in 0..4usize {
            let y0 = 88 + lod * 32;
            let val_s = format_lod_range_label(lod, st.lod_radii[lod]);
            let val_col = if lod == 0 {
                HUD_CYAN
            } else if lod <= 2 {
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
        let fsr_val = match st.fsr_mode {
            1 => ("KALITE 77%", HUD_GREEN),
            2 => ("DENGELI 67%", HUD_GOLD),
            3 => ("PERF 59%", HUD_CYAN),
            _ => ("KAPALI", HUD_MUTED),
        };
        canvas.draw_button(
            24,
            88 + 4 * 32,
            464,
            28,
            "FSR OLCEKLEME",
            Some(fsr_val),
            st.hovered_idx == Some(4),
            HUD_WHITE,
        );
        canvas.draw_button(
            24,
            88 + 5 * 32,
            464,
            28,
            "VARSAYILANA SIFIRLA (YUKSEK)",
            None,
            st.hovered_idx == Some(5),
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
        draw_menu_rows(canvas, &rows, st.hovered_idx);
    } else if st.tab == 2 {
        let fog_pct = format!("{}%", (st.fog_density_mult * 100.0).round() as i32);
        let mist_pct = format!("{}%", (st.forest_mist_mult * 100.0).round() as i32);
        let chunk_spd = format!("{} / KARE", st.chunk_drain_per_frame);
        let shift_pct = format!("{}%", (st.forward_shift_ratio * 100.0).round() as i32);
        let wire_val = on_off(st.wireframe, HUD_GOLD, HUD_WHITE);
        let rows: [(&str, Option<(&str, u8)>, u8); 9] = [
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
            ("TELKAFES (WIREFRAME)", Some(wire_val), HUD_WHITE),
            ("VARSAYILANA SIFIRLA", None, HUD_GOLD),
            ("DEVAM ET (ESC)", None, HUD_GREEN),
            ("OYUNDAN CIK", None, HUD_RED),
        ];
        draw_menu_rows(canvas, &rows, st.hovered_idx);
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
        draw_menu_rows(canvas, &rows, st.hovered_idx);
    } else if st.tab == 5 {
        let water_val = on_off(st.water_enabled, HUD_GREEN, HUD_RED);
        let greedy_val = on_off(st.greedy_meshing_enabled, HUD_GREEN, HUD_RED);
        let hiz_val = on_off(st.hiz_cull_enabled, HUD_GREEN, HUD_RED);
        let heat_val = on_off(st.weight_heatmap, HUD_GREEN, HUD_RED);
        let chk_val = on_off(st.show_chunk_borders, HUD_CYAN, HUD_WHITE);
        let huzme_val = on_off(st.god_rays_enabled, HUD_GREEN, HUD_RED);
        let bloom_val = on_off(st.bloom_enabled, HUD_GREEN, HUD_RED);
        let poz_val = on_off(st.auto_exposure_enabled, HUD_GREEN, HUD_RED);
        let pt_val = on_off(st.path_tracing, HUD_GREEN, HUD_RED);
        let rows: [(&str, Option<(&str, u8)>, u8); 11] = [
            ("SU YUZEYI", Some(water_val), HUD_WHITE),
            ("GREEDY MESHING", Some(greedy_val), HUD_WHITE),
            ("GPU HI-Z CULLING", Some(hiz_val), HUD_WHITE),
            ("AGIRLIK/SICAKLIK HARITASI", Some(heat_val), HUD_WHITE),
            ("GORUNUM RENGI", Some((st.view_mode_label, HUD_GOLD)), HUD_WHITE),
            ("CHUNK SINIRI", Some(chk_val), HUD_WHITE),
            ("ISIK HUZMESI", Some(huzme_val), HUD_WHITE),
            ("BLOOM", Some(bloom_val), HUD_WHITE),
            ("OTO POZLAMA", Some(poz_val), HUD_WHITE),
            ("PATH TRACING (P)", Some(pt_val), HUD_WHITE),
            ("VARSAYILANA SIFIRLA", None, HUD_GOLD),
        ];
        draw_menu_rows(canvas, &rows, st.hovered_idx);
    } else if st.tab == 7 {
        let max_i = crate::CARVE_BOX_SIZES_M.len().saturating_sub(1);
        let sx = format!("{:.2}M", crate::CARVE_BOX_SIZES_M[st.build_size_idx[0].min(max_i)]);
        let sy = format!("{:.2}M", crate::CARVE_BOX_SIZES_M[st.build_size_idx[1].min(max_i)]);
        let sz = format!("{:.2}M", crate::CARVE_BOX_SIZES_M[st.build_size_idx[2].min(max_i)]);
        let shp = st.build_shape.label();
        let axs = st.build_axis.label();
        let carve_s = if st.carve_sphere { "KURE" } else { "KUP" };
        let items: [(&str, Option<(&str, u8)>, u8); 11] = [
            ("SEKIL", Some((shp, HUD_CYAN)), HUD_WHITE),
            ("EKSEN MODU", Some((axs, HUD_CYAN)), HUD_WHITE),
            ("BOYUT X", Some((&sx, HUD_GOLD)), HUD_WHITE),
            ("BOYUT Y", Some((&sy, HUD_GOLD)), HUD_WHITE),
            ("BOYUT Z", Some((&sz, HUD_GOLD)), HUD_WHITE),
            ("TUM BOYUTLARI DEGISTIR", None, HUD_GOLD),
            ("SON INSA HAMLESINI GERI AL", None, HUD_GOLD),
            ("GERI ALINANI ILERI AL", None, HUD_GREEN),
            ("BEKLEYEN SECIMI IPTAL ET", None, HUD_CYAN),
            ("KIRMA SEKLI", Some((carve_s, HUD_CYAN)), HUD_WHITE),
            ("DEVAM ET (ESC)", None, HUD_GREEN),
        ];
        draw_menu_rows(canvas, &items, st.hovered_idx);
    } else if st.tab == 6 {
        let file_val = if st.save_file_exists {
            ("VAR", HUD_GREEN)
        } else {
            ("YOK", HUD_MUTED)
        };
        let mode_val = if st.creative_mode {
            ("CREATIVE", HUD_GOLD)
        } else {
            ("SURVIVAL", HUD_GREEN)
        };
        let seed_s = format!("{}", st.world_seed);
        let items: [(&str, Option<(&str, u8)>, u8); 6] = [
            ("DURUMU KAYDET", Some(("SIMDI", HUD_CYAN)), HUD_WHITE),
            ("SON KAYDI YUKLE", Some(("YUKLE", HUD_GOLD)), HUD_WHITE),
            ("YENI DUNYA OLUSTUR", Some(("SIFIRLA", HUD_GOLD)), HUD_WHITE),
            ("OYUN MODU", Some(mode_val), HUD_WHITE),
            ("KAYIT DOSYASI", Some(file_val), HUD_WHITE),
            ("DUNYA TOHUMU (SEED)", Some((&seed_s, HUD_CYAN)), HUD_WHITE),
        ];
        draw_menu_rows(canvas, &items, st.hovered_idx);
    } else {
        let screen_val = if st.windowed_mode {
            ("PENCERE", HUD_CYAN)
        } else {
            ("TAM EKRAN", HUD_GREEN)
        };
        let res_val = (st.window_res_label, HUD_GOLD);
        let cld_val = on_off(st.cloud_mode > 0, HUD_GREEN, HUD_RED);
        let csm_val = on_off(st.shadows_enabled, HUD_GREEN, HUD_RED);
        let gi_val = match st.gi_quality {
            3 => ("YUKSEK", HUD_GREEN),
            2 => ("ORTA", HUD_GOLD),
            1 => ("DUSUK", HUD_CYAN),
            _ => ("KAPALI", HUD_RED),
        };
        let auto_val = on_off(st.auto_sun, HUD_GREEN, HUD_WHITE);
        let sun_val = (st.sun_phase, HUD_GOLD);
        let fly_val = on_off(st.fly_mode, HUD_GREEN, HUD_WHITE);
        let mirror_s = format!("{}", st.mirror_bounces);

        let items: [(&str, Option<(&str, u8)>, u8); 11] = [
            ("DEVAM ET (ESC)", None, HUD_GREEN),
            ("EKRAN MODU (F11)", Some(screen_val), HUD_WHITE),
            ("COZUNURLUK", Some(res_val), HUD_WHITE),
            ("BULUTLAR (MAX)", Some(cld_val), HUD_WHITE),
            ("GOLGELER (CSM)", Some(csm_val), HUD_WHITE),
            ("3B ISIK (LUMEN GI)", Some(gi_val), HUD_WHITE),
            ("GUN/GECE DONGUSU", Some(auto_val), HUD_WHITE),
            ("ZAMAN / GUNES", Some(sun_val), HUD_WHITE),
            ("AYNA SEKME", Some((&mirror_s, HUD_CYAN)), HUD_WHITE),
            ("UCUS MODU (FLY)", Some(fly_val), HUD_WHITE),
            ("OYUNDAN CIK", None, HUD_RED),
        ];
        draw_menu_rows(canvas, &items, st.hovered_idx);
    }

    canvas.fill_rect(24, 446, 464, 1, HUD_SHADOW);
    canvas.draw_text_at(
        24,
        458,
        "SOL/SAG TIK:AYAR | ESC:KAPAT | KAYIT/YUKLE: ESC > KAYIT",
        HUD_MUTED,
        1,
    );
}

fn draw_build_shape_icon(
    canvas: &mut DebugHudCanvas,
    x: usize,
    y: usize,
    size: usize,
    shape: crate::build_mode::BuildShape,
    color: u8,
) {
    canvas.fill_rect(x, y, size, size, HUD_BG);
    canvas.draw_rect_border(x, y, size, size, 1, HUD_BORDER);
    match shape {
        crate::build_mode::BuildShape::Box => {
            canvas.fill_rect(x + 6, y + 6, size - 12, size - 12, color);
            canvas.draw_rect_border(x + 6, y + 6, size - 12, size - 12, 1, HUD_WHITE);
        }
        crate::build_mode::BuildShape::Sphere => {
            let r = (size as f32 - 5.0) * 0.5;
            let c = (size as f32) * 0.5 - 0.5;
            for py in 0..size {
                for px in 0..size {
                    let dx = px as f32 - c;
                    let dy = py as f32 - c;
                    let d = (dx * dx + dy * dy).sqrt();
                    if (d - r).abs() <= 1.7 {
                        canvas.set_pixel(x + px, y + py, color);
                    }
                }
            }
        }
        crate::build_mode::BuildShape::HollowBox => {
            canvas.draw_rect_border(x + 6, y + 6, size - 12, size - 12, 3, color);
            canvas.draw_rect_border(x + 6, y + 6, size - 12, size - 12, 1, HUD_WHITE);
        }
        crate::build_mode::BuildShape::Ramp => {
            let steps = 6usize;
            let sw = (size - 8) / steps;
            for i in 0..steps {
                let h = ((i + 1) * (size - 8)) / steps;
                let bx = x + 4 + i * sw;
                let by = y + 4 + (size - 8 - h);
                canvas.fill_rect(bx, by, sw.saturating_sub(1).max(1), h, color);
            }
        }
        crate::build_mode::BuildShape::Cylinder => {
            let rx = (size as f32 - 10.0) * 0.5;
            let cx = (size as f32) * 0.5 - 0.5;
            let top_y = 6usize;
            let bot_y = size.saturating_sub(7);
            canvas.fill_rect(x + 6, y + top_y + 2, size - 12, bot_y - top_y - 2, color);
            for px in 5..(size - 5) {
                let dx = (px as f32 - cx) / rx.max(1.0);
                if dx * dx <= 1.0 {
                    let dy = ((1.0 - dx * dx).sqrt() * 2.5).round() as isize;
                    canvas.set_pixel(x + px, (y as isize + top_y as isize - dy).max(0) as usize, HUD_WHITE);
                    canvas.set_pixel(x + px, (y as isize + top_y as isize + dy).max(0) as usize, HUD_WHITE);
                    canvas.set_pixel(x + px, (y as isize + bot_y as isize + dy).max(0) as usize, HUD_WHITE);
                }
            }
        }
        crate::build_mode::BuildShape::HollowCylinder => {
            let rx = (size as f32 - 10.0) * 0.5;
            let irx = (rx - 4.0).max(2.0);
            let cx = (size as f32) * 0.5 - 0.5;
            let top_y = 7usize;
            let bot_y = size.saturating_sub(7);
            // Side walls
            canvas.fill_rect(x + 6, y + top_y + 2, 4, bot_y - top_y - 2, color);
            canvas.fill_rect(x + size - 10, y + top_y + 2, 4, bot_y - top_y - 2, color);
            // Outer top/bottom rims
            for px in 5..(size - 5) {
                let dx = (px as f32 - cx) / rx.max(1.0);
                if dx * dx <= 1.0 {
                    let dy = ((1.0 - dx * dx).sqrt() * 3.0).round() as isize;
                    canvas.set_pixel(x + px, (y as isize + top_y as isize - dy).max(0) as usize, HUD_WHITE);
                    canvas.set_pixel(x + px, (y as isize + top_y as isize + dy).max(0) as usize, color);
                    canvas.set_pixel(x + px, (y as isize + bot_y as isize + dy).max(0) as usize, HUD_WHITE);
                }
                let idx = (px as f32 - cx) / irx;
                if idx * idx <= 1.0 {
                    let idy = ((1.0 - idx * idx).sqrt() * 1.6).round() as isize;
                    canvas.set_pixel(x + px, (y as isize + top_y as isize - idy).max(0) as usize, HUD_WHITE);
                    canvas.set_pixel(x + px, (y as isize + top_y as isize + idy).max(0) as usize, HUD_WHITE);
                }
            }
        }
        crate::build_mode::BuildShape::Cone => {
            let cx = (size as f32) * 0.5 - 0.5;
            let top_y = 5usize;
            let bot_y = size.saturating_sub(8);
            let h = (bot_y - top_y).max(1) as f32;
            let max_rx = (size as f32 - 12.0) * 0.5;
            for py in top_y..=bot_y {
                let t = (py - top_y) as f32 / h;
                let half_w = (t * max_rx).round() as isize;
                let x0 = (cx - half_w as f32).round().max(3.0) as usize;
                let x1 = (cx + half_w as f32).round().min((size - 4) as f32) as usize;
                if x1 >= x0 {
                    canvas.fill_rect(x + x0, y + py, x1 - x0 + 1, 1, color);
                    canvas.set_pixel(x + x0, y + py, HUD_WHITE);
                    canvas.set_pixel(x + x1, y + py, HUD_WHITE);
                }
            }
            for px in 5..(size - 5) {
                let dx = (px as f32 - cx) / max_rx.max(1.0);
                if dx * dx <= 1.0 {
                    let dy = ((1.0 - dx * dx).sqrt() * 2.5).round() as isize;
                    canvas.set_pixel(x + px, (y as isize + bot_y as isize + dy).max(0) as usize, HUD_WHITE);
                }
            }
        }
    }
}

pub fn draw_debug_hud(canvas: &mut DebugHudCanvas, h: &HudViewState<'_>) {
    let frz_tag = if h.frustum_frozen { " [FRZ]" } else { "" };
    let fps_col = if h.fps >= 55.0 {
        HUD_WHITE
    } else if h.fps >= 35.0 {
        HUD_GOLD
    } else {
        HUD_RED
    };

    // Sol üst — Kompakt Grup 1: Motor, FPS ve GPU süresi
    let l_top = format!(
        "MIRUGENG {:.0} FPS ({:.0}MS) | GPU {:.0}MS{}",
        h.fps, h.frame_ms, h.stats.gpu_ms_total, frz_tag
    );

    // Sol üst — Kompakt Grup 2: Konum, bakış yönü, blok ve yükseklik
    let bx = (h.pos.x / 0.0625).floor() as i64;
    let by = (h.pos.y / 0.0625).floor() as i64;
    let bz = (h.pos.z / 0.0625).floor() as i64;
    let yaw_norm = h.yaw_deg.rem_euclid(360.0);
    let dir_lbl = if !(45.0..315.0).contains(&yaw_norm) {
        "DOGU"
    } else if yaw_norm < 135.0 {
        "GUNEY"
    } else if yaw_norm < 225.0 {
        "BATI"
    } else {
        "KUZEY"
    };
    let gnd_msl = h.ground_y - mirugeng_voxel::LANDSCAPE_WATER_Y_M;
    let above_gnd = (h.pos.y - h.ground_y).max(0.0);
    let l_pos = format!(
        "XYZ {:.1} {:.1} {:.1} | {} | YAW {:.0} PITCH {:.0}",
        h.pos.x, h.pos.y, h.pos.z, dir_lbl, h.yaw_deg, h.pitch_deg
    );
    let l_blk = format!(
        "BLOK {} {} {} | ZEMIN {:+.1}M | YERDEN {:.1}M",
        bx, by, bz, gnd_msl, above_gnd
    );

    // Sol üst — Kompakt Grup 3: Saat ve hareket modu
    let total_hours = ((h.sun_angle / std::f32::consts::TAU) * 24.0 + 6.0).rem_euclid(24.0);
    let hh = total_hours.floor() as u32 % 24;
    let mm = ((total_hours.fract()) * 60.0).floor() as u32 % 60;
    let period = match hh {
        5..=7 => "SAFAK",
        8..=11 => "SABAH",
        12..=15 => "OGLE",
        16..=18 => "IKINDI",
        19..=20 => "AKSAM",
        _ => "GECE",
    };
    let l_time = format!(
        "SAAT {:02}:{:02} {} ({:.0}X) | {}",
        hh, mm, period, h.time_scale, h.mode_label
    );

    // Sağ üst — Kompakt Grup 1: Bellek ve donanım
    let gpu_pct_str = h
        .gpu_pct
        .map(|g| format!("{g}%"))
        .unwrap_or_else(|| "-".to_string());
    let vram_mb = h.hw_vram_mb.unwrap_or(h.stats.vram_total_mb);
    let r_sys1 = if vram_mb >= 1024.0 {
        format!(
            "RAM {:.0}MB CPU {:.0}% | GPU {} VRAM {:.2}GB",
            h.ram_mb,
            h.cpu_pct,
            gpu_pct_str,
            vram_mb / 1024.0
        )
    } else {
        format!(
            "RAM {:.0}MB CPU {:.0}% | GPU {} VRAM {:.0}MB",
            h.ram_mb, h.cpu_pct, gpu_pct_str, vram_mb
        )
    };

    // Sağ üst — Kompakt Grup 2: Chunk, üçgen ve akış kuyruğu
    let tri_m = h.stats.rendered_triangles as f32 / 1_000_000.0;
    let r_sys2 = format!(
        "CHUNK {}/{} | UCGEN {:.2}M | HIZ {}",
        h.stats.rendered_chunks,
        h.stats.total_chunks,
        tri_m,
        h.stats.hiz_culled_draws
    );
    let r_sys3 = format!(
        "AKIS {} | GOLGE {:.1} ARAZI {:.1} BULUT {:.1}MS",
        h.stream_pending, h.stats.gpu_ms_shadow, h.stats.gpu_ms_terrain, h.stats.gpu_ms_clouds
    );
    let r_res = format!("{}X{} SEED {}", h.extent_w, h.extent_h, h.seed);

    canvas.clear();

    // Sol sütun: 1x kompakt font, 13 px satır aralığı (toplam yükseklik ~70 px / 176)
    canvas.draw_hud_bar_left_small(6, &l_top, fps_col);
    canvas.draw_hud_bar_left_small(19, &l_pos, HUD_WHITE);
    canvas.draw_hud_bar_left_small(32, &l_blk, HUD_WHITE);
    canvas.draw_hud_bar_left_small(45, &l_time, HUD_WHITE);

    let context_hint = if h.build_hud_label.is_some() {
        "SAG TIK:BASLAT/BITIR | TEKER:BOYUT | ORTA:IPTAL/GERI AL | ESC:IPTAL"
    } else if h.holding_body {
        "SAG:BIRAK SOL:FIRLAT TEKER:MESAFE Q+FARE:DONDUR X:DIK K:KAYNAT"
    } else if h.creative_mode {
        "SOL TUT:KAZ SAG:BLOK AL B:KURE/KUP TEKER:BOYUT ENTER:KONSOL"
    } else {
        "SOL TUT:AGAC KES / BLOK KIR | I:INSA F:MOD TAB:ENVANTER ENTER:KONSOL"
    };
    canvas.draw_hud_bar_left_small(61, context_hint, HUD_MUTED);

    // İnşa modu kompakt şema paneli (şekil ikonu + ölçü + maliyet/stok + durum)
    if let Some(bp) = &h.build_panel {
        let border = if bp.invalid { HUD_RED } else { HUD_CYAN };
        canvas.fill_rect(8, 78, 320, 88, HUD_BG);
        canvas.draw_rect_border(8, 78, 320, 88, 1, border);
        canvas.draw_text_at(16, 84, &bp.title, if bp.invalid { HUD_RED } else { HUD_WHITE }, 1);
        canvas.draw_text_at(16, 98, &bp.extents, HUD_WHITE, 1);
        canvas.draw_text_at(16, 112, &bp.cost, HUD_MUTED, 1);
        canvas.draw_text_at(
            16,
            126,
            &bp.status,
            if bp.invalid {
                HUD_RED
            } else if bp.warning {
                HUD_GOLD
            } else {
                HUD_GREEN
            },
            1,
        );
        canvas.draw_text_at(16, 140, "SAG:BASLAT/BITIR | ORTA:IPTAL | ESC:INSA", HUD_MUTED, 1);
        draw_build_shape_icon(canvas, 338, 86, 48, bp.shape, border);
        let shp_lbl = bp.shape.label();
        canvas.draw_text_at(338, 142, shp_lbl, HUD_CYAN, 1);
    }

    // Tanı katmanı paneli (V: LOD renkleri / F10: chunk + düzenlenmiş chunk çerçevesi)
    if h.debug_lod_colors || h.show_chunk_borders {
        let px = 136usize;
        let py = mirugeng_render::hud::HUD_RIGHT_Y + 104;
        canvas.fill_rect(px, py, 368, 64, HUD_BG);
        canvas.draw_rect_border(px, py, 368, 64, 1, HUD_BORDER);
        let mut ly = py + 5;
        canvas.draw_text_at(px + 8, ly, "TANI KATMANI | ESC > DEBUG: GORUNUM / CHUNK SINIRI", HUD_CYAN, 1);
        ly += 12;
        if h.debug_lod_colors {
            canvas.draw_text_at(
                px + 8,
                ly,
                "LOD0=YESIL L1=CAMGOBI L2=SARI L3=TURUNCU L4=KIRMIZI",
                HUD_WHITE,
                1,
            );
            ly += 12;
        }
        if h.show_chunk_borders {
            canvas.draw_text_at(
                px + 8,
                ly,
                "DUZENLENMIS CHUNK=MACENTA | ALT 2M=CAMGOBI 16M=SARI",
                HUD_WHITE,
                1,
            );
            ly += 12;
        }
        let info = format!(
            "KAYITLI EDIT CHUNK:{} | YUKLU:{} | GPU KUY:{}",
            h.edited_delta_chunks, h.loaded_edited_chunks, h.pending_gpu_uploads
        );
        canvas.draw_text_at(px + 8, ly, &info, HUD_GOLD, 1);
    }

    // Sağ sütun: 1x kompakt satırlar
    canvas.draw_hud_bar_right_small(6, &r_sys1, HUD_WHITE);
    canvas.draw_hud_bar_right_small(19, &r_sys2, HUD_WHITE);
    canvas.draw_hud_bar_right_small(32, &r_sys3, HUD_CYAN);

    let n_hist = h.fps_history.len();
    let mut min_fps = f32::INFINITY;
    let mut max_fps = 0.0f32;
    let mut sum_fps = 0.0f32;
    for &s in h.fps_history {
        min_fps = min_fps.min(s);
        max_fps = max_fps.max(s);
        sum_fps += s;
    }
    let avg_fps = sum_fps / n_hist as f32;
    let r_fps_stats = format!(
        "FPS MIN {:.0} ORT {:.0} MAX {:.0}",
        min_fps, avg_fps, max_fps
    );
    canvas.draw_hud_bar_right_small(45, &r_fps_stats, fps_col);
    canvas.draw_hud_bar_right_small(71, &r_res, HUD_MUTED);

    // Kompakt FPS alan grafiği (120x28 -> 300x70 ekran px; sağa yaslı, y_buf = 60..88)
    let chart_w = 120usize;
    let chart_h = 28usize;
    let chart_x = HUD_WIDTH - 8 - chart_w;
    let chart_y = mirugeng_render::hud::HUD_RIGHT_Y + 60;
    canvas.fill_rect(chart_x, chart_y, chart_w, chart_h, HUD_BG);
    canvas.draw_rect_border(chart_x, chart_y, chart_w, chart_h, 1, HUD_BORDER);

    let plot_x = chart_x + 3;
    let plot_y = chart_y + 3;
    let plot_w = chart_w - 6;
    let plot_h = chart_h - 6;
    let scale_max = max_fps.max(120.0);
    // 60 / 30 FPS ince kesik referans çizgileri
    for &(ref_fps, ref_col) in &[(60.0f32, HUD_MUTED), (30.0f32, HUD_RED)] {
        if ref_fps < scale_max {
            let ry = plot_y + plot_h - ((ref_fps / scale_max) * plot_h as f32).round() as usize;
            if ry >= plot_y && ry < plot_y + plot_h {
                for dx in (plot_x..plot_x + plot_w).step_by(4) {
                    canvas.fill_rect(dx, ry, 1, 1, ref_col);
                }
            }
        }
    }
    // İnce, renk-kodlu FPS eğrisi (altında yarı saydam dolgu)
    let mut prev_py: Option<usize> = None;
    for i in 0..n_hist {
        let sample = h.fps_history[(h.fps_hist_idx + i) % n_hist].clamp(0.0, scale_max);
        let bh = ((sample / scale_max) * plot_h as f32)
            .round()
            .clamp(1.0, plot_h as f32) as usize;
        let py = plot_y + plot_h - bh;
        let col = if sample >= 55.0 {
            HUD_GREEN
        } else if sample >= 35.0 {
            HUD_GOLD
        } else {
            HUD_RED
        };
        let x0 = plot_x + i * plot_w / n_hist;
        let x1 = plot_x + ((i + 1) * plot_w / n_hist).max(i * plot_w / n_hist + 1);
        let w = (x1 - x0).min(plot_x + plot_w - x0).max(1);
        if let Some(p_y) = prev_py {
            let y_lo = p_y.min(py);
            let y_hi = p_y.max(py);
            canvas.fill_rect(x0, y_lo, w, y_hi - y_lo + 1, col);
        } else {
            canvas.fill_rect(x0, py, w, 1, col);
        }
        prev_py = Some(py);
    }

    // Kompakt GPU geçiş payları çubuğu (120x6, sağa yaslı, y_buf = 94..100)
    let gy = mirugeng_render::hud::HUD_RIGHT_Y + 94;
    let gpu_x = chart_x;
    let gpu_w = chart_w;
    canvas.fill_rect(gpu_x, gy, gpu_w, 6, HUD_BG);
    canvas.draw_rect_border(gpu_x, gy, gpu_w, 6, 1, HUD_MUTED);
    let gpu_tot = h.stats.gpu_ms_total.max(0.05);
    let segs: [(f32, u8); 5] = [
        (h.stats.gpu_ms_shadow, HUD_GOLD),
        (h.stats.gpu_ms_terrain, HUD_GREEN),
        (h.stats.gpu_ms_water, HUD_CYAN),
        (h.stats.gpu_ms_clouds, HUD_WHITE),
        (h.stats.gpu_ms_post, HUD_RED),
    ];
    let mut cur_x = gpu_x + 1;
    let inner_w = gpu_w - 2;
    for (ms, col) in segs {
        let sw = ((ms / gpu_tot) * inner_w as f32).round() as usize;
        let clamped_w = sw.min((gpu_x + gpu_w - 1).saturating_sub(cur_x));
        if clamped_w > 0 {
            canvas.fill_rect(cur_x, gy + 1, clamped_w, 4, col);
            cur_x += clamped_w;
        }
    }

    // İnşa modu paneli çizildiyse crosshair tekrarı gösterilmez; değilse tutulan/bakılan blok bilgisi
    if let Some(build_lbl) = h.build_hud_label {
        if h.build_panel.is_none() {
            canvas.draw_crosshair_bar(
                build_lbl,
                if h.build_hud_invalid { HUD_RED } else { HUD_CYAN },
            );
        }
    } else if let Some(vox_cnt) = h.held_voxels {
        let mat_tag = h.held_mat_label.unwrap_or("BLOK");
        let label = match h.held_mass_kg {
            Some(kg) if kg >= 10.0 => format!("{vox_cnt} VOX | {:.0} KG | {mat_tag}", kg),
            Some(kg) if kg >= 0.05 => format!("{vox_cnt} VOX | {:.1} KG | {mat_tag}", kg),
            _ => format!("{vox_cnt} VOX | {mat_tag}"),
        };
        canvas.draw_crosshair_bar(&label, HUD_WHITE);
    }
}


/// GTA tarzı basılı tutulan döner mod çarkı: `F` basılıyken fare yönüyle mod seçilir.
pub fn draw_mode_wheel(
    canvas: &mut DebugHudCanvas,
    current: crate::build_mode::ToolMode,
    selected: usize,
) {
    canvas.clear();
    let cx = 256i32;
    let cy = 240i32;
    let outer_r = 168i32;
    let inner_r = 150i32;
    let outer_r2 = outer_r * outer_r;
    let inner_r2 = inner_r * inner_r;
    let cx0 = (cx - outer_r).max(0) as usize;
    let cx1 = (cx + outer_r).min(HUD_WIDTH as i32 - 1) as usize;
    let cy0 = (cy - outer_r).max(0) as usize;
    let cy1 = (cy + outer_r).min(HUD_HEIGHT as i32 - 1) as usize;
    for y in cy0..=cy1 {
        for x in cx0..=cx1 {
            let dx = x as i32 - cx;
            let dy = y as i32 - cy;
            let d2 = dx * dx + dy * dy;
            if d2 <= inner_r2 {
                canvas.set_pixel(x, y, HUD_BG);
            } else if d2 <= outer_r2 {
                canvas.set_pixel(x, y, HUD_BORDER);
            }
        }
    }
    let title = "MOD SEC";
    let tx = (HUD_WIDTH - title.chars().count() * 12) / 2;
    canvas.draw_text_at(tx, 108, title, HUD_WHITE, 2);
    let sub = "FARE YONU = SECIM  |  F BIRAK = UYGULA";
    let sx = (HUD_WIDTH - sub.chars().count() * 6) / 2;
    canvas.draw_text_at(sx, 136, sub, HUD_MUTED, 1);

    let modes = crate::build_mode::ToolMode::ALL;
    let n = modes.len().max(1);
    let orbit = 98.0f32;
    for (i, mode) in modes.iter().enumerate() {
        let ang = std::f32::consts::PI + (i as f32) * std::f32::consts::TAU / (n as f32);
        let card_cx = (cx as f32 + ang.cos() * orbit).round() as i32;
        let card_cy = (cy as f32 + ang.sin() * orbit).round() as i32;
        let w = 168usize;
        let h = 54usize;
        let x = (card_cx - w as i32 / 2).clamp(8, HUD_WIDTH as i32 - w as i32 - 8) as usize;
        let y = (card_cy - h as i32 / 2).clamp(80, 384) as usize;
        let is_sel = i == selected;
        let is_cur = *mode == current;
        canvas.fill_rect(x, y, w, h, if is_sel { HUD_BTN_HOVER } else { HUD_BTN });
        canvas.draw_rect_border(
            x,
            y,
            w,
            h,
            if is_sel { 2 } else { 1 },
            if is_sel {
                HUD_CYAN
            } else if is_cur {
                HUD_GREEN
            } else {
                HUD_BORDER
            },
        );
        let lbl = mode.label();
        let lbl_x = x + (w - lbl.chars().count() * 12) / 2;
        canvas.draw_text_at(
            lbl_x,
            y + 8,
            lbl,
            if is_sel { HUD_WHITE } else { HUD_MUTED },
            2,
        );
        let desc = mode.desc();
        let d_x = x + (w - desc.chars().count() * 6) / 2;
        canvas.draw_text_at(
            d_x,
            y + 35,
            desc,
            if is_sel { HUD_CYAN } else { HUD_MUTED },
            1,
        );
    }

    let cur_txt = format!("SIMDI: {}", current.label());
    let cur_x = (HUD_WIDTH - cur_txt.chars().count() * 6) / 2;
    canvas.draw_text_at(cur_x, 316, &cur_txt, HUD_GREEN, 1);
    let help = "I = HIZLI INSA/NORMAL GECISI  |  F = MOD CARKI";
    let help_x = (HUD_WIDTH - help.chars().count() * 6) / 2;
    canvas.draw_text_at(help_x, 332, help, HUD_MUTED, 1);
    let esc = "ESC = IPTAL";
    let esc_x = (HUD_WIDTH - esc.chars().count() * 6) / 2;
    canvas.draw_text_at(esc_x, 348, esc, HUD_MUTED, 1);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_menu_hit_test_only_hits_real_rows_of_active_tab() {
        // 1280x720: HUD sol-ust kosesi (384, 120)
        let hx = 384.0f32;
        let hy = 120.0f32;
        // DEBUG sekmesi 11 satir: son satir (10) tiklanabilir
        let row10_y = hy + 88.0 + 10.0 * 32.0 + 10.0;
        assert_eq!(menu_hit_test(hx + 100.0, row10_y, 1280, 720, 5), Some(10));
        // SES sekmesi 7 satir: bos 10. satir tiklanmamali
        assert_eq!(menu_hit_test(hx + 100.0, row10_y, 1280, 720, 3), None);
        // Ust sekme cubugu
        let tab_y = hy + 70.0;
        assert_eq!(
            menu_hit_test(hx + 30.0, tab_y, 1280, 720, 0),
            Some(MENU_TAB_GENEL)
        );
        let tab_center = |idx: usize| {
            hx + 24.0
                + idx as f32 * (menu_tab_width() as f32 + 4.0)
                + menu_tab_width() as f32 * 0.5
        };
        assert_eq!(
            menu_hit_test(tab_center(7), tab_y, 1280, 720, 0),
            Some(MENU_TAB_BUILD)
        );
        assert_eq!(
            menu_hit_test(tab_center(6), tab_y, 1280, 720, 0),
            Some(MENU_TAB_SAVE)
        );
        assert_eq!(
            menu_hit_test(tab_center(5), tab_y, 1280, 720, 0),
            Some(MENU_TAB_DEBUG)
        );
    }
}
