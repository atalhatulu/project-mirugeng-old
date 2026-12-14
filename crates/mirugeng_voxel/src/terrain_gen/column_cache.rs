use crate::greedy_mesher::{GREEDY_CHUNK_SIZE, LANDSCAPE_WATER_Y_M, PADDED_SIZE};
use crate::terrain_noise::{sample_landscape_full_m, sample_landscape_height_m};

pub(super) struct CachedColumnMap {
    pub(super) key: (u64, u64, i32, i32, u32),
    pub(super) heights: [f32; PADDED_SIZE * PADDED_SIZE],
    pub(super) slopes: [f32; PADDED_SIZE * PADDED_SIZE],
    pub(super) river_factors: [f32; PADDED_SIZE * PADDED_SIZE],
    pub(super) water_ys: [f32; PADDED_SIZE * PADDED_SIZE],
    pub(super) max_h: f32,
    pub(super) min_h: f32,
    pub(super) nbr_min_h: f32,
    pub(super) max_water_y: f32,
    pub(super) min_water_y: f32,
}

impl CachedColumnMap {
    pub(super) fn empty() -> Self {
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

pub(super) struct ColumnCacheRing {
    pub(super) slots: Vec<CachedColumnMap>,
    pub(super) next_evict: usize,
}

impl ColumnCacheRing {
    pub(super) fn new() -> Self {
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
    pub(super) static COL_HEIGHT_CACHE: std::cell::RefCell<ColumnCacheRing> =
        std::cell::RefCell::new(ColumnCacheRing::new());
}

/// Dünya hizalı kaba ızgaradan bilineer yukarı-örnekleme (`LOD 0`: step=4 -> 10x10, `LOD 1`: step=2 -> 18x18).
/// Komşu chunk sınırları (`lx=32/33` ile `lx'=0/1`) aynı dünya düğümlerini paylaştığı için sıfır dikiş garantilidir.
pub(super) fn compute_column_map(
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

    let step: usize = if voxel_m <= 0.08 {
        8 // 6.25 cm -> 50 cm düğüm aralığı (L1 12.5 cm ile birebir aynı dünya düğümleri, 2.5x daha hızlı!)
    } else if voxel_m <= 0.15 {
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

        let apply_micro_detail = |h_base: f32, lx: usize, lz: usize| -> f32 {
            if h_base > LANDSCAPE_WATER_Y_M + 0.6 {
                let wx = base_x + (lx as f32 - 0.5) * voxel_m;
                let wz = base_z + (lz as f32 - 0.5) * voxel_m;
                let ripple = (wx * 0.62 + wz * 0.48 + (seed & 0xFF) as f32 * 0.13).sin()
                    * (wx * 0.37 - wz * 0.71).cos();
                h_base + ripple * 0.12
            } else {
                h_base
            }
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
                let h_base = h0 + (h1 - h0) * tz;
                let h = apply_micro_detail(h_base, lx, lz);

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
            extra_hx[lz] = apply_micro_detail(sample_h_at(PADDED_SIZE, lz), PADDED_SIZE, lz);
        }
        for lx in 0..PADDED_SIZE {
            extra_hz[lx] = apply_micro_detail(sample_h_at(lx, PADDED_SIZE), lx, PADDED_SIZE);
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
pub(super) fn compute_waterfall_cascade_ys(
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

