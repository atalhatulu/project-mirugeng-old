//! Kırma parçacıkları ve havada kalan kopuk voksel kümeleri için 6.25 cm mikro-voksel yerçekimi fiziği.

use glam::{DVec3, Vec3};
use mirugeng_render::flora::FloraInstance;
use mirugeng_voxel::material;

/// `SPECIES_PARTICLE_CUBE` 0.14 m genişlikli küptür; tam 6.25 cm (`0.0625 m`) voksel ölçeği:
const VOXEL_PARTICLE_SCALE: f32 = 0.0625 / 0.14;
const MAX_DEBRIS_CUBES: usize = 768;
const GRAVITY_MPS2: f32 = -14.8;

#[derive(Clone, Copy)]
struct DebrisCube {
    pos: Vec3,
    vel: Vec3,
    yaw: f32,
    yaw_vel: f32,
    base_scale: f32,
    color: [f32; 3],
    age: f32,
    max_age: f32,
}

pub struct FallingClusterBody {
    pub key: (u8, i32, i32, i32),
    pub origin: Vec3,
    pub size_m: Vec3,
    pub span_m: f32,
    pub vel_y: f32,
    pub voxel_count: usize,
    pub dominant_material: u8,
    pub sample_offsets: Vec<([f32; 3], u8)>,
    pub age: f32,
}

pub struct ClusterImpact {
    pub key: (u8, i32, i32, i32),
    pub impact_center: DVec3,
    pub crater_radius_m: f32,
    pub can_carve_stone: bool,
    pub dominant_material: u8,
}

pub struct DebrisSystem {
    cubes: Vec<DebrisCube>,
    falling_bodies: Vec<FallingClusterBody>,
    next_body_id: i32,
    rng: u64,
    dirty_gpu: bool,
}

impl DebrisSystem {
    pub fn new(seed: u64) -> Self {
        Self {
            cubes: Vec::with_capacity(256),
            falling_bodies: Vec::new(),
            next_body_id: 1,
            rng: seed ^ 0xD3B1_5A91_7C33_4421,
            dirty_gpu: false,
        }
    }

    /// Kopan katı greedy-meshed voksel kütlesini yerçekimi takibine alır ve benzersiz GPU anahtarı döner.
    pub fn register_falling_body(
        &mut self,
        origin: [f32; 3],
        size_m: [f32; 3],
        span_m: f32,
        voxel_count: usize,
        dominant_material: u8,
        sample_offsets: Vec<([f32; 3], u8)>,
    ) -> (u8, i32, i32, i32) {
        let id = self.next_body_id;
        self.next_body_id = self.next_body_id.wrapping_add(1).max(1);
        let key = (0u8, -950_000 - id, 0, 0);
        self.falling_bodies.push(FallingClusterBody {
            key,
            origin: Vec3::from_array(origin),
            size_m: Vec3::from_array(size_m),
            span_m,
            vel_y: -0.4,
            voxel_count,
            dominant_material,
            sample_offsets,
            age: 0.0,
        });
        key
    }

    /// Düşen katı voksel kütlelerini yerçekimiyle ilerletir; hareket edenlerin yeni konumlarını
    /// ve zemine çarpanların çarpma/aşındırma olaylarını döndürür.
    pub fn update_falling_bodies<F>(
        &mut self,
        dt: f32,
        is_solid_at: F,
    ) -> (Vec<((u8, i32, i32, i32), [f32; 3], f32)>, Vec<ClusterImpact>)
    where
        F: Fn(DVec3) -> bool,
    {
        let mut moved = Vec::new();
        let mut impacts = Vec::new();
        if self.falling_bodies.is_empty() {
            return (moved, impacts);
        }
        let step_dt = dt.clamp(0.0, 0.05);
        let mut i = 0;
        while i < self.falling_bodies.len() {
            let b = &mut self.falling_bodies[i];
            b.age += step_dt;
            b.vel_y = (b.vel_y + GRAVITY_MPS2 * step_dt).max(-28.0);
            let next_y = b.origin.y + b.vel_y * step_dt;

            // Alt tabanın merkezi + 4 köşesinde zemin çarpışması kontrolü
            let cx = b.origin.x + b.size_m.x * 0.5;
            let cz = b.origin.z + b.size_m.z * 0.5;
            let probe_y = (next_y - 0.03) as f64;
            let hit_ground = is_solid_at(DVec3::new(cx as f64, probe_y, cz as f64))
                || is_solid_at(DVec3::new((b.origin.x + 0.06) as f64, probe_y, (b.origin.z + 0.06) as f64))
                || is_solid_at(DVec3::new((b.origin.x + b.size_m.x - 0.06) as f64, probe_y, (b.origin.z + b.size_m.z - 0.06) as f64))
                || b.age > 8.0
                || next_y <= 0.1;

            if hit_ground {
                let body = self.falling_bodies.swap_remove(i);
                let speed = body.vel_y.abs();
                let density = material_impact_density(body.dominant_material);
                let energy = (body.voxel_count as f32).cbrt() * density * speed;
                let crater_radius_m = if energy > 28.0 {
                    ((energy - 24.0) * 0.011).clamp(0.16, 1.35)
                } else {
                    0.0
                };
                let can_carve_stone =
                    density >= 1.1 && body.voxel_count >= 450 && speed >= 7.5;
                let center = Vec3::new(
                    body.origin.x + body.size_m.x * 0.5,
                    body.origin.y + body.size_m.y * 0.25,
                    body.origin.z + body.size_m.z * 0.5,
                );
                // Çarpma anında kütlenin kendi parçalarını 6.25 cm enkaz olarak dağıt
                let world_samples: Vec<([f32; 3], u8)> = body
                    .sample_offsets
                    .iter()
                    .map(|&(off, m)| {
                        (
                            [
                                body.origin.x + off[0],
                                body.origin.y + off[1],
                                body.origin.z + off[2],
                            ],
                            m,
                        )
                    })
                    .collect();
                self.spawn_carve_debris(&world_samples, center);
                impacts.push(ClusterImpact {
                    key: body.key,
                    impact_center: DVec3::new(
                        (body.origin.x + body.size_m.x * 0.5) as f64,
                        body.origin.y as f64,
                        (body.origin.z + body.size_m.z * 0.5) as f64,
                    ),
                    crater_radius_m,
                    can_carve_stone,
                    dominant_material: body.dominant_material,
                });
            } else {
                b.origin.y = next_y;
                moved.push((b.key, b.origin.to_array(), b.span_m));
                i += 1;
            }
        }
        (moved, impacts)
    }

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

    /// Kırılan arazi voksellerinden doğal, yerçekimli 6.25 cm enkaz küpleri üretir.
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

    /// Parçacıkları yerçekimi ve dünya çarpışmasıyla günceller; GPU güncellemesi gerekiyorsa `true` döner.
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
            if is_solid_at(DVec3::new(nx as f64, c.pos.y as f64, c.pos.z as f64)) {
                c.vel.x *= -0.28;
            } else {
                c.pos.x = nx;
            }
            let nz = c.pos.z + c.vel.z * step_dt;
            if is_solid_at(DVec3::new(c.pos.x as f64, c.pos.y as f64, nz as f64)) {
                c.vel.z *= -0.28;
            } else {
                c.pos.z = nz;
            }

            // Dikey hareket + zemin sekmesi ve sürtünme
            let ny = c.pos.y + c.vel.y * step_dt;
            let foot_y = ny - 0.03125;
            if c.vel.y < 0.0 && is_solid_at(DVec3::new(c.pos.x as f64, foot_y as f64, c.pos.z as f64)) {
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

/// Çarpma anında malzeme sertliğine/yoğunluğuna göre zemini aşındırma/kırma katsayısı.
fn material_impact_density(mat: u8) -> f32 {
    match mat {
        material::BASALT => 1.35,
        material::STONE | material::MOSS_STONE | material::WET_GRAVEL => 1.15,
        material::WOOD | material::BIRCH_WOOD => 0.75,
        material::DIRT | material::GRASS | material::SAND => 0.55,
        material::SNOW | material::LEAVES | material::BIRCH_LEAVES | material::AUTUMN_LEAVES => 0.25,
        _ => 0.85,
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
