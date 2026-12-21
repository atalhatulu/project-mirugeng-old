use super::*;

#[test]
fn test_classify_biome_default_island_mode() {
    // Tek biyom Alp adası kilidi: classify_biome tüm koordinatlarda tutarlı TemperateForest döner
    let samples = [
        (0.97, 0.50, 0.50),
        (0.20, 0.10, 0.50),
        (0.50, 0.25, 0.50),
        (0.10, 0.78, 0.12),
        (0.40, 0.50, 0.55),
    ];
    for &(lat, temp, moist) in &samples {
        assert_eq!(
            classify_biome(lat, temp, moist),
            BiomeId::TemperateForest,
            "lat={lat}, temp={temp}, moist={moist}"
        );
    }
}
