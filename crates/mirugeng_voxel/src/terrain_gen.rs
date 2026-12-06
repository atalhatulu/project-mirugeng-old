//! 12.5 cm / 50 cm / 2.0 m micro-voxel arazi, mağara, ağaç ve biyom objesi chunk üretimi.

use crate::greedy_mesher::{PaddedChunk, GREEDY_CHUNK_SIZE, LANDSCAPE_WATER_Y_M, PADDED_SIZE};
use crate::material;
use crate::terrain_noise::{
    chunk_has_potential_cave, hash2_seed, sample_cave_override, sample_landscape_height_m,
    sample_planet_climate,
};

/// Gerçek 12.5 cm / 25 cm voksel çimen, çiçek, taş/kaya ve ağaç üretimi aktif.
const ENABLE_FLORA_AND_TREES: bool = true;

#[inline]
#[allow(clippy::too_many_arguments)]
fn stamp_coarse_tree(
    chunk: &mut PaddedChunk,
    kind: crate::procedural_trees::ProcTreeKind,
    tree_seed: u64,
    tx: f32,
    ty: f32,
    tz: f32,
    base_x: f32,
    base_y: f32,
    base_z: f32,
    voxel_m: f32,
    chunk_m: f32,
    snow_dusted: bool,
) {
    use crate::procedural_trees::ProcTreeKind;
    let mut r = tree_seed ^ 0x9E37_79B9_7F4A_7C15;
    r ^= r >> 30;
    r = r.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    r ^= r >> 27;
    let u0 = ((r >> 40) as f32) / ((1u32 << 24) as f32);
    let (trunk_mat, leaf_mat, h_min, h_max, crown_r, trunk_frac): (u8, u8, f32, f32, f32, f32) =
        match kind {
        ProcTreeKind::Oak => (material::WOOD, material::LEAVES, 9.0, 14.2, 3.8, 0.56),
        ProcTreeKind::Birch => (material::BIRCH_WOOD, material::BIRCH_LEAVES, 8.0, 12.4, 2.8, 0.62),
        ProcTreeKind::AutumnOak => (material::WOOD, material::AUTUMN_LEAVES, 8.4, 13.4, 3.6, 0.56),
        ProcTreeKind::WeepingWillow => (material::WOOD, material::LEAVES, 8.6, 12.6, 4.2, 0.48),
        ProcTreeKind::Pine => (material::WOOD, material::LEAVES, 9.8, 15.6, 3.1, 0.32),
        ProcTreeKind::Jungle => (material::WOOD, material::LEAVES, 12.4, 17.6, 4.8, 0.66),
        ProcTreeKind::Acacia => (material::WOOD, material::LEAVES, 7.0, 10.6, 4.2, 0.72),
    };
    let h = h_min + u0 * (h_max - h_min);
    if base_y > ty + h + 1.0 || base_y + chunk_m < ty - 0.5 {
        return;
    }

    let trunk_r = (0.32f32).max(voxel_m * 0.55);
    let trunk_top = h * (trunk_frac + 0.18).min(0.92);
    let canopy_bot = h * trunk_frac;
    let canopy_mid = (canopy_bot + h) * 0.5;
    let canopy_half_y = ((h - canopy_bot) * 0.5).max(1.2);

    let lx0 = (((tx - crown_r - base_x) / voxel_m).floor() as i32 + 1)
        .clamp(0, PADDED_SIZE as i32 - 1) as usize;
    let lx1 = (((tx + crown_r - base_x) / voxel_m).ceil() as i32 + 1)
        .clamp(0, PADDED_SIZE as i32 - 1) as usize;
    let lz0 = (((tz - crown_r - base_z) / voxel_m).floor() as i32 + 1)
        .clamp(0, PADDED_SIZE as i32 - 1) as usize;
    let lz1 = (((tz + crown_r - base_z) / voxel_m).ceil() as i32 + 1)
        .clamp(0, PADDED_SIZE as i32 - 1) as usize;
    let ly0 = (((ty - 0.2 - base_y) / voxel_m).floor() as i32 + 1)
        .clamp(0, PADDED_SIZE as i32 - 1) as usize;
    let ly1 = (((ty + h - base_y) / voxel_m).ceil() as i32 + 1)
        .clamp(0, PADDED_SIZE as i32 - 1) as usize;

    let trunk_r2 = trunk_r * trunk_r;
    let is_pine = kind == ProcTreeKind::Pine;
    for lz in lz0..=lz1 {
        let dz = base_z + (lz as f32 - 0.5) * voxel_m - tz;
        let dz2 = dz * dz;
        for lx in lx0..=lx1 {
            let dx = base_x + (lx as f32 - 0.5) * voxel_m - tx;
            let d2_xz = dx * dx + dz2;
            let in_trunk_xz = d2_xz <= trunk_r2;
            for ly in ly0..=ly1 {
                let rel_y = base_y + (ly as f32 - 0.5) * voxel_m - ty;
                if rel_y < -0.2 || rel_y > h {
                    continue;
                }
                if in_trunk_xz && rel_y <= trunk_top {
                    chunk.set(lx, ly, lz, trunk_mat);
                    continue;
                }
                if rel_y >= canopy_bot && chunk.get(lx, ly, lz) == material::AIR {
                    let in_leaf = if is_pine {
                        let t = ((rel_y - canopy_bot) / (h - canopy_bot)).clamp(0.0, 1.0);
                        let r_cone = crown_r * (1.0 - t * 0.88);
                        d2_xz <= r_cone * r_cone
                    } else {
                        let ny = (rel_y - canopy_mid) / canopy_half_y;
                        let r_norm2 = d2_xz / (crown_r * crown_r) + ny * ny;
                        let h_j = (((lx as u32).wrapping_mul(73856093)
                            ^ (ly as u32).wrapping_mul(19349663)
                            ^ (lz as u32).wrapping_mul(83492791))
                            & 0xFF) as f32
                            / 255.0;
                        r_norm2 <= 0.78 + h_j * 0.30
                    };
                    if in_leaf {
                        let mat = if snow_dusted && rel_y > canopy_mid {
                            material::SNOW
                        } else {
                            leaf_mat
                        };
                        chunk.set(lx, ly, lz, mat);
                    }
                }
            }
        }
    }
}

#[inline]
#[allow(clippy::too_many_arguments)]
fn emit_tree(
    chunk: &mut PaddedChunk,
    kind: crate::procedural_trees::ProcTreeKind,
    tree_seed: u64,
    tx: f32,
    ty: f32,
    tz: f32,
    base_x: f32,
    base_y: f32,
    base_z: f32,
    voxel_m: f32,
    chunk_m: f32,
    seed_hash: i32,
    snow_dusted: bool,
    high_detail: bool,
) {
    if high_detail {
        let skel = crate::procedural_trees::build_tree_skeleton(kind, tree_seed, voxel_m);
        if base_y <= ty + skel.total_height + 1.0 && base_y + chunk_m >= ty - 0.5 {
            crate::procedural_trees::stamp_procedural_tree(
                chunk,
                &skel,
                tx,
                ty,
                tz,
                base_x,
                base_y,
                base_z,
                voxel_m,
                seed_hash,
                snow_dusted,
            );
        }
    } else {
        stamp_coarse_tree(
            chunk,
            kind,
            tree_seed,
            tx,
            ty,
            tz,
            base_x,
            base_y,
            base_z,
            voxel_m,
            chunk_m,
            snow_dusted,
        );
    }
}

/// Bir `(cx, cy, cz)` chunk'ını verilen `voxel_m` ölçeğinde üretir (yakın 12.5cm + orta 50cm + uzak 2m).
pub fn generate_landscape_chunk(
    cx: i32,
    cy: i32,
    cz: i32,
    voxel_m: f32,
    seed: u64,
    detail_flora: bool,
) -> PaddedChunk {
    generate_landscape_chunk_ex(cx, cy, cz, voxel_m, seed, detail_flora, false)
}

pub fn generate_landscape_chunk_ex(
    cx: i32,
    cy: i32,
    cz: i32,
    voxel_m: f32,
    seed: u64,
    detail_flora: bool,
    fill_underground_stone: bool,
) -> PaddedChunk {
    let mut chunk = PaddedChunk::new_empty();
    let chunk_m = GREEDY_CHUNK_SIZE as f32 * voxel_m;
    let base_x = cx as f32 * chunk_m;
    let base_y = cy as f32 * chunk_m;
    let base_z = cz as f32 * chunk_m;

    // 1. Önce 34x34 yükseklik haritasını hesapla ve tamamen hava veya tamamen yeraltı chunk'larını erken atla!
    let mut heights = [0.0f32; PADDED_SIZE * PADDED_SIZE];
    let mut max_h = LANDSCAPE_WATER_Y_M;
    let mut min_h = f32::MAX;
    for lz in 0..PADDED_SIZE {
        let wz = base_z + (lz as f32 - 0.5) * voxel_m;
        for lx in 0..PADDED_SIZE {
            let wx = base_x + (lx as f32 - 0.5) * voxel_m;
            let h = sample_landscape_height_m(wx, wz, seed);
            heights[lx + lz * PADDED_SIZE] = h;
            if h > max_h {
                max_h = h;
            }
            if h < min_h {
                min_h = h;
            }
        }
    }

    let sky_margin = if ENABLE_FLORA_AND_TREES && voxel_m <= 1.05 {
        20.0
    } else {
        voxel_m * 2.0
    };
    // Tamamen gökyüzünde (hava) VEYA tamamen yerin altında gömülü (sıfır dış yüz -> 5x hızlı akış!)
    if base_y > max_h + sky_margin {
        return chunk;
    }
    let caves_enabled = voxel_m <= 0.30;
    if base_y + chunk_m < min_h - voxel_m * 2.5
        && (!caves_enabled || !chunk_has_potential_cave(base_x, base_y, base_z, chunk_m, max_h, seed))
    {
        return if fill_underground_stone {
            PaddedChunk::new_filled(material::STONE)
        } else {
            chunk
        };
    }

    let flora_on = ENABLE_FLORA_AND_TREES && detail_flora;

    // 2. Saf arazi, kaya katmanları, sahil, su ve 3B mağaralar/kristal grottolar
    if base_y - voxel_m <= max_h.max(LANDSCAPE_WATER_Y_M) {
        for lz in 0..PADDED_SIZE {
            let wz = base_z + (lz as f32 - 0.5) * voxel_m;
            for lx in 0..PADDED_SIZE {
                let wx = base_x + (lx as f32 - 0.5) * voxel_m;
                let surf_h = heights[lx + lz * PADDED_SIZE];
                let col_top = surf_h.max(LANDSCAPE_WATER_Y_M);
                if base_y - voxel_m > col_top {
                    continue;
                }

                // Yerel eğim (dik uçurumlarda çimen yerine katmanlı kaya çıkar!)
                let hx = heights[lx.min(PADDED_SIZE - 2) + 1 + lz * PADDED_SIZE];
                let hz = heights[lx + (lz.min(PADDED_SIZE - 2) + 1) * PADDED_SIZE];
                let slope = ((hx - surf_h).abs() + (hz - surf_h).abs()) / voxel_m;

                let _ = flora_on;
                let (abs_lat_c, temp_c, moist_c, _) = sample_planet_climate(wx, wz, surf_h, seed);
                let is_desert_c = moist_c < 0.24 && temp_c > 0.56;
                let is_polar_ice_c = abs_lat_c > 0.968;

                let max_ly = (((col_top - base_y) / voxel_m + 0.5).floor() as isize + 1)
                    .clamp(0, PADDED_SIZE as isize - 1) as usize;
                for ly in 0..=max_ly {
                    let wy = base_y + (ly as f32 - 0.5) * voxel_m;
                    if wy <= surf_h {
                        if caves_enabled {
                            if let Some(cave_mat) =
                                sample_cave_override(wx, wy, wz, surf_h, slope, seed)
                            {
                                if cave_mat != material::AIR {
                                    chunk.set(lx, ly, lz, cave_mat);
                                }
                                continue;
                            }
                        }
                        let depth = surf_h - wy;
                        let mat = if temp_c < 0.09 && slope < 1.85 && depth < 3.5 {
                            material::SNOW
                        } else if (is_desert_c
                            || (surf_h < LANDSCAPE_WATER_Y_M + 2.8 && abs_lat_c < 0.88))
                            && slope < 1.35
                            && depth < 2.4
                        {
                            // Subtropikal çöller ve kutup dışı sıcak kıyı kumsalları
                            material::SAND
                        } else if slope > 1.35 || surf_h > 460.0 || depth > 2.2 {
                            let strata = (wy * 0.18 + (wx + wz) * 0.012).sin();
                            if wy < 46.0 || slope > 2.25 || (surf_h > 400.0 && strata > 0.25) {
                                material::BASALT
                            } else if moist_c > 0.56 && depth < 1.6 && surf_h < 220.0 {
                                material::MOSS_STONE
                            } else {
                                material::STONE
                            }
                        } else if depth < voxel_m * 1.4 {
                            material::GRASS
                        } else {
                            material::DIRT
                        };
                        chunk.set(lx, ly, lz, mat);
                    } else if wy <= LANDSCAPE_WATER_Y_M {
                        if is_polar_ice_c && wy > LANDSCAPE_WATER_Y_M - 1.2 {
                            // Kutup deniz buzu tabakası (Arktik / Antarktika buz kütlesi)
                            chunk.set(lx, ly, lz, material::SNOW);
                        } else {
                            chunk.set(lx, ly, lz, material::WATER);
                        }
                    }
                }
            }
        }
    }

    // 3. VoxelPrefab Ağaçlar (Çam, Meşe, Kaktüs) ve Kaya Kütleleri (LOD 0..3'e kadar kesintisiz silüet!)
    if ENABLE_FLORA_AND_TREES && voxel_m <= 1.05 {
        #[derive(Clone, Copy)]
        enum VoxelPrefab {
            Pine,
            Oak,
            Cactus,
            Boulder,
        }

        let cell_m = 8.5f32;
        let min_tcx = ((base_x - 8.6) / cell_m).floor() as i32;
        let max_tcx = ((base_x + chunk_m + 8.6) / cell_m).floor() as i32;
        let min_tcz = ((base_z - 8.6) / cell_m).floor() as i32;
        let max_tcz = ((base_z + chunk_m + 8.6) / cell_m).floor() as i32;

        for tcz in min_tcz..=max_tcz {
            for tcx in min_tcx..=max_tcx {
                let h0 = hash2_seed(tcx, tcz, seed ^ 0x7777);
                if h0 < 0.36 {
                    continue;
                }
                let jx = hash2_seed(tcx, tcz, seed ^ 0x8888) * 5.0 - 2.5;
                let jz = hash2_seed(tcx, tcz, seed ^ 0x9999) * 5.0 - 2.5;
                let tx = (tcx as f32 + 0.5) * cell_m + jx;
                let tz = (tcz as f32 + 0.5) * cell_m + jz;

                // Doğuş noktasını (0, 0) açık bırak
                if (tx * tx + tz * tz).sqrt() < 7.0 {
                    continue;
                }

                let ty = sample_landscape_height_m(tx, tz, seed);
                if ty < LANDSCAPE_WATER_Y_M + 1.2 || ty > 1020.0 {
                    continue;
                }
                if base_y > ty + 28.0 || base_y + chunk_m < ty - 0.5 {
                    continue;
                }
                let thx = sample_landscape_height_m(tx + 1.5, tz, seed);
                let thz = sample_landscape_height_m(tx, tz + 1.5, seed);
                let t_slope = ((thx - ty).abs() + (thz - ty).abs()) / 1.5;
                let (lat_t, temp_t, moist_t, _) = sample_planet_climate(tx, tz, ty, seed);
                let biome =
                    crate::biome_gen::classify_biome_dithered(lat_t, temp_t, moist_t, tx, tz, seed);

                // Hücrelerin ~%20'sinde biyom dekorasyon objesi (mantar, kamp ateşi, harabe, çöl anıtı, buz dikiti) — yalnızca LOD 0
                if h0 < 0.56 {
                    if !flora_on || t_slope > 0.55 {
                        continue;
                    }
                    let h_prop = hash2_seed(tcx, tcz, seed ^ 0x3D91);
                    if let Some(prop) = crate::biome_gen::pick_biome_prop(biome, h_prop) {
                        if base_y <= ty + prop.max_height_m() + 0.5 && base_y + chunk_m >= ty - 0.5
                        {
                            let yaw = hash2_seed(tcx, tcz, seed ^ 0xB412) * std::f32::consts::TAU;
                            crate::biome_gen::stamp_biome_prop(
                                &mut chunk, prop, tx, ty, tz, base_x, base_y, base_z, voxel_m,
                                yaw,
                            );
                        }
                    }
                    continue;
                }
                if t_slope > 0.95 {
                    continue;
                }

                let tree_seed = seed
                    ^ ((tcx as i64 as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15))
                    ^ ((tcz as i64 as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9));

                if biome == crate::biome_gen::BiomeId::TemperateForest {
                    let h_feat = hash2_seed(tcx, tcz, seed ^ 0x4F1B);
                    let feat = crate::biome_gen::pick_temperate_feature(h_feat);
                    let proc_kind = match feat {
                        crate::biome_gen::ForestFeature::Oak => {
                            Some(crate::procedural_trees::ProcTreeKind::Oak)
                        }
                        crate::biome_gen::ForestFeature::Birch => {
                            Some(crate::procedural_trees::ProcTreeKind::Birch)
                        }
                        crate::biome_gen::ForestFeature::AutumnOak => {
                            Some(crate::procedural_trees::ProcTreeKind::AutumnOak)
                        }
                        crate::biome_gen::ForestFeature::WeepingWillow => {
                            Some(crate::procedural_trees::ProcTreeKind::WeepingWillow)
                        }
                        _ => None,
                    };
                    if let Some(pk) = proc_kind {
                        emit_tree(
                            &mut chunk,
                            pk,
                            tree_seed,
                            tx,
                            ty,
                            tz,
                            base_x,
                            base_y,
                            base_z,
                            voxel_m,
                            chunk_m,
                            tcx.wrapping_mul(17) ^ tcz.wrapping_mul(31),
                            false,
                            flora_on,
                        );
                        continue;
                    } else {
                        if !flora_on {
                            continue;
                        }
                        let feat_h = match feat {
                            crate::biome_gen::ForestFeature::FallenLog => 1.2,
                            _ => 1.3 + hash2_seed(tcx, tcz, seed ^ 0xAAAA) * 1.1,
                        };
                        if base_y <= ty + feat_h + 1.5 && base_y + chunk_m >= ty - 0.5 {
                            let max_r = 2.6f32;
                            let trunk_r = (0.28f32).max(voxel_m * 0.60);
                            let yaw = hash2_seed(tcx, tcz, seed ^ 0xCAFE) * std::f32::consts::TAU;
                            let lx0 = (((tx - max_r - base_x) / voxel_m).floor() as i32 + 1)
                                .clamp(0, PADDED_SIZE as i32 - 1) as usize;
                            let lx1 = (((tx + max_r - base_x) / voxel_m).ceil() as i32 + 1)
                                .clamp(0, PADDED_SIZE as i32 - 1) as usize;
                            let lz0 = (((tz - max_r - base_z) / voxel_m).floor() as i32 + 1)
                                .clamp(0, PADDED_SIZE as i32 - 1) as usize;
                            let lz1 = (((tz + max_r - base_z) / voxel_m).ceil() as i32 + 1)
                                .clamp(0, PADDED_SIZE as i32 - 1) as usize;
                            let ly0 = (((ty - base_y) / voxel_m).floor() as i32 + 1)
                                .clamp(0, PADDED_SIZE as i32 - 1) as usize;
                            let ly1 = (((ty + feat_h - base_y) / voxel_m).ceil() as i32 + 1)
                                .clamp(0, PADDED_SIZE as i32 - 1) as usize;
                            crate::biome_gen::stamp_temperate_feature(
                                &mut chunk, feat, tx, ty, tz, base_x, base_y, base_z, voxel_m,
                                feat_h, trunk_r, yaw, lx0, lx1, ly0, ly1, lz0, lz1,
                            );
                        }
                        continue;
                    }
                }

                let is_desert = moist_t < 0.24 && temp_t > 0.54;
                if h0 >= 0.65
                    && !is_desert
                    && matches!(
                        biome,
                        crate::biome_gen::BiomeId::Jungle
                            | crate::biome_gen::BiomeId::Savanna
                            | crate::biome_gen::BiomeId::Taiga
                    )
                {
                    let pk = match biome {
                        crate::biome_gen::BiomeId::Jungle => {
                            if hash2_seed(tcx, tcz, seed ^ 0x4F1B) < 0.72 {
                                crate::procedural_trees::ProcTreeKind::Jungle
                            } else {
                                crate::procedural_trees::ProcTreeKind::WeepingWillow
                            }
                        }
                        crate::biome_gen::BiomeId::Savanna => {
                            crate::procedural_trees::ProcTreeKind::Acacia
                        }
                        crate::biome_gen::BiomeId::Taiga => {
                            if hash2_seed(tcx, tcz, seed ^ 0x4F1B) < 0.24 {
                                crate::procedural_trees::ProcTreeKind::Birch
                            } else {
                                crate::procedural_trees::ProcTreeKind::Pine
                            }
                        }
                        _ => unreachable!(),
                    };
                    let snow_pine = pk == crate::procedural_trees::ProcTreeKind::Pine
                        && (temp_t < 0.26 || ty > 380.0);
                    emit_tree(
                        &mut chunk,
                        pk,
                        tree_seed,
                        tx,
                        ty,
                        tz,
                        base_x,
                        base_y,
                        base_z,
                        voxel_m,
                        chunk_m,
                        tcx.wrapping_mul(23) ^ tcz.wrapping_mul(37),
                        snow_pine,
                        flora_on,
                    );
                    continue;
                }

                let prefab = if h0 < 0.65 && (ty > 380.0 || temp_t < 0.25 || is_desert) {
                    VoxelPrefab::Boulder
                } else if is_desert {
                    if h0 < 0.86 {
                        continue;
                    }
                    VoxelPrefab::Cactus
                } else if temp_t < 0.14 {
                    continue;
                } else if temp_t < 0.38 || ty > 420.0 {
                    VoxelPrefab::Pine
                } else if hash2_seed(tcx, tcz, seed ^ 0xBEEF) < 0.35 {
                    VoxelPrefab::Pine
                } else {
                    VoxelPrefab::Oak
                };

                let tree_h = match prefab {
                    VoxelPrefab::Boulder => 1.2 + hash2_seed(tcx, tcz, seed ^ 0xAAAA) * 1.4,
                    VoxelPrefab::Cactus => 2.8 + hash2_seed(tcx, tcz, seed ^ 0xAAAA) * 1.6,
                    VoxelPrefab::Oak => {
                        emit_tree(
                            &mut chunk,
                            crate::procedural_trees::ProcTreeKind::Oak,
                            tree_seed,
                            tx,
                            ty,
                            tz,
                            base_x,
                            base_y,
                            base_z,
                            voxel_m,
                            chunk_m,
                            tcx.wrapping_mul(17) ^ tcz.wrapping_mul(31),
                            false,
                            flora_on,
                        );
                        continue;
                    }
                    VoxelPrefab::Pine => {
                        let snow_pine = temp_t < 0.26 || ty > 380.0;
                        emit_tree(
                            &mut chunk,
                            crate::procedural_trees::ProcTreeKind::Pine,
                            tree_seed,
                            tx,
                            ty,
                            tz,
                            base_x,
                            base_y,
                            base_z,
                            voxel_m,
                            chunk_m,
                            tcx.wrapping_mul(19) ^ tcz.wrapping_mul(29),
                            snow_pine,
                            flora_on,
                        );
                        continue;
                    }
                };
                if base_y > ty + tree_h + 1.5 || base_y + chunk_m < ty - 0.5 {
                    continue;
                }

                let trunk_r = (0.28f32).max(voxel_m * 0.60);
                let max_canopy_r = match prefab {
                    VoxelPrefab::Boulder => 1.4,
                    VoxelPrefab::Cactus => 0.9,
                    VoxelPrefab::Oak | VoxelPrefab::Pine => unreachable!(),
                };

                let lx0 = (((tx - max_canopy_r - base_x) / voxel_m).floor() as i32 + 1)
                    .clamp(0, PADDED_SIZE as i32 - 1) as usize;
                let lx1 = (((tx + max_canopy_r - base_x) / voxel_m).ceil() as i32 + 1)
                    .clamp(0, PADDED_SIZE as i32 - 1) as usize;
                let lz0 = (((tz - max_canopy_r - base_z) / voxel_m).floor() as i32 + 1)
                    .clamp(0, PADDED_SIZE as i32 - 1) as usize;
                let lz1 = (((tz + max_canopy_r - base_z) / voxel_m).ceil() as i32 + 1)
                    .clamp(0, PADDED_SIZE as i32 - 1) as usize;
                let ly0 = (((ty - base_y) / voxel_m).floor() as i32 + 1)
                    .clamp(0, PADDED_SIZE as i32 - 1) as usize;
                let ly1 = (((ty + tree_h - base_y) / voxel_m).ceil() as i32 + 1)
                    .clamp(0, PADDED_SIZE as i32 - 1) as usize;

                let cactus_yaw = hash2_seed(tcx, tcz, seed ^ 0x51A7) * std::f32::consts::TAU;
                let (cyaw, syaw) = (cactus_yaw.cos(), cactus_yaw.sin());

                for lz in lz0..=lz1 {
                    let wz = base_z + (lz as f32 - 0.5) * voxel_m;
                    let dz = wz - tz;
                    for lx in lx0..=lx1 {
                        let wx = base_x + (lx as f32 - 0.5) * voxel_m;
                        let dx = wx - tx;
                        let rdx = dx * cyaw + dz * syaw;
                        let rdz = -dx * syaw + dz * cyaw;
                        let dist_xz = (dx * dx + dz * dz).sqrt();
                        for ly in ly0..=ly1 {
                            let wy = base_y + (ly as f32 - 0.5) * voxel_m;
                            let rel_y = wy - ty;
                            if rel_y < 0.0 || rel_y > tree_h {
                                continue;
                            }
                            match prefab {
                                VoxelPrefab::Boulder => {
                                    let ry = rel_y / tree_h;
                                    let r_rock = max_canopy_r * (1.0 - ry * 0.72);
                                    if dist_xz <= r_rock && chunk.get(lx, ly, lz) == material::AIR {
                                        chunk.set(lx, ly, lz, material::STONE);
                                    }
                                }
                                VoxelPrefab::Cactus => {
                                    let in_stem = dist_xz <= trunk_r * 1.1;
                                    let in_arm_r = ((rdx - 0.55).hypot(rdz) <= trunk_r * 0.85 && rel_y > tree_h * 0.35 && rel_y < tree_h * 0.78)
                                        || (rdz.abs() <= trunk_r * 0.85 && rdx > 0.0 && rdx < 0.55 && (rel_y - tree_h * 0.35).abs() < 0.25);
                                    let in_arm_l = ((rdx + 0.52).hypot(rdz) <= trunk_r * 0.85 && rel_y > tree_h * 0.45 && rel_y < tree_h * 0.85)
                                        || (rdz.abs() <= trunk_r * 0.85 && rdx < 0.0 && rdx > -0.52 && (rel_y - tree_h * 0.45).abs() < 0.25);
                                    if (in_stem || in_arm_r || in_arm_l) && chunk.get(lx, ly, lz) == material::AIR {
                                        chunk.set(lx, ly, lz, material::LEAVES);
                                    }
                                }
                                VoxelPrefab::Oak | VoxelPrefab::Pine => unreachable!(),
                            }
                        }
                    }
                }
            }
        }
    }

    chunk
}
