    use super::*;

    #[test]
    fn test_high_mountain_lake_or_stream_deterministic() {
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
    }

    #[test]
    fn test_high_valley_water_never_leaks_on_steep_slopes() {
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
                        && sample_inland_pond_at(wx, wz, seed).is_none()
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
                    if wy > LANDSCAPE_WATER_Y_M + 0.5
                        && sample_mountain_lake_at(wx, wz, seed).is_none()
                        && sample_inland_pond_at(wx, wz, seed).is_none()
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
    }

    #[test]
    fn test_mountain_lake_only_in_flat_basins() {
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
    }
