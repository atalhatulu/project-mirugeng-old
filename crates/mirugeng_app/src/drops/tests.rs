    use super::*;
    use mirugeng_voxel::DEFAULT_WORLD_SEED;

    #[test]
    fn test_world_drop_gravity_settle_and_magnetic_pickup_into_inventory() {
        let mut fx = WorldEffects::new();
        let mut inv = InventoryState::new();
        let seed = DEFAULT_WORLD_SEED;
        let gx = 16.0f64;
        let gz = -12.0f64;
        let ground_y = sample_landscape_height_m(gx as f32, gz as f32, seed) as f64;
        let before_logs = inv.counts[ItemKind::Log.index()];

        fx.spawn_drop(ItemKind::Log, 3, DVec3::new(gx, ground_y + 2.4, gz));
        assert_eq!(fx.drops.len(), 1);
        let initial_yaw = fx.drops[0].yaw;

        // Oyuncu uzaktayken yerçekimiyle `ground_y + 0.18` seviyesine inmeli ve dönmeli
        let far_player = DVec3::new(gx + 60.0, ground_y + 0.9, gz + 60.0);
        for _ in 0..80 {
            assert!(!fx.update(0.025, far_player, false, false, seed, &mut inv));
        }
        assert_eq!(fx.drops.len(), 1);
        let landed = fx.drops[0];
        let expected_y = sample_landscape_height_m(landed.pos.x as f32, landed.pos.z as f32, seed)
            as f64
            + DROP_GROUND_OFFSET;
        assert!(
            (landed.pos.y - expected_y).abs() < 0.05,
            "esya zemine (+0.18) inmis olmali: pos.y={} expected={}",
            landed.pos.y,
            expected_y
        );
        assert!(
            (landed.yaw - initial_yaw).abs() > 0.1,
            "yerdeki esya donuyor olmali"
        );

        // Oyuncu 2.2 m uzaktayken eşya yerde kalmalı, hemen envantere çekilmemeli
        let mid_player = DVec3::new(landed.pos.x + 2.2, expected_y + 0.5, landed.pos.z);
        for _ in 0..10 {
            assert!(!fx.update(0.025, mid_player, true, false, seed, &mut inv));
        }
        assert_eq!(fx.drops.len(), 1);

        // Oyuncu 0.95 m yakınına (üstüne) yürüdüğünde envantere toplanmalı
        let near_player = DVec3::new(landed.pos.x + 0.95, expected_y + 0.4, landed.pos.z);
        let mut collected = false;
        for _ in 0..45 {
            if fx.update(0.025, near_player, true, false, seed, &mut inv) {
                collected = true;
            }
        }
        assert!(collected, "esya uzerine yuruyunce toplanmali");
        assert!(fx.drops.is_empty(), "toplanan esya listeden silinmeli");
        assert_eq!(inv.counts[ItemKind::Log.index()], before_logs + 3);
    }

    #[test]
    fn test_break_particles_spawn_and_expire() {
        let mut fx = WorldEffects::new();
        let mut inv = InventoryState::new();
        let seed = DEFAULT_WORLD_SEED;
        let origin = DVec3::new(0.0, 80.0, 0.0);

        fx.spawn_break_burst(origin, [0.42, 0.26, 0.14], 12);
        assert_eq!(fx.particles.len(), 12);
        for p in &fx.particles {
            assert!((0.85..=1.45).contains(&p.max_age));
        }

        for _ in 0..70 {
            fx.update(0.025, origin, false, false, seed, &mut inv);
        }
        assert!(
            fx.particles.is_empty(),
            "tum kirilma parcaciklari 1.45 sn sonunda silinmeli"
        );
    }

    #[test]
    fn test_grab_carry_and_throw_drop() {
        let mut fx = WorldEffects::new();
        let mut inv = InventoryState::new();
        let seed = DEFAULT_WORLD_SEED;
        let eye = DVec3::new(0.0, 80.0, 0.0);
        fx.spawn_drop(ItemKind::Log, 1, DVec3::new(0.0, 79.0, 2.0));
        assert!(fx.grab_drop(0).is_some());
        assert!(fx.is_holding_grab());

        // Taşırken kamera önündeki hedefe yaylanarak yaklaşmalı ve envantere çekilmemeli
        for _ in 0..25 {
            fx.update_grab(0.025, eye, Vec3::Z, seed);
            assert!(!fx.update(0.025, eye, false, false, seed, &mut inv));
        }
        assert_eq!(fx.drops.len(), 1);
        assert!(fx.drops[0].pos.z > 1.8);

        // Sol tıkla fırlatınca güçlü ileri hız kazanmalı
        assert_eq!(fx.throw_grab(Vec3::Z, 13.5), Some(ItemKind::Log));
        assert!(!fx.is_holding_grab());
        assert!(fx.drops[0].vel.z > 12.0);
        assert!(fx.drops[0].vel.y > 2.0);
    }

    #[test]
    fn test_nearby_same_kind_drops_merge_into_stack() {
        let mut fx = WorldEffects::new();
        let mut inv = InventoryState::new();
        let seed = DEFAULT_WORLD_SEED;
        let far_player = DVec3::new(80.0, 90.0, 80.0);
        fx.spawn_drop(ItemKind::Log, 1, DVec3::new(0.0, 80.0, 0.0));
        fx.spawn_drop(ItemKind::Log, 2, DVec3::new(0.6, 80.0, 0.2));
        fx.spawn_drop(ItemKind::Stick, 1, DVec3::new(0.3, 80.0, 0.0));
        for _ in 0..25 {
            fx.update(0.025, far_player, false, false, seed, &mut inv);
        }
        let log_drops: Vec<_> = fx.drops.iter().filter(|d| d.kind == ItemKind::Log).collect();
        let stick_drops: Vec<_> = fx.drops.iter().filter(|d| d.kind == ItemKind::Stick).collect();
        assert_eq!(log_drops.len(), 1, "yakin ayni tur esyalar birlesmeli");
        assert_eq!(log_drops[0].count, 3);
        assert_eq!(stick_drops.len(), 1, "farkli tur esya birlesmemeli");
    }

    #[test]
    fn test_viewmodel_swing_progress_and_flora_instances() {
        let mut fx = WorldEffects::new();
        let mut inv = InventoryState::new();
        let seed = DEFAULT_WORLD_SEED;
        let origin = DVec3::new(0.0, 80.0, 0.0);

        fx.trigger_swing();
        fx.update(SWING_DURATION * 0.20, origin, true, true, seed, &mut inv);
        fx.update(SWING_DURATION * 0.20, origin, true, true, seed, &mut inv);
        assert!(
            (fx.viewmodel.swing_t - 0.40).abs() < 0.02,
            "swing_t darbe fazinda ~0.40 olmali, gelen {}",
            fx.viewmodel.swing_t
        );
        assert!(
            fx.viewmodel.swing_arc() > 0.70,
            "swing_arc darbe aninda yuksek olmali"
        );
        // 3 faz ve Euler paketleme doğrulaması
        let (wu, st, rc) = swing_phases(0.11);
        assert!(wu > 0.8 && st == 0.0 && rc == 0.0);
        let packed = pack_vm_euler(-0.22, 0.66, -0.14);
        assert!(packed.is_finite());
        assert_eq!(packed.to_bits() & 0xF000_0000, 0x2000_0000);

        let mut lists: [Vec<FloraInstance>; FLORA_SPECIES_COUNT] =
            std::array::from_fn(|_| Vec::new());
        fx.spawn_break_burst(origin, [0.6, 0.6, 0.6], 3);
        fx.spawn_drop(ItemKind::StonePickaxe, 1, origin);
        fx.append_flora_instances(DVec3::ZERO, Some(ItemKind::StoneAxe), true, &mut lists);
        assert_eq!(lists[SPECIES_VM_HAND].len(), 1);
        assert!(lists[SPECIES_VM_HAND][0].pos_scale[3] < -10.0);
        assert_eq!(lists[SPECIES_VM_AXE].len(), 1);
        assert!(lists[SPECIES_VM_AXE][0].pos_scale[3] < -10.0);
        assert_eq!(lists[SPECIES_VM_PICKAXE].len(), 1);
        assert_eq!(lists[SPECIES_PARTICLE_CUBE].len(), 3);

        // Süre sonunda sallanma ve equip_t sıfırlanmalı/tamamlanmalı
        for _ in 0..25 {
            fx.update(0.025, origin, false, false, seed, &mut inv);
        }
        assert_eq!(fx.viewmodel.swing_t, 0.0);
        assert_eq!(fx.viewmodel.swing_arc(), 0.0);
        assert!((fx.viewmodel.equip_t - 1.0).abs() < 1e-4);
    }
