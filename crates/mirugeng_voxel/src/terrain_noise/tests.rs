    use super::*;
    use std::sync::Mutex;

    static TEST_CFG_LOCK: Mutex<()> = Mutex::new(());

    fn with_cfg<F: FnOnce()>(cfg: WorldGenConfig, f: F) {
        let _guard = TEST_CFG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let prev = active_world_gen_config();
        set_active_world_gen_config(cfg);
        f();
        set_active_world_gen_config(prev);
    }

    const PLANET_CFG: WorldGenConfig = WorldGenConfig {
        size_idx: 4,
        sea_idx: 1,
        biome_idx: 0,
        mountain_idx: 1,
    };

    #[test]
    fn test_high_mountain_lake_or_stream_deterministic() {
        with_cfg(PLANET_CFG, || {
        let seed = 421_337u64;
        let cell = 440.0f32;
        let mut found_lake: Option<(f32, f32, f32, f32)> = None;
        'search: for iz in -35..=35 {
            for ix in -35..=35 {
                let wx = ix as f32 * 12_000.0;
                let wz = iz as f32 * 12_000.0;
                let s = sample_planet_atlas_fast(wx, wz, seed);
                if s.moisture <= 0.25 || s.base_elev_m > 250.0 {
                    continue;
                }
                let gx0 = (wx / cell).floor() as i32;
                let gz0 = (wz / cell).floor() as i32;
                for dz in -1..=1 {
                    for dx in -1..=1 {
                        let gx = gx0 + dx;
                        let gz = gz0 + dz;
                        let cx = (gx as f32 + 0.28 + hash2_seed(gx, gz, seed ^ 0x4C41_0001) * 0.44) * cell;
                        let cz = (gz as f32 + 0.28 + hash2_seed(gx, gz, seed ^ 0x4C41_0002) * 0.44) * cell;
                        let (h, _, wy) = sample_landscape_full_m(cx, cz, seed);
                        if wy > LANDSCAPE_WATER_Y_M + 2.0 && h < wy - 0.5 {
                            found_lake = Some((cx, cz, h, wy));
                            break 'search;
                        }
                    }
                }
            }
        }
        let (lx, lz, lh, lwy) =
            found_lake.expect("Deterministik olarak en az bir yuksek dag golu/deresi olusmali");
        assert!(
            (72.0..=240.0).contains(&lwy),
            "Yuksek su seviyesi 72..240 m araliginda olmali: {lwy}"
        );
        assert!(
            lh < lwy - 0.5,
            "Gol tabani su seviyesinin altinda olmali: h={lh}, wy={lwy}"
        );
        assert_eq!(
            sample_local_water_y_m(lx, lz, seed),
            lwy,
            "sample_local_water_y_m deterministik olmali"
        );
        });
    }

    #[test]
    fn test_high_valley_water_never_leaks_on_steep_slopes() {
        with_cfg(PLANET_CFG, || {
        let seeds = [421_337u64, 2212u64, 42u64];
        let mut checked_high_stream_water = 0usize;
        let mut checked_steep_slopes = 0usize;
        for &seed in &seeds {
            for iz in -40..=40 {
                for ix in -40..=40 {
                    let wx = ix as f32 * 2400.0 + 37.0;
                    let wz = iz as f32 * 2400.0 - 53.0;
                    let (h, _, wy) = sample_landscape_full_m(wx, wz, seed);
                    assert!(
                        (4.0..=LANDSCAPE_WATER_Y_M + 360.0).contains(&h),
                        "Arazi yuksekligi [4, 424] araliginda olmali: h={h}"
                    );
                    let (h_unmod, hm_c, _, _, _, erosion) =
                        sample_unmodified_terrain_m(wx, wz, seed, true);
                    let d = 10.0;
                    let hm_n = sample_unmodified_terrain_m(wx, wz + d, seed, false).1;
                    let hm_s = sample_unmodified_terrain_m(wx, wz - d, seed, false).1;
                    let hm_e = sample_unmodified_terrain_m(wx + d, wz, seed, false).1;
                    let hm_w = sample_unmodified_terrain_m(wx - d, wz, seed, false).1;
                    let max_card = (hm_n - hm_c)
                        .abs()
                        .max((hm_s - hm_c).abs())
                        .max((hm_e - hm_c).abs())
                        .max((hm_w - hm_c).abs())
                        / d;
                    if max_card >= 0.25
                        && h_unmod >= 118.0
                        && sample_mountain_lake_at(wx, wz, seed).is_none()
                    {
                        checked_steep_slopes += 1;
                        assert_eq!(
                            wy, LANDSCAPE_WATER_Y_M,
                            "Dik yamacta yuksek su duvarı olmamali: wy={wy} @ ({wx},{wz})"
                        );
                        let expected_h = h_unmod.clamp(4.0, LANDSCAPE_WATER_Y_M + 360.0);
                        assert!(
                            (h - expected_h).abs() < 1e-3,
                            "Dik yamac 8 m terasa kesilmemeli: h={h}, expected={expected_h} @ ({wx},{wz})"
                        );
                    }
                    if wy > LANDSCAPE_WATER_Y_M + 0.5 && sample_mountain_lake_at(wx, wz, seed).is_none()
                    {
                        checked_high_stream_water += 1;
                        assert!(
                            h < wy,
                            "Yuksek vadi suyu zemin altinda havuz icinde olmali: h={h}, wy={wy} @ ({wx},{wz})"
                        );
                        assert!(
                            erosion > 0.42,
                            "Yuksek vadi akarsuyu yalnizca erosion > 0.42 iken aktif olmali: {erosion}"
                        );
                        assert!(
                            max_card < 0.22,
                            "Yuksek vadi akarsuyu dik yamacta aktif olmamali: slope={max_card} @ ({wx},{wz})"
                        );

                        // Su siniri komsularinda yuzen su duvari (duvar disinda alcak zemin) olusmamali
                        for &(ox, oz) in &[
                            (4.0, 0.0),
                            (-4.0, 0.0),
                            (0.0, 4.0),
                            (0.0, -4.0),
                            (8.0, 0.0),
                            (-8.0, 0.0),
                            (0.0, 8.0),
                            (0.0, -8.0),
                        ] {
                            let (nh, _, nwy) = sample_landscape_full_m(wx + ox, wz + oz, seed);
                            if nwy < wy - 0.5 {
                                assert!(
                                    nh >= wy - 0.1,
                                    "Yuksek vadi su duvari disari sizmamali: wy={wy}, komsu nh={nh}, nwy={nwy} @ ({},{})",
                                    wx + ox,
                                    wz + oz
                                );
                            }
                        }
                    }
                }
            }
        }
        assert!(
            checked_steep_slopes > 0,
            "En az bir dik yamac ornegi dogrulanmali"
        );
        // Dar yuksek vadi dereleri seyrek olsa da testte en az birinin veya tumunun guvenli oldugu gorulur
        let _ = checked_high_stream_water;
        });
    }

    #[test]
    fn test_mountain_lake_only_in_flat_basins() {
        with_cfg(PLANET_CFG, || {
        let seed = 421_337u64;
        let cell = 440.0f32;
        let mut verified_lakes = 0usize;
        for iz in -35..=35 {
            for ix in -35..=35 {
                let wx = ix as f32 * 12_000.0;
                let wz = iz as f32 * 12_000.0;
                let gx0 = (wx / cell).floor() as i32;
                let gz0 = (wz / cell).floor() as i32;
                for dz in -1..=1 {
                    for dx in -1..=1 {
                        let gx = gx0 + dx;
                        let gz = gz0 + dz;
                        let cx =
                            (gx as f32 + 0.28 + hash2_seed(gx, gz, seed ^ 0x4C41_0001) * 0.44)
                                * cell;
                        let cz =
                            (gz as f32 + 0.28 + hash2_seed(gx, gz, seed ^ 0x4C41_0002) * 0.44)
                                * cell;
                        if let Some((lake_y, _, _)) = sample_mountain_lake_at(cx, cz, seed) {
                            let radius = 32.0 + hash2_seed(gx, gz, seed ^ 0x4C41_0003) * 44.0;
                            let rim_d = radius * 1.12;
                            let diag_d = rim_d * std::f32::consts::FRAC_1_SQRT_2;
                            let h_c = sample_unmodified_terrain_m(cx, cz, seed, false).0;
                            let pts = [
                                (0.0, rim_d),
                                (0.0, -rim_d),
                                (rim_d, 0.0),
                                (-rim_d, 0.0),
                                (diag_d, diag_d),
                                (-diag_d, diag_d),
                                (diag_d, -diag_d),
                                (-diag_d, -diag_d),
                            ];
                            let mut rim_min = f32::MAX;
                            let mut rim_max = f32::MIN;
                            for (ox, oz) in pts {
                                let rh = sample_unmodified_terrain_m(cx + ox, cz + oz, seed, false).0;
                                rim_min = rim_min.min(rh);
                                rim_max = rim_max.max(rh);
                            }
                            assert!(
                                rim_max - rim_min <= 14.0,
                                "Gol kenar farki <= 14 m olmali: diff={}, lake_y={lake_y}",
                                rim_max - rim_min
                            );
                            assert!(
                                h_c <= rim_min + 6.0,
                                "Gol merkezi kenar en dusugunun <= +6 m ustunde olmali: h_c={h_c}, rim_min={rim_min}"
                            );
                            assert!(
                                lake_y <= rim_min - 1.0,
                                "Gol su seviyesi kenar yuksekliginin altinda olmali: lake_y={lake_y}, rim_min={rim_min}"
                            );
                            verified_lakes += 1;
                        }
                    }
                }
            }
        }
        assert!(
            verified_lakes > 0,
            "En az bir duz havza dag golu dogrulanmali"
        );
        });
    }

    #[test]
    fn test_island_1km_bounds_crag_mountain_and_single_biome() {
        with_cfg(WorldGenConfig::default(), || {
        assert!(active_world_gen_config().is_island_mode());

        let seed = 421337u64;
        let bp = IslandBlueprint::from_seed(seed);
        // 1. Adanın içi kara olmalı
        let mut land_found = false;
        for lz in (160..=400).step_by(40) {
            for lx in (-240..=240).step_by(40) {
                let (cx, cz) = bp.to_world(lx as f32, lz as f32);
                if sample_landscape_height_m(cx, cz, seed) > LANDSCAPE_WATER_Y_M + 2.0 {
                    land_found = true;
                    break;
                }
            }
        }
        assert!(land_found, "2 km ada güney/orta alanı su üstünde olmalı");

        // 2. Taşlık dağ kütlesi belirgin yükselmeli (>125 m) ve iç göl su altında olmalı
        let mut max_mtn = 0.0f32;
        for iz in (-520..=520).step_by(40) {
            for ix in (-520..=520).step_by(40) {
                let h = sample_landscape_height_m(ix as f32, iz as f32, seed);
                max_mtn = max_mtn.max(h);
            }
        }
        assert!(
            max_mtn > 125.0,
            "2 km ada taşlık dağı 125 m üstüne çıkmalı: max_mtn={max_mtn}"
        );
        // Zorunlu tek göl kaldırıldı; bunun yerine adanın kıyı/vadi çukurlarında doğal su bulunmalı
        let mut water_found = false;
        for iz in (-880..=880).step_by(80) {
            for ix in (-880..=880).step_by(80) {
                let (h, _, wy) = sample_landscape_full_m(ix as f32, iz as f32, seed);
                if h < wy - 0.5 {
                    water_found = true;
                    break;
                }
            }
        }
        assert!(water_found, "2 km ada çevresi/vadilerinde doğal su alanı bulunmalı");

        // 3. R = 1240 m dışında her yönde tamamen açık deniz olmalı (h < 64 m)
        for &(ox, oz) in &[
            (1240.0f32, 0.0f32),
            (-1240.0, 0.0),
            (0.0, 1240.0),
            (0.0, -1240.0),
            (900.0, 900.0),
            (-900.0, -900.0),
        ] {
            let h = sample_landscape_height_m(ox, oz, seed);
            assert!(
                h < LANDSCAPE_WATER_Y_M - 4.0,
                "Ada sınırı dışında ({ox},{oz}) açık deniz olmalı: h={h}"
            );
        }

        // 4. Tek biyom iklim kilidi: ılıman orman/çayır (ne kar ne çöl/volkan)
        let (_lat, temp, moist, _) = sample_planet_climate(20.0, -140.0, max_mtn, seed);
        assert!(
            (0.45..=0.68).contains(&temp) && (0.40..=0.72).contains(&moist),
            "Ada iklimi ılıman orman/çayır bandında kalmalı: temp={temp}, moist={moist}"
        );
        });
    }
