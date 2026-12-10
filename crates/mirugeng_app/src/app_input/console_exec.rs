//! Oyun içi konsol komutlarının uygulanması (`execute_console_action`).

use crate::MirugengApp;

impl MirugengApp {
    pub(super) fn execute_console_action(&mut self, action: crate::console::ConsoleAction) {
        use crate::console::ConsoleAction;
        match action {
            ConsoleAction::SetGameMode { survival } => {
                self.inventory.survival_mode = survival;
                if !survival {
                    self.console
                        .push_log("OYUN MODU: YARATICI (CREATIVE - SINIRSIZ)", false);
                    self.inventory.set_toast("MOD: YARATICI");
                } else {
                    self.player.fly_mode = false;
                    self.console
                        .push_log("OYUN MODU: HAYATTA KALMA (SURVIVAL)", false);
                    self.inventory.set_toast("MOD: HAYATTA KALMA");
                }
            }
            ConsoleAction::SetTime(ang) => {
                self.sun_angle = ang;
                self.console
                    .push_log(format!("SAAT GUNCELLENDI (GUNES={:.2})", ang), false);
            }
            ConsoleAction::SetWeather(mode) => {
                self.weather.mode = mode;
                self.console
                    .push_log(format!("HAVA DURUMU: {}", mode.label()), false);
            }
            ConsoleAction::GiveItem { item, count } => {
                if let Some(kind) = item {
                    self.inventory.add_item(kind, count);
                    self.console.push_log(
                        format!("VERILDI: {} X{}", kind.short_label(), count),
                        false,
                    );
                    self.inventory
                        .set_toast(format!("+{} {}", count, kind.short_label()));
                } else {
                    for &kind in &crate::inventory::ALL_ITEMS {
                        self.inventory.add_item(kind, count);
                    }
                    self.console
                        .push_log(format!("TUM ESYALARDAN X{} VERILDI", count), false);
                    self.inventory.set_toast(format!("+{} TUM ESYALAR", count));
                }
            }
            ConsoleAction::Teleport(x, y, z) => {
                self.player.feet_pos = glam::DVec3::new(x, y, z);
                self.player.vel_y = 0.0;
                self.player.grounded = false;
                self.console
                    .push_log(format!("ISINLANDI: {:.1}, {:.1}, {:.1}", x, y, z), false);
            }
            ConsoleAction::ToggleFly => {
                self.player.fly_mode = !self.player.fly_mode;
                self.player.vel_y = 0.0;
                self.console.push_log(
                    if self.player.fly_mode {
                        "UCUS MODU: ACIK"
                    } else {
                        "UCUS MODU: KAPALI"
                    },
                    false,
                );
            }
            ConsoleAction::Heal => {
                self.inventory.vitals.restore_all();
                self.console
                    .push_log("CAN, ACLIK VE ENERJI FULLENDI", false);
                self.inventory.set_toast("CAN + ACLIK + ENERJI FULL");
            }
            ConsoleAction::ClearLog => {
                self.console.log.clear();
            }
            ConsoleAction::Help => {
                self.console.push_log(
                    "/GAMEMODE CREATIVE|SURVIVAL (/GM C|S|0|1)",
                    false,
                );
                self.console
                    .push_log("/GIVE TAS|AHSAP|FENER|ALL [ADET]  |  /FLY", false);
                self.console.push_log(
                    "/TIME SET DAY|NOON|SUNSET|NIGHT  |  /WEATHER CLEAR|RAIN|SNOW",
                    false,
                );
                self.console.push_log("/TP X Y Z  |  /CLEAR", false);
            }
            ConsoleAction::Chat(msg) => {
                self.console.push_log(format!("SEN: {}", msg), false);
            }
            ConsoleAction::Error(err) => {
                self.console.push_log(err, true);
            }
        }
    }
}
