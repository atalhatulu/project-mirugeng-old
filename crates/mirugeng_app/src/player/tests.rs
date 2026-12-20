    use super::*;

    #[test]
    fn test_head_bob_landing_dip_and_water_entry() {
        let mut p = PlayerController::new(Vec3::new(0.0, 70.0, 0.0), Vec3::new(10.0, 70.0, 0.0));
        let mut keys = HashSet::new();
        let flat_ground = |pos: Vec3| pos.y < 70.0;
        let no_water = |_pos: Vec3| false;

        // Settle onto ground
        for _ in 0..15 {
            p.update_with_queries(1.0 / 60.0, &keys, flat_ground, no_water);
        }
        assert!(p.grounded);
        let rest_eye_y = p.eye_position().y;

        // Walk forward -> head bob should become non-zero
        keys.insert(KeyCode::KeyW);
        let mut max_delta = 0.0f32;
        for _ in 0..30 {
            p.update_with_queries(1.0 / 60.0, &keys, flat_ground, no_water);
            max_delta = max_delta.max((p.eye_position().y - rest_eye_y).abs());
        }
        assert!(max_delta > 0.005, "expected walking head-bob, got {max_delta}");

        // Fall from height -> landing dip should be negative on impact
        keys.clear();
        p.feet_pos.y = 78.0;
        p.grounded = false;
        p.was_grounded = false;
        p.vel_y = -10.0;
        for _ in 0..80 {
            p.update_with_queries(1.0 / 60.0, &keys, flat_ground, no_water);
            if p.grounded {
                break;
            }
        }
        assert!(p.grounded);
        assert!(p.landing_dip < -0.02, "expected landing dip, got {}", p.landing_dip);

        // Water entry -> splash timer & velocity damping
        p.feet_pos.y = 66.0;
        p.grounded = false;
        p.vel_y = -8.0;
        let deep_water = |pos: Vec3| pos.y < 64.0;
        for _ in 0..30 {
            p.update_with_queries(1.0 / 60.0, &keys, |_p| false, deep_water);
        }
        assert!(p.water_splash_intensity() > 0.0);
    }

    #[test]
    fn test_water_buoyancy_bobbing_and_dive_ascend_controls() {
        let mut p = PlayerController::new(Vec3::new(0.0, 56.0, 0.0), Vec3::new(10.0, 56.0, 0.0));
        let mut keys = HashSet::new();
        let no_solid = |_pos: Vec3| false;
        let sea_water = |pos: Vec3| pos.y < LANDSCAPE_WATER_Y_M;

        // Derin su altında tuşsuz -> pozitif kaldırma kuvveti oyuncuyu yukarı (yüzeye) itmeli
        let start_y = p.feet_pos.y;
        for _ in 0..60 {
            p.update_with_queries(1.0 / 60.0, &keys, no_solid, sea_water);
        }
        assert!(
            p.feet_pos.y > start_y + 0.5,
            "Derin su altinda kaldirma kuvveti oyuncuyu yukari itmeli: start={start_y}, end={}",
            p.feet_pos.y
        );

        // Yüzey dengesinde yüzerken batmamalı ve hafif yüzey salınımı oluşmalı
        p.feet_pos.y = (LANDSCAPE_WATER_Y_M - 1.2) as f64;
        p.vel_y = 0.0;
        let mut min_y = f64::MAX;
        let mut max_y = f64::MIN;
        for _ in 0..180 {
            p.update_with_queries(1.0 / 60.0, &keys, no_solid, sea_water);
            min_y = min_y.min(p.feet_pos.y);
            max_y = max_y.max(p.feet_pos.y);
        }
        assert!(
            p.feet_pos.y > (LANDSCAPE_WATER_Y_M - 2.0) as f64
                && p.feet_pos.y < LANDSCAPE_WATER_Y_M as f64,
            "Yuzeyde dengede kalmali, feet_y={}",
            p.feet_pos.y
        );
        assert!(
            (max_y - min_y) > 0.01,
            "Yuzeyde yumusak kaldirma salinimi olmali, delta={}",
            max_y - min_y
        );

        // Ctrl ile dalış -> aşağı inmeli
        let before_dive_y = p.feet_pos.y;
        keys.insert(KeyCode::ControlLeft);
        for _ in 0..45 {
            p.update_with_queries(1.0 / 60.0, &keys, no_solid, sea_water);
        }
        assert!(
            p.feet_pos.y < before_dive_y - 1.0,
            "Ctrl ile dalis asagi inmeli: before={before_dive_y}, after={}",
            p.feet_pos.y
        );

        // Space ile yüzeye çıkış -> yukarı çıkmalı
        keys.clear();
        keys.insert(KeyCode::Space);
        let before_ascend_y = p.feet_pos.y;
        for _ in 0..45 {
            p.update_with_queries(1.0 / 60.0, &keys, no_solid, sea_water);
        }
        assert!(
            p.feet_pos.y > before_ascend_y + 1.0,
            "Space ile cikis yukari cikmali: before={before_ascend_y}, after={}",
            p.feet_pos.y
        );
    }

    #[test]
    fn test_elevated_river_current_pushes_player_downstream() {
        let keys = HashSet::new();
        let no_solid = |_pos: Vec3| false;
        // +X yönünde eğimli vadi (dh/dx = -0.4 -> akıntı +X yönünde itmeli)
        let sloped_terrain = |x: f32, _z: f32| 100.0 - x * 0.4;

        // 1. Yüksek nehir suyu (y = 100 m > LANDSCAPE_WATER_Y_M + 1.5): tuşa basmadan +X yönüne sürüklenmeli
        let mut river_p =
            PlayerController::new(Vec3::new(0.0, 100.0, 0.0), Vec3::new(0.0, 100.0, 10.0));
        let river_water = |pos: Vec3| pos.y < 102.0;
        for _ in 0..60 {
            river_p.update_with_terrain_queries(
                1.0 / 60.0,
                &keys,
                no_solid,
                river_water,
                sloped_terrain,
            );
        }
        assert!(
            river_p.feet_pos.x > 1.0,
            "Yuksek nehir akintisi oyuncuyu yokus asagi (+X) suruklemeli, x={}",
            river_p.feet_pos.x
        );
        assert!(
            river_p.feet_pos.z.abs() < 0.05,
            "Z yonunde egim yokken yan suruklenme olmamali, z={}",
            river_p.feet_pos.z
        );

        // 2. Deniz seviyesi suyu (y = 62.8 m <= LANDSCAPE_WATER_Y_M + 1.5): aynı eğimde akıntı itmemeli
        let mut sea_p =
            PlayerController::new(Vec3::new(0.0, 62.8, 0.0), Vec3::new(0.0, 62.8, 10.0));
        let sea_water = |pos: Vec3| pos.y < LANDSCAPE_WATER_Y_M;
        for _ in 0..60 {
            sea_p.update_with_terrain_queries(
                1.0 / 60.0,
                &keys,
                no_solid,
                sea_water,
                sloped_terrain,
            );
        }
        assert!(
            sea_p.feet_pos.x.abs() < 1e-3,
            "Deniz seviyesinde nehir akintisi uygulanmamali, x={}",
            sea_p.feet_pos.x
        );
    }

    #[test]
    fn test_step_up_climbs_micro_voxel_and_blocks_tall_wall() {
        // Zemin y<70; 12.5 cm basamak x>=1.0; 1 m yuksek duvar x>=2.5
        let solid = |pos: Vec3| {
            pos.y < 70.0
                || (pos.x >= 1.0 && pos.x < 2.5 && pos.z.abs() < 1.0 && pos.y < 70.125)
                || (pos.x >= 2.5 && pos.x < 2.7 && pos.z.abs() < 1.0 && pos.y < 71.0)
        };
        let mut p = PlayerController::new(Vec3::new(0.0, 71.0, 0.0), Vec3::new(10.0, 71.0, 0.0));
        let mut keys = HashSet::new();
        for _ in 0..60 {
            p.update_with_queries(1.0 / 60.0, &keys, solid, |_| false);
        }
        assert!(p.grounded);
        let ground_feet = p.feet_pos.y;

        keys.insert(KeyCode::KeyW);
        for _ in 0..150 {
            p.update_with_queries(1.0 / 60.0, &keys, solid, |_| false);
        }
        assert!(
            p.feet_pos.x > 1.0,
            "12.5cm basamaga cikilabilmeli, x={}",
            p.feet_pos.x
        );
        assert!(
            p.feet_pos.y > ground_feet + 0.10,
            "Basamak sonrasi yukselme beklenirdi: {ground_feet} -> {}",
            p.feet_pos.y
        );
        assert!(
            (p.feet_pos.x as f32) < 2.5 - PLAYER_HALF_WIDTH + 0.02,
            "Yuksek duvardan gecilememeli, x={}",
            p.feet_pos.x
        );
        assert!(
            p.feet_pos.y < ground_feet + 0.25,
            "Duvara tirmanmamali, y={}",
            p.feet_pos.y
        );
    }

    #[test]
    fn test_standing_blocked_under_low_ceiling_while_crouched() {
        let solid = |pos: Vec3| {
            pos.y < 70.0
                || (pos.y > 71.45
                    && pos.y < 73.0
                    && pos.x.abs() < 1.5
                    && pos.z.abs() < 1.5)
        };
        let mut p = PlayerController::new(Vec3::new(0.0, 69.95, 0.0), Vec3::new(10.0, 69.95, 0.0));
        p.grounded = true;
        let mut keys = HashSet::new();
        keys.insert(KeyCode::ControlLeft);
        for _ in 0..10 {
            p.update_with_queries(1.0 / 60.0, &keys, solid, |_| false);
        }
        assert!(p.crouching);

        // Altunda tavan varken birakinca ayaga kalkmamali
        keys.clear();
        for _ in 0..30 {
            p.update_with_queries(1.0 / 60.0, &keys, solid, |_| false);
        }
        assert!(p.crouching, "Alcak tavanda comelmeli kalinmali");

        // Tavanin disina cikinca ayaga kalkabilmeli
        p.feet_pos.x = 5.0;
        for _ in 0..10 {
            p.update_with_queries(1.0 / 60.0, &keys, solid, |_| false);
        }
        assert!(!p.crouching, "Tavandan uzaklasinca ayaga kalkmali");
    }

    #[test]
    fn test_jump_head_bump_ceiling_stops_upward_motion() {
        let solid = |pos: Vec3| {
            pos.y < 70.0
                || (pos.y > 72.2
                    && pos.y < 73.0
                    && pos.x.abs() < 2.0
                    && pos.z.abs() < 2.0)
        };
        let mut p = PlayerController::new(Vec3::new(0.0, 69.95, 0.0), Vec3::new(10.0, 69.95, 0.0));
        let mut keys = HashSet::new();
        for _ in 0..60 {
            p.update_with_queries(1.0 / 60.0, &keys, solid, |_| false);
        }
        assert!(p.grounded);
        let ground_feet = p.feet_pos.y;

        keys.insert(KeyCode::Space);
        let mut max_feet_y = ground_feet;
        for _ in 0..45 {
            p.update_with_queries(1.0 / 60.0, &keys, solid, |_| false);
            max_feet_y = max_feet_y.max(p.feet_pos.y);
            assert!(
                (p.feet_pos.y as f32) + (PLAYER_HEIGHT - 0.05) < 72.2 + 0.02,
                "Tavan delimlenmemeli, feet_y={}",
                p.feet_pos.y
            );
        }
        assert!(
            max_feet_y > ground_feet + 0.2,
            "Ziplama baslamali: {ground_feet} -> {max_feet_y}"
        );
        assert!(
            (max_feet_y as f32) < 72.2 - (PLAYER_HEIGHT - 0.05) + 0.02,
            "Kafa tavana carpmali, max_feet_y={max_feet_y}"
        );
        assert!(p.vel_y <= 0.01, "Tavana carptiktan sonra hiz yukari olmamali");
    }

    #[test]
    fn test_large_dt_walk_does_not_tunnel_through_thin_wall() {
        let wall_x = 2.0f32;
        let solid = |pos: Vec3| {
            pos.y < 70.0
                || (pos.x >= wall_x
                    && pos.x < wall_x + 0.125
                    && pos.z.abs() < 2.0
                    && pos.y < 75.0)
        };
        let mut p = PlayerController::new(Vec3::new(0.5, 71.0, 0.0), Vec3::new(10.0, 71.0, 0.0));
        let mut keys = HashSet::new();
        for _ in 0..60 {
            p.update_with_queries(1.0 / 60.0, &keys, solid, |_| false);
        }
        assert!(p.grounded);

        keys.insert(KeyCode::KeyW);
        for _ in 0..30 {
            p.update_with_queries(0.2, &keys, solid, |_| false);
        }
        assert!(
            (p.feet_pos.x as f32) + PLAYER_HALF_WIDTH < wall_x + 0.02,
            "Ince duvardan tunellenmemeli, x={}",
            p.feet_pos.x
        );
        assert!(
            p.feet_pos.x > 1.0,
            "Oyuncu duvara kadar ilerlemeli, x={}",
            p.feet_pos.x
        );
    }

    #[test]
    fn test_step_down_micro_voxel_keeps_player_grounded() {
        // x<0'da zemin 70 m, x>=0'da 12.5 cm daha asagi (69.875 m)
        let solid = |pos: Vec3| {
            let floor_y = if pos.x < 0.0 { 70.0 } else { 69.875 };
            pos.y < floor_y
        };
        let mut p = PlayerController::new(Vec3::new(-0.5, 71.0, 0.0), Vec3::new(10.0, 71.0, 0.0));
        let mut keys = HashSet::new();
        for _ in 0..60 {
            p.update_with_queries(1.0 / 60.0, &keys, solid, |_| false);
        }
        assert!(p.grounded);
        let upper_feet = p.feet_pos.y;

        keys.insert(KeyCode::KeyW);
        for i in 0..45 {
            p.update_with_queries(1.0 / 60.0, &keys, solid, |_| false);
            assert!(p.grounded, "Mikro basamak iniste grounded kaybolmamali (frame {i})");
        }
        assert!(p.feet_pos.x > 0.4, "Oyuncu alt zemine gecmeli, x={}", p.feet_pos.x);
        let drop = upper_feet - p.feet_pos.y;
        assert!(
            (0.09..0.17).contains(&drop),
            "12.5cm basamak inmeli, dustu={drop}"
        );
    }
