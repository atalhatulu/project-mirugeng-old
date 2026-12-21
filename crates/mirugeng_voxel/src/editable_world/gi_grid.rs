//! 3B Voksel GI (Mini Lumen) doluluk ızgarası üretimi ve üst örtü / kubbe kapalılık sorguları.

use glam::Vec3;

use crate::greedy_mesher::GREEDY_CHUNK_SIZE;
use crate::material;

use super::{EditableMicroWorld, MICRO_VOXEL_M};

impl EditableMicroWorld {
    /// Prosedürel / fiziksel üst örtü kontrolü: oyuncunun başının üstünde gerçek katı kaya/tavan
    /// vokseli varsa (doğal mağara, kazılmış tünel veya çıkıntı) `true` döner.
    pub fn has_overhead_cover(&self, eye: Vec3, max_check_m: f32) -> bool {
        let mut h = 0.45f32;
        while h <= max_check_m {
            if self.is_solid_at(Vec3::new(eye.x, eye.y + h, eye.z)) {
                return true;
            }
            h += 0.50;
        }
        false
    }

    /// 17 yönlü kubbe ışın taraması ile kameranın ne kadar kapalı bir iç mekanda/mağarada olduğunu
    /// `0.0` (açık hava) .. `1.0` (4 duvar + tavan tamamen kapalı karanlık oda) arasında döndürür.
    pub fn sky_enclosure_factor(&self, eye: Vec3, max_dist_m: f32) -> f32 {
        const RAYS: [([f32; 3], f32); 17] = [
            ([0.0, 1.0, 0.0], 2.6),
            ([0.669, 0.743, 0.0], 1.4),
            ([-0.669, 0.743, 0.0], 1.4),
            ([0.0, 0.743, 0.669], 1.4),
            ([0.0, 0.743, -0.669], 1.4),
            ([0.473, 0.743, 0.473], 1.4),
            ([-0.473, 0.743, 0.473], 1.4),
            ([0.473, 0.743, -0.473], 1.4),
            ([-0.473, 0.743, -0.473], 1.4),
            ([0.970, 0.242, 0.0], 0.85),
            ([-0.970, 0.242, 0.0], 0.85),
            ([0.0, 0.242, 0.970], 0.85),
            ([0.0, 0.242, -0.970], 0.85),
            ([0.686, 0.242, 0.686], 0.85),
            ([-0.686, 0.242, 0.686], 0.85),
            ([0.686, 0.242, -0.686], 0.85),
            ([-0.686, 0.242, -0.686], 0.85),
        ];

        let mut blocked_w = 0.0f32;
        let mut total_w = 0.0f32;
        for &(dir_arr, w) in &RAYS {
            total_w += w;
            let dir = Vec3::from_array(dir_arr);
            let mut d = 0.35f32;
            while d <= max_dist_m {
                if self.is_solid_at(eye + dir * d) {
                    let prox = (1.0 - ((d - 5.0).max(0.0) / (max_dist_m - 5.0).max(1.0)) * 0.35)
                        .clamp(0.65, 1.0);
                    blocked_w += w * prox;
                    break;
                }
                d += if d < 4.0 { 0.30 } else { 0.60 };
            }
        }
        (blocked_w / total_w).clamp(0.0, 1.0)
    }

    /// 3B Voksel GI hacmi (`dim_xz × dim_y × dim_xz`, `cell_m = 0.75 m`) için doluluk ızgarasını doldurur.
    /// Chunk başına tek `HashMap::get` + 2×2 yükseklik önbelleğiyle < 0.3 ms'de üretir (`0` = boş, `1` = katı, `255` = emissive).
    pub fn fill_gi_occupancy_grid(
        &self,
        origin_m: Vec3,
        dim_xz: usize,
        dim_y: usize,
        cell_m: f32,
        out: &mut [u8],
    ) {
        let total = dim_xz * dim_y * dim_xz;
        if out.len() != total {
            return;
        }
        out.fill(0);

        let vox_m = MICRO_VOXEL_M;
        let cs = GREEDY_CHUNK_SIZE as i32;
        let stride = GREEDY_CHUNK_SIZE + 2;
        let step_v = (cell_m / vox_m).round().max(1.0) as i32;

        let base_vx = (origin_m.x / vox_m).floor() as i32;
        let base_vy = (origin_m.y / vox_m).floor() as i32;
        let base_vz = (origin_m.z / vox_m).floor() as i32;

        let max_vx = base_vx + (dim_xz as i32) * step_v;
        let max_vy = base_vy + (dim_y as i32) * step_v;
        let max_vz = base_vz + (dim_xz as i32) * step_v;

        let c_min_x = base_vx.div_euclid(cs);
        let c_max_x = (max_vx - 1).div_euclid(cs);
        let c_min_y = base_vy.div_euclid(cs);
        let c_max_y = (max_vy - 1).div_euclid(cs);
        let c_min_z = base_vz.div_euclid(cs);
        let c_max_z = (max_vz - 1).div_euclid(cs);

        let half_xz = (dim_xz + 1) / 2;
        let mut surf_y_cache = vec![f32::NAN; half_xz * half_xz];

        for cy in c_min_y..=c_max_y {
            let ch_vy0 = cy * cs;
            let ch_min_y_m = ch_vy0 as f32 * vox_m;
            for cz in c_min_z..=c_max_z {
                for cx in c_min_x..=c_max_x {
                    let ch_vx0 = cx * cs;
                    let ch_vz0 = cz * cs;

                    let gx0 = ((ch_vx0 - base_vx + step_v - 1).div_euclid(step_v)).clamp(0, dim_xz as i32) as usize;
                    let gx1 = ((ch_vx0 + cs - base_vx + step_v - 1).div_euclid(step_v)).clamp(0, dim_xz as i32) as usize;
                    let gy0 = ((ch_vy0 - base_vy + step_v - 1).div_euclid(step_v)).clamp(0, dim_y as i32) as usize;
                    let gy1 = ((ch_vy0 + cs - base_vy + step_v - 1).div_euclid(step_v)).clamp(0, dim_y as i32) as usize;
                    let gz0 = ((ch_vz0 - base_vz + step_v - 1).div_euclid(step_v)).clamp(0, dim_xz as i32) as usize;
                    let gz1 = ((ch_vz0 + cs - base_vz + step_v - 1).div_euclid(step_v)).clamp(0, dim_xz as i32) as usize;

                    if let Some(ch) = self.chunks.get(&(cx, cy, cz)) {
                        // Konservatif 3×3×3 örnekleme (X, Y ve Z boyunca ör. step_v=12 için {2, 6, 10}):
                        // ince duvar ve tavanların 0.75 m GI hücresinden kaçıp ışık sızdırmasını önler.
                        let o0 = (step_v / 6).clamp(0, step_v - 1);
                        let o1 = (step_v / 2).clamp(0, step_v - 1);
                        let o2 = ((step_v * 5) / 6).clamp(0, step_v - 1);
                        let offs = [o0, o1, o2];
                        let solid = |m: u8| m != material::AIR && m != material::WATER;
                        let is_emissive = |m: u8| m == material::CAMPFIRE_EMBER;

                        for gz in gz0..gz1 {
                            let vz0 = base_vz + (gz as i32) * step_v;
                            let lzs = [
                                (vz0 + offs[0] - ch_vz0).clamp(0, cs - 1) as usize + 1,
                                (vz0 + offs[1] - ch_vz0).clamp(0, cs - 1) as usize + 1,
                                (vz0 + offs[2] - ch_vz0).clamp(0, cs - 1) as usize + 1,
                            ];
                            for gy in gy0..gy1 {
                                let vy0 = base_vy + (gy as i32) * step_v;
                                let lys = [
                                    (vy0 + offs[0] - ch_vy0).clamp(0, cs - 1) as usize + 1,
                                    (vy0 + offs[1] - ch_vy0).clamp(0, cs - 1) as usize + 1,
                                    (vy0 + offs[2] - ch_vy0).clamp(0, cs - 1) as usize + 1,
                                ];
                                let row_base = (gz * dim_y + gy) * dim_xz;
                                for gx in gx0..gx1 {
                                    let cell_idx = row_base + gx;
                                    let prev = out[cell_idx];
                                    if prev == 255 {
                                        continue;
                                    }
                                    let vx0 = base_vx + (gx as i32) * step_v;
                                    let lxs = [
                                        (vx0 + offs[0] - ch_vx0).clamp(0, cs - 1) as usize + 1,
                                        (vx0 + offs[1] - ch_vx0).clamp(0, cs - 1) as usize + 1,
                                        (vx0 + offs[2] - ch_vx0).clamp(0, cs - 1) as usize + 1,
                                    ];

                                    let mut v = prev;
                                    'sample: for &lz in &lzs {
                                        let z_off = lz * stride;
                                        for &ly in &lys {
                                            let zy_off = (z_off + ly) * stride;
                                            for &lx in &lxs {
                                                let m = ch.voxels[zy_off + lx];
                                                if is_emissive(m) {
                                                    v = 255;
                                                    break 'sample;
                                                } else if solid(m) {
                                                    v = 1;
                                                }
                                            }
                                        }
                                    }
                                    out[cell_idx] = v;
                                }
                            }
                        }
                    } else {
                        for gz in gz0..gz1 {
                            let cz_h = gz / 2;
                            for gx in gx0..gx1 {
                                let cx_h = gx / 2;
                                let ci = cz_h * half_xz + cx_h;
                                let mut surf_y = surf_y_cache[ci];
                                if surf_y.is_nan() {
                                    let wx = origin_m.x + ((cx_h * 2) as f32 + 1.0) * cell_m;
                                    let wz = origin_m.z + ((cz_h * 2) as f32 + 1.0) * cell_m;
                                    surf_y = crate::terrain_noise::sample_landscape_height_m(wx, wz, self.seed);
                                    surf_y_cache[ci] = surf_y;
                                }
                                if ch_min_y_m >= surf_y - 0.25 {
                                    continue;
                                }
                                for gy in gy0..gy1 {
                                    let wy = origin_m.y + (gy as f32 + 0.5) * cell_m;
                                    if wy < surf_y - 0.25 {
                                        out[(gz * dim_y + gy) * dim_xz + gx] = 1;
                                    } else {
                                        break;
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
