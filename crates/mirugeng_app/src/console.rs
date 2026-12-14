//! Minecraft tarzı sohbet ve komut satırı konsolu (`/gamemode`, `/time`, `/weather`, `/give`, `/tp`, `/fly`, `/help`).

use std::time::Instant;

use mirugeng_render::hud::{
    HUD_BG, HUD_CYAN, HUD_GOLD, HUD_INPUT_BG, HUD_MUTED, HUD_RED, HUD_WHITE, HUD_WIDTH,
};
use mirugeng_render::DebugHudCanvas;

use crate::inventory::ItemKind;
use crate::weather::WeatherMode;

const MAX_INPUT_LEN: usize = 64;
const MAX_LOG_LINES: usize = 6;

#[derive(Clone, Debug)]
pub struct ConsoleMessage {
    pub text: String,
    pub is_error: bool,
    pub created: Instant,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ConsoleAction {
    SetGameMode { survival: bool },
    SetTime(f32),
    SetWeather(WeatherMode),
    GiveItem { item: Option<ItemKind>, count: u32 },
    Teleport(f64, f64, f64),
    ToggleFly,
    Heal,
    ClearLog,
    Help,
    Chat(String),
    Error(String),
}

pub struct ConsoleState {
    pub open: bool,
    pub input: String,
    pub log: Vec<ConsoleMessage>,
    pub history: Vec<String>,
    pub history_idx: Option<usize>,
}

impl Default for ConsoleState {
    fn default() -> Self {
        Self::new()
    }
}

pub const COMMAND_SUGGESTIONS: &[(&str, &str)] = &[
    ("gamemode creative", "YARATICI MOD (SINIRSIZ)"),
    ("gamemode survival", "HAYATTA KALMA MODU"),
    ("gm c", "KISAYOL: YARATICI MOD"),
    ("gm s", "KISAYOL: HAYATTA KALMA"),
    ("give tas 64", "TAS BLOK VER"),
    ("give ahsap 64", "AHSAP BLOK VER"),
    ("give fener 4", "FENER VER"),
    ("give all 64", "TUM ESYALARDAN 64 VER"),
    ("heal", "CAN + ACLIK + ENERJI FULL"),
    ("time day", "SAATI GUNDUZ YAP"),
    ("time night", "SAATI GECE YAP"),
    ("weather clear", "HAVAYI ACIK YAP"),
    ("weather rain", "YAGMURU BASLAT"),
    ("weather snow", "KAR YAGDIR"),
    ("fly", "UCUS MODU AC/KAPAT"),
    ("tp 0 80 0", "KOORDINATA ISINLAN"),
    ("clear", "SOHBETI TEMIZLE"),
    ("help", "KOMUT LISTESI"),
];

impl ConsoleState {
    pub fn new() -> Self {
        Self {
            open: false,
            input: String::new(),
            log: Vec::new(),
            history: Vec::new(),
            history_idx: None,
        }
    }

    pub fn open_with(&mut self, prefix: &str) {
        self.open = true;
        self.input.clear();
        self.input.push_str(prefix);
        self.history_idx = None;
    }

    pub fn close(&mut self) {
        self.open = false;
        self.input.clear();
        self.history_idx = None;
    }

    pub fn push_char(&mut self, ch: char) {
        if self.input.len() >= MAX_INPUT_LEN || !ch.is_ascii() || ch.is_control() {
            return;
        }
        self.input.push(ch);
        self.history_idx = None;
    }

    pub fn backspace(&mut self) {
        self.input.pop();
        self.history_idx = None;
    }

    pub fn history_up(&mut self) {
        if self.history.is_empty() {
            return;
        }
        let next = match self.history_idx {
            None => self.history.len() - 1,
            Some(0) => 0,
            Some(i) => i - 1,
        };
        self.history_idx = Some(next);
        self.input = self.history[next].clone();
    }

    pub fn history_down(&mut self) {
        let Some(idx) = self.history_idx else {
            return;
        };
        if idx + 1 >= self.history.len() {
            self.history_idx = None;
            self.input.clear();
        } else {
            self.history_idx = Some(idx + 1);
            self.input = self.history[idx + 1].clone();
        }
    }

    pub fn push_log(&mut self, text: impl Into<String>, is_error: bool) {
        self.log.push(ConsoleMessage {
            text: text.into().to_ascii_uppercase(),
            is_error,
            created: Instant::now(),
        });
        if self.log.len() > MAX_LOG_LINES {
            let drop_n = self.log.len() - MAX_LOG_LINES;
            self.log.drain(0..drop_n);
        }
    }

    pub fn suggestions(&self) -> Vec<(&'static str, &'static str)> {
        let raw = self.input.trim();
        let q = raw.strip_prefix('/').unwrap_or(raw).to_ascii_lowercase();
        if q.is_empty() {
            return COMMAND_SUGGESTIONS.iter().take(6).copied().collect();
        }
        let mut out: Vec<(&'static str, &'static str)> = Vec::new();
        for &(cmd, desc) in COMMAND_SUGGESTIONS {
            if cmd.starts_with(&q) {
                out.push((cmd, desc));
                if out.len() >= 6 {
                    return out;
                }
            }
        }
        for &(cmd, desc) in COMMAND_SUGGESTIONS {
            if !cmd.starts_with(&q) && cmd.contains(&q) {
                out.push((cmd, desc));
                if out.len() >= 6 {
                    break;
                }
            }
        }
        out
    }

    pub fn autocomplete(&mut self) -> bool {
        let list = self.suggestions();
        let Some((cmd, _)) = list.first() else {
            return false;
        };
        let keep_slash = self.input.trim_start().starts_with('/');
        self.input.clear();
        if keep_slash {
            self.input.push('/');
        }
        self.input.push_str(cmd);
        self.history_idx = None;
        true
    }

    pub fn submit(&mut self) -> Option<ConsoleAction> {
        let raw = self.input.trim().to_string();
        self.close();
        if raw.is_empty() {
            return None;
        }
        if self.history.last().map(|s| s.as_str()) != Some(raw.as_str()) {
            self.history.push(raw.clone());
            if self.history.len() > 32 {
                self.history.remove(0);
            }
        }
        Some(parse_command(&raw))
    }
}

fn parse_item_alias(s: &str) -> Option<ItemKind> {
    match s {
        "tas" | "stone" => Some(ItemKind::StoneBlock),
        "ahsap" | "odun" | "wood" => Some(ItemKind::WoodBlock),
        "kutuk" | "log" => Some(ItemKind::Log),
        "cubuk" | "stick" => Some(ItemKind::Stick),
        "balta" | "tbalta" | "axe" | "woodaxe" => Some(ItemKind::WoodAxe),
        "kazma" | "tkazma" | "pickaxe" | "woodpickaxe" => Some(ItemKind::WoodPickaxe),
        "sbalta" | "tasbalta" | "stoneaxe" => Some(ItemKind::StoneAxe),
        "skazma" | "taskazma" | "stonepickaxe" => Some(ItemKind::StonePickaxe),
        "dbalta" | "demirbalta" | "ironaxe" => Some(ItemKind::IronAxe),
        "dkazma" | "demirkazma" | "ironpickaxe" => Some(ItemKind::IronPickaxe),
        "et" | "ciget" | "rawmeat" | "meat" => Some(ItemKind::RawMeat),
        "pismiset" | "biftek" | "cookedmeat" | "steak" => Some(ItemKind::CookedMeat),
        "tezgah" | "masa" | "workbench" | "crafting" => Some(ItemKind::Workbench),
        "ocak" | "firin" | "furnace" => Some(ItemKind::Furnace),
        "cevher" | "demircevher" | "ironore" | "ore" => Some(ItemKind::IronOre),
        "demir" | "kulce" | "iron" | "ironingot" | "ingot" => Some(ItemKind::IronIngot),
        "kum" | "kumtasi" | "sand" | "sandstone" => Some(ItemKind::SandstoneBlock),
        "bazalt" | "basalt" => Some(ItemKind::BasaltBlock),
        "cimen" | "grass" => Some(ItemKind::GrassBlock),
        "kar" | "snow" => Some(ItemKind::SnowBlock),
        "mesale" | "torch" => Some(ItemKind::Torch),
        "fener" | "lantern" => Some(ItemKind::Lantern),
        "kamp" | "campfire" => Some(ItemKind::Campfire),
        "sisik" | "sicak" | "warm" => Some(ItemKind::WarmLightBlock),
        "misik" | "mavi" | "cool" => Some(ItemKind::CoolLightBlock),
        "zisik" | "zumrut" | "emerald" => Some(ItemKind::EmeraldLightBlock),
        _ => None,
    }
}

/// Minecraft tarzı komut metnini ayrıştırır (`/` ile veya `/` olmadan doğrudan çalışır).
pub fn parse_command(raw: &str) -> ConsoleAction {
    let trimmed = raw.trim();
    let has_slash = trimmed.starts_with('/');
    let body = if has_slash { &trimmed[1..] } else { trimmed };
    let parts: Vec<String> = body
        .split_whitespace()
        .map(|s| s.to_ascii_lowercase())
        .collect();
    if parts.is_empty() {
        return if has_slash {
            ConsoleAction::Help
        } else {
            ConsoleAction::Chat(String::new())
        };
    }

    match parts[0].as_str() {
        "gamemode" | "gm" => match parts.get(1).map(|s| s.as_str()) {
            Some("creative" | "c" | "1" | "yaratici") => {
                ConsoleAction::SetGameMode { survival: false }
            }
            Some("survival" | "s" | "0" | "hayatta") => {
                ConsoleAction::SetGameMode { survival: true }
            }
            _ => ConsoleAction::Error("KULLANIM: GAMEMODE CREATIVE | SURVIVAL".to_string()),
        },
        "time" => {
            let arg = if parts.get(1).map(|s| s.as_str()) == Some("set") {
                parts.get(2).map(|s| s.as_str())
            } else {
                parts.get(1).map(|s| s.as_str())
            };
            match arg {
                Some("day" | "gunduz" | "sabah") => ConsoleAction::SetTime(0.45),
                Some("noon" | "ogle") => ConsoleAction::SetTime(1.45),
                Some("sunset" | "aksam") => ConsoleAction::SetTime(0.05),
                Some("night" | "gece") => ConsoleAction::SetTime(-0.75),
                Some(num) => match num.parse::<f32>() {
                    Ok(ticks) => {
                        let norm = (ticks.rem_euclid(24000.0)) / 24000.0;
                        let ang = norm * std::f32::consts::TAU;
                        ConsoleAction::SetTime(ang)
                    }
                    Err(_) => ConsoleAction::Error("KULLANIM: TIME DAY|NOON|SUNSET|NIGHT".to_string()),
                },
                None => ConsoleAction::Error("KULLANIM: TIME DAY|NOON|SUNSET|NIGHT".to_string()),
            }
        }
        "weather" => match parts.get(1).map(|s| s.as_str()) {
            Some("clear" | "acik") => ConsoleAction::SetWeather(WeatherMode::Clear),
            Some("rain" | "yagmur") => ConsoleAction::SetWeather(WeatherMode::Rain),
            Some("storm" | "thunder" | "firtina") => ConsoleAction::SetWeather(WeatherMode::Storm),
            Some("snow" | "kar") => ConsoleAction::SetWeather(WeatherMode::Snow),
            Some("auto" | "oto") => ConsoleAction::SetWeather(WeatherMode::AutoBiome),
            _ => ConsoleAction::Error("KULLANIM: WEATHER CLEAR|RAIN|STORM|SNOW|AUTO".to_string()),
        },
        "give" => {
            let Some(item_str) = parts.get(1).map(|s| s.as_str()) else {
                return ConsoleAction::Error("KULLANIM: GIVE TAS|AHSAP|FENER|ALL [ADET]".to_string());
            };
            let count = parts
                .get(2)
                .and_then(|s| s.parse::<u32>().ok())
                .unwrap_or(16)
                .clamp(1, 999);
            if item_str == "all" || item_str == "hepsi" {
                ConsoleAction::GiveItem { item: None, count }
            } else if let Some(kind) = parse_item_alias(item_str) {
                ConsoleAction::GiveItem {
                    item: Some(kind),
                    count,
                }
            } else {
                ConsoleAction::Error(format!("BILINMEYEN ESYA: {}", item_str))
            }
        }
        "tp" => {
            if parts.len() >= 4 {
                if let (Ok(x), Ok(y), Ok(z)) = (
                    parts[1].parse::<f64>(),
                    parts[2].parse::<f64>(),
                    parts[3].parse::<f64>(),
                ) {
                    return ConsoleAction::Teleport(x, y, z);
                }
            }
            ConsoleAction::Error("KULLANIM: TP <X> <Y> <Z>".to_string())
        }
        "fly" => ConsoleAction::ToggleFly,
        "heal" | "iyilestir" => ConsoleAction::Heal,
        "clear" => ConsoleAction::ClearLog,
        "help" | "?" => ConsoleAction::Help,
        other => {
            if has_slash {
                ConsoleAction::Error(format!("BILINMEYEN KOMUT: /{} (HELP)", other))
            } else {
                ConsoleAction::Chat(trimmed.to_string())
            }
        }
    }
}

/// Ekranın sol altında Minecraft tarzı sohbet geçmişini ve aktif komut giriş çubuğunu çizer
/// (`sky_hud.frag` satır `200..372` dilimini sol alta aktarır).
pub fn draw_console_overlay(canvas: &mut DebugHudCanvas, console: &ConsoleState) {
    let x0 = 4usize;
    let box_w = HUD_WIDTH - 8; // 504 px
    let input_y = 344usize; // 344..368 (24 px giriş kutusu)

    // 1. Konsol açıkken: canlı komut tamamlama önerileri (TAB ile tamamla!)
    //    Konsol kapalıyken: son 7 sn sohbet/komut çıktıları
    if console.open {
        let sugs = console.suggestions();
        if !sugs.is_empty() {
            let line_h = 14usize;
            let header_h = 15usize;
            let panel_h = header_h + sugs.len() * line_h + 6;
            let panel_y = input_y.saturating_sub(panel_h + 4).max(202);
            canvas.fill_rect(x0, panel_y, box_w, panel_h, HUD_BG);
            canvas.draw_rect_border(x0, panel_y, box_w, panel_h, 1, HUD_CYAN);
            canvas.draw_text_at(
                x0 + 6,
                panel_y + 4,
                "KOMUT ONERILERI (TAB: TAMAMLA | ENTER: CALISTIR)",
                HUD_GOLD,
                1,
            );
            for (i, (cmd, desc)) in sugs.iter().enumerate() {
                let row_y = panel_y + header_h + 2 + i * line_h;
                let cmd_txt = format!(
                    "{}{}",
                    if i == 0 { "> " } else { "  " },
                    cmd.to_ascii_uppercase()
                );
                canvas.draw_text_at(
                    x0 + 6,
                    row_y,
                    &cmd_txt,
                    if i == 0 { HUD_CYAN } else { HUD_WHITE },
                    1,
                );
                canvas.draw_text_at(x0 + 188, row_y, desc, HUD_MUTED, 1);
            }
        }
    } else {
        let visible: Vec<&ConsoleMessage> = console
            .log
            .iter()
            .filter(|m| m.created.elapsed().as_secs_f32() < 7.0)
            .collect();
        if !visible.is_empty() {
            let line_h = 14usize;
            let log_h = visible.len() * line_h + 6;
            let log_y = input_y.saturating_sub(log_h + 4).max(202);
            canvas.fill_rect(x0, log_y, box_w, log_h, HUD_BG);
            for (i, msg) in visible.iter().enumerate() {
                let col = if msg.is_error { HUD_RED } else { HUD_WHITE };
                let shown = if msg.text.len() > 78 {
                    &msg.text[..78]
                } else {
                    msg.text.as_str()
                };
                canvas.draw_text_at(x0 + 6, log_y + 4 + i * line_h, shown, col, 1);
            }
        }
    }

    // 2. Açık komut giriş kutusu
    if console.open {
        canvas.fill_rect(x0, input_y, box_w, 24, HUD_INPUT_BG);
        canvas.draw_rect_border(x0, input_y, box_w, 24, 2, HUD_GOLD);
        let display = format!("> {}_", console.input.to_ascii_uppercase());
        let shown = if display.len() > 78 {
            &display[display.len() - 78..]
        } else {
            display.as_str()
        };
        canvas.draw_text_at(x0 + 8, input_y + 8, shown, HUD_CYAN, 1);
        if console.input.is_empty() || console.input == "/" {
            canvas.draw_text_at(
                x0 + 44,
                input_y + 8,
                "GM C | GM S | GIVE TAS 64 | TIME DAY | HELP",
                HUD_MUTED,
                1,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_console_command_parsing_and_history() {
        assert_eq!(
            parse_command("/gamemode creative"),
            ConsoleAction::SetGameMode { survival: false }
        );
        assert_eq!(
            parse_command("gm c"),
            ConsoleAction::SetGameMode { survival: false }
        );
        assert_eq!(
            parse_command("gamemode survival"),
            ConsoleAction::SetGameMode { survival: true }
        );
        assert_eq!(
            parse_command("give tas 32"),
            ConsoleAction::GiveItem {
                item: Some(ItemKind::StoneBlock),
                count: 32
            }
        );
        assert_eq!(
            parse_command("/gm 0"),
            ConsoleAction::SetGameMode { survival: true }
        );
        assert_eq!(
            parse_command("/give tas 32"),
            ConsoleAction::GiveItem {
                item: Some(ItemKind::StoneBlock),
                count: 32
            }
        );
        assert_eq!(
            parse_command("/give kutuk 8"),
            ConsoleAction::GiveItem {
                item: Some(ItemKind::Log),
                count: 8
            }
        );
        assert_eq!(
            parse_command("/give stick 4"),
            ConsoleAction::GiveItem {
                item: Some(ItemKind::Stick),
                count: 4
            }
        );
        assert_eq!(
            parse_command("/give axe 1"),
            ConsoleAction::GiveItem {
                item: Some(ItemKind::WoodAxe),
                count: 1
            }
        );
        assert_eq!(
            parse_command("/give kazma 1"),
            ConsoleAction::GiveItem {
                item: Some(ItemKind::WoodPickaxe),
                count: 1
            }
        );
        assert_eq!(
            parse_command("/give stoneaxe 1"),
            ConsoleAction::GiveItem {
                item: Some(ItemKind::StoneAxe),
                count: 1
            }
        );
        assert_eq!(
            parse_command("/give stonepickaxe 1"),
            ConsoleAction::GiveItem {
                item: Some(ItemKind::StonePickaxe),
                count: 1
            }
        );
        assert_eq!(
            parse_command("/weather rain"),
            ConsoleAction::SetWeather(WeatherMode::Rain)
        );
        assert_eq!(
            parse_command("/tp 10 80 -25"),
            ConsoleAction::Teleport(10.0, 80.0, -25.0)
        );
        assert!(matches!(parse_command("/time set night"), ConsoleAction::SetTime(_)));
        assert!(matches!(parse_command("/bilinmeyen"), ConsoleAction::Error(_)));

        let mut c = ConsoleState::new();
        c.open_with("/");
        for ch in "gm c".chars() {
            c.push_char(ch);
        }
        assert_eq!(c.submit(), Some(ConsoleAction::SetGameMode { survival: false }));
        assert!(!c.open);
        c.open_with("");
        c.history_up();
        assert_eq!(c.input, "/gm c");

        // Canlı tamamlama önerisi ve Tab tamamlama testi
        c.open_with("gam");
        let sugs = c.suggestions();
        assert!(sugs.iter().any(|(cmd, _)| *cmd == "gamemode creative"));
        assert!(c.autocomplete());
        assert_eq!(c.input, "gamemode creative");
    }
}
