//! Yaratıcı Envanter (`E`), 9-Slotlu Hotbar (`1..9` / Fare Tekerleği) ve Atomik Yerleştirilebilir Nesneler.
//!
//! Her yerleştirilen blok, meşale, fener veya ışık bloğu **tek bir atomik nesne** olarak tutulur:
//! - Tek sağ tıkla 1 m blok / meşale / fener / kamp ateşi koyulur (512 küçük vokselle parçalanmaz).
//! - Tek sol tıkla nesnenin tamamı (ve varsa dinamik nokta ışığı) anında kaldırılır.

use glam::{DVec3, Vec3};
use mirugeng_render::flora::{
    FloraInstance, SPECIES_OBJ_CAMPFIRE, SPECIES_OBJ_CUBE, SPECIES_OBJ_FURNACE, SPECIES_OBJ_LAMP,
    SPECIES_OBJ_TORCH, SPECIES_OBJ_WORKBENCH,
};
use mirugeng_render::hud::{HUD_BTN_HOVER, HUD_SHADOW};
use mirugeng_render::{
    DebugHudCanvas, HUD_BG, HUD_BORDER, HUD_CYAN, HUD_GOLD, HUD_GREEN, HUD_HEADER, HUD_HEIGHT,
    HUD_ICON_BARK, HUD_ICON_BASALT, HUD_ICON_CRYSTAL, HUD_ICON_EMERALD, HUD_ICON_FLAME,
    HUD_ICON_GRASS, HUD_ICON_SAND, HUD_ICON_SNOW, HUD_ICON_STEEL, HUD_ICON_STONE,
    HUD_ICON_STONE_DARK, HUD_ICON_WOOD, HUD_ICON_YELLOW, HUD_MUTED, HUD_RED, HUD_WHITE, HUD_WIDTH,
    MAX_POINT_LIGHTS,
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
            Self::WarmLightBlock => "SICAK ISIK 1M",
            Self::CoolLightBlock => "MAVI ISIK 1M",
            Self::EmeraldLightBlock => "ZUMRUT ISIK 1M",
            Self::Torch => "MESALE",
            Self::Lantern => "FENER",
            Self::Campfire => "KAMP ATESI",
            Self::StoneBlock => "TAS BLOK 1M",
            Self::WoodBlock => "AHSAP BLOK 1M",
            Self::SandstoneBlock => "KUMTASI 1M",
            Self::BasaltBlock => "BAZALT 1M",
            Self::GrassBlock => "CIMEN BLOK 1M",
            Self::SnowBlock => "KAR BLOK 1M",
            Self::Log => "KUTUK 1M",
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
            _ => Vec3::new(0.50, 0.50, 0.50), // Tam 1 m × 1 m × 1 m tek parça blok
        }
    }
}

pub const BUILD_SCALES: [f32; 4] = [1.0, 0.50, 0.25, 0.125];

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

#[derive(Clone, Copy, Debug)]
pub struct CraftingRecipe {
    pub output: ItemKind,
    pub output_qty: u32,
    pub inputs: &'static [(ItemKind, u32)],
    pub summary: &'static str,
    pub requires_workbench: bool,
}

pub const CRAFTING_RECIPES: [CraftingRecipe; 16] = [
    CraftingRecipe {
        output: ItemKind::WoodBlock,
        output_qty: 4,
        inputs: &[(ItemKind::Log, 1)],
        summary: "1 KUTUK -> 4 AHSAP",
        requires_workbench: false,
    },
    CraftingRecipe {
        output: ItemKind::Stick,
        output_qty: 4,
        inputs: &[(ItemKind::WoodBlock, 2)],
        summary: "2 AHSAP -> 4 CUBUK",
        requires_workbench: false,
    },
    CraftingRecipe {
        output: ItemKind::WoodAxe,
        output_qty: 1,
        inputs: &[(ItemKind::WoodBlock, 3), (ItemKind::Stick, 2)],
        summary: "3 AHSAP + 2 CUBUK -> 1 T.BALTA",
        requires_workbench: true,
    },
    CraftingRecipe {
        output: ItemKind::WoodPickaxe,
        output_qty: 1,
        inputs: &[(ItemKind::WoodBlock, 3), (ItemKind::Stick, 2)],
        summary: "3 AHSAP + 2 CUBUK -> 1 T.KAZMA",
        requires_workbench: true,
    },
    CraftingRecipe {
        output: ItemKind::StoneAxe,
        output_qty: 1,
        inputs: &[(ItemKind::StoneBlock, 3), (ItemKind::Stick, 2)],
        summary: "3 TAS + 2 CUBUK -> 1 S.BALTA",
        requires_workbench: true,
    },
    CraftingRecipe {
        output: ItemKind::StonePickaxe,
        output_qty: 1,
        inputs: &[(ItemKind::StoneBlock, 3), (ItemKind::Stick, 2)],
        summary: "3 TAS + 2 CUBUK -> 1 S.KAZMA",
        requires_workbench: true,
    },
    CraftingRecipe {
        output: ItemKind::Torch,
        output_qty: 2,
        inputs: &[(ItemKind::Stick, 1), (ItemKind::StoneBlock, 1)],
        summary: "1 CUBUK + 1 TAS -> 2 MESALE",
        requires_workbench: false,
    },
    CraftingRecipe {
        output: ItemKind::Campfire,
        output_qty: 1,
        inputs: &[(ItemKind::Log, 3), (ItemKind::StoneBlock, 2)],
        summary: "3 KUTUK + 2 TAS -> 1 KAMP",
        requires_workbench: false,
    },
    CraftingRecipe {
        output: ItemKind::Lantern,
        output_qty: 1,
        inputs: &[(ItemKind::StoneBlock, 2), (ItemKind::Torch, 1)],
        summary: "2 TAS + 1 MESALE -> 1 FENER",
        requires_workbench: true,
    },
    CraftingRecipe {
        output: ItemKind::WarmLightBlock,
        output_qty: 2,
        inputs: &[(ItemKind::SandstoneBlock, 2), (ItemKind::Torch, 1)],
        summary: "2 KUM + 1 MESALE -> 2 S.ISIK",
        requires_workbench: true,
    },
    CraftingRecipe {
        output: ItemKind::CoolLightBlock,
        output_qty: 2,
        inputs: &[(ItemKind::BasaltBlock, 2), (ItemKind::Lantern, 1)],
        summary: "2 BAZALT + 1 FENER -> 2 M.ISIK",
        requires_workbench: true,
    },
    CraftingRecipe {
        output: ItemKind::EmeraldLightBlock,
        output_qty: 2,
        inputs: &[(ItemKind::GrassBlock, 2), (ItemKind::Lantern, 1)],
        summary: "2 CIMEN + 1 FENER -> 2 Z.ISIK",
        requires_workbench: true,
    },
    CraftingRecipe {
        output: ItemKind::Workbench,
        output_qty: 1,
        inputs: &[(ItemKind::WoodBlock, 4)],
        summary: "4 AHSAP -> 1 MASA",
        requires_workbench: false,
    },
    CraftingRecipe {
        output: ItemKind::Furnace,
        output_qty: 1,
        inputs: &[(ItemKind::StoneBlock, 6)],
        summary: "6 TAS -> 1 FIRIN",
        requires_workbench: true,
    },
    CraftingRecipe {
        output: ItemKind::IronAxe,
        output_qty: 1,
        inputs: &[(ItemKind::IronIngot, 3), (ItemKind::Stick, 2)],
        summary: "3 DEMIR + 2 CUBUK -> 1 D.BALTA",
        requires_workbench: true,
    },
    CraftingRecipe {
        output: ItemKind::IronPickaxe,
        output_qty: 1,
        inputs: &[(ItemKind::IronIngot, 3), (ItemKind::Stick, 2)],
        summary: "3 DEMIR + 2 CUBUK -> 1 D.KAZMA",
        requires_workbench: true,
    },
];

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

    #[allow(dead_code)]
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

        // Su altı nefes (O2)
        if underwater {
            self.oxygen = (self.oxygen - 12.5 * dt).max(0.0);
        } else {
            self.oxygen = (self.oxygen + 35.0 * dt).min(100.0);
        }

        // Can (HP): boğulma / açlık hasarı veya tokken / kamp ateşi yanında yenilenme
        if underwater && self.oxygen <= 0.01 {
            self.health = (self.health - 10.0 * dt).max(0.0);
        } else if self.hunger <= 0.01 {
            self.health = (self.health - 2.5 * dt).max(0.0);
        } else if self.hunger >= 70.0 && self.health < 100.0 {
            let hp_regen = if near_campfire { 5.0 } else { 1.8 };
            self.health = (self.health + hp_regen * dt).min(100.0);
        }

        self.health <= 0.01
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DragSource {
    Bag(usize),
    Hotbar(usize),
    Tray(usize),
    Catalog,
}

pub struct InventoryState {
    pub hotbar: [Option<ItemKind>; 9],
    pub active_slot: usize,
    pub open: bool,
    pub using_workbench: bool,
    pub hovered_item: Option<usize>,
    pub hovered_tray: Option<usize>,
    pub hovered_recipe: Option<usize>,
    pub dragging: Option<(DragSource, ItemKind, u32)>,
    pub drag_cursor_hud: Option<(usize, usize)>,
    pub survival_mode: bool,
    pub vitals: SurvivalVitals,
    pub counts: [u32; ALL_ITEMS.len()],
    pub craft_tray: [Option<(ItemKind, u32)>; 4],
    pub toast: Option<(String, std::time::Instant)>,
    pub place_rot_steps: u8,
    pub build_scale_idx: usize,
    pub build_axis: BuildAxisMode,
    pub drag_extra_y: i32,
    pub drag_dims: Option<(i32, i32, i32)>,
    pub drag_place_start: Option<DVec3>,
    pub drag_break_start: Option<DVec3>,
    pub objects: Vec<PlacedObject>,
    pub dirty_gpu: bool,
}

impl Default for InventoryState {
    fn default() -> Self {
        Self::new()
    }
}

impl InventoryState {
    pub fn empty_counts() -> [u32; ALL_ITEMS.len()] {
        [0u32; ALL_ITEMS.len()]
    }

    pub fn new() -> Self {
        Self {
            hotbar: [None; 9],
            active_slot: 0,
            open: false,
            using_workbench: false,
            hovered_item: None,
            hovered_tray: None,
            hovered_recipe: None,
            dragging: None,
            drag_cursor_hud: None,
            survival_mode: true,
            vitals: SurvivalVitals::full(),
            counts: Self::empty_counts(),
            craft_tray: [None; 4],
            toast: None,
            place_rot_steps: 0,
            build_scale_idx: 0,
            build_axis: BuildAxisMode::Auto,
            drag_extra_y: 0,
            drag_dims: None,
            drag_place_start: None,
            drag_break_start: None,
            objects: Vec::new(),
            dirty_gpu: true,
        }
    }

    pub fn set_toast(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), std::time::Instant::now()));
    }

    pub fn active_toast(&self) -> Option<&str> {
        self.toast.as_ref().and_then(|(msg, t)| {
            if t.elapsed().as_secs_f32() < 2.4 {
                Some(msg.as_str())
            } else {
                None
            }
        })
    }

    #[inline]
    pub fn count_of(&self, item: ItemKind) -> u32 {
        self.counts[item.index()]
    }

    pub fn add_item(&mut self, item: ItemKind, amount: u32) {
        if amount == 0 {
            return;
        }
        let idx = item.index();
        self.counts[idx] = self.counts[idx].saturating_add(amount).min(999);
        // Hotbar'da henüz yoksa ilk boş slota otomatik yerleştir (Minecraft akışı)
        if !self.hotbar.contains(&Some(item)) {
            if let Some(empty) = self.hotbar.iter_mut().find(|s| s.is_none()) {
                *empty = Some(item);
            }
        }
    }

    pub fn consume_item(&mut self, item: ItemKind, amount: u32) -> bool {
        if !self.survival_mode {
            return true;
        }
        let idx = item.index();
        if self.counts[idx] >= amount {
            self.counts[idx] -= amount;
            if self.counts[idx] == 0 {
                for slot in &mut self.hotbar {
                    if *slot == Some(item) {
                        *slot = None;
                    }
                }
            }
            true
        } else {
            false
        }
    }

    #[cfg(test)]
    pub fn can_craft(&self, recipe_idx: usize) -> bool {
        let Some(r) = CRAFTING_RECIPES.get(recipe_idx) else {
            return false;
        };
        if !self.survival_mode {
            return true;
        }
        r.inputs
            .iter()
            .all(|&(item, qty)| self.count_of(item) >= qty)
    }

    #[cfg(test)]
    pub fn craft(&mut self, recipe_idx: usize) -> bool {
        let Some(r) = CRAFTING_RECIPES.get(recipe_idx).copied() else {
            return false;
        };
        if self.survival_mode && r.requires_workbench && !self.using_workbench {
            self.set_toast("CALISMA MASASI GEREKLI!");
            return false;
        }
        if !self.can_craft(recipe_idx) {
            self.set_toast("YETERSIZ MALZEME");
            return false;
        }
        if self.survival_mode {
            for &(item, qty) in r.inputs {
                let idx = item.index();
                self.counts[idx] = self.counts[idx].saturating_sub(qty);
                if self.counts[idx] == 0 {
                    for slot in &mut self.hotbar {
                        if *slot == Some(item) {
                            *slot = None;
                        }
                    }
                }
            }
        }
        self.add_item(r.output, r.output_qty);
        self.set_toast(format!(
            "URETILDI: {} X{}",
            r.output.short_label(),
            r.output_qty
        ));
        true
    }

    /// Hayatta kalma çantasında şu an sahip olunan (`count > 0`) eşyaları sıralı döndürür.
    pub fn owned_bag_items(&self) -> Vec<(ItemKind, u32)> {
        ALL_ITEMS
            .iter()
            .filter_map(|&item| {
                let c = self.count_of(item);
                if c > 0 {
                    Some((item, c))
                } else {
                    None
                }
            })
            .collect()
    }

    /// Hayatta kalma çantasındaki `slot` (0..18) konumundaki eşyayı döndürür.
    pub fn bag_item_at(&self, slot: usize) -> Option<ItemKind> {
        self.owned_bag_items().get(slot).map(|&(item, _)| item)
    }

    /// Çantadaki tüm `item` adedini Birleştirme Tezgahı'na (`craft_tray`) taşır veya mevcut slotla birleştirir.
    pub fn move_to_tray(&mut self, item: ItemKind) -> bool {
        let idx = item.index();
        let available = self.counts[idx];
        if available == 0 {
            return false;
        }
        // Zaten tezgah slotunda aynı eşya varsa üzerine ekle
        if let Some(Some((_, qty))) = self
            .craft_tray
            .iter_mut()
            .find(|s| matches!(s, Some((k, _)) if *k == item))
        {
            *qty = qty.saturating_add(available).min(999);
            self.counts[idx] = 0;
            for slot in &mut self.hotbar {
                if *slot == Some(item) {
                    *slot = None;
                }
            }
            return true;
        }
        // Boş tezgah slotu bul
        if let Some(empty) = self.craft_tray.iter_mut().find(|s| s.is_none()) {
            *empty = Some((item, available));
            self.counts[idx] = 0;
            for slot in &mut self.hotbar {
                if *slot == Some(item) {
                    *slot = None;
                }
            }
            return true;
        }
        self.set_toast("TEZGAH DOLU (4 SLOT)");
        false
    }

    /// Birleştirme Tezgahı'ndaki tek bir slotu çantaya iade eder.
    pub fn return_tray_slot(&mut self, slot: usize) {
        if slot >= self.craft_tray.len() {
            return;
        }
        if let Some((item, qty)) = self.craft_tray[slot].take() {
            self.add_item(item, qty);
        }
    }

    /// Birleştirme Tezgahı'ndaki tüm eşyaları çantaya iade eder (`E` menüsü kapanırken kayıp olmaması için).
    pub fn return_all_tray_items(&mut self) {
        self.dragging = None;
        self.drag_cursor_hud = None;
        for slot in 0..self.craft_tray.len() {
            self.return_tray_slot(slot);
        }
    }

    /// Tezgahtaki belirli bir eşyanın toplam adedini döndürür.
    pub fn tray_count_of(&self, item: ItemKind) -> u32 {
        self.craft_tray
            .iter()
            .filter_map(|s| *s)
            .filter(|&(k, _)| k == item)
            .map(|(_, qty)| qty)
            .sum()
    }

    /// Tezgahtaki malzemelerle şu an üretilebilen tüm tariflerin `CRAFTING_RECIPES` indekslerini döndürür.
    pub fn matching_tray_recipes(&self) -> Vec<usize> {
        let mut out = Vec::new();
        for (idx, recipe) in CRAFTING_RECIPES.iter().enumerate() {
            if recipe.inputs.is_empty() {
                continue;
            }
            if self.survival_mode && recipe.requires_workbench && !self.using_workbench {
                continue;
            }
            let uses_tray = recipe
                .inputs
                .iter()
                .any(|&(ing, _)| self.tray_count_of(ing) > 0);
            if !uses_tray {
                continue;
            }
            let all_met = recipe
                .inputs
                .iter()
                .all(|&(ing, qty)| self.tray_count_of(ing) >= qty);
            if all_met {
                out.push(idx);
            }
        }
        out
    }

    /// Tezgahtaki malzemeleri tüketerek `recipe_idx` tarifini üretir, çıktıyı çantaya/hotbar'a ekler.
    pub fn craft_from_tray(&mut self, recipe_idx: usize) -> bool {
        let Some(r) = CRAFTING_RECIPES.get(recipe_idx).copied() else {
            return false;
        };
        if self.survival_mode && r.requires_workbench && !self.using_workbench {
            self.set_toast("CALISMA MASASI GEREKLI!");
            return false;
        }
        if r.inputs.is_empty()
            || !r
                .inputs
                .iter()
                .all(|&(ing, qty)| self.tray_count_of(ing) >= qty)
        {
            self.set_toast("YETERSIZ MALZEME");
            return false;
        }
        for &(ing, mut need) in r.inputs {
            for slot in &mut self.craft_tray {
                if need == 0 {
                    break;
                }
                if let Some((k, qty)) = slot {
                    if *k == ing {
                        let take = (*qty).min(need);
                        *qty -= take;
                        need -= take;
                        if *qty == 0 {
                            *slot = None;
                        }
                    }
                }
            }
        }
        self.add_item(r.output, r.output_qty);
        self.set_toast(format!(
            "URETILDI: {} X{}",
            r.output.short_label(),
            r.output_qty
        ));
        true
    }

    /// `matching_tray_recipes()` listesindeki `row_idx` satırına karşılık gelen tarifi tezgahtan üretir.
    pub fn craft_from_tray_row(&mut self, row_idx: usize) -> bool {
        let matches = self.matching_tray_recipes();
        let Some(&recipe_idx) = matches.get(row_idx) else {
            return false;
        };
        self.craft_from_tray(recipe_idx)
    }

    pub fn toggle_survival_mode(&mut self) {
        self.dragging = None;
        if self.survival_mode {
            self.return_all_tray_items();
        }
        self.survival_mode = !self.survival_mode;
        self.set_toast(if self.survival_mode {
            "MOD: HAYATTA KALMA"
        } else {
            "MOD: YARATICI (SINIRSIZ)"
        });
    }

    pub fn reset_for_new_world(&mut self) {
        self.clear_objects();
        self.counts = Self::empty_counts();
        self.hotbar = [None; 9];
        self.craft_tray = [None; 4];
        self.hovered_item = None;
        self.hovered_tray = None;
        self.hovered_recipe = None;
        self.dragging = None;
        self.drag_cursor_hud = None;
        self.survival_mode = true;
        self.vitals = SurvivalVitals::full();
        self.open = false;
        self.using_workbench = false;
        self.drag_place_start = None;
        self.drag_break_start = None;
        self.drag_extra_y = 0;
        self.drag_dims = None;
    }

    /// `E` envanterinde sol tuş basıldığında sürükleme işlemini başlatır (veya üretim satırını anında üretir).
    pub fn begin_ui_drag(&mut self, hit: InventoryHit) {
        self.dragging = None;
        match hit {
            InventoryHit::BagSlot(slot) => {
                if let Some(item) = self.bag_item_at(slot) {
                    let qty = self.count_of(item);
                    if qty > 0 {
                        self.dragging = Some((DragSource::Bag(slot), item, qty));
                    }
                }
            }
            InventoryHit::HotbarSlot(slot) => {
                if slot < self.hotbar.len() {
                    if let Some(item) = self.hotbar[slot] {
                        let qty = if self.survival_mode {
                            self.count_of(item)
                        } else {
                            1
                        };
                        if !self.survival_mode || qty > 0 {
                            self.dragging = Some((DragSource::Hotbar(slot), item, qty));
                        } else {
                            self.select_slot(slot);
                        }
                    } else {
                        self.select_slot(slot);
                    }
                }
            }
            InventoryHit::TraySlot(slot) => {
                if slot < self.craft_tray.len() {
                    if let Some((item, qty)) = self.craft_tray[slot] {
                        self.dragging = Some((DragSource::Tray(slot), item, qty));
                    }
                }
            }
            InventoryHit::CatalogItem(item) => {
                self.dragging = Some((DragSource::Catalog, item, 1));
            }
            InventoryHit::TrayCraft(row_idx) => {
                self.craft_from_tray_row(row_idx);
            }
            InventoryHit::BagArea | InventoryHit::TrayArea => {}
        }
    }

    /// Sürüklenen eşyanın HUD-yerel `(lx, ly)` imleç konumunu günceller.
    pub fn update_ui_drag_cursor(&mut self, px: f32, py: f32, ext_w: u32, ext_h: u32) {
        let ox = (ext_w as i32 - HUD_WIDTH as i32) / 2;
        let oy = (ext_h as i32 - HUD_HEIGHT as i32) / 2;
        let lx = (px as i32 - ox).clamp(0, HUD_WIDTH.saturating_sub(1) as i32) as usize;
        let ly = (py as i32 - oy).clamp(0, HUD_HEIGHT.saturating_sub(1) as i32) as usize;
        self.drag_cursor_hud = Some((lx, ly));
    }

    /// `E` envanterinde sol tuş bırakıldığında sürükle-bırak veya hızlı tıklama eylemini tamamlar.
    pub fn finish_ui_drag(&mut self, drop_hit: Option<InventoryHit>) {
        let Some((source, item, _qty)) = self.dragging.take() else {
            return;
        };
        match source {
            DragSource::Bag(src_slot) => match drop_hit {
                Some(InventoryHit::TraySlot(_)) | Some(InventoryHit::TrayArea) => {
                    self.move_to_tray(item);
                }
                Some(InventoryHit::HotbarSlot(dst)) if dst < self.hotbar.len() => {
                    self.hotbar[dst] = Some(item);
                    self.active_slot = dst;
                }
                Some(InventoryHit::BagSlot(dst)) if dst == src_slot => {
                    // Hızlı tıklama: Çanta -> Tezgah
                    self.move_to_tray(item);
                }
                _ => {}
            },
            DragSource::Hotbar(src_slot) => match drop_hit {
                Some(InventoryHit::TraySlot(_)) | Some(InventoryHit::TrayArea) => {
                    if self.survival_mode {
                        self.move_to_tray(item);
                    }
                }
                Some(InventoryHit::HotbarSlot(dst)) if dst < self.hotbar.len() => {
                    if dst == src_slot {
                        // Hızlı tıklama: Hotbar slotunu seç
                        self.select_slot(dst);
                    } else if src_slot < self.hotbar.len() {
                        self.hotbar.swap(src_slot, dst);
                        self.active_slot = dst;
                    }
                }
                _ => {}
            },
            DragSource::Tray(src_tray) => match drop_hit {
                Some(InventoryHit::TraySlot(dst_tray)) if dst_tray == src_tray => {
                    // Hızlı tıklama: Tezgah -> Çantaya iade
                    self.return_tray_slot(src_tray);
                }
                Some(InventoryHit::TraySlot(dst_tray)) if dst_tray < self.craft_tray.len() => {
                    if src_tray < self.craft_tray.len() {
                        self.craft_tray.swap(src_tray, dst_tray);
                    }
                }
                Some(InventoryHit::TrayArea) => {}
                Some(InventoryHit::HotbarSlot(dst)) if dst < self.hotbar.len() => {
                    self.return_tray_slot(src_tray);
                    if !self.survival_mode || self.count_of(item) > 0 {
                        self.hotbar[dst] = Some(item);
                        self.active_slot = dst;
                    }
                }
                _ => {
                    // Çanta alanına veya tezgah dışına bırakıldı -> iade et
                    self.return_tray_slot(src_tray);
                }
            },
            DragSource::Catalog => match drop_hit {
                Some(InventoryHit::HotbarSlot(dst)) if dst < self.hotbar.len() => {
                    self.hotbar[dst] = Some(item);
                    self.active_slot = dst;
                }
                Some(InventoryHit::CatalogItem(dst_item)) if dst_item == item => {
                    // Hızlı tıklama: Katalog -> Aktif hotbar slotu
                    self.assign_item_to_active(item);
                }
                _ => {}
            },
        }
    }

    #[inline]
    pub fn active_item(&self) -> Option<ItemKind> {
        let item = self.hotbar[self.active_slot.min(8)]?;
        if self.survival_mode && self.count_of(item) == 0 {
            None
        } else {
            Some(item)
        }
    }

    pub fn select_slot(&mut self, slot: usize) {
        self.active_slot = slot.min(8);
    }

    pub fn scroll_slot(&mut self, delta: i32) {
        let next = (self.active_slot as i32 - delta).rem_euclid(9) as usize;
        self.active_slot = next;
    }

    pub fn assign_item_to_active(&mut self, item: ItemKind) {
        if self.survival_mode && self.count_of(item) == 0 {
            self.set_toast("ENVANTERDE YOK");
            return;
        }
        self.hotbar[self.active_slot.min(8)] = Some(item);
    }

    pub fn is_near_campfire(&self, pos: DVec3) -> bool {
        self.objects.iter().any(|o| {
            o.kind == ItemKind::Campfire && o.pos.distance_squared(pos) <= 36.0
        })
    }

    #[inline]
    pub fn build_scale(&self) -> f32 {
        BUILD_SCALES[self.build_scale_idx % BUILD_SCALES.len()]
    }

    pub fn cycle_build_scale(&mut self) {
        self.build_scale_idx = (self.build_scale_idx + 1) % BUILD_SCALES.len();
        self.drag_place_start = None;
        self.drag_break_start = None;
        self.drag_extra_y = 0;
        self.drag_dims = None;
    }

    pub fn cycle_build_axis(&mut self) {
        self.build_axis = self.build_axis.next();
    }

    /// Seçili yön kilidine (`BuildAxisMode`) göre sürükleme bitiş noktasını kamera ışınından hesaplar.
    /// Boş gökyüzüne veya su üstüne bakarken bile düz duvar (`VerticalWall`) veya köprü (`HorizontalXZ`) çekilebilir.
    pub fn project_drag_end(
        start: DVec3,
        eye: DVec3,
        fwd: Vec3,
        mode: BuildAxisMode,
        fallback_hit: Option<DVec3>,
        step: f64,
        extra_y: i32,
    ) -> DVec3 {
        let fd = fwd.normalize_or_zero().as_dvec3();
        let half = step * 0.5;
        let max_reach = 22.0f64;

        let intersect_horiz = || -> DVec3 {
            let plane_y = start.y + half;
            if fd.y.abs() > 1e-3 {
                let t = (plane_y - eye.y) / fd.y;
                if t > 0.4 && t < max_reach {
                    let p = eye + fd * t;
                    return DVec3::new(p.x, start.y, p.z);
                }
            }
            let p = eye + fd * 6.0;
            DVec3::new(p.x, start.y, p.z)
        };

        let intersect_vert = || -> DVec3 {
            // Kameraya en dik yatay eksen (X veya Z) üzerinden dikey duvar düzlemi
            if fd.x.abs() >= fd.z.abs() {
                let plane_x = start.x;
                if fd.x.abs() > 1e-3 {
                    let t = (plane_x - eye.x) / fd.x;
                    if t > 0.4 && t < max_reach {
                        let p = eye + fd * t;
                        return DVec3::new(start.x, p.y - half, p.z);
                    }
                }
            } else {
                let plane_z = start.z;
                if fd.z.abs() > 1e-3 {
                    let t = (plane_z - eye.z) / fd.z;
                    if t > 0.4 && t < max_reach {
                        let p = eye + fd * t;
                        return DVec3::new(p.x, p.y - half, start.z);
                    }
                }
            }
            let p = eye + fd * 6.0;
            DVec3::new(start.x, p.y - half, start.z)
        };

        let mut end = match mode {
            BuildAxisMode::Auto => fallback_hit.unwrap_or_else(intersect_horiz),
            BuildAxisMode::HorizontalXZ => intersect_horiz(),
            BuildAxisMode::VerticalWall => intersect_vert(),
            BuildAxisMode::AxisX => {
                let h = intersect_horiz();
                DVec3::new(h.x, start.y, start.z)
            }
            BuildAxisMode::AxisZ => {
                let h = intersect_horiz();
                DVec3::new(start.x, start.y, h.z)
            }
        };
        end.y += extra_y as f64 * step;
        end
    }

    pub fn build_scale_label(&self) -> &'static str {
        match self.build_scale_idx % BUILD_SCALES.len() {
            0 => "100CM",
            1 => "50CM",
            2 => "25CM",
            _ => "12.5CM",
        }
    }

    pub fn place(&mut self, kind: ItemKind, pos: DVec3, yaw: f32, scale: f32) {
        let is_cube = kind.species_idx() == SPECIES_OBJ_CUBE;
        let final_yaw = if is_cube { 0.0 } else { yaw };
        let final_scale = if is_cube { scale.clamp(0.125, 1.0) } else { 1.0 };
        self.objects.push(PlacedObject {
            kind,
            pos,
            yaw: final_yaw,
            scale: final_scale,
        });
        self.dirty_gpu = true;
    }

    /// Yeni konulacak nesnenin mevcut herhangi bir yerleştirilmiş nesneyle çakışıp çakışmadığını kontrol eder.
    pub fn overlaps_any(&self, pos: DVec3, he: Vec3) -> bool {
        let eps = (he.x.min(he.y).min(he.z) as f64 * 0.12).clamp(0.005, 0.04);
        let amin = DVec3::new(pos.x - he.x as f64 + eps, pos.y + eps, pos.z - he.z as f64 + eps);
        let amax = DVec3::new(
            pos.x + he.x as f64 - eps,
            pos.y + (he.y * 2.0) as f64 - eps,
            pos.z + he.z as f64 - eps,
        );
        for obj in &self.objects {
            let (bmin, bmax) = obj.aabb();
            if amin.x < bmax.x
                && amax.x > bmin.x
                && amin.y < bmax.y
                && amax.y > bmin.y
                && amin.z < bmax.z
                && amax.z > bmin.z
            {
                return true;
            }
        }
        false
    }

    /// Işık engelleme için ışık kaynağının kendisi hariç opak blok kontrolü.
    fn is_solid_blocker_excluding(&self, p: Vec3, exclude_idx: usize) -> bool {
        let pd = p.as_dvec3();
        for (idx, obj) in self.objects.iter().enumerate() {
            if idx == exclude_idx
                || !matches!(
                    obj.kind.species_idx(),
                    SPECIES_OBJ_CUBE | SPECIES_OBJ_WORKBENCH | SPECIES_OBJ_FURNACE
                )
            {
                continue;
            }
            if obj.kind.is_emissive_cube() {
                continue;
            }
            let (bmin, bmax) = obj.aabb();
            if pd.x >= bmin.x
                && pd.x <= bmax.x
                && pd.y >= bmin.y
                && pd.y <= bmax.y
                && pd.z >= bmin.z
                && pd.z <= bmax.z
            {
                return true;
            }
        }
        false
    }

    /// Oyuncu çarpışması için yerleştirilen 1 m blokların katılık kontrolü (üstüne çıkıp yürünebilir!).
    #[inline]
    pub fn is_solid_at(&self, p: Vec3) -> bool {
        if self.objects.is_empty() {
            return false;
        }
        let pd = p.as_dvec3();
        for obj in &self.objects {
            if !matches!(
                obj.kind.species_idx(),
                SPECIES_OBJ_CUBE | SPECIES_OBJ_WORKBENCH | SPECIES_OBJ_FURNACE
            ) {
                continue;
            }
            let (bmin, bmax) = obj.aabb();
            if pd.x >= bmin.x
                && pd.x <= bmax.x
                && pd.y >= bmin.y
                && pd.y <= bmax.y
                && pd.z >= bmin.z
                && pd.z <= bmax.z
            {
                return true;
            }
        }
        false
    }

    pub fn remove(&mut self, idx: usize) -> Option<PlacedObject> {
        if idx < self.objects.len() {
            self.dirty_gpu = true;
            Some(self.objects.swap_remove(idx))
        } else {
            None
        }
    }

    pub fn clear_objects(&mut self) {
        self.objects.clear();
        self.drag_place_start = None;
        self.drag_break_start = None;
        self.dirty_gpu = true;
    }

    /// Sürükle-inşa / sürükle-kır için seçili `step` (`1.0 / 0.5 / 0.25 / 0.125 m`) ölçeğinde
    /// başlangıç ve bitiş hücreleri arasındaki tüm konumları, toplam kutu merkezini ve yarı-boyutlarını döndürür.
    pub fn compute_drag_cells(
        start: DVec3,
        end: DVec3,
        step: f64,
        max_span: i32,
    ) -> (DVec3, Vec3, Vec<DVec3>) {
        let half = step * 0.5;
        let sx = ((start.x - half) / step).round() as i32;
        let sy = (start.y / step).round() as i32;
        let sz = ((start.z - half) / step).round() as i32;
        let ex = (((end.x - half) / step).round() as i32).clamp(sx - max_span, sx + max_span);
        let ey = ((end.y / step).round() as i32).clamp(sy - max_span, sy + max_span);
        let ez = (((end.z - half) / step).round() as i32).clamp(sz - max_span, sz + max_span);

        let (x0, x1) = (sx.min(ex), sx.max(ex));
        let (y0, y1) = (sy.min(ey), sy.max(ey));
        let (z0, z1) = (sz.min(ez), sz.max(ez));

        let cx = (x0 + x1) as f64 * 0.5 * step + half;
        let cy = (y0 + y1) as f64 * 0.5 * step + half;
        let cz = (z0 + z1) as f64 * 0.5 * step + half;
        let he = Vec3::new(
            ((x1 - x0 + 1) as f64 * half) as f32,
            ((y1 - y0 + 1) as f64 * half) as f32,
            ((z1 - z0 + 1) as f64 * half) as f32,
        );

        let mut cells = Vec::new();
        for y in y0..=y1 {
            for z in z0..=z1 {
                for x in x0..=x1 {
                    if cells.len() >= 512 {
                        return (DVec3::new(cx, cy, cz), he, cells);
                    }
                    cells.push(DVec3::new(
                        x as f64 * step + half,
                        y as f64 * step,
                        z as f64 * step + half,
                    ));
                }
            }
        }
        (DVec3::new(cx, cy, cz), he, cells)
    }

    /// Verilen 3B kutu içindeki tüm yerleştirilmiş nesneleri tek hamlede kaldırır ve hayatta kalma modunda iade eder.
    pub fn remove_in_box(&mut self, center: DVec3, he: Vec3) -> usize {
        let eps = 0.02f64;
        let bmin = DVec3::new(
            center.x - he.x as f64 - eps,
            center.y - he.y as f64 - eps,
            center.z - he.z as f64 - eps,
        );
        let bmax = DVec3::new(
            center.x + he.x as f64 + eps,
            center.y + he.y as f64 + eps,
            center.z + he.z as f64 + eps,
        );
        let mut refunded: Vec<ItemKind> = Vec::new();
        let before = self.objects.len();
        self.objects.retain(|obj| {
            let ohe = obj.half_extents();
            let c = DVec3::new(obj.pos.x, obj.pos.y + ohe.y as f64, obj.pos.z);
            let inside = c.x >= bmin.x
                && c.x <= bmax.x
                && c.y >= bmin.y
                && c.y <= bmax.y
                && c.z >= bmin.z
                && c.z <= bmax.z;
            if inside {
                refunded.push(obj.kind);
            }
            !inside
        });
        let removed = before - self.objects.len();
        if removed > 0 {
            if self.survival_mode {
                for kind in refunded {
                    self.add_item(kind, 1);
                }
            }
            self.dirty_gpu = true;
        }
        removed
    }

    /// Yerleştirilen tüm atomik nesnelere karşı kesin ışın-AABB kesişimi: `(nesne_indeksi, mesafe, normal)`.
    pub fn raycast_objects(
        &self,
        origin: DVec3,
        dir: Vec3,
        max_dist: f32,
    ) -> Option<(usize, f32, Vec3)> {
        let d = dir.normalize_or_zero().as_dvec3();
        if d.length_squared() < 1e-6 {
            return None;
        }
        let mut best: Option<(usize, f32, Vec3)> = None;
        let mut best_t = max_dist as f64;

        for (idx, obj) in self.objects.iter().enumerate() {
            let (bmin, bmax) = obj.aabb();
            let mut tmin = 0.0f64;
            let mut tmax = best_t;
            let mut hit_n = Vec3::Y;

            let axes = [
                (origin.x, d.x, bmin.x, bmax.x, Vec3::X),
                (origin.y, d.y, bmin.y, bmax.y, Vec3::Y),
                (origin.z, d.z, bmin.z, bmax.z, Vec3::Z),
            ];
            let mut missed = false;
            for (o, dir_c, mn, mx, axis) in axes {
                if dir_c.abs() < 1e-9 {
                    if o < mn || o > mx {
                        missed = true;
                        break;
                    }
                } else {
                    let inv = 1.0 / dir_c;
                    let mut t1 = (mn - o) * inv;
                    let mut t2 = (mx - o) * inv;
                    let mut n_cand = -axis;
                    if t1 > t2 {
                        std::mem::swap(&mut t1, &mut t2);
                        n_cand = axis;
                    }
                    if t1 > tmin {
                        tmin = t1;
                        hit_n = n_cand;
                    }
                    tmax = tmax.min(t2);
                    if tmin > tmax {
                        missed = true;
                        break;
                    }
                }
            }
            if !missed && tmin > 0.05 && tmin < best_t {
                best_t = tmin;
                best = Some((idx, tmin as f32, hit_n));
            }
        }
        best
    }

    /// Kameraya en yakın 32 dinamik nokta ışığı ve her ışık için 6-yönlü duvar/engel mesafelerini paketler.
    pub fn build_point_lights<F: Fn(Vec3) -> bool>(
        &self,
        cam_pos: DVec3,
        time: f32,
        world_solid: F,
    ) -> (
        [f32; 4],
        [[f32; 4]; MAX_POINT_LIGHTS],
        [[f32; 4]; MAX_POINT_LIGHTS],
        [[f32; 4]; MAX_POINT_LIGHTS],
        [[f32; 4]; MAX_POINT_LIGHTS],
    ) {
        const DIRS6: [Vec3; 6] = [
            Vec3::X,
            Vec3::Y,
            Vec3::Z,
            Vec3::NEG_X,
            Vec3::NEG_Y,
            Vec3::NEG_Z,
        ];
        let mut cands: Vec<(f64, [f32; 4], [f32; 4], [f32; 4], [f32; 4])> = Vec::new();
        for (i, obj) in self.objects.iter().enumerate() {
            let Some((radius, col, base_int, y_off, flicker)) = obj.kind.point_light() else {
                continue;
            };
            let eff_y_off = y_off * obj.scale;
            let world_p = DVec3::new(obj.pos.x, obj.pos.y + eff_y_off as f64, obj.pos.z);
            let rel = world_p - cam_pos;
            let d2 = rel.length_squared();
            let max_cull = (radius as f64 + 64.0).powi(2);
            if d2 > max_cull {
                continue;
            }
            let flick = if flicker {
                0.88 + 0.14 * (time * 7.8 + i as f32 * 2.3).sin()
                    + 0.06 * (time * 16.5 + i as f32 * 5.1).cos()
            } else {
                1.0
            };
            let ohe = obj.half_extents();
            let wp_f = world_p.as_vec3();
            let mut occ_d = [radius; 6];
            for (di, &dir) in DIRS6.iter().enumerate() {
                let start_t = (dir.x.abs() * ohe.x + dir.y.abs() * ohe.y + dir.z.abs() * ohe.z) + 0.08;
                let mut t = start_t;
                while t < radius {
                    let sp = wp_f + dir * t;
                    if world_solid(sp) || self.is_solid_blocker_excluding(sp, i) {
                        occ_d[di] = t;
                        break;
                    }
                    t += 0.25;
                }
            }
            cands.push((
                d2,
                [rel.x as f32, rel.y as f32, rel.z as f32, radius],
                [col[0], col[1], col[2], base_int * flick],
                [occ_d[0], occ_d[1], occ_d[2], occ_d[3]],
                [occ_d[4], occ_d[5], 0.0, 0.0],
            ));
        }
        cands.sort_by(|a, b| a.0.total_cmp(&b.0));
        let count = cands.len().min(MAX_POINT_LIGHTS);
        let mut pos_rad = [[0.0f32; 4]; MAX_POINT_LIGHTS];
        let mut col_int = [[0.0f32; 4]; MAX_POINT_LIGHTS];
        let mut occ_a = [[0.0f32; 4]; MAX_POINT_LIGHTS];
        let mut occ_b = [[0.0f32; 4]; MAX_POINT_LIGHTS];
        for i in 0..count {
            pos_rad[i] = cands[i].1;
            col_int[i] = cands[i].2;
            occ_a[i] = cands[i].3;
            occ_b[i] = cands[i].4;
        }
        ([count as f32, 0.0, 0.0, 0.0], pos_rad, col_int, occ_a, occ_b)
    }

    /// Yerleştirilen nesneleri `flora` GPU instancing tamponu için 4 nesne slotuna paketler.
    pub fn append_flora_instances(
        &self,
        anchor: DVec3,
        lists: &mut [Vec<FloraInstance>; mirugeng_render::flora::FLORA_SPECIES_COUNT],
    ) {
        for obj in &self.objects {
            let sp = obj.kind.species_idx();
            let rel = obj.pos - anchor;
            let rgb = obj.kind.rgb();
            // Negatif ölçek = `flora.vert`'te tam-blok emissive (HDR parlayan ışık bloğu) işareti!
            let scale_signed = if obj.kind.is_emissive_cube() {
                -obj.scale
            } else {
                obj.scale
            };
            lists[sp].push(FloraInstance {
                pos_scale: [rel.x as f32, obj.pos.y as f32, rel.z as f32, scale_signed],
                rot_color: [obj.yaw, rgb[0], rgb[1], rgb[2]],
            });
        }
    }
}

fn blit_sprite_14x14(
    canvas: &mut DebugHudCanvas,
    x: usize,
    y: usize,
    rows: [&str; 14],
    palette: impl Fn(u8) -> u8,
) {
    for (dy, row) in rows.iter().enumerate() {
        for (dx, b) in row.bytes().enumerate().take(14) {
            if b == b'.' {
                continue;
            }
            let col = palette(b);
            if col != 0 {
                canvas.set_pixel(x + dx, y + dy, col);
            }
        }
    }
}

/// 18 `ItemKind` varyantının tamamı için 14×14 prosedürel voksel piksel-sanat ikonu çizer.
pub fn draw_item_icon(canvas: &mut DebugHudCanvas, x: usize, y: usize, item: ItemKind) {
    const CUBE_STD: [&str; 14] = [
        ".....____.....",
        "...__TTTT__...",
        ".._TTtTTTtT_..",
        "._TTTtTTtTTT_.",
        "._LLTTTTTTRR_.",
        "._LLlLLLLRrR_.",
        "._LLLLLLRRRR_.",
        "._LlLLLLLRrR_.",
        "._LLLLLLRRRR_.",
        "._LLlLLLLRrR_.",
        "._LLLLLLRRRR_.",
        ".._LLLLRRRR_..",
        "...__LLRR__...",
        ".....____.....",
    ];
    const CUBE_PLANK: [&str; 14] = [
        ".....____.....",
        "...__TTTT__...",
        ".._TTtTTTtT_..",
        "._TTTTTTTTTT_.",
        "._LLTTTTTTRR_.",
        "._LLLLLLRRRR_.",
        "._llllllrrrr_.",
        "._LLLLLLRRRR_.",
        "._LLLLLLRRRR_.",
        "._llllllrrrr_.",
        "._LLLLLLRRRR_.",
        ".._LLLLRRRR_..",
        "...__LLRR__...",
        ".....____.....",
    ];
    const CUBE_LOG: [&str; 14] = [
        ".....____.....",
        "...__TTTT__...",
        ".._TTbbbbTT_..",
        "._TTbTTTTbTT_.",
        "._LLbTTTTbRR_.",
        "._LlLlLlRrRr_.",
        "._LlLlLlRrRr_.",
        "._LlLlLlRrRr_.",
        "._LlLlLlRrRr_.",
        "._LlLlLlRrRr_.",
        "._LlLlLlRrRr_.",
        ".._LlLLRrRR_..",
        "...__LLRR__...",
        ".....____.....",
    ];
    const CUBE_GRASS: [&str; 14] = [
        ".....____.....",
        "...__GGGG__...",
        ".._GGgGGGgG_..",
        "._GGGGGGGGGG_.",
        "._GGgGGGGgGG_.",
        "._GGGgGGgGGG_.",
        "._LLGgLLrGRR_.",
        "._LLLLLLRRRR_.",
        "._LlLLLLLRrR_.",
        "._LLLLLLRRRR_.",
        "._LLlLLLLRrR_.",
        ".._LLLLRRRR_..",
        "...__LLRR__...",
        ".....____.....",
    ];
    const CUBE_GLOW: [&str; 14] = [
        ".....____.....",
        "...__TTTT__...",
        ".._TTWWWWTT_..",
        "._TTWWWWWWTT_.",
        "._LLTTWWTTTR_.",
        "._LLWWLLWWRR_.",
        "._LLWWLLWWRR_.",
        "._LLWWLLWWRR_.",
        "._LLLLLLRRRR_.",
        "._LLLLLLRRRR_.",
        "._LLLLLLRRRR_.",
        ".._LLLLRRRR_..",
        "...__LLRR__...",
        ".....____.....",
    ];
    const SPRITE_TORCH: [&str; 14] = [
        "......FF......",
        ".....FYYF.....",
        "....FFYWFF....",
        "....FYWWYF....",
        ".....FYYF.....",
        "......FF......",
        "......BB......",
        "......WB......",
        "......WB......",
        "......WB......",
        "......WB......",
        "......WB......",
        "......BB......",
        "..............",
    ];
    const SPRITE_LANTERN: [&str; 14] = [
        ".....SSSS.....",
        "....S....S....",
        "...BBBBBBBB...",
        "..BBSSSSSSBB..",
        "..BSSFYYFSSB..",
        "..BSSYWWYSSB..",
        "..BSSYWWYSSB..",
        "..BSSYWWYSSB..",
        "..BSSFYYFSSB..",
        "..BBSSSSSSBB..",
        "...BBBBBBBB...",
        "....BBBBBB....",
        "..............",
        "..............",
    ];
    const SPRITE_CAMPFIRE: [&str; 14] = [
        "......FF......",
        ".....FYYF.....",
        "....FFYWFF....",
        "...FFYWWYFF...",
        "....FYYYYF....",
        ".....FYYF.....",
        "..BB..FF..BB..",
        ".BWWBBBBBBWWB.",
        "..BBBBBBBBBB..",
        ".BWWBBBBBBWWB.",
        ".SSBBBBBBBBSS.",
        "..SSSSSSSSSS..",
        "..............",
        "..............",
    ];
    const SPRITE_STICK: [&str; 14] = [
        "...........SS.",
        "..........SWS.",
        ".........SWB..",
        "........SWB...",
        ".......SWB....",
        "......SWB.....",
        ".....SWB......",
        "....SWB.......",
        "...SWB........",
        "..SWB.........",
        ".SWB..........",
        ".BB...........",
        "..............",
        "..............",
    ];
    const SPRITE_AXE: [&str; 14] = [
        "......HHHHH...",
        ".....HhhhhhH..",
        "....HhhhhhHWW.",
        "....HhhhhHWWB.",
        "....HhhhHWWB..",
        ".....HHHWWB...",
        ".......WWB....",
        "......WWB.....",
        ".....WWB......",
        "....WWB.......",
        "...WWB........",
        "..WWB.........",
        "..BB..........",
        "..............",
    ];
    const SPRITE_PICKAXE: [&str; 14] = [
        "....HHHHHHH...",
        "...HhhhhhhhH..",
        "..HhhH...HhhH.",
        ".HhhH...WWHhhH",
        ".HHH...WWB.Hhh",
        "......WWB...HH",
        ".....WWB......",
        "....WWB.......",
        "...WWB........",
        "..WWB.........",
        ".WWB..........",
        ".BB...........",
        "..............",
        "..............",
    ];

    match item {
        ItemKind::StoneBlock => blit_sprite_14x14(canvas, x, y, CUBE_STD, |b| match b {
            b'_' => HUD_SHADOW,
            b'T' => HUD_ICON_STEEL,
            b't' => HUD_ICON_STONE,
            b'L' => HUD_ICON_STONE,
            b'l' => HUD_ICON_STEEL,
            b'R' => HUD_ICON_STONE_DARK,
            b'r' => HUD_ICON_BASALT,
            _ => 0,
        }),
        ItemKind::WoodBlock => blit_sprite_14x14(canvas, x, y, CUBE_PLANK, |b| match b {
            b'_' => HUD_SHADOW,
            b'T' => HUD_ICON_SAND,
            b't' => HUD_ICON_WOOD,
            b'L' => HUD_ICON_WOOD,
            b'l' => HUD_ICON_BARK,
            b'R' => HUD_ICON_BARK,
            b'r' => HUD_SHADOW,
            _ => 0,
        }),
        ItemKind::Log => blit_sprite_14x14(canvas, x, y, CUBE_LOG, |b| match b {
            b'_' => HUD_SHADOW,
            b'T' => HUD_ICON_SAND,
            b'b' => HUD_ICON_WOOD,
            b'L' => HUD_ICON_BARK,
            b'l' => HUD_ICON_WOOD,
            b'R' => HUD_ICON_BARK,
            b'r' => HUD_SHADOW,
            _ => 0,
        }),
        ItemKind::SandstoneBlock => blit_sprite_14x14(canvas, x, y, CUBE_PLANK, |b| match b {
            b'_' => HUD_SHADOW,
            b'T' => HUD_ICON_YELLOW,
            b't' => HUD_ICON_SAND,
            b'L' => HUD_ICON_SAND,
            b'l' => HUD_ICON_WOOD,
            b'R' => HUD_ICON_WOOD,
            b'r' => HUD_ICON_BARK,
            _ => 0,
        }),
        ItemKind::BasaltBlock => blit_sprite_14x14(canvas, x, y, CUBE_STD, |b| match b {
            b'_' => HUD_SHADOW,
            b'T' => HUD_ICON_STONE_DARK,
            b't' => HUD_ICON_STONE,
            b'L' => HUD_ICON_BASALT,
            b'l' => HUD_ICON_STONE_DARK,
            b'R' => HUD_SHADOW,
            b'r' => HUD_ICON_BASALT,
            _ => 0,
        }),
        ItemKind::GrassBlock => blit_sprite_14x14(canvas, x, y, CUBE_GRASS, |b| match b {
            b'_' => HUD_SHADOW,
            b'G' => HUD_ICON_GRASS,
            b'g' => HUD_ICON_EMERALD,
            b'L' => HUD_ICON_WOOD,
            b'l' => HUD_ICON_BARK,
            b'R' => HUD_ICON_BARK,
            b'r' => HUD_ICON_GRASS,
            _ => 0,
        }),
        ItemKind::SnowBlock => blit_sprite_14x14(canvas, x, y, CUBE_STD, |b| match b {
            b'_' => HUD_SHADOW,
            b'T' => HUD_WHITE,
            b't' => HUD_ICON_SNOW,
            b'L' => HUD_ICON_SNOW,
            b'l' => HUD_WHITE,
            b'R' => HUD_ICON_STEEL,
            b'r' => HUD_ICON_CRYSTAL,
            _ => 0,
        }),
        ItemKind::WarmLightBlock => blit_sprite_14x14(canvas, x, y, CUBE_GLOW, |b| match b {
            b'_' => HUD_ICON_BARK,
            b'W' => HUD_WHITE,
            b'T' => HUD_ICON_YELLOW,
            b'L' => HUD_ICON_YELLOW,
            b'R' => HUD_ICON_FLAME,
            _ => 0,
        }),
        ItemKind::CoolLightBlock => blit_sprite_14x14(canvas, x, y, CUBE_GLOW, |b| match b {
            b'_' => HUD_ICON_BASALT,
            b'W' => HUD_WHITE,
            b'T' => HUD_ICON_SNOW,
            b'L' => HUD_ICON_CRYSTAL,
            b'R' => HUD_CYAN,
            _ => 0,
        }),
        ItemKind::EmeraldLightBlock => blit_sprite_14x14(canvas, x, y, CUBE_GLOW, |b| match b {
            b'_' => HUD_SHADOW,
            b'W' => HUD_WHITE,
            b'T' => HUD_ICON_EMERALD,
            b'L' => HUD_ICON_EMERALD,
            b'R' => HUD_ICON_GRASS,
            _ => 0,
        }),
        ItemKind::Torch => blit_sprite_14x14(canvas, x, y, SPRITE_TORCH, |b| match b {
            b'F' => HUD_ICON_FLAME,
            b'Y' => HUD_ICON_YELLOW,
            b'W' => HUD_WHITE,
            b'B' => HUD_ICON_BARK,
            _ => 0,
        }),
        ItemKind::Lantern => blit_sprite_14x14(canvas, x, y, SPRITE_LANTERN, |b| match b {
            b'S' => HUD_ICON_STEEL,
            b'B' => HUD_ICON_BASALT,
            b'F' => HUD_ICON_FLAME,
            b'Y' => HUD_ICON_YELLOW,
            b'W' => HUD_WHITE,
            _ => 0,
        }),
        ItemKind::Campfire => blit_sprite_14x14(canvas, x, y, SPRITE_CAMPFIRE, |b| match b {
            b'F' => HUD_ICON_FLAME,
            b'Y' => HUD_ICON_YELLOW,
            b'W' => HUD_WHITE,
            b'B' => HUD_ICON_BARK,
            b'S' => HUD_ICON_STONE_DARK,
            _ => 0,
        }),
        ItemKind::Stick => blit_sprite_14x14(canvas, x, y, SPRITE_STICK, |b| match b {
            b'S' => HUD_ICON_SAND,
            b'W' => HUD_ICON_WOOD,
            b'B' => HUD_ICON_BARK,
            _ => 0,
        }),
        ItemKind::WoodAxe => blit_sprite_14x14(canvas, x, y, SPRITE_AXE, |b| match b {
            b'H' => HUD_ICON_BARK,
            b'h' => HUD_ICON_WOOD,
            b'W' => HUD_ICON_SAND,
            b'B' => HUD_ICON_BARK,
            _ => 0,
        }),
        ItemKind::StoneAxe => blit_sprite_14x14(canvas, x, y, SPRITE_AXE, |b| match b {
            b'H' => HUD_ICON_STONE_DARK,
            b'h' => HUD_ICON_STEEL,
            b'W' => HUD_ICON_WOOD,
            b'B' => HUD_ICON_BARK,
            _ => 0,
        }),
        ItemKind::WoodPickaxe => blit_sprite_14x14(canvas, x, y, SPRITE_PICKAXE, |b| match b {
            b'H' => HUD_ICON_BARK,
            b'h' => HUD_ICON_WOOD,
            b'W' => HUD_ICON_SAND,
            b'B' => HUD_ICON_BARK,
            _ => 0,
        }),
        ItemKind::StonePickaxe => blit_sprite_14x14(canvas, x, y, SPRITE_PICKAXE, |b| match b {
            b'H' => HUD_ICON_STONE_DARK,
            b'h' => HUD_ICON_STEEL,
            b'W' => HUD_ICON_WOOD,
            b'B' => HUD_ICON_BARK,
            _ => 0,
        }),
        ItemKind::RawMeat => blit_sprite_14x14(
            canvas,
            x,
            y,
            [
                "..............",
                ".....MMMM.....",
                "...MMMMMMMM...",
                "..MMMBBMMMMM..",
                "..MMBWWBMMMM..",
                "..MMMBBMMMMM..",
                "..MMMMMMMMMM..",
                "...MMMMMMMM...",
                "....MMMMMM....",
                ".....MMMM.....",
                "......MM......",
                "..............",
                "..............",
                "..............",
            ],
            |b| match b {
                b'M' => HUD_RED,
                b'B' => HUD_ICON_FLAME,
                b'W' => HUD_WHITE,
                _ => 0,
            },
        ),
        ItemKind::CookedMeat => blit_sprite_14x14(
            canvas,
            x,
            y,
            [
                "..............",
                ".....MMMM.....",
                "...MMMMMMMM...",
                "..MMMBBMMMMM..",
                "..MMBWWBMMMM..",
                "..MMMBBMMMMM..",
                "..MMMMMMMMMM..",
                "...MMMMMMMM...",
                "....MMMMMM....",
                ".....MMMM.....",
                "......MM......",
                "..............",
                "..............",
                "..............",
            ],
            |b| match b {
                b'M' => HUD_ICON_BARK,
                b'B' => HUD_ICON_WOOD,
                b'W' => HUD_ICON_SAND,
                _ => 0,
            },
        ),
        ItemKind::Workbench => blit_sprite_14x14(
            canvas,
            x,
            y,
            [
                "..............",
                ".BBBBBBBBBBBB.",
                ".BWWBWWWWBWWB.",
                ".BBBBBBBBBBBB.",
                ".BWWBWWWWBWWB.",
                ".BBBBBBBBBBBB.",
                "..WW......WW..",
                "..WW......WW..",
                "..WW......WW..",
                "..WW......WW..",
                "..BB......BB..",
                "..BB......BB..",
                "..............",
                "..............",
            ],
            |b| match b {
                b'B' => HUD_ICON_BARK,
                b'W' => HUD_ICON_WOOD,
                _ => 0,
            },
        ),
        ItemKind::Furnace => blit_sprite_14x14(
            canvas,
            x,
            y,
            [
                "..............",
                ".SSSSSSSSSSSS.",
                ".SssssssssssS.",
                ".SsSSSSSSSSsS.",
                ".SsS..FF..SsS.",
                ".SsS.FYYF.SsS.",
                ".SsS.FFFF.SsS.",
                ".SsSSSSSSSSsS.",
                ".SssssssssssS.",
                ".SsSSSSSSSSsS.",
                ".SsSBBBBBBssS.",
                ".SSSSSSSSSSSS.",
                "..............",
                "..............",
            ],
            |b| match b {
                b'S' => HUD_ICON_STONE_DARK,
                b's' => HUD_ICON_STONE,
                b'F' => HUD_ICON_FLAME,
                b'Y' => HUD_ICON_YELLOW,
                b'B' => HUD_ICON_BASALT,
                _ => 0,
            },
        ),
        ItemKind::IronOre => blit_sprite_14x14(
            canvas,
            x,
            y,
            [
                "..............",
                "...SSSSSSSS...",
                "..SSsIIssSSS..",
                ".SSssIIsssSSS.",
                ".SssssssIIssS.",
                ".SsIIsssssssS.",
                ".SsIIsssIIssS.",
                ".SssssssIIssS.",
                "..SSssssssSS..",
                "...SSSSSSSS...",
                "..............",
                "..............",
                "..............",
                "..............",
            ],
            |b| match b {
                b'S' => HUD_ICON_STONE_DARK,
                b's' => HUD_ICON_STONE,
                b'I' => HUD_ICON_SAND,
                _ => 0,
            },
        ),
        ItemKind::IronIngot => blit_sprite_14x14(
            canvas,
            x,
            y,
            [
                "..............",
                "..............",
                "....WWWWWW....",
                "...WSSSSSSW...",
                "..WSSSSSSSSW..",
                "..WSSWWWWSSW..",
                "..WSSSSSSSSW..",
                "..BSSSSSSSSB..",
                "...BBBBBBBB...",
                "..............",
                "..............",
                "..............",
                "..............",
                "..............",
            ],
            |b| match b {
                b'W' => HUD_WHITE,
                b'S' => HUD_ICON_STEEL,
                b'B' => HUD_ICON_STONE_DARK,
                _ => 0,
            },
        ),
        ItemKind::IronAxe => blit_sprite_14x14(canvas, x, y, SPRITE_AXE, |b| match b {
            b'H' => HUD_ICON_STEEL,
            b'h' => HUD_WHITE,
            b'W' => HUD_ICON_WOOD,
            b'B' => HUD_ICON_BARK,
            _ => 0,
        }),
        ItemKind::IronPickaxe => blit_sprite_14x14(canvas, x, y, SPRITE_PICKAXE, |b| match b {
            b'H' => HUD_ICON_STEEL,
            b'h' => HUD_WHITE,
            b'W' => HUD_ICON_WOOD,
            b'B' => HUD_ICON_BARK,
            _ => 0,
        }),
    }
}

fn draw_vital_bar(
    canvas: &mut DebugHudCanvas,
    x: usize,
    y: usize,
    w: usize,
    h: usize,
    pct: f32,
    fill_col: u8,
    label: &str,
) {
    canvas.fill_rect(x, y, w, h, HUD_BG);
    let inner_w = w.saturating_sub(2);
    let fill_w = ((inner_w as f32) * (pct / 100.0).clamp(0.0, 1.0)).round() as usize;
    if fill_w > 0 {
        canvas.fill_rect(x + 1, y + 1, fill_w, h.saturating_sub(2), fill_col);
    }
    canvas.draw_rect_border(x, y, w, h, 1, HUD_BORDER);
    canvas.draw_text_at(x + 4, y + 2, label, HUD_WHITE, 1);
}

/// Ekranın altında 9-slotlu hotbar'ı ve hayatta kalma barlarını çizer (`sky_hud.frag` satır `380..480`).
pub fn draw_hotbar_strip(canvas: &mut DebugHudCanvas, inv: &InventoryState) {
    let slot_w = 50usize;
    let gap = 4usize;
    let total_w = 9 * slot_w + 8 * gap; // 482 px
    let x0 = (HUD_WIDTH - total_w) / 2;
    let y0 = HUD_HEIGHT - 50; // 430..472 (slotlar)

    if let Some(toast) = inv.active_toast() {
        let tw = (toast.len() * 6 + 16).clamp(120, 320);
        let tx = (HUD_WIDTH - tw) / 2;
        canvas.fill_rect(tx, 381, tw, 15, HUD_BG);
        canvas.draw_rect_border(tx, 381, tw, 15, 1, HUD_CYAN);
        canvas.draw_text_at(tx + 8, 385, toast, HUD_CYAN, 1);
    }

    // Hayatta kalma modunda: CAN, ACLIK ve ENERJI (su altinda NEFES) barları
    if inv.survival_mode {
        let bar_y = 398usize;
        let bar_h = 11usize;
        let bar_w = 156usize;
        let hp_lbl = format!("CAN {}", inv.vitals.health.ceil() as i32);
        let hu_lbl = format!("ACLIK {}", inv.vitals.hunger.ceil() as i32);
        draw_vital_bar(canvas, x0 - 4, bar_y, bar_w, bar_h, inv.vitals.health, HUD_RED, &hp_lbl);
        draw_vital_bar(
            canvas,
            x0 - 4 + bar_w + 11,
            bar_y,
            bar_w,
            bar_h,
            inv.vitals.hunger,
            HUD_GOLD,
            &hu_lbl,
        );
        if inv.vitals.underwater || inv.vitals.oxygen < 99.0 {
            let o2_lbl = format!("NEFES {}", inv.vitals.oxygen.ceil() as i32);
            draw_vital_bar(
                canvas,
                x0 - 4 + (bar_w + 11) * 2,
                bar_y,
                bar_w,
                bar_h,
                inv.vitals.oxygen,
                HUD_CYAN,
                &o2_lbl,
            );
        } else {
            let en_lbl = format!("ENERJI {}", inv.vitals.energy.ceil() as i32);
            draw_vital_bar(
                canvas,
                x0 - 4 + (bar_w + 11) * 2,
                bar_y,
                bar_w,
                bar_h,
                inv.vitals.energy,
                HUD_GREEN,
                &en_lbl,
            );
        }
    }

    let mode_tag = if inv.survival_mode { "HK" } else { "YR" };
    let title = if let Some((w, h, d)) = inv.drag_dims {
        format!(
            "INSA {}X{}X{} [{}] X:{} (TEKER:+Y)",
            w,
            h,
            d,
            inv.build_scale_label(),
            inv.build_axis.label()
        )
    } else if let Some(item) = inv.active_item() {
        format!(
            "[{}] {} [{}] X:{} (ENTER:KOMUT)",
            mode_tag,
            item.label(),
            inv.build_scale_label(),
            inv.build_axis.label()
        )
    } else {
        format!(
            "[{}] BOS SLOT (SOL TIK: TOPLA | E: ENVANTER | ENTER: KOMUT)",
            mode_tag
        )
    };
    let dragging_to_hotbar = inv.dragging.is_some();
    canvas.fill_rect(x0 - 4, y0 - 18, total_w + 8, 14, HUD_BG);
    canvas.draw_text_at(x0, y0 - 14, &title, HUD_GOLD, 1);
    canvas.fill_rect(x0 - 4, y0 - 4, total_w + 8, 48, HUD_BG);
    canvas.draw_rect_border(
        x0 - 4,
        y0 - 4,
        total_w + 8,
        48,
        1,
        if dragging_to_hotbar { HUD_CYAN } else { HUD_BORDER },
    );

    for i in 0..9 {
        let sx = x0 + i * (slot_w + gap);
        let active = i == inv.active_slot;
        let being_dragged = matches!(inv.dragging, Some((DragSource::Hotbar(s), _, _)) if s == i);
        let bg = if active { HUD_BTN_HOVER } else { HUD_HEADER };
        let border = if being_dragged {
            HUD_CYAN
        } else if active {
            HUD_GOLD
        } else {
            HUD_BORDER
        };
        canvas.fill_rect(sx, y0, slot_w, 40, bg);
        canvas.draw_rect_border(
            sx,
            y0,
            slot_w,
            40,
            if active || being_dragged { 2 } else { 1 },
            border,
        );

        let num = format!("{}", i + 1);
        canvas.draw_text_at(sx + 3, y0 + 2, &num, if active { HUD_GOLD } else { HUD_MUTED }, 1);

        if let Some(item) = inv.hotbar[i] {
            let count = inv.count_of(item);
            if !inv.survival_mode || count > 0 {
                draw_item_icon(canvas, sx + slot_w - 17, y0 + 2, item);
                canvas.draw_text_at(sx + 3, y0 + 18, item.short_label(), HUD_WHITE, 1);
                let qty = if inv.survival_mode {
                    format!("X{}", count)
                } else {
                    "INF".to_string()
                };
                canvas.draw_text_at(
                    sx + 3,
                    y0 + 29,
                    &qty,
                    if inv.survival_mode { HUD_CYAN } else { HUD_GOLD },
                    1,
                );
            }
        }
    }
}

const CREATIVE_COLS: usize = 6;
const CREATIVE_CARD_W: usize = 75;
const CREATIVE_CARD_H: usize = 38;
const CREATIVE_GAP_X: usize = 5;
const CREATIVE_GAP_Y: usize = 3;
const CREATIVE_START_X: usize = 18;
const CREATIVE_START_Y: usize = 78;

const BAG_BOX_X: usize = 12;
const BAG_BOX_Y: usize = 60;
const BAG_BOX_W: usize = 488;
const BAG_BOX_H: usize = 150;

const BAG_COLS: usize = 6;
const BAG_SLOTS: usize = 30;
const BAG_CARD_W: usize = 75;
const BAG_CARD_H: usize = 23;
const BAG_GAP_X: usize = 5;
const BAG_GAP_Y: usize = 3;
const BAG_START_X: usize = 18;
const BAG_START_Y: usize = 78;

const TRAY_BOX_X: usize = 12;
const TRAY_BOX_Y: usize = 212;
const TRAY_BOX_W: usize = 214;
const TRAY_BOX_H: usize = 182;

const TRAY_COLS: usize = 2;
const TRAY_CARD_W: usize = 98;
const TRAY_CARD_H: usize = 54;
const TRAY_GAP_X: usize = 6;
const TRAY_GAP_Y: usize = 8;
const TRAY_START_X: usize = 18;
const TRAY_START_Y: usize = 232;

const RECIPE_BOX_X: usize = 230;
const RECIPE_BOX_Y: usize = 212;
const RECIPE_BOX_W: usize = 270;
const RECIPE_BOX_H: usize = 182;

const TRAY_RECIPE_X: usize = 236;
const TRAY_RECIPE_Y: usize = 232;
const TRAY_RECIPE_W: usize = 258;
const TRAY_RECIPE_H: usize = 24;
const TRAY_RECIPE_GAP_Y: usize = 2;
pub const MAX_TRAY_RECIPE_ROWS: usize = 6;

fn draw_section_box(
    canvas: &mut DebugHudCanvas,
    x: usize,
    y: usize,
    w: usize,
    h: usize,
    title: &str,
    title_col: u8,
    border_col: u8,
) {
    canvas.fill_rect(x, y, w, h, HUD_BG);
    canvas.fill_rect(x + 1, y + 1, w.saturating_sub(2), 14, HUD_HEADER);
    // İnce iç gölge çerçevesi (derinlik hissi)
    canvas.fill_rect(x + 1, y + h.saturating_sub(2), w.saturating_sub(2), 1, HUD_SHADOW);
    canvas.fill_rect(x + w.saturating_sub(2), y + 16, 1, h.saturating_sub(17), HUD_SHADOW);
    canvas.draw_rect_border(x, y, w, h, 1, border_col);
    canvas.fill_rect(x + 1, y + 15, w.saturating_sub(2), 1, border_col);
    // Sol başlık vurgu çubuğu (pill)
    canvas.fill_rect(x + 3, y + 3, 3, 10, title_col);
    canvas.draw_text_at(x + 9, y + 4, title, title_col, 1);
}

fn draw_drag_ghost(canvas: &mut DebugHudCanvas, inv: &InventoryState) {
    let Some((_, item, qty)) = inv.dragging else {
        return;
    };
    let Some((cx, cy)) = inv.drag_cursor_hud else {
        return;
    };
    let w = 68usize;
    let h = 24usize;
    let fx = cx.saturating_sub(w / 2).min(HUD_WIDTH.saturating_sub(w + 2));
    let fy = cy.saturating_sub(h / 2).min(HUD_HEIGHT.saturating_sub(h + 2));
    canvas.fill_rect(fx + 2, fy + 2, w, h, HUD_SHADOW);
    canvas.fill_rect(fx, fy, w, h, HUD_BTN_HOVER);
    canvas.draw_rect_border(fx, fy, w, h, 1, HUD_GOLD);
    draw_item_icon(canvas, fx + 3, fy + 5, item);
    canvas.draw_text_at(fx + 20, fy + 4, item.short_label(), HUD_WHITE, 1);
    let badge = if inv.survival_mode {
        format!("X{}", qty)
    } else {
        "INF".to_string()
    };
    canvas.draw_text_at(
        fx + 20,
        fy + 14,
        &badge,
        if inv.survival_mode { HUD_CYAN } else { HUD_GOLD },
        1,
    );
}

/// `E` tuşu ile açılan Envanter ve Birleştirme Tezgahı (Crafting) menüsünü çizer.
pub fn draw_inventory_overlay(canvas: &mut DebugHudCanvas, inv: &InventoryState) {
    canvas.clear();
    let header = if inv.survival_mode {
        "ENVANTER & BIRLESTIRME TEZGAHI (E)"
    } else {
        "ENVANTER (E) - YARATICI MOD (SINIRSIZ)"
    };
    let subtitle = if inv.survival_mode {
        "SURUKLE-BIRAK | SOL: TEZGAH/URET | SAG: HOTBAR | H: MOD"
    } else {
        "SURUKLE VEYA TIKLA: HOTBARA ATA | H: MOD | E: KAPAT"
    };
    canvas.draw_panel_frame(header, Some(subtitle));

    if !inv.survival_mode {
        draw_section_box(
            canvas,
            12,
            60,
            488,
            228,
            "YARATICI KATALOG (SURUKLE -> HOTBAR)",
            HUD_GOLD,
            HUD_BORDER,
        );
        // Yaratıcı Mod: Tüm 26 eşya 6x5 ızgarada (SINIRSIZ)
        for (idx, &item) in ALL_ITEMS.iter().enumerate() {
            let col = idx % CREATIVE_COLS;
            let row = idx / CREATIVE_COLS;
            let x = CREATIVE_START_X + col * (CREATIVE_CARD_W + CREATIVE_GAP_X);
            let y = CREATIVE_START_Y + row * (CREATIVE_CARD_H + CREATIVE_GAP_Y);
            let hovered = inv.hovered_item == Some(idx);
            let selected = inv.active_item() == Some(item);
            let bg = if hovered { HUD_BTN_HOVER } else { HUD_HEADER };
            let border = if selected {
                HUD_GOLD
            } else if hovered {
                HUD_CYAN
            } else {
                HUD_BORDER
            };
            canvas.fill_rect(x, y, CREATIVE_CARD_W, CREATIVE_CARD_H, bg);
            canvas.draw_rect_border(
                x,
                y,
                CREATIVE_CARD_W,
                CREATIVE_CARD_H,
                if selected || hovered { 2 } else { 1 },
                border,
            );
            draw_item_icon(canvas, x + 3, y + 4, item);
            canvas.draw_text_at(x + 20, y + 6, item.short_label(), HUD_WHITE, 1);
            canvas.draw_text_at(x + 5, y + 25, "SINIRSIZ", HUD_GOLD, 1);
        }

        canvas.fill_rect(12, 296, 488, 42, HUD_BG);
        canvas.draw_rect_border(12, 296, 488, 42, 1, HUD_BORDER);
        canvas.draw_text_at(
            22,
            305,
            "YARATICI MOD: ESYAYI HOTBAR SLOTUNA SURUKLE VEYA TIKLA",
            HUD_CYAN,
            1,
        );
        canvas.draw_text_at(
            22,
            321,
            "HAYATTA KALMA VE BIRLESTIRME TEZGAHI ICIN 'H' TUSUNA BAS",
            HUD_MUTED,
            1,
        );
        draw_hotbar_strip(canvas, inv);
        draw_drag_ghost(canvas, inv);
        return;
    }

    let dragging_to_tray = matches!(
        inv.dragging,
        Some((DragSource::Bag(_) | DragSource::Hotbar(_), _, _))
    );
    let dragging_to_bag = matches!(inv.dragging, Some((DragSource::Tray(_), _, _)));

    // 1. Üst Bölüm: CANTA (18 slot, 6x3) - yalnızca sahip olunan (count > 0) eşyalar
    let owned = inv.owned_bag_items();
    draw_section_box(
        canvas,
        BAG_BOX_X,
        BAG_BOX_Y,
        BAG_BOX_W,
        BAG_BOX_H,
        "CANTA (SURUKLE -> TEZGAH/HOTBAR | TIKLA: TEZGAH)",
        HUD_GOLD,
        if dragging_to_bag { HUD_GOLD } else { HUD_BORDER },
    );

    for slot in 0..BAG_SLOTS {
        let col = slot % BAG_COLS;
        let row = slot / BAG_COLS;
        let x = BAG_START_X + col * (BAG_CARD_W + BAG_GAP_X);
        let y = BAG_START_Y + row * (BAG_CARD_H + BAG_GAP_Y);
        let hovered = inv.hovered_item == Some(slot);
        let being_dragged = matches!(inv.dragging, Some((DragSource::Bag(s), _, _)) if s == slot);

        if let Some(&(item, count)) = owned.get(slot) {
            let selected = inv.active_item() == Some(item);
            let bg = if hovered { HUD_BTN_HOVER } else { HUD_HEADER };
            let border = if being_dragged {
                HUD_CYAN
            } else if selected {
                HUD_GOLD
            } else if hovered {
                HUD_CYAN
            } else {
                HUD_BORDER
            };
            canvas.fill_rect(x, y, BAG_CARD_W, BAG_CARD_H, bg);
            canvas.draw_rect_border(
                x,
                y,
                BAG_CARD_W,
                BAG_CARD_H,
                if selected || hovered || being_dragged { 2 } else { 1 },
                border,
            );
            draw_item_icon(canvas, x + 3, y + 4, item);
            canvas.draw_text_at(x + 20, y + 3, item.short_label(), HUD_WHITE, 1);
            let qty = format!("X{}", count);
            canvas.draw_text_at(x + 20, y + 13, &qty, HUD_CYAN, 1);
        } else {
            canvas.fill_rect(x, y, BAG_CARD_W, BAG_CARD_H, HUD_BG);
            canvas.draw_rect_border(x, y, BAG_CARD_W, BAG_CARD_H, 1, HUD_BORDER);
        }
    }

    // 2. Orta Bölüm Sol: BIRLESTIRME TEZGAHI (4 tezgah slotu)
    draw_section_box(
        canvas,
        TRAY_BOX_X,
        TRAY_BOX_Y,
        TRAY_BOX_W,
        TRAY_BOX_H,
        "BIRLESTIRME TEZGAHI",
        HUD_GOLD,
        if dragging_to_tray { HUD_GOLD } else { HUD_BORDER },
    );

    for slot in 0..inv.craft_tray.len() {
        let col = slot % TRAY_COLS;
        let row = slot / TRAY_COLS;
        let x = TRAY_START_X + col * (TRAY_CARD_W + TRAY_GAP_X);
        let y = TRAY_START_Y + row * (TRAY_CARD_H + TRAY_GAP_Y);
        let hovered = inv.hovered_tray == Some(slot);
        let being_dragged = matches!(inv.dragging, Some((DragSource::Tray(s), _, _)) if s == slot);

        if let Some((item, qty)) = inv.craft_tray[slot] {
            let bg = if hovered { HUD_BTN_HOVER } else { HUD_HEADER };
            let border = if hovered || being_dragged {
                HUD_GOLD
            } else {
                HUD_CYAN
            };
            canvas.fill_rect(x, y, TRAY_CARD_W, TRAY_CARD_H, bg);
            canvas.draw_rect_border(x, y, TRAY_CARD_W, TRAY_CARD_H, 2, border);
            draw_item_icon(canvas, x + 5, y + 8, item);
            canvas.draw_text_at(x + 22, y + 10, item.short_label(), HUD_WHITE, 1);
            let qty_txt = format!("X{}", qty);
            canvas.draw_text_at(x + 22, y + 32, &qty_txt, HUD_GOLD, 1);
        } else {
            canvas.fill_rect(x, y, TRAY_CARD_W, TRAY_CARD_H, HUD_BG);
            canvas.draw_rect_border(
                x,
                y,
                TRAY_CARD_W,
                TRAY_CARD_H,
                1,
                if dragging_to_tray && hovered {
                    HUD_GOLD
                } else {
                    HUD_BORDER
                },
            );
            let slot_lbl = format!("SLOT {}", slot + 1);
            canvas.draw_text_at(x + 26, y + 23, &slot_lbl, HUD_MUTED, 1);
        }
    }
    canvas.draw_text_at(18, 376, "SURUKLE/TIKLA: CANTAYA IADE", HUD_MUTED, 1);

    // 3. Orta Bölüm Sağ: URETILEBILENLER
    draw_section_box(
        canvas,
        RECIPE_BOX_X,
        RECIPE_BOX_Y,
        RECIPE_BOX_W,
        RECIPE_BOX_H,
        "URETILEBILENLER",
        HUD_CYAN,
        HUD_BORDER,
    );

    let matching = inv.matching_tray_recipes();
    let tray_empty = inv.craft_tray.iter().all(|s| s.is_none());
    if matching.is_empty() {
        if tray_empty {
            canvas.draw_text_at(
                TRAY_RECIPE_X + 8,
                TRAY_RECIPE_Y + 48,
                "CANTADAN ESYA SURUKLE -> TEZGAH",
                HUD_MUTED,
                1,
            );
        } else {
            canvas.draw_text_at(
                TRAY_RECIPE_X + 8,
                TRAY_RECIPE_Y + 40,
                "UYGUN TARIF BULUNAMADI",
                HUD_MUTED,
                1,
            );
            canvas.draw_text_at(
                TRAY_RECIPE_X + 8,
                TRAY_RECIPE_Y + 58,
                "FARKLI MALZEME EKLE VEYA IADE ET",
                HUD_MUTED,
                1,
            );
        }
    } else {
        for (row_idx, &recipe_idx) in matching.iter().take(MAX_TRAY_RECIPE_ROWS).enumerate() {
            let recipe = CRAFTING_RECIPES[recipe_idx];
            let x = TRAY_RECIPE_X;
            let y = TRAY_RECIPE_Y + row_idx * (TRAY_RECIPE_H + TRAY_RECIPE_GAP_Y);
            let hovered = inv.hovered_recipe == Some(row_idx);
            let bg = if hovered { HUD_BTN_HOVER } else { HUD_HEADER };
            let border = if hovered { HUD_GOLD } else { HUD_CYAN };
            canvas.fill_rect(x, y, TRAY_RECIPE_W, TRAY_RECIPE_H, bg);
            canvas.draw_rect_border(
                x,
                y,
                TRAY_RECIPE_W,
                TRAY_RECIPE_H,
                if hovered { 2 } else { 1 },
                border,
            );
            draw_item_icon(canvas, x + 4, y + 6, recipe.output);
            let title = format!("{} X{}", recipe.output.label(), recipe.output_qty);
            canvas.draw_text_at(x + 21, y + 4, &title, HUD_WHITE, 1);
            canvas.draw_text_at(x + 21, y + 15, recipe.summary, HUD_GOLD, 1);
        }
    }

    draw_hotbar_strip(canvas, inv);
    draw_drag_ghost(canvas, inv);
}

/// `E` menüsünde tıklanan veya üzerine bırakılan öğe, bölge, tezgah slotu, dinamik üretim satırı veya alt hotbar slotunu döndürür.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InventoryHit {
    BagSlot(usize),
    BagArea,
    TraySlot(usize),
    TrayArea,
    TrayCraft(usize),
    CatalogItem(ItemKind),
    HotbarSlot(usize),
}

pub fn inventory_hit_test(
    px: f32,
    py: f32,
    ext_w: u32,
    ext_h: u32,
    survival_mode: bool,
) -> Option<InventoryHit> {
    let ox = (ext_w as i32 - HUD_WIDTH as i32) / 2;
    let oy = (ext_h as i32 - HUD_HEIGHT as i32) / 2;
    let lx = px as i32 - ox;
    let ly = py as i32 - oy;

    if !survival_mode {
        // Yaratıcı mod 6x3 katalog kartları
        for (idx, &item) in ALL_ITEMS.iter().enumerate() {
            let col = (idx % CREATIVE_COLS) as i32;
            let row = (idx / CREATIVE_COLS) as i32;
            let x = CREATIVE_START_X as i32 + col * (CREATIVE_CARD_W + CREATIVE_GAP_X) as i32;
            let y = CREATIVE_START_Y as i32 + row * (CREATIVE_CARD_H + CREATIVE_GAP_Y) as i32;
            if lx >= x
                && lx < x + CREATIVE_CARD_W as i32
                && ly >= y
                && ly < y + CREATIVE_CARD_H as i32
            {
                return Some(InventoryHit::CatalogItem(item));
            }
        }
    } else {
        // 1. Hayatta kalma çantası (6x3, 18 slot)
        for slot in 0..BAG_SLOTS {
            let col = (slot % BAG_COLS) as i32;
            let row = (slot / BAG_COLS) as i32;
            let x = BAG_START_X as i32 + col * (BAG_CARD_W + BAG_GAP_X) as i32;
            let y = BAG_START_Y as i32 + row * (BAG_CARD_H + BAG_GAP_Y) as i32;
            if lx >= x && lx < x + BAG_CARD_W as i32 && ly >= y && ly < y + BAG_CARD_H as i32 {
                return Some(InventoryHit::BagSlot(slot));
            }
        }

        // 2. Birleştirme Tezgahı (2x2, 4 slot)
        for slot in 0..4usize {
            let col = (slot % TRAY_COLS) as i32;
            let row = (slot / TRAY_COLS) as i32;
            let x = TRAY_START_X as i32 + col * (TRAY_CARD_W + TRAY_GAP_X) as i32;
            let y = TRAY_START_Y as i32 + row * (TRAY_CARD_H + TRAY_GAP_Y) as i32;
            if lx >= x && lx < x + TRAY_CARD_W as i32 && ly >= y && ly < y + TRAY_CARD_H as i32 {
                return Some(InventoryHit::TraySlot(slot));
            }
        }

        // 3. Dinamik üretilebilenler listesi (sağ kolon, en fazla MAX_TRAY_RECIPE_ROWS satır)
        for row_idx in 0..MAX_TRAY_RECIPE_ROWS {
            let x = TRAY_RECIPE_X as i32;
            let y =
                TRAY_RECIPE_Y as i32 + row_idx as i32 * (TRAY_RECIPE_H + TRAY_RECIPE_GAP_Y) as i32;
            if lx >= x
                && lx < x + TRAY_RECIPE_W as i32
                && ly >= y
                && ly < y + TRAY_RECIPE_H as i32
            {
                return Some(InventoryHit::TrayCraft(row_idx));
            }
        }

        // 4. Yumuşak sürükle-bırak bölge yakalaması (Çanta kutusu / Tezgah kutusu içi)
        if lx >= BAG_BOX_X as i32
            && lx < (BAG_BOX_X + BAG_BOX_W) as i32
            && ly >= BAG_BOX_Y as i32
            && ly < (BAG_BOX_Y + BAG_BOX_H) as i32
        {
            return Some(InventoryHit::BagArea);
        }
        if lx >= TRAY_BOX_X as i32
            && lx < (TRAY_BOX_X + TRAY_BOX_W) as i32
            && ly >= TRAY_BOX_Y as i32
            && ly < (TRAY_BOX_Y + TRAY_BOX_H) as i32
        {
            return Some(InventoryHit::TrayArea);
        }
    }

    // Alt 9-slotlu hotbar
    let slot_w = 50i32;
    let gap = 4i32;
    let total_w = 9 * slot_w + 8 * gap;
    let x0 = (HUD_WIDTH as i32 - total_w) / 2;
    let y0 = HUD_HEIGHT as i32 - 50;
    for i in 0..9i32 {
        let sx = x0 + i * (slot_w + gap);
        if lx >= sx && lx < sx + slot_w && ly >= y0 && ly < y0 + 42 {
            return Some(InventoryHit::HotbarSlot(i as usize));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_placed_object_raycast_place_and_single_break() {
        let mut inv = InventoryState::new();
        inv.place(ItemKind::WarmLightBlock, DVec3::new(0.0, 64.0, -5.0), 0.0, 1.0);
        let hit = inv.raycast_objects(DVec3::new(0.0, 64.5, 0.0), Vec3::NEG_Z, 12.0);
        let (idx, dist, norm) = hit.expect("Yerlestirilen 1m isik bloguna isin carpmali");
        assert_eq!(idx, 0);
        assert!((dist - 4.5).abs() < 1e-3);
        assert_eq!(norm, Vec3::Z);

        // Işık listesinde 1 dinamik nokta ışık oluşmalı
        let (meta, _, _, _, _) = inv.build_point_lights(DVec3::new(0.0, 65.0, 0.0), 1.0, |_| false);
        assert_eq!(meta[0] as usize, 1);

        // Tek kırma ile tüm atomik nesne ve ışığı silinmeli
        assert!(inv.remove(idx).is_some());
        assert!(inv.objects.is_empty());
        let (meta_after, _, _, _, _) =
            inv.build_point_lights(DVec3::new(0.0, 65.0, 0.0), 1.0, |_| false);
        assert_eq!(meta_after[0] as usize, 0);
    }

    #[test]
    fn test_1m_build_grid_locks_axis_blocks_overlap_and_collides() {
        let mut inv = InventoryState::new();
        // Rastgele açı verilse bile 1 m küp her zaman yaw = 0.0 (eksen hizalı) olmalı
        inv.place(ItemKind::StoneBlock, DVec3::new(0.5, 64.0, 0.5), 1.234, 1.0);
        assert_eq!(inv.objects[0].yaw, 0.0);
        // Aynı hücre çakışma vermeli, tam bitişik komşu (1.5, 64.0, 0.5) çakışmamalı
        let he = ItemKind::StoneBlock.half_extents();
        assert!(inv.overlaps_any(DVec3::new(0.5, 64.0, 0.5), he));
        assert!(!inv.overlaps_any(DVec3::new(1.5, 64.0, 0.5), he));
        // Oyuncu çarpışma sorgusu blok içini katı saymalı
        assert!(inv.is_solid_at(Vec3::new(0.5, 64.5, 0.5)));
        assert!(!inv.is_solid_at(Vec3::new(1.5, 64.5, 0.5)));
    }

    #[test]
    fn test_drag_build_volume_and_bulk_break() {
        let mut inv = InventoryState::new();
        let (center, he, cells) = InventoryState::compute_drag_cells(
            DVec3::new(0.5, 64.0, 0.5),
            DVec3::new(3.5, 65.0, 0.5),
            1.0,
            12,
        );
        assert_eq!(cells.len(), 8); // 4 × 2 × 1 duvar
        assert_eq!(he, Vec3::new(2.0, 1.0, 0.5));
        assert!((center - DVec3::new(2.0, 65.0, 0.5)).length() < 1e-4);
        for c in cells {
            inv.place(ItemKind::StoneBlock, c, 0.0, 1.0);
        }
        assert_eq!(inv.objects.len(), 8);
        let removed = inv.remove_in_box(center, he);
        assert_eq!(removed, 8);
        assert!(inv.objects.is_empty());

        // 12.5 cm mikro-voksel sürükleme testi: 0.125 m adımla 4×2×1 = 8 mikro blok
        let (_, he_micro, cells_micro) = InventoryState::compute_drag_cells(
            DVec3::new(0.0625, 64.0, 0.0625),
            DVec3::new(0.4375, 64.125, 0.0625),
            0.125,
            16,
        );
        assert_eq!(cells_micro.len(), 8);
        assert!((he_micro - Vec3::new(0.25, 0.125, 0.0625)).length() < 1e-4);
    }

    #[test]
    fn test_enclosed_point_light_blocks_light_leak_on_all_6_sides() {
        let mut inv = InventoryState::new();
        // Merkeze ışık bloğu koy ve 6 yüzünü taş bloklarla tamamen kapat
        inv.place(ItemKind::CoolLightBlock, DVec3::new(0.5, 65.0, 0.5), 0.0, 1.0);
        for offset in [
            DVec3::new(1.0, 0.0, 0.0),
            DVec3::new(-1.0, 0.0, 0.0),
            DVec3::new(0.0, 1.0, 0.0),
            DVec3::new(0.0, -1.0, 0.0),
            DVec3::new(0.0, 0.0, 1.0),
            DVec3::new(0.0, 0.0, -1.0),
        ] {
            inv.place(
                ItemKind::StoneBlock,
                DVec3::new(0.5, 65.0, 0.5) + offset,
                0.0,
                1.0,
            );
        }
        let (_, _, _, occ_a, occ_b) =
            inv.build_point_lights(DVec3::new(0.5, 65.5, 5.0), 0.0, |_| false);
        // 6 yönün tamamında duvar mesafesi < 0.8 m olmalı (dışarı ışık sızması engellenir!)
        for d in [occ_a[0][0], occ_a[0][1], occ_a[0][2], occ_a[0][3], occ_b[0][0], occ_b[0][1]] {
            assert!(d < 0.85, "Kapali kutuda isik mesafesi < 0.85m olmali, gelen: {d}");
        }
    }

    #[test]
    fn test_directional_drag_projection_vertical_wall_and_air_bridge() {
        let start = DVec3::new(0.5, 64.0, -5.5);
        let eye = DVec3::new(0.5, 65.7, 0.5);
        // Yukarı doğru bakarken VerticalWall modu +Y duvarını boş gökyüzüne uzatmalı
        let fwd_up = Vec3::new(0.0, 0.55, -0.835).normalize();
        let end_wall = InventoryState::project_drag_end(
            start,
            eye,
            fwd_up,
            BuildAxisMode::VerticalWall,
            None,
            1.0,
            0,
        );
        assert!(end_wall.y > start.y + 2.0, "Dikey duvar yukari uzamali: {end_wall:?}");
        assert!((end_wall.z - start.z).abs() < 1e-4, "Z duzlemi sabit kalmali");

        // HorizontalXZ modu + fare tekerleği (extra_y=+2) ile havada köprü/duvar
        let fwd_bridge = Vec3::new(0.5, -0.25, -0.82).normalize();
        let end_bridge = InventoryState::project_drag_end(
            start,
            eye,
            fwd_bridge,
            BuildAxisMode::HorizontalXZ,
            None,
            1.0,
            2,
        );
        assert!((end_bridge.y - (start.y + 2.0)).abs() < 1e-4);
        assert!(end_bridge.x > start.x + 1.0);
    }

    #[test]
    fn test_survival_crafting_consumption_and_refund() {
        let mut inv = InventoryState::new();
        assert!(inv.survival_mode);
        // Hayatta kalma modunda envanter ve hotbar boş başlar
        assert!(inv.hotbar.iter().all(|s| s.is_none()));
        assert_eq!(inv.count_of(ItemKind::WoodBlock), 0);
        assert_eq!(inv.active_item(), None);

        // Kaynak toplanınca ilk boş hotbar slotlarına otomatik yerleşir
        inv.add_item(ItemKind::Stick, 4);
        inv.add_item(ItemKind::StoneBlock, 4);
        assert_eq!(inv.hotbar[0], Some(ItemKind::Stick));
        assert_eq!(inv.hotbar[1], Some(ItemKind::StoneBlock));

        // Tarif 6: 1 CUBUK + 1 TAS -> 2 MESALE
        assert!(inv.can_craft(6));
        assert!(inv.craft(6));
        assert_eq!(inv.count_of(ItemKind::Stick), 3);
        assert_eq!(inv.count_of(ItemKind::StoneBlock), 3);
        assert_eq!(inv.count_of(ItemKind::Torch), 2);
        assert_eq!(inv.hotbar[2], Some(ItemKind::Torch));

        // Yerleştir + kır -> iade edildiğini doğrula
        assert!(inv.consume_item(ItemKind::StoneBlock, 1));
        inv.place(ItemKind::StoneBlock, DVec3::new(0.5, 70.0, 0.5), 0.0, 1.0);
        let after_place = inv.count_of(ItemKind::StoneBlock);
        let removed = inv.remove_in_box(DVec3::new(0.5, 70.5, 0.5), Vec3::splat(0.6));
        assert_eq!(removed, 1);
        assert_eq!(inv.count_of(ItemKind::StoneBlock), after_place + 1);

        // Vitaller testi: koşma enerji/açlık harcar, su altı nefes azaltır, düşme hasar verir
        let mut vitals = SurvivalVitals::full();
        assert!(!vitals.update(1.0, true, true, true, false));
        assert!(vitals.energy < 100.0);
        assert!(vitals.hunger < 100.0);
        assert!(vitals.oxygen < 100.0);
        assert!(vitals.apply_fall_damage(16.0) > 20.0);
        assert!(vitals.health < 80.0);

        // Yaratıcı modda malzeme 0 olsa bile tüketim başarılı olmalı
        assert!(!inv.consume_item(ItemKind::Lantern, 1));
        inv.toggle_survival_mode();
        assert!(!inv.survival_mode);
        assert!(inv.consume_item(ItemKind::Lantern, 1));
    }

    #[test]
    fn test_combine_tray_progression_and_refund() {
        // 1. ItemKind indeksleri (0..17), yerleştirilebilirlik ve alet güçleri
        assert_eq!(ALL_ITEMS.len(), 26);
        for (i, &item) in ALL_ITEMS.iter().enumerate() {
            assert_eq!(item.index(), i);
            assert_eq!(ItemKind::from_index(i), Some(item));
        }
        assert!(ItemKind::Log.is_placeable());
        assert!(!ItemKind::Stick.is_placeable());
        assert!(!ItemKind::WoodAxe.is_placeable());
        assert!(!ItemKind::WoodPickaxe.is_placeable());
        assert!(!ItemKind::StoneAxe.is_placeable());
        assert!(!ItemKind::StonePickaxe.is_placeable());
        assert_eq!(ItemKind::Log.tree_chop_power(), 1);
        assert_eq!(ItemKind::WoodAxe.tree_chop_power(), 2);
        assert_eq!(ItemKind::StoneAxe.tree_chop_power(), 4);
        assert!(!ItemKind::WoodAxe.can_mine_stone());
        assert!(ItemKind::WoodPickaxe.can_mine_stone());
        assert!(ItemKind::StonePickaxe.can_mine_stone());

        // 2. Boş hayatta kalma başlangıcı
        let mut inv = InventoryState::new();
        assert!(inv.survival_mode);
        assert!(inv.counts.iter().all(|&c| c == 0));
        assert!(inv.hotbar.iter().all(|s| s.is_none()));
        assert!(inv.craft_tray.iter().all(|s| s.is_none()));
        assert!(inv.matching_tray_recipes().is_empty());

        // 3. Kütük ekle -> Tezgaha koy -> Ahşap x4 tarifi (0) eşleşir -> Üret
        inv.add_item(ItemKind::Log, 3);
        assert_eq!(inv.hotbar[0], Some(ItemKind::Log));
        assert!(inv.move_to_tray(ItemKind::Log));
        assert_eq!(inv.count_of(ItemKind::Log), 0);
        assert_eq!(inv.hotbar[0], None);
        assert_eq!(inv.tray_count_of(ItemKind::Log), 3);
        assert_eq!(inv.matching_tray_recipes(), vec![0]);

        assert!(inv.craft_from_tray(0));
        assert_eq!(inv.count_of(ItemKind::WoodBlock), 4);
        assert_eq!(inv.tray_count_of(ItemKind::Log), 2);
        assert!(inv.craft_from_tray(0));
        assert_eq!(inv.count_of(ItemKind::WoodBlock), 8);
        assert_eq!(inv.tray_count_of(ItemKind::Log), 1);

        // 4. Kalan kütüğü iade et -> çantaya geri dönmeli
        inv.return_all_tray_items();
        assert_eq!(inv.tray_count_of(ItemKind::Log), 0);
        assert_eq!(inv.count_of(ItemKind::Log), 1);

        // 5. Ahşap -> Çubuk (1) ve Çalışma Masası (12) el üretiminde eşleşir;
        //    WoodAxe (2) ve WoodPickaxe (3) için Çalışma Masası (`using_workbench = true`) gerekir!
        assert!(inv.move_to_tray(ItemKind::WoodBlock));
        assert_eq!(inv.matching_tray_recipes(), vec![1, 12]);
        assert!(inv.craft_from_tray(1));
        assert_eq!(inv.count_of(ItemKind::Stick), 4);
        assert_eq!(inv.tray_count_of(ItemKind::WoodBlock), 6);

        assert!(inv.move_to_tray(ItemKind::Stick));
        assert!(!inv.matching_tray_recipes().contains(&2), "Masa acik degilken WoodAxe kilitli olmali");
        inv.using_workbench = true;
        let matches = inv.matching_tray_recipes();
        assert!(matches.contains(&2), "WoodAxe tarifi eslesmeli: {matches:?}");
        assert!(matches.contains(&3), "WoodPickaxe tarifi eslesmeli: {matches:?}");

        assert!(inv.craft_from_tray(2));
        assert_eq!(inv.count_of(ItemKind::WoodAxe), 1);
        assert_eq!(inv.tray_count_of(ItemKind::WoodBlock), 3);
        assert_eq!(inv.tray_count_of(ItemKind::Stick), 2);

        // Artanları iade et (menü kapanınca kayıp yok)
        inv.return_all_tray_items();
        assert!(inv.craft_tray.iter().all(|s| s.is_none()));
        assert_eq!(inv.count_of(ItemKind::WoodBlock), 3);
        assert_eq!(inv.count_of(ItemKind::Stick), 2);

        // 6. Hit test doğrulaması (Survival vs Creative)
        assert_eq!(
            inventory_hit_test(25.0, 90.0, HUD_WIDTH as u32, HUD_HEIGHT as u32, true),
            Some(InventoryHit::BagSlot(0))
        );
        assert_eq!(
            inventory_hit_test(25.0, 240.0, HUD_WIDTH as u32, HUD_HEIGHT as u32, true),
            Some(InventoryHit::TraySlot(0))
        );
        assert_eq!(
            inventory_hit_test(250.0, 240.0, HUD_WIDTH as u32, HUD_HEIGHT as u32, true),
            Some(InventoryHit::TrayCraft(0))
        );
        assert_eq!(
            inventory_hit_test(25.0, 90.0, HUD_WIDTH as u32, HUD_HEIGHT as u32, false),
            Some(InventoryHit::CatalogItem(ItemKind::WarmLightBlock))
        );
    }

    #[test]
    fn test_ui_drag_and_drop_bag_tray_hotbar() {
        let mut inv = InventoryState::new();
        inv.add_item(ItemKind::Log, 4);
        inv.add_item(ItemKind::StoneBlock, 6);
        assert_eq!(inv.hotbar[0], Some(ItemKind::Log));
        assert_eq!(inv.hotbar[1], Some(ItemKind::StoneBlock));

        // 1. Hotbar(0) <-> Hotbar(3) sürükle-bırak takas
        inv.begin_ui_drag(InventoryHit::HotbarSlot(0));
        assert_eq!(inv.dragging, Some((DragSource::Hotbar(0), ItemKind::Log, 4)));
        inv.update_ui_drag_cursor(180.0, 440.0, HUD_WIDTH as u32, HUD_HEIGHT as u32);
        assert_eq!(inv.drag_cursor_hud, Some((180, 440)));
        inv.finish_ui_drag(Some(InventoryHit::HotbarSlot(3)));
        assert_eq!(inv.dragging, None);
        assert_eq!(inv.hotbar[0], None);
        assert_eq!(inv.hotbar[3], Some(ItemKind::Log));
        assert_eq!(inv.active_slot, 3);

        // 2. Çanta -> Tezgah alanı sürükle-bırak (Log çantada 1. veya 2. sıradadır)
        let log_bag_slot = inv
            .owned_bag_items()
            .iter()
            .position(|&(k, _)| k == ItemKind::Log)
            .expect("Log cantada bulunmali");
        inv.begin_ui_drag(InventoryHit::BagSlot(log_bag_slot));
        assert_eq!(
            inv.dragging,
            Some((DragSource::Bag(log_bag_slot), ItemKind::Log, 4))
        );
        inv.finish_ui_drag(Some(InventoryHit::TrayArea));
        assert_eq!(inv.count_of(ItemKind::Log), 0);
        assert_eq!(inv.tray_count_of(ItemKind::Log), 4);
        assert_eq!(inv.hotbar[3], None);

        // 3. Tezgah(0) -> Çanta alanı sürükle-bırak iade
        inv.begin_ui_drag(InventoryHit::TraySlot(0));
        assert_eq!(inv.dragging, Some((DragSource::Tray(0), ItemKind::Log, 4)));
        inv.finish_ui_drag(Some(InventoryHit::BagArea));
        assert_eq!(inv.tray_count_of(ItemKind::Log), 0);
        assert_eq!(inv.count_of(ItemKind::Log), 4);

        // 4. Çanta -> Hotbar(5) sürükle-bırak atama
        let stone_bag_slot = inv
            .owned_bag_items()
            .iter()
            .position(|&(k, _)| k == ItemKind::StoneBlock)
            .expect("StoneBlock cantada bulunmali");
        inv.begin_ui_drag(InventoryHit::BagSlot(stone_bag_slot));
        inv.finish_ui_drag(Some(InventoryHit::HotbarSlot(5)));
        assert_eq!(inv.hotbar[5], Some(ItemKind::StoneBlock));
        assert_eq!(inv.active_slot, 5);

        // 5. return_all_tray_items aktif sürüklemeyi temizlemeli
        inv.begin_ui_drag(InventoryHit::HotbarSlot(5));
        assert!(inv.dragging.is_some());
        inv.return_all_tray_items();
        assert_eq!(inv.dragging, None);
        assert_eq!(inv.drag_cursor_hud, None);

        // 6. BagArea / TrayArea hit_test doğrulaması + 18/18 14x14 ikon çizimi
        assert_eq!(
            inventory_hit_test(20.0, 66.0, HUD_WIDTH as u32, HUD_HEIGHT as u32, true),
            Some(InventoryHit::BagArea)
        );
        assert_eq!(
            inventory_hit_test(20.0, 214.0, HUD_WIDTH as u32, HUD_HEIGHT as u32, true),
            Some(InventoryHit::TrayArea)
        );
        let mut canvas = DebugHudCanvas::new();
        for &item in &ALL_ITEMS {
            canvas.clear();
            draw_item_icon(&mut canvas, 16, 16, item);
            let non_zero = canvas.as_bytes().iter().filter(|&&p| p != 0).count();
            assert!(
                non_zero >= 20,
                "14x14 ikon bos olmamali ({item:?}): {non_zero} piksel"
            );
        }
        draw_inventory_overlay(&mut canvas, &inv);
        assert!(canvas.as_bytes().iter().any(|&p| p >= HUD_ICON_WOOD));
    }
}
