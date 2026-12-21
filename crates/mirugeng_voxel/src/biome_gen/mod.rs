//! Biyom Sınıflandırması (`BiomeId`, `classify_biome`, `classify_biome_dithered`).

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BiomeId {
    Plains,
    TemperateForest,
    Taiga,
    Swamp,
    Jungle,
    Savanna,
    Desert,
    Badlands,
    Tundra,
    Volcanic,
}

/// `WorldGenConfig::biome_idx` sabitlerini anlamlı modlara eşler.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WorldBiomeMode {
    AllBiomes,
    Forest,
    TaigaSnow,
    DesertSavanna,
    Jungle,
}

impl WorldBiomeMode {
    #[inline]
    const fn from_idx(idx: u8) -> Self {
        match idx {
            1 => Self::Forest,
            2 => Self::TaigaSnow,
            3 => Self::DesertSavanna,
            4 => Self::Jungle,
            _ => Self::AllBiomes,
        }
    }
}

/// İklim parametrelerinden (`abs_lat`, `temp`, `moisture`) tek merkezli biyom seçimi.
#[inline]
pub fn classify_biome(abs_lat: f32, temp: f32, moisture: f32) -> BiomeId {
    match WorldBiomeMode::from_idx(crate::terrain_noise::active_world_gen_config().biome_idx) {
        WorldBiomeMode::Forest => return BiomeId::TemperateForest,
        WorldBiomeMode::TaigaSnow => return BiomeId::Taiga,
        WorldBiomeMode::DesertSavanna => {
            return if moisture < 0.30 {
                BiomeId::Desert
            } else {
                BiomeId::Savanna
            }
        }
        WorldBiomeMode::Jungle => return BiomeId::Jungle,
        WorldBiomeMode::AllBiomes => {}
    }
    if abs_lat > 0.955 || temp < 0.16 {
        BiomeId::Tundra
    } else if temp < 0.34 {
        BiomeId::Taiga
    } else if moisture < 0.165 && temp > 0.72 {
        BiomeId::Volcanic
    } else if (abs_lat > 0.44 || temp < 0.72) && moisture < 0.26 && temp > 0.56 {
        BiomeId::Badlands
    } else if moisture < 0.25 && temp > 0.56 {
        BiomeId::Desert
    } else if moisture < 0.36 && temp > 0.48 {
        BiomeId::Savanna
    } else if moisture > 0.56 && temp > 0.62 {
        BiomeId::Jungle
    } else if moisture > 0.64 {
        BiomeId::Swamp
    } else if moisture < 0.48 {
        BiomeId::Plains
    } else {
        BiomeId::TemperateForest
    }
}

/// Biyom sınırlarında 20-30 m'lik beneklenmeler yerine geniş (~220 m) makro kıvrımlı geçişli biyom seçimi.
#[inline]
pub fn classify_biome_dithered(
    abs_lat: f32,
    temp: f32,
    moisture: f32,
    wx: f32,
    wz: f32,
    seed: u64,
) -> BiomeId {
    let dt = (crate::terrain_noise::vnoise2(wx * 0.0042, wz * 0.0042, seed ^ 0xB10E) - 0.5) * 0.026;
    let dm = (crate::terrain_noise::vnoise2(wx * 0.0038, wz * 0.0038, seed ^ 0xB10F) - 0.5) * 0.032;
    classify_biome(
        abs_lat,
        (temp + dt).clamp(0.0, 1.0),
        (moisture + dm).clamp(0.0, 1.0),
    )
}
