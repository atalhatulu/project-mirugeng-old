//! Yaşayan Mikro-Voksel Canlılar Sistemi (Tavşan, Tilki, Geyik, Ördek, Kelebek).
//!
//! CPU tarafında hafif yapay zeka (gezinme, duraksama, oyuncudan ürküp kaçma, arazi/su hizalaması)
//! çalıştırır; uzuv ve kanat animasyonları `shaders/flora.vert` üzerinde sıfır CPU yüküyle işlenir.

use glam::{DVec3, Vec2, Vec3};
use mirugeng_render::flora::{
    FloraInstance, FLORA_SPECIES_COUNT, SPECIES_BUTTERFLY, SPECIES_DEER, SPECIES_DUCK,
    SPECIES_FOX, SPECIES_RABBIT,
};
use mirugeng_voxel::biome_gen::{classify_biome, BiomeId};
use mirugeng_voxel::terrain_noise::sample_local_water_y_m;
use mirugeng_voxel::{
    is_water_test_scene, sample_landscape_height_m, sample_planet_climate, MICRO_VOXEL_M,
};

#[inline]
fn quantize_ground_y(h: f64) -> f64 {
    let step = MICRO_VOXEL_M as f64;
    (h / step).floor() * step
}

#[inline]
fn biome_allows_creature(biome: BiomeId, kind: CreatureKind) -> bool {
    match biome {
        BiomeId::Volcanic => false,
        BiomeId::Desert | BiomeId::Badlands => matches!(kind, CreatureKind::Fox | CreatureKind::Rabbit),
        BiomeId::Tundra => !matches!(kind, CreatureKind::Butterfly),
        _ => true,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CreatureKind {
    Butterfly,
    Rabbit,
    Fox,
    Duck,
    Deer,
}

impl CreatureKind {
    pub const fn species_idx(self) -> usize {
        match self {
            Self::Butterfly => SPECIES_BUTTERFLY,
            Self::Rabbit => SPECIES_RABBIT,
            Self::Fox => SPECIES_FOX,
            Self::Duck => SPECIES_DUCK,
            Self::Deer => SPECIES_DEER,
        }
    }

    pub const fn is_aquatic(self) -> bool {
        matches!(self, Self::Duck)
    }

    pub const fn is_flying(self) -> bool {
        matches!(self, Self::Butterfly)
    }

    pub const fn is_predator(self) -> bool {
        matches!(self, Self::Fox)
    }

    pub const fn attack_damage(self) -> f32 {
        match self {
            Self::Fox => 12.0,
            _ => 0.0,
        }
    }

    const fn aggro_radius(self, is_night: bool) -> f64 {
        match self {
            Self::Fox => {
                if is_night {
                    12.5
                } else {
                    5.5
                }
            }
            _ => 0.0,
        }
    }

    const fn base_speed(self) -> f32 {
        match self {
            Self::Butterfly => 1.35,
            Self::Rabbit => 1.55,
            Self::Fox => 2.15,
            Self::Duck => 0.85,
            Self::Deer => 1.90,
        }
    }

    const fn flee_radius(self) -> f64 {
        match self {
            Self::Butterfly => 2.4,
            Self::Rabbit => 5.5,
            Self::Fox => 4.8,
            Self::Duck => 4.2,
            Self::Deer => 7.5,
        }
    }

    pub const fn max_hp(self) -> u8 {
        match self {
            Self::Butterfly => 1,
            Self::Rabbit => 3,
            Self::Duck => 3,
            Self::Fox => 5,
            Self::Deer => 6,
        }
    }

    pub const fn label_tr(self) -> &'static str {
        match self {
            Self::Butterfly => "KELEBEK",
            Self::Rabbit => "TAVSAN",
            Self::Fox => "TILKI",
            Self::Duck => "ORDEK",
            Self::Deer => "GEYIK",
        }
    }

    pub const fn hit_radius(self) -> f64 {
        match self {
            Self::Butterfly => 0.45,
            Self::Rabbit => 0.55,
            Self::Duck => 0.55,
            Self::Fox => 0.72,
            Self::Deer => 0.95,
        }
    }

    pub const fn hit_height_offset(self) -> f64 {
        match self {
            Self::Butterfly => 0.10,
            Self::Rabbit => 0.32,
            Self::Duck => 0.28,
            Self::Fox => 0.45,
            Self::Deer => 0.85,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct PredatorAttack {
    pub total_damage: f32,
    pub attacker_label: Option<&'static str>,
    pub hit_count: u32,
}

#[derive(Clone, Debug)]
pub struct Creature {
    pub kind: CreatureKind,
    pub pos: DVec3,
    pub yaw: f32,
    pub target_yaw: f32,
    pub scale: f32,
    pub tint: [f32; 3],
    pub state_timer: f32,
    pub moving: bool,
    pub fleeing: bool,
    pub hostile: bool,
    pub aggro_timer: f32,
    pub attack_cooldown: f32,
    pub stagger_timer: f32,
    pub hop_phase: f32,
    pub fly_alt: f32,
    pub hp: u8,
    pub max_hp: u8,
    pub knockback: Vec3,
    pub avoid_timer: f32,
}

pub struct CreatureSystem {
    pub creatures: Vec<Creature>,
    rng: u64,
    seeded_for: Option<u64>,
    pub sync_accum: f32,
}

impl CreatureSystem {
    pub fn new(seed: u64) -> Self {
        Self {
            creatures: Vec::with_capacity(48),
            rng: seed ^ 0xA5A5_1337_5EED_CAFE,
            seeded_for: None,
            sync_accum: 0.0,
        }
    }

    pub fn clear(&mut self, seed: u64) {
        self.creatures.clear();
        self.rng = seed ^ 0xA5A5_1337_5EED_CAFE;
        self.seeded_for = None;
        self.sync_accum = 0.0;
    }

    fn next_u32(&mut self) -> u32 {
        let mut x = self.rng;
        if x == 0 {
            x = 0x9E37_79B9_7F4A_7C15;
        }
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.rng = x;
        (x >> 32) as u32
    }

    fn next_f32(&mut self) -> f32 {
        (self.next_u32() & 0x00FF_FFFF) as f32 / 16_777_216.0
    }

    fn pick_tint(&mut self, kind: CreatureKind) -> [f32; 3] {
        let r = self.next_f32();
        match kind {
            CreatureKind::Butterfly => {
                const PALETTE: [[f32; 3]; 6] = [
                    [1.00, 0.56, 0.14], // kral kelebek turuncusu
                    [0.22, 0.68, 1.00], // mavi morfo
                    [1.00, 0.88, 0.22], // güneş sarısı
                    [0.98, 0.34, 0.72], // fuşya pembe
                    [0.34, 0.94, 0.74], // nane turkuaz
                    [0.74, 0.48, 1.00], // lavanta moru
                ];
                PALETTE[(r * PALETTE.len() as f32) as usize % PALETTE.len()]
            }
            CreatureKind::Rabbit => {
                const PALETTE: [[f32; 3]; 4] = [
                    [0.98, 0.96, 0.94], // kar beyazı
                    [0.86, 0.72, 0.58], // tarçın krem
                    [0.76, 0.74, 0.72], // yumuşak gri
                    [0.94, 0.84, 0.70], // bal sarısı
                ];
                PALETTE[(r * PALETTE.len() as f32) as usize % PALETTE.len()]
            }
            CreatureKind::Fox => {
                const PALETTE: [[f32; 3]; 3] = [
                    [1.00, 0.96, 0.92], // canlı kızıl tilki
                    [0.94, 0.84, 0.78], // koyu kestane tilki
                    [1.00, 1.00, 0.86], // altın tilki
                ];
                PALETTE[(r * PALETTE.len() as f32) as usize % PALETTE.len()]
            }
            CreatureKind::Duck => {
                const PALETTE: [[f32; 3]; 3] = [
                    [1.00, 1.00, 1.00], // klasik yeşilbaş
                    [0.92, 0.88, 0.82], // açık krem ördek
                    [0.82, 0.76, 0.70], // koyu yaban ördeği
                ];
                PALETTE[(r * PALETTE.len() as f32) as usize % PALETTE.len()]
            }
            CreatureKind::Deer => {
                const PALETTE: [[f32; 3]; 3] = [
                    [1.00, 0.96, 0.92], // kızıl geyik
                    [0.88, 0.82, 0.76], // orman geyiği
                    [1.00, 0.90, 0.80], // açık karaca
                ];
                PALETTE[(r * PALETTE.len() as f32) as usize % PALETTE.len()]
            }
        }
    }

    fn try_spawn_creature(&mut self, kind: CreatureKind, center: DVec3, seed: u64) -> Option<Creature> {
        let diorama = is_water_test_scene(seed);
        let min_r = if diorama { 4.0 } else { 7.0 };
        let max_r = if diorama { 26.0 } else { 52.0 };

        for _ in 0..24 {
            let ang = self.next_f32() * std::f32::consts::TAU;
            let rad = min_r + self.next_f32() * (max_r - min_r);
            let mut wx = center.x + (ang.cos() * rad) as f64;
            let mut wz = center.z + (ang.sin() * rad) as f64;
            if diorama {
                wx = wx.clamp(-27.0, 27.0);
                wz = wz.clamp(-27.0, 27.0);
            }
            let h_raw = sample_landscape_height_m(wx as f32, wz as f32, seed);
            let water_y = sample_local_water_y_m(wx as f32, wz as f32, seed) as f64;
            let h = quantize_ground_y(h_raw as f64);
            if !diorama {
                let (abs_lat, temp, moist, _raw_lat) =
                    sample_planet_climate(wx as f32, wz as f32, h_raw, seed);
                let biome = classify_biome(abs_lat, temp, moist);
                if !biome_allows_creature(biome, kind) {
                    continue;
                }
            }
            let ok = if kind.is_aquatic() {
                h < water_y - 0.25
            } else if kind.is_flying() {
                h >= water_y - 0.1
            } else {
                h >= water_y + 0.35 && h < 190.0
            };
            if !ok {
                continue;
            }
            let fly_alt = if kind.is_flying() {
                0.85 + self.next_f32() * 1.65
            } else {
                0.0
            };
            let wy = if kind.is_aquatic() {
                water_y - 0.04
            } else if kind.is_flying() {
                h.max(water_y) + fly_alt as f64
            } else {
                h
            };
            let yaw = self.next_f32() * std::f32::consts::TAU;
            let scale = match kind {
                CreatureKind::Butterfly => 0.85 + self.next_f32() * 0.45,
                CreatureKind::Rabbit => 0.90 + self.next_f32() * 0.25,
                CreatureKind::Fox => 0.95 + self.next_f32() * 0.20,
                CreatureKind::Duck => 0.92 + self.next_f32() * 0.22,
                CreatureKind::Deer => 0.92 + self.next_f32() * 0.22,
            };
            let tint = self.pick_tint(kind);
            let timer = 1.2 + self.next_f32() * 3.8;
            let max_hp = kind.max_hp();
            return Some(Creature {
                kind,
                pos: DVec3::new(wx, wy, wz),
                yaw,
                target_yaw: yaw,
                scale,
                tint,
                state_timer: timer,
                moving: kind.is_flying() || self.next_f32() > 0.35,
                fleeing: false,
                hostile: false,
                aggro_timer: 0.0,
                attack_cooldown: 0.0,
                stagger_timer: 0.0,
                hop_phase: self.next_f32() * std::f32::consts::TAU,
                fly_alt,
                hp: max_hp,
                max_hp,
                knockback: Vec3::ZERO,
                avoid_timer: 0.0,
            });
        }
        None
    }

    fn populate_if_needed(&mut self, player_pos: DVec3, seed: u64) {
        if self.seeded_for != Some(seed) {
            self.clear(seed);
            self.seeded_for = Some(seed);
        }
        let targets = [
            (CreatureKind::Butterfly, 12usize),
            (CreatureKind::Rabbit, 10usize),
            (CreatureKind::Fox, 6usize),
            (CreatureKind::Duck, 8usize),
            (CreatureKind::Deer, 6usize),
        ];
        for (kind, target_count) in targets {
            let have = self.creatures.iter().filter(|c| c.kind == kind).count();
            for _ in have..target_count {
                if let Some(c) = self.try_spawn_creature(kind, player_pos, seed) {
                    self.creatures.push(c);
                }
            }
        }
    }

    /// Her karede canlıları hareket ettirir, arazi/su yüzeyine oturtur ve uzaklaşanları yeniler.
    #[cfg(test)]
    pub fn update(&mut self, dt: f32, player_pos: DVec3, seed: u64) -> bool {
        self.update_with_solid(dt, player_pos, seed, |_| false)
    }

    /// Voksel ve yerleştirilen yapı çarpışmasıyla canlıları günceller.
    #[allow(dead_code)]
    pub fn update_with_solid<F: Fn(DVec3) -> bool>(
        &mut self,
        dt: f32,
        player_pos: DVec3,
        seed: u64,
        is_solid: F,
    ) -> bool {
        self.update_with_combat(dt, player_pos, seed, false, false, is_solid)
            .0
    }

    /// Voksel çarpışması, gece/kışkırtma yırtıcı yapay zekası ve yakın dövüş hasarıyla canlıları günceller.
    pub fn update_with_combat<F: Fn(DVec3) -> bool>(
        &mut self,
        dt: f32,
        player_pos: DVec3,
        seed: u64,
        is_night: bool,
        can_attack_player: bool,
        is_solid: F,
    ) -> (bool, PredatorAttack) {
        let dt = dt.clamp(0.0, 0.08);
        if dt <= 0.0 {
            return (false, PredatorAttack::default());
        }
        self.populate_if_needed(player_pos, seed);
        if self.creatures.is_empty() {
            return (false, PredatorAttack::default());
        }

        let diorama = is_water_test_scene(seed);
        let recycle_dist2 = if diorama { 90.0 * 90.0 } else { 72.0 * 72.0 };
        let mut to_respawn: Vec<usize> = Vec::new();
        let mut attack_report = PredatorAttack::default();

        for idx in 0..self.creatures.len() {
            let mut c = self.creatures[idx].clone();
            let dx_p = c.pos.x - player_pos.x;
            let dy_p = c.pos.y - player_pos.y;
            let dz_p = c.pos.z - player_pos.z;
            let dist_p2 = dx_p * dx_p + dz_p * dz_p;
            let dist_p3_sq = dist_p2 + dy_p * dy_p;
            if dist_p2 > recycle_dist2 {
                to_respawn.push(idx);
                continue;
            }

            if c.avoid_timer > 0.0 {
                c.avoid_timer = (c.avoid_timer - dt).max(0.0);
            }
            if c.aggro_timer > 0.0 {
                c.aggro_timer = (c.aggro_timer - dt).max(0.0);
            }
            if c.attack_cooldown > 0.0 {
                c.attack_cooldown = (c.attack_cooldown - dt).max(0.0);
            }
            if c.stagger_timer > 0.0 {
                c.stagger_timer = (c.stagger_timer - dt).max(0.0);
            }

            let mut handled_ai = false;
            if c.kind.is_predator() && can_attack_player {
                let aggro_r = if c.aggro_timer > 0.0 {
                    18.0
                } else {
                    c.kind.aggro_radius(is_night)
                };
                if dist_p2 < aggro_r * aggro_r && dy_p.abs() < 4.5 {
                    handled_ai = true;
                    c.hostile = true;
                    c.fleeing = false;
                    c.moving = c.stagger_timer <= 0.0 && dist_p2 > 1.25 * 1.25;
                    if c.avoid_timer <= 0.0 && dist_p2 > 0.01 {
                        c.target_yaw = (-dx_p as f32).atan2(-dz_p as f32);
                    }
                    if dist_p2 <= 2.15 * 2.15
                        && dy_p.abs() < 2.2
                        && c.attack_cooldown <= 0.0
                        && c.stagger_timer <= 0.0
                    {
                        let dmg = c.kind.attack_damage();
                        if dmg > 0.0 {
                            attack_report.total_damage += dmg;
                            attack_report.attacker_label = Some(c.kind.label_tr());
                            attack_report.hit_count += 1;
                            c.attack_cooldown = 1.4;
                            c.knockback.y = c.knockback.y.max(1.2);
                        }
                    }
                } else {
                    c.hostile = false;
                }
            } else {
                c.hostile = false;
            }

            if !handled_ai {
                let flee_r = c.kind.flee_radius();
                if !c.kind.is_predator() && dist_p3_sq < flee_r * flee_r && dist_p2 > 0.01 {
                    c.fleeing = true;
                    c.moving = true;
                    // Kıyı/duvar kaçınma manevrası sırasında dönüş açısını ezme (deadlock önleme)
                    if c.avoid_timer <= 0.0 {
                        c.target_yaw = (dx_p as f32).atan2(dz_p as f32);
                    }
                    c.state_timer = 1.6 + self.next_f32() * 1.4;
                } else {
                    c.state_timer -= dt;
                    if c.state_timer <= 0.0 {
                        c.fleeing = false;
                        if c.kind.is_flying() {
                            c.moving = true;
                            c.target_yaw += (self.next_f32() - 0.5) * 2.4;
                            c.fly_alt = 0.85 + self.next_f32() * 1.75;
                            c.state_timer = 1.5 + self.next_f32() * 2.2;
                        } else if c.moving && self.next_f32() < 0.45 {
                            c.moving = false;
                            c.state_timer = 1.6 + self.next_f32() * 3.0;
                        } else {
                            c.moving = true;
                            c.target_yaw += (self.next_f32() - 0.5) * 2.2;
                            c.state_timer = 2.0 + self.next_f32() * 3.5;
                        }
                    }
                }
            }

            // Yumuşak yön dönüşü (en kısa açı yolu)
            let mut diff = c.target_yaw - c.yaw;
            while diff > std::f32::consts::PI {
                diff -= std::f32::consts::TAU;
            }
            while diff < -std::f32::consts::PI {
                diff += std::f32::consts::TAU;
            }
            let turn_rate = if c.hostile {
                8.0
            } else if c.fleeing {
                7.5
            } else {
                3.2
            };
            c.yaw += diff * (turn_rate * dt).min(1.0);

            let kb_airborne = c.knockback.y.abs() > 0.05;
            if c.moving && c.stagger_timer <= 0.0 {
                let speed = c.kind.base_speed()
                    * if c.fleeing {
                        2.05
                    } else if c.hostile {
                        if is_night { 1.75 } else { 1.50 }
                    } else {
                        1.0
                    };
                let step_x = (c.yaw.sin() * speed * dt) as f64;
                let step_z = (c.yaw.cos() * speed * dt) as f64;
                let mut nx = c.pos.x + step_x;
                let mut nz = c.pos.z + step_z;
                if diorama && (nx.abs() > 27.5 || nz.abs() > 27.5) {
                    c.target_yaw += std::f32::consts::PI * 0.85;
                    c.avoid_timer = 0.65;
                    nx = nx.clamp(-27.5, 27.5);
                    nz = nz.clamp(-27.5, 27.5);
                }
                let next_h = quantize_ground_y(sample_landscape_height_m(nx as f32, nz as f32, seed) as f64);
                let next_water_y = sample_local_water_y_m(nx as f32, nz as f32, seed) as f64;
                let cur_h = quantize_ground_y(sample_landscape_height_m(c.pos.x as f32, c.pos.z as f32, seed) as f64);
                let cur_water_y = sample_local_water_y_m(c.pos.x as f32, c.pos.z as f32, seed) as f64;

                let blocked_by_solid = !c.kind.is_flying()
                    && is_solid(DVec3::new(nx, next_h + 0.35, nz));

                let valid_surface = if blocked_by_solid {
                    false
                } else if c.kind.is_aquatic() {
                    next_h < next_water_y - 0.22 || (cur_h >= cur_water_y - 0.22 && next_h < cur_h)
                } else if c.kind.is_flying() {
                    !is_solid(DVec3::new(nx, c.pos.y, nz))
                } else {
                    let normal_ok = next_h >= next_water_y + 0.25 && (next_h - cur_h).abs() < 0.75;
                    let recover_from_water = cur_h < cur_water_y + 0.25 && next_h > cur_h;
                    normal_ok || recover_from_water
                };

                if valid_surface {
                    c.pos.x = nx;
                    c.pos.z = nz;
                    if !kb_airborne {
                        if c.kind == CreatureKind::Rabbit {
                            c.hop_phase += dt * if c.fleeing { 12.5 } else { 8.0 };
                            let hop_y = (c.hop_phase.sin().max(0.0) * if c.fleeing { 0.42 } else { 0.28 }) as f64;
                            c.pos.y = next_h + hop_y;
                        } else if c.kind.is_aquatic() {
                            c.pos.y = next_water_y - 0.04;
                        } else if c.kind.is_flying() {
                            let target_y = next_h.max(next_water_y) + c.fly_alt as f64;
                            c.pos.y += (target_y - c.pos.y) * (2.2 * dt as f64).min(1.0);
                        } else {
                            c.pos.y = next_h;
                        }
                    }
                } else {
                    // Su/kara sınırına, duvara veya dik uçuruma gelince dön ve kısa süre bu yönü koru
                    c.target_yaw += std::f32::consts::PI * (0.65 + 0.4 * self.next_f32());
                    c.avoid_timer = 0.75;
                }
            } else if c.kind == CreatureKind::Rabbit && !kb_airborne {
                let h = quantize_ground_y(sample_landscape_height_m(c.pos.x as f32, c.pos.z as f32, seed) as f64);
                c.pos.y += (h - c.pos.y) * (10.0 * dt as f64).min(1.0);
            }

            // Yumruk geri tepmesi (knockback) uygulaması ve sönümleme
            if c.knockback.length_squared() > 1e-4 {
                let mut nx = c.pos.x + (c.knockback.x * dt) as f64;
                let mut nz = c.pos.z + (c.knockback.z * dt) as f64;
                if diorama {
                    nx = nx.clamp(-27.5, 27.5);
                    nz = nz.clamp(-27.5, 27.5);
                }
                let g = quantize_ground_y(sample_landscape_height_m(nx as f32, nz as f32, seed) as f64);
                let kb_blocked = !c.kind.is_flying() && is_solid(DVec3::new(nx, g + 0.35, nz));
                if !kb_blocked {
                    c.pos.x = nx;
                    c.pos.z = nz;
                } else {
                    c.knockback.x = 0.0;
                    c.knockback.z = 0.0;
                }
                if !c.kind.is_aquatic() && !c.kind.is_flying() {
                    c.pos.y = (c.pos.y + (c.knockback.y * dt) as f64).max(g);
                }
                let damp = (1.0 - 7.5 * dt).max(0.0);
                c.knockback.x *= damp;
                c.knockback.z *= damp;
                c.knockback.y = (c.knockback.y - 12.0 * dt).max(-4.0) * damp;
            }

            self.creatures[idx] = c;
        }

        for idx in to_respawn {
            let kind = self.creatures[idx].kind;
            if let Some(fresh) = self.try_spawn_creature(kind, player_pos, seed) {
                self.creatures[idx] = fresh;
            }
        }

        self.sync_accum += dt;
        let dirty = if self.sync_accum >= (1.0 / 45.0) {
            self.sync_accum = 0.0;
            true
        } else {
            false
        };
        (dirty, attack_report)
    }

    /// Oyuncu görüş ışınına denk gelen en yakın canlıyı (`idx, dist, hit_pos`) döndürür.
    pub fn raycast_creature(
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
        let mut best: Option<(usize, f32, DVec3)> = None;
        for (idx, c) in self.creatures.iter().enumerate() {
            let center = DVec3::new(
                c.pos.x,
                c.pos.y + c.kind.hit_height_offset() * c.scale as f64,
                c.pos.z,
            );
            let radius = c.kind.hit_radius() * c.scale as f64;
            let oc = origin - center;
            let b = oc.dot(d);
            let c_term = oc.length_squared() - radius * radius;
            let disc = b * b - c_term;
            if disc < 0.0 {
                continue;
            }
            let t = (-b - disc.sqrt()).max(0.0);
            if t <= max_d && (-b + disc.sqrt()) >= 0.0 {
                let dist = t as f32;
                if best.is_none_or(|(_, bd, _)| dist < bd) {
                    best = Some((idx, dist, origin + d * t));
                }
            }
        }
        best
    }

    /// Canlıya yumruk/alet darbesi vurur: hasar düşer, geri tepme ve kaçış tetikler.
    /// Canı biterse canlıyı siler; `(kind, hit_pos, remaining_hp, max_hp, killed)` döndürür.
    pub fn hit_creature(
        &mut self,
        idx: usize,
        dir_xz: Vec2,
        damage: u8,
    ) -> Option<(CreatureKind, DVec3, u8, u8, bool)> {
        let c = self.creatures.get_mut(idx)?;
        let dmg = damage.max(1);
        let hit_pos = DVec3::new(
            c.pos.x,
            c.pos.y + c.kind.hit_height_offset() * c.scale as f64,
            c.pos.z,
        );
        if c.hp <= dmg {
            let kind = c.kind;
            let max_hp = c.max_hp;
            self.creatures.swap_remove(idx);
            Some((kind, hit_pos, 0, max_hp, true))
        } else {
            c.hp -= dmg;
            let push = if dir_xz.length_squared() > 1e-4 {
                dir_xz.normalize()
            } else {
                Vec2::X
            };
            c.knockback = Vec3::new(push.x * 5.8, 2.4, push.y * 5.8);
            c.stagger_timer = 0.35;
            if c.kind.is_predator() {
                c.aggro_timer = 14.0;
                c.hostile = true;
                c.fleeing = false;
                c.moving = true;
                c.target_yaw = (-push.x).atan2(-push.y);
                c.attack_cooldown = c.attack_cooldown.max(0.55);
            } else {
                c.fleeing = true;
                c.moving = true;
                c.target_yaw = push.x.atan2(push.y);
                c.state_timer = 3.2;
            }
            Some((c.kind, hit_pos, c.hp, c.max_hp, false))
        }
    }

    pub fn append_flora_instances(
        &self,
        anchor: DVec3,
        lists: &mut [Vec<FloraInstance>; FLORA_SPECIES_COUNT],
    ) {
        for c in &self.creatures {
            let rel = c.pos - anchor;
            let gpu_scale = if c.moving || c.knockback.length_squared() > 0.05 {
                c.scale
            } else {
                -c.scale
            };
            lists[c.kind.species_idx()].push(FloraInstance {
                pos_scale: [rel.x as f32, c.pos.y as f32, rel.z as f32, gpu_scale],
                rot_color: [-c.yaw, c.tint[0], c.tint[1], c.tint[2]],
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mirugeng_voxel::LANDSCAPE_WATER_Y_M;

    #[test]
    fn test_creatures_spawn_ground_and_flee_from_player() {
        let seed = mirugeng_voxel::WATER_TEST_SCENE_SEED;
        let mut sys = CreatureSystem::new(seed);
        let player = DVec3::new(0.0, LANDSCAPE_WATER_Y_M as f64 + 2.0, -18.0);
        for _ in 0..20 {
            sys.update(0.05, player, seed);
        }
        assert!(
            sys.creatures.len() >= 15,
            "dioramada canlılar doğmalı, mevcut={}",
            sys.creatures.len()
        );
        for c in &sys.creatures {
            if c.kind.is_aquatic() {
                assert!(
                    (c.pos.y - (LANDSCAPE_WATER_Y_M as f64 - 0.04)).abs() < 0.1,
                    "ördek su yüzeyinde yüzmeli: {:?}",
                    c.pos
                );
            } else if !c.kind.is_flying() {
                assert!(
                    c.pos.y >= LANDSCAPE_WATER_Y_M as f64 + 0.15,
                    "kara canlısı su üstünde kalmalı: {:?} {:?}",
                    c.kind,
                    c.pos
                );
            }
        }
        // Bir tavşanı oyuncunun dibine çekip kaçma tepkisini doğrula
        if let Some(rabbit) = sys.creatures.iter_mut().find(|c| c.kind == CreatureKind::Rabbit) {
            let start = rabbit.pos;
            let near_player = DVec3::new(start.x - 1.5, start.y, start.z);
            sys.update(0.05, near_player, seed);
            let r_after = sys.creatures.iter().find(|c| c.kind == CreatureKind::Rabbit).unwrap();
            assert!(r_after.fleeing, "yaklaşınca tavşan ürküp kaçmalı");
        }
    }

    #[test]
    fn test_creature_punch_knockback_and_defeat() {
        let seed = mirugeng_voxel::WATER_TEST_SCENE_SEED;
        let mut sys = CreatureSystem::new(seed);
        let player = DVec3::new(0.0, LANDSCAPE_WATER_Y_M as f64 + 2.0, -18.0);
        sys.update(0.05, player, seed);
        let rabbit = sys
            .creatures
            .iter()
            .find(|c| c.kind == CreatureKind::Rabbit)
            .expect("tavsan olmali")
            .clone();
        sys.creatures.clear();
        sys.creatures.push(rabbit);
        let rpos = sys.creatures[0].pos;
        let eye = rpos + DVec3::new(-2.0, 0.35, 0.0);
        let dir = (rpos + DVec3::new(0.0, 0.32, 0.0) - eye)
            .as_vec3()
            .normalize();

        let (hit_idx, dist, _) = sys
            .raycast_creature(eye, dir, 4.2)
            .expect("tavsana yumruk isabet etmeli");
        assert_eq!(hit_idx, 0);
        assert!(dist > 1.0 && dist < 3.0);

        let (kind, _, hp1, max_hp, killed1) = sys.hit_creature(hit_idx, Vec2::X, 1).unwrap();
        assert_eq!(kind, CreatureKind::Rabbit);
        assert_eq!(max_hp, 3);
        assert_eq!(hp1, 2);
        assert!(!killed1);
        assert!(sys.creatures[hit_idx].knockback.x > 4.0);
        assert!(sys.creatures[hit_idx].fleeing);

        let (_, _, hp2, _, killed2) = sys.hit_creature(hit_idx, Vec2::X, 2).unwrap();
        assert_eq!(hp2, 0);
        assert!(killed2);
        assert!(sys.creatures.is_empty());
    }

    #[test]
    fn test_predator_attack_cooldown_and_provoke_stagger() {
        let seed = mirugeng_voxel::WATER_TEST_SCENE_SEED;
        let mut sys = CreatureSystem::new(seed);
        let player = DVec3::new(0.0, LANDSCAPE_WATER_Y_M as f64 + 2.0, -18.0);
        sys.update(0.05, player, seed);
        let mut fox = sys
            .creatures
            .iter()
            .find(|c| c.kind == CreatureKind::Fox)
            .expect("tilki olmali")
            .clone();
        sys.creatures.clear();
        // Tilkiyi oyuncunun yakın dövüş menziline koy
        let fox_pos = fox.pos;
        let near_player = DVec3::new(fox_pos.x + 1.5, fox_pos.y, fox_pos.z);
        fox.attack_cooldown = 0.0;
        fox.stagger_timer = 0.0;
        sys.creatures.push(fox);

        // İlk saldırı hasar vermeli ve bekleme süresi başlatmalı
        let (_, atk1) = sys.update_with_combat(0.05, near_player, seed, true, true, |_| false);
        assert!(atk1.total_damage >= 10.0, "tilki saldirmali: {:?}", atk1);
        assert_eq!(atk1.attacker_label, Some("TILKI"));
        assert!(sys.creatures[0].hostile);

        // Hemen sonraki karede bekleme süresi yüzünden tekrar vurmamalı
        let (_, atk2) = sys.update_with_combat(0.05, near_player, seed, true, true, |_| false);
        assert_eq!(atk2.total_damage, 0.0, "bekleme suresi aktif olmali");

        // 1.45 sn geçince tekrar saldırabilmeli
        let mut later_damage = 0.0;
        for _ in 0..30 {
            let cur_pos = sys.creatures[0].pos;
            let p = DVec3::new(cur_pos.x + 1.4, cur_pos.y, cur_pos.z);
            let (_, atk) = sys.update_with_combat(0.05, p, seed, true, true, |_| false);
            later_damage += atk.total_damage;
        }
        assert!(later_damage >= 10.0, "bekleme bitince tekrar saldirmali");

        // Oyuncu vurunca geri tepme + sersemleme + kışkırtma (hostile) tetiklenmeli
        let (_, _, hp, _, killed) = sys.hit_creature(0, Vec2::X, 1).unwrap();
        assert!(!killed);
        assert_eq!(hp, CreatureKind::Fox.max_hp() - 1);
        assert!(sys.creatures[0].stagger_timer > 0.2);
        assert!(sys.creatures[0].aggro_timer > 10.0);
        assert!(sys.creatures[0].hostile);
        assert!(!sys.creatures[0].fleeing);
    }
}
