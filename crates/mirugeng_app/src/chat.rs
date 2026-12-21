//! Sohbet & Komut Konsolu (Enter) ve Creative / Survival oyun modları.
//! `hud.frag` sol-alt konsol bölgesi (`hud_data` y = 200..372) üzerine çizilir.

use mirugeng_render::hud::{
    DebugHudCanvas, HUD_BG, HUD_CYAN, HUD_GOLD, HUD_GREEN, HUD_INPUT_BG, HUD_MUTED, HUD_RED,
    HUD_WHITE, HUD_WIDTH,
};

use crate::catalog::CATALOG_ITEMS;
use crate::inventory::max_stack_for;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameMode {
    Survival,
    Creative,
}

impl GameMode {
    pub fn label(self) -> &'static str {
        match self {
            GameMode::Survival => "SURVIVAL",
            GameMode::Creative => "CREATIVE",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatLineKind {
    Info,
    Error,
    Command,
    Success,
}

#[derive(Debug, Clone)]
pub struct ChatLine {
    pub text: String,
    pub kind: ChatLineKind,
}

pub struct ChatState {
    pub open: bool,
    pub input: String,
    pub lines: Vec<ChatLine>,
    pub history: Vec<String>,
    pub history_idx: Option<usize>,
    pub show_timer: f32,
}

impl Default for ChatState {
    fn default() -> Self {
        Self {
            open: false,
            input: String::new(),
            lines: vec![ChatLine {
                text: "KONSOL HAZIR. /HELP ILE KOMUTLARI GOR.".to_string(),
                kind: ChatLineKind::Info,
            }],
            history: Vec::new(),
            history_idx: None,
            show_timer: 0.0,
        }
    }
}

impl ChatState {
    pub fn push_line(&mut self, text: &str, kind: ChatLineKind) {
        self.lines.push(ChatLine {
            text: text.to_string(),
            kind,
        });
        if self.lines.len() > 96 {
            let drop_n = self.lines.len() - 96;
            self.lines.drain(0..drop_n);
        }
    }

    pub fn record_history(&mut self, cmd: &str) {
        if self.history.last().map(String::as_str) != Some(cmd) {
            self.history.push(cmd.to_string());
            if self.history.len() > 64 {
                self.history.remove(0);
            }
        }
        self.history_idx = None;
    }

    pub fn recall_history(&mut self, delta: i32) {
        if self.history.is_empty() {
            return;
        }
        let cur = self.history_idx.unwrap_or(self.history.len());
        if delta < 0 {
            let next = cur.min(self.history.len()).saturating_sub(1);
            self.history_idx = Some(next);
            self.input = self.history[next].clone();
        } else {
            let next = cur.saturating_add(1);
            if next >= self.history.len() {
                self.history_idx = None;
                self.input.clear();
            } else {
                self.history_idx = Some(next);
                self.input = self.history[next].clone();
            }
        }
    }

    /// Komut yazarken gösterilecek tamamlama önerileri (ilk kelime komut, ikinci kelime argüman).
    pub fn suggestions(&self) -> Vec<String> {
        const COMMANDS: &[(&str, &[&str])] = &[
            ("gamemode", &["gm"]),
            ("give", &["ver"]),
            ("clear", &["temizle"]),
            ("time", &["zaman"]),
            ("weather", &["hava"]),
            ("tp", &["teleport", "isinla"]),
            ("heal", &["iyilestir", "can"]),
            ("save", &["kaydet"]),
            ("load", &["yukle"]),
            ("seed", &["tohum"]),
            ("run", &["script", "exec"]),
            ("help", &["?", "yardim"]),
        ];
        const ITEM_SUGGESTIONS: &[&str] = &[
            "TAS", "AHSAP", "KUMTASI", "BAZALT", "TOPRAK", "CIMEN", "KUM", "KAR", "BUZ",
            "LUMEN", "AYNA", "PRIZMA", "YIKIM",
        ];
        let raw = self.input.trim_start();
        let body = raw.strip_prefix('/').unwrap_or(raw);
        if let Some(ws_idx) = body.find(char::is_whitespace) {
            let cmd = body[..ws_idx].to_ascii_lowercase();
            let rest = body[ws_idx..].trim_start();
            if rest.contains(char::is_whitespace) {
                return Vec::new();
            }
            let prefix = rest.to_ascii_lowercase();
            return match cmd.as_str() {
                "gamemode" | "gm" => ["CREATIVE", "SURVIVAL"]
                    .into_iter()
                    .filter(|s| s.to_ascii_lowercase().starts_with(&prefix))
                    .map(str::to_string)
                    .collect(),
                "give" | "ver" => ITEM_SUGGESTIONS
                    .iter()
                    .filter(|s| s.to_ascii_lowercase().starts_with(&prefix))
                    .map(|s| (*s).to_string())
                    .take(12)
                    .collect(),
                "time" | "zaman" => ["DAY", "NOON", "SUNSET", "NIGHT"]
                    .into_iter()
                    .filter(|s| s.to_ascii_lowercase().starts_with(&prefix))
                    .map(str::to_string)
                    .collect(),
                "weather" | "hava" => ["CLEAR", "RAIN", "SNOW", "STORM", "AUTO"]
                    .into_iter()
                    .filter(|s| s.to_ascii_lowercase().starts_with(&prefix))
                    .map(str::to_string)
                    .collect(),
                _ => Vec::new(),
            };
        }
        let prefix = body.to_ascii_lowercase();
        if prefix.is_empty() {
            return Vec::new();
        }
        COMMANDS
            .iter()
            .filter(|&&(name, aliases)| {
                name.starts_with(&prefix)
                    || aliases.iter().any(|a| a.starts_with(&prefix))
            })
            .map(|&(name, _)| name.to_ascii_uppercase())
            .collect()
    }

    /// Tab ile ilk öneriyi uygular; öneri yoksa false döner.
    pub fn apply_first_suggestion(&mut self) -> bool {
        let Some(first) = self.suggestions().into_iter().next() else {
            return false;
        };
        let trimmed = self.input.trim_start();
        let leading_ws_len = self.input.len() - trimmed.len();
        let leading_ws = self.input[..leading_ws_len].to_string();
        let (slash, body) = if let Some(rest) = trimmed.strip_prefix('/') {
            ("/", rest)
        } else {
            ("", trimmed)
        };
        let replacement = first.to_ascii_lowercase();
        if let Some(ws_idx) = body.find(char::is_whitespace) {
            let cmd = &body[..ws_idx];
            let after = &body[ws_idx..];
            let rest = after.trim_start();
            let ws_len = after.len() - rest.len();
            self.input = format!(
                "{}{}{}{}{} ",
                leading_ws,
                slash,
                cmd,
                &after[..ws_len],
                replacement
            );
        } else {
            self.input = format!("{}{}{} ", leading_ws, slash, replacement);
        }
        true
    }

    fn wrapped_lines(&self) -> Vec<(String, u8)> {
        let mut out = Vec::new();
        for line in &self.lines {
            let color = match line.kind {
                ChatLineKind::Info => HUD_WHITE,
                ChatLineKind::Error => HUD_RED,
                ChatLineKind::Command => HUD_CYAN,
                ChatLineKind::Success => HUD_GREEN,
            };
            for piece in wrap_chars(&line.text, 80) {
                out.push((piece, color));
            }
        }
        out
    }

    /// `hud.frag` sol-alt konsol bölgesi: canvas y = 200..372.
    pub fn draw(&self, canvas: &mut DebugHudCanvas) {
        if !self.open && self.show_timer <= 0.0 {
            return;
        }
        let lines = self.wrapped_lines();
        if self.open {
            canvas.draw_text_at(
                8,
                204,
                "TAB:ONERI  ENTER:GONDER  ESC:KAPAT  /HELP",
                HUD_MUTED,
                1,
            );
            let max_lines = 7usize;
            let start_idx = lines.len().saturating_sub(max_lines);
            let visible = &lines[start_idx..];
            let start_y = 315i32 - (visible.len() as i32) * 14;
            for (i, (text, color)) in visible.iter().enumerate() {
                let y = (start_y + i as i32 * 14).max(216) as usize;
                let w = (text.chars().count() * 6 + 10).min(HUD_WIDTH - 8);
                canvas.fill_rect(4, y.saturating_sub(1), w, 12, HUD_BG);
                canvas.draw_text_at(8, y, text, *color, 1);
            }
            let sugg = self.suggestions();
            if !sugg.is_empty() {
                let line = format!("ONERI: {}   [TAB]", sugg.join("  "));
                let pieces = wrap_chars(&line, 80);
                for (si, piece) in pieces.iter().take(2).enumerate() {
                    let y = 321 + si * 12;
                    let w = (piece.chars().count() * 6 + 10).min(HUD_WIDTH - 8);
                    canvas.fill_rect(4, y.saturating_sub(1), w, 12, HUD_BG);
                    canvas.draw_text_at(8, y, piece, HUD_GOLD, 1);
                }
            }
            canvas.fill_rect(4, 344, HUD_WIDTH - 8, 24, HUD_INPUT_BG);
            canvas.draw_rect_border(4, 344, HUD_WIDTH - 8, 24, 1, HUD_CYAN);
            let shown = format!("> {}_", self.input);
            canvas.draw_text_at(10, 353, &shown, HUD_WHITE, 1);
        } else if self.show_timer > 0.0 {
            let max_lines = 4usize;
            let start_idx = lines.len().saturating_sub(max_lines);
            let visible = &lines[start_idx..];
            let start_y = 366i32 - (visible.len() as i32) * 14;
            for (i, (text, color)) in visible.iter().enumerate() {
                let y = (start_y + i as i32 * 14).max(200) as usize;
                let w = (text.chars().count() * 6 + 10).min(HUD_WIDTH - 8);
                canvas.fill_rect(4, y.saturating_sub(1), w, 12, HUD_BG);
                canvas.draw_text_at(8, y, text, *color, 1);
            }
        }
    }
}

fn wrap_chars(text: &str, max_chars: usize) -> Vec<String> {
    if text.is_empty() {
        return vec![String::new()];
    }
    let mut out = Vec::new();
    let mut cur = String::new();
    for ch in text.chars() {
        if cur.chars().count() >= max_chars {
            out.push(std::mem::take(&mut cur));
        }
        cur.push(ch);
    }
    if !cur.is_empty() || out.is_empty() {
        out.push(cur);
    }
    out
}

fn parse_item_name(raw: &str) -> Option<usize> {
    let s = raw.trim().to_ascii_lowercase();
    if let Ok(idx) = s.parse::<usize>() {
        if idx < CATALOG_ITEMS.len() {
            return Some(idx);
        }
    }
    let alias = match s.as_str() {
        "destroy" | "yikim" | "fizik" | "gravity" | "tool" | "alet" => 0,
        "stone" | "tas" => 1,
        "wood" | "ahsap" => 2,
        "redsandstone" | "sandstone" | "kumtasi" | "kizilkumtasi" => 3,
        "basalt" | "bazalt" => 4,
        "dirt" | "toprak" => 5,
        "grass" | "cimen" => 6,
        "sand" | "kum" => 7,
        "snow" | "kar" => 8,
        "ice" | "buz" | "packedice" | "buzblok" => 9,
        "light" | "lumen" | "isik" | "isikkuresi" => 10,
        "mirror" | "ayna" | "krom" => 11,
        "prism" | "prizma" => 12,
        _ => return None,
    };
    Some(alias)
}

fn parse_tp_coords(rest: &str) -> Option<glam::DVec3> {
    let mut parts = rest.split_whitespace();
    let x = parts.next()?.parse::<f64>().ok()?;
    let y = parts.next()?.parse::<f64>().ok()?;
    let z = parts.next()?.parse::<f64>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    let pos = glam::DVec3::new(x, y, z);
    if !pos.is_finite() {
        return None;
    }
    Some(pos)
}

fn parse_weather_arg(raw: &str) -> Option<crate::weather::WeatherMode> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "clear" | "acik" | "gunesli" => Some(crate::weather::WeatherMode::Clear),
        "rain" | "yagmur" => Some(crate::weather::WeatherMode::Rain),
        "snow" | "kar" => Some(crate::weather::WeatherMode::Snow),
        "storm" | "firtina" => Some(crate::weather::WeatherMode::Storm),
        "auto" | "oto" | "biyom" => Some(crate::weather::WeatherMode::AutoBiome),
        _ => None,
    }
}

impl crate::MirugengApp {
    pub(crate) fn open_chat(&mut self) {
        if self.menu_open || self.inventory.open {
            return;
        }
        self.chat.open = true;
        self.chat.input.clear();
        self.chat.history_idx = None;
        self.pressed_keys.clear();
        self.right_mouse_looking = false;
        self.stop_hold_mining();
        self.build.paint_held = false;
        self.build.last_paint_pos = None;
        self.set_cursor_lock(true);
        self.menu_dirty = true;
        self.audio.play(crate::audio::SoundId::UiClick);
    }

    pub(crate) fn close_chat(&mut self) {
        if !self.chat.open {
            return;
        }
        self.chat.open = false;
        self.chat.input.clear();
        self.chat.history_idx = None;
        if !self.chat.lines.is_empty() {
            self.chat.show_timer = self.chat.show_timer.max(4.0);
        }
        self.menu_dirty = true;
        self.audio.play(crate::audio::SoundId::UiClick);
    }

    pub(crate) fn submit_chat_input(&mut self) {
        let raw = self.chat.input.trim().to_string();
        if raw.is_empty() {
            self.close_chat();
            return;
        }
        self.chat.record_history(&raw);
        self.chat
            .push_line(&format!("> {}", raw), ChatLineKind::Command);
        for part in raw.split(';').map(str::trim).filter(|s| !s.is_empty()) {
            self.execute_chat_command_depth(part, 0);
        }
        self.chat.input.clear();
        self.chat.history_idx = None;
        self.chat.open = false;
        self.chat.show_timer = 8.0;
        self.menu_dirty = true;
    }

    fn execute_chat_command_depth(&mut self, raw: &str, depth: u8) {
        let trimmed = raw.trim();
        let cmd = trimmed.strip_prefix('/').unwrap_or(trimmed).trim();
        if cmd.is_empty() {
            return;
        }
        let (name_raw, rest) = match cmd.find(char::is_whitespace) {
            Some(i) => (&cmd[..i], cmd[i..].trim()),
            None => (cmd, ""),
        };
        let name = name_raw.to_ascii_lowercase();
        match name.as_str() {
            "help" | "?" | "yardim" => {
                self.chat
                    .push_line("/GAMEMODE CREATIVE|SURVIVAL (/GM C|S) | /GIVE <ESYA> [ADET]", ChatLineKind::Info);
                self.chat.push_line(
                    "/CLEAR | /TIME DAY|NOON|SUNSET|NIGHT | /WEATHER CLEAR|RAIN|SNOW|STORM",
                    ChatLineKind::Info,
                );
                self.chat.push_line(
                    "/TP <X> <Y> <Z> | /HEAL | /SAVE | /LOAD | /SEED | /RUN A; B",
                    ChatLineKind::Info,
                );
                self.chat.push_line(
                    "KOMUTLARI ';' ILE DE ZINCIRLEYEBILIRSIN: /GM C; GIVE TAS 64",
                    ChatLineKind::Info,
                );
            }
            "gamemode" | "gm" => {
                let arg = rest
                    .split_whitespace()
                    .next()
                    .unwrap_or("")
                    .to_ascii_lowercase();
                let mode = match arg.as_str() {
                    "creative" | "c" | "1" | "yaratici" => Some(GameMode::Creative),
                    "survival" | "s" | "0" | "hayatta" | "manuel" => Some(GameMode::Survival),
                    _ => None,
                };
                if let Some(mode) = mode {
                    self.set_game_mode(mode);
                } else {
                    self.chat
                        .push_line("KULLANIM: /GAMEMODE CREATIVE|SURVIVAL", ChatLineKind::Error);
                }
            }
            "give" | "ver" => {
                let mut parts = rest.split_whitespace();
                let item = parts.next().and_then(parse_item_name);
                let Some(item) = item else {
                    self.chat
                        .push_line("KULLANIM: /GIVE <ESYA> [ADET]", ChatLineKind::Error);
                    return;
                };
                let count = parts
                    .next()
                    .and_then(|s| s.parse::<u32>().ok())
                    .unwrap_or(1)
                    .max(1);
                let leftover = self.inventory.add_item(item, count);
                let given = count.saturating_sub(leftover);
                if given > 0 {
                    self.apply_active_hotbar_item();
                    self.chat.push_line(
                        &format!("VERILDI: {} x{}", CATALOG_ITEMS[item].name, given),
                        ChatLineKind::Success,
                    );
                    self.menu_dirty = true;
                }
                if leftover > 0 {
                    self.chat.push_line(
                        &format!("ENVANTER DOLU: {} SIGMADI", leftover),
                        ChatLineKind::Error,
                    );
                }
            }
            "clear" | "temizle" => {
                self.inventory.clear();
                self.inventory.cursor_stack = None;
                self.apply_active_hotbar_item();
                self.chat
                    .push_line("ENVANTER TEMIZLENDI.", ChatLineKind::Success);
                self.menu_dirty = true;
            }
            "time" | "zaman" => {
                let arg = rest
                    .split_whitespace()
                    .last()
                    .unwrap_or("")
                    .to_ascii_lowercase();
                let angle = match arg.as_str() {
                    "day" | "gunduz" | "sabah" | "morning" => Some(0.26f32),
                    "noon" | "ogle" | "oglen" => Some(std::f32::consts::FRAC_PI_2),
                    "sunset" | "aksam" | "gunbatimi" => Some(2.75f32),
                    "night" | "gece" | "midnight" => Some(-std::f32::consts::FRAC_PI_2),
                    _ => None,
                };
                if let Some(a) = angle {
                    self.auto_sun = false;
                    self.sun_angle = a;
                    self.chat
                        .push_line(&format!("ZAMAN: {}", arg.to_ascii_uppercase()), ChatLineKind::Success);
                    self.menu_dirty = true;
                } else {
                    self.chat.push_line(
                        "KULLANIM: /TIME DAY|NOON|SUNSET|NIGHT",
                        ChatLineKind::Error,
                    );
                }
            }
            "save" | "kaydet" => {
                self.save_game_now(true);
            }
            "load" | "yukle" => {
                self.load_game_from_disk();
            }
            "heal" | "iyilestir" | "can" => {
                self.vitals.health = 100.0;
                self.vitals.energy = 100.0;
                self.vitals.hunger = 100.0;
                self.vitals.thirst = 100.0;
                self.chat
                    .push_line("TUM DEGERLER YENILENDI (100/100).", ChatLineKind::Success);
                self.menu_dirty = true;
            }
            "tp" | "teleport" | "isinla" => {
                if let Some(pos) = parse_tp_coords(rest) {
                    self.player.feet_pos = pos;
                    self.player.vel_y = 0.0;
                    self.player.glide_vel = glam::Vec3::ZERO;
                    self.player.grounded = false;
                    self.chat.push_line(
                        &format!("ISINLANDI: {:.1}, {:.1}, {:.1}", pos.x, pos.y, pos.z),
                        ChatLineKind::Success,
                    );
                    self.menu_dirty = true;
                } else {
                    self.chat
                        .push_line("KULLANIM: /TP <X> <Y> <Z>", ChatLineKind::Error);
                }
            }
            "weather" | "hava" => {
                let arg = rest.split_whitespace().next().unwrap_or("");
                if let Some(mode) = parse_weather_arg(arg) {
                    self.weather.mode = mode;
                    self.chat.push_line(
                        &format!("HAVA DURUMU: {}", mode.label()),
                        ChatLineKind::Success,
                    );
                    self.menu_dirty = true;
                } else {
                    self.chat.push_line(
                        "KULLANIM: /WEATHER CLEAR|RAIN|SNOW|STORM",
                        ChatLineKind::Error,
                    );
                }
            }
            "seed" | "tohum" => {
                self.chat
                    .push_line(&format!("DUNYA SEED: {}", self.seed), ChatLineKind::Info);
            }
            "run" | "script" | "exec" => {
                if depth >= 4 {
                    self.chat
                        .push_line("SCRIPT DERINLIGI ASILDI.", ChatLineKind::Error);
                    return;
                }
                if rest.is_empty() {
                    self.chat
                        .push_line("KULLANIM: /RUN KOMUT1; KOMUT2", ChatLineKind::Error);
                    return;
                }
                for part in rest.split(';').map(str::trim).filter(|s| !s.is_empty()) {
                    self.execute_chat_command_depth(part, depth + 1);
                }
            }
            _ => {
                self.chat.push_line(
                    &format!("BILINMEYEN KOMUT: {}  (/HELP)", name_raw),
                    ChatLineKind::Error,
                );
            }
        }
    }

    pub(crate) fn set_game_mode(&mut self, mode: GameMode) {
        if self.game_mode == mode {
            self.chat
                .push_line(&format!("ZATEN {} MODUNDASIN.", mode.label()), ChatLineKind::Info);
            return;
        }
        self.game_mode = mode;
        self.stop_hold_mining();
        self.build.paint_held = false;
        self.build.drag_start = None;
        self.build.last_paint_pos = None;
        match mode {
            GameMode::Survival => {
                // Manuel Survival her zaman boş envanterle başlar; Creative paleti taşınmaz.
                self.inventory.clear();
                self.inventory.cursor_stack = None;
                self.inventory.active_slot = 0;
                self.inventory.ui_tab = 0;
                self.inventory.hover_slot = None;
                self.inventory.craft_hover = None;
                // Yıkım/Fizik ve İnşa modları Creative'e özeldir.
                if self.debris.has_held_body() {
                    let _ = self.debris.release_held_body();
                }
                self.tool_mode = crate::build_mode::ToolMode::DestroyPhysics;
            }
            GameMode::Creative => {
                let was_empty = self.inventory.is_empty();
                if self.inventory.count_item(0) == 0 {
                    let _ = self.inventory.add_item(0, 1);
                }
                if was_empty {
                    // Creative paleti: tüm eşyalardan birer dolu yığın (kg kapasitesine göre).
                    for item in 1..CATALOG_ITEMS.len() {
                        let count = max_stack_for(item);
                        let _ = self.inventory.add_item(item, count);
                    }
                }
            }
        }
        self.apply_active_hotbar_item();
        self.menu_dirty = true;
        self.audio.play(crate::audio::SoundId::ItemPickup);
        self.chat
            .push_line(&format!("GAMEMODE: {}", mode.label()), ChatLineKind::Success);
        println!("[Mirugeng] Gamemode: {}", mode.label());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_chat_history_recall_and_item_aliases() {
        let mut chat = ChatState::default();
        chat.record_history("/give tas 10");
        chat.record_history("/gamemode creative");
        chat.recall_history(-1);
        assert_eq!(chat.input, "/gamemode creative");
        chat.recall_history(-1);
        assert_eq!(chat.input, "/give tas 10");
        chat.recall_history(1);
        assert_eq!(chat.input, "/gamemode creative");
        chat.recall_history(1);
        assert_eq!(chat.input, "");
        assert_eq!(parse_item_name("tas"), Some(1));
        assert_eq!(parse_item_name("LUMEN"), Some(10));
        assert_eq!(parse_item_name("12"), Some(12));
        assert_eq!(parse_item_name("yokboyle"), None);
    }

    #[test]
    fn test_chat_command_suggestions_and_tab_completion() {
        let mut chat = ChatState::default();
        chat.input = "/gam".to_string();
        assert_eq!(chat.suggestions(), vec!["GAMEMODE".to_string()]);
        assert!(chat.apply_first_suggestion());
        assert_eq!(chat.input, "/gamemode ");
        chat.input = "/gm c".to_string();
        assert_eq!(chat.suggestions(), vec!["CREATIVE".to_string()]);
        assert!(chat.apply_first_suggestion());
        assert_eq!(chat.input, "/gm creative ");
        chat.input = "/give ta".to_string();
        assert!(chat.suggestions().iter().any(|s| s == "TAS"));
        chat.input = "/zzz".to_string();
        assert!(chat.suggestions().is_empty());
    }

    #[test]
    fn test_wrap_chars_bounds() {
        let chunks = wrap_chars(&"A".repeat(165), 80);
        assert_eq!(chunks.len(), 3);
        assert!(chunks.iter().all(|c| c.chars().count() <= 80));
    }

    #[test]
    fn test_expanded_command_parsing_and_suggestions() {
        assert_eq!(
            parse_tp_coords("10.5 85 -20.25"),
            Some(glam::DVec3::new(10.5, 85.0, -20.25))
        );
        assert_eq!(parse_tp_coords("NaN 10 20"), None);
        assert_eq!(parse_tp_coords("10 inf 20"), None);
        assert_eq!(parse_tp_coords("10 20"), None);
        assert_eq!(parse_tp_coords("10 20 30 40"), None);

        assert_eq!(parse_weather_arg("clear"), Some(crate::weather::WeatherMode::Clear));
        assert_eq!(parse_weather_arg("RAIN"), Some(crate::weather::WeatherMode::Rain));
        assert_eq!(parse_weather_arg("snow"), Some(crate::weather::WeatherMode::Snow));
        assert_eq!(parse_weather_arg("storm"), Some(crate::weather::WeatherMode::Storm));
        assert_eq!(parse_weather_arg("auto"), Some(crate::weather::WeatherMode::AutoBiome));
        assert_eq!(parse_weather_arg("unknown"), None);

        let mut chat = ChatState::default();
        for (prefix, expected) in [
            ("/sa", "SAVE"),
            ("/lo", "LOAD"),
            ("/hea", "HEAL"),
            ("/tp", "TP"),
            ("/wea", "WEATHER"),
            ("/see", "SEED"),
        ] {
            chat.input = prefix.to_string();
            assert!(
                chat.suggestions().iter().any(|s| s == expected),
                "expected suggestion {expected} for {prefix}, got {:?}",
                chat.suggestions()
            );
        }

        chat.input = "/weather s".to_string();
        let w_sugg = chat.suggestions();
        assert!(w_sugg.iter().any(|s| s == "SNOW"));
        assert!(w_sugg.iter().any(|s| s == "STORM"));
        assert!(chat.apply_first_suggestion());
        assert_eq!(chat.input, "/weather snow ");
    }
}
