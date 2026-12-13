//! Hayatta kalma göstergeleri (can, açlık, enerji).

#[derive(Clone, Copy, Debug)]
pub struct SurvivalVitals {
    pub health: f32,
    pub hunger: f32,
    pub energy: f32,
    pub oxygen: f32,
    pub underwater: bool,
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
        }
    }

    pub fn restore_all(&mut self) {
        self.health = 100.0;
        self.hunger = 100.0;
        self.energy = 100.0;
        self.oxygen = 100.0;
    }

    pub fn feed(&mut self, hunger_gain: f32, hp_gain: f32) {
        self.hunger = (self.hunger + hunger_gain).clamp(0.0, 100.0);
        self.health = (self.health + hp_gain).clamp(0.0, 100.0);
    }

    pub fn apply_fall_damage(&mut self, impact_speed_y: f32) -> f32 {
        if impact_speed_y > 10.5 {
            let dmg = ((impact_speed_y - 10.5) * 6.5).min(100.0);
            self.health = (self.health - dmg).max(0.0);
            dmg
        } else {
            0.0
        }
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
