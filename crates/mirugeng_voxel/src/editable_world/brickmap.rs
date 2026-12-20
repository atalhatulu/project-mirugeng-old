//! 2-Seviyeli GPU Sparse Voxel Brickmap (`6.25 cm` mikro-voksel, `8×8×8` tuğla havuzu).
//! `64 × 64 × 64` tuğla ızgarası (`32 × 32 × 32 m`) + `16384` karma tuğla havuzu (~8 MB SSBO).

use glam::Vec3;

use crate::greedy_mesher::GREEDY_CHUNK_SIZE;
use crate::material;

use super::{EditableMicroWorld, MICRO_VOXEL_M};

pub const RT_BRICK_DIM: usize = 8; // 8×8×8 mikro-voksel = 0.50 m
pub const RT_GRID_XZ: usize = 64; // 64 * 0.50 m = 32.0 m
pub const RT_GRID_Y: usize = 64; // 64 * 0.50 m = 32.0 m (uzun ağaç taçlarını da kapsar)
pub const RT_GRID_COUNT: usize = RT_GRID_XZ * RT_GRID_Y * RT_GRID_XZ;
pub const RT_MAX_BRICKS: usize = 16_384;
/// Her tuğla `512` byte = `128` adet `u32` (her `u32` içinde 4 mikro-voksel malzeme ID'si).
pub const RT_BRICK_U32_LEN: usize = 128;

const RT_BRICK_M: f32 = 0.5;

// Flora proxy türleri: `gi_sync` bu türleri seçer, brickmap gölge/GI için hızlı kaba siluet basar.
pub const RT_PROXY_TREE_BASE: u8 = 0; // 0..=9: 10 prosedürel ağaç varyasyonu
pub const RT_PROXY_BUSH: u8 = 10;
pub const RT_PROXY_GRASS_TALL: u8 = 11;
pub const RT_PROXY_GRASS: u8 = 12;
pub const RT_PROXY_GRASS_SHORT: u8 = 13;
pub const RT_PROXY_FLOWER: u8 = 14;
pub const RT_PROXY_REED: u8 = 15;
pub const RT_PROXY_PEBBLE: u8 = 16;
pub const RT_PROXY_ROCK_BASE: u8 = 17; // 17..=20: 4 kaya varyantı
pub const RT_PROXY_MUSHROOM_BASE: u8 = 21; // 21..=24: 4 mantar varyantı
pub const RT_PROXY_LOG_BASE: u8 = 25; // 25..=26: 2 kütük varyantı
pub const RT_PROXY_CACTUS_BASE: u8 = 27; // 27..=30: 4 kaktüs varyantı
pub const RT_PROXY_RUIN_ALTAR: u8 = 31;
pub const RT_PROXY_RUIN_MONUMENT: u8 = 32;

#[derive(Clone, Copy, Debug)]
pub struct RtFloraProxy {
    pub pos: Vec3,
    pub scale: f32,
    pub yaw: f32,
    pub kind: u8,
}

impl EditableMicroWorld {
    /// Kameranın etrafındaki `32 × 32 × 32 m` alan için 2-seviyeli `6.25 cm` Brickmap doldurur.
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
                                let mut first_solid_m = first_m;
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
                                                if first_solid_m == material::AIR || first_solid_m == material::WATER {
                                                    first_solid_m = eff;
                                                }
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
                                    // Havuz dolarsa arazinin baskın katı malzemesini homojen koru
                                    let keep = if first_solid_m == material::AIR {
                                        material::STONE
                                    } else {
                                        first_solid_m
                                    };
                                    out_grid[row_idx + gx] = 0x8000_0000u32 | (keep as u32);
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    /// Yakındaki ağaç, çalı, çimen, çiçek, kaya, kütük ve mantar proxy'lerini RT Brickmap'e basar.
    /// Büyük siluetler (ağaç taçları, gövdeler, kayalar) boş tuğlaları doğrudan homojen doldurur (havuz
    /// tüketmeden O(tuğla) hızda); küçük bitkiler 0.25 m seyrek mikro-voksel hücreleriyle basılır.
    pub fn stamp_flora_proxies_into_brickmap(
        &self,
        origin_m: Vec3,
        proxies: &[RtFloraProxy],
        out_grid: &mut [u32],
        out_pool: &mut Vec<u32>,
    ) {
        if out_grid.len() != RT_GRID_COUNT || proxies.is_empty() {
            return;
        }
        let max_m = origin_m
            + Vec3::new(
                RT_GRID_XZ as f32 * RT_BRICK_M,
                RT_GRID_Y as f32 * RT_BRICK_M,
                RT_GRID_XZ as f32 * RT_BRICK_M,
            );

        for proxy in proxies {
            let p = proxy.pos;
            let s = proxy.scale.clamp(0.25, 2.0);
            match proxy.kind {
                k if k < RT_PROXY_TREE_BASE + 10 => {
                    stamp_tree_proxy(origin_m, max_m, p, s, k, out_grid);
                }
                RT_PROXY_BUSH => {
                    let center = p + Vec3::new(0.0, 0.36 * s, 0.0);
                    let r = 0.78 * s;
                    let min_w = center - Vec3::new(r, 0.48 * s, r);
                    let max_w = center + Vec3::new(r, 0.48 * s, r);
                    stamp_sparse_proxy(
                        origin_m,
                        min_w,
                        max_w,
                        material::LEAVES,
                        |q| {
                            let d = q - center;
                            (d.x * d.x + d.z * d.z) / (r * r)
                                + (d.y * d.y) / ((0.48 * s) * (0.48 * s))
                                <= 1.0
                        },
                        out_grid,
                        out_pool,
                    );
                }
                RT_PROXY_GRASS_TALL | RT_PROXY_GRASS | RT_PROXY_GRASS_SHORT
                | RT_PROXY_FLOWER | RT_PROXY_REED => {
                    let (r, h) = match proxy.kind {
                        RT_PROXY_GRASS_TALL => (0.42, 0.90),
                        RT_PROXY_GRASS_SHORT => (0.30, 0.34),
                        RT_PROXY_FLOWER => (0.48, 0.48),
                        RT_PROXY_REED => (0.45, 1.18),
                        _ => (0.36, 0.68),
                    };
                    let r = r * s;
                    let h = h * s;
                    let min_w = p - Vec3::new(r, 0.0, r);
                    let max_w = p + Vec3::new(r, h, r);
                    stamp_sparse_proxy(
                        origin_m,
                        min_w,
                        max_w,
                        material::LEAVES,
                        |q| {
                            let y = q.y - p.y;
                            if y < 0.0 || y > h {
                                return false;
                            }
                            let d = q - p;
                            let rr = r * (1.0 - 0.35 * (y / h));
                            d.x * d.x + d.z * d.z <= rr * rr
                        },
                        out_grid,
                        out_pool,
                    );
                }
                RT_PROXY_PEBBLE => {
                    let center = p + Vec3::new(0.0, 0.16, 0.0);
                    let rr = 0.42;
                    stamp_sparse_proxy(
                        origin_m,
                        center - Vec3::new(rr, 0.22, rr),
                        center + Vec3::new(rr, 0.22, rr),
                        material::STONE,
                        |q| {
                            let d = q - center;
                            d.length_squared() <= rr * rr
                        },
                        out_grid,
                        out_pool,
                    );
                }
                k if (RT_PROXY_ROCK_BASE..RT_PROXY_ROCK_BASE + 4).contains(&k) => {
                    let vi = (k - RT_PROXY_ROCK_BASE) as usize;
                    let (rx, ry, rz) = match vi {
                        0 => (0.80, 0.62, 0.68),
                        1 => (0.72, 0.74, 0.64),
                        2 => (0.92, 0.48, 0.76),
                        _ => (0.62, 0.84, 0.60),
                    };
                    let center = p + Vec3::new(0.0, ry * 0.75, 0.0);
                    stamp_bricks_where(
                        origin_m,
                        center - Vec3::new(rx, ry, rz),
                        center + Vec3::new(rx, ry, rz),
                        material::STONE,
                        |q| {
                            let d = q - center;
                            (d.x * d.x) / (rx * rx)
                                + (d.y * d.y) / (ry * ry)
                                + (d.z * d.z) / (rz * rz)
                                <= 1.0
                        },
                        out_grid,
                    );
                }
                k if (RT_PROXY_MUSHROOM_BASE..RT_PROXY_MUSHROOM_BASE + 4).contains(&k) => {
                    let center = p + Vec3::new(0.0, 0.22, 0.0);
                    let rr = 0.20;
                    stamp_sparse_proxy(
                        origin_m,
                        center - Vec3::new(rr, 0.22, rr),
                        center + Vec3::new(rr, 0.22, rr),
                        material::MUSHROOM_CAP,
                        |q| {
                            let d = q - center;
                            d.length_squared() <= rr * rr
                        },
                        out_grid,
                        out_pool,
                    );
                }
                k if (RT_PROXY_LOG_BASE..RT_PROXY_LOG_BASE + 2).contains(&k) => {
                    let vi = k - RT_PROXY_LOG_BASE;
                    if vi == 0 {
                        let yaw = proxy.yaw;
                        let axis = Vec3::new(yaw.cos(), 0.0, yaw.sin());
                        let a = p + Vec3::new(0.0, 0.18, 0.0) - axis * 1.75;
                        let b = p + Vec3::new(0.0, 0.18, 0.0) + axis * 1.75;
                        let rad = 0.30 + 0.25; // 0.25 m tuğla merkez payı
                        stamp_bricks_where(
                            origin_m,
                            a.min(b) - Vec3::splat(rad),
                            a.max(b) + Vec3::splat(rad),
                            material::WOOD,
                            |q| dist_to_segment(q, a, b) <= rad,
                            out_grid,
                        );
                    } else {
                        let a = p + Vec3::new(0.0, 0.05, 0.0);
                        let b = p + Vec3::new(0.0, 0.70, 0.0);
                        let rad = 0.42 + 0.25;
                        stamp_bricks_where(
                            origin_m,
                            a.min(b) - Vec3::splat(rad),
                            a.max(b) + Vec3::splat(rad),
                            material::WOOD,
                            |q| dist_to_segment(q, a, b) <= rad,
                            out_grid,
                        );
                    }
                }
                k if (RT_PROXY_CACTUS_BASE..RT_PROXY_CACTUS_BASE + 4).contains(&k) => {
                    let vi = (k - RT_PROXY_CACTUS_BASE) as f32;
                    let h = (1.9 + vi * 0.45) * s;
                    let rad = 0.30 * s;
                    let min_w = p - Vec3::new(rad, 0.0, rad);
                    let max_w = p + Vec3::new(rad, h, rad);
                    stamp_sparse_proxy(
                        origin_m,
                        min_w,
                        max_w,
                        material::CACTUS,
                        |q| {
                            let y = q.y - p.y;
                            if y < 0.0 || y > h {
                                return false;
                            }
                            let d = q - p;
                            d.x * d.x + d.z * d.z <= rad * rad
                        },
                        out_grid,
                        out_pool,
                    );
                }
                RT_PROXY_RUIN_ALTAR => {
                    let min_w = p + Vec3::new(-1.25, -0.1, -0.85);
                    let max_w = p + Vec3::new(1.25, 2.65, 0.85);
                    stamp_bricks_where(
                        origin_m,
                        min_w,
                        max_w,
                        material::STONE,
                        |q| q.x >= min_w.x && q.x <= max_w.x && q.z >= min_w.z && q.z <= max_w.z && q.y >= min_w.y && q.y <= max_w.y,
                        out_grid,
                    );
                }
                RT_PROXY_RUIN_MONUMENT => {
                    let min_w = p + Vec3::new(-0.55, -0.1, -0.55);
                    let max_w = p + Vec3::new(0.55, 2.15, 0.55);
                    stamp_bricks_where(
                        origin_m,
                        min_w,
                        max_w,
                        material::STONE,
                        |q| q.x >= min_w.x && q.x <= max_w.x && q.z >= min_w.z && q.z <= max_w.z && q.y >= min_w.y && q.y <= max_w.y,
                        out_grid,
                    );
                }
                _ => {}
            }
        }
    }
}

fn tree_metrics(variant: u8) -> (f32, f32, f32, f32, bool) {
    // (ağaç yüksekliği, taç başlangıcı, taç taban yarıçapı, gövde yarıçapı, kuru ölü ağaç)
    match variant {
        0 => (15.8, 3.0, 2.25, 0.28, false),
        1 => (18.0, 3.4, 2.45, 0.31, false),
        2 => (14.2, 2.8, 2.05, 0.25, false),
        3 => (16.6, 3.6, 2.40, 0.29, false),
        4 => (18.8, 4.0, 2.55, 0.33, false),
        5 => (15.0, 3.1, 2.15, 0.26, false),
        6 => (16.4, 3.2, 2.10, 0.27, false),
        7 => (10.6, 3.2, 2.10, 0.27, true),
        8 => (20.4, 4.2, 2.65, 0.36, false),
        _ => (12.8, 3.6, 2.50, 0.42, true),
    }
}

fn stamp_tree_proxy(
    origin_m: Vec3,
    max_m: Vec3,
    pos: Vec3,
    scale: f32,
    variant: u8,
    out_grid: &mut [u32],
) {
    let (tree_h, crown_y0, base_r, trunk_r, dead) = tree_metrics(variant);
    let tree_h = tree_h * scale;
    let crown_y0 = crown_y0 * scale;
    let base_r = base_r * scale;
    let trunk_r = trunk_r * scale;

    if !dead {
        let y_min = pos.y + crown_y0;
        let y_max = pos.y + tree_h;
        if y_max >= origin_m.y && y_min <= max_m.y {
            let r_max = base_r * 1.05;
            stamp_bricks_where(
                origin_m,
                Vec3::new(pos.x - r_max, y_min, pos.z - r_max),
                Vec3::new(pos.x + r_max, y_max, pos.z + r_max),
                material::LEAVES,
                |q| {
                    let y = q.y - pos.y;
                    if y < crown_y0 || y > tree_h {
                        return false;
                    }
                    let t = ((y - crown_y0) / (tree_h - crown_y0).max(0.1)).clamp(0.0, 1.0);
                    let tier = 0.80 + 0.20 * ((t * 22.0) + variant as f32).sin().abs();
                    let rr = base_r * (1.0 - t).powf(0.68) * tier;
                    let dx = q.x - pos.x;
                    let dz = q.z - pos.z;
                    dx * dx + dz * dz <= rr * rr
                },
                out_grid,
            );
        }
    }

    // Gövde: tuğla merkezi yerine tuğla kutusunun gövdeye en yakın kenarını test et ki ince gövde kaybolmasın.
    let y0 = pos.y - 0.12 * scale;
    let y1 = pos.y + (crown_y0 + 1.2 * scale).min(tree_h);
    let r_ov = trunk_r;
    if y1 >= origin_m.y && y0 <= max_m.y {
        stamp_bricks_where(
            origin_m,
            Vec3::new(pos.x - r_ov, y0, pos.z - r_ov),
            Vec3::new(pos.x + r_ov, y1, pos.z + r_ov),
            material::WOOD,
            |q| {
                if q.y < y0 || q.y > y1 {
                    return false;
                }
                let dx = ((q.x - pos.x).abs() - RT_BRICK_M * 0.5).max(0.0);
                let dz = ((q.z - pos.z).abs() - RT_BRICK_M * 0.5).max(0.0);
                dx * dx + dz * dz <= r_ov * r_ov
            },
            out_grid,
        );
    }
}

fn dist_to_segment(p: Vec3, a: Vec3, b: Vec3) -> f32 {
    let ab = b - a;
    let t = ((p - a).dot(ab) / ab.length_squared().max(1e-6)).clamp(0.0, 1.0);
    (p - (a + ab * t)).length()
}

/// Boş tuğla hücrelerini doğrudan homojen malzemeyle doldurur (havuz tüketmez).
fn stamp_bricks_where<F: Fn(Vec3) -> bool>(
    origin_m: Vec3,
    min_w: Vec3,
    max_w: Vec3,
    mat: u8,
    inside: F,
    out_grid: &mut [u32],
) {
    let grid_max = Vec3::new(
        origin_m.x + RT_GRID_XZ as f32 * RT_BRICK_M,
        origin_m.y + RT_GRID_Y as f32 * RT_BRICK_M,
        origin_m.z + RT_GRID_XZ as f32 * RT_BRICK_M,
    );
    if max_w.x <= origin_m.x
        || min_w.x >= grid_max.x
        || max_w.y <= origin_m.y
        || min_w.y >= grid_max.y
        || max_w.z <= origin_m.z
        || min_w.z >= grid_max.z
    {
        return;
    }
    let bx0 = (((min_w.x - origin_m.x) / RT_BRICK_M).floor() as i32).clamp(0, RT_GRID_XZ as i32 - 1);
    let bx1 = (((max_w.x - origin_m.x) / RT_BRICK_M).ceil() as i32).clamp(0, RT_GRID_XZ as i32);
    let by0 = (((min_w.y - origin_m.y) / RT_BRICK_M).floor() as i32).clamp(0, RT_GRID_Y as i32 - 1);
    let by1 = (((max_w.y - origin_m.y) / RT_BRICK_M).ceil() as i32).clamp(0, RT_GRID_Y as i32);
    let bz0 = (((min_w.z - origin_m.z) / RT_BRICK_M).floor() as i32).clamp(0, RT_GRID_XZ as i32 - 1);
    let bz1 = (((max_w.z - origin_m.z) / RT_BRICK_M).ceil() as i32).clamp(0, RT_GRID_XZ as i32);

    for bz in bz0..bz1 {
        for by in by0..by1 {
            for bx in bx0..bx1 {
                let center = Vec3::new(
                    origin_m.x + (bx as f32 + 0.5) * RT_BRICK_M,
                    origin_m.y + (by as f32 + 0.5) * RT_BRICK_M,
                    origin_m.z + (bz as f32 + 0.5) * RT_BRICK_M,
                );
                if !inside(center) {
                    continue;
                }
                let gi = (bz as usize * RT_GRID_Y + by as usize) * RT_GRID_XZ + bx as usize;
                if out_grid[gi] == 0 {
                    out_grid[gi] = 0x8000_0000u32 | (mat as u32);
                }
            }
        }
    }
}

/// Küçük bitki/prop siluetlerini 0.25 m ızgarada seyrek 0.125 m küpçüklerle (damalı) basar.
fn stamp_sparse_proxy<F: Fn(Vec3) -> bool>(
    origin_m: Vec3,
    min_w: Vec3,
    max_w: Vec3,
    mat: u8,
    inside: F,
    out_grid: &mut [u32],
    out_pool: &mut Vec<u32>,
) {
    let grid_max = Vec3::new(
        origin_m.x + RT_GRID_XZ as f32 * RT_BRICK_M,
        origin_m.y + RT_GRID_Y as f32 * RT_BRICK_M,
        origin_m.z + RT_GRID_XZ as f32 * RT_BRICK_M,
    );
    if max_w.x <= origin_m.x
        || min_w.x >= grid_max.x
        || max_w.y <= origin_m.y
        || min_w.y >= grid_max.y
        || max_w.z <= origin_m.z
        || min_w.z >= grid_max.z
    {
        return;
    }
    const STEP_M: f32 = 0.25;
    let bx0 = ((min_w.x - origin_m.x) / STEP_M).floor() as i32;
    let bx1 = ((max_w.x - origin_m.x) / STEP_M).ceil() as i32;
    let by0 = ((min_w.y - origin_m.y) / STEP_M).floor() as i32;
    let by1 = ((max_w.y - origin_m.y) / STEP_M).ceil() as i32;
    let bz0 = ((min_w.z - origin_m.z) / STEP_M).floor() as i32;
    let bz1 = ((max_w.z - origin_m.z) / STEP_M).ceil() as i32;

    for bz in bz0..bz1 {
        for by in by0..by1 {
            for bx in bx0..bx1 {
                // 3B damalı seyreltme: gölge ışınları kısmen geçer, kaba katı blok oluşmaz.
                if ((bx.wrapping_add(by).wrapping_add(bz)) & 1) != 0 {
                    continue;
                }
                let point = Vec3::new(
                    origin_m.x + (bx as f32 + 0.5) * STEP_M,
                    origin_m.y + (by as f32 + 0.5) * STEP_M,
                    origin_m.z + (bz as f32 + 0.5) * STEP_M,
                );
                if !inside(point) {
                    continue;
                }
                let vx0 = ((point.x - origin_m.x - 0.0625) / MICRO_VOXEL_M).floor() as i32;
                let vy0 = ((point.y - origin_m.y - 0.0625) / MICRO_VOXEL_M).floor() as i32;
                let vz0 = ((point.z - origin_m.z - 0.0625) / MICRO_VOXEL_M).floor() as i32;
                for dz in 0..2 {
                    for dy in 0..2 {
                        for dx in 0..2 {
                            set_vox_proxy(vx0 + dx, vy0 + dy, vz0 + dz, mat, out_grid, out_pool);
                        }
                    }
                }
            }
        }
    }
}

fn set_vox_proxy(vx: i32, vy: i32, vz: i32, mat: u8, grid: &mut [u32], pool: &mut Vec<u32>) {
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
    // Homojen katı tuğla zaten tamamen doludur; içine proxy yazılmayacağı için havuz tuğlası ayırma.
    if (cur & 0x8000_0000) != 0 {
        return;
    }
    let pool_idx = if cur == 0 {
        let cur_bricks = pool.len() / RT_BRICK_U32_LEN;
        if cur_bricks >= RT_MAX_BRICKS {
            return;
        }
        pool.resize(pool.len() + RT_BRICK_U32_LEN, 0u32);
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
}
