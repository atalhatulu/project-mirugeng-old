//! Eşya türleri (`ItemKind`), inşa ölçekleri/eksenleri ve dünyaya yerleştirilen atomik nesneler.

use glam::{DVec3, Vec3};
use mirugeng_render::flora::{
    SPECIES_OBJ_CAMPFIRE, SPECIES_OBJ_CUBE, SPECIES_OBJ_FURNACE, SPECIES_OBJ_LAMP,
    SPECIES_OBJ_TORCH, SPECIES_OBJ_WORKBENCH,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemKind {
    WarmLightBlock,
    CoolLightBlock,
    EmeraldLightBlock,
    Torch,
    Lantern,
    Campfire,
    StoneBlock,
    WoodBlock,
    SandstoneBlock,
    BasaltBlock,
    GrassBlock,
    SnowBlock,
    Log,
    Stick,
    WoodAxe,
    WoodPickaxe,
    StoneAxe,
    StonePickaxe,
    RawMeat,
    CookedMeat,
    Workbench,
    Furnace,
    IronOre,
    IronIngot,
    IronAxe,
    IronPickaxe,
}

pub const ALL_ITEMS: [ItemKind; 26] = [
    ItemKind::WarmLightBlock,
    ItemKind::CoolLightBlock,
    ItemKind::EmeraldLightBlock,
    ItemKind::Torch,
    ItemKind::Lantern,
    ItemKind::Campfire,
    ItemKind::StoneBlock,
    ItemKind::WoodBlock,
    ItemKind::SandstoneBlock,
    ItemKind::BasaltBlock,
    ItemKind::GrassBlock,
    ItemKind::SnowBlock,
    ItemKind::Log,
    ItemKind::Stick,
    ItemKind::WoodAxe,
    ItemKind::WoodPickaxe,
    ItemKind::StoneAxe,
    ItemKind::StonePickaxe,
    ItemKind::RawMeat,
    ItemKind::CookedMeat,
    ItemKind::Workbench,
    ItemKind::Furnace,
    ItemKind::IronOre,
    ItemKind::IronIngot,
    ItemKind::IronAxe,
    ItemKind::IronPickaxe,
];

impl ItemKind {
    pub const fn index(self) -> usize {
        match self {
            Self::WarmLightBlock => 0,
            Self::CoolLightBlock => 1,
            Self::EmeraldLightBlock => 2,
            Self::Torch => 3,
            Self::Lantern => 4,
            Self::Campfire => 5,
            Self::StoneBlock => 6,
            Self::WoodBlock => 7,
            Self::SandstoneBlock => 8,
            Self::BasaltBlock => 9,
            Self::GrassBlock => 10,
            Self::SnowBlock => 11,
            Self::Log => 12,
            Self::Stick => 13,
            Self::WoodAxe => 14,
            Self::WoodPickaxe => 15,
            Self::StoneAxe => 16,
            Self::StonePickaxe => 17,
            Self::RawMeat => 18,
            Self::CookedMeat => 19,
            Self::Workbench => 20,
            Self::Furnace => 21,
            Self::IronOre => 22,
            Self::IronIngot => 23,
            Self::IronAxe => 24,
            Self::IronPickaxe => 25,
        }
    }

    pub const fn from_index(idx: usize) -> Option<Self> {
        if idx < ALL_ITEMS.len() {
            Some(ALL_ITEMS[idx])
        } else {
            None
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::WarmLightBlock => "SICAK ISIK",
            Self::CoolLightBlock => "MAVI ISIK",
            Self::EmeraldLightBlock => "ZUMRUT ISIK",
            Self::Torch => "MESALE",
            Self::Lantern => "FENER",
            Self::Campfire => "KAMP ATESI",
            Self::StoneBlock => "TAS BLOK",
            Self::WoodBlock => "AHSAP BLOK",
            Self::SandstoneBlock => "KUMTASI",
            Self::BasaltBlock => "BAZALT",
            Self::GrassBlock => "CIMEN BLOK",
            Self::SnowBlock => "KAR BLOK",
            Self::Log => "KUTUK",
            Self::Stick => "CUBUK",
            Self::WoodAxe => "TAHTA BALTA",
            Self::WoodPickaxe => "TAHTA KAZMA",
            Self::StoneAxe => "TAS BALTA",
            Self::StonePickaxe => "TAS KAZMA",
            Self::RawMeat => "CIG ET",
            Self::CookedMeat => "PISMIS ET",
            Self::Workbench => "CALISMA MASASI",
            Self::Furnace => "TAS FIRIN",
            Self::IronOre => "DEMIR CEVHERI",
            Self::IronIngot => "DEMIR KULCE",
            Self::IronAxe => "DEMIR BALTA",
            Self::IronPickaxe => "DEMIR KAZMA",
        }
    }

    pub const fn short_label(self) -> &'static str {
        match self {
            Self::WarmLightBlock => "S.ISIK",
            Self::CoolLightBlock => "M.ISIK",
            Self::EmeraldLightBlock => "Z.ISIK",
            Self::Torch => "MESALE",
            Self::Lantern => "FENER",
            Self::Campfire => "KAMP",
            Self::StoneBlock => "TAS",
            Self::WoodBlock => "AHSAP",
            Self::SandstoneBlock => "KUM",
            Self::BasaltBlock => "BAZALT",
            Self::GrassBlock => "CIMEN",
            Self::SnowBlock => "KAR",
            Self::Log => "KUTUK",
            Self::Stick => "CUBUK",
            Self::WoodAxe => "T.BALTA",
            Self::WoodPickaxe => "T.KAZMA",
            Self::StoneAxe => "S.BALTA",
            Self::StonePickaxe => "S.KAZMA",
            Self::RawMeat => "CIG ET",
            Self::CookedMeat => "P.ET",
            Self::Workbench => "MASA",
            Self::Furnace => "FIRIN",
            Self::IronOre => "D.CEV",
            Self::IronIngot => "DEMIR",
            Self::IronAxe => "D.BALTA",
            Self::IronPickaxe => "D.KAZMA",
        }
    }

    pub const fn is_placeable(self) -> bool {
        !matches!(
            self,
            Self::Stick
                | Self::WoodAxe
                | Self::WoodPickaxe
                | Self::StoneAxe
                | Self::StonePickaxe
                | Self::RawMeat
                | Self::CookedMeat
                | Self::IronOre
                | Self::IronIngot
                | Self::IronAxe
                | Self::IronPickaxe
        )
    }

    /// Yiyecek değeri: `Some((aclik_kazanci, can_kazanci))`.
    pub const fn food_value(self) -> Option<(f32, f32)> {
        match self {
            Self::RawMeat => Some((14.0, 2.0)),
            Self::CookedMeat => Some((42.0, 18.0)),
            _ => None,
        }
    }

    pub const fn tree_chop_power(self) -> u8 {
        match self {
            Self::WoodAxe => 2,
            Self::StoneAxe => 4,
            Self::IronAxe => 6,
            _ => 1,
        }
    }

    pub const fn can_mine_stone(self) -> bool {
        matches!(self, Self::WoodPickaxe | Self::StonePickaxe | Self::IronPickaxe)
    }

    pub const fn species_idx(self) -> usize {
        match self {
            Self::Torch => SPECIES_OBJ_TORCH,
            Self::Lantern => SPECIES_OBJ_LAMP,
            Self::Campfire => SPECIES_OBJ_CAMPFIRE,
            Self::Workbench => SPECIES_OBJ_WORKBENCH,
            Self::Furnace => SPECIES_OBJ_FURNACE,
            _ => SPECIES_OBJ_CUBE,
        }
    }

    /// Nesnenin sRGB taban/parıltı rengi.
    pub const fn rgb(self) -> [f32; 3] {
        match self {
            Self::WarmLightBlock => [1.0, 0.80, 0.42],
            Self::CoolLightBlock => [0.42, 0.84, 1.0],
            Self::EmeraldLightBlock => [0.34, 0.98, 0.64],
            Self::Torch => [1.0, 0.76, 0.34],
            Self::Lantern => [1.0, 0.88, 0.62],
            Self::Campfire => [1.0, 0.56, 0.20],
            Self::StoneBlock => [0.54, 0.56, 0.58],
            Self::WoodBlock => [0.48, 0.32, 0.18],
            Self::SandstoneBlock => [0.78, 0.64, 0.42],
            Self::BasaltBlock => [0.22, 0.23, 0.26],
            Self::GrassBlock => [0.32, 0.58, 0.22],
            Self::SnowBlock => [0.90, 0.94, 0.98],
            Self::Log => [0.38, 0.24, 0.13],
            Self::Stick => [0.62, 0.46, 0.28],
            Self::WoodAxe => [0.58, 0.38, 0.20],
            Self::WoodPickaxe => [0.55, 0.36, 0.19],
            Self::StoneAxe => [0.64, 0.66, 0.68],
            Self::StonePickaxe => [0.60, 0.62, 0.66],
            Self::RawMeat => [0.86, 0.28, 0.26],
            Self::CookedMeat => [0.56, 0.28, 0.14],
            Self::Workbench => [0.62, 0.40, 0.20],
            Self::Furnace => [0.38, 0.36, 0.35],
            Self::IronOre => [0.52, 0.46, 0.44],
            Self::IronIngot => [0.82, 0.85, 0.90],
            Self::IronAxe => [0.82, 0.85, 0.90],
            Self::IronPickaxe => [0.80, 0.84, 0.90],
        }
    }

    pub const fn is_emissive_cube(self) -> bool {
        matches!(
            self,
            Self::WarmLightBlock | Self::CoolLightBlock | Self::EmeraldLightBlock
        )
    }

    /// Dinamik nokta ışık parametreleri: `Some((yarıçap_m, lineer_renk, şiddet, y_ofset, titreşim))`.
    pub const fn point_light(self) -> Option<(f32, [f32; 3], f32, f32, bool)> {
        match self {
            Self::WarmLightBlock => Some((22.0, [1.0, 0.72, 0.34], 4.8, 0.50, false)),
            Self::CoolLightBlock => Some((22.0, [0.36, 0.78, 1.0], 4.8, 0.50, false)),
            Self::EmeraldLightBlock => Some((20.0, [0.28, 0.96, 0.56], 4.4, 0.50, false)),
            Self::Torch => Some((15.0, [1.0, 0.64, 0.26], 3.8, 0.82, true)),
            Self::Lantern => Some((18.0, [1.0, 0.84, 0.52], 4.2, 0.36, false)),
            Self::Campfire => Some((20.0, [1.0, 0.48, 0.16], 4.6, 0.45, true)),
            Self::Furnace => Some((14.0, [1.0, 0.44, 0.14], 3.2, 0.45, true)),
            _ => None,
        }
    }

    /// Atomik nesnenin AABB yarı-boyutları `(hx, hy, hz)` — alt merkez `pos`'ta durur (`y: pos.y .. pos.y + 2*hy`).
    pub const fn half_extents(self) -> Vec3 {
        match self {
            Self::Torch => Vec3::new(0.14, 0.48, 0.14),
            Self::Lantern => Vec3::new(0.24, 0.37, 0.24),
            Self::Campfire => Vec3::new(0.46, 0.25, 0.46),
            Self::Furnace => Vec3::new(0.50, 0.58, 0.50),
            _ => Vec3::new(0.50, 0.50, 0.50), // Taban ölçek 1.0 m (PlacedObject.scale ile 12.5..100 cm)
        }
    }

    /// Eşyanın birim ağırlığı (kg) — parça/kg envanter yük hesabı için.
    pub const fn unit_weight_kg(self) -> f32 {
        match self {
            Self::WarmLightBlock | Self::CoolLightBlock | Self::EmeraldLightBlock => 1.5,
            Self::Torch => 0.4,
            Self::Lantern => 1.2,
            Self::Campfire => 3.5,
            Self::StoneBlock => 2.5,
            Self::WoodBlock => 1.2,
            Self::SandstoneBlock => 2.2,
            Self::BasaltBlock => 3.0,
            Self::GrassBlock => 1.4,
            Self::SnowBlock => 0.6,
            Self::Log => 3.2,
            Self::Stick => 0.25,
            Self::WoodAxe | Self::WoodPickaxe => 1.4,
            Self::StoneAxe | Self::StonePickaxe => 2.2,
            Self::IronAxe | Self::IronPickaxe => 2.8,
            Self::RawMeat | Self::CookedMeat => 0.5,
            Self::Workbench => 6.0,
            Self::Furnace => 9.0,
            Self::IronOre => 3.5,
            Self::IronIngot => 2.5,
        }
    }

    /// Seçili mikro-voksel ölçeğinde (`0.125 / 0.25 / 0.50 / 1.0 m`) harcanacak/iade edilecek parça sayısı.
    /// İstasyona/ışığa özel nesneler her zaman `1` parça tüketir; yapı blokları ölçekle orantılı parça harcar.
    pub fn piece_cost_for_scale(self, scale: f32) -> u32 {
        if self.species_idx() != SPECIES_OBJ_CUBE {
            return 1;
        }
        if scale >= 0.75 {
            4
        } else if scale >= 0.375 {
            2
        } else {
            1
        }
    }
}

pub const BUILD_SCALES: [f32; 4] = [1.0, 0.50, 0.25, 0.125];
/// Varsayılan inşa ölçeği indeksi (`2` = `25CM` mikro-voksel yapı bloğu).
pub const DEFAULT_BUILD_SCALE_IDX: usize = 2;

/// Sürükle-inşa yön kilidi (`X` tuşuyla değiştirilir).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuildAxisMode {
    /// Zemine veya boşlukta yatay düzleme otomatik kenetlenir
    Auto,
    /// Yatay düzlem (`XZ`) — havada köprü, tavan, zemin çekmek için
    HorizontalXZ,
    /// Dikey duvar düzlemi (`Y`) — havaya doğru düz duvar/sütun çekmek için
    VerticalWall,
    /// Sadece `X` ekseni boyunca tek sıra kiriş/çit
    AxisX,
    /// Sadece `Z` ekseni boyunca tek sıra kiriş/çit
    AxisZ,
}

impl BuildAxisMode {
    pub const fn next(self) -> Self {
        match self {
            Self::Auto => Self::HorizontalXZ,
            Self::HorizontalXZ => Self::VerticalWall,
            Self::VerticalWall => Self::AxisX,
            Self::AxisX => Self::AxisZ,
            Self::AxisZ => Self::Auto,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Auto => "OTO",
            Self::HorizontalXZ => "ZEMIN",
            Self::VerticalWall => "DUVAR",
            Self::AxisX => "X-HAT",
            Self::AxisZ => "Z-HAT",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct PlacedObject {
    pub kind: ItemKind,
    /// Nesnenin alt-orta dünya konumu (m).
    pub pos: DVec3,
    pub yaw: f32,
    /// Ölçek (`1.0`, `0.5`, `0.25`, `0.125` m — 12.5 cm mikrovoksel inşa desteği!)
    pub scale: f32,
}

impl PlacedObject {
    #[inline]
    pub fn half_extents(&self) -> Vec3 {
        self.kind.half_extents() * self.scale
    }

    #[inline]
    pub fn piece_cost(&self) -> u32 {
        self.kind.piece_cost_for_scale(self.scale)
    }

    #[inline]
    pub fn aabb(&self) -> (DVec3, DVec3) {
        let he = self.half_extents();
        let min = DVec3::new(
            self.pos.x - he.x as f64,
            self.pos.y,
            self.pos.z - he.z as f64,
        );
        let max = DVec3::new(
            self.pos.x + he.x as f64,
            self.pos.y + (he.y * 2.0) as f64,
            self.pos.z + he.z as f64,
        );
        (min, max)
    }
}
