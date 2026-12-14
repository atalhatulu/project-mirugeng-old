//! Doğuş noktası seçimi, biyom keşif ışınlanması (`F9`) ve rastgele tohum üretimi.

use glam::Vec3;
use mirugeng_voxel::biome_gen::{classify_biome, BiomeId};
use mirugeng_voxel::greedy_mesher::sample_planet_climate;
use mirugeng_voxel::{
    sample_landscape_height_m, EditableMicroWorld, LANDSCAPE_WATER_Y_M,
};

pub const DISCOVERY_TARGETS: [(BiomeId, &str); 10] = [
    (BiomeId::Plains, "PLAINS / BLOSSOM"),
    (BiomeId::TemperateForest, "FOREST / ARCH"),
    (BiomeId::Taiga, "TAIGA / REDWOOD"),
    (BiomeId::Swamp, "SWAMP / WILLOW"),
    (BiomeId::Jungle, "JUNGLE / MUSHROOM"),
    (BiomeId::Savanna, "SAVANNA / CAMPFIRE"),
    (BiomeId::Desert, "DESERT / OASIS"),
    (BiomeId::Badlands, "BADLANDS / CANYON"),
    (BiomeId::Tundra, "TUNDRA / ICE SPIRE"),
    (BiomeId::Volcanic, "VOLCANIC / BASALT"),
];

/// Verilen başlangıç noktasından dışa doğru çok-ölçekli spiral taramayla hedef biyomda
/// su üstünde güvenli bir kara noktası bulur (`F9` hızlı keşif ışınlanması).
pub fn find_biome_teleport_target(origin: Vec3, seed: u64, target: BiomeId) -> Option<Vec3> {
    let check_candidate = |wx: f32, wz: f32| -> Option<Vec3> {
        let h_m = sample_landscape_height_m(wx, wz, seed);
        if h_m < LANDSCAPE_WATER_Y_M + 2.0 {
            return None;
        }
        let (abs_lat, temp, moisture, _) = sample_planet_climate(wx, wz, h_m, seed);
        if classify_biome(abs_lat, temp, moisture) == target {
            Some(Vec3::new(wx, h_m + 1.5, wz))
        } else {
            None
        }
    };

    let dirs: [(f32, f32); 8] = [
        (1.0, 0.0),
        (-1.0, 0.0),
        (0.0, 1.0),
        (0.0, -1.0),
        (0.707, 0.707),
        (0.707, -0.707),
        (-0.707, 0.707),
        (-0.707, -0.707),
    ];

    for &step in &[128.0f32, 512.0, 2_048.0, 8_192.0, 32_768.0] {
        for ring in 1..=8 {
            let r = step * ring as f32;
            for &(dx, dz) in &dirs {
                if let Some(pos) = check_candidate(origin.x + dx * r, origin.z + dz * r) {
                    return Some(pos);
                }
            }
        }
    }

    for ring in 1..=48 {
        let dist = ring as f32 * 45_000.0;
        for &(dx, dz) in &dirs {
            if let Some(pos) = check_candidate(dx * dist, dz * dist) {
                return Some(pos);
            }
        }
    }

    // Nadir/dar iklim cepleri (Volcanic, Badlands, Swamp) için altın-açılı gezegen spirali yedeği
    let planet_r = mirugeng_voxel::active_world_gen_config().planet_radius_m();
    let max_span = planet_r * std::f32::consts::PI;
    const GOLDEN_ANGLE: f32 = 2.399_963_2;
    let total = 2048usize;
    for i in 0..total {
        let frac = ((i as f32 + 0.5) / total as f32).sqrt();
        let r = frac * max_span;
        let theta = i as f32 * GOLDEN_ANGLE;
        if let Some(pos) = check_candidate(theta.cos() * r, theta.sin() * r) {
            return Some(pos);
        }
    }

    None
}

/// Başlangıçta su kenarına/biyom manzarasına bakan yüksek, düz ve güvenli bir seyir noktası seçer.
pub fn find_scenic_spawn(seed: u64) -> (Vec3, Vec3) {
    if mirugeng_voxel::is_water_test_scene(seed) {
        let sx = 22.0f32;
        let sz = 14.0f32;
        let sy = sample_landscape_height_m(sx, sz, seed).max(LANDSCAPE_WATER_Y_M + 1.5) + 2.0;
        return (Vec3::new(sx, sy, sz), Vec3::new(-6.0, 64.0, -2.0));
    }
    if mirugeng_voxel::active_world_gen_config().is_island_mode() {
        // 1 km Ada v2: seed-dönüşlü güney çayırında (yerel lz = 90..260) düz ve yüksekçe bir nokta seç,
        // kuzeydeki taşlık dağa ve iç göle baksın!
        let (ca, sa) = mirugeng_voxel::island_seed_basis(seed);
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
                let score = 20.0 - slope * 35.0 - ((lx - 35.0).abs() * 0.04) - ((lz - 160.0).abs() * 0.05)
                    + (h - LANDSCAPE_WATER_Y_M).min(16.0) * 0.45;
                if score > best_score {
                    best_score = score;
                    best_pos = Vec3::new(cx, h + 1.6, cz);
                }
            }
        }
        let (mx, mz) = to_world(25.0, -155.0);
        let mtn_y = sample_landscape_height_m(mx, mz, seed).max(LANDSCAPE_WATER_Y_M + 40.0);
        return (best_pos, Vec3::new(mx, mtn_y * 0.72, mz));
    }
    let mut best_score = f32::NEG_INFINITY;
    let mut best_pos = Vec3::new(-8.0, LANDSCAPE_WATER_Y_M + 4.0, 8.0);
    let mut best_dir = Vec3::new(0.7, 0.0, -0.7).normalize();

    let dirs: [(f32, f32); 8] = [
        (1.0, 0.0),
        (-1.0, 0.0),
        (0.0, 1.0),
        (0.0, -1.0),
        (0.707, 0.707),
        (0.707, -0.707),
        (-0.707, 0.707),
        (-0.707, -0.707),
    ];

    for gz in -16..=16 {
        for gx in -16..=16 {
            let cx = gx as f32 * 16.0;
            let cz = gz as f32 * 16.0;
            let h = sample_landscape_height_m(cx, cz, seed);
            if !(LANDSCAPE_WATER_Y_M + 3.0..=LANDSCAPE_WATER_Y_M + 32.0).contains(&h) {
                continue;
            }

            let hx1 = sample_landscape_height_m(cx + 2.5, cz, seed);
            let hx0 = sample_landscape_height_m(cx - 2.5, cz, seed);
            let hz1 = sample_landscape_height_m(cx, cz + 2.5, seed);
            let hz0 = sample_landscape_height_m(cx, cz - 2.5, seed);
            let max_diff = (h - hx1)
                .abs()
                .max((h - hx0).abs())
                .max((h - hz1).abs())
                .max((h - hz0).abs());
            if max_diff > 3.2 {
                continue;
            }

            let elev_above = h - LANDSCAPE_WATER_Y_M;
            let elev_score = 18.0 - (elev_above - 12.0).abs() * 0.9;
            let flat_score = (3.2 - max_diff) * 4.0;

            let mut water_bonus = 0.0f32;
            let mut look_dir = Vec3::new(0.7, 0.0, -0.7).normalize();
            let mut lowest_h = h;
            for &(dx, dz) in &dirs {
                for &dist in &[24.0f32, 48.0, 72.0] {
                    let nx = cx + dx * dist;
                    let nz = cz + dz * dist;
                    let nh = sample_landscape_height_m(nx, nz, seed);
                    let nwy =
                        mirugeng_voxel::terrain_noise::sample_local_water_y_m(nx, nz, seed);
                    if nh < nwy - 0.5 {
                        let w_score = if dist < 55.0 { 26.0 } else { 18.0 };
                        if w_score > water_bonus {
                            water_bonus = w_score;
                            look_dir = Vec3::new(dx, 0.0, dz);
                        }
                    }
                    if nh < lowest_h {
                        lowest_h = nh;
                        if water_bonus <= 0.0 {
                            look_dir = Vec3::new(dx, 0.0, dz);
                        }
                    }
                }
            }

            let dist_pen = (cx * cx + cz * cz).sqrt() * 0.015;
            let score = elev_score + flat_score + water_bonus - dist_pen;
            if score > best_score {
                best_score = score;
                best_pos = Vec3::new(cx, h + 0.65, cz);
                best_dir = look_dir;
            }
        }
    }

    if best_score == f32::NEG_INFINITY {
        let h = sample_landscape_height_m(-8.0, 8.0, seed).max(LANDSCAPE_WATER_Y_M + 2.0);
        best_pos = Vec3::new(-8.0, h + 0.65, 8.0);
    }
    let look_target = Vec3::new(
        best_pos.x + best_dir.x * 64.0,
        (LANDSCAPE_WATER_Y_M + 2.0).max(best_pos.y - 3.5),
        best_pos.z + best_dir.z * 64.0,
    );
    (best_pos, look_target)
}

/// Oyuncunun ayak ve baş konumunun asla katı voksel içine gömülmemesini garanti eder.
pub fn ensure_safe_spawn_above_world(world: &EditableMicroWorld, mut feet: Vec3) -> Vec3 {
    for _ in 0..32 {
        let low_solid = world.is_solid_at(feet + Vec3::Y * 0.35);
        let head_solid = world.is_solid_at(feet + Vec3::Y * 1.55);
        if !low_solid && !head_solid {
            break;
        }
        feet.y += 0.5;
    }
    feet
}

pub fn next_random_seed(current_seed: u64) -> u64 {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0x9E37_79B9_7F4A_7C15);
    let mut x = current_seed ^ nanos.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^= x >> 31;
    let s = (x % 899_999) + 100_000;
    if s == current_seed { s + 1 } else { s }
}

/// Rastgele dünya butonu için gezegen genelinde rastgele su üstü bir kara iniş noktası seçer.
pub fn find_random_planet_spawn(seed: u64) -> Vec3 {
    let mut rng = seed ^ 0x5A17_F00D_D1CE_0001;
    let mut next_u01 = || -> f32 {
        rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((rng >> 40) as f32) / ((1u32 << 24) as f32)
    };
    for _ in 0..96 {
        let ang = next_u01() * std::f32::consts::TAU;
        let dist = 12_000.0 + next_u01() * 1_650_000.0;
        let wx = ang.cos() * dist;
        let wz = ang.sin() * dist;
        let h = sample_landscape_height_m(wx, wz, seed);
        if (LANDSCAPE_WATER_Y_M + 2.5..=320.0).contains(&h) {
            return Vec3::new(wx, h + 1.5, wz);
        }
    }
    let (scenic, _) = find_scenic_spawn(seed);
    scenic
}

#[cfg(test)]
mod tests {
    use super::*;
    use mirugeng_voxel::DEFAULT_WORLD_SEED;
    use std::sync::Mutex;

    static SPAWN_CFG_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn test_find_scenic_spawn_is_above_water_and_surface() {
        let _guard = SPAWN_CFG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let prev = mirugeng_voxel::active_world_gen_config();
        mirugeng_voxel::set_active_world_gen_config(mirugeng_voxel::WorldGenConfig::default());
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
        mirugeng_voxel::set_active_world_gen_config(prev);
    }

    #[test]
    fn test_find_biome_teleport_target_finds_all_biomes_above_water() {
        let _guard = SPAWN_CFG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let prev = mirugeng_voxel::active_world_gen_config();
        mirugeng_voxel::set_active_world_gen_config(mirugeng_voxel::WorldGenConfig {
            size_idx: 4,
            sea_idx: 1,
            biome_idx: 0,
            mountain_idx: 1,
        });
        let origin = Vec3::new(0.0, LANDSCAPE_WATER_Y_M + 10.0, 0.0);
        for &(biome, label) in &DISCOVERY_TARGETS {
            let pos = find_biome_teleport_target(origin, DEFAULT_WORLD_SEED, biome)
                .unwrap_or_else(|| panic!("failed to find biome {label}"));
            let surf = sample_landscape_height_m(pos.x, pos.z, DEFAULT_WORLD_SEED);
            assert!(
                pos.y >= LANDSCAPE_WATER_Y_M + 2.0,
                "{label} underwater: {}",
                pos.y
            );
            assert!(pos.y >= surf + 0.5, "{label} buried: {} < {}", pos.y, surf);
        }
        mirugeng_voxel::set_active_world_gen_config(prev);
    }
}
