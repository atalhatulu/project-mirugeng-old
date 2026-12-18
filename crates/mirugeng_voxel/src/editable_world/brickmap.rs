//! 2-Seviyeli GPU Sparse Voxel Brickmap (`6.25 cm` mikro-voksel, `8×8×8` tuğla havuzu).
//! `64 × 32 × 64` tuğla ızgarası (`32 × 16 × 32 m`) + `16384` karma tuğla havuzu (~8 MB SSBO).

use glam::Vec3;

use crate::greedy_mesher::GREEDY_CHUNK_SIZE;
use crate::material;

use super::{EditableMicroWorld, MICRO_VOXEL_M};

pub const RT_BRICK_DIM: usize = 8; // 8×8×8 mikro-voksel = 0.50 m
pub const RT_GRID_XZ: usize = 64; // 64 * 0.50 m = 32.0 m
pub const RT_GRID_Y: usize = 32; // 32 * 0.50 m = 16.0 m
pub const RT_GRID_COUNT: usize = RT_GRID_XZ * RT_GRID_Y * RT_GRID_XZ;
pub const RT_MAX_BRICKS: usize = 16_384;
/// Her tuğla `512` byte = `128` adet `u32` (her `u32` içinde 4 mikro-voksel malzeme ID'si).
pub const RT_BRICK_U32_LEN: usize = 128;

impl EditableMicroWorld {
    /// Kameranın etrafındaki `32 × 16 × 32 m` alan için 2-seviyeli `6.25 cm` Brickmap doldurur.
    /// `out_grid`: `RT_GRID_COUNT` (`0` = boş, `0x8000_0000 | mat` = homojen dolu, `1..=N` = havuz indeksi + 1).
    /// `out_pool`: dolu karma tuğlalar (`u32` dizisi, en fazla `RT_MAX_BRICKS * 128`).
    pub fn fill_rt_brickmap(
        &self,
        origin_m: Vec3,
        out_grid: &mut [u32],
        out_pool: &mut Vec<u32>,
    ) {
        if out_grid.len() != RT_GRID_COUNT {
            return;
        }
        out_grid.fill(0);
        out_pool.clear();

        let vox_m = MICRO_VOXEL_M;
        let cs = GREEDY_CHUNK_SIZE as i32; // 32
        let stride = GREEDY_CHUNK_SIZE + 2; // 34
        let bricks_per_chunk = (cs / RT_BRICK_DIM as i32) as usize; // 4

        let base_vx = (origin_m.x / vox_m).floor() as i32;
        let base_vy = (origin_m.y / vox_m).floor() as i32;
        let base_vz = (origin_m.z / vox_m).floor() as i32;

        // `origin_m` 0.50 m (8 voksel) katına hizalı olduğu için her tuğla tek bir chunk içine tam oturur!
        let base_bx = base_vx.div_euclid(RT_BRICK_DIM as i32);
        let base_by = base_vy.div_euclid(RT_BRICK_DIM as i32);
        let base_bz = base_vz.div_euclid(RT_BRICK_DIM as i32);

        let c_min_x = base_bx.div_euclid(bricks_per_chunk as i32);
        let c_max_x = (base_bx + RT_GRID_XZ as i32 - 1).div_euclid(bricks_per_chunk as i32);
        let c_min_y = base_by.div_euclid(bricks_per_chunk as i32);
        let c_max_y = (base_by + RT_GRID_Y as i32 - 1).div_euclid(bricks_per_chunk as i32);
        let c_min_z = base_bz.div_euclid(bricks_per_chunk as i32);
        let c_max_z = (base_bz + RT_GRID_XZ as i32 - 1).div_euclid(bricks_per_chunk as i32);

        let mut brick_count = 0usize;
        let mut temp_brick = [0u8; 512];

        for cy in c_min_y..=c_max_y {
            for cz in c_min_z..=c_max_z {
                for cx in c_min_x..=c_max_x {
                    let Some(ch) = self.chunks.get(&(cx, cy, cz)) else {
                        continue;
                    };
                    let ch_bx0 = cx * bricks_per_chunk as i32;
                    let ch_by0 = cy * bricks_per_chunk as i32;
                    let ch_bz0 = cz * bricks_per_chunk as i32;

                    let bx0 = (ch_bx0 - base_bx).clamp(0, RT_GRID_XZ as i32) as usize;
                    let bx1 = (ch_bx0 + bricks_per_chunk as i32 - base_bx).clamp(0, RT_GRID_XZ as i32) as usize;
                    let by0 = (ch_by0 - base_by).clamp(0, RT_GRID_Y as i32) as usize;
                    let by1 = (ch_by0 + bricks_per_chunk as i32 - base_by).clamp(0, RT_GRID_Y as i32) as usize;
                    let bz0 = (ch_bz0 - base_bz).clamp(0, RT_GRID_XZ as i32) as usize;
                    let bz1 = (ch_bz0 + bricks_per_chunk as i32 - base_bz).clamp(0, RT_GRID_XZ as i32) as usize;

                    for gz in bz0..bz1 {
                        let lbz = ((base_bz + gz as i32) - ch_bz0) as usize * RT_BRICK_DIM + 1;
                        for gy in by0..by1 {
                            let lby = ((base_by + gy as i32) - ch_by0) as usize * RT_BRICK_DIM + 1;
                            let row_idx = (gz * RT_GRID_Y + gy) * RT_GRID_XZ;
                            for gx in bx0..bx1 {
                                let lbx = ((base_bx + gx as i32) - ch_bx0) as usize * RT_BRICK_DIM + 1;
                                let first_m = ch.voxels[(lbz * stride + lby) * stride + lbx];
                                let mut all_same = true;
                                let mut any_solid = false;

                                for dz in 0..RT_BRICK_DIM {
                                    let z_off = (lbz + dz) * stride;
                                    let dst_z = dz * 64;
                                    for dy in 0..RT_BRICK_DIM {
                                        let y_off = (z_off + lby + dy) * stride + lbx;
                                        let dst_y = dst_z + dy * 8;
                                        for dx in 0..RT_BRICK_DIM {
                                            let m = ch.voxels[y_off + dx];
                                            let eff = if m == material::WATER { material::AIR } else { m };
                                            temp_brick[dst_y + dx] = eff;
                                            if eff != first_m && !(first_m == material::WATER && eff == material::AIR) {
                                                all_same = false;
                                            }
                                            if eff != material::AIR {
                                                any_solid = true;
                                            }
                                        }
                                    }
                                }

                                if !any_solid {
                                    continue;
                                }
                                if all_same {
                                    out_grid[row_idx + gx] = 0x8000_0000u32 | (first_m as u32);
                                } else if brick_count < RT_MAX_BRICKS {
                                    brick_count += 1;
                                    out_grid[row_idx + gx] = brick_count as u32;
                                    for chunk4 in temp_brick.chunks_exact(4) {
                                        let packed = (chunk4[0] as u32)
                                            | ((chunk4[1] as u32) << 8)
                                            | ((chunk4[2] as u32) << 16)
                                            | ((chunk4[3] as u32) << 24);
                                        out_pool.push(packed);
                                    }
                                } else {
                                    // Havuz dolarsa kaba tek renkli katı blok olarak koru
                                    out_grid[row_idx + gx] = 0x8000_0000u32 | (material::STONE as u32);
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    /// Kameranın etrafındaki `32 × 16 × 32 m` alana düşen ağaç gövde/taçlarını RT Brickmap'e basar;
    /// böylece `0–16 m` içindeki yakın ağaçlar da tüm ayna yüzlerinde gerçek 3D DDA ile görünür!
    pub fn stamp_trees_into_brickmap(
        &self,
        origin_m: Vec3,
        trees: &[(Vec3, f32)],
        out_grid: &mut [u32],
        out_pool: &mut Vec<u32>,
    ) {
        if out_grid.len() != RT_GRID_COUNT || trees.is_empty() {
            return;
        }
        let vox_m = MICRO_VOXEL_M;
        let brick_m = vox_m * RT_BRICK_DIM as f32; // 0.50 m
        let max_m = origin_m
            + Vec3::new(
                RT_GRID_XZ as f32 * brick_m,
                RT_GRID_Y as f32 * brick_m,
                RT_GRID_XZ as f32 * brick_m,
            );

        let set_vox = |vx: i32, vy: i32, vz: i32, mat: u8, grid: &mut [u32], pool: &mut Vec<u32>| {
            if vx < 0
                || vy < 0
                || vz < 0
                || vx >= (RT_GRID_XZ * RT_BRICK_DIM) as i32
                || vy >= (RT_GRID_Y * RT_BRICK_DIM) as i32
                || vz >= (RT_GRID_XZ * RT_BRICK_DIM) as i32
            {
                return;
            }
            let bx = (vx as usize) / RT_BRICK_DIM;
            let by = (vy as usize) / RT_BRICK_DIM;
            let bz = (vz as usize) / RT_BRICK_DIM;
            let gi = (bz * RT_GRID_Y + by) * RT_GRID_XZ + bx;
            let cur = grid[gi];
            let pool_idx = if cur == 0 || (cur & 0x8000_0000) != 0 {
                let fill_m = if cur == 0 { 0u8 } else { (cur & 0xFF) as u8 };
                // Zaten katı/ayna/ışık bloğu varsa üstüne yaprak yazma
                if fill_m == material::CRYSTAL || fill_m == material::CAMPFIRE_EMBER {
                    return;
                }
                let cur_bricks = pool.len() / RT_BRICK_U32_LEN;
                if cur_bricks >= RT_MAX_BRICKS {
                    return;
                }
                let word = (fill_m as u32)
                    | ((fill_m as u32) << 8)
                    | ((fill_m as u32) << 16)
                    | ((fill_m as u32) << 24);
                pool.resize(pool.len() + RT_BRICK_U32_LEN, word);
                let new_id = (cur_bricks + 1) as u32;
                grid[gi] = new_id;
                cur_bricks
            } else {
                (cur - 1) as usize
            };

            let lx = (vx as usize) % RT_BRICK_DIM;
            let ly = (vy as usize) % RT_BRICK_DIM;
            let lz = (vz as usize) % RT_BRICK_DIM;
            let lin = (lz * RT_BRICK_DIM + ly) * RT_BRICK_DIM + lx;
            let wi = pool_idx * RT_BRICK_U32_LEN + (lin >> 2);
            let shift = (lin & 3) * 8;
            let old_m = ((pool[wi] >> shift) & 0xFF) as u8;
            if old_m != material::AIR {
                return;
            }
            pool[wi] = (pool[wi] & !(0xFFu32 << shift)) | ((mat as u32) << shift);
        };

        for &(tpos, scale) in trees {
            let max_r = 3.2 * scale;
            let max_h = 13.5 * scale;
            if tpos.x + max_r < origin_m.x
                || tpos.x - max_r > max_m.x
                || tpos.z + max_r < origin_m.z
                || tpos.z - max_r > max_m.z
                || tpos.y + max_h < origin_m.y
                || tpos.y > max_m.y
            {
                continue;
            }

            // 1) Gövde sütunu (WOOD)
            let trunk_h = (5.2 * scale).clamp(2.5, 11.0);
            let trunk_r = (0.34 * scale).clamp(0.18, 0.70);
            let y0 = (((tpos.y - origin_m.y) / vox_m).floor() as i32).max(0);
            let y1 = (((tpos.y + trunk_h - origin_m.y) / vox_m).ceil() as i32)
                .min((RT_GRID_Y * RT_BRICK_DIM) as i32 - 1);
            let cx_v = (tpos.x - origin_m.x) / vox_m;
            let cz_v = (tpos.z - origin_m.z) / vox_m;
            let tr_v = (trunk_r / vox_m).ceil() as i32;
            for vy in y0..=y1 {
                for dz in -tr_v..=tr_v {
                    for dx in -tr_v..=tr_v {
                        if (dx * dx + dz * dz) as f32 <= (trunk_r / vox_m) * (trunk_r / vox_m) + 0.5 {
                            set_vox(
                                cx_v.round() as i32 + dx,
                                vy,
                                cz_v.round() as i32 + dz,
                                material::WOOD,
                                out_grid,
                                out_pool,
                            );
                        }
                    }
                }
            }

            // 2) Kademeli ladin/çam konisi (LEAVES) — 0.25 m adım ile hızlı ve dolgun siluet
            let crown_bot = tpos.y + 2.4 * scale;
            let crown_top = tpos.y + max_h;
            let step_m = 0.25f32;
            let mut wy = crown_bot;
            while wy <= crown_top {
                if wy >= origin_m.y && wy < max_m.y {
                    let t = ((wy - crown_bot) / (crown_top - crown_bot)).clamp(0.0, 1.0);
                    // Katmanlı dal çıkıntıları için hafif sinüs dalgası
                    let tier = 0.82 + 0.22 * (t * 16.0).sin().abs();
                    let r_m = (1.0 - t * 0.92) * 2.55 * scale * tier;
                    let vy = ((wy - origin_m.y) / vox_m).floor() as i32;
                    let mut wz = tpos.z - r_m;
                    while wz <= tpos.z + r_m {
                        let mut wx = tpos.x - r_m;
                        while wx <= tpos.x + r_m {
                            let dx = wx - tpos.x;
                            let dz = wz - tpos.z;
                            if dx * dx + dz * dz <= r_m * r_m {
                                let vx = ((wx - origin_m.x) / vox_m).floor() as i32;
                                let vz = ((wz - origin_m.z) / vox_m).floor() as i32;
                                // 4x4 mikro-voksel (0.25 m) hücresini doldur ki ışın arasından sızmasın
                                for oy in 0..4 {
                                    for oz in 0..4 {
                                        for ox in 0..4 {
                                            set_vox(
                                                vx + ox,
                                                vy + oy,
                                                vz + oz,
                                                material::LEAVES,
                                                out_grid,
                                                out_pool,
                                            );
                                        }
                                    }
                                }
                            }
                            wx += step_m;
                        }
                        wz += step_m;
                    }
                }
                wy += step_m;
            }
        }
    }
}
