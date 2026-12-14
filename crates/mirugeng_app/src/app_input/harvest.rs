//! Kaynak toplama, ağaç kesme, sürükle-kır ve arazi kazma mekanikleri.

use crate::inventory::ItemKind;
use crate::MirugengApp;

pub(crate) const STONE_PICKAXE_REQUIRED_TOAST: &str = "TAS KAZMAK ICIN KAZMA GEREKLI!";
pub(crate) const IRON_ORE_FOUND_TOAST: &str = "+1 DEMIR CEVHERI BULUNDU!";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HarvestMaterial {
    Mushroom,
    SoftTerrain,
    WoodProp,
    SoftPlacedBlock,
    NaturalRock,
    HardTerrain,
    HardPlacedBlock,
}

#[inline]
pub(crate) fn can_mine_hard_stone(active: Option<ItemKind>, survival_mode: bool) -> bool {
    !survival_mode || active.is_some_and(|k| k.can_mine_stone())
}

/// Alet kademesine (El -> Tahta -> Taş -> Demir) göre gereken vuruş sayısını döndürür.
pub(crate) fn hits_needed_for_tool(
    mat: HarvestMaterial,
    active: Option<ItemKind>,
    survival_mode: bool,
) -> u8 {
    if !survival_mode {
        return 1;
    }
    match mat {
        HarvestMaterial::Mushroom => 1,
        HarvestMaterial::SoftTerrain | HarvestMaterial::SoftPlacedBlock => match active {
            Some(
                ItemKind::StoneAxe
                | ItemKind::StonePickaxe
                | ItemKind::IronAxe
                | ItemKind::IronPickaxe,
            ) => 1,
            _ => 2,
        },
        HarvestMaterial::WoodProp => match active {
            Some(ItemKind::IronAxe) => 1,
            Some(ItemKind::StoneAxe) => 2,
            Some(ItemKind::WoodAxe) => 3,
            _ => 4,
        },
        HarvestMaterial::NaturalRock | HarvestMaterial::HardPlacedBlock => match active {
            Some(ItemKind::IronPickaxe) => 1,
            Some(ItemKind::StonePickaxe) => 2,
            Some(ItemKind::WoodPickaxe) => 3,
            _ => 4,
        },
        HarvestMaterial::HardTerrain => match active {
            Some(ItemKind::IronPickaxe) => 1,
            Some(ItemKind::StonePickaxe) => 2,
            Some(ItemKind::WoodPickaxe) => 4,
            _ => 5,
        },
    }
}

/// Kazma kademesine göre taş/bazalt kaya veya kayalık araziden düşen blok verimi.
pub(crate) fn stone_yield_for_tool(active: Option<ItemKind>, is_natural_rock: bool) -> u32 {
    if is_natural_rock {
        match active {
            Some(ItemKind::IronPickaxe) => 4,
            Some(ItemKind::StonePickaxe) => 3,
            _ => 2,
        }
    } else {
        match active {
            Some(ItemKind::IronPickaxe) => 3,
            Some(ItemKind::StonePickaxe) => 2,
            _ => 1,
        }
    }
}

/// Balta kademesine göre yerde yuvarlanan ağaç gövdesinden düşen kütük sayısı.
pub(crate) fn rolling_log_yield_for_tool(active: Option<ItemKind>) -> u32 {
    match active {
        Some(ItemKind::IronAxe) => 5,
        Some(ItemKind::StoneAxe) => 4,
        _ => 3,
    }
}

/// Balta kademesine göre doğal yatık kütükten düşen `(kütük, çubuk)` sayısı.
pub(crate) fn fallen_log_prop_yield_for_tool(active: Option<ItemKind>) -> (u32, u32) {
    match active {
        Some(ItemKind::IronAxe) => (2, 3),
        Some(ItemKind::StoneAxe) => (2, 2),
        _ => (1, 2),
    }
}

/// Taş/bazalt kaya veya arazi kazılırken deterministik Demir Cevheri düşme hesabı.
/// Yalnızca Taş Kazma ve Demir Kazma ile cevher çıkar; Demir Kazma ve derin/falez taşlarda şans artar.
pub(crate) fn roll_iron_ore_drop(
    active: Option<ItemKind>,
    vx: i32,
    vy: i32,
    vz: i32,
    world_y: f64,
    is_basalt_or_cliff: bool,
) -> u32 {
    let deep_or_cliff = is_basalt_or_cliff || world_y < 52.0 || world_y > 84.0;
    let threshold = match (active, deep_or_cliff) {
        (Some(ItemKind::StonePickaxe), false) => 22,
        (Some(ItemKind::StonePickaxe), true) => 35,
        (Some(ItemKind::IronPickaxe), false) => 40,
        (Some(ItemKind::IronPickaxe), true) => 55,
        _ => return 0,
    };
    let h = ((vx as u32).wrapping_mul(73_856_093)
        ^ (vy as u32).wrapping_mul(19_349_663)
        ^ (vz as u32).wrapping_mul(83_492_791))
        % 100;
    u32::from(h < threshold)
}

/// Çok vuruşlu kırma ilerlemesini (`0.0..=1.0`, hedef etiketi) olarak hesaplar.
/// Coordinator merge kancası: `self.inventory.set_break_progress(progress, target);`
pub(crate) fn compute_break_progress(
    done_hits: u8,
    hits_needed: u8,
    broken: bool,
    target_label: &'static str,
) -> (f32, Option<&'static str>) {
    if broken || hits_needed <= 1 {
        (0.0, None)
    } else {
        let frac = (done_hits as f32 / hits_needed as f32).clamp(0.0, 1.0);
        (frac, Some(target_label))
    }
}

impl MirugengApp {
    /// Çok vuruşlu kırma ilerleme kancası (`craft-ui` merge noktası).
    #[inline]
    fn apply_break_progress(
        &mut self,
        done_hits: u8,
        hits_needed: u8,
        broken: bool,
        target_label: &'static str,
    ) {
        let (progress, target) =
            compute_break_progress(done_hits, hits_needed, broken, target_label);
        self.inventory.set_break_progress(progress, target);
    }
    fn current_swing_style(&self) -> crate::drops::SwingStyle {
        match self.inventory.active_item() {
            Some(
                crate::inventory::ItemKind::WoodAxe
                | crate::inventory::ItemKind::StoneAxe
                | crate::inventory::ItemKind::IronAxe
                | crate::inventory::ItemKind::WoodPickaxe
                | crate::inventory::ItemKind::StonePickaxe
                | crate::inventory::ItemKind::IronPickaxe
                | crate::inventory::ItemKind::Stick,
            ) => crate::drops::SwingStyle::ToolChop,
            Some(_) | None => crate::drops::SwingStyle::BarePunch,
        }
    }

    #[inline]
    pub(super) fn tree_bite_radius(&self) -> f32 {
        match self
            .inventory
            .active_item()
            .map(|k| k.tree_chop_power())
            .unwrap_or(0)
        {
            6.. => 0.42,
            4..=5 => 0.34,
            2..=3 => 0.26,
            _ => 0.20,
        }
    }

    pub(crate) fn perform_hold_harvest(&mut self) {
        let eye = self.player.eye_position_f64();
        let (fwd, _, _) = self.player.basis();
        let fwd_xz = glam::Vec2::new(fwd.x, fwd.z);
        let style = self.current_swing_style();

        const HARVEST_REACH_M: f32 = 3.6;

        // 1. Öncelik: Avlanabilir canlılara yumruk / darbe (3.6 m menzil; kelebek blok/ağaç kırmayı engellemez)
        if self.creatures_enabled {
            if let Some((c_idx, _, _)) = self
                .creatures
                .raycast_creature(eye, fwd, HARVEST_REACH_M)
                .filter(|&(idx, _, _)| {
                    self.creatures
                        .creatures
                        .get(idx)
                        .is_some_and(|c| c.kind != crate::creatures::CreatureKind::Butterfly)
                })
            {
            self.effects.trigger_swing_styled(style);
            let dmg = if self
                .inventory
                .active_item()
                .is_some_and(|k| !k.is_placeable())
            {
                2
            } else {
                1
            };
            if let Some((kind, hit_pos, hp, max_hp, killed)) =
                self.creatures.hit_creature(c_idx, fwd_xz, dmg)
            {
                if killed {
                    self.audio.play(crate::audio::SoundId::HitSoft);
                    self.effects
                        .spawn_break_burst(hit_pos, [0.92, 0.24, 0.20], 16);
                    let meat_count = match kind {
                        crate::creatures::CreatureKind::Deer => 2,
                        crate::creatures::CreatureKind::Rabbit
                        | crate::creatures::CreatureKind::Duck
                        | crate::creatures::CreatureKind::Fox => 1,
                        crate::creatures::CreatureKind::Butterfly => 0,
                    };
                    if meat_count > 0 && self.inventory.survival_mode {
                        for _ in 0..meat_count {
                            self.effects.spawn_drop(
                                crate::inventory::ItemKind::RawMeat,
                                1,
                                hit_pos + glam::DVec3::new(0.0, 0.25, 0.0),
                            );
                        }
                        self.inventory.set_toast(format!(
                            "{} AVLANDI! (+{} CIG ET)",
                            kind.label_tr(),
                            meat_count
                        ));
                    } else {
                        self.inventory
                            .set_toast(format!("{} AVLANDI!", kind.label_tr()));
                    }
                } else {
                    self.audio.play(crate::audio::SoundId::HitSoft);
                    self.effects
                        .spawn_break_burst(hit_pos, [0.95, 0.34, 0.26], 10);
                    self.inventory
                        .set_toast(format!("{} [{}/{}]", kind.label_tr(), hp, max_hp));
                }
                self.inventory.dirty_gpu = true;
                self.menu_dirty = true;
            }
            return;
            }
        }

        // 2. Öncelik: Yerdeki yatay ağaç gövdesini parçalama (3.6 m menzil)
        if let Some((log_idx, _, hit_pos)) =
            self.trees.raycast_rolling_log(eye, fwd, HARVEST_REACH_M)
        {
            self.effects.trigger_swing_styled(style);
            let active = self.inventory.active_item();
            let power = active.map_or(1, |k| k.tree_chop_power());
            if let Some((log_pos, sp, rem_hp, broken)) = self.trees.hit_rolling_log(log_idx, power)
            {
                let (bark_rgb, _) = crate::tree_harvest::tree_species_colors(sp);
                let inner_wood = [0.76, 0.60, 0.38];
                let max_hp = crate::tree_harvest::ROLLING_LOG_MAX_HP;
                let done_hp = max_hp.saturating_sub(rem_hp);
                self.apply_break_progress(done_hp, max_hp, broken, "KUTUK");
                if broken {
                    let yield_logs = rolling_log_yield_for_tool(active);
                    self.effects
                        .spawn_layered_burst(hit_pos, bark_rgb, inner_wood, 26);
                    for _ in 0..yield_logs {
                        self.effects.spawn_drop(
                            ItemKind::Log,
                            1,
                            log_pos + glam::DVec3::new(0.0, 0.25, 0.0),
                        );
                    }
                    self.inventory
                        .set_toast(format!("KUTUK PARCALANDI! (+{} KUTUK)", yield_logs));
                } else {
                    self.effects
                        .spawn_layered_burst(hit_pos, bark_rgb, inner_wood, 18);
                    self.inventory
                        .set_toast(format!("KUTUK [{}/{}]", done_hp, max_hp));
                }
                self.inventory.dirty_gpu = true;
                self.menu_dirty = true;
            }
            return;
        }

        // 3. Öncelik: Yere devrilmiş ağacın dallarını ve yapraklarını kırpma (3.6 m menzil)
        if let Some((ft_idx, _, hit_pos)) = self.trees.raycast_fallen_tree(eye, fwd, HARVEST_REACH_M)
        {
            self.effects.trigger_swing_styled(style);
            let power = self
                .inventory
                .active_item()
                .map_or(1, |k| k.tree_chop_power());
            if let Some((center_pos, sp, rem_hp, trimmed)) =
                self.trees.trim_fallen_tree(ft_idx, power, self.seed)
            {
                let (bark_rgb, leaf_rgb) = crate::tree_harvest::tree_species_colors(sp);
                let max_hp = crate::tree_harvest::FALLEN_BRANCH_MAX_HP;
                let done_hp = max_hp.saturating_sub(rem_hp);
                self.apply_break_progress(done_hp, max_hp, trimmed, "DALLAR");
                if trimmed {
                    self.effects
                        .spawn_layered_burst(hit_pos, leaf_rgb, bark_rgb, 26);
                    self.effects.spawn_break_burst(center_pos, bark_rgb, 14);
                    for _ in 0..2 {
                        self.effects.spawn_drop(
                            ItemKind::Stick,
                            1,
                            hit_pos + glam::DVec3::new(0.0, 0.2, 0.0),
                        );
                    }
                    self.inventory
                        .set_toast("DALLAR KIRPILDI! (GOVDE KALDI)");
                } else {
                    self.effects
                        .spawn_layered_burst(hit_pos, leaf_rgb, bark_rgb, 20);
                    self.effects.spawn_drop(
                        ItemKind::Stick,
                        1,
                        hit_pos + glam::DVec3::new(0.0, 0.2, 0.0),
                    );
                    self.inventory
                        .set_toast(format!("DALLAR KIRPILIYOR [{}/{}]", done_hp, max_hp));
                }
                self.inventory.dirty_gpu = true;
                self.menu_dirty = true;
            }
            return;
        }

        // 4. Öncelik: Dikili ağaç gövdesine ilk vuruş -> gerçek 12.5 cm voksellere dönüştür + ilk yatay kesiği aç! (2.0 m menzil)
        if let Some(hit) = crate::tree_harvest::raycast_tree_trunk(
            eye,
            fwd,
            HARVEST_REACH_M,
            self.cached_flora_anchor,
            &self.cached_base_flora,
            &self.trees.chopped,
        ) {
            let tree_hit_pos = eye + fwd.as_dvec3() * hit.dist as f64;
            self.effects.trigger_swing_styled(style);
            // Statik GPU örneğini gizle, yerine birebir aynı konum/açı/ölçekte 12.5 cm düzenlenebilir vokselleri bas!
            self.trees.chopped.insert(hit.key);
            let kind_idx = hit
                .species_idx
                .saturating_sub(mirugeng_render::flora::SPECIES_TREE_BASE)
                / mirugeng_render::flora::TREE_LOD_COUNT;
            let bite_r = self.tree_bite_radius();
            // Ağacı pişirilmiş kanonik voksel ızgarasından f64 hassasiyetle bas + ilk ısırığı TEK geçişte oy!
            let (stamped, _carved_voxels, stamp_dirty) = self.world.stamp_tree_voxels(
                hit.base_pos,
                hit.yaw,
                hit.scale,
                kind_idx,
                Some((tree_hit_pos, bite_r)),
            );
            self.upload_carved_chunks(&stamp_dirty);
            self.inventory.dirty_gpu = true;
            let (bark_rgb, _) = crate::tree_harvest::tree_species_colors(hit.species_idx);
            self.effects.spawn_layered_burst(
                tree_hit_pos,
                bark_rgb,
                [0.74, 0.58, 0.36],
                6,
            );

            let (severed, rem_slice) = self.world.check_tree_severed(
                &stamped,
                hit.base_pos.y as f32,
                tree_hit_pos.y as f32,
            );
            if let Some((sever_y, floating)) = severed {
                let tree = crate::tree_harvest::ActiveVoxelTree {
                    base_pos: hit.base_pos,
                    scale: hit.scale,
                    species_idx: hit.species_idx,
                    voxels: stamped,
                };
                self.topple_severed_voxel_tree(tree, sever_y, &floating, fwd_xz);
            } else {
                self.trees.register_voxel_tree(
                    hit.base_pos,
                    hit.scale,
                    hit.species_idx,
                    stamped,
                );
                self.inventory
                    .set_toast(format!("YARIK ACILIYOR (KALAN: {})", rem_slice));
            }
            self.menu_dirty = true;
        } else if let Some((sp, inst_idx, prop_center, _)) =
            self.raycast_natural_prop(eye, fwd, HARVEST_REACH_M)
        {
            // 4.5. Öncelik: Doğa objelerini (Kaya, Yatık Kütük, Mantar, Kaktüs) toplama / kırma
            use mirugeng_render::flora::{
                SPECIES_PROP_LOG_BASE, SPECIES_PROP_MUSHROOM_BASE, SPECIES_PROP_ROCK_BASE,
            };
            self.effects.trigger_swing_styled(style);
            let active = self.inventory.active_item();
            let is_rock = (SPECIES_PROP_ROCK_BASE..SPECIES_PROP_MUSHROOM_BASE).contains(&sp);
            let can_mine_stone = can_mine_hard_stone(active, self.inventory.survival_mode);
            if is_rock && !can_mine_stone {
                self.inventory.set_toast(STONE_PICKAXE_REQUIRED_TOAST);
                self.menu_dirty = true;
                return;
            }
            let (prop_mat, prop_lbl) = if sp < SPECIES_PROP_ROCK_BASE {
                (HarvestMaterial::WoodProp, "KAKTUS")
            } else if is_rock {
                (HarvestMaterial::NaturalRock, "KAYA")
            } else if sp < SPECIES_PROP_LOG_BASE {
                (HarvestMaterial::Mushroom, "MANTAR")
            } else {
                (HarvestMaterial::WoodProp, "YATIK KUTUK")
            };
            let hits_needed =
                hits_needed_for_tool(prop_mat, active, self.inventory.survival_mode);
            let key = [
                (prop_center.x * 2.0).round() as i32,
                (prop_center.y * 2.0).round() as i32,
                (prop_center.z * 2.0).round() as i32,
            ];
            let (done, broken) = self.effects.record_break_hit(key, hits_needed);
            self.apply_break_progress(done, hits_needed, broken, prop_lbl);
            if !broken {
                let (snd, rgb) = if is_rock {
                    (crate::audio::SoundId::HitStone, ItemKind::StoneBlock.rgb())
                } else {
                    (crate::audio::SoundId::HitWood, ItemKind::Log.rgb())
                };
                self.audio.play(snd);
                self.effects.spawn_break_burst(prop_center, rgb, 5);
                self.inventory
                    .set_toast(format!("{} [{}/{}]", prop_lbl, done, hits_needed));
                self.menu_dirty = true;
                return;
            }
            let inst = self.cached_base_flora[sp].swap_remove(inst_idx);
            let wx = self.cached_flora_anchor.x + inst.pos_scale[0] as f64;
            let wz = self.cached_flora_anchor.z + inst.pos_scale[2] as f64;
            self.trees
                .chopped
                .insert(crate::tree_harvest::TreeHarvestState::quantize(wx, wz));
            self.flora_static_dirty = true;
            if sp < SPECIES_PROP_ROCK_BASE {
                self.audio.play(crate::audio::SoundId::HitWood);
                self.effects
                    .spawn_break_burst(prop_center, [0.24, 0.54, 0.22], 10);
                if self.inventory.survival_mode {
                    self.effects.spawn_drop(ItemKind::Stick, 2, prop_center);
                }
                self.inventory.set_toast("KAKTUS TOPLANDI (+2 CUBUK)");
            } else if sp < SPECIES_PROP_MUSHROOM_BASE {
                let stone_yield = stone_yield_for_tool(active, true);
                self.audio.play(crate::audio::SoundId::HitStone);
                self.effects
                    .spawn_break_burst(prop_center, ItemKind::StoneBlock.rgb(), 14);
                let mut found_ore = false;
                if self.inventory.survival_mode {
                    self.effects
                        .spawn_drop(ItemKind::StoneBlock, stone_yield, prop_center);
                    let ore_drop = roll_iron_ore_drop(
                        active,
                        key[0],
                        key[1],
                        key[2],
                        prop_center.y,
                        true,
                    );
                    if ore_drop > 0 {
                        self.effects
                            .spawn_drop(ItemKind::IronOre, ore_drop, prop_center);
                        found_ore = true;
                    }
                }
                if found_ore {
                    self.inventory.set_toast(IRON_ORE_FOUND_TOAST);
                } else {
                    self.inventory
                        .set_toast(format!("KAYA KIRILDI (+{} TAS PARCA)", stone_yield));
                }
            } else if sp < SPECIES_PROP_LOG_BASE {
                self.audio.play(crate::audio::SoundId::BlockBreak);
                self.effects
                    .spawn_break_burst(prop_center, [0.85, 0.28, 0.22], 8);
                if self.inventory.survival_mode {
                    self.inventory.vitals.feed(8.0, 2.0);
                    self.inventory.set_toast("MANTAR YENDI (+8 ACLIK)");
                } else {
                    self.inventory.set_toast("MANTAR TOPLANDI");
                }
            } else {
                let (log_yield, stick_yield) = fallen_log_prop_yield_for_tool(active);
                self.audio.play(crate::audio::SoundId::HitWood);
                self.effects
                    .spawn_break_burst(prop_center, ItemKind::Log.rgb(), 12);
                if self.inventory.survival_mode {
                    self.effects.spawn_drop(ItemKind::Log, log_yield, prop_center);
                    self.effects
                        .spawn_drop(ItemKind::Stick, stick_yield, prop_center);
                }
                self.inventory.set_toast(format!(
                    "YATIK KUTUK (+{} KUTUK, +{} CUBUK)",
                    log_yield, stick_yield
                ));
            }
            self.menu_dirty = true;
        } else {
            // 5. Öncelik: Doğal araziyi veya vokselleştirilmiş ağaç gövdesini oyma
            self.try_gather_terrain_resource();
        }
    }

    /// Yarığı tamamen açılıp kopan ağacın yalnızca havada kalan voksellerini kaldırır (kütük/dip yerde kalır!)
    /// ve üst ağacı fiziksel olarak oyuncudan uzağa doğru devirir; yere çarpınca fiziksel kütük + çubuk düşer.
    fn topple_severed_voxel_tree(
        &mut self,
        tree: crate::tree_harvest::ActiveVoxelTree,
        cut_y: f32,
        floating_voxels: &[(i32, i32, i32)],
        fall_dir_xz: glam::Vec2,
    ) {
        let (_, clear_dirty) = self.world.clear_voxels(floating_voxels);
        self.upload_carved_chunks(&clear_dirty);
        let pivot = glam::DVec3::new(tree.base_pos.x, cut_y as f64, tree.base_pos.z);
        self.trees.spawn_falling_tree(
            pivot,
            fall_dir_xz,
            tree.scale,
            tree.species_idx,
            [1.0, 1.0, 1.0],
        );
        self.inventory.dirty_gpu = true;
        self.audio.play(crate::audio::SoundId::TreeFall);
        self.inventory.set_toast("AGAC DEVRILIYOR!");
        self.menu_dirty = true;
    }

    pub(super) fn begin_drag_break(&mut self) {
        let eye = self.player.eye_position_f64();
        let (fwd, _, _) = self.player.basis();
        let reach = if self.inventory.survival_mode {
            8.0
        } else {
            24.0
        };
        if let Some((idx, _, _)) = self.inventory.raycast_objects(eye, fwd, reach) {
            let obj = self.inventory.objects[idx];
            if obj.kind.species_idx() == mirugeng_render::flora::SPECIES_OBJ_CUBE
                && !self.inventory.survival_mode
            {
                self.inventory.drag_break_start = Some(obj.pos);
            } else {
                let style = self.current_swing_style();
                self.effects.trigger_swing_styled(style);
                let active = self.inventory.active_item();
                let block_mat = match obj.kind {
                    ItemKind::StoneBlock
                    | ItemKind::BasaltBlock
                    | ItemKind::SandstoneBlock
                    | ItemKind::Furnace => HarvestMaterial::HardPlacedBlock,
                    ItemKind::WoodBlock | ItemKind::Log | ItemKind::Workbench => {
                        HarvestMaterial::WoodProp
                    }
                    _ => HarvestMaterial::SoftPlacedBlock,
                };
                let hits_needed =
                    hits_needed_for_tool(block_mat, active, self.inventory.survival_mode);
                let key = [
                    (obj.pos.x * 8.0).round() as i32,
                    (obj.pos.y * 8.0).round() as i32,
                    (obj.pos.z * 8.0).round() as i32,
                ];
                let drop_pos =
                    obj.pos + glam::DVec3::new(0.0, obj.half_extents().y.max(0.15) as f64, 0.0);
                let (done, broken) = self.effects.record_break_hit(key, hits_needed);
                self.apply_break_progress(done, hits_needed, broken, obj.kind.short_label());
                if broken {
                    if let Some(removed) = self.inventory.remove(idx) {
                        self.audio.play(crate::audio::SoundId::BlockBreak);
                        self.effects
                            .spawn_break_burst(drop_pos, removed.kind.rgb(), 10);
                        if self.inventory.survival_mode {
                            let refund = removed.piece_cost();
                            self.effects.spawn_drop(removed.kind, refund, drop_pos);
                            self.inventory.set_toast(format!(
                                "{} KIRILDI (+{})",
                                removed.kind.short_label(),
                                refund
                            ));
                        }
                    }
                } else {
                    let hit_snd = if block_mat == HarvestMaterial::HardPlacedBlock {
                        crate::audio::SoundId::HitStone
                    } else {
                        crate::audio::SoundId::HitWood
                    };
                    self.audio.play(hit_snd);
                    self.effects.spawn_break_burst(drop_pos, obj.kind.rgb(), 4);
                    self.inventory.set_toast(format!(
                        "{} KIRILIYOR [{}/{}]",
                        obj.kind.short_label(),
                        done,
                        hits_needed
                    ));
                }
                self.menu_dirty = true;
            }
        } else {
            self.perform_hold_harvest();
        }
    }

    /// Doğal araziye sol tıklandığında ~1.1 m çaplı gerçek voksel küre oyuğu açar,
    /// etkilenen chunk'ları GPU'ya yükler, parçacık patlatır ve fiziksel eşya düşürür.
    fn try_gather_terrain_resource(&mut self) {
        let eye = self.player.eye_position_f64();
        let (fwd, _, _) = self.player.basis();
        let style = self.current_swing_style();
        self.effects.trigger_swing_styled(style);
        let mut t = 0.15f32;
        while t <= 3.6 {
            let p = eye + fwd.as_dvec3() * t as f64;
            if self.world.is_solid_at_f64(p) {
                let drop_pos = p - fwd.as_dvec3() * 0.15 + glam::DVec3::new(0.0, 0.25, 0.0);
                use mirugeng_voxel::material;
                let active = self.inventory.active_item();
                let can_mine_stone = can_mine_hard_stone(active, self.inventory.survival_mode);
                let vx0 = (p.x / 0.125).floor() as i32;
                let vy0 = (p.y / 0.125).floor() as i32;
                let vz0 = (p.z / 0.125).floor() as i32;
                let hit_mat = self.world.get_voxel(vx0, vy0, vz0);
                let is_wood_hit = matches!(
                    hit_mat,
                    material::WOOD
                        | material::BIRCH_WOOD
                        | material::LEAVES
                        | material::BIRCH_LEAVES
                        | material::AUTUMN_LEAVES
                        | material::CHERRY_LEAVES
                );
                let is_hard_rock_hit = matches!(
                    hit_mat,
                    material::STONE
                        | material::MOSS_STONE
                        | material::WET_GRAVEL
                        | material::BASALT
                        | material::VOLCANIC_SAND
                        | material::CRYSTAL
                );
                let is_basalt_or_cliff = matches!(
                    hit_mat,
                    material::BASALT | material::VOLCANIC_SAND | material::CRYSTAL
                );
                // Kıramayacağımız sert taşa elle vurunca parça çıkmasın, yalnızca uyarı göster!
                if is_hard_rock_hit && !can_mine_stone {
                    self.inventory.set_toast(STONE_PICKAXE_REQUIRED_TOAST);
                    self.menu_dirty = true;
                    return;
                }
                let mat_lbl = match hit_mat {
                    material::STONE | material::MOSS_STONE | material::WET_GRAVEL => "TAS",
                    material::BASALT | material::VOLCANIC_SAND => "BAZALT",
                    material::CRYSTAL => "KRISTAL",
                    material::SAND => "KUM",
                    material::SNOW => "KAR",
                    _ => "TOPRAK",
                };
                // Arazi blokları Hayatta Kalma modunda alet kademesine göre kırılır (Tahta=4, Taş=2, Demir=1)
                if !is_wood_hit && self.inventory.survival_mode {
                    let hmat = if is_hard_rock_hit {
                        HarvestMaterial::HardTerrain
                    } else {
                        HarvestMaterial::SoftTerrain
                    };
                    let hits_needed = hits_needed_for_tool(hmat, active, true);
                    let cell_key = [vx0.div_euclid(4), vy0.div_euclid(4), vz0.div_euclid(4)];
                    let (done, broken) = self.effects.record_break_hit(cell_key, hits_needed);
                    self.apply_break_progress(done, hits_needed, broken, mat_lbl);
                    if !broken {
                        let chip_rgb = match hit_mat {
                            material::STONE | material::MOSS_STONE | material::WET_GRAVEL => {
                                ItemKind::StoneBlock.rgb()
                            }
                            material::BASALT | material::VOLCANIC_SAND => {
                                ItemKind::BasaltBlock.rgb()
                            }
                            material::SAND => ItemKind::SandstoneBlock.rgb(),
                            material::SNOW => ItemKind::SnowBlock.rgb(),
                            _ => ItemKind::GrassBlock.rgb(),
                        };
                        self.effects.spawn_break_burst(drop_pos, chip_rgb, 4);
                        let chip_snd = if is_hard_rock_hit {
                            crate::audio::SoundId::HitStone
                        } else {
                            crate::audio::SoundId::HitDirt
                        };
                        self.audio.play(chip_snd);
                        self.inventory.set_toast(format!(
                            "{} KAZILIYOR [{}/{}]",
                            mat_lbl, done, hits_needed
                        ));
                        self.menu_dirty = true;
                        return;
                    }
                }
                let res = if is_wood_hit {
                    let bite_r = self.tree_bite_radius();
                    self.world.carve_sphere_f64(p, bite_r, true)
                } else {
                    let dig_r = match active {
                        Some(ItemKind::IronPickaxe) => 0.68,
                        Some(ItemKind::StonePickaxe) => 0.60,
                        _ => 0.54,
                    };
                    self.world.carve_sphere_f64(p, dig_r, can_mine_stone)
                };
                if res.carved_voxels > 0 {
                    self.upload_carved_chunks(&res.dirty_chunks);
                    let carve_snd = if is_wood_hit {
                        crate::audio::SoundId::HitWood
                    } else if matches!(
                        res.dominant_material,
                        material::STONE
                            | material::MOSS_STONE
                            | material::BASALT
                            | material::WET_GRAVEL
                            | material::CRYSTAL
                    ) {
                        crate::audio::SoundId::HitStone
                    } else {
                        crate::audio::SoundId::BlockBreak
                    };
                    self.audio.play(carve_snd);
                    if is_wood_hit {
                        let bark_rgb = if hit_mat == material::BIRCH_WOOD {
                            [0.82, 0.80, 0.76]
                        } else if hit_mat == material::CHERRY_LEAVES {
                            [0.94, 0.60, 0.74]
                        } else {
                            [0.42, 0.28, 0.16]
                        };
                        self.effects.spawn_layered_burst(
                            drop_pos,
                            bark_rgb,
                            [0.74, 0.58, 0.36],
                            6,
                        );
                    }
                    // Yakındaki vokselleştirilmiş ağacın bağlantısını HER oymada (odun veya dip zemin) 3B BFS ile kontrol et!
                    if let Some(t_idx) = self.trees.find_active_voxel_tree_near(p) {
                        let (severed, rem) = {
                            let tr = &self.trees.active_voxel_trees[t_idx];
                            self.world.check_tree_severed(
                                &tr.voxels,
                                tr.base_pos.y as f32,
                                p.y as f32,
                            )
                        };
                        if let Some((sever_y, floating)) = severed {
                            let collapsed = self.trees.take_active_voxel_tree(t_idx);
                            self.topple_severed_voxel_tree(
                                collapsed,
                                sever_y,
                                &floating,
                                glam::Vec2::new(fwd.x, fwd.z),
                            );
                            if is_wood_hit {
                                return;
                            }
                        } else if is_wood_hit {
                            self.inventory
                                .set_toast(format!("YARIK ACILIYOR (KALAN: {})", rem));
                            self.menu_dirty = true;
                            return;
                        }
                    } else if is_wood_hit {
                        return;
                    }
                    let stone_yield = stone_yield_for_tool(active, false);
                    let (drop_item, drop_count, pri_rgb, sec_rgb) = match res.dominant_material {
                        material::STONE | material::MOSS_STONE | material::WET_GRAVEL => (
                            ItemKind::StoneBlock,
                            stone_yield,
                            ItemKind::StoneBlock.rgb(),
                            [0.34, 0.36, 0.40],
                        ),
                        material::BASALT | material::VOLCANIC_SAND => (
                            ItemKind::BasaltBlock,
                            stone_yield,
                            ItemKind::BasaltBlock.rgb(),
                            [0.16, 0.17, 0.21],
                        ),
                        material::SAND => (
                            ItemKind::SandstoneBlock,
                            1,
                            ItemKind::SandstoneBlock.rgb(),
                            [0.72, 0.62, 0.38],
                        ),
                        material::SNOW => (
                            ItemKind::SnowBlock,
                            1,
                            ItemKind::SnowBlock.rgb(),
                            [0.76, 0.86, 0.96],
                        ),
                        material::CRYSTAL => (
                            ItemKind::CoolLightBlock,
                            1,
                            ItemKind::CoolLightBlock.rgb(),
                            [0.65, 0.95, 1.0],
                        ),
                        _ => (
                            ItemKind::GrassBlock,
                            1,
                            ItemKind::GrassBlock.rgb(),
                            [0.38, 0.25, 0.14],
                        ),
                    };
                    self.effects
                        .spawn_layered_burst(drop_pos, pri_rgb, sec_rgb, 14);
                    if self.inventory.survival_mode {
                        for _ in 0..drop_count {
                            self.effects.spawn_drop(drop_item, 1, drop_pos);
                        }
                        // Taş/Bazalt kazarken Taş/Demir Kazma ile deterministik Demir Cevheri düşer!
                        if is_hard_rock_hit {
                            let ore_drop = roll_iron_ore_drop(
                                active,
                                vx0,
                                vy0,
                                vz0,
                                p.y,
                                is_basalt_or_cliff,
                            );
                            if ore_drop > 0 {
                                self.effects.spawn_drop(ItemKind::IronOre, ore_drop, drop_pos);
                                self.inventory.set_toast(IRON_ORE_FOUND_TOAST);
                            }
                        }
                    }
                    // Altındaki zemin oyulan çiçek, mantar, çimen ve çalılar havada kalmasın -> sökülüp eşya düşsün!
                    let anchor = self.cached_flora_anchor;
                    let ground_flora_species = [
                        mirugeng_render::flora::SPECIES_GRASS,
                        mirugeng_render::flora::SPECIES_FLOWER,
                        mirugeng_render::flora::SPECIES_BUSH,
                        mirugeng_render::flora::SPECIES_OAK,
                        mirugeng_render::flora::SPECIES_TULIP_CLUSTER,
                    ];
                    let mut uprooted_any = false;
                    let mut uprooted_drops: Vec<(ItemKind, glam::DVec3, [f32; 3])> = Vec::new();
                    for sp in ground_flora_species {
                        let list = &mut self.cached_base_flora[sp];
                        let mut i = 0;
                        while i < list.len() {
                            let inst = list[i];
                            let wx = anchor.x + inst.pos_scale[0] as f64;
                            let wy = anchor.y + inst.pos_scale[1] as f64;
                            let wz = anchor.z + inst.pos_scale[2] as f64;
                            let dx = wx - p.x;
                            let dz = wz - p.z;
                            if dx * dx + dz * dz <= 0.95 * 0.95
                                && (wy - p.y).abs() <= 1.25
                                && !self.world.is_solid_at_f64(glam::DVec3::new(
                                    wx,
                                    wy - 0.08,
                                    wz,
                                ))
                            {
                                list.swap_remove(i);
                                uprooted_any = true;
                                if sp != mirugeng_render::flora::SPECIES_GRASS {
                                    let drop_k = if sp == mirugeng_render::flora::SPECIES_BUSH
                                        || sp == mirugeng_render::flora::SPECIES_OAK
                                    {
                                        ItemKind::Stick
                                    } else {
                                        ItemKind::GrassBlock
                                    };
                                    uprooted_drops.push((
                                        drop_k,
                                        glam::DVec3::new(wx, wy + 0.15, wz),
                                        [
                                            inst.rot_color[1].clamp(0.1, 1.0),
                                            inst.rot_color[2].clamp(0.1, 1.0),
                                            inst.rot_color[3].clamp(0.1, 1.0),
                                        ],
                                    ));
                                }
                            } else {
                                i += 1;
                            }
                        }
                    }
                    if uprooted_any {
                        self.inventory.dirty_gpu = true;
                        for (dk, dpos, drgb) in uprooted_drops {
                            self.effects.spawn_break_burst(dpos, drgb, 4);
                            if self.inventory.survival_mode {
                                self.effects.spawn_drop(dk, 1, dpos);
                            }
                        }
                    }
                } else if res.hit_hard_rock {
                    self.inventory.set_toast(STONE_PICKAXE_REQUIRED_TOAST);
                }
                self.menu_dirty = true;
                return;
            }
            t += 0.04;
        }
    }

    pub(super) fn finish_drag_break(&mut self) {
        let Some(start) = self.inventory.drag_break_start.take() else {
            return;
        };
        let eye = self.player.eye_position_f64();
        let (fwd, _, _) = self.player.basis();
        let end = self
            .inventory
            .raycast_objects(eye, fwd, 24.0)
            .map(|(idx, _, _)| self.inventory.objects[idx].pos)
            .unwrap_or(start);
        let step = self.inventory.build_scale() as f64;
        let max_span = if step <= 0.25 { 16 } else { 12 };
        let (center, he, _) =
            crate::inventory::InventoryState::compute_drag_cells(start, end, step, max_span);
        let eps = 0.02f64;
        let bmin = glam::DVec3::new(
            center.x - he.x as f64 - eps,
            center.y - he.y as f64 - eps,
            center.z - he.z as f64 - eps,
        );
        let bmax = glam::DVec3::new(
            center.x + he.x as f64 + eps,
            center.y + he.y as f64 + eps,
            center.z + he.z as f64 + eps,
        );
        let mut broken = Vec::new();
        for obj in &self.inventory.objects {
            let ohe = obj.half_extents();
            let c = glam::DVec3::new(obj.pos.x, obj.pos.y + ohe.y as f64, obj.pos.z);
            if c.x >= bmin.x
                && c.x <= bmax.x
                && c.y >= bmin.y
                && c.y <= bmax.y
                && c.z >= bmin.z
                && c.z <= bmax.z
            {
                broken.push((obj.kind, c, obj.piece_cost()));
            }
        }
        let was_survival = self.inventory.survival_mode;
        self.inventory.survival_mode = false;
        let removed = self.inventory.remove_in_box(center, he);
        self.inventory.survival_mode = was_survival;
        if removed > 0 {
            self.effects.trigger_swing();
            let burst_per = if broken.len() <= 3 { 12 } else { 4 };
            let bulk = broken.len() > 4;
            let mut grouped: Vec<(crate::inventory::ItemKind, u32, glam::DVec3)> = Vec::new();
            for (idx, (kind, pos, qty)) in broken.into_iter().enumerate() {
                if idx < 14 {
                    self.effects.spawn_break_burst(pos, kind.rgb(), burst_per);
                }
                if was_survival {
                    if bulk {
                        if let Some(entry) = grouped.iter_mut().find(|(k, _, _)| *k == kind) {
                            entry.1 += qty;
                            entry.2 += pos * qty as f64;
                        } else {
                            grouped.push((kind, qty, pos * qty as f64));
                        }
                    } else {
                        self.effects.spawn_drop(kind, qty, pos);
                    }
                }
            }
            for (kind, count, sum_pos) in grouped {
                self.effects
                    .spawn_drop(kind, count, sum_pos / count as f64);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_tool_tier_hits_needed_progression() {
        // Yaratıcı modda her şey tek vuruş
        assert_eq!(
            hits_needed_for_tool(HarvestMaterial::HardTerrain, None, false),
            1
        );
        // Mantar elle tek vuruşta toplanır; toprak/kum elle kolay (2), taş/demir aletle 1
        assert_eq!(
            hits_needed_for_tool(HarvestMaterial::Mushroom, None, true),
            1
        );
        assert_eq!(
            hits_needed_for_tool(HarvestMaterial::SoftTerrain, None, true),
            2
        );
        assert_eq!(
            hits_needed_for_tool(HarvestMaterial::SoftTerrain, Some(ItemKind::StonePickaxe), true),
            1
        );

        // Odun kademe ilerlemesi: El(4) > Tahta Balta(3) > Taş Balta(2) > Demir Balta(1)
        let wood_hand = hits_needed_for_tool(HarvestMaterial::WoodProp, None, true);
        let wood_wood = hits_needed_for_tool(HarvestMaterial::WoodProp, Some(ItemKind::WoodAxe), true);
        let wood_stone =
            hits_needed_for_tool(HarvestMaterial::WoodProp, Some(ItemKind::StoneAxe), true);
        let wood_iron = hits_needed_for_tool(HarvestMaterial::WoodProp, Some(ItemKind::IronAxe), true);
        assert!(wood_hand > wood_wood && wood_wood > wood_stone && wood_stone > wood_iron);
        assert_eq!((wood_hand, wood_wood, wood_stone, wood_iron), (4, 3, 2, 1));

        // Sert taş arazi kademe ilerlemesi: Tahta Kazma(4) > Taş Kazma(2) > Demir Kazma(1)
        let rock_wood =
            hits_needed_for_tool(HarvestMaterial::HardTerrain, Some(ItemKind::WoodPickaxe), true);
        let rock_stone =
            hits_needed_for_tool(HarvestMaterial::HardTerrain, Some(ItemKind::StonePickaxe), true);
        let rock_iron =
            hits_needed_for_tool(HarvestMaterial::HardTerrain, Some(ItemKind::IronPickaxe), true);
        assert!(rock_wood > rock_stone && rock_stone > rock_iron);
        assert_eq!((rock_wood, rock_stone, rock_iron), (4, 2, 1));

        // Doğal kaya & yerleştirilen taş blok kademe ilerlemesi: El(4) > Tahta(3) > Taş(2) > Demir(1)
        for mat in [HarvestMaterial::NaturalRock, HarvestMaterial::HardPlacedBlock] {
            let h0 = hits_needed_for_tool(mat, None, true);
            let h1 = hits_needed_for_tool(mat, Some(ItemKind::WoodPickaxe), true);
            let h2 = hits_needed_for_tool(mat, Some(ItemKind::StonePickaxe), true);
            let h3 = hits_needed_for_tool(mat, Some(ItemKind::IronPickaxe), true);
            assert_eq!((h0, h1, h2, h3), (4, 3, 2, 1));
        }
    }

    #[test]
    fn test_stone_mining_hand_gate_and_yield_scaling() {
        // Hayatta kalmada el/çubuk/balta ile sert taş kazılamaz; kazmalar kazabilir
        assert!(!can_mine_hard_stone(None, true));
        assert!(!can_mine_hard_stone(Some(ItemKind::Stick), true));
        assert!(!can_mine_hard_stone(Some(ItemKind::IronAxe), true));
        assert!(can_mine_hard_stone(Some(ItemKind::WoodPickaxe), true));
        assert!(can_mine_hard_stone(Some(ItemKind::StonePickaxe), true));
        assert!(can_mine_hard_stone(Some(ItemKind::IronPickaxe), true));
        // Yaratıcı modda elle de kazılabilir
        assert!(can_mine_hard_stone(None, false));
        assert_eq!(STONE_PICKAXE_REQUIRED_TOAST, "TAS KAZMAK ICIN KAZMA GEREKLI!");
        assert_eq!(IRON_ORE_FOUND_TOAST, "+1 DEMIR CEVHERI BULUNDU!");

        // Taş ve odun verimleri üst kademe aletlerle artmalı
        assert!(
            stone_yield_for_tool(Some(ItemKind::IronPickaxe), true)
                > stone_yield_for_tool(Some(ItemKind::StonePickaxe), true)
        );
        assert!(
            stone_yield_for_tool(Some(ItemKind::StonePickaxe), true)
                > stone_yield_for_tool(Some(ItemKind::WoodPickaxe), true)
        );
        assert!(
            stone_yield_for_tool(Some(ItemKind::IronPickaxe), false)
                > stone_yield_for_tool(Some(ItemKind::StonePickaxe), false)
        );
        assert!(
            rolling_log_yield_for_tool(Some(ItemKind::IronAxe))
                > rolling_log_yield_for_tool(Some(ItemKind::StoneAxe))
        );
        assert!(
            fallen_log_prop_yield_for_tool(Some(ItemKind::IronAxe)).1
                > fallen_log_prop_yield_for_tool(Some(ItemKind::WoodAxe)).1
        );
    }

    #[test]
    fn test_iron_ore_drop_deterministic_and_tier_depth_scaled() {
        let mut wood_total = 0u32;
        let mut stone_surface = 0u32;
        let mut stone_deep = 0u32;
        let mut iron_surface = 0u32;
        let mut iron_deep = 0u32;

        for x in 0..200 {
            wood_total += roll_iron_ore_drop(Some(ItemKind::WoodPickaxe), x, 10, -x, 40.0, true);
            stone_surface +=
                roll_iron_ore_drop(Some(ItemKind::StonePickaxe), x, 10, -x, 65.0, false);
            stone_deep += roll_iron_ore_drop(Some(ItemKind::StonePickaxe), x, 10, -x, 42.0, true);
            iron_surface +=
                roll_iron_ore_drop(Some(ItemKind::IronPickaxe), x, 10, -x, 65.0, false);
            iron_deep += roll_iron_ore_drop(Some(ItemKind::IronPickaxe), x, 10, -x, 42.0, true);
        }

        // Tahta kazma ile demir cevheri çıkmaz
        assert_eq!(wood_total, 0);
        // Deterministik: aynı koordinatta tekrar çağrı aynı sonucu verir
        assert_eq!(
            roll_iron_ore_drop(Some(ItemKind::IronPickaxe), 17, 10, -17, 42.0, true),
            roll_iron_ore_drop(Some(ItemKind::IronPickaxe), 17, 10, -17, 42.0, true)
        );
        // Demir kazma Taş kazmadan, derin/falez taş da yüzey taşından daha yüksek verim vermeli
        assert!(stone_surface > 0);
        assert!(stone_deep > stone_surface);
        assert!(iron_surface > stone_surface);
        assert!(iron_deep > iron_surface);
        assert!(iron_deep > stone_deep);
    }

    #[test]
    fn test_compute_break_progress_bounds_and_reset_on_break() {
        assert_eq!(compute_break_progress(1, 4, false, "TAS"), (0.25, Some("TAS")));
        assert_eq!(compute_break_progress(2, 4, false, "TAS"), (0.5, Some("TAS")));
        assert_eq!(compute_break_progress(4, 4, true, "TAS"), (0.0, None));
        assert_eq!(compute_break_progress(1, 1, false, "MANTAR"), (0.0, None));
    }
}
