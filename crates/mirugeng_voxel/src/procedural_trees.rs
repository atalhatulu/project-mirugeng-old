//! Deterministik Çok-Katmanlı Prosedürel Ağaç Üreticisi.
//!
//! Her ağaç kendi tohumu (`tree_seed`) ile:
//! - Kıvrımlı ana gövde ve yüzey kökleri,
//! - 3 seviyeli budaklı dal iskeleti (ana dallar -> ikincil dallar -> ince uç dallar),
//! - Dalların ucunda yuvarlak/oval toplar yerine 3B gürültüyle kenarları oyulmuş,
//!   dal yönüne uzanan anizotropik, basamaklı/köşeli yaprak rafları ve doğal gökyüzü boşlukları üretir.

use std::sync::OnceLock;

use glam::{Vec3, Vec3Swizzles};

use crate::greedy_mesher::{PaddedChunk, PADDED_SIZE};
use crate::{hash3_f32, material};

/// 10 bağımsız prosedürel ağaç türü ve her tür için 3 atomik voksel LOD seviyesi (şekil değişmez, voksel büyür).
pub const TREE_KIND_COUNT: usize = 10;
pub const TREE_LOD_COUNT: usize = 3;
pub const TREE_ATLAS_SLOTS: usize = TREE_KIND_COUNT * TREE_LOD_COUNT;
pub const TREE_LOD_VOXEL_M: [f32; TREE_LOD_COUNT] = [0.125, 0.35, 0.85];

pub const ALL_TREE_KINDS: [ProcTreeKind; TREE_KIND_COUNT] = [
    ProcTreeKind::Oak,
    ProcTreeKind::Birch,
    ProcTreeKind::AutumnOak,
    ProcTreeKind::WeepingWillow,
    ProcTreeKind::Pine,
    ProcTreeKind::Jungle,
    ProcTreeKind::Acacia,
    ProcTreeKind::Palm,
    ProcTreeKind::Cherry,
    ProcTreeKind::Redwood,
];

#[inline]
pub const fn tree_kind_index(kind: ProcTreeKind) -> usize {
    match kind {
        ProcTreeKind::Oak => 0,
        ProcTreeKind::Birch => 1,
        ProcTreeKind::AutumnOak => 2,
        ProcTreeKind::WeepingWillow => 3,
        ProcTreeKind::Pine => 4,
        ProcTreeKind::Jungle => 5,
        ProcTreeKind::Acacia => 6,
        ProcTreeKind::Palm => 7,
        ProcTreeKind::Cherry => 8,
        ProcTreeKind::Redwood => 9,
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct BakedTreeVertex {
    pub pos_wind: [f32; 4],
    pub norm_ao: [f32; 4],
    pub color_tint: [f32; 4],
}

#[derive(Clone, Copy, Debug, Default)]
pub struct BakedTreeRange {
    pub index_offset: u32,
    pub index_count: u32,
    pub vertex_offset: i32,
}

/// Bir ağaç türünün LOD 0 (`12.5 cm`) pişirilmiş voksel ızgarası — GPU mesh ile %100 birebir aynı!
/// İlk vuruşta `stamp_tree_voxels` bu önbellekten okuyarak sıfır şekil değişimiyle vokselleri dünyaya basar.
pub struct CanonicalTreeVoxels {
    pub r_cells: i32,
    pub y_min_c: i32,
    pub nx: usize,
    pub ny: usize,
    pub nz: usize,
    pub grid: Vec<u8>,
    pub solid: Vec<(i16, i16, i16, u8)>,
}

impl CanonicalTreeVoxels {
    #[inline]
    pub fn get(&self, gx: i32, gy: i32, gz: i32) -> u8 {
        let ix = gx + self.r_cells;
        let iy = gy - self.y_min_c;
        let iz = gz + self.r_cells;
        if ix < 0
            || iy < 0
            || iz < 0
            || (ix as usize) >= self.nx
            || (iy as usize) >= self.ny
            || (iz as usize) >= self.nz
        {
            return material::AIR;
        }
        self.grid[ix as usize + (iy as usize * self.nz + iz as usize) * self.nx]
    }
}

const CANONICAL_LOCK_INIT: OnceLock<CanonicalTreeVoxels> = OnceLock::new();
static CANONICAL_TREE_CACHE: [OnceLock<CanonicalTreeVoxels>; TREE_KIND_COUNT] =
    [CANONICAL_LOCK_INIT; TREE_KIND_COUNT];

fn build_canonical_tree_voxels(ki: usize) -> CanonicalTreeVoxels {
    let kind = ALL_TREE_KINDS[ki % TREE_KIND_COUNT];
    let vox_m = TREE_LOD_VOXEL_M[0];
    let canonical_seed = 0x5452_4545_0000_0001u64
        .wrapping_add(((ki % TREE_KIND_COUNT) as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15));
    let seed_hash = ((ki % TREE_KIND_COUNT) as i32 + 1).wrapping_mul(73);
    let skel = build_tree_skeleton(kind, canonical_seed, vox_m);
    let r_cells = (skel.max_radius / vox_m).ceil() as i32 + 1;
    let y_min_c = (-0.5 / vox_m).floor() as i32;
    let y_max_c = (skel.total_height / vox_m).ceil() as i32 + 1;
    let nx = (r_cells * 2 + 1) as usize;
    let ny = (y_max_c - y_min_c + 1) as usize;
    let nz = nx;
    let mut grid = vec![material::AIR; nx * ny * nz];
    let mut solid = Vec::with_capacity(6144);
    let strand_r = (vox_m * 0.78).max(0.14);
    let strand_r2 = strand_r * strand_r;

    for iz in 0..nz {
        let gz = iz as i32 - r_cells;
        let pz = (gz as f32 + 0.5) * vox_m;
        for iy in 0..ny {
            let gy = iy as i32 + y_min_c;
            let py = (gy as f32 + 0.5) * vox_m;
            for ix in 0..nx {
                let gx = ix as i32 - r_cells;
                let px = (gx as f32 + 0.5) * vox_m;
                let mat = sample_tree_voxel(
                    &skel,
                    Vec3::new(px, py, pz),
                    gx,
                    gy,
                    gz,
                    vox_m,
                    strand_r2,
                    seed_hash,
                    false,
                );
                if mat != material::AIR {
                    grid[ix + (iy * nz + iz) * nx] = mat;
                    solid.push((gx as i16, gy as i16, gz as i16, mat));
                }
            }
        }
    }

    CanonicalTreeVoxels {
        r_cells,
        y_min_c,
        nx,
        ny,
        nz,
        grid,
        solid,
    }
}

/// İlgili ağaç türünün pişirilmiş LOD 0 (`12.5 cm`) voksel ızgarasını döndürür (önbellekli, < 0.01 ms).
pub fn get_canonical_tree_voxels(kind_idx: usize) -> &'static CanonicalTreeVoxels {
    let ki = kind_idx % TREE_KIND_COUNT;
    CANONICAL_TREE_CACHE[ki].get_or_init(|| build_canonical_tree_voxels(ki))
}

pub struct BakedTreeAtlas {
    pub vertices: Vec<BakedTreeVertex>,
    pub indices: Vec<u32>,
    pub ranges: [BakedTreeRange; TREE_ATLAS_SLOTS],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProcTreeKind {
    Oak,
    Birch,
    AutumnOak,
    WeepingWillow,
    Pine,
    Jungle,
    Acacia,
    Palm,
    Cherry,
    Redwood,
}

#[inline]
fn rng_f32(state: &mut u64) -> f32 {
    *state = state
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    ((*state >> 33) as u32) as f32 / (u32::MAX as f32)
}

#[inline]
fn dist_sq_point_segment(p: Vec3, a: Vec3, b: Vec3) -> (f32, f32) {
    let ab = b - a;
    let len2 = ab.length_squared().max(1e-6);
    let t = ((p - a).dot(ab) / len2).clamp(0.0, 1.0);
    let proj = a + ab * t;
    ((p - proj).length_squared(), t)
}

#[inline]
fn smoothstep(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

/// 3B tutarlı değer gürültüsü ([-1.0, 1.0]); tekil voksel paraziti yerine
/// çok-vokselli bloklu çıkıntılar, oyuklar ve katmanlı kenarlar üretir.
#[inline]
fn value_noise_3d(p: Vec3, seed: i32) -> f32 {
    let fx = p.x.floor();
    let fy = p.y.floor();
    let fz = p.z.floor();
    let ix = fx as i32;
    let iy = fy as i32;
    let iz = fz as i32;

    let ux = smoothstep(p.x - fx);
    let uy = smoothstep(p.y - fy);
    let uz = smoothstep(p.z - fz);

    let c000 = hash3_f32(ix + seed, iy, iz - seed);
    let c100 = hash3_f32(ix + 1 + seed, iy, iz - seed);
    let c010 = hash3_f32(ix + seed, iy + 1, iz - seed);
    let c110 = hash3_f32(ix + 1 + seed, iy + 1, iz - seed);
    let c001 = hash3_f32(ix + seed, iy, iz + 1 - seed);
    let c101 = hash3_f32(ix + 1 + seed, iy, iz + 1 - seed);
    let c011 = hash3_f32(ix + seed, iy + 1, iz + 1 - seed);
    let c111 = hash3_f32(ix + 1 + seed, iy + 1, iz + 1 - seed);

    let x00 = c000 + (c100 - c000) * ux;
    let x10 = c010 + (c110 - c010) * ux;
    let x01 = c001 + (c101 - c001) * ux;
    let x11 = c011 + (c111 - c011) * ux;

    let y0 = x00 + (x10 - x00) * uy;
    let y1 = x01 + (x11 - x01) * uy;

    (y0 + (y1 - y0) * uz) * 2.0 - 1.0
}

#[derive(Clone, Copy, Debug)]
pub struct LeafShelf {
    pub center: Vec3,
    pub forward: Vec3,
    pub right: Vec3,
    pub up: Vec3,
    /// Anizotropik yarı-boyutlar: (x: dal yönü uzunluğu, y: kalınlık, z: yan genişlik)
    pub half_extents: Vec3,
    pub droop: f32,
    pub aabb_half: Vec3,
    pub seed_offset: i32,
}

impl LeafShelf {
    fn new(
        center: Vec3,
        dir_hint: Vec3,
        up_hint: Vec3,
        half_extents: Vec3,
        droop: f32,
        seed_offset: i32,
    ) -> Self {
        let up_n = up_hint.normalize_or_zero();
        let up = if up_n.length_squared() > 0.5 {
            up_n
        } else {
            Vec3::Y
        };
        let mut fwd = dir_hint - up * dir_hint.dot(up);
        if fwd.length_squared() < 1e-4 {
            fwd = Vec3::X;
        }
        let forward = fwd.normalize();
        let right = forward.cross(up).normalize_or_zero();
        let up = right.cross(forward).normalize();

        let hx = half_extents.x.max(0.28);
        let hy = half_extents.y.max(0.20);
        let hz = half_extents.z.max(0.26);
        let ext = Vec3::new(hx, hy, hz);

        // Dünya eksenli muhafazakar AABB yarı-boyutları (gürültü ve sarkma payı dahil)
        let pad = 1.48;
        let ax = (forward.x.abs() * hx + up.x.abs() * hy + right.x.abs() * hz) * pad;
        let ay = (forward.y.abs() * hx + up.y.abs() * hy + right.y.abs() * hz) * pad + droop + 0.35;
        let az = (forward.z.abs() * hx + up.z.abs() * hy + right.z.abs() * hz) * pad;

        Self {
            center,
            forward,
            right,
            up,
            half_extents: ext,
            droop,
            aabb_half: Vec3::new(ax, ay, az),
            seed_offset,
        }
    }
}

pub struct TreeSkeleton {
    pub kind: ProcTreeKind,
    pub trunk_mat: u8,
    pub leaf_mat: u8,
    pub trunk_segs: Vec<(Vec3, Vec3, f32, f32)>, // (a, b, r_a, r_b)
    pub leaf_shelves: Vec<LeafShelf>,
    pub willow_strands: Vec<(Vec3, f32, i32)>, // (anchor, drop_len, seed_offset)
    pub max_radius: f32,
    pub total_height: f32,
}

/// Ortak deterministik ağaç temel boyutları ve ilk RNG durumu (`build_tree_skeleton` ve `stamp_coarse_tree` %100 senkron).
#[inline]
pub(crate) fn sample_tree_dims(
    kind: ProcTreeKind,
    tree_seed: u64,
) -> (u8, u8, f32, f32, f32, f32, f32, u64) {
    let mut rng = tree_seed ^ 0x9E37_79B9_7F4A_7C15;
    let base_yaw = rng_f32(&mut rng) * std::f32::consts::TAU;
    let lean_x = (rng_f32(&mut rng) - 0.5) * 0.14;
    let lean_z = (rng_f32(&mut rng) - 0.5) * 0.14;

    let (trunk_mat, leaf_mat, h_min, h_max, base_r): (u8, u8, f32, f32, f32) = match kind {
        ProcTreeKind::Oak => (material::WOOD, material::LEAVES, 7.6, 11.4, 0.68),
        ProcTreeKind::Birch => (material::BIRCH_WOOD, material::BIRCH_LEAVES, 7.4, 11.2, 0.40),
        ProcTreeKind::AutumnOak => (material::WOOD, material::AUTUMN_LEAVES, 7.4, 11.0, 0.62),
        ProcTreeKind::WeepingWillow => (material::WOOD, material::LEAVES, 7.6, 11.2, 0.68),
        ProcTreeKind::Pine => (material::WOOD, material::LEAVES, 9.4, 14.6, 0.56),
        ProcTreeKind::Jungle => (material::WOOD, material::LEAVES, 9.2, 13.8, 0.82),
        ProcTreeKind::Acacia => (material::WOOD, material::LEAVES, 6.8, 10.2, 0.52),
        ProcTreeKind::Palm => (material::WOOD, material::LEAVES, 8.5, 11.5, 0.34),
        ProcTreeKind::Cherry => (material::WOOD, material::CHERRY_LEAVES, 6.5, 9.5, 0.54),
        ProcTreeKind::Redwood => (material::WOOD, material::LEAVES, 14.0, 19.5, 1.18),
    };

    let height = h_min + rng_f32(&mut rng) * (h_max - h_min);
    (trunk_mat, leaf_mat, base_r, base_yaw, lean_x, lean_z, height, rng)
}

/// Her ağaç konumu ve tohumu için 3 seviyeli budaklı dal iskeleti ve
/// köşeli/basamaklı anizotropik yaprak rafları oluşturur.
pub fn build_tree_skeleton(kind: ProcTreeKind, tree_seed: u64, voxel_m: f32) -> TreeSkeleton {
    let (trunk_mat, leaf_mat, base_r, base_yaw, lean_x, lean_z, height, mut rng) =
        sample_tree_dims(kind, tree_seed);
    let r0 = base_r.max(voxel_m * 0.58);
    let min_twig_r = (voxel_m * 0.48).max(0.11);
    let mut trunk_segs = Vec::with_capacity(64);
    let mut leaf_shelves = Vec::with_capacity(48);
    let mut willow_strands = Vec::new();

    let mut max_r = 2.5f32;
    let mut max_y = height;

    // 1. Ana gövde
    let trunk_top_frac = match kind {
        ProcTreeKind::Pine => 0.90,
        ProcTreeKind::Redwood => 0.94,
        ProcTreeKind::Palm => 0.90,
        ProcTreeKind::Birch => 0.78,
        ProcTreeKind::Jungle => 0.64,
        ProcTreeKind::Acacia => 0.54,
        ProcTreeKind::Cherry => 0.46,
        _ => 0.56,
    };
    let wiggle_amp = match kind {
        ProcTreeKind::Pine => 0.16,
        ProcTreeKind::Redwood => 0.08,
        ProcTreeKind::Acacia => 0.52,
        ProcTreeKind::Cherry => 0.42,
        ProcTreeKind::Jungle => 0.28,
        _ => 0.34,
    };
    let (eff_lean_x, eff_lean_z) = if kind == ProcTreeKind::Redwood {
        (lean_x * 0.28, lean_z * 0.28)
    } else {
        (lean_x, lean_z)
    };
    let mut prev = Vec3::ZERO;
    if kind == ProcTreeKind::Palm {
        // Palmiye: tek ince, zarif S-kıvrımlı gövde
        let sweep_dir = Vec3::new(base_yaw.cos(), 0.0, base_yaw.sin());
        let perp_dir = Vec3::new(-sweep_dir.z, 0.0, sweep_dir.x);
        let sweep_len = 1.10 + rng_f32(&mut rng) * 1.15;
        let segs = 7usize;
        for s in 1..=segs {
            let f = s as f32 / segs as f32;
            let y = height * trunk_top_frac * f;
            let curve = (f * 1.55).sin() * sweep_len * 0.55 + f * sweep_len * 0.45;
            let sway = (f * 2.6).sin() * 0.16;
            let next = sweep_dir * curve + perp_dir * sway + Vec3::Y * y;
            let ra = if s == 1 {
                r0 * 1.24
            } else {
                (r0 * (1.0 - (f - 1.0 / segs as f32) * 0.42)).max(min_twig_r)
            };
            let rb = (r0 * (1.0 - f * 0.44)).max(min_twig_r);
            trunk_segs.push((prev, next, ra, rb));
            max_r = max_r.max(next.xz().length() + ra + 0.35);
            max_y = max_y.max(next.y + 0.5);
            prev = next;
        }
    } else {
        let segs = if kind == ProcTreeKind::Redwood { 6usize } else { 5usize };
        for s in 1..=segs {
            let f = s as f32 / segs as f32;
            let y = height * trunk_top_frac * f;
            let wiggle_x = (f * 3.7 + base_yaw).sin() * wiggle_amp * f;
            let wiggle_z = (f * 3.1 + base_yaw).cos() * wiggle_amp * f;
            let next = Vec3::new(eff_lean_x * y + wiggle_x, y, eff_lean_z * y + wiggle_z);
            let (ra, rb) = if kind == ProcTreeKind::Redwood {
                let prev_f = (s - 1) as f32 / segs as f32;
                let r_a = if s == 1 {
                    r0 * 1.48
                } else {
                    (r0 * (1.06 - prev_f * 0.78)).max(min_twig_r)
                };
                let r_b = (r0 * (1.06 - f * 0.80)).max(min_twig_r);
                (r_a, r_b)
            } else {
                let r_a = r0 * (1.0 - (f - 1.0 / segs as f32) * 0.52);
                let r_b = (r0 * (1.0 - f * 0.58)).max(min_twig_r);
                (r_a, r_b)
            };
            trunk_segs.push((prev, next, ra, rb));
            max_r = max_r.max(next.xz().length() + ra + 0.30);
            max_y = max_y.max(next.y + 0.5);
            prev = next;
        }
    }
    let trunk_tip = prev;

    // 2. Güçlü, iki segmentli kıvrımlı yüzey/payanda kökleri (eğimde havada kalmaz!)
    let root_cnt = match kind {
        ProcTreeKind::Birch => 3,
        ProcTreeKind::Palm => 4,
        ProcTreeKind::Jungle => 6,
        ProcTreeKind::Redwood => 7,
        _ => 4 + (rng_f32(&mut rng) * 2.0) as usize,
    };
    for ri in 0..root_cnt {
        let ang = base_yaw
            + (ri as f32 / root_cnt as f32) * std::f32::consts::TAU
            + (rng_f32(&mut rng) - 0.5) * 0.45;
        let len = (0.95 + rng_f32(&mut rng) * 0.95)
            * match kind {
                ProcTreeKind::Birch => 0.62,
                ProcTreeKind::Palm => 0.56,
                ProcTreeKind::Jungle => 1.55,
                ProcTreeKind::Redwood => 1.72,
                _ => 1.05,
            };
        let root_h = match kind {
            ProcTreeKind::Redwood => 2.10 + rng_f32(&mut rng) * 1.05,
            ProcTreeKind::Jungle => 1.45 + rng_f32(&mut rng) * 0.65,
            ProcTreeKind::Palm => 0.44 + rng_f32(&mut rng) * 0.18,
            _ => 0.78 + rng_f32(&mut rng) * 0.36,
        };
        let a = Vec3::new(0.0, root_h, 0.0);
        let mid = Vec3::new(ang.cos() * len * 0.52, root_h * 0.32, ang.sin() * len * 0.52);
        let b = Vec3::new(ang.cos() * len, -0.22, ang.sin() * len);
        trunk_segs.push((a, mid, r0 * 0.68, r0 * 0.46));
        trunk_segs.push((mid, b, r0 * 0.46, (voxel_m * 0.48).max(0.14)));
        max_r = max_r.max(b.xz().length() + 0.35);
    }

    let mut seed_idx = 101i32;
    let mut push_shelf =
        |center: Vec3, dir_hint: Vec3, up_hint: Vec3, rx: f32, ry: f32, rz: f32, droop: f32| {
            seed_idx = seed_idx.wrapping_add(37);
            let shelf = LeafShelf::new(
                center,
                dir_hint,
                up_hint,
                Vec3::new(rx, ry, rz),
                droop,
                seed_idx,
            );
            max_r = max_r.max(center.xz().length() + shelf.aabb_half.x.max(shelf.aabb_half.z) + 0.25);
            max_y = max_y.max(center.y + shelf.aabb_half.y + 0.25);
            leaf_shelves.push(shelf);
        };

    if kind == ProcTreeKind::Palm {
        // Palmiye: tepe göbeğinden dışa yayılan ve uçlara doğru hafif sarkan uzun yaprak yelpazeleri
        push_shelf(
            trunk_tip + Vec3::Y * 0.28,
            Vec3::new(base_yaw.cos(), 0.0, base_yaw.sin()),
            Vec3::Y,
            0.48,
            0.34,
            0.48,
            0.05,
        );

        let spokes = 7 + (rng_f32(&mut rng) * 3.0) as usize;
        for fi in 0..spokes {
            let ang = base_yaw
                + (fi as f32 / spokes as f32) * std::f32::consts::TAU
                + (rng_f32(&mut rng) - 0.5) * 0.24;
            let dir = Vec3::new(ang.cos(), 0.0, ang.sin());
            let frond_len = 2.65 + rng_f32(&mut rng) * 1.05;
            let rib_end = trunk_tip + dir * (frond_len * 0.28) + Vec3::Y * 0.34;
            trunk_segs.push((
                trunk_tip,
                rib_end,
                (r0 * 0.34).max(min_twig_r),
                min_twig_r,
            ));

            // 3 kademeli yay çizen ve uca doğru sarkan palmiye yaprağı
            let rise_up = (Vec3::Y - dir * 0.36).normalize();
            let mid_up = (Vec3::Y + dir * 0.14).normalize();
            let tip_up = (Vec3::Y + dir * 0.54).normalize();
            push_shelf(
                trunk_tip + dir * (frond_len * 0.28) + Vec3::Y * (0.44 + rng_f32(&mut rng) * 0.14),
                dir,
                rise_up,
                frond_len * 0.25,
                0.22,
                0.50,
                0.12,
            );
            push_shelf(
                trunk_tip + dir * (frond_len * 0.60) + Vec3::Y * (0.36 + rng_f32(&mut rng) * 0.16),
                dir,
                mid_up,
                frond_len * 0.26,
                0.21,
                0.54,
                0.30,
            );
            push_shelf(
                trunk_tip + dir * (frond_len * 0.90) + Vec3::Y * (-0.22 + rng_f32(&mut rng) * 0.16),
                dir,
                tip_up,
                frond_len * 0.22,
                0.20,
                0.38,
                0.42,
            );
        }

        // Üst taç: daha dik yükselen 4 kısa genç palmiye yaprağı
        for ui in 0..4 {
            let ang = base_yaw + 0.42 + (ui as f32 / 4.0) * std::f32::consts::TAU
                + (rng_f32(&mut rng) - 0.5) * 0.25;
            let dir = Vec3::new(ang.cos(), 0.0, ang.sin());
            let ulen = 1.65 + rng_f32(&mut rng) * 0.45;
            let up_tilt = (Vec3::Y * 0.88 - dir * 0.47).normalize();
            push_shelf(
                trunk_tip + dir * (ulen * 0.42) + Vec3::Y * (0.72 + rng_f32(&mut rng) * 0.18),
                dir,
                up_tilt,
                ulen * 0.34,
                0.22,
                0.42,
                0.16,
            );
            push_shelf(
                trunk_tip + dir * (ulen * 0.84) + Vec3::Y * (0.82 + rng_f32(&mut rng) * 0.18),
                dir,
                (Vec3::Y + dir * 0.25).normalize(),
                ulen * 0.28,
                0.20,
                0.34,
                0.28,
            );
        }
    } else if kind == ProcTreeKind::Pine || kind == ProcTreeKind::Redwood {
        // Çam & Dev Sekoya: katmanlı konik iğne yapraklı taç
        let is_redwood = kind == ProcTreeKind::Redwood;
        let tiers = if is_redwood {
            9 + (rng_f32(&mut rng) * 2.0) as usize
        } else {
            7 + (rng_f32(&mut rng) * 2.0) as usize
        };
        let golden = 2.399_963_2f32;
        for ti in 0..tiers {
            let f = ti as f32 / tiers.max(1) as f32;
            let y = if is_redwood {
                height * (0.38 + f * 0.56)
            } else {
                height * (0.22 + f * 0.70)
            };
            let wiggle_x = (f * 3.7 + base_yaw).sin() * wiggle_amp * f;
            let wiggle_z = (f * 3.1 + base_yaw).cos() * wiggle_amp * f;
            let start = Vec3::new(eff_lean_x * y + wiggle_x, y, eff_lean_z * y + wiggle_z);
            let tier_reach = if is_redwood {
                (3.55 * (1.0 - f * 0.75) + (rng_f32(&mut rng) - 0.5) * 0.36).max(0.78)
            } else {
                (3.3 * (1.0 - f * 0.74) + (rng_f32(&mut rng) - 0.5) * 0.45).max(0.80)
            };
            let spokes = if is_redwood {
                if f < 0.60 { 5 } else { 4 }
            } else if f < 0.55 {
                4
            } else {
                3
            };

            for si in 0..spokes {
                let ang = base_yaw
                    + (ti as f32 * 1.18)
                    + si as f32 * golden
                    + (rng_f32(&mut rng) - 0.5) * 0.36;
                let dir = Vec3::new(ang.cos(), 0.0, ang.sin());
                let side = Vec3::new(-dir.z, 0.0, dir.x);
                let blen = tier_reach * (0.80 + rng_f32(&mut rng) * 0.34);

                // Seviye 1: Ana kol (dirsekli, hafif aşağı sarkan)
                let mid_dy = -0.15 - (1.0 - f) * 0.14;
                let mid = start + dir * (blen * 0.55) + Vec3::Y * mid_dy;
                let tip_dy = -0.44 - (1.0 - f) * 0.28 + rng_f32(&mut rng) * 0.20;
                let tip = start + dir * blen + Vec3::Y * tip_dy;
                let br_r = (r0 * if is_redwood { 0.24 } else { 0.36 }).max(min_twig_r);
                trunk_segs.push((start, mid, br_r, (br_r * 0.72).max(min_twig_r)));
                trunk_segs.push((mid, tip, (br_r * 0.72).max(min_twig_r), min_twig_r));

                let arm_len = (blen * if is_redwood { 0.44 } else { 0.40 }).clamp(0.46, 1.28);
                let arm_w = (arm_len * if is_redwood { 0.46 } else { 0.38 }).clamp(0.28, 0.62);
                let arm_h = if is_redwood {
                    0.32 + rng_f32(&mut rng) * 0.12
                } else {
                    0.28 + rng_f32(&mut rng) * 0.10
                };
                push_shelf(
                    start.lerp(tip, 0.64) + Vec3::Y * 0.14,
                    dir,
                    Vec3::Y,
                    arm_len,
                    arm_h,
                    arm_w,
                    0.22 + rng_f32(&mut rng) * 0.14,
                );
                push_shelf(
                    tip + dir * 0.16 + Vec3::Y * 0.08,
                    dir,
                    Vec3::Y,
                    arm_len * 0.85,
                    arm_h * 0.92,
                    arm_w * 0.88,
                    0.32 + rng_f32(&mut rng) * 0.16,
                );

                // Seviye 2: Ana koldan yanlara ayrılan 2 küçük iğne dalcığı
                if blen > 1.25 {
                    for &lat_sign in &[-1.0f32, 1.0f32] {
                        let lat_dir = (dir * 0.72 + side * (lat_sign * 0.68)).normalize();
                        let lat_start = start.lerp(tip, 0.52 + rng_f32(&mut rng) * 0.18);
                        let lat_len = blen * (0.34 + rng_f32(&mut rng) * 0.12);
                        let lat_tip = lat_start + lat_dir * lat_len + Vec3::Y * (-0.18);
                        trunk_segs.push((lat_start, lat_tip, min_twig_r, min_twig_r * 0.85));
                        push_shelf(
                            lat_tip + lat_dir * 0.08 + Vec3::Y * 0.10,
                            lat_dir,
                            Vec3::Y,
                            (lat_len * 0.62).clamp(0.34, 0.76),
                            if is_redwood { 0.26 } else { 0.22 },
                            0.32 + rng_f32(&mut rng) * 0.14,
                            0.26,
                        );
                    }
                }
            }
        }

        // Sivri ve kademeli konik tepe (boşluk bırakmadan gövde ucuna oturur)
        for sp in 0..4 {
            let sf = sp as f32;
            let s_ang = base_yaw + sf * 1.9;
            let dir = Vec3::new(s_ang.cos(), 0.0, s_ang.sin());
            let off = Vec3::new(dir.x * 0.16, 0.15 + sf * 0.36, dir.z * 0.16);
            let r_top = (if is_redwood { 0.96 } else { 0.86 } - sf * 0.14).max(0.28);
            push_shelf(
                trunk_tip + off,
                dir,
                Vec3::Y,
                r_top,
                if is_redwood { 0.32 } else { 0.28 },
                r_top * 0.65,
                0.18,
            );
        }
    } else {
        // Oak, AutumnOak, Birch, WeepingWillow, Jungle, Acacia, Cherry: 3 Seviyeli Budaklı Dal İskeleti
        let branch_cnt = match kind {
            ProcTreeKind::Jungle => 6 + (rng_f32(&mut rng) * 2.0) as usize,
            ProcTreeKind::Acacia => 4 + (rng_f32(&mut rng) * 2.0) as usize,
            _ => 5 + (rng_f32(&mut rng) * 2.0) as usize,
        };
        let golden = 2.399_963_2f32;

        for bi in 0..branch_cnt {
            let bf = bi as f32 / branch_cnt.max(1) as f32;
            let start_y = match kind {
                ProcTreeKind::Jungle => trunk_tip.y * (0.44 + bf * 0.46),
                ProcTreeKind::Acacia => trunk_tip.y * (0.56 + bf * 0.38),
                ProcTreeKind::Cherry => trunk_tip.y * (0.48 + bf * 0.48),
                _ => trunk_tip.y * (0.36 + bf * 0.50),
            };
            let f_t = (start_y / (height * trunk_top_frac)).clamp(0.0, 1.0);
            let start = Vec3::new(
                eff_lean_x * start_y + (f_t * 3.7 + base_yaw).sin() * wiggle_amp * f_t,
                start_y,
                eff_lean_z * start_y + (f_t * 3.1 + base_yaw).cos() * wiggle_amp * f_t,
            );
            let ang = base_yaw + bi as f32 * golden + (rng_f32(&mut rng) - 0.5) * 0.44;
            let b_dir = Vec3::new(ang.cos(), 0.0, ang.sin());
            let blen = match kind {
                ProcTreeKind::Birch => 1.35 + rng_f32(&mut rng) * 0.95,
                ProcTreeKind::WeepingWillow => 2.35 + rng_f32(&mut rng) * 1.25,
                ProcTreeKind::Jungle => 2.85 + rng_f32(&mut rng) * 1.55,
                ProcTreeKind::Acacia => 2.65 + rng_f32(&mut rng) * 1.35,
                ProcTreeKind::Cherry => 2.35 + rng_f32(&mut rng) * 1.25,
                _ => 2.25 + rng_f32(&mut rng) * 1.45,
            };
            let up_dy = match kind {
                ProcTreeKind::Birch => 1.35 + rng_f32(&mut rng) * 0.95,
                ProcTreeKind::WeepingWillow => 1.05 + rng_f32(&mut rng) * 0.85,
                ProcTreeKind::Jungle => 1.25 + rng_f32(&mut rng) * 1.15,
                ProcTreeKind::Acacia => 1.35 + rng_f32(&mut rng) * 0.70,
                ProcTreeKind::Cherry => 0.75 + rng_f32(&mut rng) * 0.75,
                _ => 0.85 + rng_f32(&mut rng) * 1.05,
            };

            // Seviye 1 (Ana Dal): dirsekli iki segment (start -> elbow -> bough_end)
            let elbow_ang = ang + (if bi % 2 == 0 { 0.18 } else { -0.18 });
            let elbow_dir = Vec3::new(elbow_ang.cos(), 0.0, elbow_ang.sin());
            let elbow = start + elbow_dir * (blen * 0.48) + Vec3::Y * (up_dy * 0.52);
            let bough_end_dy = if kind == ProcTreeKind::WeepingWillow {
                up_dy * 0.72
            } else {
                up_dy
            };
            let bough_end = start + b_dir * blen + Vec3::Y * bough_end_dy;

            let br_r = (r0 * 0.48).max(min_twig_r);
            let br_mid_r = (br_r * 0.74).max(min_twig_r);
            let br_end_r = (br_r * 0.56).max(min_twig_r);
            trunk_segs.push((start, elbow, br_r, br_mid_r));
            trunk_segs.push((elbow, bough_end, br_mid_r, br_end_r));

            // Seviye 2 (İkincil Dallar): dirsekten 1, ana dal ucundan 2 ikincil dal
            let sec_configs: [(Vec3, f32, f32); 3] = [
                (elbow, ang + (if bi % 2 == 0 { -0.68 } else { 0.68 }), 0.52),
                (bough_end, ang - 0.52 + (rng_f32(&mut rng) - 0.5) * 0.30, 0.56),
                (bough_end, ang + 0.52 + (rng_f32(&mut rng) - 0.5) * 0.30, 0.56),
            ];

            for &(sec_origin, sec_ang, sec_scale) in &sec_configs {
                let sec_dir = Vec3::new(sec_ang.cos(), 0.0, sec_ang.sin());
                let sec_len = blen * sec_scale * (0.82 + rng_f32(&mut rng) * 0.32);
                let sec_dy = match kind {
                    ProcTreeKind::Birch => 0.65 + rng_f32(&mut rng) * 0.65,
                    ProcTreeKind::WeepingWillow => 0.10 + rng_f32(&mut rng) * 0.35,
                    ProcTreeKind::Acacia => 0.12 + rng_f32(&mut rng) * 0.25,
                    ProcTreeKind::Cherry => 0.22 + rng_f32(&mut rng) * 0.45,
                    _ => 0.25 + rng_f32(&mut rng) * 0.60,
                };
                let sec_end = sec_origin + sec_dir * sec_len + Vec3::Y * sec_dy;
                let sec_r = (br_end_r * 0.76).max(min_twig_r);
                trunk_segs.push((sec_origin, sec_end, br_end_r, sec_r));

                // Seviye 3 (İnce Uç Dallar): her ikincil daldan 2 ince uç dal -> yaprak rafı taşır
                for tw_i in 0..2 {
                    let tw_sign = if tw_i == 0 { -1.0 } else { 1.0 };
                    let tw_ang = sec_ang + tw_sign * (0.42 + rng_f32(&mut rng) * 0.28);
                    let tw_dir = Vec3::new(tw_ang.cos(), 0.0, tw_ang.sin());
                    let tw_len = sec_len * (0.48 + rng_f32(&mut rng) * 0.24);
                    let tw_dy = match kind {
                        ProcTreeKind::Birch => 0.42 + rng_f32(&mut rng) * 0.45,
                        ProcTreeKind::WeepingWillow => -0.18 + rng_f32(&mut rng) * 0.28,
                        ProcTreeKind::Acacia => 0.04 + rng_f32(&mut rng) * 0.16,
                        ProcTreeKind::Cherry => 0.14 + rng_f32(&mut rng) * 0.30,
                        _ => 0.16 + rng_f32(&mut rng) * 0.38,
                    };
                    let tw_tip = sec_end + tw_dir * tw_len + Vec3::Y * tw_dy;
                    trunk_segs.push((sec_end, tw_tip, sec_r, min_twig_r));

                    match kind {
                        ProcTreeKind::Birch => {
                            // Huş: ince yükselen dallar boyunca dağınık, dikey-açılı havadar küçük yaprak öbekleri
                            let up_tilt = (Vec3::Y * 0.82 + tw_dir * 0.57).normalize();
                            let rx = 0.42 + rng_f32(&mut rng) * 0.22;
                            let ry = 0.46 + rng_f32(&mut rng) * 0.22;
                            let rz = 0.34 + rng_f32(&mut rng) * 0.18;
                            push_shelf(
                                tw_tip + tw_dir * 0.12 + Vec3::Y * 0.24,
                                tw_dir,
                                up_tilt,
                                rx,
                                ry,
                                rz,
                                0.05,
                            );
                            if rng_f32(&mut rng) > 0.42 {
                                push_shelf(
                                    sec_end.lerp(tw_tip, 0.45) + Vec3::Y * 0.28,
                                    tw_dir,
                                    up_tilt,
                                    rx * 0.78,
                                    ry * 0.80,
                                    rz * 0.78,
                                    0.04,
                                );
                            }
                        }
                        ProcTreeKind::WeepingWillow => {
                            // Salkım Söğüt: üstte düzensiz yayılan ince raflar + aşağı sarkan yaprak perdeleri
                            let rx = 0.76 + rng_f32(&mut rng) * 0.34;
                            let rz = 0.56 + rng_f32(&mut rng) * 0.28;
                            push_shelf(
                                tw_tip + tw_dir * 0.18 + Vec3::Y * 0.24,
                                tw_dir,
                                Vec3::Y,
                                rx,
                                0.30 + rng_f32(&mut rng) * 0.12,
                                rz,
                                0.28,
                            );
                            // Düzensiz sarkan perde tutamları
                            for st in 0..3 {
                                let t_st = 0.35 + st as f32 * 0.32;
                                let side_w = Vec3::new(-tw_dir.z, 0.0, tw_dir.x);
                                let anchor = sec_end.lerp(tw_tip, t_st)
                                    + side_w * ((rng_f32(&mut rng) - 0.5) * 0.75)
                                    + tw_dir * (rng_f32(&mut rng) * 0.25);
                                let drop_len = 1.8 + rng_f32(&mut rng) * 2.4;
                                let strand_seed = 700 + (bi as i32) * 31 + (tw_i as i32) * 11 + st * 19;
                                willow_strands.push((anchor, drop_len, strand_seed));
                            }
                        }
                        ProcTreeKind::Jungle => {
                            // Gür Kubbeli Orman Ağacı: dolgun, katmanlı, doğal hacimli yaprak kümeleri
                            let rx = 1.28 + rng_f32(&mut rng) * 0.52;
                            let rz = rx * (0.76 + rng_f32(&mut rng) * 0.22);
                            let ry = 0.78 + rng_f32(&mut rng) * 0.36;
                            push_shelf(
                                tw_tip + tw_dir * 0.20 + Vec3::Y * (0.34 + rng_f32(&mut rng) * 0.24),
                                tw_dir,
                                Vec3::Y,
                                rx,
                                ry,
                                rz,
                                0.14,
                            );
                            if rng_f32(&mut rng) > 0.62 {
                                let vine_seed = 900 + (bi as i32) * 29 + (tw_i as i32) * 17;
                                willow_strands.push((
                                    tw_tip + Vec3::Y * 0.1,
                                    1.8 + rng_f32(&mut rng) * 2.4,
                                    vine_seed,
                                ));
                            }
                        }
                        ProcTreeKind::Acacia => {
                            // Akasya: ince, yatay olarak genişleyen düz şemsiye yaprak tablaları
                            let rx = 1.15 + rng_f32(&mut rng) * 0.42;
                            let rz = rx * (0.72 + rng_f32(&mut rng) * 0.22);
                            let ry = 0.21 + rng_f32(&mut rng) * 0.08;
                            push_shelf(
                                tw_tip + tw_dir * 0.28 + Vec3::Y * 0.18,
                                tw_dir,
                                Vec3::Y,
                                rx,
                                ry,
                                rz,
                                0.03,
                            );
                        }
                        ProcTreeKind::Cherry => {
                            // Kiraz Ağacı: zarif yayılan dalların üstünde katmanlı pembe çiçek bulutları
                            let rx = 1.05 + rng_f32(&mut rng) * 0.42;
                            let rz = rx * (0.78 + rng_f32(&mut rng) * 0.20);
                            let ry = 0.48 + rng_f32(&mut rng) * 0.22;
                            push_shelf(
                                tw_tip + tw_dir * 0.22 + Vec3::Y * (0.28 + rng_f32(&mut rng) * 0.18),
                                tw_dir,
                                Vec3::Y,
                                rx,
                                ry,
                                rz,
                                0.14,
                            );
                            if rng_f32(&mut rng) > 0.25 {
                                let lat_dir = Vec3::new(-tw_dir.z, 0.0, tw_dir.x) * tw_sign;
                                let sub_c = tw_tip
                                    + lat_dir * (0.40 + rng_f32(&mut rng) * 0.32)
                                    + Vec3::Y * (0.56 + rng_f32(&mut rng) * 0.24);
                                push_shelf(
                                    sub_c,
                                    (tw_dir + lat_dir * 0.45).normalize(),
                                    Vec3::Y,
                                    rx * 0.76,
                                    ry * 0.85,
                                    rz * 0.80,
                                    0.10,
                                );
                            }
                        }
                        ProcTreeKind::Oak | ProcTreeKind::AutumnOak => {
                            // Meşe & Sonbahar Meşesi: dolgun kubbeli, birbirine yaslanan gür yaprak öbekleri
                            let rx = 1.12 + rng_f32(&mut rng) * 0.48;
                            let rz = rx * (0.76 + rng_f32(&mut rng) * 0.22);
                            let ry = 0.72 + rng_f32(&mut rng) * 0.34;
                            push_shelf(
                                tw_tip + tw_dir * 0.20 + Vec3::Y * (0.34 + rng_f32(&mut rng) * 0.20),
                                tw_dir,
                                Vec3::Y,
                                rx,
                                ry,
                                rz,
                                0.12,
                            );
                            // Hacimli üst/yan kubbe alt-öbeği
                            if rng_f32(&mut rng) > 0.22 {
                                let lat_dir = Vec3::new(-tw_dir.z, 0.0, tw_dir.x) * tw_sign;
                                let sub_c = tw_tip
                                    + lat_dir * (0.44 + rng_f32(&mut rng) * 0.34)
                                    + Vec3::Y * (0.58 + rng_f32(&mut rng) * 0.28);
                                push_shelf(
                                    sub_c,
                                    (tw_dir + lat_dir * 0.5).normalize(),
                                    Vec3::Y,
                                    rx * 0.78,
                                    ry * 0.88,
                                    rz * 0.80,
                                    0.10,
                                );
                            }
                        }
                        ProcTreeKind::Pine | ProcTreeKind::Palm | ProcTreeKind::Redwood => {}
                    }
                }
            }
        }

        // Tepe tacı: dikey uzantı + asimetrik, basamaklı küçük raflar
        let top_dir_cnt = if kind == ProcTreeKind::Birch { 3 } else { 4 };
        for ti in 0..top_dir_cnt {
            let t_ang = base_yaw + ti as f32 * 1.65 + (rng_f32(&mut rng) - 0.5) * 0.50;
            let t_dir = Vec3::new(t_ang.cos(), 0.0, t_ang.sin());
            let rad = if ti == top_dir_cnt - 1 {
                0.20
            } else {
                0.75 + rng_f32(&mut rng) * 0.55
            };
            let top_tip = trunk_tip + t_dir * rad + Vec3::Y * (0.75 + ti as f32 * 0.35);
            trunk_segs.push((trunk_tip, top_tip, (r0 * 0.38).max(min_twig_r), min_twig_r));

            let (rx, ry, rz) = match kind {
                ProcTreeKind::Birch => (0.48, 0.45, 0.36),
                ProcTreeKind::WeepingWillow => (0.85, 0.32, 0.62),
                ProcTreeKind::Acacia => (1.18, 0.22, 0.88),
                ProcTreeKind::Jungle => (1.22, 0.36, 0.92),
                ProcTreeKind::Cherry => (1.02 + rng_f32(&mut rng) * 0.25, 0.38, 0.82 + rng_f32(&mut rng) * 0.20),
                _ => (0.95 + rng_f32(&mut rng) * 0.25, 0.32, 0.68 + rng_f32(&mut rng) * 0.20),
            };
            push_shelf(
                top_tip + t_dir * 0.15 + Vec3::Y * 0.22,
                t_dir,
                Vec3::Y,
                rx,
                ry,
                rz,
                0.08,
            );
        }
    }

    for &(anchor, _, _) in &willow_strands {
        max_r = max_r.max(anchor.xz().length() + 0.5);
    }

    let rad_cap = if kind == ProcTreeKind::Jungle {
        11.5
    } else {
        9.2
    };
    TreeSkeleton {
        kind,
        trunk_mat,
        leaf_mat,
        trunk_segs,
        leaf_shelves,
        willow_strands,
        max_radius: max_r.min(rad_cap),
        total_height: (max_y + 0.5).max(height + 1.5),
    }
}

#[inline]
#[allow(clippy::too_many_arguments)]
pub(crate) fn sample_tree_voxel(
    skel: &TreeSkeleton,
    p: Vec3,
    ix: i32,
    iy: i32,
    iz: i32,
    voxel_m: f32,
    strand_r2: f32,
    seed_hash: i32,
    snow_dusted: bool,
) -> u8 {
    if p.y < -0.35 || p.y > skel.total_height {
        return material::AIR;
    }

    for &(a, b, ra, rb) in &skel.trunk_segs {
        let (d2, t) = dist_sq_point_segment(p, a, b);
        let r = ra + (rb - ra) * t;
        if d2 <= r * r {
            return skel.trunk_mat;
        }
    }

    let mut min_d = 9.0f32;
    let mut best_upper = false;
    let mut canopy_noise_cached: Option<(f32, f32)> = None;

    for shelf in &skel.leaf_shelves {
        let rel = p - shelf.center;
        if rel.x.abs() > shelf.aabb_half.x
            || rel.y.abs() > shelf.aabb_half.y
            || rel.z.abs() > shelf.aabb_half.z
        {
            continue;
        }

        let (n_coarse, n_fine) = *canopy_noise_cached.get_or_insert_with(|| {
            let nc = value_noise_3d(p * 1.18, seed_hash);
            let nf = value_noise_3d(p * 2.55, seed_hash.wrapping_add(73));
            (nc, nf)
        });

        let u = rel.dot(shelf.forward);
        let w = rel.dot(shelf.right);
        let v = rel.dot(shelf.up);

        let nu = u.abs() / shelf.half_extents.x;
        let nw = w.abs() / shelf.half_extents.z;
        let r_uw = (nu * nu + nw * nw).sqrt().min(1.6);

        let v_eff = v + shelf.droop * r_uw * r_uw;
        let nv = v_eff / shelf.half_extents.y;

        let h_angular = nu.max(nw) * 0.72 + (nu + nw) * 0.22;
        let step_q = (p.y / (voxel_m * 2.0)).floor() + (shelf.seed_offset & 7) as f32;
        let terrace_shift = (step_q * 1.618).sin() * 0.16;

        let v_dist = if nv < 0.0 {
            let tooth = if n_fine < -0.26 { -0.22 } else { 0.0 };
            (-nv) * 1.55 + tooth
        } else {
            nv * 1.05
        };

        let base_d = (h_angular + terrace_shift).max(v_dist) * 0.78 + (h_angular + v_dist) * 0.18;
        let d = base_d + n_coarse * 0.42 + n_fine * 0.24;

        if d < min_d {
            min_d = d;
            best_upper = nv > 0.22;
        }
    }

    let mut willow_hang = false;
    if (skel.kind == ProcTreeKind::WeepingWillow || skel.kind == ProcTreeKind::Jungle)
        && min_d > 1.0
        && p.y > 1.1
    {
        for &(anchor, drop_len, s_off) in &skel.willow_strands {
            if p.y <= anchor.y + 0.15 && p.y >= (anchor.y - drop_len).max(1.1) {
                let drop_t = (anchor.y - p.y).max(0.0);
                let sway_x = (drop_t * 1.7 + s_off as f32).sin() * voxel_m * 0.55;
                let sway_z = (drop_t * 1.4 - s_off as f32).cos() * voxel_m * 0.55;
                let ddx = p.x - (anchor.x + sway_x);
                let ddz = p.z - (anchor.z + sway_z);
                if ddx * ddx + ddz * ddz <= strand_r2 {
                    let gap = hash3_f32(ix + s_off, iy, iz - s_off);
                    if gap > 0.18 {
                        willow_hang = true;
                        break;
                    }
                }
            }
        }
    }

    if min_d <= 1.0 || willow_hang {
        let (n_coarse, n_fine) = *canopy_noise_cached.get_or_insert_with(|| {
            let nc = value_noise_3d(p * 1.18, seed_hash);
            let nf = value_noise_3d(p * 2.55, seed_hash.wrapping_add(73));
            (nc, nf)
        });
        let sky_pocket = !willow_hang && n_coarse > 0.34 && n_fine > 0.08;
        if !sky_pocket {
            let edge_rnd = hash3_f32(ix + seed_hash, iy, iz - seed_hash);
            if willow_hang || min_d < 0.72 || edge_rnd > 0.24 {
                return if snow_dusted && best_upper && !willow_hang && min_d > 0.52 {
                    material::SNOW
                } else {
                    skel.leaf_mat
                };
            }
        }
    }

    material::AIR
}

/// 10 ağaç türünün tamamını 3 atomik voksel LOD kademesinde (`0.125 m`, `0.35 m`, `0.85 m`) paralel pişirir.
/// Her türün 3 LOD'u aynı iskeletten üretildiği için geçişlerde şekil bozulmaz ve ağaçlar chunk sınırında bölünmez.
pub fn bake_procedural_tree_lod_meshes() -> BakedTreeAtlas {
    const FACE_DIRS: [([i32; 3], [f32; 3], [[f32; 3]; 4], u32); 6] = [
        ([1, 0, 0], [1.0, 0.0, 0.0], [[1.0, 0.0, 0.0], [1.0, 1.0, 0.0], [1.0, 1.0, 1.0], [1.0, 0.0, 1.0]], 0),
        ([-1, 0, 0], [-1.0, 0.0, 0.0], [[0.0, 0.0, 1.0], [0.0, 1.0, 1.0], [0.0, 1.0, 0.0], [0.0, 0.0, 0.0]], 1),
        ([0, 1, 0], [0.0, 1.0, 0.0], [[0.0, 1.0, 0.0], [0.0, 1.0, 1.0], [1.0, 1.0, 1.0], [1.0, 1.0, 0.0]], 2),
        ([0, -1, 0], [0.0, -1.0, 0.0], [[0.0, 0.0, 1.0], [0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 0.0, 1.0]], 3),
        ([0, 0, 1], [0.0, 0.0, 1.0], [[1.0, 0.0, 1.0], [1.0, 1.0, 1.0], [0.0, 1.0, 1.0], [0.0, 0.0, 1.0]], 4),
        ([0, 0, -1], [0.0, 0.0, -1.0], [[0.0, 0.0, 0.0], [0.0, 1.0, 0.0], [1.0, 1.0, 0.0], [1.0, 0.0, 0.0]], 5),
    ];

    // 10 ağaç türünü ayrı iş parçacıklarında paralel pişir (12.5 cm LOD 0 açılışını hızlandırır)
    let per_kind: Vec<(Vec<BakedTreeVertex>, Vec<u32>, [BakedTreeRange; TREE_LOD_COUNT])> =
        std::thread::scope(|scope| {
            let handles: Vec<_> = ALL_TREE_KINDS
                .iter()
                .enumerate()
                .map(|(ki, &kind)| {
                    scope.spawn(move || {
                        let mut vertices = Vec::with_capacity(48_000);
                        let mut indices = Vec::with_capacity(72_000);
                        let mut kind_ranges = [BakedTreeRange::default(); TREE_LOD_COUNT];
                        let canonical_seed = 0x5452_4545_0000_0001u64
                            .wrapping_add((ki as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15));
                        let seed_hash = (ki as i32 + 1).wrapping_mul(73);
                        for (li, &vox_m) in TREE_LOD_VOXEL_M.iter().enumerate() {
                            let skel = build_tree_skeleton(kind, canonical_seed, vox_m);
            let r_cells = (skel.max_radius / vox_m).ceil() as i32 + 1;
            let y_min_c = (-0.5 / vox_m).floor() as i32;
            let y_max_c = (skel.total_height / vox_m).ceil() as i32 + 1;
            let nx = (r_cells * 2 + 1) as usize;
            let ny = (y_max_c - y_min_c + 1) as usize;
            let nz = nx;
            let mut grid = vec![material::AIR; nx * ny * nz];
            let mut solid_lod0 = if li == 0 {
                Vec::with_capacity(6144)
            } else {
                Vec::new()
            };
            let strand_r = (vox_m * 0.78).max(0.14);
            let strand_r2 = strand_r * strand_r;

            for iz in 0..nz {
                let gz = iz as i32 - r_cells;
                let pz = (gz as f32 + 0.5) * vox_m;
                for iy in 0..ny {
                    let gy = iy as i32 + y_min_c;
                    let py = (gy as f32 + 0.5) * vox_m;
                    for ix in 0..nx {
                        let gx = ix as i32 - r_cells;
                        let px = (gx as f32 + 0.5) * vox_m;
                        let mat = sample_tree_voxel(
                            &skel,
                            Vec3::new(px, py, pz),
                            gx,
                            gy,
                            gz,
                            vox_m,
                            strand_r2,
                            seed_hash,
                            false,
                        );
                        if mat != material::AIR {
                            grid[ix + (iy * nz + iz) * nx] = mat;
                            if li == 0 {
                                solid_lod0.push((gx as i16, gy as i16, gz as i16, mat));
                            }
                        }
                    }
                }
            }
            if li == 0 {
                let _ = CANONICAL_TREE_CACHE[ki].set(CanonicalTreeVoxels {
                    r_cells,
                    y_min_c,
                    nx,
                    ny,
                    nz,
                    grid: grid.clone(),
                    solid: solid_lod0,
                });
            }

            let base_v = vertices.len() as u32;
            let base_i = indices.len() as u32;
            let inv_h = 1.0 / skel.total_height.max(1.0);

            // 6 yön için 2B Greedy Meshing: aynı malzemeli komşu eş-düzlemli yüzleri tek dörtgende birleştirir (~4x daha az üçgen!)
            let mut emit_quad = |face_id: u32,
                                 mat: u8,
                                 axis: usize,
                                 d_idx: usize,
                                 u0: usize,
                                 v0: usize,
                                 w: usize,
                                 h: usize| {
                let is_wood = mat == skel.trunk_mat;
                let tint_mask = if is_wood { 0.0 } else { 1.0 };
                let rgba = crate::greedy_mesher::material_color_rgba(mat, 80.0, face_id);
                let col = [
                    rgba[0] as f32 / 255.0,
                    rgba[1] as f32 / 255.0,
                    rgba[2] as f32 / 255.0,
                ];
                let norm = FACE_DIRS[face_id as usize].1;
                let dir_ao = match face_id {
                    2 => 1.0,
                    3 => 0.62,
                    _ => 0.82,
                };
                // Dört köşeyi dünya yerel koordinatına (metre) çevir
                let (c0, c1, c2, c3, y_mid) = match face_id {
                    0 => {
                        // +X: d=x+1, u=y, v=z
                        let x = ((d_idx as i32 - r_cells) + 1) as f32 * vox_m;
                        let y0 = (u0 as i32 + y_min_c) as f32 * vox_m;
                        let y1 = ((u0 + w) as i32 + y_min_c) as f32 * vox_m;
                        let z0 = (v0 as i32 - r_cells) as f32 * vox_m;
                        let z1 = ((v0 + h) as i32 - r_cells) as f32 * vox_m;
                        ([x, y0, z0], [x, y1, z0], [x, y1, z1], [x, y0, z1], (y0 + y1) * 0.5)
                    }
                    1 => {
                        // -X: d=x, u=y, v=z
                        let x = (d_idx as i32 - r_cells) as f32 * vox_m;
                        let y0 = (u0 as i32 + y_min_c) as f32 * vox_m;
                        let y1 = ((u0 + w) as i32 + y_min_c) as f32 * vox_m;
                        let z0 = (v0 as i32 - r_cells) as f32 * vox_m;
                        let z1 = ((v0 + h) as i32 - r_cells) as f32 * vox_m;
                        ([x, y0, z1], [x, y1, z1], [x, y1, z0], [x, y0, z0], (y0 + y1) * 0.5)
                    }
                    2 => {
                        // +Y: d=y+1, u=x, v=z
                        let y = ((d_idx as i32 + y_min_c) + 1) as f32 * vox_m;
                        let x0 = (u0 as i32 - r_cells) as f32 * vox_m;
                        let x1 = ((u0 + w) as i32 - r_cells) as f32 * vox_m;
                        let z0 = (v0 as i32 - r_cells) as f32 * vox_m;
                        let z1 = ((v0 + h) as i32 - r_cells) as f32 * vox_m;
                        ([x0, y, z0], [x0, y, z1], [x1, y, z1], [x1, y, z0], y)
                    }
                    3 => {
                        // -Y: d=y, u=x, v=z
                        let y = (d_idx as i32 + y_min_c) as f32 * vox_m;
                        let x0 = (u0 as i32 - r_cells) as f32 * vox_m;
                        let x1 = ((u0 + w) as i32 - r_cells) as f32 * vox_m;
                        let z0 = (v0 as i32 - r_cells) as f32 * vox_m;
                        let z1 = ((v0 + h) as i32 - r_cells) as f32 * vox_m;
                        ([x0, y, z1], [x0, y, z0], [x1, y, z0], [x1, y, z1], y)
                    }
                    4 => {
                        // +Z: d=z+1, u=x, v=y
                        let z = ((d_idx as i32 - r_cells) + 1) as f32 * vox_m;
                        let x0 = (u0 as i32 - r_cells) as f32 * vox_m;
                        let x1 = ((u0 + w) as i32 - r_cells) as f32 * vox_m;
                        let y0 = (v0 as i32 + y_min_c) as f32 * vox_m;
                        let y1 = ((v0 + h) as i32 + y_min_c) as f32 * vox_m;
                        ([x1, y0, z], [x1, y1, z], [x0, y1, z], [x0, y0, z], (y0 + y1) * 0.5)
                    }
                    _ => {
                        // -Z: d=z, u=x, v=y
                        let z = (d_idx as i32 - r_cells) as f32 * vox_m;
                        let x0 = (u0 as i32 - r_cells) as f32 * vox_m;
                        let x1 = ((u0 + w) as i32 - r_cells) as f32 * vox_m;
                        let y0 = (v0 as i32 + y_min_c) as f32 * vox_m;
                        let y1 = ((v0 + h) as i32 + y_min_c) as f32 * vox_m;
                        ([x0, y0, z], [x0, y1, z], [x1, y1, z], [x1, y0, z], (y0 + y1) * 0.5)
                    }
                };
                let _ = axis;
                let h_frac = (y_mid * inv_h).clamp(0.0, 1.0);
                // Güneşli taç tepesi sıcak sarı-zeytin (kiraz çiçeklerinde pembe ton korunur), alt gölge yapraklar derin serin ton
                let final_col = if !is_wood {
                    let crown_sun = (h_frac * 0.85 + if face_id == 2 { 0.35 } else if face_id == 3 { -0.25 } else { 0.0 }).clamp(0.0, 1.0);
                    if mat == material::CHERRY_LEAVES {
                        [
                            (col[0] * (0.82 + 0.22 * crown_sun)).clamp(0.0, 1.0),
                            (col[1] * (0.78 + 0.26 * crown_sun)).clamp(0.0, 1.0),
                            (col[2] * (0.84 + 0.22 * crown_sun)).clamp(0.0, 1.0),
                        ]
                    } else {
                        [
                            (col[0] * (0.78 + 0.42 * crown_sun)).clamp(0.0, 1.0),
                            (col[1] * (0.80 + 0.30 * crown_sun)).clamp(0.0, 1.0),
                            (col[2] * (0.86 + 0.06 * crown_sun)).clamp(0.0, 1.0),
                        ]
                    }
                } else {
                    col
                };
                let ao = (dir_ao * (0.70 + 0.30 * h_frac)).clamp(0.46, 1.0);
                let v_base = (vertices.len() as u32) - base_v;
                for c in [c0, c1, c2, c3] {
                    vertices.push(BakedTreeVertex {
                        pos_wind: [c[0], c[1], c[2], 0.0],
                        norm_ao: [norm[0], norm[1], norm[2], ao],
                        color_tint: [final_col[0], final_col[1], final_col[2], tint_mask],
                    });
                }
                indices.extend_from_slice(&[v_base, v_base + 1, v_base + 2, v_base, v_base + 2, v_base + 3]);
            };

            let get_mat = |ix: i32, iy: i32, iz: i32| -> u8 {
                if ix < 0 || ix as usize >= nx || iy < 0 || iy as usize >= ny || iz < 0 || iz as usize >= nz {
                    material::AIR
                } else {
                    grid[ix as usize + (iy as usize * nz + iz as usize) * nx]
                }
            };

            for face_id in 0..6u32 {
                let d_vec = FACE_DIRS[face_id as usize].0;
                let (d_len, u_len, v_len) = match face_id {
                    0 | 1 => (nx, ny, nz),
                    2 | 3 => (ny, nx, nz),
                    _ => (nz, nx, ny),
                };
                let mut mask = vec![material::AIR; u_len * v_len];
                for d_idx in 0..d_len {
                    mask.fill(material::AIR);
                    for v in 0..v_len {
                        for u in 0..u_len {
                            let (ix, iy, iz) = match face_id {
                                0 | 1 => (d_idx as i32, u as i32, v as i32),
                                2 | 3 => (u as i32, d_idx as i32, v as i32),
                                _ => (u as i32, v as i32, d_idx as i32),
                            };
                            let m = get_mat(ix, iy, iz);
                            if m != material::AIR && get_mat(ix + d_vec[0], iy + d_vec[1], iz + d_vec[2]) == material::AIR {
                                mask[u + v * u_len] = m;
                            }
                        }
                    }
                    // 2B Greedy dörtgen birleştirme
                    for v in 0..v_len {
                        let mut u = 0usize;
                        while u < u_len {
                            let m = mask[u + v * u_len];
                            if m == material::AIR {
                                u += 1;
                                continue;
                            }
                            let mut w = 1usize;
                            while u + w < u_len && mask[(u + w) + v * u_len] == m {
                                w += 1;
                            }
                            let mut h = 1usize;
                            'grow_h: while v + h < v_len {
                                for du in 0..w {
                                    if mask[(u + du) + (v + h) * u_len] != m {
                                        break 'grow_h;
                                    }
                                }
                                h += 1;
                            }
                            emit_quad(face_id, m, (face_id / 2) as usize, d_idx, u, v, w, h);
                            for dv in 0..h {
                                for du in 0..w {
                                    mask[(u + du) + (v + dv) * u_len] = material::AIR;
                                }
                            }
                            u += w;
                        }
                    }
                }
            }

            kind_ranges[li] = BakedTreeRange {
                index_offset: base_i,
                index_count: (indices.len() as u32) - base_i,
                vertex_offset: base_v as i32,
            };
                        }
                        (vertices, indices, kind_ranges)
                    })
                })
                .collect();
            handles.into_iter().map(|h| h.join().unwrap()).collect()
        });

    let total_v: usize = per_kind.iter().map(|(v, _, _)| v.len()).sum();
    let total_i: usize = per_kind.iter().map(|(_, i, _)| i.len()).sum();
    let mut vertices = Vec::with_capacity(total_v);
    let mut indices = Vec::with_capacity(total_i);
    let mut ranges = [BakedTreeRange::default(); TREE_ATLAS_SLOTS];
    for (ki, (kv, ki_idx, kr)) in per_kind.into_iter().enumerate() {
        let v_off = vertices.len() as i32;
        let i_off = indices.len() as u32;
        vertices.extend(kv);
        indices.extend(ki_idx);
        for li in 0..TREE_LOD_COUNT {
            ranges[ki * TREE_LOD_COUNT + li] = BakedTreeRange {
                index_offset: kr[li].index_offset + i_off,
                index_count: kr[li].index_count,
                vertex_offset: kr[li].vertex_offset + v_off,
            };
        }
    }

    BakedTreeAtlas {
        vertices,
        indices,
        ranges,
    }
}

/// Hazırlanan prosedürel ağaç iskeletini verilen chunk penceresine damgalar.
#[allow(clippy::too_many_arguments)]
pub fn stamp_procedural_tree(
    chunk: &mut PaddedChunk,
    skel: &TreeSkeleton,
    tx: f32,
    ty: f32,
    tz: f32,
    base_x: f32,
    base_y: f32,
    base_z: f32,
    voxel_m: f32,
    seed_hash: i32,
    snow_dusted: bool,
) {
    let lx0 = (((tx - skel.max_radius - base_x) / voxel_m).floor() as i32 + 1)
        .clamp(0, PADDED_SIZE as i32 - 1) as usize;
    let lx1 = (((tx + skel.max_radius - base_x) / voxel_m).ceil() as i32 + 1)
        .clamp(0, PADDED_SIZE as i32 - 1) as usize;
    let lz0 = (((tz - skel.max_radius - base_z) / voxel_m).floor() as i32 + 1)
        .clamp(0, PADDED_SIZE as i32 - 1) as usize;
    let lz1 = (((tz + skel.max_radius - base_z) / voxel_m).ceil() as i32 + 1)
        .clamp(0, PADDED_SIZE as i32 - 1) as usize;
    let ly0 = (((ty - 0.30 - base_y) / voxel_m).floor() as i32 + 1)
        .clamp(0, PADDED_SIZE as i32 - 1) as usize;
    let ly1 = (((ty + skel.total_height - base_y) / voxel_m).ceil() as i32 + 1)
        .clamp(0, PADDED_SIZE as i32 - 1) as usize;

    let strand_r = (voxel_m * 0.78).max(0.14);
    let strand_r2 = strand_r * strand_r;

    for lz in lz0..=lz1 {
        let wz = base_z + (lz as f32 - 0.5) * voxel_m;
        let dz = wz - tz;
        for lx in lx0..=lx1 {
            let wx = base_x + (lx as f32 - 0.5) * voxel_m;
            let dx = wx - tx;
            for ly in ly0..=ly1 {
                let wy = base_y + (ly as f32 - 0.5) * voxel_m;
                let dy = wy - ty;
                if dy < -0.30 || dy > skel.total_height {
                    continue;
                }
                let p = Vec3::new(dx, dy, dz);

                // 1. 3-Seviyeli Gövde / Ana Dal / İkincil Dal / İnce Dal / Kök kontrolü
                let mut is_wood = false;
                for &(a, b, ra, rb) in &skel.trunk_segs {
                    let (d2, t) = dist_sq_point_segment(p, a, b);
                    let r = ra + (rb - ra) * t;
                    if d2 <= r * r {
                        is_wood = true;
                        break;
                    }
                }
                if is_wood {
                    chunk.set(lx, ly, lz, skel.trunk_mat);
                    continue;
                }

                // 2. Anizotropik, köşeli/basamaklı yaprak rafları + doğal gökyüzü boşlukları
                if chunk.get(lx, ly, lz) != material::AIR {
                    continue;
                }

                let mut min_d = 9.0f32;
                let mut best_upper = false;
                let mut canopy_noise_cached: Option<(f32, f32)> = None;

                for shelf in &skel.leaf_shelves {
                    let rel = p - shelf.center;
                    if rel.x.abs() > shelf.aabb_half.x
                        || rel.y.abs() > shelf.aabb_half.y
                        || rel.z.abs() > shelf.aabb_half.z
                    {
                        continue;
                    }

                    let (n_coarse, n_fine) = *canopy_noise_cached.get_or_insert_with(|| {
                        let nc = value_noise_3d(p * 1.18, seed_hash);
                        let nf = value_noise_3d(p * 2.55, seed_hash.wrapping_add(73));
                        (nc, nf)
                    });

                    // Dal yönüne hizalı lokal koordinatlar
                    let u = rel.dot(shelf.forward);
                    let w = rel.dot(shelf.right);
                    let v = rel.dot(shelf.up);

                    let nu = u.abs() / shelf.half_extents.x;
                    let nw = w.abs() / shelf.half_extents.z;
                    let r_uw = (nu * nu + nw * nw).sqrt().min(1.6);

                    let v_eff = v + shelf.droop * r_uw * r_uw;
                    let nv = v_eff / shelf.half_extents.y;

                    // Köşeli / basamaklı yatay profil (elipsoid değil!)
                    let h_angular = nu.max(nw) * 0.72 + (nu + nw) * 0.22;

                    // 2 voksellik yatay raf basamakları (terrace ledges)
                    let step_q =
                        (p.y / (voxel_m * 2.0)).floor() + (shelf.seed_offset & 7) as f32;
                    let terrace_shift = (step_q * 1.618).sin() * 0.16;

                    // Alt yüzey düz/keskin kesilir -> dallar açıkta kalır
                    let v_dist = if nv < 0.0 {
                        let tooth = if n_fine < -0.26 { -0.22 } else { 0.0 };
                        (-nv) * 1.55 + tooth
                    } else {
                        nv * 1.05
                    };

                    let base_d = (h_angular + terrace_shift).max(v_dist) * 0.78
                        + (h_angular + v_dist) * 0.18;
                    let d = base_d + n_coarse * 0.42 + n_fine * 0.24;

                    if d < min_d {
                        min_d = d;
                        best_upper = nv > 0.22;
                    }
                }

                // Salkım Söğüt & Yağmur Ormanı: dallardan sarkan düzensiz yaprak perdeleri / sarmaşıklar
                let mut willow_hang = false;
                if (skel.kind == ProcTreeKind::WeepingWillow
                    || skel.kind == ProcTreeKind::Jungle)
                    && min_d > 1.0
                    && p.y > 1.1
                {
                    for &(anchor, drop_len, s_off) in &skel.willow_strands {
                        if p.y <= anchor.y + 0.15 && p.y >= (anchor.y - drop_len).max(1.1) {
                            let drop_t = (anchor.y - p.y).max(0.0);
                            let sway_x = (drop_t * 1.7 + s_off as f32).sin() * voxel_m * 0.55;
                            let sway_z = (drop_t * 1.4 - s_off as f32).cos() * voxel_m * 0.55;
                            let ddx = p.x - (anchor.x + sway_x);
                            let ddz = p.z - (anchor.z + sway_z);
                            if ddx * ddx + ddz * ddz <= strand_r2 {
                                // Perde içinde doğal kopukluklar
                                let gap = hash3_f32(
                                    lx as i32 + s_off,
                                    ly as i32,
                                    lz as i32 - s_off,
                                );
                                if gap > 0.18 {
                                    willow_hang = true;
                                    break;
                                }
                            }
                        }
                    }
                }

                if min_d <= 1.0 || willow_hang {
                    let (n_coarse, n_fine) = *canopy_noise_cached.get_or_insert_with(|| {
                        let nc = value_noise_3d(p * 1.18, seed_hash);
                        let nf = value_noise_3d(p * 2.55, seed_hash.wrapping_add(73));
                        (nc, nf)
                    });
                    // Rafların içinde gökyüzü ve dalları gösteren doğal hava boşlukları
                    let sky_pocket = !willow_hang && n_coarse > 0.34 && n_fine > 0.08;
                    if !sky_pocket {
                        let edge_rnd =
                            hash3_f32(lx as i32 + seed_hash, ly as i32, lz as i32 - seed_hash);
                        if willow_hang || min_d < 0.72 || edge_rnd > 0.24 {
                            let mat = if snow_dusted && best_upper && !willow_hang && min_d > 0.52 {
                                material::SNOW
                            } else {
                                skel.leaf_mat
                            };
                            chunk.set(lx, ly, lz, mat);
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_tree_kind_constants_and_indices() {
        assert_eq!(TREE_KIND_COUNT, 10);
        assert_eq!(TREE_LOD_COUNT, 3);
        assert_eq!(TREE_ATLAS_SLOTS, 30);

        let expected = [
            (ProcTreeKind::Oak, 0),
            (ProcTreeKind::Birch, 1),
            (ProcTreeKind::AutumnOak, 2),
            (ProcTreeKind::WeepingWillow, 3),
            (ProcTreeKind::Pine, 4),
            (ProcTreeKind::Jungle, 5),
            (ProcTreeKind::Acacia, 6),
            (ProcTreeKind::Palm, 7),
            (ProcTreeKind::Cherry, 8),
            (ProcTreeKind::Redwood, 9),
        ];
        for &(kind, idx) in &expected {
            assert_eq!(ALL_TREE_KINDS[idx], kind);
            assert_eq!(tree_kind_index(kind), idx);
        }
    }

    #[test]
    fn test_all_ten_tree_species_skeletons_and_canonical_voxels() {
        for (ki, &kind) in ALL_TREE_KINDS.iter().enumerate() {
            let skel = build_tree_skeleton(kind, 987_654 + ki as u64, TREE_LOD_VOXEL_M[0]);
            assert!(!skel.trunk_segs.is_empty(), "{kind:?} trunk_segs empty");
            assert!(!skel.leaf_shelves.is_empty(), "{kind:?} leaf_shelves empty");
            assert!(skel.max_radius > 1.0, "{kind:?} max_radius too small");
            assert!(skel.total_height > 5.0, "{kind:?} total_height too small");

            let vox = get_canonical_tree_voxels(ki);
            assert!(!vox.solid.is_empty(), "{kind:?} canonical solid empty");
            let has_trunk = vox.solid.iter().any(|&(_, _, _, m)| m == skel.trunk_mat);
            let has_leaves = vox.solid.iter().any(|&(_, _, _, m)| m == skel.leaf_mat);
            assert!(has_trunk, "{kind:?} missing trunk_mat {}", skel.trunk_mat);
            assert!(has_leaves, "{kind:?} missing leaf_mat {}", skel.leaf_mat);
        }

        let palm = build_tree_skeleton(ProcTreeKind::Palm, 111, TREE_LOD_VOXEL_M[0]);
        assert_eq!(palm.trunk_mat, material::WOOD);
        assert_eq!(palm.leaf_mat, material::LEAVES);
        assert!(palm.total_height >= 8.5);

        let cherry = build_tree_skeleton(ProcTreeKind::Cherry, 222, TREE_LOD_VOXEL_M[0]);
        assert_eq!(cherry.trunk_mat, material::WOOD);
        assert_eq!(cherry.leaf_mat, material::CHERRY_LEAVES);
        assert!(cherry.total_height >= 6.5);

        let redwood = build_tree_skeleton(ProcTreeKind::Redwood, 333, TREE_LOD_VOXEL_M[0]);
        assert_eq!(redwood.trunk_mat, material::WOOD);
        assert_eq!(redwood.leaf_mat, material::LEAVES);
        assert!(redwood.total_height >= 14.0);
        let oak = build_tree_skeleton(ProcTreeKind::Oak, 333, TREE_LOD_VOXEL_M[0]);
        assert!(redwood.total_height > oak.total_height);
    }

    #[test]
    fn test_bake_procedural_tree_lod_meshes_all_30_slots() {
        let atlas = bake_procedural_tree_lod_meshes();
        assert!(!atlas.vertices.is_empty());
        assert!(!atlas.indices.is_empty());

        for slot in 0..TREE_ATLAS_SLOTS {
            let r = atlas.ranges[slot];
            assert!(r.index_count > 0, "atlas slot {slot} has 0 indices");
            assert!(
                (r.index_offset as usize) + (r.index_count as usize) <= atlas.indices.len(),
                "atlas slot {slot} index range out of bounds"
            );
            assert!(
                r.vertex_offset >= 0 && (r.vertex_offset as usize) < atlas.vertices.len(),
                "atlas slot {slot} vertex_offset out of bounds"
            );
        }

        // Cherry blossom vertices should remain clearly pink (R > G + 0.15)
        let cherry_slot = tree_kind_index(ProcTreeKind::Cherry) * TREE_LOD_COUNT;
        let cr = atlas.ranges[cherry_slot];
        let next_v_end = atlas.ranges[cherry_slot + 1].vertex_offset as usize;
        let cherry_verts = &atlas.vertices[(cr.vertex_offset as usize)..next_v_end];
        let has_pink_blossom = cherry_verts
            .iter()
            .any(|v| v.color_tint[3] > 0.5 && v.color_tint[0] > v.color_tint[1] + 0.15);
        assert!(has_pink_blossom, "Cherry tree atlas lacks pink blossom vertices");
    }

    #[test]
    fn test_stamp_procedural_tree_new_species() {
        let vox_m = TREE_LOD_VOXEL_M[0];
        for &(kind, expected_leaf) in &[
            (ProcTreeKind::Palm, material::LEAVES),
            (ProcTreeKind::Cherry, material::CHERRY_LEAVES),
            (ProcTreeKind::Redwood, material::LEAVES),
        ] {
            let skel = build_tree_skeleton(kind, 42_000, vox_m);
            let mut trunk_chunk = PaddedChunk::new_empty();
            stamp_procedural_tree(&mut trunk_chunk, &skel, 2.0, 0.0, 2.0, 0.0, 0.0, 0.0, vox_m, 77, false);
            let mut found_trunk = false;
            for z in 1..(PADDED_SIZE - 1) {
                for y in 1..(PADDED_SIZE - 1) {
                    for x in 1..(PADDED_SIZE - 1) {
                        if trunk_chunk.get(x, y, z) == skel.trunk_mat {
                            found_trunk = true;
                        }
                    }
                }
            }
            assert!(found_trunk, "{kind:?} trunk not stamped");

            // Stamp crown region centered on a guaranteed leaf shelf
            let shelf_c = skel.leaf_shelves[0].center;
            let mut crown_chunk = PaddedChunk::new_empty();
            stamp_procedural_tree(
                &mut crown_chunk,
                &skel,
                2.0,
                0.0,
                2.0,
                shelf_c.x,
                (shelf_c.y - 2.0).max(0.5),
                shelf_c.z,
                vox_m,
                77,
                false,
            );
            let mut found_leaf = false;
            for z in 1..(PADDED_SIZE - 1) {
                for y in 1..(PADDED_SIZE - 1) {
                    for x in 1..(PADDED_SIZE - 1) {
                        if crown_chunk.get(x, y, z) == expected_leaf {
                            found_leaf = true;
                        }
                    }
                }
            }
            assert!(found_leaf, "{kind:?} crown leaves ({expected_leaf}) not stamped");
        }
    }
}
