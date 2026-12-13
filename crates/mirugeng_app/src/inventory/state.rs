//! Envanter, hotbar, zanaat tepsisi ve yerleştirilen nesne durumu (`InventoryState`).

use glam::DVec3;
use mirugeng_render::{HUD_HEIGHT, HUD_WIDTH};

use super::hud::InventoryHit;
use super::items::{BuildAxisMode, ItemKind, PlacedObject, ALL_ITEMS, DEFAULT_BUILD_SCALE_IDX};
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
    pub recipe_page: usize,
    pub break_progress: f32,
    pub break_target_label: Option<String>,
    pub break_progress_at: Option<std::time::Instant>,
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
            recipe_page: 0,
            break_progress: 0.0,
            break_target_label: None,
            break_progress_at: None,
            dragging: None,
            drag_cursor_hud: None,
            survival_mode: true,
            vitals: SurvivalVitals::full(),
            counts: Self::empty_counts(),
            craft_tray: [None; 4],
            toast: None,
            place_rot_steps: 0,
            build_scale_idx: DEFAULT_BUILD_SCALE_IDX,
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

    pub fn set_break_progress(&mut self, progress: f32, label: Option<&str>) {
        let clamped = progress.clamp(0.0, 1.0);
        self.break_progress = clamped;
        if clamped > 0.0 {
            self.break_target_label = label.map(|s| s.to_string());
            self.break_progress_at = Some(std::time::Instant::now());
        } else {
            self.break_target_label = None;
            self.break_progress_at = None;
        }
    }

    /// Yalnızca son 1.8 sn içinde güncellenen aktif kırma ilerlemesini döndürür (toast'ları sonsuza kadar maskelemez).
    pub fn active_break_progress(&self) -> Option<(f32, Option<&str>)> {
        if self.break_progress <= 0.01 {
            return None;
        }
        if let Some(at) = self.break_progress_at {
            if at.elapsed().as_secs_f32() > 1.8 {
                return None;
            }
        }
        Some((self.break_progress.clamp(0.0, 1.0), self.break_target_label.as_deref()))
    }

    pub fn recipe_page_count() -> usize {
        CRAFTING_RECIPES
            .len()
            .div_ceil(super::hud::MAX_TRAY_RECIPE_ROWS)
            .max(1)
    }

    pub fn prev_recipe_page(&mut self) {
        self.recipe_page = self.recipe_page.saturating_sub(1);
    }

    pub fn next_recipe_page(&mut self) {
        let max_page = Self::recipe_page_count().saturating_sub(1);
        self.recipe_page = (self.recipe_page + 1).min(max_page);
    }

    pub fn visible_recipe_range(&self) -> std::ops::Range<usize> {
        let per_page = super::hud::MAX_TRAY_RECIPE_ROWS;
        let page = self
            .recipe_page
            .min(Self::recipe_page_count().saturating_sub(1));
        let start = page * per_page;
        let end = (start + per_page).min(CRAFTING_RECIPES.len());
        start..end
    }

    pub fn recipe_index_for_row(&self, row_idx: usize) -> Option<usize> {
        let range = self.visible_recipe_range();
        let idx = range.start + row_idx;
        if idx < range.end {
            Some(idx)
        } else {
            None
        }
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

    /// Çanta + birleştirme tezgahındaki tüm eşyaların toplam ağırlığı (kg).
    pub fn total_weight_kg(&self) -> f32 {
        let mut kg = 0.0f32;
        for (i, &c) in self.counts.iter().enumerate() {
            if c > 0 {
                if let Some(item) = ItemKind::from_index(i) {
                    kg += c as f32 * item.unit_weight_kg();
                }
            }
        }
        for slot in self.craft_tray.iter().flatten() {
            kg += slot.1 as f32 * slot.0.unit_weight_kg();
        }
        kg
    }

    pub fn add_item(&mut self, item: ItemKind, amount: u32) {
        if amount == 0 {
            return;
        }
        let idx = item.index();
        self.counts[idx] = self.counts[idx].saturating_add(amount).min(9_999);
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
        if r.requires_workbench && !self.using_workbench {
            return false;
        }
        r.inputs
            .iter()
            .all(|&(item, qty)| self.count_of(item) >= qty)
    }

    pub fn craft(&mut self, recipe_idx: usize) -> bool {
        let Some(r) = CRAFTING_RECIPES.get(recipe_idx).copied() else {
            return false;
        };
        if self.survival_mode && r.requires_workbench && !self.using_workbench {
            self.set_toast("CALISMA MASASI GEREKLI!");
            return false;
        }
        if self.survival_mode {
            if let Some((missing, have, need)) = r.missing_ingredient(&self.counts) {
                self.set_toast(format!(
                    "EKSIK: {} ({}/{})",
                    missing.label(),
                    have,
                    need
                ));
                return false;
            }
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

    /// Tarif kitabındaki görünür `row_idx` satırına tıklandığında üretimi dener.
    /// Tezgahta eşleşen tarif varsa tezgahtan, yoksa doğrudan çantadan üretir.
    pub fn click_recipe_row(&mut self, row_idx: usize) -> bool {
        let Some(recipe_idx) = self.recipe_index_for_row(row_idx) else {
            return false;
        };
        if self.matching_tray_recipes().contains(&recipe_idx) {
            self.craft_from_tray(recipe_idx)
        } else {
            self.craft(recipe_idx)
        }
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
            *qty = qty.saturating_add(available).min(9_999);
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
    #[allow(dead_code)]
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
        self.recipe_page = 0;
        self.break_progress = 0.0;
        self.break_target_label = None;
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
                self.click_recipe_row(row_idx);
            }
            InventoryHit::RecipePrevPage => {
                self.prev_recipe_page();
            }
            InventoryHit::RecipeNextPage => {
                self.next_recipe_page();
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

}
