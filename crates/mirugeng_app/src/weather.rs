//! Biyom-duyarlı dinamik hava durumu, yağmur, fırtına, kar ve rüzgar kontrolcüsü.

use glam::{Vec2, Vec3};
use mirugeng_voxel::biome_gen::{classify_biome, BiomeId};
use mirugeng_voxel::sample_planet_climate;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WeatherMode {
    AutoBiome,
    Clear,
    Rain,
    Storm,
    Snow,
}

impl WeatherMode {
    pub fn next(self) -> Self {
        match self {
            Self::AutoBiome => Self::Clear,
            Self::Clear => Self::Rain,
            Self::Rain => Self::Storm,
            Self::Storm => Self::Snow,
            Self::Snow => Self::AutoBiome,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::AutoBiome => "OTO-BIYOM",
            Self::Clear => "ACIK",
            Self::Rain => "YAGMUR",
            Self::Storm => "FIRTINA",
            Self::Snow => "KAR",
        }
    }
}

pub const fn biome_label(biome: BiomeId) -> &'static str {
    match biome {
        BiomeId::Plains => "OVA",
        BiomeId::TemperateForest => "ORMAN",
        BiomeId::Taiga => "TAYGA",
        BiomeId::Swamp => "BATAKLIK",
        BiomeId::Jungle => "YAGMUR-ORM",
        BiomeId::Savanna => "SAVAN",
        BiomeId::Desert => "COL",
        BiomeId::Badlands => "KANYON",
        BiomeId::Tundra => "TUNDRA",
        BiomeId::Volcanic => "VOLKAN",
    }
}

pub struct WeatherSystem {
    pub mode: WeatherMode,
    pub active_biome: BiomeId,
    pub rain_intensity: f32,
    pub snow_intensity: f32,
    pub wetness: f32,
    pub snow_cover: f32,
    pub wind: Vec2,
    pub precip_time: f32,
    pub lightning_flash: f32,
    pub fog_tint: Vec3,
    auto_clock: f32,
    storm_flash_cooldown: f32,
    thunder_delay: f32,
    thunder_triggered: bool,
}

impl Default for WeatherSystem {
    fn default() -> Self {
        Self {
            mode: WeatherMode::Clear, // Şimdilik yağış/fırtına kapalı — berrak Alp havası
            active_biome: BiomeId::TemperateForest,
            rain_intensity: 0.0,
            snow_intensity: 0.0,
            wetness: 0.0,
            snow_cover: 0.0,
            wind: Vec2::new(1.8, 0.7),
            precip_time: 0.0,
            lightning_flash: 0.0,
            fog_tint: Vec3::ONE,
            auto_clock: 0.0,
            storm_flash_cooldown: 4.5,
            thunder_delay: -1.0,
            thunder_triggered: false,
        }
    }
}

impl WeatherSystem {
    pub fn cycle_mode(&mut self) -> WeatherMode {
        self.mode = self.mode.next();
        self.mode
    }

    pub fn take_thunder_trigger(&mut self) -> bool {
        let v = self.thunder_triggered;
        self.thunder_triggered = false;
        v
    }

    /// Her karede aktif biyomu belirler; yağmur, kar, ıslaklık, kar örtüsü ve rüzgarı günceller.
    pub fn update(
        &mut self,
        dt: f32,
        world_x: f32,
        world_y: f32,
        world_z: f32,
        seed: u64,
    ) {
        let dt = dt.clamp(0.0, 0.1);
        self.precip_time += dt;
        self.auto_clock += dt;

        let (abs_lat, temp, moisture, _) = sample_planet_climate(world_x, world_z, world_y, seed);
        let biome = classify_biome(abs_lat, temp, moisture);
        self.active_biome = biome;
        let is_cold = matches!(biome, BiomeId::Tundra | BiomeId::Taiga)
            || temp < 0.28
            || (world_y > 220.0 && temp < 0.38);

        let (mut target_rain, mut target_snow, target_wind, storm_active) = match self.mode {
            WeatherMode::Clear => (0.0, 0.0, Vec2::new(1.4, 0.5), false),
            WeatherMode::Rain => (0.82, 0.0, Vec2::new(4.2, 1.8), false),
            WeatherMode::Storm => (1.0, 0.0, Vec2::new(9.2, 3.8), true),
            WeatherMode::Snow => (0.0, 0.92, Vec2::new(3.0, 1.5), false),
            WeatherMode::AutoBiome => {
                // Çok-frekanslı organik hava dalgası: uzun güneşli dönemler + doğal çisenti/sağanak/kar geçişleri
                let raw_c = 0.58 * (self.auto_clock * 0.022 - std::f32::consts::FRAC_PI_2).sin()
                    + 0.28 * (self.auto_clock * 0.057 + 1.1).sin()
                    + 0.14 * (self.auto_clock * 0.113 + 2.4).sin();
                let cycle = (raw_c * 0.5 + 0.5).clamp(0.0, 1.0);
                match biome {
                    BiomeId::Tundra => {
                        let s = ((cycle - 0.36) * 1.48).clamp(0.0, 0.92);
                        let w = if s > 0.1 {
                            Vec2::new(3.6, 1.8)
                        } else {
                            Vec2::new(2.2, 1.0)
                        };
                        (0.0, s, w, false)
                    }
                    BiomeId::Taiga => {
                        let s = ((moisture * 0.42 + cycle * 0.68 - 0.52) * 1.4).clamp(0.0, 0.95);
                        (0.0, s, Vec2::new(2.6, 1.2), false)
                    }
                    BiomeId::Jungle => {
                        let r = ((moisture * 0.35 + cycle * 0.85 - 0.58) * 1.45).clamp(0.0, 1.0);
                        let storm = r > 0.82;
                        let w = if storm {
                            Vec2::new(6.8, 2.9)
                        } else {
                            Vec2::new(3.0, 1.3)
                        };
                        (r, 0.0, w, storm)
                    }
                    BiomeId::Swamp => {
                        let r = ((moisture * 0.45 + cycle * 0.72 - 0.50) * 1.35).clamp(0.0, 0.92);
                        let storm = r > 0.80;
                        let w = if storm {
                            Vec2::new(4.8, 2.0)
                        } else {
                            Vec2::new(1.8, 0.8)
                        };
                        (r, 0.0, w, storm)
                    }
                    BiomeId::TemperateForest => {
                        let drive = (moisture * 0.48 + cycle * 0.65 - 0.58).clamp(0.0, 1.0);
                        (drive, 0.0, Vec2::new(2.6, 1.1), false)
                    }
                    BiomeId::Plains => {
                        let drive = (moisture * 0.40 + cycle * 0.58 - 0.60).clamp(0.0, 0.75);
                        (drive, 0.0, Vec2::new(3.2, 1.3), false)
                    }
                    BiomeId::Savanna => {
                        let drive = ((moisture * 0.40 + cycle * 0.45 - 0.62) * 1.2).clamp(0.0, 0.45);
                        (drive, 0.0, Vec2::new(4.2, 1.4), false)
                    }
                    BiomeId::Badlands => (0.0, 0.0, Vec2::new(4.8, 1.9), false),
                    BiomeId::Desert => (0.0, 0.0, Vec2::new(5.0, 1.8), false),
                    BiomeId::Volcanic => (0.0, 0.0, Vec2::new(5.6, 2.4), false),
                }
            }
        };

        // Otomatik modda soğuk yüksek dağ zirvelerinde yağmur otomatik kara dönüşür!
        if self.mode == WeatherMode::AutoBiome && is_cold && target_rain > 0.01 {
            target_snow = target_snow.max(target_rain);
            target_rain = 0.0;
        }

        let blend = (dt * 0.85).min(1.0);
        self.rain_intensity += (target_rain - self.rain_intensity) * blend;
        self.snow_intensity += (target_snow - self.snow_intensity) * blend;

        let gust = (self.precip_time * 0.65).sin() * 0.25
            + (self.precip_time * 1.75).cos() * 0.12
            + 1.0;
        self.wind = self.wind.lerp(target_wind * gust, (dt * 1.2).min(1.0));

        // Islaklık: yağmurda artar, çöl/kanyon/volkanda hızlı, bataklıkta yavaş kurur
        if self.rain_intensity > 0.05 {
            self.wetness = (self.wetness + dt * 0.16 * self.rain_intensity).min(1.0);
            self.snow_cover = (self.snow_cover - dt * 0.10 * self.rain_intensity).max(0.0);
        } else {
            let dry_rate = if matches!(
                biome,
                BiomeId::Desert | BiomeId::Badlands | BiomeId::Volcanic
            ) {
                0.18
            } else if biome == BiomeId::Swamp {
                0.03
            } else {
                0.06
            };
            self.wetness = (self.wetness - dt * dry_rate).max(0.0);
        }

        // Kar birikimi: Tundra/Taiga veya kar yağışında artar, sıcak biyomlarda erir
        if self.snow_intensity > 0.05 {
            self.snow_cover = (self.snow_cover + dt * 0.12 * self.snow_intensity).min(1.0);
        } else if !is_cold && self.mode != WeatherMode::Snow {
            let melt_rate = if matches!(
                biome,
                BiomeId::Desert | BiomeId::Badlands | BiomeId::Savanna | BiomeId::Volcanic
            ) {
                0.18
            } else {
                0.05
            };
            self.snow_cover = (self.snow_cover - dt * melt_rate).max(0.0);
        }

        // Biyom bazlı atmosferik sis tonu yumuşak geçişi
        let target_tint = match biome {
            BiomeId::Desert => Vec3::new(1.08, 0.99, 0.86),
            BiomeId::Badlands => Vec3::new(1.10, 0.94, 0.82),
            BiomeId::Savanna => Vec3::new(1.04, 1.00, 0.91),
            BiomeId::Tundra => Vec3::new(0.90, 0.97, 1.08),
            BiomeId::Taiga => Vec3::new(0.94, 0.99, 1.04),
            BiomeId::Jungle => Vec3::new(0.93, 1.04, 0.97),
            BiomeId::Swamp => Vec3::new(0.86, 0.94, 0.88),
            BiomeId::Plains => Vec3::new(1.01, 1.02, 0.98),
            BiomeId::Volcanic => Vec3::new(0.96, 0.82, 0.76),
            BiomeId::TemperateForest => Vec3::ONE,
        };
        self.fog_tint = self.fog_tint.lerp(target_tint, (dt * 1.5).min(1.0));

        // Fırtına şimşek parlaması + gerçekçi ses gecikmeli gök gürültüsü tetiklemesi
        self.lightning_flash = (self.lightning_flash - dt * 4.2).max(0.0);
        if self.thunder_delay >= 0.0 {
            self.thunder_delay -= dt;
            if self.thunder_delay < 0.0 {
                self.thunder_triggered = true;
            }
        }
        if storm_active && self.rain_intensity > 0.65 {
            self.storm_flash_cooldown -= dt;
            if self.storm_flash_cooldown <= 0.0 {
                self.lightning_flash = 1.0;
                self.thunder_delay = 0.28 + ((self.precip_time * 11.7).sin().abs() * 0.75);
                let h = ((self.precip_time * 17.31).sin().abs() * 6.5) + 4.0;
                self.storm_flash_cooldown = h;
            }
        }
    }

    pub fn overcast(&self) -> f32 {
        self.rain_intensity
            .max(self.snow_intensity * 0.85)
            .clamp(0.0, 1.0)
    }

    pub fn weather_params(&self) -> [f32; 4] {
        [
            self.rain_intensity,
            self.snow_intensity,
            self.wetness,
            self.snow_cover,
        ]
    }

    pub fn wind_params(&self) -> [f32; 4] {
        [
            self.wind.x,
            self.wind.y,
            self.precip_time,
            self.lightning_flash,
        ]
    }

    /// Uçan polen/toz/yaprak zerrecikleri devre dışı (temiz atmosfer görünümü).
    pub fn ambient_params(&self) -> [f32; 4] {
        [0.0; 4]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_weather_rain_and_snow_accumulation() {
        let mut ws = WeatherSystem::default();
        ws.mode = WeatherMode::Rain;
        for _ in 0..80 {
            ws.update(0.1, 0.0, 80.0, 0.0, 421337);
        }
        assert!(ws.rain_intensity > 0.7, "Yagmur yogunlugu artmali");
        assert!(ws.wetness > 0.5, "Yuzey islakligi artmali");

        ws.mode = WeatherMode::Snow;
        for _ in 0..120 {
            ws.update(0.1, 0.0, 80.0, 0.0, 421337);
        }
        assert!(ws.snow_intensity > 0.8, "Kar yogunlugu artmali");
        assert!(ws.snow_cover > 0.5, "Kar ortusu birikmeli");
    }
}
