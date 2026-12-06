//! 12.5 cm / 50 cm / 2.0 m micro-voxel arazi, mağara, ağaç ve biyom objesi chunk üretimi.

use crate::biome_gen::BiomeId;
use crate::greedy_mesher::{PaddedChunk, GREEDY_CHUNK_SIZE, LANDSCAPE_WATER_Y_M, PADDED_SIZE};
use crate::material;
use crate::terrain_noise::{
    chunk_has_potential_cave, hash2_seed, sample_cave_override_with_water, sample_landscape_full_m,
    sample_landscape_height_m, sample_planet_climate,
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
    use crate::procedural_trees::{sample_tree_dims, ProcTreeKind};
    let (trunk_mat, leaf_mat, base_r, base_yaw, _lean_x, _lean_z, h, _rng) =
        sample_tree_dims(kind, tree_seed);
    let (crown_r, trunk_frac): (f32, f32) = match kind {
        ProcTreeKind::Oak => (3.8, 0.56),
        ProcTreeKind::Birch => (2.8, 0.62),
        ProcTreeKind::AutumnOak => (3.6, 0.56),
        ProcTreeKind::WeepingWillow => (4.3, 0.52),
        ProcTreeKind::Pine => (3.8, 0.24),
        ProcTreeKind::Jungle => (5.4, 0.66),
        ProcTreeKind::Acacia => (4.6, 0.74),
    };
    if base_y > ty + h + 1.5 || base_y + chunk_m < ty - 0.5 {
        return;
    }

    let trunk_r = if kind == ProcTreeKind::Birch {
        base_r.max(voxel_m * 0.75)
    } else {
        (0.32f32).max(voxel_m * 0.75)
    };
    let is_pine = kind == ProcTreeKind::Pine;
    let is_acacia = kind == ProcTreeKind::Acacia;
    let is_willow = kind == ProcTreeKind::WeepingWillow;
    let trunk_top = if is_pine {
        h * 0.90
    } else if is_acacia {
        h * 0.78
    } else {
        h * (trunk_frac + 0.18).min(0.92)
    };
    let canopy_bot = h * trunk_frac;
    let canopy_mid = if is_acacia {
        h * 0.85
    } else {
        (canopy_bot + h) * 0.5
    };
    let canopy_half_y = if is_acacia {
        (h * 0.11).max(0.55)
    } else {
        ((h - canopy_bot) * 0.5).max(1.0)
    };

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
    for lz in lz0..=lz1 {
        let wz = base_z + (lz as f32 - 0.5) * voxel_m;
        let dz = wz - tz;
        let dz2 = dz * dz;
        let wz_i = (wz * 2.0).floor() as i32;
        for lx in lx0..=lx1 {
            let wx = base_x + (lx as f32 - 0.5) * voxel_m;
            let dx = wx - tx;
            let d2_xz = dx * dx + dz2;
            let in_trunk_xz = d2_xz <= trunk_r2;
            let wx_i = (wx * 2.0).floor() as i32;
            let ang = dz.atan2(dx);
            for ly in ly0..=ly1 {
                let wy = base_y + (ly as f32 - 0.5) * voxel_m;
                let rel_y = wy - ty;
                if rel_y < -0.2 || rel_y > h {
                    continue;
                }
                if in_trunk_xz && rel_y <= trunk_top {
                    chunk.set(lx, ly, lz, trunk_mat);
                    continue;
                }
                if chunk.get(lx, ly, lz) != material::AIR {
                    continue;
                }

                // Dünya koordinatına bağlı pürüz gürültüsü (LOD 1..3 arası tutarlı taç kenarı)
                let wy_i = (wy * 2.0).floor() as i32;
                let h_j = (((wx_i.wrapping_mul(73856093)
                    ^ wy_i.wrapping_mul(19349663)
                    ^ wz_i.wrapping_mul(83492791)) as u32)
                    & 0xFF) as f32
                    / 255.0;

                // Salkım Söğüt: ana taç altında gövde çevresinde sarkan yaprak perdesi eteği
                let in_willow_skirt = is_willow
                    && rel_y >= 1.2
                    && rel_y < canopy_bot + 0.6
                    && d2_xz >= (crown_r * 0.52).powi(2)
                    && d2_xz <= (crown_r * 0.96).powi(2)
                    && ((ang * 7.0 + base_yaw).sin() + (h_j - 0.5) * 0.8) > -0.10;

                let mut r_edge = 0.0f32;
                let mut tier_top_edge = false;
                let in_leaf = if in_willow_skirt {
                    true
                } else if rel_y >= canopy_bot {
                    if is_pine {
                        let t = ((rel_y - canopy_bot) / (h - canopy_bot)).clamp(0.0, 1.0);
                        let tier_phase = (rel_y * 2.1).sin();
                        let arm_mod = 0.78 + 0.24 * (ang * 4.0 + base_yaw + (rel_y * 0.9).floor()).cos();
                        let tier_mod = 0.82 + 0.22 * tier_phase;
                        let r_cone = (crown_r * (1.0 - t * 0.88) * arm_mod * tier_mod).max(0.35);
                        let dist_xz = d2_xz.sqrt();
                        r_edge = if r_cone > 0.01 { dist_xz / r_cone } else { 0.0 };
                        tier_top_edge = tier_phase > 0.15 || t > 0.72;
                        dist_xz <= r_cone
                    } else if is_acacia {
                        // Yayvan düz Akasya şemsiye tablası
                        let ny = (rel_y - canopy_mid) / canopy_half_y;
                        let r_norm2 = d2_xz / (crown_r * crown_r) + ny * ny;
                        r_edge = r_norm2.sqrt();
                        r_norm2 <= 0.84 + h_j * 0.24
                    } else {
                        let ny = (rel_y - canopy_mid) / canopy_half_y;
                        let r_norm2 = d2_xz / (crown_r * crown_r) + ny * ny;
                        r_edge = r_norm2.sqrt();
                        r_norm2 <= 0.78 + h_j * 0.30
                    }
                } else {
                    false
                };

                if in_leaf {
                    // Karlı çam: tüm üst yarıyı katı beyaz koni yapmak yerine yalnızca üst dal uçlarına serp
                    let mat = if snow_dusted
                        && !in_willow_skirt
                        && tier_top_edge
                        && r_edge > 0.62
                        && h_j > 0.38
                    {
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
    if high_detail || voxel_m <= 1.05 {
        // LOD 0..3 (0.125 m .. 1.0 m): aynı prosedürel iskelet + yaprak rafları kullanılır;
        // ağaç şekli LOD geçişinde değişmez ve chunk sınırında ikiye bölünmez, yalnızca voksel boyutu büyür.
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
    generate_landscape_chunk_ex(cx, cy, cz, voxel_m, seed, detail_flora, false, true)
}

pub fn generate_landscape_chunk_ex(
    cx: i32,
    cy: i32,
    cz: i32,
    voxel_m: f32,
    seed: u64,
    detail_flora: bool,
    fill_underground_stone: bool,
    caves_allowed: bool,
) -> PaddedChunk {
    let mut chunk = PaddedChunk::new_empty();
    let chunk_m = GREEDY_CHUNK_SIZE as f32 * voxel_m;
    let base_x = cx as f32 * chunk_m;
    let base_y = cy as f32 * chunk_m;
    let base_z = cz as f32 * chunk_m;

    // 1. Önce 34x34 yükseklik, nehir ve yerel su seviyesi haritasını hesapla; tamamen hava veya yeraltı chunk'larını erken atla!
    let mut heights = [0.0f32; PADDED_SIZE * PADDED_SIZE];
    let mut river_factors = [0.0f32; PADDED_SIZE * PADDED_SIZE];
    let mut water_ys = [LANDSCAPE_WATER_Y_M; PADDED_SIZE * PADDED_SIZE];
    let mut max_h = LANDSCAPE_WATER_Y_M;
    let mut max_water_y = LANDSCAPE_WATER_Y_M;
    let mut min_water_y = f32::MAX;
    let mut min_h = f32::MAX;
    for lz in 0..PADDED_SIZE {
        let wz = base_z + (lz as f32 - 0.5) * voxel_m;
        for lx in 0..PADDED_SIZE {
            let wx = base_x + (lx as f32 - 0.5) * voxel_m;
            let (h, rf, wy_local) = sample_landscape_full_m(wx, wz, seed);
            heights[lx + lz * PADDED_SIZE] = h;
            river_factors[lx + lz * PADDED_SIZE] = rf;
            water_ys[lx + lz * PADDED_SIZE] = wy_local;
            if h > max_h {
                max_h = h;
            }
            if wy_local > max_water_y {
                max_water_y = wy_local;
            }
            if wy_local < min_water_y {
                min_water_y = wy_local;
            }
            if h < min_h {
                min_h = h;
            }
        }
    }

    // Gerçek 3B voksel ağaçlar LOD 0..6 (<= 8.0 m voksel, ~1.5 km+ ufuk!) boyunca aktif; yakında 2D kart yok
    let sky_margin = if ENABLE_FLORA_AND_TREES && voxel_m <= 8.5 {
        22.0
    } else {
        voxel_m * 2.0
    };
    // Tamamen gökyüzünde (hava) VEYA tamamen yerin altında gömülü (sıfır dış yüz -> 5x hızlı akış!)
    if base_y > max_h.max(max_water_y) + sky_margin {
        return chunk;
    }
    let caves_enabled = if caves_allowed {
        voxel_m <= 0.30
    } else {
        // Yüzey modunda LOD 1+ mağaralar kapalı; LOD 0'da yalnızca yüzey yakını eğimli girişler
        voxel_m <= 0.15
    };
    if base_y + chunk_m < min_h - voxel_m * 2.5
        && (!caves_enabled
            || !caves_allowed
            || !chunk_has_potential_cave(base_x, base_y, base_z, chunk_m, max_h, min_water_y, seed))
    {
        return if fill_underground_stone {
            PaddedChunk::new_filled(material::STONE)
        } else {
            chunk
        };
    }

    let flora_on = ENABLE_FLORA_AND_TREES && detail_flora;

    // 2. Saf arazi, kaya katmanları, sahil, su ve 3B mağaralar/kristal grottolar
    if base_y - voxel_m <= max_h.max(max_water_y) {
        for lz in 0..PADDED_SIZE {
            let wz = base_z + (lz as f32 - 0.5) * voxel_m;
            for lx in 0..PADDED_SIZE {
                let wx = base_x + (lx as f32 - 0.5) * voxel_m;
                let surf_h = heights[lx + lz * PADDED_SIZE];
                let local_water_y = water_ys[lx + lz * PADDED_SIZE];
                let col_top = surf_h.max(local_water_y);
                if base_y - voxel_m > col_top {
                    continue;
                }

                // Yerel eğim (dik uçurumlarda çimen yerine katmanlı kaya çıkar!)
                let hx = heights[lx.min(PADDED_SIZE - 2) + 1 + lz * PADDED_SIZE];
                let hz = heights[lx + (lz.min(PADDED_SIZE - 2) + 1) * PADDED_SIZE];
                let slope = ((hx - surf_h).abs() + (hz - surf_h).abs()) / voxel_m;

                let _ = flora_on;
                let (abs_lat_c, temp_c, moist_c, _) = sample_planet_climate(wx, wz, surf_h, seed);
                let biome_c =
                    crate::biome_gen::classify_biome_dithered(abs_lat_c, temp_c, moist_c, wx, wz, seed);
                let river_f = river_factors[lx + lz * PADDED_SIZE];
                let is_polar_ice_c = abs_lat_c > 0.955 || (abs_lat_c > 0.88 && temp_c < 0.14);
                let is_high_lake_shore =
                    local_water_y > LANDSCAPE_WATER_Y_M + 0.5 && surf_h <= local_water_y + 1.5;
                let is_river_bed =
                    (river_f > 0.28 && surf_h <= local_water_y + 1.5) || is_high_lake_shore;
                let is_coastal_beach = !is_river_bed
                    && local_water_y <= LANDSCAPE_WATER_Y_M + 0.5
                    && biome_c != BiomeId::Tundra
                    && !is_polar_ice_c
                    && surf_h >= local_water_y - 3.5
                    && surf_h <= local_water_y + 2.5;
                let surf_thick = if voxel_m >= 16.0 {
                    voxel_m * 0.7
                } else {
                    voxel_m * 1.35
                };
                let rock_moss_patch =
                    ((wx * 0.17).sin() * (wz * 0.19).cos() + (wx * 0.07 - wz * 0.11).sin()) * 0.5;

                let max_ly = (((col_top - base_y) / voxel_m + 0.5).floor() as isize + 1)
                    .clamp(0, PADDED_SIZE as isize - 1) as usize;
                for ly in 0..=max_ly {
                    let wy = base_y + (ly as f32 - 0.5) * voxel_m;
                    if wy <= surf_h {
                        if caves_enabled {
                            if let Some(cave_mat) = sample_cave_override_with_water(
                                wx,
                                wy,
                                wz,
                                surf_h,
                                local_water_y,
                                slope,
                                seed,
                                caves_allowed,
                            ) {
                                if cave_mat != material::AIR {
                                    chunk.set(lx, ly, lz, cave_mat);
                                }
                                continue;
                            }
                        }
                        let depth = surf_h - wy;
                        let mat = if (temp_c < 0.11 || abs_lat_c > 0.955)
                            && slope < 1.85
                            && depth < 3.5
                        {
                            material::SNOW
                        } else if (biome_c == BiomeId::Tundra || temp_c < 0.16)
                            && slope < 1.35
                            && depth < surf_thick.max(1.5)
                        {
                            if temp_c < 0.14 && rock_moss_patch > 0.15 {
                                material::SNOW
                            } else {
                                material::TUNDRA_GROUND
                            }
                        } else if is_river_bed && depth < 2.2 {
                            if moist_c > 0.42 && rock_moss_patch > 0.20 {
                                material::MOSS_STONE
                            } else {
                                material::WET_GRAVEL
                            }
                        } else if surf_h < local_water_y - 3.5 {
                            if wy < 44.0 || surf_h < 42.0 {
                                material::BASALT
                            } else if surf_h > local_water_y - 5.5 && depth < 1.2 {
                                material::WET_GRAVEL
                            } else {
                                material::STONE
                            }
                        } else if (biome_c == BiomeId::Desert || is_coastal_beach)
                            && slope < 1.30
                            && depth < 2.4
                        {
                            material::SAND
                        } else if slope > 1.25 || surf_h > 440.0 || depth > surf_thick.max(2.0) {
                            let strata = (wy * 0.18 + (wx + wz) * 0.012).sin();
                            if biome_c == BiomeId::Desert && surf_h < 340.0 && depth < 16.0 {
                                material::RED_SANDSTONE
                            } else if wy < 46.0
                                || slope > 2.25
                                || (surf_h > 400.0 && strata > 0.25)
                            {
                                material::BASALT
                            } else if matches!(
                                biome_c,
                                BiomeId::TemperateForest | BiomeId::Taiga | BiomeId::Jungle
                            ) && depth < 1.8
                                && surf_h < 280.0
                                && (biome_c == BiomeId::Jungle
                                    || moist_c > 0.44
                                    || rock_moss_patch > 0.05)
                            {
                                material::MOSS_STONE
                            } else {
                                material::STONE
                            }
                        } else if depth < surf_thick {
                            match biome_c {
                                BiomeId::Tundra => material::TUNDRA_GROUND,
                                BiomeId::Savanna => material::SAVANNA_GRASS,
                                BiomeId::Taiga => {
                                    if slope > 0.85 && rock_moss_patch > 0.0 {
                                        material::MOSS_STONE
                                    } else {
                                        material::TAIGA_GRASS
                                    }
                                }
                                BiomeId::Jungle => {
                                    if slope > 0.88 && rock_moss_patch > 0.0 {
                                        material::MOSS_STONE
                                    } else {
                                        material::JUNGLE_GRASS
                                    }
                                }
                                BiomeId::Desert => material::SAND,
                                BiomeId::TemperateForest => {
                                    if slope > 0.90 && rock_moss_patch > 0.05 {
                                        material::MOSS_STONE
                                    } else if moist_c > 0.66 && surf_h > 130.0 {
                                        material::MOSS_TURF
                                    } else {
                                        material::GRASS
                                    }
                                }
                            }
                        } else if biome_c == BiomeId::Desert {
                            material::RED_SANDSTONE
                        } else {
                            material::DIRT
                        };
                        chunk.set(lx, ly, lz, mat);
                    } else if wy <= local_water_y {
                        if is_polar_ice_c && wy > local_water_y - 1.2 {
                            let ice_mat = if wy > local_water_y - 0.35 {
                                material::SNOW
                            } else {
                                material::PACKED_ICE
                            };
                            chunk.set(lx, ly, lz, ice_mat);
                        } else {
                            chunk.set(lx, ly, lz, material::WATER);
                        }
                    }
                }
            }
        }
    }

    // 3. VoxelPrefab Ağaçlar & Kaya Kütleleri: LOD 0..6 (<= 8.0 m) boyunca gerçek 3B voksel ağaç silüetleri!
    if ENABLE_FLORA_AND_TREES && voxel_m <= 8.5 {
        #[derive(Clone, Copy)]
        enum VoxelPrefab {
            Pine,
            Oak,
            Cactus,
            Boulder,
        }

        let cell_m = 8.5f32;
        let min_tcx = ((base_x - 11.6) / cell_m).floor() as i32;
        let max_tcx = ((base_x + chunk_m + 11.6) / cell_m).floor() as i32;
        let min_tcz = ((base_z - 11.6) / cell_m).floor() as i32;
        let max_tcz = ((base_z + chunk_m + 11.6) / cell_m).floor() as i32;

        for tcz in min_tcz..=max_tcz {
            for tcx in min_tcx..=max_tcx {
                if voxel_m > 2.05 && ((tcx & 1) != 0 || (tcz & 1) != 0) {
                    continue;
                }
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

                let (ty, _, local_wy_t) = sample_landscape_full_m(tx, tz, seed);
                if ty < local_wy_t + 1.2 || ty > 1020.0 {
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
                    if let Some(mut prop) = crate::biome_gen::pick_biome_prop(biome, h_prop) {
                        // Vaha palmiyesi yalnızca nemli vaha / kıyı yakınında çıkar; kuru kum tepelerinde anıta çevir
                        if prop == crate::biome_gen::BiomeProp::OasisPalmBoulder
                            && moist_t < 0.28
                            && ty > local_wy_t + 5.0
                        {
                            prop = if biome == BiomeId::Desert {
                                crate::biome_gen::BiomeProp::DesertCairn
                            } else {
                                crate::biome_gen::BiomeProp::RuinsPillar
                            };
                        }
                        if base_y <= ty + prop.max_height_m() + 0.5 && base_y + chunk_m >= ty - 1.35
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
                        // Eğimli yamaçlarda devrilmiş kütüğün ucu havada kalmasın; dik yamaçta yosunlu kayaya çevir
                        let safe_feat = if feat == crate::biome_gen::ForestFeature::FallenLog
                            && t_slope > 0.35
                        {
                            crate::biome_gen::ForestFeature::MossyBoulder
                        } else {
                            feat
                        };
                        let feat_h = match safe_feat {
                            crate::biome_gen::ForestFeature::FallenLog => 1.2,
                            _ => 1.3 + hash2_seed(tcx, tcz, seed ^ 0xAAAA) * 1.1,
                        };
                        if base_y <= ty + feat_h + 1.5 && base_y + chunk_m >= ty - 1.35 {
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
                            let ly0 = (((ty - 1.25 - base_y) / voxel_m).floor() as i32 + 1)
                                .clamp(0, PADDED_SIZE as i32 - 1) as usize;
                            let ly1 = (((ty + feat_h - base_y) / voxel_m).ceil() as i32 + 1)
                                .clamp(0, PADDED_SIZE as i32 - 1) as usize;
                            crate::biome_gen::stamp_temperate_feature(
                                &mut chunk, safe_feat, tx, ty, tz, base_x, base_y, base_z, voxel_m,
                                feat_h, trunk_r, yaw, lx0, lx1, ly0, ly1, lz0, lz1,
                            );
                        }
                        continue;
                    }
                }

                let is_desert = biome == BiomeId::Desert;
                if h0 >= 0.65
                    && !is_desert
                    && matches!(
                        biome,
                        BiomeId::Jungle | BiomeId::Savanna | BiomeId::Taiga
                    )
                {
                    let pk = match biome {
                        BiomeId::Jungle => {
                            if hash2_seed(tcx, tcz, seed ^ 0x4F1B) < 0.72 {
                                crate::procedural_trees::ProcTreeKind::Jungle
                            } else {
                                crate::procedural_trees::ProcTreeKind::WeepingWillow
                            }
                        }
                        BiomeId::Savanna => crate::procedural_trees::ProcTreeKind::Acacia,
                        BiomeId::Taiga => {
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

                let prefab = if h0 < 0.65 && (ty > 380.0 || biome == BiomeId::Tundra || is_desert) {
                    VoxelPrefab::Boulder
                } else if is_desert {
                    if h0 < 0.86 {
                        continue;
                    }
                    VoxelPrefab::Cactus
                } else if biome == BiomeId::Tundra {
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
                                        chunk.set(lx, ly, lz, material::CACTUS);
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::procedural_trees::ProcTreeKind;

    #[test]
    fn test_emit_tree_keeps_procedural_shape_across_lod1_and_lod2() {
        let tree_seed = 0x1234_5678_9ABC_DEF0u64;
        for &vox_m in &[0.125f32, 0.25, 0.50, 1.0] {
            let chunk_m = GREEDY_CHUNK_SIZE as f32 * vox_m;
            let mut c_emit = PaddedChunk::new_empty();
            emit_tree(
                &mut c_emit,
                ProcTreeKind::Oak,
                tree_seed,
                16.0,
                0.0,
                16.0,
                0.0,
                0.0,
                0.0,
                vox_m,
                chunk_m,
                42,
                false,
                false, // detail_flora = false (LOD 1..3 simülasyonu)
            );
            let mut c_proc = PaddedChunk::new_empty();
            let skel = crate::procedural_trees::build_tree_skeleton(ProcTreeKind::Oak, tree_seed, vox_m);
            crate::procedural_trees::stamp_procedural_tree(
                &mut c_proc,
                &skel,
                16.0,
                0.0,
                16.0,
                0.0,
                0.0,
                0.0,
                vox_m,
                42,
                false,
            );
            assert_eq!(
                c_emit.voxels, c_proc.voxels,
                "voxel_m={vox_m} icin emit_tree prosedurel agacla birebir ayni olmali"
            );
        }
    }
}
