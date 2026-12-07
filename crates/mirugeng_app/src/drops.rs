//! 3B Minecraft tarzı fiziksel düşen eşyalar (`WorldDrop`), kırılma parçacıkları (`BreakParticle`)
//! ve 1. şahıs voksel el/kol + tutulan alet/eşya viewmodel sistemi (`ViewmodelState`, `WorldEffects`).

use std::f32::consts::PI;

use glam::{DVec3, Vec3};
use mirugeng_render::flora::{
    FloraInstance, FLORA_SPECIES_COUNT, SPECIES_PARTICLE_CUBE, SPECIES_VM_AXE, SPECIES_VM_HAND,
    SPECIES_VM_LOG, SPECIES_VM_PICKAXE, SPECIES_VM_STICK,
};
use mirugeng_voxel::sample_landscape_height_m;

use crate::inventory::{InventoryState, ItemKind};

pub const SWING_DURATION: f32 = 0.26;
pub const DROP_PICKUP_DELAY: f32 = 0.35;
const DROP_GROUND_OFFSET: f64 = 0.18;
const DROP_MAGNET_RADIUS: f64 = 2.8;
const DROP_COLLECT_RADIUS: f64 = 1.25;
const DROP_MAX_AGE: f32 = 300.0;
const MAX_DROPS: usize = 128;
const MAX_PARTICLES: usize = 256;

#[derive(Clone, Copy, Debug)]
pub struct WorldDrop {
    pub kind: ItemKind,
    pub count: u32,
    pub pos: DVec3,
    pub vel: Vec3,
    pub yaw: f32,
    pub age: f32,
    pub pickup_delay: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct BreakParticle {
    pub pos: DVec3,
    pub vel: Vec3,
    pub rgb: [f32; 3],
    pub scale: f32,
    pub yaw: f32,
    pub age: f32,
    pub max_age: f32,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ViewmodelState {
    /// `0.0` = boşta, `trigger_swing()` ile `0.0 -> 1.0` arası `SWING_DURATION` (0.26 sn) boyunca ilerler.
    pub swing_t: f32,
    swing_active: bool,
    pub bob_phase: f32,
    bob_blend: f32,
}

impl ViewmodelState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn clear(&mut self) {
        self.swing_t = 0.0;
        self.swing_active = false;
        self.bob_phase = 0.0;
        self.bob_blend = 0.0;
    }

    pub fn trigger_swing(&mut self) {
        self.swing_active = true;
        self.swing_t = 0.0;
    }

    pub fn update(&mut self, dt: f32, moving: bool, sprinting: bool) {
        let dt = dt.clamp(0.0, 0.1);
        if self.swing_active {
            self.swing_t += dt / SWING_DURATION;
            if self.swing_t >= 1.0 {
                self.swing_t = 0.0;
                self.swing_active = false;
            }
        }
        if moving {
            let speed = if sprinting { 11.8 } else { 8.6 };
            self.bob_phase = (self.bob_phase + dt * speed) % (4.0 * PI);
            self.bob_blend = (self.bob_blend + dt * 6.5).min(1.0);
        } else {
            self.bob_blend = (self.bob_blend - dt * 5.5).max(0.0);
        }
    }

    /// Sallanma animasyonunun anlık sinüs eğrisi (`0.0 .. 1.0`).
    #[inline]
    pub fn swing_arc(&self) -> f32 {
        if self.swing_active {
            (self.swing_t.clamp(0.0, 1.0) * PI).sin()
        } else {
            0.0
        }
    }

    #[inline]
    pub fn is_animating(&self) -> bool {
        self.swing_active || self.bob_blend > 0.001
    }
}

pub struct WorldEffects {
    pub drops: Vec<WorldDrop>,
    pub particles: Vec<BreakParticle>,
    pub viewmodel: ViewmodelState,
    rng_state: u64,
}

impl Default for WorldEffects {
    fn default() -> Self {
        Self::new()
    }
}

impl WorldEffects {
    pub fn new() -> Self {
        Self {
            drops: Vec::new(),
            particles: Vec::new(),
            viewmodel: ViewmodelState::new(),
            rng_state: 0x9E37_79B9_7F4A_7C15,
        }
    }

    pub fn clear(&mut self) {
        self.drops.clear();
        self.particles.clear();
        self.viewmodel.clear();
    }

    #[inline]
    fn next_u32(&mut self) -> u32 {
        let mut x = self.rng_state;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.rng_state = x;
        (x >> 32) as u32
    }

    #[inline]
    fn next_f32(&mut self) -> f32 {
        (self.next_u32() as f32) * (1.0 / (u32::MAX as f32 + 1.0))
    }

    #[inline]
    fn rand_range(&mut self, min: f32, max: f32) -> f32 {
        min + self.next_f32() * (max - min)
    }

    /// Sol tık vuruş/kırma veya sağ tık yerleştirme anında 1. şahıs el + alet sallanmasını başlatır.
    pub fn trigger_swing(&mut self) {
        self.viewmodel.trigger_swing();
    }

    /// Aktif düşen eşya, parçacık veya viewmodel animasyonu varsa `true` döndürür.
    #[inline]
    pub fn has_active_fx(&self) -> bool {
        !self.drops.is_empty() || !self.particles.is_empty() || self.viewmodel.is_animating()
    }

    /// Yere canlı bir sıçrama hızıyla (`vy = 2.6..3.6`, rastgele yatay saçılma) fiziksel 3B eşya fırlatır.
    pub fn spawn_drop(&mut self, kind: ItemKind, count: u32, pos: DVec3) {
        if count == 0 {
            return;
        }
        if self.drops.len() >= MAX_DROPS {
            self.drops.remove(0);
        }
        let vx = self.rand_range(-1.35, 1.35);
        let vy = self.rand_range(2.6, 3.6);
        let vz = self.rand_range(-1.35, 1.35);
        let yaw = self.rand_range(0.0, 2.0 * PI);
        self.drops.push(WorldDrop {
            kind,
            count,
            pos,
            vel: Vec3::new(vx, vy, vz),
            yaw,
            age: 0.0,
            pickup_delay: DROP_PICKUP_DELAY,
        });
    }

    /// Kırılan/kesilen noktadan yerçekimli dönen mikro-voksel parçacık patlaması üretir (`0.45..0.75 sn`).
    pub fn spawn_break_burst(&mut self, pos: DVec3, rgb: [f32; 3], count: usize) {
        for _ in 0..count {
            if self.particles.len() >= MAX_PARTICLES {
                self.particles.swap_remove(0);
            }
            let ox = self.rand_range(-0.22, 0.22) as f64;
            let oy = self.rand_range(-0.14, 0.24) as f64;
            let oz = self.rand_range(-0.22, 0.22) as f64;
            let vx = self.rand_range(-2.5, 2.5);
            let vy = self.rand_range(1.8, 4.4);
            let vz = self.rand_range(-2.5, 2.5);
            let jitter = self.rand_range(0.84, 1.14);
            let c = [
                (rgb[0] * jitter).clamp(0.0, 1.0),
                (rgb[1] * jitter).clamp(0.0, 1.0),
                (rgb[2] * jitter).clamp(0.0, 1.0),
            ];
            // SPECIES_PARTICLE_CUBE 0.14m kenarlıdır -> 0.65..1.05 ölçek = ~9..15 cm voksel kıymık
            let scale = self.rand_range(0.65, 1.05);
            let yaw = self.rand_range(0.0, 2.0 * PI);
            let max_age = self.rand_range(0.45, 0.75);
            self.particles.push(BreakParticle {
                pos: pos + DVec3::new(ox, oy, oz),
                vel: Vec3::new(vx, vy, vz),
                rgb: c,
                scale,
                yaw,
                age: 0.0,
                max_age,
            });
        }
    }

    /// Tüm parçacıkları, düşen eşyaları (yerçekimi, mıknatıslı çekim, toplama) ve viewmodel animasyonunu günceller.
    /// Herhangi bir eşya envantere toplandıysa `true` döndürür.
    pub fn update(
        &mut self,
        dt: f32,
        player_center: DVec3,
        moving: bool,
        sprinting: bool,
        seed: u64,
        inventory: &mut InventoryState,
    ) -> bool {
        let dt = dt.clamp(0.0, 0.1);
        self.viewmodel.update(dt, moving, sprinting);

        // 1. Kırılma parçacıkları
        let mut p_idx = 0;
        while p_idx < self.particles.len() {
            let p = &mut self.particles[p_idx];
            p.age += dt;
            if p.age >= p.max_age {
                self.particles.swap_remove(p_idx);
                continue;
            }
            p.vel.y -= 15.0 * dt;
            p.pos += p.vel.as_dvec3() * dt as f64;
            p.yaw = (p.yaw + dt * 5.8) % (2.0 * PI);

            let ground_y =
                sample_landscape_height_m(p.pos.x as f32, p.pos.z as f32, seed) as f64 + 0.06;
            if p.pos.y < ground_y {
                p.pos.y = ground_y;
                if p.vel.y < -0.6 {
                    p.vel.y = -p.vel.y * 0.34;
                } else {
                    p.vel.y = 0.0;
                }
                p.vel.x *= 0.68;
                p.vel.z *= 0.68;
            }
            p_idx += 1;
        }

        // 2. Fiziksel düşen eşyalar: yerçekimi (-14.0), zemine yerleşme (+0.18), dönme (2.4 rad/sn), mıknatıslı toplama
        let mut collected_any = false;
        let mut d_idx = 0;
        while d_idx < self.drops.len() {
            let d = &mut self.drops[d_idx];
            d.age += dt;
            if d.age >= DROP_MAX_AGE {
                self.drops.swap_remove(d_idx);
                continue;
            }
            d.yaw = (d.yaw + dt * 2.4) % (2.0 * PI);

            let to_player = player_center - d.pos;
            let dist = to_player.length();

            if d.age >= d.pickup_delay && dist <= DROP_COLLECT_RADIUS {
                inventory.add_item(d.kind, d.count);
                inventory.set_toast(format!("+{} {}", d.count, d.kind.short_label()));
                collected_any = true;
                self.drops.swap_remove(d_idx);
                continue;
            }

            if d.age >= d.pickup_delay && dist <= DROP_MAGNET_RADIUS && dist > 1e-4 {
                let pull_dir = (to_player / dist).as_vec3();
                let pull_speed = 9.2 + (DROP_MAGNET_RADIUS as f32 - dist as f32) * 2.6;
                d.vel = d.vel.lerp(pull_dir * pull_speed, (dt * 12.0).min(1.0));
                d.pos += d.vel.as_dvec3() * dt as f64;
            } else {
                d.vel.y -= 14.0 * dt;
                d.pos += d.vel.as_dvec3() * dt as f64;

                let rest_y = sample_landscape_height_m(d.pos.x as f32, d.pos.z as f32, seed) as f64
                    + DROP_GROUND_OFFSET;
                if d.pos.y <= rest_y {
                    d.pos.y = rest_y;
                    if d.vel.y < -0.9 {
                        d.vel.y = -d.vel.y * 0.25;
                    } else {
                        d.vel.y = 0.0;
                    }
                    let drag = (1.0 - dt * 8.0).clamp(0.0, 1.0);
                    d.vel.x *= drag;
                    d.vel.z *= drag;
                }
            }

            d_idx += 1;
        }

        collected_any
    }

    #[inline]
    fn item_voxel_species(kind: ItemKind) -> usize {
        match kind {
            ItemKind::Log => SPECIES_VM_LOG,
            ItemKind::Stick => SPECIES_VM_STICK,
            ItemKind::WoodAxe | ItemKind::StoneAxe => SPECIES_VM_AXE,
            ItemKind::WoodPickaxe | ItemKind::StonePickaxe => SPECIES_VM_PICKAXE,
            _ => kind.species_idx(),
        }
    }

    #[inline]
    fn item_tint_rgb(kind: ItemKind) -> [f32; 3] {
        match kind {
            ItemKind::Log | ItemKind::Stick => [1.0, 1.0, 1.0],
            _ => kind.rgb(),
        }
    }

    /// Parçacıkları (`SPECIES_PARTICLE_CUBE`), düşen 3B eşyaları ve 1. şahıs el + alet viewmodelini
    /// `merged_flora_scratch` listelerine sıfır ek bellek ayırmasıyla yazar.
    pub fn append_flora_instances(
        &self,
        anchor: DVec3,
        active_item: Option<ItemKind>,
        show_viewmodel: bool,
        lists: &mut [Vec<FloraInstance>; FLORA_SPECIES_COUNT],
    ) {
        // 1. Kırılma parçacıkları (`SPECIES_PARTICLE_CUBE`)
        for p in &self.particles {
            let t = (p.age / p.max_age).clamp(0.0, 1.0);
            let shrink = (1.0 - t * t).clamp(0.18, 1.0);
            lists[SPECIES_PARTICLE_CUBE].push(FloraInstance {
                pos_scale: [
                    (p.pos.x - anchor.x) as f32,
                    (p.pos.y - anchor.y) as f32,
                    (p.pos.z - anchor.z) as f32,
                    p.scale * shrink,
                ],
                rot_color: [p.yaw, p.rgb[0], p.rgb[1], p.rgb[2]],
            });
        }

        // 2. Fiziksel düşen 3B eşyalar (dönen + sinüs salınımlı mini voksel modeller)
        for d in &self.drops {
            let sp = Self::item_voxel_species(d.kind);
            let bob = 0.07 * (d.age * 3.8).sin();
            let drop_scale = match d.kind {
                ItemKind::WoodAxe
                | ItemKind::StoneAxe
                | ItemKind::WoodPickaxe
                | ItemKind::StonePickaxe
                | ItemKind::Stick => 0.36,
                ItemKind::Log => 0.32,
                _ => 0.28,
            };
            let rgb = Self::item_tint_rgb(d.kind);
            lists[sp].push(FloraInstance {
                pos_scale: [
                    (d.pos.x - anchor.x) as f32,
                    (d.pos.y - anchor.y) as f32 + bob,
                    (d.pos.z - anchor.z) as f32,
                    drop_scale,
                ],
                rot_color: [d.yaw, rgb[0], rgb[1], rgb[2]],
            });
        }

        // 3. 1. Şahıs Voksel El/Kol (`SPECIES_VM_HAND`) + Tutulan 3B Alet/Blok Viewmodel
        //    `flora.vert` içinde `pos_scale.w = -(10.0 + eff_scale)` kamera-uzayı viewmodel yolunu
        //    ve `gl_Position.z *= 0.12` duvar-içi korumasını etkinleştirir.
        if show_viewmodel {
            let swing = self.viewmodel.swing_arc();
            let swing_rad = swing * 1.18;
            let bob_x = (self.viewmodel.bob_phase * 0.5).cos() * 0.016 * self.viewmodel.bob_blend;
            let bob_y = self.viewmodel.bob_phase.sin().abs() * 0.020 * self.viewmodel.bob_blend;

            // Vuruş yayında hafif içe (-X), aşağı (-Y) ve ileri (+Z) hamle
            let sw_x = -swing * 0.07;
            let sw_y = -swing * 0.05;
            let sw_z = swing * 0.06;

            // Sağ önkol + el (`SPECIES_VM_HAND`)
            lists[SPECIES_VM_HAND].push(FloraInstance {
                pos_scale: [
                    0.30 + bob_x + sw_x,
                    -0.28 + bob_y + sw_y,
                    0.50 + sw_z,
                    -(10.0 + 0.52),
                ],
                rot_color: [swing_rad, 1.0, 1.0, 1.0],
            });

            // Eldeki aktif 3B voksel alet, kütük, çubuk, ışık veya blok
            if let Some(item) = active_item {
                let sp = Self::item_voxel_species(item);
                let held_scale = match item {
                    ItemKind::WoodAxe
                    | ItemKind::StoneAxe
                    | ItemKind::WoodPickaxe
                    | ItemKind::StonePickaxe
                    | ItemKind::Stick => 0.44,
                    ItemKind::Log => 0.28,
                    _ => 0.26,
                };
                let rgb = Self::item_tint_rgb(item);
                lists[sp].push(FloraInstance {
                    pos_scale: [
                        0.30 + bob_x + sw_x * 1.15,
                        -0.21 + bob_y + sw_y * 1.15,
                        0.56 + sw_z * 1.25,
                        -(10.0 + held_scale),
                    ],
                    rot_color: [swing_rad, rgb[0], rgb[1], rgb[2]],
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mirugeng_voxel::DEFAULT_WORLD_SEED;

    #[test]
    fn test_world_drop_gravity_settle_and_magnetic_pickup_into_inventory() {
        let mut fx = WorldEffects::new();
        let mut inv = InventoryState::new();
        let seed = DEFAULT_WORLD_SEED;
        let gx = 16.0f64;
        let gz = -12.0f64;
        let ground_y = sample_landscape_height_m(gx as f32, gz as f32, seed) as f64;
        let before_logs = inv.counts[ItemKind::Log.index()];

        fx.spawn_drop(ItemKind::Log, 3, DVec3::new(gx, ground_y + 2.4, gz));
        assert_eq!(fx.drops.len(), 1);
        let initial_yaw = fx.drops[0].yaw;

        // Oyuncu uzaktayken yerçekimiyle `ground_y + 0.18` seviyesine inmeli ve dönmeli
        let far_player = DVec3::new(gx + 60.0, ground_y + 0.9, gz + 60.0);
        for _ in 0..80 {
            assert!(!fx.update(0.025, far_player, false, false, seed, &mut inv));
        }
        assert_eq!(fx.drops.len(), 1);
        let landed = fx.drops[0];
        let expected_y = sample_landscape_height_m(landed.pos.x as f32, landed.pos.z as f32, seed)
            as f64
            + DROP_GROUND_OFFSET;
        assert!(
            (landed.pos.y - expected_y).abs() < 0.05,
            "esya zemine (+0.18) inmis olmali: pos.y={} expected={}",
            landed.pos.y,
            expected_y
        );
        assert!(
            (landed.yaw - initial_yaw).abs() > 0.1,
            "yerdeki esya donuyor olmali"
        );

        // Oyuncu 2.2 m yakınına geldiğinde mıknatıslı çekimle envantere toplanmalı
        let near_player = DVec3::new(landed.pos.x + 2.2, expected_y + 0.5, landed.pos.z);
        let mut collected = false;
        for _ in 0..45 {
            if fx.update(0.025, near_player, true, false, seed, &mut inv) {
                collected = true;
            }
        }
        assert!(collected, "esya miknatis cekimiyle toplanmali");
        assert!(fx.drops.is_empty(), "toplanan esya listeden silinmeli");
        assert_eq!(inv.counts[ItemKind::Log.index()], before_logs + 3);
    }

    #[test]
    fn test_break_particles_spawn_and_expire() {
        let mut fx = WorldEffects::new();
        let mut inv = InventoryState::new();
        let seed = DEFAULT_WORLD_SEED;
        let origin = DVec3::new(0.0, 80.0, 0.0);

        fx.spawn_break_burst(origin, [0.42, 0.26, 0.14], 12);
        assert_eq!(fx.particles.len(), 12);
        for p in &fx.particles {
            assert!((0.45..=0.75).contains(&p.max_age));
        }

        for _ in 0..45 {
            fx.update(0.025, origin, false, false, seed, &mut inv);
        }
        assert!(
            fx.particles.is_empty(),
            "tum kirilma parcaciklari 0.75 sn sonunda silinmeli"
        );
    }

    #[test]
    fn test_viewmodel_swing_progress_and_flora_instances() {
        let mut fx = WorldEffects::new();
        let mut inv = InventoryState::new();
        let seed = DEFAULT_WORLD_SEED;
        let origin = DVec3::new(0.0, 80.0, 0.0);

        fx.trigger_swing();
        fx.update(SWING_DURATION * 0.25, origin, true, true, seed, &mut inv);
        fx.update(SWING_DURATION * 0.25, origin, true, true, seed, &mut inv);
        assert!(
            (fx.viewmodel.swing_t - 0.5).abs() < 0.02,
            "swing_t orta noktada ~0.5 olmali, gelen {}",
            fx.viewmodel.swing_t
        );
        assert!(
            fx.viewmodel.swing_arc() > 0.95,
            "swing_arc tepe noktasinda ~1.0 olmali"
        );

        let mut lists: [Vec<FloraInstance>; FLORA_SPECIES_COUNT] =
            std::array::from_fn(|_| Vec::new());
        fx.spawn_break_burst(origin, [0.6, 0.6, 0.6], 3);
        fx.spawn_drop(ItemKind::StonePickaxe, 1, origin);
        fx.append_flora_instances(DVec3::ZERO, Some(ItemKind::StoneAxe), true, &mut lists);
        assert_eq!(lists[SPECIES_VM_HAND].len(), 1);
        assert!(lists[SPECIES_VM_HAND][0].pos_scale[3] < -10.0);
        assert_eq!(lists[SPECIES_VM_AXE].len(), 1);
        assert!(lists[SPECIES_VM_AXE][0].pos_scale[3] < -10.0);
        assert_eq!(lists[SPECIES_VM_PICKAXE].len(), 1);
        assert_eq!(lists[SPECIES_PARTICLE_CUBE].len(), 3);

        // Süre sonunda sallanma sıfırlanmalı
        for _ in 0..15 {
            fx.update(0.025, origin, false, false, seed, &mut inv);
        }
        assert_eq!(fx.viewmodel.swing_t, 0.0);
        assert_eq!(fx.viewmodel.swing_arc(), 0.0);
    }
}
