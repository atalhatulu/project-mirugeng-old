//! Envanter, hotbar, zanaat tepsisi ve yerleştirilen nesne durumu (`InventoryState`).

use glam::{DVec3, Vec3};
use mirugeng_render::flora::{
    FloraInstance, SPECIES_OBJ_CUBE, SPECIES_OBJ_FURNACE, SPECIES_OBJ_WORKBENCH,
};
use mirugeng_render::{HUD_HEIGHT, HUD_WIDTH, MAX_POINT_LIGHTS};

use super::hud::InventoryHit;
use super::items::{BuildAxisMode, ItemKind, PlacedObject, ALL_ITEMS, BUILD_SCALES};
use super::recipes::CRAFTING_RECIPES;
use super::vitals::SurvivalVitals;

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
