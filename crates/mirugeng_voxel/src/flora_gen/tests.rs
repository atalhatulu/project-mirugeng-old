    use super::*;

    #[test]
    fn test_flora_gen_produces_plants_and_living_creatures() {
        let seed = 421337u64;
        // Okyanus üzerinde canlılar ENABLE_LIVING_CREATURES ayarına göre üretilir veya askıda kalır
        let planet_r = crate::active_world_gen_config().planet_radius_m();
        let max_span = planet_r * std::f32::consts::PI;
        const GOLDEN_ANGLE: f32 = 2.399_963_2;
        let mut ocean_pos = None;
        let total = 512usize;
        for i in 0..total {
            let frac = ((i as f32 + 0.5) / total as f32).sqrt();
            let r = frac * max_span;
            let theta = i as f32 * GOLDEN_ANGLE;
            let wx = theta.cos() * r;
            let wz = theta.sin() * r;
            let h = sample_landscape_height_m(wx, wz, seed);
            if h < LANDSCAPE_WATER_Y_M - 3.0 {
                ocean_pos = Some((wx as f64, wz as f64));
                break;
            }
        }
        let ocean_pos = ocean_pos.expect("En az bir okyanus bolgesi bulunmali");
        let ocean_lists = generate_flora_around(ocean_pos.0, ocean_pos.1, seed);
        if ENABLE_LIVING_CREATURES {
            assert!(
                !ocean_lists[SPECIES_BIRD].is_empty(),
                "Gokyuzunde kus suruleri uretilmeli"
            );
        } else {
            assert!(ocean_lists[SPECIES_BIRD].is_empty());
            assert!(ocean_lists[SPECIES_FISH].is_empty());
            assert!(ocean_lists[SPECIES_FIREFLY].is_empty());
            assert!(ocean_lists[SPECIES_JUNGLE].is_empty());
            assert!(ocean_lists[SPECIES_CACTUS].is_empty());
        }

        // Kara üzerinde çimen ve bitki örtüsü üretildiğini doğrula
        let mut land_pos = None;
        'search: for iz in 0..80 {
            for ix in 0..80 {
                let wx = (ix as f32 - 40.0) * 12_000.0;
                let wz = (iz as f32 - 40.0) * 12_000.0;
                let h = sample_landscape_height_m(wx, wz, seed);
                if h > LANDSCAPE_WATER_Y_M + 2.0 && h < 500.0 {
                    let (_, temp, moist, _) = sample_planet_climate(wx, wz, h, seed);
                    if temp > 0.25 && moist > 0.35 {
                        land_pos = Some((wx as f64, wz as f64));
                        break 'search;
                    }
                }
            }
        }
        let land_pos = land_pos.expect("En az bir yesil kara bolgesi bulunmali");
        let land_lists = generate_flora_around(land_pos.0, land_pos.1, seed);
        assert!(
            !land_lists[SPECIES_GRASS].is_empty(),
            "Kara uzerinde cimen ornekleri uretilmeli"
        );
        let total_trees: usize = (SPECIES_TREE_BASE..FLORA_SPECIES_COUNT)
            .map(|sp| land_lists[sp].len())
            .sum();
        assert!(
            total_trees > 0,
            "Kara uzerinde bagimsiz cok-LOD'lu voksel agaclar uretilmeli"
        );
        let baked = crate::procedural_trees::bake_procedural_tree_lod_meshes();
        for ki in 0..crate::procedural_trees::TREE_KIND_COUNT {
            let c0 = baked.ranges[ki * TREE_LOD_COUNT].index_count;
            let c1 = baked.ranges[ki * TREE_LOD_COUNT + 1].index_count;
            let c2 = baked.ranges[ki * TREE_LOD_COUNT + 2].index_count;
            assert!(
                c0 > c1 && c1 > c2 && c2 > 0,
                "Tur {ki} icin LOD indeks sayisi azalmali: {c0} > {c1} > {c2} > 0"
            );
        }
        if ENABLE_LIVING_CREATURES {
            assert!(
                !land_lists[SPECIES_BIRD].is_empty(),
                "Kara uzerinde de kus suruleri uretilmeli"
            );
        } else {
            assert!(land_lists[SPECIES_BIRD].is_empty());
        }
    }

    #[test]
    fn test_flora_gen_covers_all_10_biomes_and_10_tree_kinds() {
        use crate::biome_gen::{classify_biome, BiomeId};
        use crate::procedural_trees::{tree_kind_index, ALL_TREE_KINDS, ProcTreeKind, TREE_KIND_COUNT};

        assert_eq!(TREE_KIND_COUNT, 10);
        assert_eq!(SPECIES_PROP_BASE, 45);
        assert_eq!(PROP_SPECIES_COUNT, 14);
        assert_eq!(SPECIES_OBJ_BASE, 59);
        assert_eq!(SPECIES_CREATURE_BASE, 65);
        assert_eq!(SPECIES_VM_BASE, 72);
        assert_eq!(FLORA_SPECIES_COUNT, 82);

        let all_biomes = [
            BiomeId::Plains,
            BiomeId::TemperateForest,
            BiomeId::Taiga,
            BiomeId::Swamp,
            BiomeId::Jungle,
            BiomeId::Savanna,
            BiomeId::Desert,
            BiomeId::Badlands,
            BiomeId::Tundra,
            BiomeId::Volcanic,
        ];

        // 1. Tüm 10 biyom için ağaç eşlemesinin ve tüm 10 ağaç türünün kapsandığını doğrula
        let mut seen_trees = [false; TREE_KIND_COUNT];
        for &b in &all_biomes {
            for i in 0..40 {
                let h0 = 0.50 + (i as f32 / 40.0) * 0.49;
                for j in 0..20 {
                    let h_feat = (j as f32 + 0.25) / 20.0;
                    if let Some(kind) = pick_tree_kind_for_biome(
                        b,
                        LANDSCAPE_WATER_Y_M + 2.0,
                        LANDSCAPE_WATER_Y_M,
                        0.55,
                        0.45,
                        h0,
                        h_feat,
                    ) {
                        seen_trees[tree_kind_index(kind)] = true;
                    }
                }
            }
        }
        for (idx, kind) in ALL_TREE_KINDS.iter().enumerate() {
            assert!(seen_trees[idx], "{kind:?} en az bir biyomda secilmeli");
        }
        // Özel yerleşim kuralları: Badlands ve Volcanic ağaç üretmemeli, Taiga Redwood, Swamp WeepingWillow, Plains/TemperateForest Cherry, Desert/Jungle kıyı Palm
        assert!(pick_tree_kind_for_biome(
            BiomeId::Badlands,
            100.0,
            LANDSCAPE_WATER_Y_M,
            0.7,
            0.2,
            0.95,
            0.5,
        )
        .is_none());
        assert!(pick_tree_kind_for_biome(
            BiomeId::Volcanic,
            100.0,
            LANDSCAPE_WATER_Y_M,
            0.8,
            0.1,
            0.95,
            0.5,
        )
        .is_none());
        assert_eq!(
            pick_tree_kind_for_biome(
                BiomeId::Taiga,
                100.0,
                LANDSCAPE_WATER_Y_M,
                0.25,
                0.5,
                0.80,
                0.30,
            ),
            Some(ProcTreeKind::Redwood)
        );
        assert_eq!(
            pick_tree_kind_for_biome(
                BiomeId::Desert,
                LANDSCAPE_WATER_Y_M + 2.0,
                LANDSCAPE_WATER_Y_M,
                0.75,
                0.20,
                0.70,
                0.50,
            ),
            Some(ProcTreeKind::Palm)
        );

        // 2. Gerçek dünya koordinatlarında tüm 10 biyomu bul ve generate_flora_around çıktılarını doğrula
        let seed = crate::DEFAULT_WORLD_SEED;
        let planet_r = crate::active_world_gen_config().planet_radius_m();
        let max_span = planet_r * std::f32::consts::PI;
        const GOLDEN_ANGLE: f32 = 2.399_963_2;
        let mut found_coords: [Option<(f64, f64)>; 10] = [None; 10];
        let total = 2048usize;
        for i in 0..total {
            let frac = ((i as f32 + 0.5) / total as f32).sqrt();
            let r = frac * max_span;
            let theta = i as f32 * GOLDEN_ANGLE;
            let wx = theta.cos() * r;
            let wz = theta.sin() * r;
            let h = sample_landscape_height_m(wx, wz, seed);
            if h < LANDSCAPE_WATER_Y_M + 2.0 {
                continue;
            }
            let (abs_lat, temp, moist, _) = sample_planet_climate(wx, wz, h, seed);
            let b = classify_biome(abs_lat, temp, moist);
            let bi = all_biomes.iter().position(|&x| x == b).unwrap();
            if found_coords[bi].is_none() {
                found_coords[bi] = Some((wx as f64, wz as f64));
                if found_coords.iter().all(|c| c.is_some()) {
                    break;
                }
            }
        }

        for (bi, &b) in all_biomes.iter().enumerate() {
            let (wx, wz) = found_coords[bi].unwrap_or_else(|| {
                panic!("{b:?} biyomu DEFAULT_WORLD_SEED uzerinde bulunamadi");
            });
            let lists = generate_flora_around(wx, wz, seed);
            match b {
                BiomeId::Volcanic => {
                    assert!(
                        !lists[SPECIES_BOULDER].is_empty(),
                        "Volcanic biyomda bazalt kayalar uretilmeli"
                    );
                }
                BiomeId::Badlands => {
                    assert!(
                        !lists[SPECIES_BOULDER].is_empty(),
                        "Badlands biyomda kizil kayalar uretilmeli"
                    );
                }
                BiomeId::Tundra => {
                    assert!(
                        !lists[SPECIES_BOULDER].is_empty() || !lists[SPECIES_GRASS].is_empty(),
                        "Tundra biyomda kaya veya liken uretilmeli"
                    );
                }
                BiomeId::Desert => {
                    let cactus_kinds = (0..PROP_CACTUS_VARIANTS)
                        .filter(|&v| !lists[SPECIES_PROP_CACTUS_BASE + v].is_empty())
                        .count();
                    let rock_kinds = (0..PROP_ROCK_VARIANTS)
                        .filter(|&v| !lists[SPECIES_PROP_ROCK_BASE + v].is_empty())
                        .count();
                    assert!(
                        cactus_kinds >= 2 || rock_kinds >= 1 || !lists[SPECIES_BOULDER].is_empty(),
                        "Desert biyomda harici prosedurel kaktus/kaya uretilmeli (c={cactus_kinds}, r={rock_kinds})"
                    );
                }
                _ => {
                    assert!(
                        !lists[SPECIES_GRASS].is_empty() || !lists[SPECIES_BOULDER].is_empty(),
                        "{b:?} biyomda bitki ortusu veya kaya uretilmeli"
                    );
                }
            }
        }
    }

    #[test]
    fn test_flora_gen_lod_quality_scales_object_distances() {
        let seed = 421337u64;
        let low = generate_flora_around_quality(0.0, 0.0, seed, 0);
        let ultra = generate_flora_around_quality(0.0, 0.0, seed, 3);
        let total_low: usize = low.iter().map(|v| v.len()).sum();
        let total_ultra: usize = ultra.iter().map(|v| v.len()).sum();
        assert!(
            total_ultra > total_low,
            "COK YUKSEK LOD profili ({total_ultra}) DUSUK profilden ({total_low}) daha fazla nesne/bitki uretmeli"
        );
    }
