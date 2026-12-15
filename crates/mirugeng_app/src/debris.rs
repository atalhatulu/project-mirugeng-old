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
    pub id: i32,
    /// `(gpu_chunk_key, yerel_ofset_m, alt_chunk_span_m)` — 5 m'ye kadar çoklu alt-chunk destekler.
    pub sub_chunks: Vec<((u8, i32, i32, i32), Vec3, f32)>,
    pub origin: Vec3,
    pub size_m: Vec3,
    pub vel: Vec3,
    pub held: bool,
    pub resting: bool,
    pub hold_dist: f32,
    pub voxel_count: usize,
    pub dominant_material: u8,
    pub voxels: Vec<([u16; 3], u8)>,
    pub sample_offsets: Vec<([f32; 3], u8)>,
    pub age: f32,
    pub scrape_dist: f32,
    pub scrape_cd: f32,
    pub pending_wear: usize,
    /// Yüksek hızlı çarpmada tek karede yok olmak yerine 3 aşamada kademeli ufalanma (`0` = normal, `1..=3` = ufalanıyor).
    pub crumble_stage: u8,
    pub crumble_timer: f32,
}

pub struct ProgressiveCarve {
    pub center: DVec3,
    pub target_size_m: f32,
    pub sphere_mode: bool,
    pub next_stage: u8,
    pub timer: f32,
}

pub struct ScrapeEvent {
    pub body_id: i32,
    pub evict_keys: Vec<(u8, i32, i32, i32)>,
    pub origin: Vec3,
    pub size_m: Vec3,
    pub ground_erode_vox: i32,
    pub remesh_body: bool,
    pub dominant_material: u8,
}

pub struct ClusterImpact {
    pub body_id: i32,
    pub evict_keys: Vec<(u8, i32, i32, i32)>,
    pub land_origin: Vec3,
    pub size_m: Vec3,
    pub impact_center: DVec3,
    pub erode_depth_vox: i32,
    pub can_erode_stone: bool,
    pub shatter_all: bool,
    pub remesh_body: bool,
    pub dominant_material: u8,
}

pub struct DebrisSystem {
    cubes: Vec<DebrisCube>,
    falling_bodies: Vec<FallingClusterBody>,
    progressive_carves: Vec<ProgressiveCarve>,
    next_body_id: i32,
    next_sub_id: i32,
    rng: u64,
    dirty_gpu: bool,
}

impl DebrisSystem {
    pub fn new(seed: u64) -> Self {
        Self {
            cubes: Vec::with_capacity(256),
            falling_bodies: Vec::new(),
            progressive_carves: Vec::new(),
            next_body_id: 1,
            next_sub_id: 1,
            rng: seed ^ 0xD3B1_5A91_7C33_4421,
            dirty_gpu: false,
        }
    }

    pub fn held_voxel_count(&self) -> Option<usize> {
        self.falling_bodies
            .iter()
            .find(|b| b.held)
            .map(|b| b.voxel_count)
    }

    /// Büyük kırmalarda (sol tık) 4 aşamalı kademeli çatlama/ufalanma dalgası başlatır (`0.42 -> 0.68 -> 0.88 -> 1.00`).
    pub fn push_progressive_carve(&mut self, center: DVec3, target_size_m: f32, sphere_mode: bool) {
        self.progressive_carves.push(ProgressiveCarve {
            center,
            target_size_m,
            sphere_mode,
            next_stage: 1,
            timer: 0.042,
        });
    }

    /// Bekleyen kademeli kırma dalgalarını ilerletir; bu karede oyulacak `(merkez, boyut_m, kure_modu)` adımlarını döner.
    pub fn tick_progressive_carves(&mut self, dt: f32) -> Vec<(DVec3, f32, bool)> {
        const STAGE_FRACS: [f32; 4] = [0.42, 0.68, 0.88, 1.00];
        let mut ready = Vec::new();
        let mut i = 0;
        while i < self.progressive_carves.len() {
            let p = &mut self.progressive_carves[i];
            p.timer -= dt;
            if p.timer <= 0.0 {
                let frac = STAGE_FRACS[p.next_stage as usize];
                ready.push((p.center, p.target_size_m * frac, p.sphere_mode));
                p.next_stage += 1;
                if p.next_stage >= 4 {
                    self.progressive_carves.swap_remove(i);
                    continue;
                }
                p.timer = 0.042;
            }
            i += 1;
        }
        ready
    }

    pub fn has_held_body(&self) -> bool {
        self.falling_bodies.iter().any(|b| b.held)
    }

    /// Yere bırakılmış / düşmüş herhangi bir kütleye bakıyorsak şekilden bağımsız olarak BÜTÜN halde tekrar yakalar!
    pub fn grab_resting_body(&mut self, eye: Vec3, forward: Vec3, max_dist: f32) -> bool {
        let dir = forward.normalize_or_zero();
        if dir.length_squared() < 0.5 {
            return false;
        }
        let mut best_idx: Option<usize> = None;
        let mut best_t = max_dist;
        for (idx, b) in self.falling_bodies.iter().enumerate() {
            if b.held {
                continue;
            }
            if let Some(t) = ray_aabb_hit(eye, dir, b.origin, b.origin + b.size_m, best_t) {
                best_t = t;
                best_idx = Some(idx);
            }
        }
        if let Some(idx) = best_idx {
            let b = &mut self.falling_bodies[idx];
            b.held = true;
            b.resting = false;
            b.vel = Vec3::ZERO;
            b.age = 0.0;
            let span = b.size_m.x.max(b.size_m.y).max(b.size_m.z);
            b.hold_dist = (span * 1.15 + 2.2).clamp(2.4, 7.5);
            true
        } else {
            false
        }
    }

    /// Gravity Gun ile tutulan kütleyi serbest bırakır (hafif mevcut hızıyla düşer).
    pub fn release_held_body(&mut self) -> bool {
        if let Some(b) = self.falling_bodies.iter_mut().find(|b| b.held) {
            b.held = false;
            b.resting = false;
            b.age = 0.0;
            b.vel = b.vel.clamp_length_max(5.5);
            true
        } else {
            false
        }
    }

    /// Gravity Gun ile tutulan kütleyi kameranın baktığı yöne fırlatır!
    pub fn throw_held_body(&mut self, forward: Vec3) -> bool {
        if let Some(b) = self.falling_bodies.iter_mut().find(|b| b.held) {
            b.held = false;
            b.resting = false;
            b.age = 0.0;
            b.vel = forward.normalize_or_zero() * 21.0 + Vec3::new(0.0, 3.2, 0.0);
            true
        } else {
            false
        }
    }

    /// Yeni bir alt-chunk GPU anahtarı üretir (`key.1 <= -900_000 -> is_phys = 1`).
    pub fn alloc_sub_key(&mut self) -> (u8, i32, i32, i32) {
        let sid = self.next_sub_id;
        self.next_sub_id = self.next_sub_id.wrapping_add(1).max(1);
        (0u8, -950_000 - sid, 0, 0)
    }

    /// Kopan veya Gravity Gun ile tutulan çoklu alt-chunk'lı katı voksel kütlesini kaydeder.
    /// Aktif uyuyan gövde sayısı 24'ü aşarsa en eski uyuyan gövdenin GPU anahtarlarını temizlik için döndürür.
    #[allow(clippy::too_many_arguments)]
    pub fn register_falling_body(
        &mut self,
        origin: [f32; 3],
        size_m: [f32; 3],
        sub_chunks: Vec<((u8, i32, i32, i32), Vec3, f32)>,
        voxel_count: usize,
        dominant_material: u8,
        voxels: Vec<([u16; 3], u8)>,
        sample_offsets: Vec<([f32; 3], u8)>,
        held: bool,
        hold_dist: f32,
    ) -> Vec<(u8, i32, i32, i32)> {
        let mut overflow_evict = Vec::new();
        if self.falling_bodies.len() >= 24 {
            if let Some(pos) = self.falling_bodies.iter().position(|b| b.resting && !b.held) {
                let old = self.falling_bodies.remove(pos);
                overflow_evict.extend(old.sub_chunks.into_iter().map(|(k, _, _)| k));
            }
        }
        let id = self.next_body_id;
        self.next_body_id = self.next_body_id.wrapping_add(1).max(1);
        self.falling_bodies.push(FallingClusterBody {
            id,
            sub_chunks,
            origin: Vec3::from_array(origin),
            size_m: Vec3::from_array(size_m),
            vel: if held { Vec3::ZERO } else { Vec3::new(0.0, -0.4, 0.0) },
            held,
            resting: false,
            hold_dist,
            voxel_count,
            dominant_material,
            voxels,
            sample_offsets,
            age: 0.0,
            scrape_dist: 0.0,
            scrape_cd: 0.0,
            pending_wear: 0,
            crumble_stage: 0,
            crumble_timer: 0.0,
        });
        overflow_evict
    }

    /// Çarpma veya sürtünme sonrası kendini aşındırmış bir gövdenin yeni alt-chunk anahtarlarını günceller.
    pub fn apply_remeshed_body(
        &mut self,
        body_id: i32,
        new_origin: Vec3,
        new_sub_chunks: Vec<((u8, i32, i32, i32), Vec3, f32)>,
        keep_held: bool,
    ) {
        if let Some(b) = self.falling_bodies.iter_mut().find(|b| b.id == body_id) {
            b.origin = new_origin;
            b.sub_chunks = new_sub_chunks;
            b.held = keep_held;
            b.resting = !keep_held;
            if !keep_held {
                b.vel = Vec3::ZERO;
            }
        }
    }

    /// Gövdenin güncel voksel listesini ve konumunu okur (çarpma sonrası yeniden örüm için).
    pub fn body_voxels(&self, body_id: i32) -> Option<(Vec3, &[([u16; 3], u8)])> {
        self.falling_bodies
            .iter()
            .find(|b| b.id == body_id)
            .map(|b| (b.origin, b.voxels.as_slice()))
    }

    /// Düşen/fırlatılan, uyuyan ve Gravity Gun ile tutulan katı voksel kütlelerini 3B fizikle günceller.
    #[allow(clippy::type_complexity)]
    pub fn update_falling_bodies<F>(
        &mut self,
        dt: f32,
        eye: Vec3,
        forward: Vec3,
        is_solid_at: F,
    ) -> (
        Vec<((u8, i32, i32, i32), [f32; 3], f32)>,
        Vec<ClusterImpact>,
        Vec<ScrapeEvent>,
    )
    where
        F: Fn(DVec3) -> bool,
    {
        let mut moved = Vec::new();
        let mut impacts = Vec::new();
        let mut scrapes = Vec::new();
        if self.falling_bodies.is_empty() {
            return (moved, impacts, scrapes);
        }
        let step_dt = dt.clamp(0.001, 0.05);
        let mut i = 0;
        while i < self.falling_bodies.len() {
            if self.falling_bodies[i].held {
                let mut scrape_debris: Vec<([f32; 3], u8)> = Vec::new();
                let mut scrape_center = Vec3::ZERO;
                let (moved_subs, maybe_scrape) = {
                    let b = &mut self.falling_bodies[i];
                    let old_origin = b.origin;
                    b.scrape_cd = (b.scrape_cd - step_dt).max(0.0);
                    // Fiziksel çarpışmalı taşıma: duvarlara çarpınca geri çekilir, zeminin altına asla gömülmez!
                    let min_d = (b.size_m.x.max(b.size_m.z) * 0.5 + 1.0).max(1.4);
                    let mut best_origin = eye + forward * min_d - b.size_m * 0.5;
                    let mut touched_terrain = false;
                    for step in 0..8 {
                        let frac = 1.0 - (step as f32 / 8.0) * 0.65;
                        let d = (b.hold_dist * frac).max(min_d);
                        let mut cand = eye + forward * d - b.size_m * 0.5;
                        let mut lift = 0;
                        while lift < 26 && aabb_hits_solid(cand, b.size_m, &is_solid_at) {
                            cand.y += 0.0625;
                            lift += 1;
                        }
                        if lift > 0 {
                            touched_terrain = true;
                        }
                        if !aabb_hits_solid(cand, b.size_m, &is_solid_at) {
                            best_origin = cand;
                            break;
                        }
                    }
                    let alpha = (step_dt * 14.0).min(1.0);
                    b.origin = b.origin.lerp(best_origin, alpha);
                    let mut guard = 0;
                    while guard < 16 && aabb_hits_solid(b.origin, b.size_m, &is_solid_at) {
                        b.origin.y += 0.0625;
                        guard += 1;
                        touched_terrain = true;
                    }
                    if !touched_terrain {
                        touched_terrain = bottom_supported(b.origin, b.size_m, &is_solid_at);
                    }
                    let delta = b.origin - old_origin;
                    b.vel = delta / step_dt;
                    let step_move = delta.length();
                    let mut ev = None;
                    if touched_terrain && step_move > 0.006 {
                        b.scrape_dist += step_move;
                        if b.scrape_dist >= 0.16 && b.scrape_cd <= 0.0 {
                            b.scrape_dist = 0.0;
                            b.scrape_cd = 0.075;
                            let density = material_impact_density(b.dominant_material);
                            // Sert taş/bazalt zemini daha derin sıyırır (2 voksel), yumuşak blok kendini aşındırır
                            let ground_erode_vox = if density >= 1.0 {
                                2
                            } else if density >= 0.45 {
                                1
                            } else {
                                0
                            };
                            let self_wear_pct = if density >= 1.0 {
                                6u64
                            } else if density >= 0.5 {
                                14u64
                            } else {
                                22u64
                            };
                            let mut worn_now = 0usize;
                            if b.voxels.len() > 8 {
                                let min_ly = b.voxels.iter().map(|v| v.0[1]).min().unwrap_or(0);
                                let orig = b.origin;
                                let salt = (orig.x * 13.0 + orig.z * 29.0) as i64 as u64;
                                b.voxels.retain(|&([lx, ly, lz], mat)| {
                                    if ly > min_ly + 1 {
                                        return true;
                                    }
                                    let h = ((lx as u64).wrapping_mul(73856093)
                                        ^ (ly as u64).wrapping_mul(19349663)
                                        ^ (lz as u64).wrapping_mul(83492791)
                                        ^ salt)
                                        % 100;
                                    if h < self_wear_pct {
                                        worn_now += 1;
                                        if scrape_debris.len() < 16 {
                                            scrape_debris.push((
                                                [
                                                    orig.x + (lx as f32 + 0.5) * 0.0625,
                                                    orig.y + (ly as f32 + 0.5) * 0.0625,
                                                    orig.z + (lz as f32 + 0.5) * 0.0625,
                                                ],
                                                mat,
                                            ));
                                        }
                                        false
                                    } else {
                                        true
                                    }
                                });
                                b.voxel_count = b.voxels.len();
                                b.pending_wear += worn_now;
                            }
                            let remesh_body = b.pending_wear >= 2;
                            let evict_keys = if remesh_body {
                                b.pending_wear = 0;
                                b.sub_chunks.iter().map(|&(k, _, _)| k).collect()
                            } else {
                                Vec::new()
                            };
                            scrape_center = b.origin + Vec3::new(b.size_m.x * 0.5, 0.05, b.size_m.z * 0.5);
                            ev = Some(ScrapeEvent {
                                body_id: b.id,
                                evict_keys,
                                origin: b.origin,
                                size_m: b.size_m,
                                ground_erode_vox,
                                remesh_body,
                                dominant_material: b.dominant_material,
                            });
                        }
                    }
                    let subs: Vec<_> = b
                        .sub_chunks
                        .iter()
                        .map(|&(k, off, sp)| (k, (b.origin + off).to_array(), sp))
                        .collect();
                    (subs, ev)
                };
                moved.extend(moved_subs);
                if !scrape_debris.is_empty() {
                    self.spawn_carve_debris(&scrape_debris, scrape_center);
                }
                if let Some(ev) = maybe_scrape {
                    scrapes.push(ev);
                }
                i += 1;
                continue;
            }

            if self.falling_bodies[i].crumble_stage > 0 {
                // Yüksek hızlı çarpma sonrası 3 aşamalı kademeli ufalanma animasyonu!
                let ready = {
                    let b = &mut self.falling_bodies[i];
                    b.crumble_timer -= step_dt;
                    b.crumble_timer <= 0.0
                };
                if !ready {
                    i += 1;
                    continue;
                }
                let stage = self.falling_bodies[i].crumble_stage;
                if stage >= 3 || self.falling_bodies[i].voxels.len() <= 8 {
                    let body = self.falling_bodies.swap_remove(i);
                    let center = body.origin + body.size_m * 0.5;
                    let stride = (body.voxels.len() / 28).max(1);
                    let samples: Vec<([f32; 3], u8)> = body
                        .voxels
                        .iter()
                        .step_by(stride)
                        .take(28)
                        .map(|&([lx, ly, lz], m)| {
                            (
                                [
                                    body.origin.x + (lx as f32 + 0.5) * 0.0625,
                                    body.origin.y + (ly as f32 + 0.5) * 0.0625,
                                    body.origin.z + (lz as f32 + 0.5) * 0.0625,
                                ],
                                m,
                            )
                        })
                        .collect();
                    self.spawn_carve_debris(&samples, center);
                    impacts.push(ClusterImpact {
                        body_id: body.id,
                        evict_keys: body.sub_chunks.into_iter().map(|(k, _, _)| k).collect(),
                        land_origin: body.origin,
                        size_m: body.size_m,
                        impact_center: center.as_dvec3(),
                        erode_depth_vox: 0,
                        can_erode_stone: false,
                        shatter_all: true,
                        remesh_body: false,
                        dominant_material: body.dominant_material,
                    });
                } else {
                    let mut wave_debris = Vec::new();
                    let (body_id, old_keys, orig, size_m, dom_mat) = {
                        let b = &mut self.falling_bodies[i];
                        let orig = b.origin;
                        let drop_pct = if stage == 1 { 45u64 } else { 60u64 };
                        let salt = (stage as u64) * 9187;
                        b.voxels.retain(|&([lx, ly, lz], mat)| {
                            let h = ((lx as u64).wrapping_mul(73856093)
                                ^ (ly as u64).wrapping_mul(19349663)
                                ^ (lz as u64).wrapping_mul(83492791)
                                ^ salt)
                                % 100;
                            if h < drop_pct {
                                if wave_debris.len() < 24 {
                                    wave_debris.push((
                                        [
                                            orig.x + (lx as f32 + 0.5) * 0.0625,
                                            orig.y + (ly as f32 + 0.5) * 0.0625,
                                            orig.z + (lz as f32 + 0.5) * 0.0625,
                                        ],
                                        mat,
                                    ));
                                }
                                false
                            } else {
                                true
                            }
                        });
                        b.voxel_count = b.voxels.len();
                        b.crumble_stage += 1;
                        b.crumble_timer = 0.045;
                        let old_keys = b.sub_chunks.iter().map(|&(k, _, _)| k).collect();
                        (b.id, old_keys, b.origin, b.size_m, b.dominant_material)
                    };
                    if !wave_debris.is_empty() {
                        self.spawn_carve_debris(&wave_debris, orig + size_m * 0.5);
                    }
                    impacts.push(ClusterImpact {
                        body_id,
                        evict_keys: old_keys,
                        land_origin: orig,
                        size_m,
                        impact_center: (orig + size_m * 0.5).as_dvec3(),
                        erode_depth_vox: 0,
                        can_erode_stone: false,
                        shatter_all: false,
                        remesh_body: true,
                        dominant_material: dom_mat,
                    });
                    i += 1;
                }
                continue;
            }

            if self.falling_bodies[i].resting {
                // Altındaki zemin sonradan kazıldıysa otomatik uyanıp tekrar düşsün!
                let b = &mut self.falling_bodies[i];
                if !bottom_supported(b.origin, b.size_m, &is_solid_at) {
                    b.resting = false;
                    b.vel = Vec3::new(0.0, -0.35, 0.0);
                    b.age = 0.0;
                }
                i += 1;
                continue;
            }

            let (hit_bot, hit_front, next_origin, body_age_over) = {
                let b = &mut self.falling_bodies[i];
                b.age += step_dt;
                b.vel.y = (b.vel.y + GRAVITY_MPS2 * step_dt).max(-30.0);
                let next_origin = b.origin + b.vel * step_dt;
                let hit_bot = bottom_supported(next_origin, b.size_m, &is_solid_at);
                let hit_front = if b.vel.x.abs() + b.vel.z.abs() > 1.5 {
                    let dir = b.vel.normalize_or_zero();
                    let cx = next_origin.x + b.size_m.x * 0.5;
                    let cy = next_origin.y + b.size_m.y * 0.5;
                    let cz = next_origin.z + b.size_m.z * 0.5;
                    let fx = cx + dir.x * (b.size_m.x * 0.5 + 0.05);
                    let fy = cy + dir.y * (b.size_m.y * 0.5 + 0.05);
                    let fz = cz + dir.z * (b.size_m.z * 0.5 + 0.05);
                    is_solid_at(DVec3::new(fx as f64, fy as f64, fz as f64))
                } else {
                    false
                };
                (hit_bot, hit_front, next_origin, b.age > 8.0 || next_origin.y <= 0.1)
            };

            if hit_bot || hit_front || body_age_over {
                let speed = self.falling_bodies[i].vel.length();
                let density = material_impact_density(self.falling_bodies[i].dominant_material);
                let vox_cnt = self.falling_bodies[i].voxel_count;
                let energy = (vox_cnt as f32).cbrt() * density * speed;
                let erode_depth_vox = if energy > 10.0 {
                    ((energy - 8.0) * 0.055).round().clamp(1.0, 4.0) as i32
                } else {
                    0
                };
                let can_erode_stone = density >= 1.1 && vox_cnt >= 250 && speed >= 5.5;
                let shatter_all = speed >= 19.5;

                if shatter_all {
                    // Tek karede yok olmak yerine 3 aşamalı kademeli ufalanma başlat!
                    let (body_id, orig, size_m, dom_mat) = {
                        let b = &mut self.falling_bodies[i];
                        b.crumble_stage = 1;
                        b.crumble_timer = 0.0;
                        b.vel = Vec3::ZERO;
                        b.resting = false;
                        (b.id, b.origin, b.size_m, b.dominant_material)
                    };
                    impacts.push(ClusterImpact {
                        body_id,
                        evict_keys: Vec::new(),
                        land_origin: orig,
                        size_m,
                        impact_center: (orig + size_m * 0.5).as_dvec3(),
                        erode_depth_vox: erode_depth_vox.max(2),
                        can_erode_stone,
                        shatter_all: false,
                        remesh_body: false,
                        dominant_material: dom_mat,
                    });
                    i += 1;
                } else {
                    // Düşen bloğun KENDİ alt köşe/kenarlarını çarpma enerjisine göre aşındır!
                    let self_chip_layers = if energy > 12.0 {
                        ((energy * 0.045) / density.max(0.35)).round().clamp(1.0, 3.0) as u16
                    } else {
                        0
                    };
                    let mut chipped_world: Vec<([f32; 3], u8)> = Vec::new();
                    let (body_id, old_keys, land_origin, size_m, dom_mat, remesh_body) = {
                        let b = &mut self.falling_bodies[i];
                        let mut remesh = false;
                        if self_chip_layers > 0 && b.voxels.len() > 24 {
                            let max_x = b.voxels.iter().map(|v| v.0[0]).max().unwrap_or(1).max(1) as f32;
                            let max_z = b.voxels.iter().map(|v| v.0[2]).max().unwrap_or(1).max(1) as f32;
                            let orig = b.origin;
                            b.voxels.retain(|&([lx, ly, lz], mat)| {
                                if ly >= self_chip_layers {
                                    return true;
                                }
                                let ex = (lx as f32 / max_x - 0.5).abs() * 2.0;
                                let ez = (lz as f32 / max_z - 0.5).abs() * 2.0;
                                let edge_p = (ex.max(ez) * 0.75 + 0.15).clamp(0.15, 0.90);
                                let h = ((lx as u64).wrapping_mul(73856093)
                                    ^ (ly as u64).wrapping_mul(19349663)
                                    ^ (lz as u64).wrapping_mul(83492791))
                                    % 100;
                                if (h as f32 / 100.0) < edge_p {
                                    if chipped_world.len() < 40 {
                                        chipped_world.push((
                                            [
                                                orig.x + (lx as f32 + 0.5) * 0.0625,
                                                orig.y + (ly as f32 + 0.5) * 0.0625,
                                                orig.z + (lz as f32 + 0.5) * 0.0625,
                                            ],
                                            mat,
                                        ));
                                    }
                                    false
                                } else {
                                    true
                                }
                            });
                            b.voxel_count = b.voxels.len();
                            remesh = !chipped_world.is_empty();
                        }
                        b.vel = Vec3::ZERO;
                        b.resting = true;
                        let old_keys = if remesh {
                            b.sub_chunks.iter().map(|&(k, _, _)| k).collect()
                        } else {
                            Vec::new()
                        };
                        (b.id, old_keys, b.origin, b.size_m, b.dominant_material, remesh)
                    };
                    if !chipped_world.is_empty() {
                        self.spawn_carve_debris(&chipped_world, land_origin + size_m * 0.5);
                    }
                    impacts.push(ClusterImpact {
                        body_id,
                        evict_keys: old_keys,
                        land_origin,
                        size_m,
                        impact_center: DVec3::new(
                            (land_origin.x + size_m.x * 0.5) as f64,
                            land_origin.y as f64,
                            (land_origin.z + size_m.z * 0.5) as f64,
                        ),
                        erode_depth_vox,
                        can_erode_stone,
                        shatter_all: false,
                        remesh_body,
                        dominant_material: dom_mat,
                    });
                    i += 1;
                }
            } else {
                let b = &mut self.falling_bodies[i];
                b.origin = next_origin;
                for &(k, off, sp) in &b.sub_chunks {
                    moved.push((k, (b.origin + off).to_array(), sp));
                }
                i += 1;
            }
        }
        (moved, impacts, scrapes)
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

fn ray_aabb_hit(origin: Vec3, dir: Vec3, bmin: Vec3, bmax: Vec3, max_t: f32) -> Option<f32> {
    let mut tmin = 0.0f32;
    let mut tmax = max_t;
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
            if t1 > t2 {
                std::mem::swap(&mut t1, &mut t2);
            }
            tmin = tmin.max(t1);
            tmax = tmax.min(t2);
            if tmin > tmax {
                return None;
            }
        }
    }
    Some(tmin)
}

fn bottom_supported<F: Fn(DVec3) -> bool>(origin: Vec3, size: Vec3, is_solid_at: &F) -> bool {
    let py = (origin.y - 0.04) as f64;
    let cx = origin.x + size.x * 0.5;
    let cz = origin.z + size.z * 0.5;
    let pad_x = (size.x * 0.42).min(0.12);
    let pad_z = (size.z * 0.42).min(0.12);
    is_solid_at(DVec3::new(cx as f64, py, cz as f64))
        || is_solid_at(DVec3::new((origin.x + pad_x) as f64, py, (origin.z + pad_z) as f64))
        || is_solid_at(DVec3::new((origin.x + size.x - pad_x) as f64, py, (origin.z + pad_z) as f64))
        || is_solid_at(DVec3::new((origin.x + pad_x) as f64, py, (origin.z + size.z - pad_z) as f64))
        || is_solid_at(DVec3::new(
            (origin.x + size.x - pad_x) as f64,
            py,
            (origin.z + size.z - pad_z) as f64,
        ))
}

fn aabb_hits_solid<F: Fn(DVec3) -> bool>(origin: Vec3, size: Vec3, is_solid_at: &F) -> bool {
    let xs = [origin.x + 0.04, origin.x + size.x * 0.5, origin.x + size.x - 0.04];
    let ys = [origin.y + 0.03, origin.y + size.y * 0.5, origin.y + size.y - 0.04];
    let zs = [origin.z + 0.04, origin.z + size.z * 0.5, origin.z + size.z - 0.04];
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
