//! Küçük 6.25 cm uçuşan enkaz parçacıkları (kırma, aşınma ve ağaç kıymıkları).

use glam::{DVec3, Vec3};
use mirugeng_render::flora::FloraInstance;
use mirugeng_voxel::material;

use super::{DebrisSystem, GRAVITY_MPS2};

/// `SPECIES_PARTICLE_CUBE` 0.14 m genişlikli küptür; tam 6.25 cm (`0.0625 m`) voksel ölçeği:
const VOXEL_PARTICLE_SCALE: f32 = 0.0625 / 0.14;
const MAX_DEBRIS_CUBES: usize = 768;

#[derive(Clone, Copy)]
pub(super) struct DebrisCube {
    pos: Vec3,
    vel: Vec3,
    yaw: f32,
    yaw_vel: f32,
    base_scale: f32,
    color: [f32; 3],
    age: f32,
    max_age: f32,
}

impl DebrisSystem {
    #[inline]
    fn next_f32(&mut self) -> f32 {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.rng = x;
        ((x >> 40) as f32) * (1.0 / 16_777_216.0)
    }

    #[inline]
    fn push_cube(&mut self, cube: DebrisCube) {
        if self.cubes.len() >= MAX_DEBRIS_CUBES {
            // En eski parçacığın üstüne yaz (hızlı O(1) swap_remove)
            self.cubes.swap_remove(0);
        }
        self.cubes.push(cube);
        self.dirty_gpu = true;
    }

    /// Kırılan arazi veya blok voksellerinden doğal, yerçekimli 6.25 cm enkaz küpleri üretir.
    pub fn spawn_carve_debris(&mut self, samples: &[([f32; 3], u8)], center: Vec3) {
        for &(p, mat) in samples {
            let pos = Vec3::from_array(p);
            let out = (pos - center).normalize_or_zero();
            let rx = (self.next_f32() - 0.5) * 1.4;
            let rz = (self.next_f32() - 0.5) * 1.4;
            let up = 0.6 + self.next_f32() * 1.9;
            let spd = 0.55 + self.next_f32() * 1.25;
            let vel = Vec3::new(out.x * spd + rx, out.y * 0.4 + up, out.z * spd + rz);
            let tone = 0.86 + self.next_f32() * 0.24;
            let base = material_debris_color(mat);
            let cube = DebrisCube {
                pos,
                vel,
                yaw: self.next_f32() * std::f32::consts::TAU,
                yaw_vel: (self.next_f32() - 0.5) * 7.5,
                base_scale: VOXEL_PARTICLE_SCALE * (0.90 + self.next_f32() * 0.25),
                color: [
                    (base[0] * tone).clamp(0.0, 1.0),
                    (base[1] * tone).clamp(0.0, 1.0),
                    (base[2] * tone).clamp(0.0, 1.0),
                ],
                age: 0.0,
                max_age: 1.7 + self.next_f32() * 1.3,
            };
            self.push_cube(cube);
        }
    }

    /// Havada asılı kalıp bağlantısı kopan voksel kümesini tam 6.25 cm grid konumundan yerçekimiyle düşürür.
    pub fn spawn_falling_cluster(&mut self, voxels: &[([f32; 3], u8)]) {
        if voxels.is_empty() {
            return;
        }
        // Çok büyük kopmalarda (örn. 384 voksel) tamponu taşırmadan dengeli örnekleme yap
        let max_spawn = 256usize;
        let stride = (voxels.len() / max_spawn).max(1);
        for (i, &(p, mat)) in voxels.iter().enumerate() {
            if i % stride != 0 {
                continue;
            }
            let tone = 0.90 + self.next_f32() * 0.16;
            let base = material_debris_color(mat);
            let jx = (self.next_f32() - 0.5) * 0.35;
            let jz = (self.next_f32() - 0.5) * 0.35;
            let cube = DebrisCube {
                pos: Vec3::from_array(p),
                vel: Vec3::new(jx, -0.35 - self.next_f32() * 0.4, jz),
                yaw: (self.next_f32() - 0.5) * 0.25,
                yaw_vel: (self.next_f32() - 0.5) * 3.8,
                base_scale: VOXEL_PARTICLE_SCALE * if stride > 1 { 1.18 } else { 1.0 },
                color: [
                    (base[0] * tone).clamp(0.0, 1.0),
                    (base[1] * tone).clamp(0.0, 1.0),
                    (base[2] * tone).clamp(0.0, 1.0),
                ],
                age: 0.0,
                max_age: 2.6 + self.next_f32() * 1.4,
            };
            self.push_cube(cube);
        }
    }

    /// Kırılan ağaç için gövde (odun) ve alt taç (çam yaprağı) boyunca 6.25 cm dökülen parçacıklar üretir.
    #[allow(dead_code)]
    pub fn spawn_tree_debris(&mut self, base: Vec3, scale: f32) {
        let s = scale.clamp(0.6, 2.2);
        // Gövde odun kıymıkları
        for i in 0..22 {
            let h = 0.4 + (i as f32 / 22.0) * 5.2 * s;
            let ang = self.next_f32() * std::f32::consts::TAU;
            let rad = 0.12 + self.next_f32() * 0.35 * s;
            let pos = base + Vec3::new(ang.cos() * rad, h, ang.sin() * rad);
            let vel = Vec3::new(
                ang.cos() * (0.6 + self.next_f32() * 1.4),
                0.8 + self.next_f32() * 1.8,
                ang.sin() * (0.6 + self.next_f32() * 1.4),
            );
            let c = material_debris_color(material::WOOD);
            let tone = 0.85 + self.next_f32() * 0.28;
            let cube = DebrisCube {
                pos,
                vel,
                yaw: self.next_f32() * std::f32::consts::TAU,
                yaw_vel: (self.next_f32() - 0.5) * 6.5,
                base_scale: VOXEL_PARTICLE_SCALE * (0.95 + self.next_f32() * 0.35),
                color: [c[0] * tone, c[1] * tone, c[2] * tone],
                age: 0.0,
                max_age: 2.0 + self.next_f32() * 1.2,
            };
            self.push_cube(cube);
        }
        // Taç yaprak/dal parçacıkları
        for i in 0..34 {
            let h = (2.6 + (i as f32 / 34.0) * 6.8) * s;
            let ang = self.next_f32() * std::f32::consts::TAU;
            let rad = 0.4 + self.next_f32() * 2.0 * s;
            let pos = base + Vec3::new(ang.cos() * rad, h, ang.sin() * rad);
            let vel = Vec3::new(
                ang.cos() * (0.4 + self.next_f32() * 1.2),
                0.2 + self.next_f32() * 1.1,
                ang.sin() * (0.4 + self.next_f32() * 1.2),
            );
            let c = material_debris_color(material::LEAVES);
            let tone = 0.80 + self.next_f32() * 0.35;
            let cube = DebrisCube {
                pos,
                vel,
                yaw: self.next_f32() * std::f32::consts::TAU,
                yaw_vel: (self.next_f32() - 0.5) * 5.0,
                base_scale: VOXEL_PARTICLE_SCALE * (0.90 + self.next_f32() * 0.30),
                color: [c[0] * tone, c[1] * tone, c[2] * tone],
                age: 0.0,
                max_age: 2.2 + self.next_f32() * 1.4,
            };
            self.push_cube(cube);
        }
    }

    /// Parçacıkları yerçekimi ve dünya + duran blok çarpışmasıyla günceller; GPU güncellemesi gerekiyorsa `true` döner.
    pub fn update<F>(&mut self, dt: f32, is_solid_at: F) -> bool
    where
        F: Fn(DVec3) -> bool,
    {
        if self.cubes.is_empty() {
            let was_dirty = self.dirty_gpu;
            self.dirty_gpu = false;
            return was_dirty;
        }
        let step_dt = dt.clamp(0.0, 0.05);
        let bodies = &self.falling_bodies;
        let is_solid = |p: DVec3| -> bool {
            if is_solid_at(p) {
                return true;
            }
            bodies.iter().any(|b| {
                b.resting
                    && !b.held
                    && b.crumble_stage == 0
                    && b.contains_world_point(p.x, p.y, p.z)
            })
        };
        let mut i = 0;
        while i < self.cubes.len() {
            let c = &mut self.cubes[i];
            c.age += step_dt;
            if c.age >= c.max_age {
                self.cubes.swap_remove(i);
                continue;
            }
            c.vel.y += GRAVITY_MPS2 * step_dt;
            c.vel.y = c.vel.y.max(-28.0);

            // Yatay hareket + duvar sekmesi
            let nx = c.pos.x + c.vel.x * step_dt;
            if is_solid(DVec3::new(nx as f64, c.pos.y as f64, c.pos.z as f64)) {
                c.vel.x *= -0.28;
            } else {
                c.pos.x = nx;
            }
            let nz = c.pos.z + c.vel.z * step_dt;
            if is_solid(DVec3::new(c.pos.x as f64, c.pos.y as f64, nz as f64)) {
                c.vel.z *= -0.28;
            } else {
                c.pos.z = nz;
            }

            // Dikey hareket + zemin sekmesi ve sürtünme
            let ny = c.pos.y + c.vel.y * step_dt;
            let foot_y = ny - 0.03125;
            if c.vel.y < 0.0
                && is_solid(DVec3::new(c.pos.x as f64, foot_y as f64, c.pos.z as f64))
            {
                if c.vel.y.abs() > 1.35 {
                    c.vel.y = -c.vel.y * 0.26;
                } else {
                    c.vel.y = 0.0;
                }
                c.vel.x *= 0.58;
                c.vel.z *= 0.58;
                c.yaw_vel *= 0.55;
            } else {
                c.pos.y = ny;
            }
            c.yaw += c.yaw_vel * step_dt;
            i += 1;
        }
        self.dirty_gpu = true;
        true
    }

    pub fn write_instances(&self, out: &mut Vec<FloraInstance>) {
        out.clear();
        out.reserve(self.cubes.len());
        for c in &self.cubes {
            let rem = (c.max_age - c.age).max(0.0);
            let shrink = (rem / 0.35).clamp(0.0, 1.0);
            let scale = c.base_scale * shrink;
            if scale <= 0.01 {
                continue;
            }
            out.push(FloraInstance {
                pos_scale: [c.pos.x, c.pos.y, c.pos.z, scale],
                rot_color: [c.yaw, c.color[0], c.color[1], c.color[2]],
            });
        }
    }
}

/// Kırılan voksel malzemesinin soğuk Kuzey/Alp paletine uygun doğal renk tonu.
fn material_debris_color(mat: u8) -> [f32; 3] {
    match mat {
        material::GRASS => [0.22, 0.34, 0.16],
        material::DIRT => [0.34, 0.25, 0.18],
        material::STONE | material::WET_GRAVEL => [0.46, 0.48, 0.50],
        material::MOSS_STONE => [0.36, 0.43, 0.35],
        material::BASALT => [0.24, 0.26, 0.29],
        material::SAND => [0.68, 0.64, 0.54],
        material::SNOW => [0.90, 0.93, 0.97],
        material::WOOD | material::BIRCH_WOOD => [0.33, 0.23, 0.15],
        material::LEAVES | material::BIRCH_LEAVES | material::AUTUMN_LEAVES => [0.16, 0.29, 0.15],
        _ => [0.45, 0.46, 0.48],
    }
}
