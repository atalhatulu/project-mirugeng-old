//! 3B Minecraft tarzı fiziksel düşen eşyalar (`WorldDrop`), kırılma parçacıkları (`BreakParticle`)
//! ve 1. şahıs voksel el/kol + tutulan alet/eşya viewmodel sistemi (`ViewmodelState`, `WorldEffects`).

use std::f32::consts::PI;

use glam::{DVec3, Vec3};
use mirugeng_render::flora::{
    FloraInstance, FLORA_SPECIES_COUNT, SPECIES_PARTICLE_CUBE, SPECIES_VM_AXE,
    SPECIES_VM_COOKED_MEAT, SPECIES_VM_HAND, SPECIES_VM_IRON_INGOT, SPECIES_VM_IRON_ORE,
    SPECIES_VM_LOG, SPECIES_VM_PICKAXE, SPECIES_VM_RAW_MEAT, SPECIES_VM_STICK,
};
use mirugeng_voxel::sample_landscape_height_m;

use crate::inventory::{InventoryState, ItemKind};

pub const SWING_DURATION: f32 = 0.30;
pub const DROP_PICKUP_DELAY: f32 = 1.15;
const EQUIP_RAISE_DURATION: f32 = 0.20;
const DROP_GROUND_OFFSET: f64 = 0.18;
const DROP_MAGNET_RADIUS: f64 = 1.15;
const DROP_COLLECT_RADIUS: f64 = 0.68;
const DROP_MAX_AGE: f32 = 300.0;
const MAX_DROPS: usize = 128;
const MAX_PARTICLES: usize = 512;

/// Kamera uzayı viewmodeli için 3 eksenli Euler açılarını (`[-PI, +PI]`) IEEE-754 normal `f32` içine paketler.
/// `shaders/flora.vert` içindeki `(packed & 0xF0000000u) == 0x20000000u` çözücüsü ile birebir eşleşir.
#[inline]
pub fn pack_vm_euler(pitch: f32, yaw: f32, roll: f32) -> f32 {
    let q = |a: f32, max_v: u32| -> u32 {
        let norm = (a.clamp(-PI, PI) / PI) * 0.5 + 0.5;
        (norm * max_v as f32).round().clamp(0.0, max_v as f32) as u32
    };
    let pq = q(pitch, 1023);
    let yq = q(yaw, 1023);
    let rq = q(roll, 255);
    f32::from_bits(0x2000_0000u32 | pq | (yq << 10) | (rq << 20))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SwingStyle {
    #[default]
    ToolChop,
    BarePunch,
    PlaceBlock,
}

/// 3 fazlı ağırlıklı vuruş eğrisi: `(hazırlık_çekme, ana_vuruş_yayı, darbe_tepmesi)`.
#[inline]
pub fn swing_phases(t: f32) -> (f32, f32, f32) {
    let t = t.clamp(0.0, 1.0);
    let windup = if t < 0.22 {
        (t / 0.22 * PI).sin()
    } else {
        0.0
    };
    let strike = if t < 0.20 {
        0.0
    } else if t < 0.54 {
        let u = (t - 0.20) / 0.34;
        // Hızlı ivmelenen kesme inişi (ease-out quad)
        1.0 - (1.0 - u) * (1.0 - u)
    } else {
        let u = (t - 0.54) / 0.46;
        (1.0 - u) * (1.0 - u)
    };
    let recoil = if (0.50..0.82).contains(&t) {
        let u = (t - 0.50) / 0.32;
        (u * PI).sin() * (1.0 - u)
    } else {
        0.0
    };
    (windup, strike, recoil)
}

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
    pub tumble: f32,
    pub tumble_vel: f32,
    pub roll: f32,
    pub age: f32,
    pub max_age: f32,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ViewmodelState {
    /// `0.0` = boşta, `trigger_swing()` ile `0.0 -> 1.0` arası `SWING_DURATION` boyunca ilerler.
    pub swing_t: f32,
    swing_active: bool,
    pub swing_style: SwingStyle,
    pub bob_phase: f32,
    bob_blend: f32,
    pub sway_x: f32,
    pub sway_y: f32,
    pub equip_t: f32,
    pub last_item: Option<ItemKind>,
    pub idle_time: f32,
    pub sprint_blend: f32,
}

impl ViewmodelState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn clear(&mut self) {
        self.swing_t = 0.0;
        self.swing_active = false;
        self.swing_style = SwingStyle::ToolChop;
        self.bob_phase = 0.0;
        self.bob_blend = 0.0;
        self.sway_x = 0.0;
        self.sway_y = 0.0;
        self.equip_t = 1.0;
        self.last_item = None;
        self.idle_time = 0.0;
        self.sprint_blend = 0.0;
    }

    pub fn trigger_swing(&mut self) {
        self.trigger_swing_styled(SwingStyle::ToolChop);
    }

    pub fn trigger_swing_styled(&mut self, style: SwingStyle) {
        self.swing_active = true;
        self.swing_t = 0.0;
        self.swing_style = style;
    }

    pub fn add_sway(&mut self, dx: f32, dy: f32) {
        self.sway_x = (self.sway_x - dx * 0.00075).clamp(-0.045, 0.045);
        self.sway_y = (self.sway_y + dy * 0.00065).clamp(-0.040, 0.040);
    }

    pub fn notify_active_item(&mut self, active_item: Option<ItemKind>) {
        if active_item != self.last_item {
            self.last_item = active_item;
            self.equip_t = 0.0;
        }
    }

    pub fn update(&mut self, dt: f32, moving: bool, sprinting: bool) {
        let dt = dt.clamp(0.0, 0.1);
        self.idle_time = (self.idle_time + dt) % (200.0 * PI);
        if self.swing_active {
            let speed_mul = match self.swing_style {
                SwingStyle::PlaceBlock => 1.35,
                SwingStyle::BarePunch => 1.15,
                SwingStyle::ToolChop => 1.0,
            };
            self.swing_t += (dt / SWING_DURATION) * speed_mul;
            if self.swing_t >= 1.0 {
                self.swing_t = 0.0;
                self.swing_active = false;
            }
        }
        if self.equip_t < 1.0 {
            self.equip_t = (self.equip_t + dt / EQUIP_RAISE_DURATION).min(1.0);
        }
        if moving {
            let speed = if sprinting { 11.8 } else { 8.6 };
            self.bob_phase = (self.bob_phase + dt * speed) % (4.0 * PI);
            self.bob_blend = (self.bob_blend + dt * 6.5).min(1.0);
        } else {
            self.bob_blend = (self.bob_blend - dt * 5.5).max(0.0);
        }
        let target_sprint = if moving && sprinting { 1.0 } else { 0.0 };
        self.sprint_blend += (target_sprint - self.sprint_blend) * (dt * 9.0).min(1.0);
        let sway_damp = (-dt * 11.5).exp();
        self.sway_x *= sway_damp;
        self.sway_y *= sway_damp;
        if self.sway_x.abs() < 1e-4 {
            self.sway_x = 0.0;
        }
        if self.sway_y.abs() < 1e-4 {
            self.sway_y = 0.0;
        }
    }

    /// Sallanma animasyonunun ana vuruş eğrisi (`0.0 .. 1.0`).
    #[cfg(test)]
    #[inline]
    pub fn swing_arc(&self) -> f32 {
        if self.swing_active {
            swing_phases(self.swing_t).1
        } else {
            0.0
        }
    }

    #[inline]
    pub fn is_animating(&self) -> bool {
        self.swing_active
            || self.bob_blend > 0.001
            || self.equip_t < 0.999
            || self.sway_x.abs() > 0.0005
            || self.sway_y.abs() > 0.0005
            || self.sprint_blend > 0.001
    }
}

pub struct WorldEffects {
    pub drops: Vec<WorldDrop>,
    pub particles: Vec<BreakParticle>,
    pub viewmodel: ViewmodelState,
    /// Sağ tıkla Half-Life tarzı havada taşınan `WorldDrop` indeksi.
    pub grabbed_drop: Option<usize>,
    pub grab_dist: f32,
    /// Çoklu vuruş kırılma ilerlemesi (`(hedef_hucre, yapilan_vurus)`).
    pub break_target: Option<([i32; 3], u8)>,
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
            grabbed_drop: None,
            grab_dist: 2.25,
            break_target: None,
            rng_state: 0x9E37_79B9_7F4A_7C15,
        }
    }

    pub fn clear(&mut self) {
        self.drops.clear();
        self.particles.clear();
        self.viewmodel.clear();
        self.grabbed_drop = None;
        self.break_target = None;
    }

    /// Çoklu vuruş kırılma sayacı: aynı bloğa/hücreye `hits_needed` kez vurulunca `true` döndürür.
    pub fn record_break_hit(&mut self, key: [i32; 3], hits_needed: u8) -> (u8, bool) {
        let needed = hits_needed.max(1);
        let next = match self.break_target {
            Some((prev_k, hits)) if prev_k == key => hits.saturating_add(1),
            _ => 1,
        };
        if next >= needed {
            self.break_target = None;
            (needed, true)
        } else {
            self.break_target = Some((key, next));
            (next, false)
        }
    }

    pub fn is_holding_grab(&self) -> bool {
        self.grabbed_drop.is_some_and(|i| i < self.drops.len())
    }

    pub fn grabbed_item_kind(&self) -> Option<ItemKind> {
        self.grabbed_drop.and_then(|i| self.drops.get(i)).map(|d| d.kind)
    }

    pub fn grab_drop(&mut self, idx: usize) -> Option<ItemKind> {
        let d = self.drops.get_mut(idx)?;
        d.pickup_delay = 1.2;
        d.age = 0.0;
        self.grabbed_drop = Some(idx);
        Some(d.kind)
    }

    /// Taşınan cismi mevcut hızıyla nazikçe bırakır.
    pub fn release_grab(&mut self) -> Option<ItemKind> {
        let idx = self.grabbed_drop.take()?;
        let d = self.drops.get_mut(idx)?;
        d.pickup_delay = 0.9;
        d.age = 0.0;
        Some(d.kind)
    }

    /// Taşınan cismi bakış yönünde fiziksel olarak fırlatır (Half-Life Gravity Gun fırlatması!).
    pub fn throw_grab(&mut self, dir: Vec3, speed: f32) -> Option<ItemKind> {
        let idx = self.grabbed_drop.take()?;
        let d = self.drops.get_mut(idx)?;
        let fwd = dir.normalize_or_zero();
        d.vel = fwd * speed + Vec3::new(0.0, 2.6, 0.0);
        d.pickup_delay = 1.25;
        d.age = 0.0;
        Some(d.kind)
    }

    /// Sağ tıkla tutulan eşyayı kamera önünde yay-sönüm (spring-damper) fiziğiyle taşır.
    pub fn update_grab(&mut self, dt: f32, eye: DVec3, fwd: Vec3, seed: u64) {
        let Some(idx) = self.grabbed_drop else {
            return;
        };
        let Some(d) = self.drops.get_mut(idx) else {
            self.grabbed_drop = None;
            return;
        };
        let dt = dt.clamp(0.0, 0.08);
        let mut target = eye + fwd.as_dvec3() * self.grab_dist as f64 + DVec3::new(0.0, -0.18, 0.0);
        let min_y = sample_landscape_height_m(target.x as f32, target.z as f32, seed) as f64 + 0.28;
        if target.y < min_y {
            target.y = min_y;
        }
        let delta = (target - d.pos).as_vec3();
        let damp = (1.0 - 10.5 * dt).max(0.0);
        d.vel = d.vel * damp + delta * (24.0 * dt);
        if d.vel.length_squared() > 22.0 * 22.0 {
            d.vel = d.vel.normalize() * 22.0;
        }
        d.pos += d.vel.as_dvec3() * dt as f64;
        d.yaw = (d.yaw + dt * 0.9) % (2.0 * PI);
        d.age = 0.0;
        d.pickup_delay = 1.0;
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

    pub fn trigger_swing_styled(&mut self, style: SwingStyle) {
        self.viewmodel.trigger_swing_styled(style);
    }

    /// Aktif düşen eşya, parçacık veya viewmodel animasyonu varsa `true` döndürür.
    #[inline]
    /// Oyuncu görüş ışınına denk gelen yerdeki en yakın düşmüş eşyayı (`idx, dist, pos`) döndürür.
    pub fn raycast_drop(
        &self,
        origin: DVec3,
        dir: Vec3,
        max_dist: f32,
    ) -> Option<(usize, f32, DVec3)> {
        let d = dir.normalize_or_zero().as_dvec3();
        if d.length_squared() < 1e-12 || max_dist <= 0.0 {
            return None;
        }
        let max_d = max_dist as f64;
        let radius = 0.28f64;
        let mut best: Option<(usize, f32, DVec3)> = None;
        for (idx, drop) in self.drops.iter().enumerate() {
            let oc = origin - drop.pos;
            let b = oc.dot(d);
            let c = oc.length_squared() - radius * radius;
            let disc = b * b - c;
            if disc < 0.0 {
                continue;
            }
            let t = (-b - disc.sqrt()).max(0.0);
            if t <= max_d && (-b + disc.sqrt()) >= 0.0 {
                let dist = t as f32;
                if best.map_or(true, |(_, bd, _)| dist < bd) {
                    best = Some((idx, dist, drop.pos));
                }
            }
        }
        best
    }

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
            self.grabbed_drop = match self.grabbed_drop {
                Some(0) | None => None,
                Some(i) => Some(i - 1),
            };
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

    /// Kırılan/kesilen noktadan 3B takla atan, seken, iri+ince mikro-voksel parçacık patlaması üretir (`0.85..1.45 sn`).
    pub fn spawn_break_burst(&mut self, pos: DVec3, rgb: [f32; 3], count: usize) {
        for i in 0..count {
            if self.particles.len() >= MAX_PARTICLES {
                self.particles.swap_remove(0);
            }
            let ox = self.rand_range(-0.28, 0.28) as f64;
            let oy = self.rand_range(-0.12, 0.30) as f64;
            let oz = self.rand_range(-0.28, 0.28) as f64;
            let vx = self.rand_range(-3.1, 3.1);
            let vy = self.rand_range(2.2, 5.2);
            let vz = self.rand_range(-3.1, 3.1);
            let jitter = self.rand_range(0.80, 1.18);
            let c = [
                (rgb[0] * jitter).clamp(0.0, 1.0),
                (rgb[1] * jitter).clamp(0.0, 1.0),
                (rgb[2] * jitter).clamp(0.0, 1.0),
            ];
            // İnce mikro-voksel kıymıkları (~3..6 cm) — kamerayı kapatan dev küpler yok!
            let scale = if i % 3 == 0 {
                self.rand_range(0.24, 0.38)
            } else {
                self.rand_range(0.14, 0.24)
            };
            let yaw = self.rand_range(0.0, 2.0 * PI);
            let tumble = self.rand_range(0.0, PI);
            let tumble_vel = self.rand_range(4.5, 10.5);
            let roll = self.rand_range(-PI, PI);
            let max_age = self.rand_range(0.85, 1.45);
            self.particles.push(BreakParticle {
                pos: pos + DVec3::new(ox, oy, oz),
                vel: Vec3::new(vx, vy, vz),
                rgb: c,
                scale,
                yaw,
                tumble,
                tumble_vel,
                roll,
                age: 0.0,
                max_age,
            });
        }
    }

    /// Zemin (çimen+toprak) ve ağaç (kabuk+iç odun / yaprak) için iki katmanlı zengin parçalanma üretir.
    pub fn spawn_layered_burst(
        &mut self,
        pos: DVec3,
        primary_rgb: [f32; 3],
        secondary_rgb: [f32; 3],
        count: usize,
    ) {
        let half = (count / 2).max(1);
        self.spawn_break_burst(pos, primary_rgb, half);
        self.spawn_break_burst(pos, secondary_rgb, count.saturating_sub(half).max(1));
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
        self.viewmodel.notify_active_item(inventory.active_item());
        self.viewmodel.update(dt, moving, sprinting);

        // 1. Kırılma parçacıkları (3B takla + zemin sekmesi)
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
            p.yaw = (p.yaw + dt * 4.2) % (2.0 * PI);
            let ground_y =
                sample_landscape_height_m(p.pos.x as f32, p.pos.z as f32, seed) as f64 + 0.06;
            if p.pos.y < ground_y {
                p.pos.y = ground_y;
                if p.vel.y < -0.6 {
                    p.vel.y = -p.vel.y * 0.36;
                    p.tumble = (p.tumble + dt * p.tumble_vel * 0.5) % PI;
                } else {
                    p.vel.y = 0.0;
                }
                p.vel.x *= 0.72;
                p.vel.z *= 0.72;
            } else {
                p.tumble = (p.tumble + dt * p.tumble_vel) % PI;
                p.roll = (p.roll + dt * 3.5) % (2.0 * PI);
            }
            p_idx += 1;
        }

        // 2. Fiziksel düşen eşyalar: yerçekimi (-14.0), zemine yerleşme (+0.18), yavaş 360° dönme, toplama
        let mut collected_any = false;
        let mut d_idx = 0;
        while d_idx < self.drops.len() {
            if self.grabbed_drop == Some(d_idx) {
                d_idx += 1;
                continue;
            }
            let d = &mut self.drops[d_idx];
            d.age += dt;
            if d.age >= DROP_MAX_AGE {
                let last = self.drops.len() - 1;
                self.drops.swap_remove(d_idx);
                if self.grabbed_drop == Some(last) {
                    self.grabbed_drop = Some(d_idx);
                }
                continue;
            }
            d.yaw = (d.yaw + dt * 1.35) % (2.0 * PI);

            let to_player = player_center - d.pos;
            let dist = to_player.length();

            if d.age >= d.pickup_delay && dist <= DROP_COLLECT_RADIUS {
                inventory.add_item(d.kind, d.count);
                inventory.set_toast(format!("+{} {}", d.count, d.kind.short_label()));
                collected_any = true;
                let last = self.drops.len() - 1;
                self.drops.swap_remove(d_idx);
                if self.grabbed_drop == Some(last) {
                    self.grabbed_drop = Some(d_idx);
                }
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

        // 3. Yerdeki yakın aynı tür düşen eşyaları Minecraft tarzı tek yığında birleştir (< 1.45 m)
        let mut i = 0usize;
        while i < self.drops.len() {
            if self.grabbed_drop == Some(i) || self.drops[i].age < 0.35 {
                i += 1;
                continue;
            }
            let mut j = i + 1;
            while j < self.drops.len() {
                if self.grabbed_drop == Some(j)
                    || self.drops[j].age < 0.35
                    || self.drops[j].kind != self.drops[i].kind
                {
                    j += 1;
                    continue;
                }
                let dist2 = (self.drops[i].pos - self.drops[j].pos).length_squared();
                if dist2 <= 1.45 * 1.45 {
                    let add_cnt = self.drops[j].count;
                    let mid = (self.drops[i].pos + self.drops[j].pos) * 0.5;
                    self.drops[i].count = self.drops[i].count.saturating_add(add_cnt);
                    self.drops[i].pos = mid;
                    self.drops[i].age = self.drops[i].age.min(self.drops[j].age);
                    let last = self.drops.len() - 1;
                    self.drops.swap_remove(j);
                    if self.grabbed_drop == Some(last) {
                        self.grabbed_drop = Some(j);
                    }
                    continue;
                }
                j += 1;
            }
            i += 1;
        }

        collected_any
    }

    #[inline]
    fn item_voxel_species(kind: ItemKind) -> usize {
        match kind {
            ItemKind::Log => SPECIES_VM_LOG,
            ItemKind::Stick => SPECIES_VM_STICK,
            ItemKind::WoodAxe | ItemKind::StoneAxe | ItemKind::IronAxe => SPECIES_VM_AXE,
            ItemKind::WoodPickaxe | ItemKind::StonePickaxe | ItemKind::IronPickaxe => {
                SPECIES_VM_PICKAXE
            }
            ItemKind::RawMeat => SPECIES_VM_RAW_MEAT,
            ItemKind::CookedMeat => SPECIES_VM_COOKED_MEAT,
            ItemKind::IronOre => SPECIES_VM_IRON_ORE,
            ItemKind::IronIngot => SPECIES_VM_IRON_INGOT,
            _ => kind.species_idx(),
        }
    }

    #[inline]
    fn item_tint_rgb(kind: ItemKind) -> [f32; 3] {
        match kind {
            ItemKind::Log
            | ItemKind::Stick
            | ItemKind::RawMeat
            | ItemKind::CookedMeat
            | ItemKind::IronOre
            | ItemKind::IronIngot => [1.0, 1.0, 1.0],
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
        // 1. Kırılma parçacıkları (`SPECIES_PARTICLE_CUBE`, 3B taklalı ve son %30'da küçülerek kaybolan)
        for p in &self.particles {
            let t = (p.age / p.max_age).clamp(0.0, 1.0);
            let shrink = if t < 0.70 {
                1.0
            } else {
                ((1.0 - t) / 0.30).clamp(0.15, 1.0)
            };
            let packed = crate::tree_harvest::pack_world_tilt(p.yaw, p.tumble, p.roll);
            lists[SPECIES_PARTICLE_CUBE].push(FloraInstance {
                pos_scale: [
                    (p.pos.x - anchor.x) as f32,
                    (p.pos.y - anchor.y) as f32,
                    (p.pos.z - anchor.z) as f32,
                    p.scale * shrink,
                ],
                rot_color: [packed, p.rgb[0], p.rgb[1], p.rgb[2]],
            });
        }

        // 2. Fiziksel düşen 3B eşyalar (dönen + sinüs salınımlı mini voksel modeller)
        for d in &self.drops {
            let sp = Self::item_voxel_species(d.kind);
            let bob = 0.07 * (d.age * 3.8).sin();
            let drop_scale = match d.kind {
                ItemKind::WoodAxe
                | ItemKind::StoneAxe
                | ItemKind::IronAxe
                | ItemKind::WoodPickaxe
                | ItemKind::StonePickaxe
                | ItemKind::IronPickaxe
                | ItemKind::Stick => 0.36,
                ItemKind::RawMeat
                | ItemKind::CookedMeat
                | ItemKind::IronOre
                | ItemKind::IronIngot => 0.44,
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
        //    ve `pack_vm_euler(pitch, yaw, roll)` 3 eksenli dönüşü etkinleştirir.
        if show_viewmodel {
            let (windup, strike, recoil) = if self.viewmodel.swing_active {
                swing_phases(self.viewmodel.swing_t)
            } else {
                (0.0, 0.0, 0.0)
            };
            let bob_x = (self.viewmodel.bob_phase * 0.5).cos() * 0.018 * self.viewmodel.bob_blend;
            let bob_y = self.viewmodel.bob_phase.sin().abs() * 0.022 * self.viewmodel.bob_blend;
            let breath_y = (self.viewmodel.idle_time * 1.9).sin() * 0.004;
            let eq = 1.0 - self.viewmodel.equip_t;
            let equip_drop_y = -(eq * eq) * 0.24;
            let equip_pitch = -eq * 0.55;
            let spr = self.viewmodel.sprint_blend;

            let sx = self.viewmodel.sway_x;
            let sy = self.viewmodel.sway_y;

            let is_tool = matches!(
                active_item,
                Some(
                    ItemKind::WoodAxe
                        | ItemKind::StoneAxe
                        | ItemKind::IronAxe
                        | ItemKind::WoodPickaxe
                        | ItemKind::StonePickaxe
                        | ItemKind::IronPickaxe
                        | ItemKind::Stick
                        | ItemKind::RawMeat
                        | ItemKind::CookedMeat
                        | ItemKind::IronOre
                        | ItemKind::IronIngot
                )
            );
            let is_torch_or_lamp = matches!(
                active_item,
                Some(ItemKind::Torch | ItemKind::Lantern | ItemKind::Campfire)
            );
            let is_cube_or_log = active_item.is_some() && !is_tool && !is_torch_or_lamp;

            // 3 fazlı vuruş eğrisinden konum + 3 eksen açı türetimi
            let (sw_x, sw_y, sw_z, sw_p, sw_y_ang, sw_r) = match self.viewmodel.swing_style {
                SwingStyle::ToolChop => (
                    -strike * 0.14 + windup * 0.04,
                    -strike * 0.10 + windup * 0.05 + recoil * 0.02,
                    strike * 0.08 - windup * 0.04,
                    strike * 1.05 - windup * 0.36 + recoil * 0.12,
                    -strike * 0.52 + windup * 0.18,
                    strike * 0.68 - windup * 0.22,
                ),
                SwingStyle::BarePunch => (
                    -strike * 0.11 + windup * 0.03,
                    strike * 0.02 - windup * 0.03,
                    strike * 0.16 - windup * 0.05,
                    strike * 0.55 - windup * 0.20,
                    -strike * 0.35 + windup * 0.14,
                    strike * 0.28,
                ),
                SwingStyle::PlaceBlock => (
                    -strike * 0.05,
                    -strike * 0.06,
                    strike * 0.08,
                    strike * 0.42,
                    -strike * 0.15,
                    strike * 0.12,
                ),
            };

            if is_tool {
                let item = active_item.unwrap();
                let sp = Self::item_voxel_species(item);
                let rgb = Self::item_tint_rgb(item);
                // Tutulan alet (balta / kazma / çubuk) + kavrayan el
                let tool_pitch = -0.18 + equip_pitch + sw_p + spr * 0.28 + sy * 2.2;
                let tool_yaw = -0.26 + sw_y_ang - spr * 0.24 - sx * 2.2;
                let tool_roll = -0.14 + sw_r + spr * 0.32;
                let hand_euler = pack_vm_euler(
                    -0.16 + equip_pitch + sw_p * 0.85 + spr * 0.22 + sy * 1.8,
                    -0.42 + sw_y_ang * 0.85 - spr * 0.20 - sx * 1.8,
                    0.18 + sw_r * 0.70 + spr * 0.26,
                );
                let tool_euler = pack_vm_euler(tool_pitch, tool_yaw, tool_roll);
                let tx = 0.32 + bob_x + sx + sw_x - spr * 0.06;
                let ty = -0.24 + bob_y + breath_y + sy + equip_drop_y + sw_y - spr * 0.04;
                let tz = 0.54 + sw_z;

                lists[SPECIES_VM_HAND].push(FloraInstance {
                    pos_scale: [tx + 0.02, ty - 0.06, tz - 0.11, -(10.0 + 0.50)],
                    rot_color: [hand_euler, 1.0, 1.0, 1.0],
                });
                lists[sp].push(FloraInstance {
                    pos_scale: [tx - 0.01, ty + 0.02, tz + 0.04, -(10.0 + 0.46)],
                    rot_color: [tool_euler, rgb[0], rgb[1], rgb[2]],
                });
            } else if is_cube_or_log {
                let item = active_item.unwrap();
                let sp = Self::item_voxel_species(item);
                let rgb = Self::item_tint_rgb(item);
                // İzometrik 38° blok tutuşu -> 3 yüzü net görünür!
                let block_euler = pack_vm_euler(
                    0.26 + equip_pitch + sw_p * 0.65 + sy * 1.6,
                    0.66 + sw_y_ang * 0.55 - sx * 1.6,
                    -0.08 + sw_r * 0.45,
                );
                let hand_euler = pack_vm_euler(
                    -0.18 + equip_pitch + sw_p * 0.70 + sy * 1.5,
                    -0.40 + sw_y_ang * 0.65 - sx * 1.5,
                    0.22 + sw_r * 0.45,
                );
                let bx = 0.31 + bob_x + sx + sw_x * 0.75 - spr * 0.04;
                let by = -0.24 + bob_y + breath_y + sy + equip_drop_y + sw_y * 0.75;
                let bz = 0.56 + sw_z * 0.85;
                lists[SPECIES_VM_HAND].push(FloraInstance {
                    pos_scale: [bx + 0.03, by - 0.08, bz - 0.14, -(10.0 + 0.46)],
                    rot_color: [hand_euler, 1.0, 1.0, 1.0],
                });
                lists[sp].push(FloraInstance {
                    pos_scale: [bx, by - 0.01, bz + 0.02, -(10.0 + 0.25)],
                    rot_color: [block_euler, rgb[0], rgb[1], rgb[2]],
                });
            } else if is_torch_or_lamp {
                let item = active_item.unwrap();
                let sp = Self::item_voxel_species(item);
                let rgb = Self::item_tint_rgb(item);
                let prop_euler = pack_vm_euler(
                    -0.12 + equip_pitch + sw_p * 0.55 + sy * 1.4,
                    -0.18 + sw_y_ang * 0.45 - sx * 1.4,
                    -0.06 + sw_r * 0.35,
                );
                let hand_euler = pack_vm_euler(
                    -0.20 + equip_pitch + sw_p * 0.60,
                    -0.38 + sw_y_ang * 0.50,
                    0.20,
                );
                let px = 0.31 + bob_x + sx + sw_x * 0.7;
                let py = -0.25 + bob_y + breath_y + sy + equip_drop_y + sw_y * 0.7;
                let pz = 0.55 + sw_z * 0.7;
                lists[SPECIES_VM_HAND].push(FloraInstance {
                    pos_scale: [px + 0.02, py - 0.07, pz - 0.11, -(10.0 + 0.46)],
                    rot_color: [hand_euler, 1.0, 1.0, 1.0],
                });
                lists[sp].push(FloraInstance {
                    pos_scale: [px, py - 0.02, pz + 0.03, -(10.0 + 0.28)],
                    rot_color: [prop_euler, rgb[0], rgb[1], rgb[2]],
                });
            } else {
                // Boş el / yumruk duruşu: sağ alttan açılı giren önkol + el
                let hand_euler = pack_vm_euler(
                    -0.16 + equip_pitch + sw_p + spr * 0.18 + sy * 1.8,
                    -0.34 + sw_y_ang - spr * 0.16 - sx * 1.8,
                    0.24 + sw_r + spr * 0.22,
                );
                lists[SPECIES_VM_HAND].push(FloraInstance {
                    pos_scale: [
                        0.29 + bob_x + sx + sw_x - spr * 0.04,
                        -0.27 + bob_y + breath_y + sy + equip_drop_y + sw_y,
                        0.48 + sw_z,
                        -(10.0 + 0.54),
                    ],
                    rot_color: [hand_euler, 1.0, 1.0, 1.0],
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

        // Oyuncu 2.2 m uzaktayken eşya yerde kalmalı, hemen envantere çekilmemeli
        let mid_player = DVec3::new(landed.pos.x + 2.2, expected_y + 0.5, landed.pos.z);
        for _ in 0..10 {
            assert!(!fx.update(0.025, mid_player, true, false, seed, &mut inv));
        }
        assert_eq!(fx.drops.len(), 1);

        // Oyuncu 0.95 m yakınına (üstüne) yürüdüğünde envantere toplanmalı
        let near_player = DVec3::new(landed.pos.x + 0.95, expected_y + 0.4, landed.pos.z);
        let mut collected = false;
        for _ in 0..45 {
            if fx.update(0.025, near_player, true, false, seed, &mut inv) {
                collected = true;
            }
        }
        assert!(collected, "esya uzerine yuruyunce toplanmali");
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
            assert!((0.85..=1.45).contains(&p.max_age));
        }

        for _ in 0..70 {
            fx.update(0.025, origin, false, false, seed, &mut inv);
        }
        assert!(
            fx.particles.is_empty(),
            "tum kirilma parcaciklari 1.45 sn sonunda silinmeli"
        );
    }

    #[test]
    fn test_grab_carry_and_throw_drop() {
        let mut fx = WorldEffects::new();
        let mut inv = InventoryState::new();
        let seed = DEFAULT_WORLD_SEED;
        let eye = DVec3::new(0.0, 80.0, 0.0);
        fx.spawn_drop(ItemKind::Log, 1, DVec3::new(0.0, 79.0, 2.0));
        assert!(fx.grab_drop(0).is_some());
        assert!(fx.is_holding_grab());

        // Taşırken kamera önündeki hedefe yaylanarak yaklaşmalı ve envantere çekilmemeli
        for _ in 0..25 {
            fx.update_grab(0.025, eye, Vec3::Z, seed);
            assert!(!fx.update(0.025, eye, false, false, seed, &mut inv));
        }
        assert_eq!(fx.drops.len(), 1);
        assert!(fx.drops[0].pos.z > 1.8);

        // Sol tıkla fırlatınca güçlü ileri hız kazanmalı
        assert_eq!(fx.throw_grab(Vec3::Z, 13.5), Some(ItemKind::Log));
        assert!(!fx.is_holding_grab());
        assert!(fx.drops[0].vel.z > 12.0);
        assert!(fx.drops[0].vel.y > 2.0);
    }

    #[test]
    fn test_nearby_same_kind_drops_merge_into_stack() {
        let mut fx = WorldEffects::new();
        let mut inv = InventoryState::new();
        let seed = DEFAULT_WORLD_SEED;
        let far_player = DVec3::new(80.0, 90.0, 80.0);
        fx.spawn_drop(ItemKind::Log, 1, DVec3::new(0.0, 80.0, 0.0));
        fx.spawn_drop(ItemKind::Log, 2, DVec3::new(0.6, 80.0, 0.2));
        fx.spawn_drop(ItemKind::Stick, 1, DVec3::new(0.3, 80.0, 0.0));
        for _ in 0..25 {
            fx.update(0.025, far_player, false, false, seed, &mut inv);
        }
        let log_drops: Vec<_> = fx.drops.iter().filter(|d| d.kind == ItemKind::Log).collect();
        let stick_drops: Vec<_> = fx.drops.iter().filter(|d| d.kind == ItemKind::Stick).collect();
        assert_eq!(log_drops.len(), 1, "yakin ayni tur esyalar birlesmeli");
        assert_eq!(log_drops[0].count, 3);
        assert_eq!(stick_drops.len(), 1, "farkli tur esya birlesmemeli");
    }

    #[test]
    fn test_viewmodel_swing_progress_and_flora_instances() {
        let mut fx = WorldEffects::new();
        let mut inv = InventoryState::new();
        let seed = DEFAULT_WORLD_SEED;
        let origin = DVec3::new(0.0, 80.0, 0.0);

        fx.trigger_swing();
        fx.update(SWING_DURATION * 0.20, origin, true, true, seed, &mut inv);
        fx.update(SWING_DURATION * 0.20, origin, true, true, seed, &mut inv);
        assert!(
            (fx.viewmodel.swing_t - 0.40).abs() < 0.02,
            "swing_t darbe fazinda ~0.40 olmali, gelen {}",
            fx.viewmodel.swing_t
        );
        assert!(
            fx.viewmodel.swing_arc() > 0.70,
            "swing_arc darbe aninda yuksek olmali"
        );
        // 3 faz ve Euler paketleme doğrulaması
        let (wu, st, rc) = swing_phases(0.11);
        assert!(wu > 0.8 && st == 0.0 && rc == 0.0);
        let packed = pack_vm_euler(-0.22, 0.66, -0.14);
        assert!(packed.is_finite());
        assert_eq!(packed.to_bits() & 0xF000_0000, 0x2000_0000);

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

        // Süre sonunda sallanma ve equip_t sıfırlanmalı/tamamlanmalı
        for _ in 0..25 {
            fx.update(0.025, origin, false, false, seed, &mut inv);
        }
        assert_eq!(fx.viewmodel.swing_t, 0.0);
        assert_eq!(fx.viewmodel.swing_arc(), 0.0);
        assert!((fx.viewmodel.equip_t - 1.0).abs() < 1e-4);
    }
}
