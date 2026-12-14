//! 1 km Ada için manzaralı doğuş noktası ve güvenli zemin üstü doğuş kontrolü.

use glam::Vec3;
use mirugeng_voxel::{
    island_seed_basis, sample_landscape_height_m, EditableMicroWorld, LANDSCAPE_WATER_Y_M,
};

/// 1 km Ada üzerinde seed-dönüşlü güney çayırında düz ve güvenli bir nokta seçip
/// kuzeydeki taşlık dağa bakan başlangıç `(feet, target)` ikilisini döndürür.
pub fn find_scenic_spawn(seed: u64) -> (Vec3, Vec3) {
    let (ca, sa) = island_seed_basis(seed);
    let to_world = |lx: f32, lz: f32| -> (f32, f32) { (lx * ca + lz * sa, -lx * sa + lz * ca) };
    let mut best_score = f32::NEG_INFINITY;
    let (def_x, def_z) = to_world(45.0, 155.0);
    let mut best_pos = Vec3::new(def_x, LANDSCAPE_WATER_Y_M + 12.0, def_z);
    for gz in 6..=17 {
        for gx in -11..=11 {
            let lx = gx as f32 * 14.0;
            let lz = gz as f32 * 14.0;
            let (cx, cz) = to_world(lx, lz);
            let h = sample_landscape_height_m(cx, cz, seed);
            if !(LANDSCAPE_WATER_Y_M + 3.5..=LANDSCAPE_WATER_Y_M + 28.0).contains(&h) {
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
            let score = 20.0
                - slope * 35.0
                - ((lx - 35.0).abs() * 0.04)
                - ((lz - 160.0).abs() * 0.05)
                + (h - LANDSCAPE_WATER_Y_M).min(16.0) * 0.45;
            if score > best_score {
                best_score = score;
                best_pos = Vec3::new(cx, h + 1.6, cz);
            }
        }
    }
    let (mx, mz) = to_world(25.0, -155.0);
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
        y -= 0.125;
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
