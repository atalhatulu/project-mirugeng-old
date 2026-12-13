    use super::*;

    fn empty_flora() -> [Vec<FloraInstance>; FLORA_SPECIES_COUNT] {
        std::array::from_fn(|_| Vec::new())
    }

    #[test]
    fn test_tree_raycast_chop_and_filter() {
        let mut flora = empty_flora();
        let anchor = DVec3::new(100.0, 0.0, 200.0);
        flora[SPECIES_TREE_BASE].push(FloraInstance {
            pos_scale: [4.0, 10.0, 0.0, 1.0],
            rot_color: [0.0, 1.0, 1.0, 1.0],
        });
        flora[SPECIES_TREE_BASE + 1].push(FloraInstance {
            pos_scale: [0.0, 10.0, 5.0, 1.0],
            rot_color: [0.0, 1.0, 1.0, 1.0],
        });

        let mut state = TreeHarvestState::new();
        let origin = DVec3::new(100.0, 11.7, 200.0);

        let hit = raycast_tree_trunk(origin, Vec3::X, 6.5, anchor, &flora, &state.chopped)
            .expect("ilk agaca isabet etmeli");
        assert_eq!(hit.key, (104, 200));
        assert_eq!(hit.species_idx, SPECIES_TREE_BASE);
        assert!(hit.dist > 3.4 && hit.dist < 3.85);

        assert_eq!(state.hit_tree(hit.key, 1), (1, false));
        assert_eq!(state.hit_tree(hit.key, 1), (2, false));
        assert_eq!(state.hit_tree(hit.key, 1), (3, false));
        assert_eq!(state.hit_tree(hit.key, 1), (4, true));
        assert!(state.is_chopped(104.0, 200.0));
        assert!(raycast_tree_trunk(origin, Vec3::X, 6.5, anchor, &flora, &state.chopped).is_none());

        let hit2 = raycast_tree_trunk(origin, Vec3::Z, 6.5, anchor, &flora, &state.chopped)
            .expect("ikinci agaca isabet etmeli");
        assert_eq!(hit2.key, (100, 205));
        assert_eq!(state.hit_tree(hit2.key, 2), (2, false));
        assert_eq!(state.hit_tree(hit2.key, 2), (4, true));
        assert!(state.is_chopped(100.0, 205.0));
    }

    #[test]
    fn test_whole_tree_fall_branch_trim_and_rolling_log() {
        let mut state = TreeHarvestState::new();
        let base = DVec3::new(10.0, 5.0, 10.0);
        state.spawn_falling_tree(base, Vec2::X, 1.0, SPECIES_TREE_BASE + 1, [1.0, 1.0, 1.0]);
        assert!(state.has_active_motion());
        // LOD 0 slotuna yuvarlanmalı
        assert_eq!(state.falling[0].species_idx, SPECIES_TREE_BASE);

        // Devrilme tamamlanana kadar ilerlet (~0.85 s) -> yere çarpınca 4 kütük + 2 çubuk noktası üretmeli
        let mut total_impacts = 0;
        for _ in 0..20 {
            total_impacts += state.update_physics(0.06, DVec3::ZERO, 42).len();
        }
        assert_eq!(total_impacts, 6);
        assert!(state.falling.is_empty());
    }
