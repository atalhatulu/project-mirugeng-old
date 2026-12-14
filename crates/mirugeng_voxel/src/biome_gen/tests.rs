    use super::*;

    #[test]
    fn test_stamp_biome_props_produce_voxels() {
        for prop in [
            BiomeProp::MushroomCluster,
            BiomeProp::Campfire,
            BiomeProp::RuinsPillar,
            BiomeProp::DesertCairn,
            BiomeProp::IceSpire,
            BiomeProp::AncientStoneArch,
            BiomeProp::WatchtowerRuin,
            BiomeProp::GiantGlowingMushroom,
            BiomeProp::OasisPalmBoulder,
            BiomeProp::SwampCattails,
            BiomeProp::BadlandsRedRock,
            BiomeProp::VolcanicBasaltSpire,
            BiomeProp::PlainsBoulder,
        ] {
            let mut chunk = PaddedChunk::new_empty();
            stamp_biome_prop(&mut chunk, prop, 2.0, 0.5, 2.0, 0.0, 0.0, 0.0, 0.125, 0.4);
            let mut count = 0usize;
            for z in 0..PADDED_SIZE {
                for y in 0..PADDED_SIZE {
                    for x in 0..PADDED_SIZE {
                        if chunk.get(x, y, z) != material::AIR {
                            count += 1;
                        }
                    }
                }
            }
            assert!(count > 10, "{prop:?} en az 10 voksel uretmeli, uretilen={count}");
        }

        // IceSpire içinde sıcak turuncu CRYSTAL yerine soğuk ICE_CORE bulunmalı
        let mut ice_chunk = PaddedChunk::new_empty();
        stamp_biome_prop(&mut ice_chunk, BiomeProp::IceSpire, 2.0, 1.5, 2.0, 0.0, 0.0, 0.0, 0.125, 0.0);
        let mut has_ice_core = false;
        let mut has_orange_crystal = false;
        for z in 0..PADDED_SIZE {
            for y in 0..PADDED_SIZE {
                for x in 0..PADDED_SIZE {
                    let m = ice_chunk.get(x, y, z);
                    if m == material::ICE_CORE {
                        has_ice_core = true;
                    } else if m == material::CRYSTAL {
                        has_orange_crystal = true;
                    }
                }
            }
        }
        assert!(has_ice_core, "IceSpire soguk ICE_CORE icermeli");
        assert!(!has_orange_crystal, "IceSpire sicak turuncu CRYSTAL icermemeli");
        assert!(BiomeProp::OasisPalmBoulder.max_radius_m() >= 3.2);
    }

    #[test]
    fn test_classify_biome_covers_all_10_biomes_and_props() {
        let samples = [
            (0.97, 0.50, 0.50, BiomeId::Tundra),
            (0.20, 0.10, 0.50, BiomeId::Tundra),
            (0.50, 0.25, 0.50, BiomeId::Taiga),
            (0.10, 0.78, 0.12, BiomeId::Volcanic),
            (0.50, 0.68, 0.20, BiomeId::Badlands),
            (0.35, 0.65, 0.20, BiomeId::Badlands),
            (0.30, 0.78, 0.20, BiomeId::Desert),
            (0.30, 0.55, 0.30, BiomeId::Savanna),
            (0.10, 0.75, 0.70, BiomeId::Jungle),
            (0.40, 0.50, 0.75, BiomeId::Swamp),
            (0.40, 0.50, 0.40, BiomeId::Plains),
            (0.40, 0.50, 0.55, BiomeId::TemperateForest),
        ];
        for &(lat, temp, moist, expected) in &samples {
            assert_eq!(
                classify_biome(lat, temp, moist),
                expected,
                "lat={lat}, temp={temp}, moist={moist}"
            );
        }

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
        for &biome in &all_biomes {
            let has_prop = (0..20).any(|i| pick_biome_prop(biome, i as f32 * 0.04).is_some());
            assert!(has_prop, "{biome:?} en az bir dekorasyon objesi secebilmeli");
        }
    }
