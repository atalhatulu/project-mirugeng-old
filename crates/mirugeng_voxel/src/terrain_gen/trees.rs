use crate::greedy_mesher::{PaddedChunk, PADDED_SIZE};
use crate::material;

#[inline]
#[allow(clippy::too_many_arguments)]
pub(super) fn stamp_coarse_tree(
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
        ProcTreeKind::Palm => (3.2, 0.76),
        ProcTreeKind::Cherry => (3.9, 0.54),
        ProcTreeKind::Redwood => (4.4, 0.42),
    };
    if base_y > ty + h + 1.5 || base_y + chunk_m < ty - 0.5 {
        return;
    }

    let trunk_r = if kind == ProcTreeKind::Redwood {
        (0.62f32).max(voxel_m * 0.75)
    } else if kind == ProcTreeKind::Birch {
        base_r.max(voxel_m * 0.75)
    } else if kind == ProcTreeKind::Palm {
        (0.24f32).max(voxel_m * 0.75)
    } else {
        (0.32f32).max(voxel_m * 0.75)
    };
    let is_pine = kind == ProcTreeKind::Pine || kind == ProcTreeKind::Redwood;
    let is_acacia = kind == ProcTreeKind::Acacia;
    let is_palm = kind == ProcTreeKind::Palm;
    let is_willow = kind == ProcTreeKind::WeepingWillow;
    let trunk_top = if is_pine {
        h * 0.90
    } else if is_acacia {
        h * 0.78
    } else if is_palm {
        h * 0.88
    } else {
        h * (trunk_frac + 0.18).min(0.92)
    };
    let canopy_bot = h * trunk_frac;
    let canopy_mid = if is_acacia {
        h * 0.85
    } else if is_palm {
        h * 0.88
    } else {
        (canopy_bot + h) * 0.5
    };
    let canopy_half_y = if is_acacia {
        (h * 0.11).max(0.55)
    } else if is_palm {
        (h * 0.14).max(0.75)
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
                    } else if is_palm {
                        // Palmiye tacı: gövde tepesinden ışınsal sarkan yaprak demetleri
                        let ny = (rel_y - canopy_mid) / canopy_half_y;
                        let frond_mod = 0.72 + 0.28 * (ang * 6.0 + base_yaw).cos();
                        let eff_r = crown_r * frond_mod;
                        let r_norm2 = d2_xz / (eff_r * eff_r) + ny * ny;
                        r_edge = r_norm2.sqrt();
                        r_norm2 <= 0.82 + h_j * 0.20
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
#[cfg_attr(not(test), allow(dead_code))]
pub(super) fn emit_tree(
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
