//! 12.5 cm / 50 cm / 2.0 m micro-voxel arazi, mağara, ağaç ve biyom objesi chunk üretimi.

use crate::biome_gen::BiomeId;
use crate::greedy_mesher::{PaddedChunk, GREEDY_CHUNK_SIZE, LANDSCAPE_WATER_Y_M, PADDED_SIZE};
use crate::material;
use crate::terrain_noise::{
    chunk_has_potential_cave, hash2_seed, sample_cave_override_with_water, sample_landscape_full_m,
    sample_landscape_height_m, sample_planet_climate,
};

/// Taş, kaktüs, mantar ve ağaç gibi yüzey nesneleri artık arazi chunk'larına gömülmez;
/// arazi mesh'ini bölmeden bağımsız prosedürel GPU-instanced sistemde (`flora_gen`) çizilir.
const ENABLE_FLORA_AND_TREES: bool = false;
/// Prosedürel ağaçlar artık arazi chunk'larına gömülmez; chunk'tan bağımsız çok-LOD'lu instanced sistemde çizilir.
const ENABLE_TERRAIN_TREES: bool = false;
/// Düz dikey şelale perdesi şimdilik kapalı (gerçek dinamik sıvı akışı eklendiğinde açılacak).
const ENABLE_WATERFALL_CASCADES: bool = false;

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

/// `PaddedChunk` 2B sütun yükseklik, nehir ve su haritası (dikey `cy` chunk'ları arasında paylaşılır).
struct CachedColumnMap {
    key: (u64, u64, i32, i32, u32),
    heights: [f32; PADDED_SIZE * PADDED_SIZE],
    slopes: [f32; PADDED_SIZE * PADDED_SIZE],
    river_factors: [f32; PADDED_SIZE * PADDED_SIZE],
    water_ys: [f32; PADDED_SIZE * PADDED_SIZE],
    max_h: f32,
    min_h: f32,
    nbr_min_h: f32,
    max_water_y: f32,
    min_water_y: f32,
}

impl CachedColumnMap {
    fn empty() -> Self {
        Self {
            key: (0, 0, i32::MIN, i32::MIN, 0),
            heights: [0.0; PADDED_SIZE * PADDED_SIZE],
            slopes: [0.0; PADDED_SIZE * PADDED_SIZE],
            river_factors: [0.0; PADDED_SIZE * PADDED_SIZE],
            water_ys: [LANDSCAPE_WATER_Y_M; PADDED_SIZE * PADDED_SIZE],
            max_h: LANDSCAPE_WATER_Y_M,
            min_h: f32::MAX,
            nbr_min_h: f32::MAX,
            max_water_y: LANDSCAPE_WATER_Y_M,
            min_water_y: f32::MAX,
        }
    }
}

struct ColumnCacheRing {
    slots: Vec<CachedColumnMap>,
    next_evict: usize,
}

impl ColumnCacheRing {
    fn new() -> Self {
        let mut slots = Vec::with_capacity(16);
        for _ in 0..16 {
            slots.push(CachedColumnMap::empty());
        }
        Self {
            slots,
            next_evict: 0,
        }
    }
}

thread_local! {
    static COL_HEIGHT_CACHE: std::cell::RefCell<ColumnCacheRing> =
        std::cell::RefCell::new(ColumnCacheRing::new());
}

/// Dünya hizalı kaba ızgaradan bilineer yukarı-örnekleme (`LOD 0`: step=4 -> 10x10, `LOD 1`: step=2 -> 18x18).
/// Komşu chunk sınırları (`lx=32/33` ile `lx'=0/1`) aynı dünya düğümlerini paylaştığı için sıfır dikiş garantilidir.
fn compute_column_map(
    dst: &mut CachedColumnMap,
    cx: i32,
    cz: i32,
    voxel_m: f32,
    seed: u64,
) {
    let chunk_m = GREEDY_CHUNK_SIZE as f32 * voxel_m;
    let base_x = cx as f32 * chunk_m;
    let base_z = cz as f32 * chunk_m;
    let wgen_pack = crate::terrain_noise::active_world_gen_config().pack();
    dst.key = (seed, wgen_pack, cx, cz, voxel_m.to_bits());
    let mut max_h = LANDSCAPE_WATER_Y_M;
    let mut max_water_y = LANDSCAPE_WATER_Y_M;
    let mut min_water_y = f32::MAX;
    let mut min_h = f32::MAX;

    let step: usize = if voxel_m <= 0.15 {
        4
    } else if voxel_m <= 0.30 {
        2
    } else {
        1
    };

    let mut extra_hx = [0.0f32; PADDED_SIZE];
    let mut extra_hz = [0.0f32; PADDED_SIZE];

    if step == 1 {
        for lz in 0..PADDED_SIZE {
            let wz = base_z + (lz as f32 - 0.5) * voxel_m;
            for lx in 0..PADDED_SIZE {
                let wx = base_x + (lx as f32 - 0.5) * voxel_m;
                let (h, rf, wy_local) = sample_landscape_full_m(wx, wz, seed);
                let idx = lx + lz * PADDED_SIZE;
                dst.heights[idx] = h;
                dst.river_factors[idx] = rf;
                dst.water_ys[idx] = wy_local;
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
            let wx_edge = base_x + (PADDED_SIZE as f32 - 0.5) * voxel_m;
            extra_hx[lz] = sample_landscape_height_m(wx_edge, wz, seed);
        }
        let wz_edge = base_z + (PADDED_SIZE as f32 - 0.5) * voxel_m;
        for lx in 0..PADDED_SIZE {
            let wx = base_x + (lx as f32 - 0.5) * voxel_m;
            extra_hz[lx] = sample_landscape_height_m(wx, wz_edge, seed);
        }
    } else {
        // Düğüm indeksleri: k0 = 1 - step (-3 veya -1), her adımda +step -> sondan bir önceki düğüm 33, son düğüm 33+step
        // (+1 fazladan düğüm sayesinde lx/lz=33 kenar eğimi komşu chunk lx'/lz'=1 ile birebir aynıdır!)
        let knots = GREEDY_CHUNK_SIZE / step + 3; // step=4 -> 11, step=2 -> 19
        let mut kh = [0.0f32; 19 * 19];
        let mut krf = [0.0f32; 19 * 19];
        let mut kwy = [LANDSCAPE_WATER_Y_M; 19 * 19];
        let k0 = 1isize - step as isize;
        for kz in 0..knots {
            let lz_f = (k0 + (kz * step) as isize) as f32;
            let wz = base_z + (lz_f - 0.5) * voxel_m;
            for kx in 0..knots {
                let lx_f = (k0 + (kx * step) as isize) as f32;
                let wx = base_x + (lx_f - 0.5) * voxel_m;
                let ki = kx + kz * knots;
                if kx + 1 == knots || kz + 1 == knots {
                    kh[ki] = sample_landscape_height_m(wx, wz, seed);
                } else {
                    let (h, rf, wy_local) = sample_landscape_full_m(wx, wz, seed);
                    kh[ki] = h;
                    krf[ki] = rf;
                    kwy[ki] = wy_local;
                }
            }
        }

        let inv_step = 1.0 / step as f32;
        let sample_h_at = |lx: usize, lz: usize| -> f32 {
            let rel_z = (lz as isize - k0) as usize;
            let cz_i = (rel_z / step).min(knots - 2);
            let tz = (rel_z - cz_i * step) as f32 * inv_step;
            let rel_x = (lx as isize - k0) as usize;
            let cx_i = (rel_x / step).min(knots - 2);
            let tx = (rel_x - cx_i * step) as f32 * inv_step;
            let i00 = cx_i + cz_i * knots;
            let i10 = i00 + 1;
            let i01 = i00 + knots;
            let i11 = i01 + 1;
            let h0 = kh[i00] + (kh[i10] - kh[i00]) * tx;
            let h1 = kh[i01] + (kh[i11] - kh[i01]) * tx;
            h0 + (h1 - h0) * tz
        };

        for lz in 0..PADDED_SIZE {
            let rel_z = (lz as isize - k0) as usize;
            let cz_i = (rel_z / step).min(knots - 3);
            let tz = (rel_z - cz_i * step) as f32 * inv_step;
            let nz_near = if tz >= 0.5 { cz_i + 1 } else { cz_i };
            for lx in 0..PADDED_SIZE {
                let rel_x = (lx as isize - k0) as usize;
                let cx_i = (rel_x / step).min(knots - 3);
                let tx = (rel_x - cx_i * step) as f32 * inv_step;
                let nx_near = if tx >= 0.5 { cx_i + 1 } else { cx_i };

                let i00 = cx_i + cz_i * knots;
                let i10 = i00 + 1;
                let i01 = i00 + knots;
                let i11 = i01 + 1;

                let h0 = kh[i00] + (kh[i10] - kh[i00]) * tx;
                let h1 = kh[i01] + (kh[i11] - kh[i01]) * tx;
                let h = h0 + (h1 - h0) * tz;

                let r0 = krf[i00] + (krf[i10] - krf[i00]) * tx;
                let r1 = krf[i01] + (krf[i11] - krf[i01]) * tx;
                let rf = r0 + (r1 - r0) * tz;

                let w00 = kwy[i00];
                let wy_local = if w00 == kwy[i10] && w00 == kwy[i01] && w00 == kwy[i11] {
                    w00
                } else {
                    kwy[nx_near + nz_near * knots]
                };

                let idx = lx + lz * PADDED_SIZE;
                dst.heights[idx] = h;
                dst.river_factors[idx] = rf;
                dst.water_ys[idx] = wy_local;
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
            extra_hx[lz] = sample_h_at(PADDED_SIZE, lz);
        }
        for lx in 0..PADDED_SIZE {
            extra_hz[lx] = sample_h_at(lx, PADDED_SIZE);
        }
    }

    let inv_vox = 1.0 / voxel_m;
    for lz in 0..PADDED_SIZE {
        for lx in 0..PADDED_SIZE {
            let idx = lx + lz * PADDED_SIZE;
            let h = dst.heights[idx];
            let hx = if lx + 1 < PADDED_SIZE {
                dst.heights[idx + 1]
            } else {
                extra_hx[lz]
            };
            let hz = if lz + 1 < PADDED_SIZE {
                dst.heights[idx + PADDED_SIZE]
            } else {
                extra_hz[lx]
            };
            dst.slopes[idx] = ((hx - h).abs() + (hz - h).abs()) * inv_vox;
        }
    }

    // Komşu chunk'lardaki vadilerin yeraltından bakıldığında yan duvar boşluğu bırakmaması için dış çerçeve tabanı
    let mut nbr_min_h = min_h;
    for &(ox, oz) in &[
        (-0.5f32, 0.5f32),
        (1.5, 0.5),
        (0.5, -0.5),
        (0.5, 1.5),
        (-0.5, -0.5),
        (1.5, -0.5),
        (-0.5, 1.5),
        (1.5, 1.5),
    ] {
        let h = sample_landscape_height_m(base_x + ox * chunk_m, base_z + oz * chunk_m, seed);
        if h < nbr_min_h {
            nbr_min_h = h;
        }
    }

    dst.max_h = max_h;
    dst.min_h = min_h;
    dst.nbr_min_h = nbr_min_h;
    dst.max_water_y = max_water_y;
    dst.min_water_y = min_water_y;
}

/// Yüksek rakımlı nehir/göl suları (`local_water_y > LANDSCAPE_WATER_Y_M + 1.0` ve `surf_h < local_water_y`)
/// dik bir yokuş/uçurum düşüşüne komşu olduğunda, havada asılı su kesintisi yerine uçurum boyunca
/// aşağı dökülen dikey şelale su sütunları üretir.
#[cfg_attr(not(test), allow(dead_code))]
fn compute_waterfall_cascade_ys(
    heights: &[f32; PADDED_SIZE * PADDED_SIZE],
    water_ys: &[f32; PADDED_SIZE * PADDED_SIZE],
    voxel_m: f32,
) -> [f32; PADDED_SIZE * PADDED_SIZE] {
    let mut cascade = *water_ys;
    let passes = if voxel_m <= 0.30 { 2 } else { 1 };
    let steep_drop = (voxel_m * 0.65).max(0.10);
    let step_drop = (voxel_m * 0.35).min(0.40);

    for _ in 0..passes {
        let prev = cascade;
        for lz in 0..PADDED_SIZE {
            for lx in 0..PADDED_SIZE {
                let idx = lx + lz * PADDED_SIZE;
                let surf_h = heights[idx];
                let mut best_wy = prev[idx];

                const NEIGHBORS: [(isize, isize); 4] = [(-1, 0), (1, 0), (0, -1), (0, 1)];
                for (dx, dz) in NEIGHBORS {
                    let nx = lx as isize + dx;
                    let nz = lz as isize + dz;
                    if nx < 0
                        || nx >= PADDED_SIZE as isize
                        || nz < 0
                        || nz >= PADDED_SIZE as isize
                    {
                        continue;
                    }
                    let n_idx = nx as usize + nz as usize * PADDED_SIZE;
                    let n_wy = prev[n_idx];
                    if n_wy <= LANDSCAPE_WATER_Y_M + 1.0 {
                        continue;
                    }
                    let n_h = heights[n_idx];
                    if n_h >= n_wy {
                        continue;
                    }
                    if surf_h < n_h - steep_drop && n_wy - surf_h >= 1.0 && best_wy < n_wy - 0.5 {
                        best_wy = best_wy.max(n_wy - step_drop);
                    }
                }
                cascade[idx] = best_wy;
            }
        }
    }
    cascade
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

    // 1. Önce 34x34 yükseklik, nehir ve yerel su haritasını önbellekten al (veya kaba ızgaradan yukarı-örnekle);
    // tamamen hava veya yeraltı chunk'larını erken atla!
    let wgen_pack = crate::terrain_noise::active_world_gen_config().pack();
    let col_key = (seed, wgen_pack, cx, cz, voxel_m.to_bits());
    let mut heights = [0.0f32; PADDED_SIZE * PADDED_SIZE];
    let mut slopes = [0.0f32; PADDED_SIZE * PADDED_SIZE];
    let mut river_factors = [0.0f32; PADDED_SIZE * PADDED_SIZE];
    let mut water_ys = [LANDSCAPE_WATER_Y_M; PADDED_SIZE * PADDED_SIZE];
    let (max_h, min_h, nbr_min_h, max_water_y, min_water_y) = COL_HEIGHT_CACHE.with(|cell| {
        let mut ring = cell.borrow_mut();
        let slot_idx = if let Some(pos) = ring.slots.iter().position(|s| s.key == col_key) {
            pos
        } else {
            let idx = ring.next_evict;
            ring.next_evict = (ring.next_evict + 1) % ring.slots.len();
            compute_column_map(&mut ring.slots[idx], cx, cz, voxel_m, seed);
            idx
        };
        let slot = &ring.slots[slot_idx];
        heights.copy_from_slice(&slot.heights);
        slopes.copy_from_slice(&slot.slopes);
        river_factors.copy_from_slice(&slot.river_factors);
        water_ys.copy_from_slice(&slot.water_ys);
        (
            slot.max_h,
            slot.min_h,
            slot.nbr_min_h,
            slot.max_water_y,
            slot.min_water_y,
        )
    });

    // Yakın LOD 0..3 ağaçları GPU-instanced flora'dan çizilir; uzak LOD 4..6 (2..8 m) ormanları araziye pişirilir!
    let distant_terrain_trees = voxel_m >= 1.95 && voxel_m <= 8.5;
    let sky_margin = if ENABLE_FLORA_AND_TREES && (ENABLE_TERRAIN_TREES || distant_terrain_trees) {
        22.0
    } else if ENABLE_FLORA_AND_TREES && voxel_m <= 0.30 {
        6.0
    } else {
        voxel_m * 2.0
    };
    // Tamamen gökyüzünde (hava) VEYA tüm komşularıyla birlikte yerin altında gömülü chunk'ları erken atla
    if base_y > max_h.max(max_water_y) + sky_margin {
        return chunk;
    }
    let caves_enabled = if caves_allowed {
        voxel_m <= 1.05
    } else {
        // Yüzey modunda LOD 1+ mağaralar kapalı; LOD 0'da yalnızca yüzey yakını eğimli girişler
        voxel_m <= 0.15
    };
    let is_below_skipped = |top_y: f32, bot_y: f32| -> bool {
        if !caves_enabled {
            top_y < nbr_min_h - voxel_m * 2.5
        } else if !caves_allowed {
            top_y < nbr_min_h - 4.5
        } else {
            top_y < nbr_min_h - 15.0
                && !chunk_has_potential_cave(
                    base_x, bot_y, base_z, chunk_m, max_h, min_water_y, seed,
                )
        }
    };
    let underground_skip = is_below_skipped(base_y + chunk_m, base_y);
    if underground_skip {
        return if fill_underground_stone {
            PaddedChunk::new_filled(material::STONE)
        } else {
            chunk
        };
    }
    // Alttaki chunk atlandıysa (veya taban dışıysa), bu chunk'ın en alt yüzeyini (-Y) kapat ki
    // yeraltından/mağaradan yukarı bakınca dağların içi tek taraflı saydam görünüp gökyüzü sızdırmasın!
    let seal_bottom = !fill_underground_stone && is_below_skipped(base_y, base_y - chunk_m);
    let _ = min_h;

    let flora_on = ENABLE_FLORA_AND_TREES && detail_flora;

    // 2. Saf arazi, kaya katmanları, sahil, su, şelale dökümü ve 3B mağaralar/kristal grottolar
    if base_y - voxel_m <= max_h.max(max_water_y) {
        let cascade_water_ys = if ENABLE_WATERFALL_CASCADES && max_water_y > LANDSCAPE_WATER_Y_M + 1.0 {
            compute_waterfall_cascade_ys(&heights, &water_ys, voxel_m)
        } else {
            water_ys
        };
        // LOD 0..4 (<= 64 m chunk): iklim alanını dünya hizalı 4 köşeden örnekleyip bilineer ara değerle (289x daha az atlas araması!)
        let use_corner_climate = voxel_m <= 2.05;
        let corner_clim = if use_corner_climate {
            let wx_a = base_x + 0.5 * voxel_m;
            let wx_b = base_x + (GREEDY_CHUNK_SIZE as f32 + 0.5) * voxel_m;
            let wz_a = base_z + 0.5 * voxel_m;
            let wz_b = base_z + (GREEDY_CHUNK_SIZE as f32 + 0.5) * voxel_m;
            let c00 = sample_planet_climate(wx_a, wz_a, LANDSCAPE_WATER_Y_M, seed);
            let c10 = sample_planet_climate(wx_b, wz_a, LANDSCAPE_WATER_Y_M, seed);
            let c01 = sample_planet_climate(wx_a, wz_b, LANDSCAPE_WATER_Y_M, seed);
            let c11 = sample_planet_climate(wx_b, wz_b, LANDSCAPE_WATER_Y_M, seed);
            [(c00.0, c00.1, c00.2), (c10.0, c10.1, c10.2), (c01.0, c01.1, c01.2), (c11.0, c11.1, c11.2)]
        } else {
            [(0.0, 0.0, 0.0); 4]
        };
        let inv_chunk_cells = 1.0 / GREEDY_CHUNK_SIZE as f32;

        for lz in 0..PADDED_SIZE {
            let wz = base_z + (lz as f32 - 0.5) * voxel_m;
            let tz_c = (lz as f32 - 1.0) * inv_chunk_cells;
            for lx in 0..PADDED_SIZE {
                let wx = base_x + (lx as f32 - 0.5) * voxel_m;
                let col_idx = lx + lz * PADDED_SIZE;
                let surf_h = heights[col_idx];
                let local_water_y = water_ys[col_idx];
                let effective_water_y = cascade_water_ys[col_idx];
                let is_waterfall_col = effective_water_y > local_water_y + 0.01;
                let col_top = surf_h.max(effective_water_y);
                if base_y - voxel_m > col_top {
                    continue;
                }

                // Yerel eğim (sınır dahil tam dünya-hizalı eğim: dik uçurumlarda çimen yerine katmanlı kaya çıkar!)
                let slope = slopes[col_idx];

                let _ = flora_on;
                let (abs_lat_c, temp_c, moist_c) = if use_corner_climate {
                    let tx_c = (lx as f32 - 1.0) * inv_chunk_cells;
                    let lat0 = corner_clim[0].0 + (corner_clim[1].0 - corner_clim[0].0) * tx_c;
                    let lat1 = corner_clim[2].0 + (corner_clim[3].0 - corner_clim[2].0) * tx_c;
                    let lat = (lat0 + (lat1 - lat0) * tz_c).clamp(0.0, 1.0);

                    let tb0 = corner_clim[0].1 + (corner_clim[1].1 - corner_clim[0].1) * tx_c;
                    let tb1 = corner_clim[2].1 + (corner_clim[3].1 - corner_clim[2].1) * tx_c;
                    let tb = tb0 + (tb1 - tb0) * tz_c;
                    let alt_above = (surf_h - LANDSCAPE_WATER_Y_M).max(0.0);
                    // Alçak/orta tepelerde (<= 180 m) yükseklik yüzünden biyom şeritlenmesini önle;
                    // yalnızca gerçek yüksek dağ zirveleri serinlesin.
                    let high_alt = (alt_above - 180.0).max(0.0);
                    let temp = (tb - high_alt / 1400.0).clamp(0.0, 1.0);

                    let m0 = corner_clim[0].2 + (corner_clim[1].2 - corner_clim[0].2) * tx_c;
                    let m1 = corner_clim[2].2 + (corner_clim[3].2 - corner_clim[2].2) * tx_c;
                    let moist = (m0 + (m1 - m0) * tz_c).clamp(0.0, 1.0);
                    (lat, temp, moist)
                } else {
                    let (a, t, m, _) = sample_planet_climate(wx, wz, surf_h, seed);
                    (a, t, m)
                };
                let biome_c =
                    crate::biome_gen::classify_biome_dithered(abs_lat_c, temp_c, moist_c, wx, wz, seed);
                let river_f = river_factors[lx + lz * PADDED_SIZE];
                let is_polar_ice_c = abs_lat_c > 0.955 || (abs_lat_c > 0.88 && temp_c < 0.14);
                let is_high_lake_shore =
                    local_water_y > LANDSCAPE_WATER_Y_M + 0.5 && surf_h <= local_water_y + 1.5;
                let is_river_bed =
                    (river_f > 0.28 && surf_h <= local_water_y + 1.5) || is_high_lake_shore;
                let is_coastal_beach_raw = !is_river_bed
                    && local_water_y <= LANDSCAPE_WATER_Y_M + 0.5
                    && biome_c != BiomeId::Tundra
                    && !is_polar_ice_c
                    && surf_h >= local_water_y - 3.5
                    && surf_h <= local_water_y + 2.5;
                let is_coastal_beach = is_coastal_beach_raw
                    && biome_c != BiomeId::Volcanic
                    && biome_c != BiomeId::Swamp;
                let surf_thick = if voxel_m >= 16.0 {
                    voxel_m * 0.7
                } else {
                    voxel_m * 1.35
                };
                let rock_moss_patch =
                    ((wx * 0.17).sin() * (wz * 0.19).cos() + (wx * 0.07 - wz * 0.11).sin()) * 0.5;
                let volcanic_fissure = ((wx * 0.11 + (wz * 0.07).sin() * 2.4).sin()
                    + (wz * 0.13 - (wx * 0.05).cos() * 2.2).cos())
                    * 0.5;
                // Yüzey modunda eğimsiz sütunlarda ve kıyı/su kenarlarında 3B mağara oyuğunu tamamen atla
                let col_caves_possible = caves_enabled
                    && (caves_allowed || (slope > 0.35 && surf_h > local_water_y + 8.0))
                    && surf_h > local_water_y + 5.0;

                let max_ly = (((col_top - base_y) / voxel_m + 0.5).floor() as isize + 1)
                    .clamp(0, PADDED_SIZE as isize - 1) as usize;
                let min_ly = if seal_bottom { 1usize } else { 0usize };
                for ly in min_ly..=max_ly {
                    let wy = base_y + (ly as f32 - 0.5) * voxel_m;
                    if wy <= surf_h {
                        let depth = surf_h - wy;
                        if col_caves_possible && (caves_allowed || depth < 2.6) {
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
                        let mat = if (temp_c < 0.11 && biome_c != BiomeId::Volcanic
                            || abs_lat_c > 0.955)
                            && slope < 1.85
                            && depth < 3.5
                        {
                            material::SNOW
                        } else if (biome_c == BiomeId::Tundra
                            || (temp_c < 0.16 && biome_c != BiomeId::Volcanic))
                            && slope < 1.35
                            && depth < surf_thick.max(1.5)
                        {
                            if temp_c < 0.14 && rock_moss_patch > 0.15 {
                                material::SNOW
                            } else {
                                material::TUNDRA_GROUND
                            }
                        } else if is_river_bed && depth < 2.2 {
                            if biome_c == BiomeId::Volcanic {
                                material::VOLCANIC_SAND
                            } else if biome_c == BiomeId::Badlands {
                                material::RED_SANDSTONE
                            } else if (moist_c > 0.42 && rock_moss_patch > 0.20)
                                || biome_c == BiomeId::Swamp
                            {
                                material::MOSS_STONE
                            } else {
                                material::WET_GRAVEL
                            }
                        } else if surf_h < local_water_y - 3.5 {
                            if wy < 44.0 || surf_h < 42.0 || biome_c == BiomeId::Volcanic {
                                material::BASALT
                            } else if surf_h > local_water_y - 5.5 && depth < 1.2 {
                                material::WET_GRAVEL
                            } else {
                                material::STONE
                            }
                        } else if biome_c == BiomeId::Volcanic {
                            let vein_band = ((wy * 0.35 + wx * 0.09 - wz * 0.08).sin()).abs();
                            if (slope > 0.75 || surf_h > local_water_y + 38.0)
                                && depth < 2.0
                                && volcanic_fissure.abs() < 0.13
                                && vein_band > 0.64
                            {
                                material::CAMPFIRE_EMBER
                            } else if depth < surf_thick
                                && slope < 1.05
                                && (is_coastal_beach_raw
                                    || (slope < 0.45 && rock_moss_patch > -0.10))
                            {
                                material::VOLCANIC_SAND
                            } else {
                                material::BASALT
                            }
                        } else if (biome_c == BiomeId::Desert || is_coastal_beach)
                            && slope < 1.30
                            && depth < 2.4
                        {
                            material::SAND
                        } else if biome_c == BiomeId::Swamp
                            && is_coastal_beach_raw
                            && slope < 1.15
                            && depth < 2.0
                        {
                            if rock_moss_patch > 0.05 {
                                material::MOSS_TURF
                            } else {
                                material::WET_GRAVEL
                            }
                        } else if slope > 1.48 || surf_h > 440.0 || depth > surf_thick.max(2.0) {
                            let strata = (wy * 0.18 + (wx + wz) * 0.012).sin();
                            if biome_c == BiomeId::Badlands && surf_h < 420.0 && depth < 24.0 {
                                let band = (wy * 0.36 + (wx * 0.014 + wz * 0.014).sin() * 1.1).sin()
                                    * 2.4
                                    + (wy * 0.12).cos() * 1.4;
                                if band < -1.8 {
                                    material::DIRT
                                } else {
                                    material::RED_SANDSTONE
                                }
                            } else if biome_c == BiomeId::Desert && surf_h < 340.0 && depth < 16.0 {
                                material::RED_SANDSTONE
                            } else if wy < 46.0 || (surf_h > 400.0 && strata > 0.25) {
                                material::BASALT
                            } else if matches!(
                                biome_c,
                                BiomeId::TemperateForest
                                    | BiomeId::Taiga
                                    | BiomeId::Jungle
                                    | BiomeId::Swamp
                            ) && depth < 0.90
                                && slope < 2.30
                                && surf_h < 280.0
                                && (rock_moss_patch > 0.08
                                    || (matches!(biome_c, BiomeId::Jungle | BiomeId::Swamp)
                                        && rock_moss_patch > -0.12))
                            {
                                material::MOSS_STONE
                            } else {
                                material::STONE
                            }
                        } else if depth < surf_thick {
                            match biome_c {
                                BiomeId::Plains => {
                                    if slope > 0.92 && rock_moss_patch > 0.15 {
                                        material::STONE
                                    } else if rock_moss_patch > 0.02 {
                                        material::LIGHT_GRASS
                                    } else {
                                        material::GRASS
                                    }
                                }
                                BiomeId::TemperateForest => {
                                    if slope > 0.90 && rock_moss_patch > 0.05 {
                                        material::MOSS_STONE
                                    } else if (moist_c > 0.58 && surf_h > 110.0)
                                        || rock_moss_patch > 0.35
                                    {
                                        material::MOSS_TURF
                                    } else {
                                        material::GRASS
                                    }
                                }
                                BiomeId::Taiga => {
                                    if slope > 0.85 && rock_moss_patch > 0.0 {
                                        material::MOSS_STONE
                                    } else {
                                        material::TAIGA_GRASS
                                    }
                                }
                                BiomeId::Swamp => {
                                    if surf_h < local_water_y + 1.8 || rock_moss_patch < -0.10 {
                                        material::WET_GRAVEL
                                    } else {
                                        material::MOSS_TURF
                                    }
                                }
                                BiomeId::Jungle => {
                                    if slope > 0.88 && rock_moss_patch > 0.0 {
                                        material::MOSS_STONE
                                    } else {
                                        material::JUNGLE_GRASS
                                    }
                                }
                                BiomeId::Savanna => material::SAVANNA_GRASS,
                                BiomeId::Desert => material::SAND,
                                BiomeId::Badlands => material::RED_SANDSTONE,
                                BiomeId::Tundra => material::TUNDRA_GROUND,
                                BiomeId::Volcanic => material::BASALT,
                            }
                        } else if biome_c == BiomeId::Desert || biome_c == BiomeId::Badlands {
                            material::RED_SANDSTONE
                        } else if biome_c == BiomeId::Volcanic {
                            material::BASALT
                        } else {
                            material::DIRT
                        };
                        chunk.set(lx, ly, lz, mat);
                    } else if wy <= effective_water_y {
                        if is_polar_ice_c && !is_waterfall_col && wy > local_water_y - 1.2 {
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

    // 3. VoxelPrefab Dekorasyon & Uzak LOD 4..6 Orman Ağaçları
    if ENABLE_FLORA_AND_TREES
        && (flora_on || ENABLE_TERRAIN_TREES || distant_terrain_trees || voxel_m <= 1.5)
        && voxel_m <= 8.5
    {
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
                            if hash2_seed(tcx, tcz, seed ^ 0xCE77) < 0.16 {
                                Some(crate::procedural_trees::ProcTreeKind::Cherry)
                            } else {
                                Some(crate::procedural_trees::ProcTreeKind::Oak)
                            }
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
                        if ENABLE_TERRAIN_TREES || distant_terrain_trees {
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
                        }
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
                let is_desert_oasis_palm = is_desert
                    && h0 >= 0.72
                    && ty < local_wy_t + 4.8
                    && (local_wy_t <= LANDSCAPE_WATER_Y_M + 0.5 || moist_t > 0.16);
                let is_plains_tree = biome == BiomeId::Plains && h0 >= 0.78;
                let is_tundra_pine =
                    biome == BiomeId::Tundra && h0 >= 0.88 && temp_t > 0.08 && ty < 340.0;
                if is_desert_oasis_palm
                    || is_plains_tree
                    || is_tundra_pine
                    || (h0 >= 0.65
                        && matches!(
                            biome,
                            BiomeId::Jungle | BiomeId::Savanna | BiomeId::Taiga | BiomeId::Swamp
                        ))
                {
                    let h_feat = hash2_seed(tcx, tcz, seed ^ 0x4F1B);
                    let pk = match biome {
                        BiomeId::Plains => {
                            if h_feat < 0.30 {
                                crate::procedural_trees::ProcTreeKind::Cherry
                            } else {
                                crate::procedural_trees::ProcTreeKind::Oak
                            }
                        }
                        BiomeId::Swamp => crate::procedural_trees::ProcTreeKind::WeepingWillow,
                        BiomeId::Jungle => {
                            if ty < local_wy_t + 4.8 && h_feat < 0.28 {
                                crate::procedural_trees::ProcTreeKind::Palm
                            } else if h_feat < 0.76 {
                                crate::procedural_trees::ProcTreeKind::Jungle
                            } else {
                                crate::procedural_trees::ProcTreeKind::WeepingWillow
                            }
                        }
                        BiomeId::Savanna => crate::procedural_trees::ProcTreeKind::Acacia,
                        BiomeId::Taiga => {
                            if h_feat < 0.18 {
                                crate::procedural_trees::ProcTreeKind::Birch
                            } else if h_feat < 0.42 {
                                crate::procedural_trees::ProcTreeKind::Redwood
                            } else {
                                crate::procedural_trees::ProcTreeKind::Pine
                            }
                        }
                        BiomeId::Desert => crate::procedural_trees::ProcTreeKind::Palm,
                        BiomeId::Tundra => crate::procedural_trees::ProcTreeKind::Pine,
                        _ => unreachable!(),
                    };
                    let snow_pine = pk == crate::procedural_trees::ProcTreeKind::Pine
                        && (temp_t < 0.26 || ty > 380.0);
                    if ENABLE_TERRAIN_TREES || distant_terrain_trees {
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
                    }
                    continue;
                }

                let prefab = if h0 < 0.65
                    && (ty > 380.0
                        || matches!(
                            biome,
                            BiomeId::Tundra | BiomeId::Desert | BiomeId::Badlands | BiomeId::Volcanic
                        ))
                    || (matches!(biome, BiomeId::Badlands | BiomeId::Volcanic) && h0 < 0.80)
                {
                    VoxelPrefab::Boulder
                } else if is_desert {
                    if h0 < 0.86 {
                        continue;
                    }
                    VoxelPrefab::Cactus
                } else if matches!(
                    biome,
                    BiomeId::Tundra | BiomeId::Badlands | BiomeId::Volcanic | BiomeId::Plains
                ) {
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
                        if ENABLE_TERRAIN_TREES || distant_terrain_trees {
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
                        }
                        continue;
                    }
                    VoxelPrefab::Pine => {
                        let snow_pine = temp_t < 0.26 || ty > 380.0;
                        if ENABLE_TERRAIN_TREES || distant_terrain_trees {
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
                        }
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
                                        let b_mat = match biome {
                                            BiomeId::Badlands => material::RED_SANDSTONE,
                                            BiomeId::Volcanic => {
                                                if ry < 0.45
                                                    && dist_xz < r_rock * 0.35
                                                    && hash2_seed(tcx, tcz, seed ^ 0xE3B3) > 0.72
                                                {
                                                    material::CAMPFIRE_EMBER
                                                } else {
                                                    material::BASALT
                                                }
                                            }
                                            _ => material::STONE,
                                        };
                                        chunk.set(lx, ly, lz, b_mat);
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

    #[test]
    fn test_upsampled_column_heightmap_is_seamless_across_chunk_borders() {
        let seed = 421337u64;
        for &vox_m in &[0.125f32, 0.25] {
            let mut left = CachedColumnMap::empty();
            let mut right = CachedColumnMap::empty();
            compute_column_map(&mut left, 10, -4, vox_m, seed);
            compute_column_map(&mut right, 11, -4, vox_m, seed);
            for lz in 0..PADDED_SIZE {
                let l_inner = left.heights[32 + lz * PADDED_SIZE];
                let r_pad = right.heights[0 + lz * PADDED_SIZE];
                assert!(
                    (l_inner - r_pad).abs() < 1e-4,
                    "vox_m={vox_m} lz={lz} sinir (32 vs 0) uyusmali: {l_inner} vs {r_pad}"
                );
                let l_pad = left.heights[33 + lz * PADDED_SIZE];
                let r_inner = right.heights[1 + lz * PADDED_SIZE];
                assert!(
                    (l_pad - r_inner).abs() < 1e-4,
                    "vox_m={vox_m} lz={lz} sinir (33 vs 1) uyusmali: {l_pad} vs {r_inner}"
                );
            }
        }
    }

    #[test]
    fn test_waterfall_cascade_fills_steep_cliff_drop_without_flooding_flat_valley() {
        let mut heights = [110.0f32; PADDED_SIZE * PADDED_SIZE];
        let mut water_ys = [LANDSCAPE_WATER_Y_M; PADDED_SIZE * PADDED_SIZE];

        // Sol yarıda (lx <= 16) yüksek dağ nehri: taban 118 m, su yüzeyi 120 m; sağ yarıda (lx >= 17) 110 m düz vadi
        for lz in 0..PADDED_SIZE {
            for lx in 0..=16 {
                heights[lx + lz * PADDED_SIZE] = 118.0;
                water_ys[lx + lz * PADDED_SIZE] = 120.0;
            }
        }

        let cascade = compute_waterfall_cascade_ys(&heights, &water_ys, 0.125);
        // Uçurum kenarındaki (lx = 17) sütun şelale perdesi olarak ~120 m'ye kadar suyla dolmalı
        let cliff_y = cascade[17 + 10 * PADDED_SIZE];
        assert!(
            cliff_y > 119.5,
            "Ucurum kenarindaki selale sutunu 120m'ye yakin olmali, alinan: {cliff_y}"
        );
        // Düz vadi tabanı (lx = 18) eğimsiz olduğundan su basmamalı
        let flat_y = cascade[18 + 10 * PADDED_SIZE];
        assert!(
            (flat_y - LANDSCAPE_WATER_Y_M).abs() < 1e-4,
            "Duz vadi tabani selale tarafindan basilmamali, alinan: {flat_y}"
        );
    }

    #[test]
    fn test_steep_cliff_and_water_rim_chunk_borders_are_watertight() {
        let seed = 421337u64;
        // Farklı koordinatlarda dik uçurum ve kıyı kenarı chunk çiftleri üretip
        // +X/+Z/+Y sınırlarında doluluk (opaque/water) tutarlılığını doğrula.
        for &vox_m in &[0.125f32, 0.25, 0.50] {
            let span = GREEDY_CHUNK_SIZE as f32 * vox_m;
            for &(wx, wz) in &[(120.0f32, 240.0f32), (-320.0, 180.0), (512.0, -410.0)] {
                let cx = (wx / span).floor() as i32;
                let cz = (wz / span).floor() as i32;
                let h = sample_landscape_height_m(wx, wz, seed).max(LANDSCAPE_WATER_Y_M);
                let cy = (h / span).floor() as i32;
                for &caves in &[false, true] {
                    let a = generate_landscape_chunk_ex(cx, cy, cz, vox_m, seed, false, false, caves);
                    let b =
                        generate_landscape_chunk_ex(cx + 1, cy, cz, vox_m, seed, false, false, caves);
                    let c =
                        generate_landscape_chunk_ex(cx, cy, cz + 1, vox_m, seed, false, false, caves);
                    let up =
                        generate_landscape_chunk_ex(cx, cy + 1, cz, vox_m, seed, false, false, caves);

                    for lz in 0..PADDED_SIZE {
                        for ly in 0..PADDED_SIZE {
                            let is_occ = |m: u8| m != material::AIR;
                            assert_eq!(
                                is_occ(a.get(32, ly, lz)),
                                is_occ(b.get(0, ly, lz)),
                                "X sinir 32vs0 uyusmazligi (vox={vox_m}, caves={caves}, ly={ly}, lz={lz})"
                            );
                            assert_eq!(
                                is_occ(a.get(33, ly, lz)),
                                is_occ(b.get(1, ly, lz)),
                                "X sinir 33vs1 uyusmazligi (vox={vox_m}, caves={caves}, ly={ly}, lz={lz})"
                            );
                        }
                    }
                    for lx in 0..PADDED_SIZE {
                        for ly in 0..PADDED_SIZE {
                            let is_occ = |m: u8| m != material::AIR;
                            assert_eq!(
                                is_occ(a.get(lx, ly, 32)),
                                is_occ(c.get(lx, ly, 0)),
                                "Z sinir 32vs0 uyusmazligi (vox={vox_m}, caves={caves}, lx={lx}, ly={ly})"
                            );
                            assert_eq!(
                                is_occ(a.get(lx, ly, 33)),
                                is_occ(c.get(lx, ly, 1)),
                                "Z sinir 33vs1 uyusmazligi (vox={vox_m}, caves={caves}, lx={lx}, ly={ly})"
                            );
                        }
                    }
                    for lz in 0..PADDED_SIZE {
                        for lx in 0..PADDED_SIZE {
                            let is_occ = |m: u8| m != material::AIR;
                            assert_eq!(
                                is_occ(a.get(lx, 32, lz)),
                                is_occ(up.get(lx, 0, lz)),
                                "Y sinir 32vs0 uyusmazligi (vox={vox_m}, caves={caves}, lx={lx}, lz={lz})"
                            );
                            assert_eq!(
                                is_occ(a.get(lx, 33, lz)),
                                is_occ(up.get(lx, 1, lz)),
                                "Y sinir 33vs1 uyusmazligi (vox={vox_m}, caves={caves}, lx={lx}, lz={lz})"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn test_slope_cache_matches_across_chunk_borders() {
        let seed = 421337u64;
        for &vox_m in &[0.125f32, 0.25, 0.50] {
            let mut left = CachedColumnMap::empty();
            let mut right = CachedColumnMap::empty();
            compute_column_map(&mut left, 7, -3, vox_m, seed);
            compute_column_map(&mut right, 8, -3, vox_m, seed);
            for lz in 0..PADDED_SIZE {
                let s_l33 = left.slopes[33 + lz * PADDED_SIZE];
                let s_r1 = right.slopes[1 + lz * PADDED_SIZE];
                assert!(
                    (s_l33 - s_r1).abs() < 1e-4,
                    "vox_m={vox_m} lz={lz} kenar egimi (33 vs 1) esit olmali: {s_l33} vs {s_r1}"
                );
            }
            let mut south = CachedColumnMap::empty();
            compute_column_map(&mut south, 7, -2, vox_m, seed);
            for lx in 0..PADDED_SIZE {
                let s_l33 = left.slopes[lx + 33 * PADDED_SIZE];
                let s_s1 = south.slopes[lx + 1 * PADDED_SIZE];
                assert!(
                    (s_l33 - s_s1).abs() < 1e-4,
                    "vox_m={vox_m} lx={lx} Z kenar egimi (33 vs 1) esit olmali: {s_l33} vs {s_s1}"
                );
            }
        }
    }

    #[test]
    fn test_stamp_coarse_tree_handles_all_10_species() {
        for kind in crate::procedural_trees::ALL_TREE_KINDS {
            let mut chunk = PaddedChunk::new_empty();
            stamp_coarse_tree(
                &mut chunk,
                kind,
                0xCAFE_BABE_1234_5678,
                32.0,
                0.0,
                32.0,
                0.0,
                0.0,
                0.0,
                2.0,
                64.0,
                false,
            );
            let filled = chunk.voxels.iter().filter(|&&m| m != material::AIR).count();
            assert!(filled > 0, "{kind:?} kaba agac en az 1 voksel uretmeli");
        }
    }

    #[test]
    fn test_underground_skip_boundary_seals_bottom_faces() {
        let seed = 421337u64;
        let vox_m = 0.50f32;
        let span = GREEDY_CHUNK_SIZE as f32 * vox_m;
        let mut found = None;
        'search: for zi in (-1500..=1500).step_by(200) {
            for xi in (-1500..=1500).step_by(200) {
                let wx = xi as f32;
                let wz = zi as f32;
                let h = sample_landscape_height_m(wx, wz, seed);
                if h > 140.0 {
                    let cx = (wx / span).floor() as i32;
                    let cz = (wz / span).floor() as i32;
                    let cy_top = (h / span).floor() as i32;
                    for cy in (-2..cy_top).rev() {
                        let cur = generate_landscape_chunk_ex(
                            cx, cy, cz, vox_m, seed, false, false, false,
                        );
                        let below = generate_landscape_chunk_ex(
                            cx,
                            cy - 1,
                            cz,
                            vox_m,
                            seed,
                            false,
                            false,
                            false,
                        );
                        let cur_non_empty = cur.voxels.iter().any(|&m| m != material::AIR);
                        let below_empty = below.voxels.iter().all(|&m| m == material::AIR);
                        if cur_non_empty && below_empty {
                            found = Some((cy, cur));
                            break 'search;
                        }
                    }
                }
            }
        }
        let (cy_bot, chunk_bot) = found.expect("En az bir dag/yeralti sinir chunki bulunmali");
        assert_eq!(
            chunk_bot.get(16, 0, 16),
            material::AIR,
            "Atlanan alt chunk sinirindaki y_pad=0 katmani -Y yuzu uretmek icin AIR kalmali"
        );
        assert_ne!(
            chunk_bot.get(16, 1, 16),
            material::AIR,
            "Taban sinirindaki ilk ic voksel katmani dolu olmali"
        );
        let mesh = crate::greedy_mesher::greedy_mesh_chunk(&chunk_bot, cy_bot as f32 * span, vox_m);
        assert!(
            mesh.dir_index_counts[3] > 0,
            "Atlanan yeralti ustundeki chunk alt yuzeyi (-Y) tek tarafli saydam kalmamak icin kapatmali"
        );
    }
}
