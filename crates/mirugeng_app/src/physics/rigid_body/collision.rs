use glam::{DVec3, Vec3};

pub(super) fn ray_aabb_interval(
    origin: Vec3,
    dir: Vec3,
    bmin: Vec3,
    bmax: Vec3,
    max_t: f32,
) -> Option<(f32, f32, Vec3)> {
    let mut tmin = 0.0f32;
    let mut tmax = max_t;
    let mut hit_normal = Vec3::Y;
    for axis in 0..3 {
        let d = dir[axis];
        let o = origin[axis];
        if d.abs() < 1e-6 {
            if o < bmin[axis] || o > bmax[axis] {
                return None;
            }
        } else {
            let inv = 1.0 / d;
            let mut t1 = (bmin[axis] - o) * inv;
            let mut t2 = (bmax[axis] - o) * inv;
            let mut n_sign = -1.0f32;
            if t1 > t2 {
                std::mem::swap(&mut t1, &mut t2);
                n_sign = 1.0;
            }
            if t1 > tmin {
                tmin = t1;
                hit_normal = Vec3::ZERO;
                hit_normal[axis] = n_sign;
            }
            tmax = tmax.min(t2);
            if tmin > tmax {
                return None;
            }
        }
    }
    Some((tmin, tmax, hit_normal))
}

pub(super) fn bottom_supported<F: Fn(DVec3) -> bool>(origin: Vec3, size: Vec3, is_solid_at: &F) -> bool {
    let py = (origin.y - 0.04) as f64;
    let cx = origin.x + size.x * 0.5;
    let cz = origin.z + size.z * 0.5;
    let pad_x = (size.x * 0.42).min(0.12);
    let pad_z = (size.z * 0.42).min(0.12);
    is_solid_at(DVec3::new(cx as f64, py, cz as f64))
        || is_solid_at(DVec3::new(
            (origin.x + pad_x) as f64,
            py,
            (origin.z + pad_z) as f64,
        ))
        || is_solid_at(DVec3::new(
            (origin.x + size.x - pad_x) as f64,
            py,
            (origin.z + pad_z) as f64,
        ))
        || is_solid_at(DVec3::new(
            (origin.x + pad_x) as f64,
            py,
            (origin.z + size.z - pad_z) as f64,
        ))
        || is_solid_at(DVec3::new(
            (origin.x + size.x - pad_x) as f64,
            py,
            (origin.z + size.z - pad_z) as f64,
        ))
}

pub(super) fn aabb_hits_solid<F: Fn(DVec3) -> bool>(origin: Vec3, size: Vec3, is_solid_at: &F) -> bool {
    let xs = [
        origin.x + 0.04,
        origin.x + size.x * 0.5,
        origin.x + size.x - 0.04,
    ];
    let ys = [
        origin.y + 0.03,
        origin.y + size.y * 0.5,
        origin.y + size.y - 0.04,
    ];
    let zs = [
        origin.z + 0.04,
        origin.z + size.z * 0.5,
        origin.z + size.z - 0.04,
    ];
    for &y in &ys {
        for &z in &zs {
            for &x in &xs {
                if is_solid_at(DVec3::new(x as f64, y as f64, z as f64)) {
                    return true;
                }
            }
        }
    }
    false
}
