//! Ağaç, doğa objesi (kaya, taş, kütük, mantar, kaktüs) ve bitkiler için ışın testi +
//! fiziksel `DetachedCluster` (Gravity Gun & yıkım/devrilme) dönüştürücü modülü.

use glam::{DVec3, Vec3};
use mirugeng_render::flora::{
    FloraInstance, SPECIES_PROP_BASE, SPECIES_PROP_CACTUS_BASE, SPECIES_PROP_LOG_BASE,
    SPECIES_PROP_MUSHROOM_BASE, SPECIES_PROP_ROCK_BASE, SPECIES_TREE_BASE, TREE_KIND_COUNT,
    TREE_LOD_COUNT,
};
use mirugeng_voxel::editable_world::{
    build_cluster_sub_meshes, normalize_cluster_voxels, DetachedCluster,
};
use mirugeng_voxel::{material, MICRO_VOXEL_M};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FloraHitKind {
    Tree(usize),
    Prop(usize),
    Plant(usize),
}

#[allow(dead_code)]
pub(crate) struct FloraRaycastHit {
    pub pos: DVec3,
    pub normal: Vec3,
    pub kind: FloraHitKind,
    pub inst_idx: usize,
    pub t: f64,
}

/// Ham yerel mikro-voksel listesinden (`([u16; 3], u8)`) çoklu alt-chunk destekli `DetachedCluster` üretir.
pub(crate) fn build_cluster_from_voxels(
    origin_guess: Vec3,
    mut voxels: Vec<([u16; 3], u8)>,
    dominant_material: u8,
) -> Option<DetachedCluster> {
    if voxels.is_empty() {
        return None;
    }
    let (origin, size_m) = normalize_cluster_voxels(origin_guess, &mut voxels);
    let sub_chunks = build_cluster_sub_meshes(&voxels, origin.y);
    if sub_chunks.is_empty() {
        return None;
    }
    let voxel_count = voxels.len();
    let stride = (voxel_count / 56).max(1);
    let mut sample_offsets = Vec::with_capacity(64);
    for ([lx, ly, lz], mat) in voxels.iter().step_by(stride) {
        sample_offsets.push((
            [
                (*lx as f32 + 0.5) * MICRO_VOXEL_M,
                (*ly as f32 + 0.5) * MICRO_VOXEL_M,
                (*lz as f32 + 0.5) * MICRO_VOXEL_M,
            ],
            *mat,
        ));
    }
    let span_m = size_m.x.max(size_m.y).max(size_m.z);
    Some(DetachedCluster {
        origin: origin.to_array(),
        size_m: size_m.to_array(),
        span_m,
        voxel_count,
        dominant_material,
        sub_chunks,
        voxels,
        sample_offsets,
    })
}

/// Ağaç, doğa objesi (kaya/taş/kütük/mantar/kaktüs) ve bitkiler üzerinde en yakın ışın isabetini bulur.
#[allow(dead_code)]
pub(crate) fn raycast_flora(
    flora_lists: &[Vec<FloraInstance>],
    eye: DVec3,
    fwd: DVec3,
    max_dist: f64,
) -> Option<FloraRaycastHit> {
    let mut best_t = max_dist + 1.0;
    let mut best: Option<FloraRaycastHit> = None;
    let ex = eye.x as f32;
    let ez = eye.z as f32;
    let tree_box_r = (max_dist + 3.5) as f32;

    // 1. Ağaçlar (gövde + taç silindiri)
    if flora_lists.len() >= SPECIES_TREE_BASE + TREE_KIND_COUNT * TREE_LOD_COUNT {
        let f_xz2 = fwd.x * fwd.x + fwd.z * fwd.z;
        if f_xz2 >= 1e-6 {
            for vi in 0..TREE_KIND_COUNT {
                let list = &flora_lists[SPECIES_TREE_BASE + vi * TREE_LOD_COUNT];
                for (idx, inst) in list.iter().enumerate() {
                    let txf = inst.pos_scale[0];
                    let tzf = inst.pos_scale[2];
                    if (txf - ex).abs() > tree_box_r || (tzf - ez).abs() > tree_box_r {
                        continue;
                    }
                    let tx = txf as f64;
                    let ty = inst.pos_scale[1] as f64;
                    let tz = tzf as f64;
                    let sc = (inst.pos_scale[3] as f64).clamp(0.5, 1.8);
                    let dx = tx - eye.x;
                    let dz = tz - eye.z;
                    if dx * dx + dz * dz > (max_dist + 3.0) * (max_dist + 3.0) {
                        continue;
                    }
                    let t_axis = (dx * fwd.x + dz * fwd.z) / f_xz2;
                    if t_axis < 0.4 || t_axis >= best_t {
                        continue;
                    }
                    let hit_p = eye + fwd * t_axis;
                    let h_rel = hit_p.y - ty;
                    if h_rel < -0.2 || h_rel > 18.0 * sc {
                        continue;
                    }
                    let rad = if h_rel < 3.2 * sc { 0.55 * sc } else { 1.45 * sc };
                    let rx = hit_p.x - tx;
                    let rz = hit_p.z - tz;
                    if rx * rx + rz * rz <= rad * rad {
                        best_t = t_axis;
                        let n = Vec3::new(rx as f32, 0.0, rz as f32).normalize_or_zero();
                        best = Some(FloraRaycastHit {
                            pos: hit_p,
                            normal: if n.length_squared() > 0.1 { n } else { Vec3::Y },
                            kind: FloraHitKind::Tree(vi),
                            inst_idx: idx,
                            t: t_axis,
                        });
                    }
                }
            }
        }
    }

    // 2. Doğa objeleri (kaktüs, kaya/taş, mantar, kütük)
    let prop_end = (SPECIES_PROP_BASE + 14).min(flora_lists.len());
    let prop_box_r = (max_dist + 3.5) as f32;
    for sp in SPECIES_PROP_BASE..prop_end {
        for (idx, inst) in flora_lists[sp].iter().enumerate() {
            if (inst.pos_scale[0] - ex).abs() > prop_box_r
                || (inst.pos_scale[2] - ez).abs() > prop_box_r
            {
                continue;
            }
            let sc = (inst.pos_scale[3] as f64).clamp(0.35, 3.0);
            let is_cactus = (SPECIES_PROP_CACTUS_BASE..SPECIES_PROP_ROCK_BASE).contains(&sp);
            let is_log = sp >= SPECIES_PROP_LOG_BASE;
            let rad = if is_cactus {
                0.55 * sc
            } else if is_log {
                0.95 * sc
            } else {
                0.72 * sc
            };
            let center = DVec3::new(
                inst.pos_scale[0] as f64,
                inst.pos_scale[1] as f64 + if is_cactus { 1.1 * sc } else { 0.38 * sc },
                inst.pos_scale[2] as f64,
            );
            let oc = center - eye;
            let t_proj = oc.dot(fwd);
            if t_proj < 0.3 || t_proj >= best_t {
                continue;
            }
            let d2 = oc.length_squared() - t_proj * t_proj;
            if d2 <= rad * rad {
                let hit_t = (t_proj - (rad * rad - d2).max(0.0).sqrt()).max(0.3);
                if hit_t < best_t {
                    best_t = hit_t;
                    let hp = eye + fwd * hit_t;
                    let n = (hp - center).as_vec3().normalize_or_zero();
                    best = Some(FloraRaycastHit {
                        pos: hp,
                        normal: if n.length_squared() > 0.1 { n } else { Vec3::Y },
                        kind: FloraHitKind::Prop(sp),
                        inst_idx: idx,
                        t: hit_t,
                    });
                }
            }
        }
    }

    // 3. Bitkiler, çiçekler ve çalılar (<= 9 m yakın menzil)
    let plant_max = max_dist.min(9.0);
    let plant_box_r = (plant_max + 1.2) as f32;
    for sp in 0..SPECIES_TREE_BASE.min(flora_lists.len()) {
        for (idx, inst) in flora_lists[sp].iter().enumerate() {
            if (inst.pos_scale[0] - ex).abs() > plant_box_r
                || (inst.pos_scale[2] - ez).abs() > plant_box_r
            {
                continue;
            }
            let sc = (inst.pos_scale[3] as f64).clamp(0.4, 2.2);
            let rad = 0.34 * sc;
            let center = DVec3::new(
                inst.pos_scale[0] as f64,
                inst.pos_scale[1] as f64 + 0.25 * sc,
                inst.pos_scale[2] as f64,
            );
            let oc = center - eye;
            let t_proj = oc.dot(fwd);
            if t_proj < 0.25 || t_proj > plant_max || t_proj >= best_t {
                continue;
            }
            let d2 = oc.length_squared() - t_proj * t_proj;
            if d2 <= rad * rad {
                best_t = t_proj;
                let hp = eye + fwd * t_proj;
                best = Some(FloraRaycastHit {
                    pos: hp,
                    normal: Vec3::Y,
                    kind: FloraHitKind::Plant(sp),
                    inst_idx: idx,
                    t: t_proj,
                });
            }
        }
    }

    best
}

/// Doğa objesini (kaya/taş, devrik kütük, mantar, kaktüs) fiziksel mikro-voksel kümesine dönüştürür.
pub(crate) fn build_prop_cluster(
    sp: usize,
    world_pos: Vec3,
    scale: f32,
    yaw: f32,
) -> Option<DetachedCluster> {
    let sc = scale.clamp(0.45, 2.8);
    let mut voxels: Vec<([u16; 3], u8)> = Vec::new();
    let (dom_mat, half_m) = if (SPECIES_PROP_CACTUS_BASE..SPECIES_PROP_ROCK_BASE).contains(&sp) {
        let h_v = ((2.2 * sc) / MICRO_VOXEL_M).round().clamp(8.0, 48.0) as u16;
        let r_v = ((0.26 * sc) / MICRO_VOXEL_M).round().clamp(2.0, 8.0) as i32;
        let cx = r_v + 2;
        for ly in 0..h_v {
            for dz in -r_v..=r_v {
                for dx in -r_v..=r_v {
                    if dx * dx + dz * dz <= r_v * r_v {
                        voxels.push(([(cx + dx) as u16, ly, (cx + dz) as u16], material::CACTUS));
                    }
                }
            }
        }
        (material::CACTUS, (cx as f32) * MICRO_VOXEL_M)
    } else if (SPECIES_PROP_MUSHROOM_BASE..SPECIES_PROP_LOG_BASE).contains(&sp) {
        let rad = (0.38 * sc / MICRO_VOXEL_M).round().clamp(3.0, 12.0) as i32;
        let stem_h = (0.45 * sc / MICRO_VOXEL_M).round().clamp(3.0, 14.0) as u16;
        let cx = rad + 1;
        for ly in 0..stem_h {
            for dz in -2..=2 {
                for dx in -2..=2 {
                    if dx * dx + dz * dz <= 4 {
                        voxels.push((
                            [(cx + dx) as u16, ly, (cx + dz) as u16],
                            material::BIRCH_WOOD,
                        ));
                    }
                }
            }
        }
        for dy in 0..=(rad / 2).max(2) {
            for dz in -rad..=rad {
                for dx in -rad..=rad {
                    let q = (dx * dx + dz * dz) as f32 / (rad * rad) as f32
                        + (dy * dy) as f32 / ((rad / 2).max(2) as f32).powi(2);
                    if q <= 1.0 {
                        voxels.push((
                            [(cx + dx) as u16, stem_h + dy as u16, (cx + dz) as u16],
                            material::MUSHROOM_CAP,
                        ));
                    }
                }
            }
        }
        (material::MUSHROOM_CAP, (cx as f32) * MICRO_VOXEL_M)
    } else if sp >= SPECIES_PROP_LOG_BASE {
        let len_v = ((1.9 * sc) / MICRO_VOXEL_M).round().clamp(10.0, 44.0) as i32;
        let rad_v = ((0.24 * sc) / MICRO_VOXEL_M).round().clamp(2.0, 8.0) as i32;
        let (sy, cy) = yaw.sin_cos();
        let half = (len_v / 2 + rad_v + 2) as i32;
        for a in 0..len_v {
            let la = (a - len_v / 2) as f32;
            for dy in 0..=(rad_v * 2) {
                let oy = dy - rad_v;
                for db in -rad_v..=rad_v {
                    if oy * oy + db * db <= rad_v * rad_v {
                        let rx = (la * cy - db as f32 * sy).round() as i32 + half;
                        let rz = (la * sy + db as f32 * cy).round() as i32 + half;
                        let ry = dy;
                        if rx >= 0 && ry >= 0 && rz >= 0 {
                            voxels.push(([rx as u16, ry as u16, rz as u16], material::WOOD));
                        }
                    }
                }
            }
        }
        (material::WOOD, half as f32 * MICRO_VOXEL_M)
    } else {
        // Kaya / Taş bloğu (organik taş kümesi)
        let rad = ((0.52 * sc) / MICRO_VOXEL_M).round().clamp(4.0, 14.0) as i32;
        let mat = if sp % 2 == 0 {
            material::STONE
        } else {
            material::MOSS_STONE
        };
        let cx = rad + 1;
        for dy in -rad..=rad {
            for dz in -rad..=rad {
                for dx in -rad..=rad {
                    let d2 = (dx * dx) as f32 * 0.9
                        + (dy * dy) as f32 * 1.25
                        + (dz * dz) as f32 * 0.95;
                    if d2 <= (rad * rad) as f32 {
                        voxels.push((
                            [(cx + dx) as u16, (cx + dy) as u16, (cx + dz) as u16],
                            mat,
                        ));
                    }
                }
            }
        }
        (mat, cx as f32 * MICRO_VOXEL_M)
    };

    let origin_guess = world_pos - Vec3::new(half_m, 0.0, half_m);
    build_cluster_from_voxels(origin_guess, voxels, dom_mat)
}

/// Bitki/çiçek/çalıyı küçük fiziksel voksel demetine çevirir.
pub(crate) fn build_plant_cluster(sp: usize, world_pos: Vec3, scale: f32) -> Option<DetachedCluster> {
    let sc = scale.clamp(0.5, 2.0);
    let mat = match sp {
        2 | 6 => material::RED_FLOWER,
        3 | 7 => material::YELLOW_FLOWER,
        4 | 8 => material::PURPLE_FLOWER,
        5 | 9 => material::REED_LILY,
        _ => material::LEAVES,
    };
    let r = (3.0 * sc).round().clamp(2.0, 5.0) as i32;
    let mut voxels = Vec::new();
    for ly in 0..=(r * 2) {
        for dz in -r..=r {
            for dx in -r..=r {
                if dx * dx + dz * dz + (ly - r) * (ly - r) <= r * r {
                    voxels.push(([(r + dx) as u16, ly as u16, (r + dz) as u16], mat));
                }
            }
        }
    }
    let half_m = r as f32 * MICRO_VOXEL_M;
    build_cluster_from_voxels(world_pos - Vec3::new(half_m, 0.0, half_m), voxels, mat)
}
