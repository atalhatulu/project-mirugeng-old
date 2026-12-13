//! Envanter, zanaat ve arayüz birim testleri.

use glam::{DVec3, Vec3};
use mirugeng_render::{DebugHudCanvas, HUD_HEIGHT, HUD_ICON_WOOD, HUD_WIDTH};

use super::icons::draw_item_icon;
use super::state::DragSource;
use super::vitals::SurvivalVitals;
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

    // Varsayılan inşa ölçeği 25 cm mikro-voksel olmalı ve kg ağırlık hesabı tutarlı olmalı
    assert!((inv.build_scale() - 0.25).abs() < 1e-4);
    assert!(inv.total_weight_kg() > 0.0);
    assert_eq!(ItemKind::StoneBlock.piece_cost_for_scale(0.125), 1);
    assert_eq!(ItemKind::StoneBlock.piece_cost_for_scale(0.25), 1);
    assert_eq!(ItemKind::StoneBlock.piece_cost_for_scale(0.50), 2);
    assert_eq!(ItemKind::StoneBlock.piece_cost_for_scale(1.0), 4);

    // Yerleştir + kır -> ölçeğe göre tüketilen parça kadar iade edildiğini doğrula (25 cm = 1 parça)
    let cost_25 = ItemKind::StoneBlock.piece_cost_for_scale(0.25);
    assert!(inv.consume_item(ItemKind::StoneBlock, cost_25));
    inv.place(ItemKind::StoneBlock, DVec3::new(0.5, 70.0, 0.5), 0.0, 0.25);
    let after_place = inv.count_of(ItemKind::StoneBlock);
    let removed = inv.remove_in_box(DVec3::new(0.5, 70.2, 0.5), Vec3::splat(0.6));
    assert_eq!(removed, 1);
    assert_eq!(inv.count_of(ItemKind::StoneBlock), after_place + cost_25);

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

#[test]
fn test_recipe_book_direct_craft_workbench_gating_and_missing_materials() {
    let mut inv = InventoryState::new();
    // 1. Malzeme yokken doğrudan tarif tıklama -> eksik malzeme toasty ile reddedilmeli
    assert!(!inv.can_craft(0)); // 1 KUTUK -> 4 AHSAP
    assert!(!inv.click_recipe_row(0));
    let toast = inv.active_toast().expect("Eksik malzeme toasty olmali");
    assert!(
        toast.contains("EKSIK:") && toast.contains("KUTUK"),
        "Beklenmeyen toast: {toast}"
    );

    // 2. Kütük ekleyip tepsi boşken doğrudan Tarif Kitabından Ahşap üret
    inv.add_item(ItemKind::Log, 2);
    assert!(inv.craft_tray.iter().all(|s| s.is_none()));
    assert!(inv.can_craft(0));
    assert!(inv.click_recipe_row(0));
    assert_eq!(inv.count_of(ItemKind::Log), 1);
    assert_eq!(inv.count_of(ItemKind::WoodBlock), 4);
    assert!(inv
        .active_toast()
        .is_some_and(|t| t.contains("URETILDI:") && t.contains("AHSAP")));

    // 3. Çalışma Masası kilidi: WoodAxe (tarif 2: 3 AHSAP + 2 CUBUK, requires_workbench = true)
    inv.add_item(ItemKind::Stick, 2);
    assert!(!inv.using_workbench);
    assert!(
        !inv.can_craft(2),
        "Calisma masasi kapaliyken can_craft(2) false donmeli"
    );
    assert!(!inv.click_recipe_row(2));
    assert_eq!(inv.active_toast(), Some("CALISMA MASASI GEREKLI!"));
    assert_eq!(inv.count_of(ItemKind::WoodAxe), 0);

    // Çalışma masası açılınca aynı tarif üretilebilmeli
    inv.using_workbench = true;
    assert!(inv.can_craft(2));
    assert!(inv.click_recipe_row(2));
    assert_eq!(inv.count_of(ItemKind::WoodAxe), 1);
    assert_eq!(inv.count_of(ItemKind::WoodBlock), 1);
    assert_eq!(inv.count_of(ItemKind::Stick), 0);
}

#[test]
fn test_recipe_book_paging_hit_test_and_overlay_render() {
    let mut inv = InventoryState::new();
    assert_eq!(InventoryState::recipe_page_count(), 3);
    assert_eq!(inv.recipe_page, 0);
    assert_eq!(inv.visible_recipe_range(), 0..6);

    // Sayfa 0'da prev sınırda kalmalı
    inv.prev_recipe_page();
    assert_eq!(inv.recipe_page, 0);

    // Hit-test ile '>' ve '<' butonlarını doğrula
    assert_eq!(
        inventory_hit_test(485.0, 219.0, HUD_WIDTH as u32, HUD_HEIGHT as u32, true),
        Some(InventoryHit::RecipeNextPage)
    );
    assert_eq!(
        inventory_hit_test(434.0, 219.0, HUD_WIDTH as u32, HUD_HEIGHT as u32, true),
        Some(InventoryHit::RecipePrevPage)
    );

    inv.begin_ui_drag(InventoryHit::RecipeNextPage);
    assert_eq!(inv.recipe_page, 1);
    assert_eq!(inv.visible_recipe_range(), 6..12);

    inv.begin_ui_drag(InventoryHit::RecipeNextPage);
    assert_eq!(inv.recipe_page, 2);
    assert_eq!(inv.visible_recipe_range(), 12..16);

    // Son sayfada next sınırda kalmalı
    inv.next_recipe_page();
    assert_eq!(inv.recipe_page, 2);
    assert_eq!(inv.recipe_index_for_row(0), Some(12)); // Workbench
    assert_eq!(inv.recipe_index_for_row(3), Some(15)); // IronPickaxe
    assert_eq!(inv.recipe_index_for_row(4), None);

    // Sayfa 2, satır 0 (Çalışma Masası: 4 AHSAP -> 1 MASA) doğrudan üretim testi
    inv.add_item(ItemKind::WoodBlock, 4);
    assert!(inv.click_recipe_row(0));
    assert_eq!(inv.count_of(ItemKind::Workbench), 1);
    assert_eq!(inv.count_of(ItemKind::WoodBlock), 0);

    // Tepsi boşken bile overlay tüm görünür tarifleri ve yeşil vurguyu çizmeli
    inv.begin_ui_drag(InventoryHit::RecipePrevPage);
    assert_eq!(inv.recipe_page, 1);
    inv.begin_ui_drag(InventoryHit::RecipePrevPage);
    assert_eq!(inv.recipe_page, 0);
    inv.add_item(ItemKind::Log, 1);

    let mut canvas = DebugHudCanvas::new();
    draw_inventory_overlay(&mut canvas, &inv);
    assert!(
        canvas.as_bytes().iter().any(|&p| p == mirugeng_render::HUD_GREEN),
        "Uretilebilir tarif satiri yesil vurgu icermeli"
    );
}

#[test]
fn test_break_progress_state_and_hotbar_bar_render() {
    let mut inv = InventoryState::new();
    assert_eq!(inv.break_progress, 0.0);
    assert_eq!(inv.break_target_label, None);

    inv.set_break_progress(0.62, Some("TAS BLOK"));
    assert!((inv.break_progress - 0.62).abs() < 1e-6);
    assert_eq!(inv.break_target_label.as_deref(), Some("TAS BLOK"));

    // Hotbar şeridi üstünde (satır 381..396) kırılma barı çizilmeli
    let mut canvas = DebugHudCanvas::new();
    draw_hotbar_strip(&mut canvas, &inv);
    let bar_slice = &canvas.as_bytes()[381 * HUD_WIDTH..396 * HUD_WIDTH];
    assert!(
        bar_slice.iter().any(|&p| p == mirugeng_render::HUD_GOLD),
        "Kirilma ilerleme cubugu 381..396 satirlarinda cizilmeli"
    );

    // Sınır aşımı [0.0, 1.0] aralığına sıkıştırılmalı; 0.0 etiketi temizlemeli
    inv.set_break_progress(1.8, Some("AGAC"));
    assert_eq!(inv.break_progress, 1.0);
    inv.set_break_progress(0.0, Some("AGAC"));
    assert_eq!(inv.break_progress, 0.0);
    assert_eq!(inv.break_target_label, None);

    // Yeni dünya sıfırlaması break_progress ve recipe_page'i temizlemeli
    inv.set_break_progress(0.4, Some("KAYA"));
    inv.next_recipe_page();
    inv.reset_for_new_world();
    assert_eq!(inv.break_progress, 0.0);
    assert_eq!(inv.break_target_label, None);
    assert_eq!(inv.recipe_page, 0);
}
