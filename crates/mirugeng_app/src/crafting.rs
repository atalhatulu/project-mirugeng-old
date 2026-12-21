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

// CATALOG_ITEMS: 1=Stone 2=Wood 3=RedSandstone 5=Dirt 6=Grass 7=Sand 8=Snow 9=PackedIce
// 10=LightOrb 11=MirrorBlock 12=Prism 13=StoneAxe 14=StonePickaxe 15=Berry
// 16=WoodAxe 17=WoodPickaxe 18=WoodShovel 19=StoneShovel
pub const RECIPES: [Recipe; 12] = [
    Recipe {
        name: "AHSAP BALTA",
        output: crate::catalog::ITEM_WOOD_AXE,
        output_count: 1,
        inputs: &[(2, 2)],
    },
    Recipe {
        name: "AHSAP KAZMA",
        output: crate::catalog::ITEM_WOOD_PICKAXE,
        output_count: 1,
        inputs: &[(2, 2)],
    },
    Recipe {
        name: "AHSAP KUREK",
        output: crate::catalog::ITEM_WOOD_SHOVEL,
        output_count: 1,
        inputs: &[(2, 2)],
    },
    Recipe {
        name: "TAS BALTA",
        output: crate::catalog::ITEM_STONE_AXE,
        output_count: 1,
        inputs: &[(2, 2), (1, 2)],
    },
    Recipe {
        name: "TAS KAZMA",
        output: crate::catalog::ITEM_STONE_PICKAXE,
        output_count: 1,
        inputs: &[(2, 2), (1, 3)],
    },
    Recipe {
        name: "TAS KUREK",
        output: crate::catalog::ITEM_STONE_SHOVEL,
        output_count: 1,
        inputs: &[(2, 2), (1, 1)],
    },
    Recipe {
        name: "MESALE",
        output: 10,
        output_count: 2,
        inputs: &[(2, 1), (1, 1)],
    },
    Recipe {
        name: "ORMAN MEYVESI",
        output: crate::catalog::ITEM_BERRY,
        output_count: 2,
        inputs: &[(6, 2), (2, 1)],
    },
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

    /// Girdiler ve çıktının (girdiler tüketildikten sonra) sığacağı slot alanıyla sınırlı maksimum üretim adedi.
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
        let limit = max_by_input.min(64);
        let mut sim = self.clone();
        let mut possible = 0u32;
        for _ in 0..limit {
            for &(item, need) in recipe.inputs {
                if !sim.remove_item(item, need) {
                    return possible;
                }
            }
            if sim.room_for_item(recipe.output) < recipe.output_count {
                return possible;
            }
            let leftover = sim.add_item(recipe.output, recipe.output_count);
            if leftover != 0 {
                return possible;
            }
            possible += 1;
        }
        possible
    }

    pub fn craft_once(&mut self, recipe_idx: usize) -> bool {
        let Some(recipe) = RECIPES.get(recipe_idx) else {
            return false;
        };
        if !self.can_craft(recipe_idx) {
            return false;
        }
        // Önce girdilerin tüketilmesini simüle et: 36 slot doluyken bir girdi yığını
        // tamamen boşalırsa çıktı o boşalan slota sığabilir.
        let mut sim = self.clone();
        for &(item, need) in recipe.inputs {
            if !sim.remove_item(item, need) {
                return false;
            }
        }
        if sim.room_for_item(recipe.output) < recipe.output_count {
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
            let total_out = crafted.saturating_mul(RECIPES[idx].output_count);
            self.toasts.push(
                format!("+{} {}", total_out, RECIPES[idx].name),
                mirugeng_render::hud::HUD_GOLD,
            );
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

    fn recipe_idx_for(output: usize) -> usize {
        RECIPES
            .iter()
            .position(|r| r.output == output)
            .expect("tarif bulunamadi")
    }

    #[test]
    fn test_craft_once_consumes_inputs_and_outputs_result() {
        let mut inv = InventoryState::default();
        inv.slots.fill(None);
        inv.add_item(8, 16); // Snow
        let ice_r = recipe_idx_for(9);
        assert!(inv.can_craft(ice_r));
        assert!(inv.craft_once(ice_r));
        assert_eq!(inv.count_item(8), 0);
        assert_eq!(inv.count_item(9), 4); // PackedIce x4
        assert!(!inv.craft_once(ice_r));
    }

    #[test]
    fn test_craft_max_limited_by_inputs_and_affordability() {
        let mut inv = InventoryState::default();
        inv.slots.fill(None);
        let torch_r = recipe_idx_for(10);
        inv.add_item(2, 2);
        inv.add_item(1, 2);
        assert_eq!(inv.recipe_max_crafts(torch_r), 2);
        assert_eq!(inv.craft_max(torch_r), 2);
        assert_eq!(inv.count_item(2), 0);
        assert_eq!(inv.count_item(1), 0);
        assert_eq!(inv.count_item(10), 4);
        assert!(!inv.can_craft(torch_r));
        assert_eq!(inv.craft_max(torch_r), 0);
    }

    #[test]
    fn test_chained_recipe_uses_crafted_intermediate() {
        let mut inv = InventoryState::default();
        inv.slots.fill(None);
        inv.add_item(8, 96); // 6 crafts -> 24 PackedIce
        inv.add_item(1, 32); // 2 Mirror crafts
        let ice_r = recipe_idx_for(9);
        let mirror_r = recipe_idx_for(11);
        let prism_r = recipe_idx_for(12);
        assert_eq!(inv.craft_max(ice_r), 6);
        assert_eq!(inv.count_item(9), 24);
        assert_eq!(inv.craft_max(mirror_r), 2);
        assert_eq!(inv.count_item(11), 2);
        assert_eq!(inv.count_item(9), 8);
        assert!(inv.can_craft(prism_r)); // Prizma: 8 PackedIce + 2 Mirror
        assert!(inv.craft_once(prism_r));
        assert_eq!(inv.count_item(12), 1);
        assert_eq!(inv.count_item(11), 0);
        assert_eq!(inv.count_item(9), 0);
    }

    #[test]
    fn test_starter_wood_tools_craft_from_wood_only() {
        let mut inv = InventoryState::empty();
        inv.add_item(2, 6); // Wood x6
        assert!(inv.craft_once(recipe_idx_for(crate::catalog::ITEM_WOOD_AXE)));
        assert!(inv.craft_once(recipe_idx_for(crate::catalog::ITEM_WOOD_PICKAXE)));
        assert!(inv.craft_once(recipe_idx_for(crate::catalog::ITEM_WOOD_SHOVEL)));
        assert_eq!(inv.count_item(crate::catalog::ITEM_WOOD_AXE), 1);
        assert_eq!(inv.count_item(crate::catalog::ITEM_WOOD_PICKAXE), 1);
        assert_eq!(inv.count_item(crate::catalog::ITEM_WOOD_SHOVEL), 1);
        assert_eq!(inv.count_item(2), 0);
    }

    #[test]
    fn test_full_inventory_craft_succeeds_when_input_slot_empties() {
        let mut inv = InventoryState::empty();
        for s in 0..34 {
            inv.slots[s] = Some(crate::inventory::ItemStack::new(5, crate::inventory::max_stack_for(5)));
        }
        inv.slots[34] = Some(crate::inventory::ItemStack::new(2, 2)); // Wood x2
        inv.slots[35] = Some(crate::inventory::ItemStack::new(1, 2)); // Stone x2

        let axe_r = recipe_idx_for(crate::catalog::ITEM_STONE_AXE);
        assert!(inv.can_craft(axe_r));
        assert_eq!(inv.recipe_max_crafts(axe_r), 1);
        assert!(inv.craft_once(axe_r));
        assert_eq!(inv.count_item(crate::catalog::ITEM_STONE_AXE), 1);
        assert_eq!(inv.count_item(2), 0);
        assert_eq!(inv.count_item(1), 0);
    }

    #[test]
    fn test_full_inventory_craft_blocked_when_no_slot_frees() {
        let mut inv = InventoryState::empty();
        for s in 0..34 {
            inv.slots[s] = Some(crate::inventory::ItemStack::new(5, crate::inventory::max_stack_for(5)));
        }
        inv.slots[34] = Some(crate::inventory::ItemStack::new(2, 10)); // Wood x10
        inv.slots[35] = Some(crate::inventory::ItemStack::new(1, 10)); // Stone x10

        let axe_r = recipe_idx_for(crate::catalog::ITEM_STONE_AXE);
        assert!(inv.can_craft(axe_r));
        assert_eq!(inv.recipe_max_crafts(axe_r), 0);
        assert!(!inv.craft_once(axe_r));
        assert_eq!(inv.count_item(2), 10);
        assert_eq!(inv.count_item(1), 10);
    }
}
