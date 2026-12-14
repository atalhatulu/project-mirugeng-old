//! Deterministik Çok-Katmanlı Prosedürel Ağaç Üreticisi.
//!
//! Her ağaç kendi tohumu (`tree_seed`) ile:
//! - Kıvrımlı ana gövde ve yüzey kökleri,
//! - 3 seviyeli budaklı dal iskeleti (ana dallar -> ikincil dallar -> ince uç dallar),
//! - Dalların ucunda yuvarlak/oval toplar yerine 3B gürültüyle kenarları oyulmuş,
//!   dal yönüne uzanan anizotropik, basamaklı/köşeli yaprak rafları ve doğal gökyüzü boşlukları üretir.

mod bake;
mod skeleton;
#[cfg(test)]
mod tests;

pub use bake::{bake_procedural_tree_lod_meshes, bake_procedural_tree_lod_meshes_for_mask};
pub use skeleton::build_tree_skeleton;
use skeleton::sample_tree_voxel;

use std::sync::OnceLock;

use glam::Vec3;

use crate::greedy_mesher::{PaddedChunk, PADDED_SIZE};
use crate::{hash3_f32, material};

/// 10 bağımsız prosedürel ağaç türü ve her tür için 3 atomik voksel LOD seviyesi (şekil değişmez, voksel büyür).
pub const TREE_KIND_COUNT: usize = 10;
pub const TREE_LOD_COUNT: usize = 3;
pub const TREE_ATLAS_SLOTS: usize = TREE_KIND_COUNT * TREE_LOD_COUNT;
pub const TREE_LOD_VOXEL_M: [f32; TREE_LOD_COUNT] = [0.125, 0.38, 1.05];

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
pub(super) static CANONICAL_TREE_CACHE: [OnceLock<CanonicalTreeVoxels>; TREE_KIND_COUNT] =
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
pub(super) fn rng_f32(state: &mut u64) -> f32 {
    *state = state
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    ((*state >> 33) as u32) as f32 / (u32::MAX as f32)
}

#[inline]
pub(super) fn dist_sq_point_segment(p: Vec3, a: Vec3, b: Vec3) -> (f32, f32) {
    let ab = b - a;
    let len2 = ab.length_squared().max(1e-6);
    let t = ((p - a).dot(ab) / len2).clamp(0.0, 1.0);
    let proj = a + ab * t;
    ((p - proj).length_squared(), t)
}

#[inline]
pub(super) fn smoothstep(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

/// 3B tutarlı değer gürültüsü ([-1.0, 1.0]); tekil voksel paraziti yerine
/// çok-vokselli bloklu çıkıntılar, oyuklar ve katmanlı kenarlar üretir.
#[inline]
pub(super) fn value_noise_3d(p: Vec3, seed: i32) -> f32 {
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
        ProcTreeKind::Oak => (material::WOOD, material::LEAVES, 9.2, 12.6, 0.72),
        ProcTreeKind::Birch => (material::BIRCH_WOOD, material::BIRCH_LEAVES, 9.0, 12.4, 0.42),
        ProcTreeKind::AutumnOak => (material::WOOD, material::AUTUMN_LEAVES, 8.8, 12.2, 0.68),
        ProcTreeKind::WeepingWillow => (material::WOOD, material::LEAVES, 8.8, 12.2, 0.72),
        ProcTreeKind::Pine => (material::WOOD, material::LEAVES, 11.4, 15.8, 0.60),
        ProcTreeKind::Jungle => (material::WOOD, material::LEAVES, 11.8, 16.4, 0.88),
        ProcTreeKind::Acacia => (material::WOOD, material::LEAVES, 8.2, 11.4, 0.54),
        ProcTreeKind::Palm => (material::WOOD, material::LEAVES, 9.4, 12.6, 0.35),
        ProcTreeKind::Cherry => (material::WOOD, material::CHERRY_LEAVES, 7.8, 10.8, 0.56),
        ProcTreeKind::Redwood => (material::WOOD, material::LEAVES, 15.5, 20.5, 1.24),
    };

    let height = h_min + rng_f32(&mut rng) * (h_max - h_min);
    (trunk_mat, leaf_mat, base_r, base_yaw, lean_x, lean_z, height, rng)
}

/// Her ağaç konumu ve tohumu için 3 seviyeli budaklı dal iskeleti ve
/// köşeli/basamaklı anizotropik yaprak rafları oluşturur.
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

