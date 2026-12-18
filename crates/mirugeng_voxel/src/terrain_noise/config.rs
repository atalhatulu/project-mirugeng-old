//! Dünya oluşturma yapılandırması (`WorldGenConfig`).

use std::sync::atomic::{AtomicU64, Ordering};

/// Dünya oluşturma parametreleri (Boyut km, Deniz Oranı, Biyom Modu, Dağ Şiddeti).
/// Tüm arka plan chunk işçileri ve shader-uyumlu yükseklik sorguları lock-free `AtomicU64` üzerinden okur.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorldGenConfig {
    /// `0=2 KM`, `1=8 KM`, `2=32 KM`, `3=128 KM`, `4=SINIRSIZ`
    pub size_idx: u8,
    /// `0=AZ DENIZ`, `1=DENGELI`, `2=TAKIMADA`, `3=OKYANUS`
    pub sea_idx: u8,
    /// `0=TUM BIYOMLAR`, `1=ORMAN`, `2=TAYGA / KAR`, `3=COL / SAVAN`, `4=YAGMUR ORMANI`
    pub biome_idx: u8,
    /// `0=DUZ (0.55x)`, `1=NORMAL (1.0x)`, `2=DIK DAGLAR (1.45x)`
    pub mountain_idx: u8,
}

impl Default for WorldGenConfig {
    fn default() -> Self {
        Self {
            size_idx: 0,     // 2 KM ADA (R=1000 m, varsayılan odaklı oyun alanı)
            sea_idx: 1,      // DENGELI
            biome_idx: 1,    // ORMAN (Tek biyom: yeşil çayır + orman + taşlık dağ)
            mountain_idx: 1, // NORMAL
        }
    }
}

impl WorldGenConfig {
    pub const SIZE_COUNT: u8 = 5;
    pub const SEA_COUNT: u8 = 4;
    pub const BIOME_COUNT: u8 = 5;
    pub const MOUNTAIN_COUNT: u8 = 3;

    /// `size_idx == 0` seçiliyse tam 1 km çapında (`R = 500 m`) denizle çevrili tek biyomlu ada modu aktiftir.
    #[inline]
    pub const fn is_island_mode(self) -> bool {
        self.size_idx == 0
    }

    #[inline]
    pub const fn is_default(self) -> bool {
        self.size_idx == 0 && self.sea_idx == 1 && self.biome_idx == 1 && self.mountain_idx == 1
    }

    #[inline]
    pub const fn pack(self) -> u64 {
        (self.size_idx as u64)
            | ((self.sea_idx as u64) << 8)
            | ((self.biome_idx as u64) << 16)
            | ((self.mountain_idx as u64) << 24)
    }

    #[inline]
    pub const fn unpack(bits: u64) -> Self {
        Self {
            size_idx: ((bits & 0xFF) as u8) % Self::SIZE_COUNT,
            sea_idx: (((bits >> 8) & 0xFF) as u8) % Self::SEA_COUNT,
            biome_idx: (((bits >> 16) & 0xFF) as u8) % Self::BIOME_COUNT,
            mountain_idx: (((bits >> 24) & 0xFF) as u8) % Self::MOUNTAIN_COUNT,
        }
    }

    /// Seçili dünya ufuk yarıçapı (metre): ada modunda düz doğal ufuk için standart Ay yarıçapı kullanılır.
    #[inline]
    pub const fn planet_radius_m(self) -> f32 {
        match self.size_idx {
            0 => 1_737_400.0, // 1 KM ADA (düzgün ufuk eğriliği)
            1 => 250_000.0,   // R = 250 km
            2 => 500_000.0,   // R = 500 km
            3 => 1_000_000.0, // R = 1,000 km
            _ => 1_737_400.0, // R = 1,737.4 km
        }
    }

    #[inline]
    pub const fn planet_equator_z_m(self) -> f32 {
        self.planet_radius_m() * (680_000.0 / 1_737_400.0)
    }

    #[inline]
    pub const fn terrain_sea_offset_m(self) -> f32 {
        match self.sea_idx {
            0 => 28.0,  // AZ DENIZ (arazi +28 m yukarı)
            1 => 0.0,   // DENGELI
            2 => -24.0, // TAKIMADA
            _ => -46.0, // OKYANUS
        }
    }

    #[inline]
    pub const fn mountain_scale(self) -> f32 {
        match self.mountain_idx {
            0 => 0.55,
            1 => 1.0,
            _ => 1.45,
        }
    }

    #[inline]
    pub const fn size_label(self) -> &'static str {
        match self.size_idx {
            0 => "2 KM ADA (R=1000M)",
            1 => "R=250 KM (ORTA)",
            2 => "R=500 KM (GENIS)",
            3 => "R=1000 KM (DEV)",
            _ => "R=1737 KM (AY)",
        }
    }

    #[inline]
    pub const fn sea_label(self) -> &'static str {
        match self.sea_idx {
            0 => "AZ DENIZ",
            1 => "DENGELI",
            2 => "TAKIMADA",
            _ => "OKYANUS",
        }
    }

    #[inline]
    pub const fn biome_label(self) -> &'static str {
        match self.biome_idx {
            0 => "TUM BIYOMLAR",
            1 => "ORMAN",
            2 => "TAYGA / KAR",
            3 => "COL / SAVAN",
            _ => "YAGMUR ORMANI",
        }
    }

    #[inline]
    pub const fn mountain_label(self) -> &'static str {
        match self.mountain_idx {
            0 => "DUZ (0.55X)",
            1 => "NORMAL (1.0X)",
            _ => "DIK (1.45X)",
        }
    }
}

static ACTIVE_WORLD_GEN_CONFIG: AtomicU64 = AtomicU64::new(WorldGenConfig {
    size_idx: 0,
    sea_idx: 1,
    biome_idx: 1,
    mountain_idx: 1,
}
.pack());

#[inline]
pub fn set_active_world_gen_config(cfg: WorldGenConfig) {
    ACTIVE_WORLD_GEN_CONFIG.store(cfg.pack(), Ordering::Relaxed);
}

#[inline]
pub fn active_world_gen_config() -> WorldGenConfig {
    WorldGenConfig::unpack(ACTIVE_WORLD_GEN_CONFIG.load(Ordering::Relaxed))
}
