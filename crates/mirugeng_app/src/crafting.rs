//! Atölye tarifleri: envanterdeki malzeme birimlerini işlenmiş bloklara/özel eşyalara dönüştürür.

use crate::inventory::InventoryState;

pub struct Recipe {
    pub name: &'static str,
    /// `CATALOG_ITEMS` indeksi.
    pub output: usize,
    pub output_count: u32,
    /// Gereken `(item_idx, adet)` çiftleri.
    pub inputs: &'static [(usize, u32)],
}

// CATALOG_ITEMS: 1=Stone 2=Wood 3=RedSandstone 5=Dirt 7=Sand 8=Snow 9=PackedIce
// 10=LightOrb 11=MirrorBlock 12=Prism
pub const RECIPES: [Recipe; 5] = [
    Recipe {
        name: "SIKISTIRILMIS BUZ",
        output: 9,
        output_count: 4,
        inputs: &[(8, 16)],
    },
    Recipe {
        name: "KIZIL KUMTASI",
        output: 3,
        output_count: 12,
        inputs: &[(7, 12), (5, 8)],
    },
    Recipe {
        name: "LUMEN KURESI",
        output: 10,
        output_count: 1,
        inputs: &[(2, 12), (1, 8)],
    },
    Recipe {
        name: "AYNA / KROM",
        output: 11,
        output_count: 1,
        inputs: &[(1, 16), (9, 8)],
    },
    Recipe {
        name: "PRIZMA",
        output: 12,
        output_count: 1,
        inputs: &[(9, 8), (11, 2)],
    },
];

impl InventoryState {
    pub fn can_craft(&self, recipe_idx: usize) -> bool {
        let Some(recipe) = RECIPES.get(recipe_idx) else {
            return false;
        };
        recipe
            .inputs
            .iter()
            .all(|&(item, need)| self.count_item(item) >= need)
    }

    /// Girdiler ve çıktının sığacağı slot alanıyla sınırlı maksimum üretim adedi.
    pub fn recipe_max_crafts(&self, recipe_idx: usize) -> u32 {
        let Some(recipe) = RECIPES.get(recipe_idx) else {
            return 0;
        };
        if recipe.output_count == 0 || recipe.inputs.is_empty() {
            return 0;
        }
        let mut max_by_input = u32::MAX;
        for &(item, need) in recipe.inputs {
            if need == 0 {
                continue;
            }
            max_by_input = max_by_input.min(self.count_item(item) / need);
        }
        if max_by_input == 0 || max_by_input == u32::MAX {
            return 0;
        }
        let room = self.room_for_item(recipe.output);
        let max_by_room = room / recipe.output_count;
        max_by_input.min(max_by_room).min(64)
    }

    pub fn craft_once(&mut self, recipe_idx: usize) -> bool {
        let Some(recipe) = RECIPES.get(recipe_idx) else {
            return false;
        };
        if !self.can_craft(recipe_idx) {
            return false;
        }
        if self.room_for_item(recipe.output) < recipe.output_count {
            return false;
        }
        for &(item, need) in recipe.inputs {
            if !self.remove_item(item, need) {
                return false;
            }
        }
        let leftover = self.add_item(recipe.output, recipe.output_count);
        debug_assert_eq!(leftover, 0, "craft output room precheck failed");
        leftover == 0
    }

    pub fn craft_max(&mut self, recipe_idx: usize) -> u32 {
        let max = self.recipe_max_crafts(recipe_idx);
        let mut done = 0u32;
        for _ in 0..max {
            if !self.craft_once(recipe_idx) {
                break;
            }
            done += 1;
        }
        done
    }
}

impl crate::MirugengApp {
    pub(crate) fn handle_craft_click(&mut self, recipe_idx: Option<usize>, max: bool) {
        let Some(idx) = recipe_idx else {
            return;
        };
        let active_before = self.inventory.active_stack().map(|s| s.item);
        let crafted = if max {
            self.inventory.craft_max(idx)
        } else if self.inventory.craft_once(idx) {
            1
        } else {
            0
        };
        if crafted > 0 {
            let active_after = self.inventory.active_stack().map(|s| s.item);
            if active_after != active_before {
                self.apply_active_hotbar_item();
            }
            self.audio.play(crate::audio::SoundId::ItemPickup);
            println!("[Mirugeng] Uretildi: {} x{}", RECIPES[idx].name, crafted);
            self.menu_dirty = true;
        } else {
            self.audio.play(crate::audio::SoundId::UiClick);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_craft_once_consumes_inputs_and_outputs_result() {
        let mut inv = InventoryState::default();
        inv.slots.fill(None);
        inv.add_item(8, 16); // Snow
        assert!(inv.can_craft(0));
        assert!(inv.craft_once(0));
        assert_eq!(inv.count_item(8), 0);
        assert_eq!(inv.count_item(9), 4); // PackedIce x4
        assert!(!inv.craft_once(0));
    }

    #[test]
    fn test_craft_max_limited_by_inputs_and_affordability() {
        let mut inv = InventoryState::default();
        inv.slots.fill(None);
        // Lumen Küresi: 12 Wood + 8 Stone
        inv.add_item(2, 24);
        inv.add_item(1, 16);
        assert_eq!(inv.recipe_max_crafts(2), 2);
        assert_eq!(inv.craft_max(2), 2);
        assert_eq!(inv.count_item(2), 0);
        assert_eq!(inv.count_item(1), 0);
        assert_eq!(inv.count_item(10), 2);
        assert!(!inv.can_craft(2));
        assert_eq!(inv.craft_max(2), 0);
    }

    #[test]
    fn test_chained_recipe_uses_crafted_intermediate() {
        let mut inv = InventoryState::default();
        inv.slots.fill(None);
        inv.add_item(8, 96); // 6 crafts -> 24 PackedIce
        inv.add_item(1, 32); // 2 Mirror crafts
        assert_eq!(inv.craft_max(0), 6);
        assert_eq!(inv.count_item(9), 24);
        assert_eq!(inv.craft_max(3), 2);
        assert_eq!(inv.count_item(11), 2);
        assert_eq!(inv.count_item(9), 8);
        assert!(inv.can_craft(4)); // Prizma: 8 PackedIce + 2 Mirror
        assert!(inv.craft_once(4));
        assert_eq!(inv.count_item(12), 1);
        assert_eq!(inv.count_item(11), 0);
        assert_eq!(inv.count_item(9), 0);
    }
}
