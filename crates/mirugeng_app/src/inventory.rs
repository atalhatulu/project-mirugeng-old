//! Yaratıcı Envanter (`E`), 9-Slotlu Hotbar (`1..9` / Fare Tekerleği) ve Atomik Yerleştirilebilir Nesneler.
//!
//! Her yerleştirilen blok, meşale, fener veya ışık bloğu **tek bir atomik nesne** olarak tutulur:
//! - Tek sağ tıkla 1 m blok / meşale / fener / kamp ateşi koyulur (512 küçük vokselle parçalanmaz).
//! - Tek sol tıkla nesnenin tamamı (ve varsa dinamik nokta ışığı) anında kaldırılır.

use glam::{DVec3, Vec3};
use mirugeng_render::flora::{
    FloraInstance, SPECIES_OBJ_CAMPFIRE, SPECIES_OBJ_CUBE, SPECIES_OBJ_LAMP, SPECIES_OBJ_TORCH,
};
use mirugeng_render::hud::HUD_BTN_HOVER;
use mirugeng_render::{
    DebugHudCanvas, HUD_BG, HUD_BORDER, HUD_CYAN, HUD_GOLD, HUD_GREEN, HUD_HEADER, HUD_HEIGHT,
    HUD_MUTED, HUD_RED, HUD_WHITE, HUD_WIDTH, MAX_POINT_LIGHTS,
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
}

pub const ALL_ITEMS: [ItemKind; 12] = [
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
        }
    }

    pub const fn species_idx(self) -> usize {
        match self {
            Self::Torch => SPECIES_OBJ_TORCH,
            Self::Lantern => SPECIES_OBJ_LAMP,
            Self::Campfire => SPECIES_OBJ_CAMPFIRE,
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

    pub const fn hud_swatch_color(self) -> u8 {
        match self {
            Self::WarmLightBlock | Self::Torch | Self::Lantern | Self::Campfire => HUD_GOLD,
            Self::CoolLightBlock => HUD_CYAN,
            Self::EmeraldLightBlock | Self::GrassBlock => HUD_GREEN,
            Self::SnowBlock => HUD_WHITE,
            _ => HUD_MUTED,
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
    pub inputs: [(ItemKind, u32); 2],
    pub summary: &'static str,
}

pub const CRAFTING_RECIPES: [CraftingRecipe; 6] = [
    CraftingRecipe {
        output: ItemKind::Torch,
        output_qty: 2,
        inputs: [(ItemKind::WoodBlock, 1), (ItemKind::StoneBlock, 1)],
        summary: "1 AHSAP + 1 TAS -> 2 MESALE",
    },
    CraftingRecipe {
        output: ItemKind::Campfire,
        output_qty: 1,
        inputs: [(ItemKind::WoodBlock, 3), (ItemKind::StoneBlock, 2)],
        summary: "3 AHSAP + 2 TAS -> 1 KAMP",
    },
    CraftingRecipe {
        output: ItemKind::Lantern,
        output_qty: 1,
        inputs: [(ItemKind::StoneBlock, 2), (ItemKind::Torch, 1)],
        summary: "2 TAS + 1 MESALE -> 1 FENER",
    },
    CraftingRecipe {
        output: ItemKind::WarmLightBlock,
        output_qty: 2,
        inputs: [(ItemKind::SandstoneBlock, 2), (ItemKind::Torch, 1)],
        summary: "2 KUM + 1 MESALE -> 2 S.ISIK",
    },
    CraftingRecipe {
        output: ItemKind::CoolLightBlock,
        output_qty: 2,
        inputs: [(ItemKind::BasaltBlock, 2), (ItemKind::Lantern, 1)],
        summary: "2 BAZALT + 1 FENER -> 2 M.ISIK",
    },
    CraftingRecipe {
        output: ItemKind::EmeraldLightBlock,
        output_qty: 2,
        inputs: [(ItemKind::GrassBlock, 2), (ItemKind::Lantern, 1)],
        summary: "2 CIMEN + 1 FENER -> 2 Z.ISIK",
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

pub struct InventoryState {
    pub hotbar: [Option<ItemKind>; 9],
    pub active_slot: usize,
    pub open: bool,
    pub hovered_item: Option<usize>,
    pub hovered_recipe: Option<usize>,
    pub survival_mode: bool,
    pub vitals: SurvivalVitals,
    pub counts: [u32; ALL_ITEMS.len()],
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
            hovered_item: None,
            hovered_recipe: None,
            survival_mode: true,
            vitals: SurvivalVitals::full(),
            counts: Self::empty_counts(),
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

    pub fn craft(&mut self, recipe_idx: usize) -> bool {
        let Some(r) = CRAFTING_RECIPES.get(recipe_idx).copied() else {
            return false;
        };
        if !self.can_craft(recipe_idx) {
            self.set_toast("YETERSIZ MALZEME");
            return false;
        }
        if self.survival_mode {
            for (item, qty) in r.inputs {
                self.counts[item.index()] -= qty;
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

    pub fn toggle_survival_mode(&mut self) {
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
        self.survival_mode = true;
        self.vitals = SurvivalVitals::full();
        self.open = false;
        self.drag_place_start = None;
        self.drag_break_start = None;
        self.drag_extra_y = 0;
        self.drag_dims = None;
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
            if idx == exclude_idx || obj.kind.species_idx() != SPECIES_OBJ_CUBE {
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
            if obj.kind.species_idx() != SPECIES_OBJ_CUBE {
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
    canvas.fill_rect(x0 - 4, y0 - 18, total_w + 8, 14, HUD_BG);
    canvas.draw_text_at(x0, y0 - 14, &title, HUD_GOLD, 1);
    canvas.fill_rect(x0 - 4, y0 - 4, total_w + 8, 48, HUD_BG);
    canvas.draw_rect_border(x0 - 4, y0 - 4, total_w + 8, 48, 1, HUD_BORDER);

    for i in 0..9 {
        let sx = x0 + i * (slot_w + gap);
        let active = i == inv.active_slot;
        let bg = if active { HUD_BTN_HOVER } else { HUD_HEADER };
        let border = if active { HUD_GOLD } else { HUD_BORDER };
        canvas.fill_rect(sx, y0, slot_w, 40, bg);
        canvas.draw_rect_border(sx, y0, slot_w, 40, if active { 2 } else { 1 }, border);

        let num = format!("{}", i + 1);
        canvas.draw_text_at(sx + 4, y0 + 3, &num, if active { HUD_GOLD } else { HUD_MUTED }, 1);

        if let Some(item) = inv.hotbar[i] {
            let count = inv.count_of(item);
            if !inv.survival_mode || count > 0 {
                canvas.fill_rect(sx + slot_w - 14, y0 + 4, 9, 9, item.hud_swatch_color());
                canvas.draw_text_at(sx + 4, y0 + 16, item.short_label(), HUD_WHITE, 1);
                let qty = if inv.survival_mode {
                    format!("X{}", count)
                } else {
                    "INF".to_string()
                };
                canvas.draw_text_at(
                    sx + 4,
                    y0 + 28,
                    &qty,
                    if inv.survival_mode { HUD_CYAN } else { HUD_GOLD },
                    1,
                );
            }
        }
    }
}

/// `E` tuşu ile açılan Envanter ve Üretim (Crafting) menüsünü çizer.
pub fn draw_inventory_overlay(canvas: &mut DebugHudCanvas, inv: &InventoryState) {
    canvas.clear();
    let header = if inv.survival_mode {
        "ENVANTER & URETIM (E) - HAYATTA KALMA"
    } else {
        "ENVANTER & URETIM (E) - YARATICI MOD"
    };
    canvas.draw_panel_frame(
        header,
        Some("TIKLA: SLOTA ATA / URET | H: MOD DEGISTIR"),
    );

    // 1. Üst Bölüm: 4x3 Envanter Kartları (12 öğe + canlı adet)
    let cols = 4usize;
    let card_w = 114usize;
    let card_h = 44usize;
    let gap_x = 6usize;
    let gap_y = 6usize;
    let start_x = 18usize;
    let start_y = 74usize;

    for (idx, &item) in ALL_ITEMS.iter().enumerate() {
        let col = idx % cols;
        let row = idx / cols;
        let x = start_x + col * (card_w + gap_x);
        let y = start_y + row * (card_h + gap_y);
        let hovered = inv.hovered_item == Some(idx);
        let selected = inv.active_item() == Some(item);
        let count = inv.count_of(item);
        let empty = inv.survival_mode && count == 0;
        let bg = if hovered { HUD_BTN_HOVER } else { HUD_HEADER };
        let border = if selected {
            HUD_GOLD
        } else if hovered {
            HUD_CYAN
        } else {
            HUD_BORDER
        };
        canvas.fill_rect(x, y, card_w, card_h, bg);
        canvas.draw_rect_border(x, y, card_w, card_h, if selected || hovered { 2 } else { 1 }, border);
        canvas.fill_rect(x + 6, y + 8, 10, 10, item.hud_swatch_color());
        canvas.draw_text_at(
            x + 20,
            y + 9,
            item.short_label(),
            if empty { HUD_MUTED } else { HUD_WHITE },
            1,
        );
        let qty = if inv.survival_mode {
            format!("ADET: {}", count)
        } else {
            "SINIRSIZ".to_string()
        };
        canvas.draw_text_at(
            x + 6,
            y + 27,
            &qty,
            if empty { HUD_MUTED } else { HUD_CYAN },
            1,
        );
    }

    // 2. Alt Bölüm: 2x3 Üretim (Crafting) Tarifleri
    canvas.draw_text_at(18, 228, "URETIM TARIFLERI (TIKLA -> URET):", HUD_GOLD, 1);
    let rcols = 2usize;
    let rcard_w = 234usize;
    let rcard_h = 46usize;
    let rgap_x = 8usize;
    let rgap_y = 6usize;
    let rstart_x = 18usize;
    let rstart_y = 244usize;

    for (r_idx, recipe) in CRAFTING_RECIPES.iter().enumerate() {
        let col = r_idx % rcols;
        let row = r_idx / rcols;
        let x = rstart_x + col * (rcard_w + rgap_x);
        let y = rstart_y + row * (rcard_h + rgap_y);
        let can = inv.can_craft(r_idx);
        let hovered = inv.hovered_recipe == Some(r_idx);
        let bg = if hovered && can { HUD_BTN_HOVER } else { HUD_HEADER };
        let border = if hovered && can {
            HUD_GOLD
        } else if can {
            HUD_CYAN
        } else {
            HUD_BORDER
        };
        canvas.fill_rect(x, y, rcard_w, rcard_h, bg);
        canvas.draw_rect_border(x, y, rcard_w, rcard_h, if hovered || can { 2 } else { 1 }, border);
        canvas.fill_rect(x + 7, y + 8, 10, 10, recipe.output.hud_swatch_color());
        let title = format!("{} X{}", recipe.output.label(), recipe.output_qty);
        canvas.draw_text_at(
            x + 22,
            y + 9,
            &title,
            if can { HUD_WHITE } else { HUD_MUTED },
            1,
        );
        canvas.draw_text_at(
            x + 7,
            y + 28,
            recipe.summary,
            if can { HUD_GOLD } else { HUD_MUTED },
            1,
        );
    }

    canvas.draw_text_at(
        18,
        404,
        "SOL TIK: TOPLA/KIR | SAG TIK: INSA | H: MOD | E: KAPAT",
        HUD_CYAN,
        1,
    );
    draw_hotbar_strip(canvas, inv);
}

/// `E` menüsünde tıklanan öğe, üretim tarifi veya alt hotbar slotunu döndürür.
pub enum InventoryHit {
    CatalogItem(ItemKind),
    CraftRecipe(usize),
    HotbarSlot(usize),
}

pub fn inventory_hit_test(px: f32, py: f32, ext_w: u32, ext_h: u32) -> Option<InventoryHit> {
    let ox = (ext_w as i32 - HUD_WIDTH as i32) / 2;
    let oy = (ext_h as i32 - HUD_HEIGHT as i32) / 2;
    let lx = px as i32 - ox;
    let ly = py as i32 - oy;

    // 1. Katalog kartları (4x3)
    let cols = 4i32;
    let card_w = 114i32;
    let card_h = 44i32;
    let gap_x = 6i32;
    let gap_y = 6i32;
    let start_x = 18i32;
    let start_y = 74i32;
    for (idx, &item) in ALL_ITEMS.iter().enumerate() {
        let col = idx as i32 % cols;
        let row = idx as i32 / cols;
        let x = start_x + col * (card_w + gap_x);
        let y = start_y + row * (card_h + gap_y);
        if lx >= x && lx < x + card_w && ly >= y && ly < y + card_h {
            return Some(InventoryHit::CatalogItem(item));
        }
    }

    // 2. Üretim tarifleri (2x3)
    let rcols = 2i32;
    let rcard_w = 234i32;
    let rcard_h = 46i32;
    let rgap_x = 8i32;
    let rgap_y = 6i32;
    let rstart_x = 18i32;
    let rstart_y = 244i32;
    for r_idx in 0..CRAFTING_RECIPES.len() {
        let col = r_idx as i32 % rcols;
        let row = r_idx as i32 / rcols;
        let x = rstart_x + col * (rcard_w + rgap_x);
        let y = rstart_y + row * (rcard_h + rgap_y);
        if lx >= x && lx < x + rcard_w && ly >= y && ly < y + rcard_h {
            return Some(InventoryHit::CraftRecipe(r_idx));
        }
    }

    // Alt 9-slotlu hotbar
    let slot_w = 50i32;
    let gap = 4i32;
    let total_w = 9 * slot_w + 8 * gap;
    let x0 = (HUD_WIDTH as i32 - total_w) / 2;
    let y0 = HUD_HEIGHT as i32 - 56;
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
        inv.add_item(ItemKind::WoodBlock, 4);
        inv.add_item(ItemKind::StoneBlock, 4);
        assert_eq!(inv.hotbar[0], Some(ItemKind::WoodBlock));
        assert_eq!(inv.hotbar[1], Some(ItemKind::StoneBlock));

        // Tarif 0: 1 AHSAP + 1 TAS -> 2 MESALE
        assert!(inv.can_craft(0));
        assert!(inv.craft(0));
        assert_eq!(inv.count_of(ItemKind::WoodBlock), 3);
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
}
