//! 1 km Ada için manzaralı doğuş noktası ve güvenli zemin üstü doğuş kontrolü.

use glam::Vec3;
use mirugeng_voxel::{
    sample_landscape_height_m, EditableMicroWorld, IslandBlueprint, LANDSCAPE_WATER_Y_M,
};

/// 1 km Ada üzerinde seed'e özel güney koyu/çayır kenarında düz ve güvenli bir nokta seçip
/// o seed'in ana taşlık dağına ve suyuna bakan `(feet, target)` ikilisini döndürür.
pub fn find_scenic_spawn(seed: u64) -> (Vec3, Vec3) {
    let bp = IslandBlueprint::from_seed(seed);
    let mut best_score = f32::NEG_INFINITY;
    let (def_x, def_z) = bp.to_world(90.0, 310.0);
    let mut best_pos = Vec3::new(def_x, LANDSCAPE_WATER_Y_M + 12.0, def_z);
    for gz in 4..=20 {
        for gx in -14..=14 {
            let lx = gx as f32 * 24.0;
            let lz = gz as f32 * 24.0;
            let (cx, cz) = bp.to_world(lx, lz);
            let h = sample_landscape_height_m(cx, cz, seed);
            if !(LANDSCAPE_WATER_Y_M + 2.5..=LANDSCAPE_WATER_Y_M + 28.0).contains(&h) {
                continue;
            }
            let hx1 = sample_landscape_height_m(cx + 2.5, cz, seed);
            let hx0 = sample_landscape_height_m(cx - 2.5, cz, seed);
            let hz1 = sample_landscape_height_m(cx, cz + 2.5, seed);
            let hz0 = sample_landscape_height_m(cx, cz - 2.5, seed);
            let slope = ((hx1 - hx0).abs() + (hz1 - hz0).abs()) / 5.0;
            if slope > 0.45 {
                continue;
            }
            // İç göle ve koya yakın, düz ve manzaralı bir nokta seç
            let d_lake = ((lx - bp.lake.0).powi(2) + (lz - bp.lake.1).powi(2)).sqrt();
            let lake_bonus = (1.0 - ((d_lake - (bp.lake.2 + 55.0)).abs() / 180.0)).clamp(0.0, 1.0) * 14.0;
            let score = 20.0
                - slope * 35.0
                - ((lz - 300.0).abs() * 0.02)
                + (h - LANDSCAPE_WATER_Y_M).min(16.0) * 0.40
                + lake_bonus;
            if score > best_score {
                best_score = score;
                best_pos = Vec3::new(cx, h + 1.6, cz);
            }
        }
    }
    let (mx, mz) = bp.to_world(bp.mtn_main.0, bp.mtn_main.1);
    let mtn_y = sample_landscape_height_m(mx, mz, seed).max(LANDSCAPE_WATER_Y_M + 40.0);
    (best_pos, Vec3::new(mx, mtn_y * 0.72, mz))
}

/// Oyuncunun gerçek LOD 0 voksellerinde blok içine gömülü başlamamasını garanti eder.
pub fn ensure_safe_spawn_above_world(world: &EditableMicroWorld, mut feet: Vec3) -> Vec3 {
    let mut y = feet.y + 4.0;
    let min_y = (feet.y - 6.0).max(LANDSCAPE_WATER_Y_M);
    while y >= min_y {
        if world.is_solid_at(Vec3::new(feet.x, y, feet.z)) {
            feet.y = y + 0.35;
            break;
        }
        y -= mirugeng_voxel::MICRO_VOXEL_M;
    }
    for _ in 0..48 {
        let low_solid = world.is_solid_at(feet + Vec3::Y * 0.25);
        let head_solid = world.is_solid_at(feet + Vec3::Y * 1.55);
        if !low_solid && !head_solid {
            break;
        }
        feet.y += 0.5;
    }
    feet
}

#[cfg(test)]
mod tests {
    use super::*;
    use mirugeng_voxel::DEFAULT_WORLD_SEED;

    #[test]
    fn test_find_scenic_spawn_is_above_water_and_surface() {
        for seed in [DEFAULT_WORLD_SEED, 123_456_789, 987_654_321] {
            let (feet, target) = find_scenic_spawn(seed);
            let surf = sample_landscape_height_m(feet.x, feet.z, seed);
            assert!(
                feet.y >= LANDSCAPE_WATER_Y_M + 2.0,
                "spawn below water for seed {seed}: {}",
                feet.y
            );
            assert!(
                feet.y >= surf + 0.4,
                "spawn buried under surface for seed {seed}: {} < {}",
                feet.y,
                surf
            );
            assert!((target - feet).length() > 10.0);
        }
    }
}
