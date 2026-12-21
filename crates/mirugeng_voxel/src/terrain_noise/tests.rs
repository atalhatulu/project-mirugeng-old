use super::*;
use crate::greedy_mesher::LANDSCAPE_WATER_Y_M;

fn with_cfg<F: FnOnce()>(cfg: WorldGenConfig, f: F) {
    let _guard = TEST_CFG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let prev = active_world_gen_config();
    set_active_world_gen_config(cfg);
    f();
    set_active_world_gen_config(prev);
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

        // 2. Taşlık dağ kütlesi belirgin yükselmeli (>125 m) ve doğal su bulunmalı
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
