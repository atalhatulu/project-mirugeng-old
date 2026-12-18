//! Sol Üst Canlı Render Kontrol Paneli (`F4` ile açılır/kapanır; HUD sadeliğinde sade şeritler).

use mirugeng_render::hud::{
    HUD_BG, HUD_BORDER, HUD_BTN, HUD_BTN_HOVER, HUD_CYAN, HUD_GOLD, HUD_GREEN, HUD_MUTED, HUD_RED,
    HUD_WHITE,
};

use crate::MirugengApp;

pub const PANEL_W: usize = 380;
pub const PANEL_H: usize = 362;

pub struct RenderPanelState {
    pub open: bool,
    pub hovered_idx: Option<usize>,
}

impl Default for RenderPanelState {
    fn default() -> Self {
        Self {
            open: false,
            hovered_idx: None,
        }
    }
}

pub fn panel_hit_test(px: f32, py: f32, ext_w: u32, ext_h: u32) -> Option<usize> {
    let ox = (ext_w as i32 - PANEL_W as i32) / 2;
    let oy = (ext_h as i32 - PANEL_H as i32) / 2;
    let lx = px as i32 - ox;
    let ly = py as i32 - oy;
    if !(0..(PANEL_W as i32)).contains(&lx) {
        return None;
    }
    for i in 0..10usize {
        let y0 = 38 + i as i32 * 30;
        if ly >= y0 && ly < y0 + 26 {
            return Some(i);
        }
    }
    None
}

impl MirugengApp {
    pub(crate) fn toggle_render_panel(&mut self) {
        if self.menu_open {
            self.menu_open = false;
        }
        if self.hotbar.catalog_open {
            self.hotbar.catalog_open = false;
        }
        self.render_panel.open = !self.render_panel.open;
        self.render_panel.hovered_idx = None;
        self.build.paint_held = false;
        self.set_cursor_lock(!self.render_panel.open);
        self.menu_dirty = true;
        self.audio.play(crate::audio::SoundId::UiClick);
    }

    pub(crate) fn activate_render_panel_item(&mut self, idx: usize, delta: i32) {
        let step = if delta >= 0 { 1 } else { -1 };
        match idx {
            0 => self.shadows_enabled = !self.shadows_enabled,
            1 => {
                self.gi_quality = (self.gi_quality as i32 + step).rem_euclid(4) as u8;
                self.gi_dirty = true;
            }
            2 => {
                let next = (self.mirror_bounces as i32 - 1 + step).rem_euclid(4) + 1;
                self.mirror_bounces = next as u32;
            }
            3 => {
                self.fsr_mode = (self.fsr_mode as i32 + step).rem_euclid(4) as u8;
            }
            4 => {
                self.cloud_mode = (self.cloud_mode as i32 + step).rem_euclid(4) as u32;
            }
            5 => self.god_rays_enabled = !self.god_rays_enabled,
            6 => self.bloom_enabled = !self.bloom_enabled,
            7 => self.auto_exposure_enabled = !self.auto_exposure_enabled,
            8 => {
                self.weather.cycle_mode();
            }
            9 => self.path_tracing = !self.path_tracing,
            _ => return,
        }
        self.audio.play(crate::audio::SoundId::UiClick);
        self.menu_dirty = true;
    }

    pub(crate) fn refresh_render_panel(&mut self) {
        self.hud_canvas.clear();
        let c = &mut self.hud_canvas;
        c.fill_rect(0, 0, PANEL_W, PANEL_H, HUD_BG);
        c.draw_rect_border(0, 0, PANEL_W, PANEL_H, 1, HUD_BORDER);
        for &(cx, cy) in &[
            (8usize, 8usize),
            (PANEL_W - 9, 8),
            (8, PANEL_H - 9),
            (PANEL_W - 9, PANEL_H - 9),
        ] {
            c.fill_rect(cx - 2, cy, 5, 1, HUD_BORDER);
            c.fill_rect(cx, cy - 2, 1, 5, HUD_BORDER);
        }
        let hdr = format!("RENDER | {:.0} FPS ({:.1} MS)", self.current_fps, self.current_frame_ms);
        let hx = PANEL_W.saturating_sub(hdr.chars().count() * 12) / 2;
        c.draw_text_at(hx, 10, &hdr, HUD_WHITE, 2);

        let on_off = |b: bool| -> (&'static str, u8) {
            if b { ("ACIK", HUD_GREEN) } else { ("KAPALI", HUD_RED) }
        };
        let gi_lbl = match self.gi_quality {
            3 => ("YUKSEK", HUD_GREEN),
            2 => ("ORTA", HUD_GOLD),
            1 => ("DUSUK", HUD_CYAN),
            _ => ("KAPALI", HUD_RED),
        };
        let fsr_lbl = match self.fsr_mode {
            1 => ("KALITE 77%", HUD_GREEN),
            2 => ("DENGELI 67%", HUD_GOLD),
            3 => ("PERF 59%", HUD_CYAN),
            _ => ("KAPALI", HUD_MUTED),
        };
        let cld_lbl = match self.cloud_mode {
            3 => ("YUKSEK", HUD_GREEN),
            2 => ("ORTA", HUD_GOLD),
            1 => ("DUSUK", HUD_CYAN),
            _ => ("KAPALI", HUD_RED),
        };
        let bnc_s = format!("{}", self.mirror_bounces);

        let rows: [(&str, (&str, u8)); 10] = [
            ("GOLGE", on_off(self.shadows_enabled)),
            ("3B ISIK", gi_lbl),
            ("AYNA SEKME", (&bnc_s, HUD_CYAN)),
            ("FSR", fsr_lbl),
            ("BULUT", cld_lbl),
            ("HUZME", on_off(self.god_rays_enabled)),
            ("BLOOM", on_off(self.bloom_enabled)),
            ("POZLAMA", on_off(self.auto_exposure_enabled)),
            ("HAVA", (self.weather.mode.label(), HUD_GOLD)),
            ("PATH TRACING", on_off(self.path_tracing)),
        ];

        for (i, &(lbl, (val, vcol))) in rows.iter().enumerate() {
            let y0 = 38 + i * 30;
            let hov = self.render_panel.hovered_idx == Some(i);
            c.fill_rect(14, y0, PANEL_W - 28, 26, if hov { HUD_BTN_HOVER } else { HUD_BTN });
            c.draw_rect_border(14, y0, PANEL_W - 28, 26, 1, if hov { HUD_CYAN } else { HUD_BORDER });
            c.draw_text_at(24, y0 + 6, lbl, HUD_WHITE, 2);
            let vw = val.chars().count() * 12;
            c.draw_text_at(PANEL_W - 24 - vw, y0 + 6, val, vcol, 2);
        }

        let foot = "SOL/SAG TIK: DEGISTIR  |  F4/ESC: KAPAT";
        let fx = PANEL_W.saturating_sub(foot.chars().count() * 6) / 2;
        c.draw_text_at(fx, 345, foot, HUD_MUTED, 1);

        if let Some(state) = self.render.as_mut() {
            state.pipeline.update_hud(self.hud_canvas.as_bytes());
        }
    }
}
