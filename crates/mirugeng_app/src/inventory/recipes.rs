//! Zanaat ve üretim tarifleri (`CraftingRecipe`, `CRAFTING_RECIPES`).

use super::items::ItemKind;

#[derive(Clone, Copy, Debug)]
pub struct CraftingRecipe {
    pub output: ItemKind,
    pub output_qty: u32,
    pub inputs: &'static [(ItemKind, u32)],
    pub summary: &'static str,
    pub requires_workbench: bool,
}

impl CraftingRecipe {
    /// Eksik olan ilk malzemeyi `(esya, mevcut, gerekli)` olarak döndürür.
    pub fn missing_ingredient(&self, counts: &[u32]) -> Option<(ItemKind, u32, u32)> {
        for &(item, need) in self.inputs {
            let have = counts.get(item.index()).copied().unwrap_or(0);
            if have < need {
                return Some((item, have, need));
            }
        }
        None
    }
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
