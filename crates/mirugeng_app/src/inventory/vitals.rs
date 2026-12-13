//! Hayatta kalma göstergeleri (can, açlık, enerji, sıcaklık ve hasar geri bildirimi).

#[derive(Clone, Copy, Debug)]
pub struct SurvivalVitals {
    pub health: f32,
    pub hunger: f32,
    pub energy: f32,
    pub oxygen: f32,
    pub underwater: bool,
    /// Vücut sıcaklığı: 0.0 = donma .. 50.0 = konforlu .. 100.0 = aşırı sıcak.
    pub temperature: f32,
    /// Hasar alındığında 1.0'a zıplayıp 0.0'a sönümlenen ekran flaş zamanlayıcısı.
    pub damage_flash: f32,
    /// İklim uyarı toast'larının her karede spam olmasını önleyen bekleme süresi (sn).
    pub climate_toast_cooldown: f32,
}

impl Default for SurvivalVitals {
    fn default() -> Self {
        Self::full()
    }
}

impl SurvivalVitals {
    pub const fn full() -> Self {
        Self {
            health: 100.0,
            hunger: 100.0,
            energy: 100.0,
            oxygen: 100.0,
            underwater: false,
            temperature: 50.0,
            damage_flash: 0.0,
            climate_toast_cooldown: 0.0,
        }
    }

    pub fn restore_all(&mut self) {
        self.health = 100.0;
        self.hunger = 100.0;
        self.energy = 100.0;
        self.oxygen = 100.0;
        self.temperature = 50.0;
        self.damage_flash = 0.0;
        self.climate_toast_cooldown = 0.0;
    }

    pub fn feed(&mut self, hunger_gain: f32, hp_gain: f32) {
        self.hunger = (self.hunger + hunger_gain).clamp(0.0, 100.0);
        self.health = (self.health + hp_gain).clamp(0.0, 100.0);
    }

    /// Oyuncuya anlık hasar uygular, hasar flaşını tetikler ve ölüm durumunu döndürür.
    pub fn take_damage(&mut self, dmg: f32) -> bool {
        if dmg > 0.0 {
            self.health = (self.health - dmg).max(0.0);
            self.damage_flash = 1.0;
        }
        self.health <= 0.01
    }

    pub fn apply_fall_damage(&mut self, impact_speed_y: f32) -> f32 {
        if impact_speed_y > 10.5 {
            let dmg = ((impact_speed_y - 10.5) * 6.5).min(100.0);
            self.take_damage(dmg);
            dmg
        } else {
            0.0
        }
    }

    /// Biyom/gece/yağış sıcaklığına doğru vücut ısısını yumuşakça kaydırır, hasar flaşını sönümler,
    /// donma (`< 12.0`) veya sıcak çarpması (`> 90.0`) hasarı uygular; ölüm olursa `true` döndürür.
    pub fn update_climate(&mut self, dt: f32, target_temp: f32, near_heat: bool) -> bool {
        let dt = dt.clamp(0.0, 0.1);
        self.damage_flash = (self.damage_flash - dt * 2.4).max(0.0);
        self.climate_toast_cooldown = (self.climate_toast_cooldown - dt).max(0.0);

        let base_target = target_temp.clamp(0.0, 100.0);
        let effective_target = if near_heat {
            base_target.max(55.0)
        } else {
            base_target
        };

        let drift_rate = if near_heat && self.temperature < effective_target {
            0.35
        } else {
            0.09
        };
        self.temperature = (self.temperature
            + (effective_target - self.temperature) * (drift_rate * dt).min(1.0))
        .clamp(0.0, 100.0);

        // Soğuk ortamda metabolizma hızlanır (açlık biraz daha hızlı düşer)
        if self.temperature < 25.0 {
            let cold_factor = ((25.0 - self.temperature) / 25.0).clamp(0.0, 1.0);
            self.hunger = (self.hunger - 0.45 * cold_factor * dt).max(0.0);
        }

        // Aşırı soğuk (donma) veya aşırı sıcak (sıcak çarpması) can kaybı
        if self.temperature < 12.0 {
            let sev = ((12.0 - self.temperature) / 12.0).clamp(0.25, 1.0);
            self.health = (self.health - 2.4 * sev * dt).max(0.0);
        } else if self.temperature > 90.0 {
            let sev = ((self.temperature - 90.0) / 10.0).clamp(0.25, 1.0);
            self.health = (self.health - 2.0 * sev * dt).max(0.0);
        }

        self.health <= 0.01
    }

    /// Hayatta kalma vitallerini günceller; can 0'a düşerse `true` (bayılma/yeniden doğma) döndürür.
    pub fn update(
        &mut self,
        dt: f32,
        sprinting: bool,
        moving: bool,
        underwater: bool,
        near_campfire: bool,
    ) -> bool {
        let dt = dt.clamp(0.0, 0.1);
        self.underwater = underwater;

        // Enerji (Stamina): koşarken harcanır, yürürken/dururken dolar
        if sprinting && moving {
            self.energy = (self.energy - 22.0 * dt).max(0.0);
        } else {
            let regen = if moving { 14.0 } else { 26.0 } * if self.hunger < 20.0 { 0.5 } else { 1.0 };
            self.energy = (self.energy + regen * dt).min(100.0);
        }

        // Açlık: harekete göre yavaş azalır
        let hunger_drain = if sprinting && moving {
            1.25
        } else if moving {
            0.55
        } else {
            0.18
        };
        self.hunger = (self.hunger - hunger_drain * dt).max(0.0);

        // Su altı nefes (O2) — ~24 saniye dalış süresi, yüzeyde hızlı toparlanma
        if underwater {
            self.oxygen = (self.oxygen - 4.2 * dt).max(0.0);
        } else {
            self.oxygen = (self.oxygen + 35.0 * dt).min(100.0);
        }

        // Can (HP): boğulma / açlık hasarı veya tokken / kamp ateşi yanında yenilenme
        if underwater && self.oxygen <= 0.01 {
            self.health = (self.health - 8.0 * dt).max(0.0);
        } else if self.hunger <= 0.01 {
            self.health = (self.health - 2.5 * dt).max(0.0);
        } else if self.hunger >= 70.0 && self.health < 100.0 {
            let hp_regen = if near_campfire { 5.0 } else { 1.8 };
            self.health = (self.health + hp_regen * dt).min(100.0);
        }

        self.health <= 0.01
    }
}

#[cfg(test)]
mod tests {
    use super::SurvivalVitals;

    #[test]
    fn test_temperature_drift_and_campfire_warming() {
        let mut vitals = SurvivalVitals::full();
        assert!((vitals.temperature - 50.0).abs() < 1e-4);

        // Soğuk biyomda sıcaklık düşmeli
        for _ in 0..80 {
            vitals.update_climate(0.1, 4.0, false);
        }
        assert!(
            vitals.temperature < 28.0,
            "soğukta sıcaklık düşmeli, mevcut={}",
            vitals.temperature
        );

        let cold_temp = vitals.temperature;
        // Kamp ateşi / fırın / meşale yakınında 55.0'e doğru ısınmalı
        for _ in 0..50 {
            vitals.update_climate(0.1, 4.0, true);
        }
        assert!(
            vitals.temperature > cold_temp + 15.0 && vitals.temperature <= 56.0,
            "ısı kaynağı yakınında ısınmalı: öncesi={cold_temp}, sonrası={}",
            vitals.temperature
        );
    }

    #[test]
    fn test_freezing_and_heatstroke_damage_and_cold_hunger() {
        let mut vitals = SurvivalVitals::full();
        vitals.temperature = 6.0;
        let hp_before = vitals.health;
        let hunger_before = vitals.hunger;
        for _ in 0..30 {
            vitals.update_climate(0.1, 2.0, false);
        }
        assert!(
            vitals.health < hp_before - 1.0,
            "donma can azaltmalı: öncesi={hp_before}, sonrası={}",
            vitals.health
        );
        assert!(
            vitals.hunger < hunger_before,
            "soğukta açlık daha hızlı azalmalı"
        );

        let mut hot = SurvivalVitals::full();
        hot.temperature = 96.0;
        for _ in 0..30 {
            hot.update_climate(0.1, 98.0, false);
        }
        assert!(
            hot.health < 99.0,
            "aşırı sıcakta can azalmalı, mevcut={}",
            hot.health
        );
    }

    #[test]
    fn test_take_damage_sets_flash_decays_and_detects_death() {
        let mut vitals = SurvivalVitals::full();
        assert_eq!(vitals.damage_flash, 0.0);

        let died1 = vitals.take_damage(15.0);
        assert!(!died1);
        assert!((vitals.health - 85.0).abs() < 1e-4);
        assert!((vitals.damage_flash - 1.0).abs() < 1e-4);

        // Flaş zamanla sönümlenmeli
        for _ in 0..10 {
            vitals.update_climate(0.1, 50.0, false);
        }
        assert!(vitals.damage_flash < 0.01);

        let died2 = vitals.take_damage(90.0);
        assert!(died2);
        assert_eq!(vitals.health, 0.0);

        vitals.restore_all();
        assert_eq!(vitals.health, 100.0);
        assert_eq!(vitals.temperature, 50.0);
        assert_eq!(vitals.damage_flash, 0.0);
    }
}
