use std::sync::Arc;
use glam::{DVec3, Quat, Vec3};
use mirugeng_voxel::{material, MICRO_VOXEL_M};

use super::body::{ClusterImpact, FallingClusterBody, MovedSubChunk, ScrapeEvent};
use super::collision::aabb_hits_solid;
use crate::physics::{DebrisSystem, GRAVITY_MPS2};

impl DebrisSystem {
    /// Kare-suresi dalgalanmalarindan bagimsiz, deterministik fizik adimi (Teardown tarzi).
    pub(crate) const PHYS_STEP_S: f32 = 1.0 / 60.0;

    /// Düşen/fırlatılan, uyuyan ve Gravity Gun ile tutulan katı voksel kütlelerini 3B fizikle günceller.
    ///
    /// FIX(sabit-adim): girdi `dt` yalnizca birikime girer; simulasyon her zaman sabit
    /// `PHYS_STEP_S` adimlariyla kosar. Degisken adim buyuk dt spike'larinda tunelleme,
    /// titre sim ve enerji kacagina yol aciyordu. Bir karede en fazla 8 adim islenir
    /// (spiral-of-death korumasi); kalan birikim sonraki kareye tasinir.
    #[allow(clippy::type_complexity)]
    pub fn update_falling_bodies<F, M>(
        &mut self,
        dt: f32,
        eye: Vec3,
        forward: Vec3,
        is_solid_at: F,
        sample_mat_at: M,
    ) -> (Vec<MovedSubChunk>, Vec<ClusterImpact>, Vec<ScrapeEvent>)
    where
        F: Fn(DVec3) -> bool,
        M: Fn(DVec3) -> u8,
    {
        if self.falling_bodies.is_empty() {
            self.step_accum = 0.0;
            return (Vec::new(), Vec::new(), Vec::new());
        }
        let mut acc = (self.step_accum + dt.max(0.0)).min(8.0 * Self::PHYS_STEP_S);
        let mut moved = Vec::new();
        let mut impacts = Vec::new();
        let mut scrapes = Vec::new();
        while acc >= Self::PHYS_STEP_S {
            let (m, im, sc) =
                self.step_falling_bodies(Self::PHYS_STEP_S, eye, forward, &is_solid_at, &sample_mat_at);
            moved.extend(m);
            impacts.extend(im);
            scrapes.extend(sc);
            acc -= Self::PHYS_STEP_S;
            if acc < Self::PHYS_STEP_S {
                break;
            }
        }
        self.step_accum = acc;
        (moved, impacts, scrapes)
    }

    #[allow(clippy::type_complexity)]
    fn step_falling_bodies<F, M>(
        &mut self,
        dt: f32,
        eye: Vec3,
        forward: Vec3,
        is_solid_at: F,
        sample_mat_at: M,
    ) -> (Vec<MovedSubChunk>, Vec<ClusterImpact>, Vec<ScrapeEvent>)
    where
        F: Fn(DVec3) -> bool,
        M: Fn(DVec3) -> u8,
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
            // FIX(B5/NaN): non-finite duruma dusen govde silinir; NaN transform GPU'ya ve
            // butun carpisma hesaplarina kalici olarak yayilmasin.
            {
                let b = &self.falling_bodies[i];
                if !b.origin.is_finite()
                    || !b.vel.is_finite()
                    || !b.rot.is_finite()
                    || !b.ang_vel.is_finite()
                {
                    self.falling_bodies.swap_remove(i);
                    continue;
                }
            }
            if self.falling_bodies[i].held {
                let mut scrape_debris: Vec<([f32; 3], u8)> = Vec::new();
                let mut scrape_center = Vec3::ZERO;
                let (moved_subs, maybe_scrape) = {
                    let (left, right) = self.falling_bodies.split_at_mut(i);
                    let (b, right_rest) = right.split_first_mut().unwrap();
                    let is_solid_ext = |p: DVec3| -> bool {
                        if is_solid_at(p) {
                            return true;
                        }
                        left.iter().chain(right_rest.iter()).any(|o| {
                            o.resting
                                && !o.held
                                && o.crumble_stage == 0
                                && o.contains_world_point(p.x, p.y, p.z)
                        })
                    };
                    let old_origin = b.origin;
                    b.scrape_cd = (b.scrape_cd - step_dt).max(0.0);
                    b.side_scrape_cd = (b.side_scrape_cd - step_dt).max(0.0);
                    // Fiziksel çarpışmalı taşıma (dev kütlelerde de ince kaldırma adımıyla temas penceresini korur)
                    let (wmin0, wmax0) = b.world_aabb();
                    let wsize = wmax0 - wmin0;
                    let woff = wmin0 - b.origin;
                    let is_huge_tree = b.voxels.len() > 8_000;
                    let min_d = (wsize.x.max(wsize.z) * 0.35 + 1.2).clamp(1.4, 4.8);
                    let mut best_origin = eye + forward * min_d - b.size_m * 0.5;
                    let n_steps = if is_huge_tree { 2 } else { 4 };
                    let max_lift = if is_huge_tree { 48 } else { 64 };
                    for step in 0..n_steps {
                        let frac = 1.0 - (step as f32 / n_steps as f32) * 0.60;
                        let d = (b.hold_dist * frac).max(min_d);
                        let mut cand = eye + forward * d - b.size_m * 0.5;
                        let mut lift = 0;
                        if b.voxels.is_empty() {
                            let mut hitting = aabb_hits_solid(cand + woff, wsize, &is_solid_ext);
                            while lift < max_lift && hitting {
                                cand.y += 0.0625;
                                lift += 2;
                                hitting = aabb_hits_solid(cand + woff, wsize, &is_solid_ext);
                            }
                            if !hitting {
                                if lift >= 2
                                    && !aabb_hits_solid(
                                        cand + woff - Vec3::new(0.0, 0.03125, 0.0),
                                        wsize,
                                        &is_solid_ext,
                                    )
                                {
                                    cand.y -= 0.03125;
                                }
                                best_origin = cand;
                                break;
                            }
                        } else {
                            let mut pen = b.any_bottom_voxel_penetrating(cand, &is_solid_ext);
                            while lift < max_lift && pen {
                                cand.y += 0.0625;
                                lift += 2;
                                pen = b.any_bottom_voxel_penetrating(cand, &is_solid_ext);
                            }
                            if !pen {
                                if lift >= 2
                                    && !b.any_bottom_voxel_penetrating(
                                        cand - Vec3::new(0.0, 0.03125, 0.0),
                                        &is_solid_ext,
                                    )
                                {
                                    cand.y -= 0.03125;
                                }
                                let center_solid = is_solid_ext((cand + b.com_local).as_dvec3());
                                if !center_solid {
                                    best_origin = cand;
                                    break;
                                }
                            }
                        }
                    }
                    // FIX(B4): hicbir aday guvenli degilse (sikisik magara/duvara yapisik) tutus
                    // mesafesini kademeli kisalt; bloku dünya geometrisine gomulu birakma.
                    let mut cand_ok = |cand: Vec3, b: &FallingClusterBody| -> bool {
                        if b.voxels.is_empty() {
                            !aabb_hits_solid(cand + woff, wsize, &is_solid_ext)
                        } else {
                            !b.any_bottom_voxel_penetrating(cand, &is_solid_ext)
                                && !is_solid_ext((cand + b.com_local).as_dvec3())
                        }
                    };
                    if !cand_ok(best_origin, b) {
                        for pull in [0.65, 0.4] {
                            let cand = eye + forward * (min_d * pull) - b.size_m * 0.5;
                            let mut lifted = cand;
                            let mut hit = if b.voxels.is_empty() {
                                aabb_hits_solid(lifted + woff, wsize, &is_solid_ext)
                            } else {
                                b.any_bottom_voxel_penetrating(lifted, &is_solid_ext)
                            };
                            let mut lift = 0;
                            while lift < 32 && hit {
                                lifted.y += 0.0625;
                                lift += 2;
                                hit = if b.voxels.is_empty() {
                                    aabb_hits_solid(lifted + woff, wsize, &is_solid_ext)
                                } else {
                                    b.any_bottom_voxel_penetrating(lifted, &is_solid_ext)
                                };
                            }
                            if cand_ok(lifted, b) {
                                best_origin = lifted;
                                break;
                            }
                        }
                    }
                    // Ağır taş/ağaçlar belirgin ağırlık hissiyle taşınır; büyük kütlelerde dikey zıplama yumuşatılır
                    let heavy_damp = (1.0 / (1.0 + (b.mass_kg / 450.0).powf(0.55))).clamp(0.18, 1.0);
                    let alpha = (step_dt * 15.5 * heavy_damp).min(1.0);
                    let alpha_y = if is_huge_tree {
                        (step_dt * 6.5).min(0.42)
                    } else {
                        alpha
                    };
                    let target_p = best_origin;
                    b.origin.x += (target_p.x - b.origin.x) * alpha;
                    b.origin.z += (target_p.z - b.origin.z) * alpha;
                    b.origin.y += (target_p.y - b.origin.y) * alpha_y;
                    let mut guard = 0;
                    if b.voxels.is_empty() {
                        while guard < 32 && aabb_hits_solid(b.origin + woff, wsize, &is_solid_ext) {
                            b.origin.y += 0.03125;
                            guard += 1;
                        }
                    } else {
                        let guard_max = if is_huge_tree { 32 } else { 48 };
                        while guard < guard_max && b.any_bottom_voxel_penetrating(b.origin, &is_solid_ext) {
                            b.origin.y += 0.025;
                            guard += 1;
                        }
                    }
                    let delta = b.origin - old_origin;
                    b.vel = delta / step_dt;
                    // Elde taşırken kullanıcının döndürdüğü açıyı koru; sadece eski açısal hızı sönümle
                    b.ang_vel *= (-step_dt * 12.0).exp();

                    let horiz_move = (delta.x * delta.x + delta.z * delta.z).sqrt();
                    let touching_ground =
                        b.bottom_supported_at(b.origin - Vec3::Y * 0.03, &is_solid_ext);
                    let (wmin_cur, wmax_cur) = b.world_aabb();
                    if touching_ground {
                        let half_ext_xz = glam::Vec2::new(
                            ((wmax_cur.x - wmin_cur.x) * 0.45).max(0.1),
                            ((wmax_cur.z - wmin_cur.z) * 0.45).max(0.1),
                        );
                        let contact_pos = Vec3::new(
                            (wmin_cur.x + wmax_cur.x) * 0.5,
                            wmin_cur.y,
                            (wmin_cur.z + wmax_cur.z) * 0.5,
                        );
                        b.scrape_contact_world = Some((contact_pos, half_ext_xz, true));
                        b.scrape_dist += horiz_move;
                        scrape_center = contact_pos;
                    } else {
                        b.scrape_contact_world = None;
                    }

                    let mut side_dir_xz: Option<Vec3> = None;
                    let mut side_erode_vox = 0;
                    if horiz_move > 0.005 && b.side_scrape_cd <= 0.0 {
                        let dir_xz = Vec3::new(delta.x, 0.0, delta.z).normalize_or_zero();
                        if dir_xz.length_squared() > 0.5 {
                            let center = (wmin_cur + wmax_cur) * 0.5;
                            let reach = (dir_xz.x.abs() * (wmax_cur.x - wmin_cur.x)
                                + dir_xz.z.abs() * (wmax_cur.z - wmin_cur.z))
                                * 0.5
                                + 0.06;
                            let probe = center + dir_xz * reach;
                            if is_solid_at(probe.as_dvec3()) {
                                side_dir_xz = Some(dir_xz);
                                side_erode_vox = 1;
                                b.side_scrape_cd = 0.18;
                            }
                        }
                    }

                    let mut ground_erode_vox = 0;
                    let mut can_erode_stone = false;
                    let mut remesh_body = false;
                    let mut old_keys = Vec::new();
                    if touching_ground && b.scrape_dist >= 0.35 && b.scrape_cd <= 0.0 {
                        b.scrape_dist = 0.0;
                        b.scrape_cd = 0.14;
                        let gnd_pt = DVec3::new(
                            ((wmin_cur.x + wmax_cur.x) * 0.5) as f64,
                            (wmin_cur.y - 0.06) as f64,
                            ((wmin_cur.z + wmax_cur.z) * 0.5) as f64,
                        );
                        let gnd_mat = sample_mat_at(gnd_pt);
                        let gnd_hard = if gnd_mat == material::AIR {
                            1.2
                        } else {
                            material::props(gnd_mat).hardness.max(0.4)
                        };
                        let body_contact_h = b.contact_hardness_bottom().max(0.4);
                        can_erode_stone = body_contact_h >= gnd_hard * 1.1;
                        ground_erode_vox = if body_contact_h >= gnd_hard * 0.85 {
                            if body_contact_h >= gnd_hard * 1.3 { 2 } else { 1 }
                        } else {
                            0
                        };

                        if body_contact_h < gnd_hard * 0.85 && b.voxels.len() > 24 {
                            let local_down = (b.rot.inverse() * Vec3::NEG_Y).normalize_or_zero();
                            let mut max_down_proj = f32::NEG_INFINITY;
                            for &([lx, ly, lz], _) in &b.voxels {
                                let pr = Vec3::new(lx as f32, ly as f32, lz as f32).dot(local_down);
                                if pr > max_down_proj {
                                    max_down_proj = pr;
                                }
                            }
                            let orig = b.origin;
                            let com = b.com_local;
                            let rot = b.rot;
                            let mut removed = 0usize;
                            let mut keep_cnt = b.voxels.len();
                            b.voxels.retain(|&([lx, ly, lz], mat)| {
                                if removed >= 10 || keep_cnt <= 24 {
                                    return true;
                                }
                                let pr = Vec3::new(lx as f32, ly as f32, lz as f32).dot(local_down);
                                if pr >= max_down_proj - 1.1 && ((lx + lz) & 1) == 0 {
                                    let lp = Vec3::new(
                                        (lx as f32 + 0.5) * MICRO_VOXEL_M,
                                        (ly as f32 + 0.5) * MICRO_VOXEL_M,
                                        (lz as f32 + 0.5) * MICRO_VOXEL_M,
                                    );
                                    let wp = orig + com + rot * (lp - com);
                                    scrape_debris.push((wp.to_array(), mat));
                                    removed += 1;
                                    keep_cnt -= 1;
                                    false
                                } else {
                                    true
                                }
                            });
                            if removed > 0 {
                                old_keys = b.sub_chunks.iter().map(|&(k, _, _)| k).collect();
                                b.normalize_and_rebuild_occupancy();
                                remesh_body = true;
                            }
                        }
                    }

                    let maybe_scrape =
                        if ground_erode_vox > 0 || remesh_body || side_dir_xz.is_some() {
                            Some(ScrapeEvent {
                                body_id: b.id,
                                evict_keys: old_keys,
                                origin: b.origin,
                                size_m: b.size_m,
                                com_local: b.com_local,
                                rot_quat: b.rot.to_array(),
                                ground_occ: (ground_erode_vox > 0)
                                    .then(|| Arc::clone(&b.occupancy)),
                                ground_erode_vox,
                                ground_erode_origin: wmin_cur,
                                ground_erode_size: wmax_cur - wmin_cur,
                                side_dir_xz,
                                side_erode_vox,
                                can_erode_stone,
                                remesh_body,
                                dominant_material: b.dominant_material,
                            })
                        } else {
                            None
                        };

                    let mut subs = Vec::with_capacity(b.sub_chunks.len());
                    b.emit_moved_sub_chunks(&mut subs);
                    (subs, maybe_scrape)
                };
                let body_empty = self.falling_bodies[i].voxels.is_empty();
                let remesh_ev = maybe_scrape.as_ref().is_some_and(|ev| ev.remesh_body);
                moved.extend(moved_subs);
                if !scrape_debris.is_empty() {
                    self.spawn_carve_debris(&scrape_debris, scrape_center);
                }
                if let Some(ev) = maybe_scrape {
                    scrapes.push(ev);
                }
                if body_empty && remesh_ev {
                    self.falling_bodies.swap_remove(i);
                } else {
                    i += 1;
                }
                continue;
            }

            if self.falling_bodies[i].resting {
                // Altındaki zemin veya alttaki blok sonradan kaldırıldıysa otomatik uyanıp tekrar düşsün!
                let (left, right) = self.falling_bodies.split_at_mut(i);
                let (b, right_rest) = right.split_first_mut().unwrap();
                let b_origin_y = b.origin.y;
                let is_solid_ext = |p: DVec3| -> bool {
                    if is_solid_at(p) {
                        return true;
                    }
                    left.iter().chain(right_rest.iter()).any(|o| {
                        o.resting
                            && !o.held
                            && o.crumble_stage == 0
                            && o.world_aabb().1.y <= b_origin_y + 0.14
                            && o.contains_world_point(p.x, p.y, p.z)
                    })
                };
                // Altındaki zemin/blok oyulduysa veya ağırlık merkezi destek alanının dışına taştıysa otomatik uyanıp devrilsin/düşsün!
                let prev_slot = (b.age * 10.0) as usize;
                b.age += step_dt;
                let cur_slot = (b.age * 10.0) as usize;
                if b.age < 0.35 || cur_slot != prev_slot {
                    match b.support_footprint_at(b.origin, &is_solid_ext) {
                        None => {
                            b.resting = false;
                            b.vel = Vec3::new(0.0, -0.35, 0.0);
                            b.age = 0.0;
                        }
                        Some((_sup_c, min_xz, max_xz)) => {
                            let w_com = b.world_com();
                            let dx = w_com.x - w_com.x.clamp(min_xz.x, max_xz.x);
                            let dz = w_com.z - w_com.z.clamp(min_xz.y, max_xz.y);
                            let up_y = (b.rot * Vec3::Y).y;
                            let allow_tip = b.size_m.y <= 4.0 || up_y > 0.25;
                            if allow_tip && (dx * dx + dz * dz).sqrt() > b.stability_margin() {
                                b.resting = false;
                                b.vel = Vec3::ZERO;
                                b.age = 0.0;
                            }
                        }
                    }
                }
                i += 1;
                continue;
            }

            let (hit_bot, hit_front, next_origin, body_age_over) = {
                let (left, right) = self.falling_bodies.split_at_mut(i);
                let (b, right_rest) = right.split_first_mut().unwrap();
                let b_origin_y = b.origin.y;
                let is_solid_ext = |p: DVec3| -> bool {
                    if is_solid_at(p) {
                        return true;
                    }
                    left.iter().chain(right_rest.iter()).any(|o| {
                        o.resting
                            && !o.held
                            && o.crumble_stage == 0
                            && o.world_aabb().1.y <= b_origin_y + 0.14
                            && o.contains_world_point(p.x, p.y, p.z)
                    })
                };
                b.age += step_dt;
                b.vel.y = (b.vel.y + GRAVITY_MPS2 * step_dt).max(-30.0);
                // Yüksek hızda ince zemin/duvar içinden tünellemeyi önleyen alt-adım (substepping)
                let move_vec = b.vel * step_dt;
                let move_len = move_vec.length();
                let n_sub = if move_len > MICRO_VOXEL_M * 2.0 {
                    ((move_len / (MICRO_VOXEL_M * 2.0)).ceil() as usize).clamp(1, 16)
                } else {
                    1
                };
                let step_delta = move_vec / (n_sub as f32);
                let mut cur_origin = b.origin;
                let mut hit_bot = false;
                let mut hit_front = false;
                let check_front = b.vel.x.abs() + b.vel.z.abs() > 1.5;
                let dir = b.vel.normalize_or_zero();
                for _ in 0..n_sub {
                    let cand_origin = cur_origin + step_delta;
                    let sub_bot = b.bottom_supported_at(cand_origin, &is_solid_ext);
                    let sub_front = if check_front {
                        let cx = cand_origin.x + b.com_local.x;
                        let cy = cand_origin.y + b.com_local.y;
                        let cz = cand_origin.z + b.com_local.z;
                        let fx = cx + dir.x * (b.size_m.x * 0.5 + 0.05);
                        let fy = cy + dir.y * (b.size_m.y * 0.5 + 0.05);
                        let fz = cz + dir.z * (b.size_m.z * 0.5 + 0.05);
                        let dy_off = b.size_m.y * 0.28;
                        [0.0, -dy_off, dy_off].iter().any(|&oy| {
                            is_solid_at(DVec3::new(fx as f64, (fy + oy) as f64, fz as f64))
                        })
                    } else {
                        false
                    };
                    if sub_bot || sub_front {
                        hit_bot = sub_bot;
                        hit_front = sub_front;
                        break;
                    }
                    cur_origin = cand_origin;
                }
                let next_origin = cur_origin;
                (
                    hit_bot,
                    hit_front,
                    next_origin,
                    b.age > 8.0 || next_origin.y <= 0.1,
                )
            };

            if hit_bot || hit_front || body_age_over {
                // FIX(B1): Carpma karesinde alt-adimlarla kat edilen guvenli yol islenir;
                // aksi halde her temas/sisme karesinde ~yol adimi kadar hareket kaybolurdu.
                self.falling_bodies[i].origin = next_origin;
                let speed = self.falling_bodies[i].vel.length();
                let impact_vel = self.falling_bodies[i].vel;
                let _avg_toughness = self.falling_bodies[i].avg_toughness;
                let _avg_hardness = self.falling_bodies[i].avg_hardness;
                let _dom_material = self.falling_bodies[i].dominant_material;
                let _frac_gen = self.falling_bodies[i].fracture_gen;
                let body_contact_h = self.falling_bodies[i].contact_hardness_bottom().max(0.4);
                let mass_kg = self.falling_bodies[i].mass_kg.max(1.0);
                // Çarpılan zemin/blok malzemesini örnekle (kar/kum/toprak/taş ayrımı!)
                let probe_pt = if hit_bot {
                    DVec3::new(
                        (self.falling_bodies[i].origin.x + self.falling_bodies[i].size_m.x * 0.5) as f64,
                        (self.falling_bodies[i].origin.y - 0.08) as f64,
                        (self.falling_bodies[i].origin.z + self.falling_bodies[i].size_m.z * 0.5) as f64,
                    )
                } else {
                    let dir = impact_vel.normalize_or_zero();
                    let c = self.falling_bodies[i].origin + self.falling_bodies[i].com_local;
                    (c + dir * (self.falling_bodies[i].size_m.length() * 0.35 + 0.08)).as_dvec3()
                };
                let mut impact_gnd_mat = sample_mat_at(probe_pt);
                if impact_gnd_mat == material::AIR && hit_bot {
                    impact_gnd_mat = sample_mat_at(probe_pt - DVec3::Y * 0.12);
                }
                let gnd_hard = if impact_gnd_mat == material::AIR {
                    2.0
                } else {
                    material::props(impact_gnd_mat).hardness.max(0.4)
                };
                let ke_joules = 0.5 * mass_kg * speed * speed;
                let impact_e = ke_joules + mass_kg * 1.5;
                let hardness_ratio = (body_contact_h / gnd_hard).clamp(0.25, 3.0);
                let can_erode_stone =
                    speed >= 7.5 && ke_joules >= 12_000.0 && hardness_ratio >= 0.85;
                let mut erode_depth_vox = 0i32;
                let mut self_chip_layers: u16 = 0;
                if hardness_ratio >= 1.3 {
                    // Sert -> Yumuşak: zemin derin oyulur, blok kendine zarar vermez
                    if (gnd_hard < 2.5 && speed >= 1.2 && impact_e >= 2_500.0) || can_erode_stone {
                        erode_depth_vox = (((impact_e / 900.0).powf(0.30) * hardness_ratio).round()
                            as i32)
                            .clamp(1, 10);
                    }
                } else if hardness_ratio < 0.85 {
                    // Yumuşak -> Sert: zemin oyulmaz, bloğun temas eden alt katmanı ezilir
                    if speed >= 6.5 {
                        self_chip_layers = if speed >= 11.0 { 2 } else { 1 };
                    }
                } else {
                    // Sert -> Sert (0.85..1.3): yüksek enerjide sığ çatlak + alt kenarda hafif kırılma
                    if gnd_hard >= 2.5 {
                        if can_erode_stone {
                            erode_depth_vox = ((ke_joules / 6_000.0).round() as i32).clamp(1, 3);
                        }
                        if speed >= 8.5 {
                            self_chip_layers = 1;
                        }
                    } else if speed >= 1.2 && impact_e >= 2_500.0 {
                        erode_depth_vox = (((impact_e / 900.0).powf(0.30) * hardness_ratio).round()
                            as i32)
                            .clamp(1, 10);
                    }
                }
                let mut chipped_world: Vec<([f32; 3], u8)> = Vec::new();
                    let (
                        body_id,
                        old_keys,
                        land_origin,
                        size_m,
                        com_local,
                        rot_quat,
                        footprint_occ,
                        dom_mat,
                        remesh_body,
                        emit_impact,
                    ) = {
                        let (left, right) = self.falling_bodies.split_at_mut(i);
                        let (b, right_rest) = right.split_first_mut().unwrap();
                        let b_origin_y = b.origin.y;
                        let is_solid_ext = |p: DVec3| -> bool {
                            if is_solid_at(p) {
                                return true;
                            }
                            left.iter().chain(right_rest.iter()).any(|o| {
                                o.resting
                                    && !o.held
                                    && o.crumble_stage == 0
                                    && o.world_aabb().1.y <= b_origin_y + 0.14
                                    && o.contains_world_point(p.x, p.y, p.z)
                            })
                        };
                        let mut remesh = false;
                        // Devrilen veya fırlatılan ağaçta çarpma hızı >= 4.0 m/s ise yere çarpan dış dal/yaprak uçlarını kır!
                        let has_leaves = b.voxels.iter().step_by((b.voxels.len() / 128).max(1)).any(|&(_, m)| material::is_leaves(m));
                        let has_wood = material::is_wood(b.dominant_material)
                            || b.voxels.iter().step_by((b.voxels.len() / 128).max(1)).any(|&(_, m)| material::is_wood(m));
                        if has_leaves && has_wood && speed >= 3.2 && b.voxels.len() >= 120 {
                            let local_down = (b.rot.inverse() * Vec3::NEG_Y).normalize_or_zero();
                            let mut max_down_proj = f32::NEG_INFINITY;
                            for &([lx, ly, lz], _) in &b.voxels {
                                let pr = (lx as f32) * local_down.x
                                    + (ly as f32) * local_down.y
                                    + (lz as f32) * local_down.z;
                                if pr > max_down_proj {
                                    max_down_proj = pr;
                                }
                            }
                            let leaf_band = (speed * 1.35).clamp(4.5, 14.0);
                            let twig_band = (speed * 0.45).clamp(2.0, 4.5);
                            let orig = b.origin;
                            let com = b.com_local;
                            let rot = b.rot;
                            let salt = (orig.x * 19.0 + orig.z * 31.0) as i64 as u64;
                            let before_len = b.voxels.len();
                            let mut kept = Vec::with_capacity(before_len);
                            for &([lx, ly, lz], mat) in &b.voxels {
                                let pr = (lx as f32) * local_down.x
                                    + (ly as f32) * local_down.y
                                    + (lz as f32) * local_down.z;
                                let dist_from_ground = max_down_proj - pr;
                                let h = ((lx as u64).wrapping_mul(73856093)
                                    ^ (ly as u64).wrapping_mul(19349663)
                                    ^ (lz as u64).wrapping_mul(83492791)
                                    ^ salt)
                                    % 100;
                                let drop_leaf =
                                    dist_from_ground <= leaf_band && material::is_leaves(mat) && h < 72;
                                let drop_twig = if dist_from_ground <= twig_band
                                    && material::is_wood(mat)
                                    && h < 36
                                {
                                    let mut nb = 0u8;
                                    for (dx, dy, dz) in
                                        [(1, 0, 0), (-1, 0, 0), (0, 1, 0), (0, -1, 0), (0, 0, 1), (0, 0, -1)]
                                    {
                                        if b.occupancy.contains(
                                            lx as i32 + dx,
                                            ly as i32 + dy,
                                            lz as i32 + dz,
                                        ) {
                                            nb += 1;
                                        }
                                    }
                                    nb <= 2
                                } else {
                                    false
                                };
                                if (drop_leaf || drop_twig) && kept.len() + 64 < before_len {
                                    if chipped_world.len() < 48 {
                                        let lp = Vec3::new(
                                            (lx as f32 + 0.5) * MICRO_VOXEL_M,
                                            (ly as f32 + 0.5) * MICRO_VOXEL_M,
                                            (lz as f32 + 0.5) * MICRO_VOXEL_M,
                                        );
                                        let wp = orig + com + rot * (lp - com);
                                        chipped_world.push((wp.to_array(), mat));
                                    }
                                } else {
                                    kept.push(([lx, ly, lz], mat));
                                }
                            }
                            if kept.len() < before_len && kept.len() >= 32 {
                                b.voxels = kept;
                                b.normalize_and_rebuild_occupancy();
                                remesh = true;
                            }
                        } else if self_chip_layers > 0 && b.voxels.len() > 24 {
                            // Dönmüş blokta gerçekten yere bakan alt katmanı local_down projeksiyonuyla bul
                            let local_down = b.rot.inverse() * Vec3::NEG_Y;
                            let mut max_down_proj = f32::NEG_INFINITY;
                            for &([lx, ly, lz], _) in &b.voxels {
                                let proj = (lx as f32) * local_down.x
                                    + (ly as f32) * local_down.y
                                    + (lz as f32) * local_down.z;
                                if proj > max_down_proj {
                                    max_down_proj = proj;
                                }
                            }
                            let max_x = b
                                .voxels
                                .iter()
                                .map(|v| v.0[0])
                                .max()
                                .unwrap_or(1)
                                .max(1) as f32;
                            let max_z = b
                                .voxels
                                .iter()
                                .map(|v| v.0[2])
                                .max()
                                .unwrap_or(1)
                                .max(1) as f32;
                            let orig = b.origin;
                            let com = b.com_local;
                            let rot = b.rot;
                            let chip_band = self_chip_layers as f32;
                            b.voxels.retain(|&([lx, ly, lz], mat)| {
                                let proj = (lx as f32) * local_down.x
                                    + (ly as f32) * local_down.y
                                    + (lz as f32) * local_down.z;
                                if max_down_proj - proj >= chip_band {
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
                                        let lp = Vec3::new(
                                            (lx as f32 + 0.5) * MICRO_VOXEL_M,
                                            (ly as f32 + 0.5) * MICRO_VOXEL_M,
                                            (lz as f32 + 0.5) * MICRO_VOXEL_M,
                                        );
                                        let wp = orig + com + rot * (lp - com);
                                        chipped_world.push((wp.to_array(), mat));
                                    }
                                    false
                                } else {
                                    true
                                }
                            });
                            if !chipped_world.is_empty() {
                                b.normalize_and_rebuild_occupancy();
                                remesh = true;
                            }
                        }
                        let friction = FallingClusterBody::surface_friction(
                            b.dominant_material,
                            impact_gnd_mat,
                        );
                        if speed > 1.8 {
                            if let Some((contact_pt, surface_n)) =
                                b.estimate_contact_and_normal(&is_solid_ext)
                            {
                                let vn = b.vel.dot(surface_n);
                                if vn < 0.0 {
                                    let r = (contact_pt - b.world_com())
                                        .clamp_length_max(b.size_m.length() * 0.55);
                                    let inv_mass = 1.0 / b.mass_kg.max(1.0);
                                    let rxn = r.cross(surface_n);
                                    let ang_term = b.world_inv_inertia_mul(rxn).dot(rxn);
                                    let restitution = if vn.abs() < 2.8 {
                                        0.0
                                    } else if b.mass_kg > 500.0 {
                                        (0.12 / (1.0 + b.mass_kg / 2000.0)).clamp(0.0, 0.12)
                                    } else if hit_front {
                                        0.22
                                    } else if speed > 3.0 {
                                        0.14
                                    } else {
                                        0.0
                                    };
                                    let j =
                                        -(1.0 + restitution) * vn / (inv_mass + ang_term).max(1e-5);
                                    b.vel += surface_n * (j * inv_mass);
                                    if hit_bot && (vn.abs() < 2.8 || (b.vel.y > 0.0 && b.vel.y < 1.2)) {
                                        b.vel.y = 0.0;
                                    }
                                    b.ang_vel = (b.ang_vel
                                        + b.world_inv_inertia_mul(r.cross(surface_n * j)) * 0.35)
                                    .clamp_length_max(5.0);
                                    b.sleep_timer = 0.0;
                                }
                            } else if hit_front {
                                b.vel.x *= -0.22;
                                b.vel.z *= -0.22;
                                let side_axis = Vec3::Y
                                    .cross(Vec3::new(impact_vel.x, 0.0, impact_vel.z))
                                    .normalize_or_zero();
                                b.ang_vel = (b.ang_vel
                                    + side_axis * (speed * 0.18).clamp(0.0, 1.1))
                                .clamp_length_max(1.6);
                            }
                        }
                        // GERÇEK Ağırlık Merkezi (CoM) destek alanı kontrolü ve malzemeye duyarlı sürtünme/devrilme:
                        let still_tipping =
                            b.step_support_tipping_with_friction(step_dt, &is_solid_ext, friction);
                        let old_keys = if remesh {
                            b.sub_chunks.iter().map(|&(k, _, _)| k).collect()
                        } else {
                            Vec::new()
                        };
                        b.emit_moved_sub_chunks(&mut moved);
                        // Sonsuz kazma koruması: krater içine otururken (`speed < 1.2`) tekrar kazma yapma
                        let emit_impact = remesh
                            || (!still_tipping
                                && (speed >= 1.8 || (b.age < 0.25 && speed >= 1.2))
                                && erode_depth_vox > 0);
                        let footprint_occ = (emit_impact && erode_depth_vox > 0)
                            .then(|| Arc::clone(&b.occupancy));
                        (b.id, old_keys, b.origin, b.size_m, b.com_local, b.rot.to_array(), footprint_occ, b.dominant_material, remesh, emit_impact)
                    };
                    if !chipped_world.is_empty() {
                        self.spawn_carve_debris(&chipped_world, land_origin + size_m * 0.5);
                    }
                    if emit_impact {
                        impacts.push(ClusterImpact {
                            body_id,
                            evict_keys: old_keys,
                            land_origin,
                            size_m,
                            com_local,
                            rot_quat,
                            footprint_occ,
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
                            shatter_shards: Vec::new(),
                            granular_pile: None,
                        });
                    }
                    i += 1;
            } else {
                let b = &mut self.falling_bodies[i];
                b.origin = next_origin;
                // Havada düşerken / fırlatıldığında açısal hızıyla ağırlık merkezi etrafında döner
                if b.ang_vel.length_squared() > 1e-4 {
                    b.rot = (Quat::from_scaled_axis(b.ang_vel * step_dt) * b.rot).normalize();
                    b.ang_vel *= (-step_dt * 0.25).exp();
                }
                b.emit_moved_sub_chunks(&mut moved);
                i += 1;
            }
        }
        Self::resolve_body_pair_collisions(&mut self.falling_bodies, &mut moved, &is_solid_at);
        (moved, impacts, scrapes)
    }

    /// Hareketli fiziksel blokların birbiriyle ve uyuyan bloklarla kütle oranlı AABB çarpışması (0 heap tahsisi).
    fn resolve_body_pair_collisions<F: Fn(DVec3) -> bool>(
        bodies: &mut [FallingClusterBody],
        moved: &mut Vec<MovedSubChunk>,
        is_solid_at: &F,
    ) {
        let n = bodies.len();
        if n < 2 {
            return;
        }
        for a in 0..n {
            for b in (a + 1)..n {
                let (left, right) = bodies.split_at_mut(b);
                let ba = &mut left[a];
                let bb = &mut right[0];
                if (ba.resting && bb.resting)
                    || ba.held
                    || bb.held
                    || ba.crumble_stage > 0
                    || bb.crumble_stage > 0
                    || ba.voxels.is_empty()
                    || bb.voxels.is_empty()
                {
                    continue;
                }
                let (a_min, a_max) = ba.world_aabb();
                let (b_min, b_max) = bb.world_aabb();
                let ox = a_max.x.min(b_max.x) - a_min.x.max(b_min.x);
                if ox <= 0.0 {
                    continue;
                }
                let oy = a_max.y.min(b_max.y) - a_min.y.max(b_min.y);
                if oy <= 0.0 {
                    continue;
                }
                let oz = a_max.z.min(b_max.z) - a_min.z.max(b_min.z);
                if oz <= 0.0 {
                    continue;
                }

                let ca = (a_min + a_max) * 0.5;
                let cb = (b_min + b_max) * 0.5;
                let (pen, n_col) = if ox <= oy && ox <= oz {
                    let s = if cb.x >= ca.x { 1.0 } else { -1.0 };
                    (ox, Vec3::new(s, 0.0, 0.0))
                } else if oy <= oz {
                    let s = if cb.y >= ca.y { 1.0 } else { -1.0 };
                    (oy, Vec3::new(0.0, s, 0.0))
                } else {
                    let s = if cb.z >= ca.z { 1.0 } else { -1.0 };
                    (oz, Vec3::new(0.0, 0.0, s))
                };

                let inv_ma = 1.0 / ba.mass_kg.max(1.0);
                let inv_mb = 1.0 / bb.mass_kg.max(1.0);
                let inv_sum = inv_ma + inv_mb;

                ba.origin -= n_col * (pen * (inv_ma / inv_sum));
                bb.origin += n_col * (pen * (inv_mb / inv_sum));
                // FIX(B2): Pozisyon duzeltmesi govdeyi dunya geometrisine gomabilir;
                // taban sigmaya girdiyse yumasakca geri cikar (gorunmez gomulme birikimini keser).
                if !ba.voxels.is_empty() {
                    ba.lift_out_of_solid(is_solid_at);
                }
                if !bb.voxels.is_empty() {
                    bb.lift_out_of_solid(is_solid_at);
                }

                let vn = (bb.vel - ba.vel).dot(n_col);
                let mut changed = pen > 1e-4;
                if vn < 0.0 {
                    let j = -(1.0 + 0.22) * vn / inv_sum;
                    let impulse = n_col * j;
                    ba.vel -= impulse * inv_ma;
                    bb.vel += impulse * inv_mb;
                    if j > 0.6 {
                        if ba.resting {
                            ba.resting = false;
                            ba.age = 0.0;
                            ba.sleep_timer = 0.0;
                        }
                        if bb.resting {
                            bb.resting = false;
                            bb.age = 0.0;
                            bb.sleep_timer = 0.0;
                        }
                    }
                    let contact_pt = (a_min.max(b_min) + a_max.min(b_max)) * 0.5;
                    let com_a = ba.world_com();
                    let com_b = bb.world_com();
                    ba.ang_vel = (ba.ang_vel + (contact_pt - com_a).cross(-impulse) * (inv_ma * 0.35))
                        .clamp_length_max(3.5);
                    bb.ang_vel = (bb.ang_vel + (contact_pt - com_b).cross(impulse) * (inv_mb * 0.35))
                        .clamp_length_max(3.5);
                    changed = true;
                }
                if changed {
                    ba.emit_moved_sub_chunks(moved);
                    bb.emit_moved_sub_chunks(moved);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::physics::rigid_body::body::{
        compute_hull_samples, compute_inv_inertia_local, compute_voxel_material_stats,
        FallingClusterBody, VoxelOccupancy,
    };

    fn make_sim_body(
        id: i32,
        voxels: Vec<([u16; 3], u8)>,
        origin: Vec3,
        size_vox: [u16; 3],
        held: bool,
    ) -> FallingClusterBody {
        let (mass_kg, avg_h, avg_t, dom, com_local) =
            compute_voxel_material_stats(&voxels, material::DIRT);
        let occ = Arc::new(VoxelOccupancy::from_voxels(&voxels));
        let hull_samples = compute_hull_samples(&voxels, &occ);
        let size_m = Vec3::new(
            size_vox[0] as f32 * MICRO_VOXEL_M,
            size_vox[1] as f32 * MICRO_VOXEL_M,
            size_vox[2] as f32 * MICRO_VOXEL_M,
        );
        let inv_inertia_local = compute_inv_inertia_local(mass_kg, size_m);
        FallingClusterBody {
            id,
            sub_chunks: Vec::new(),
            origin,
            size_m,
            vel: Vec3::ZERO,
            held,
            resting: false,
            hold_dist: 2.2,
            voxel_count: voxels.len(),
            dominant_material: dom,
            mass_kg,
            avg_hardness: avg_h,
            avg_toughness: avg_t,
            com_local,
            rot: Quat::IDENTITY,
            ang_vel: Vec3::ZERO,
            tex_shift_vox: [0, 0, 0],
            occupancy: occ,
            hull_samples,
            inv_inertia_local,
            sleep_timer: 0.0,
            voxels,
            sample_offsets: Vec::new(),
            age: 0.0,
            scrape_dist: 0.0,
            scrape_cd: 0.0,
            side_scrape_cd: 0.0,
            crumble_stage: 0,
            fracture_gen: 0,
            lod: 0,
            scrape_contact_world: None,
        }
    }

    #[test]
    fn test_mixed_stone_dirt_block_does_not_vanish_on_high_speed_throw() {
        // %60 toprak + %40 taş karışık blok (dominant_material = DIRT ama sert oran %40 >= %25)
        let mut voxels = Vec::new();
        for x in 0u16..5 {
            for y in 0u16..4 {
                for z in 0u16..4 {
                    let mat = if x < 2 { material::STONE } else { material::DIRT };
                    voxels.push(([x, y, z], mat));
                }
            }
        }
        let mut sys = DebrisSystem::new(42);
        let mut b = make_sim_body(2, voxels, Vec3::new(0.0, 0.08, 0.0), [5, 4, 4], false);
        b.vel = Vec3::new(0.0, -18.0, 0.0);
        sys.falling_bodies.push(b);

        let (_, impacts, _) = sys.update_falling_bodies(
            1.0 / 60.0,
            Vec3::ZERO,
            Vec3::Z,
            |p| p.y <= 0.0,
            |p| if p.y <= 0.0 { material::STONE } else { material::AIR },
        );
        assert_eq!(
            sys.falling_bodies.len(),
            1,
            "Karisik tas+toprak blok firlatilinca pat diye yok olmamali"
        );
        assert!(
            impacts.iter().all(|im| !im.shatter_all),
            "Karisik tas+toprak blok shatter_all ile silinmemeli"
        );
    }

    #[test]
    fn test_low_speed_drop_settles_without_bouncing() {
        let mut voxels = Vec::new();
        for x in 0u16..4 {
            for y in 0u16..4 {
                for z in 0u16..4 {
                    voxels.push(([x, y, z], material::STONE));
                }
            }
        }
        let mut sys = DebrisSystem::new(42);
        let mut b = make_sim_body(3, voxels, Vec3::new(0.0, 0.02, 0.0), [4, 4, 4], false);
        b.vel = Vec3::new(0.0, -0.8, 0.0);
        sys.falling_bodies.push(b);

        for _ in 0..10 {
            sys.update_falling_bodies(
                1.0 / 60.0,
                Vec3::ZERO,
                Vec3::Z,
                |p| p.y <= 0.0,
                |p| if p.y <= 0.0 { material::STONE } else { material::AIR },
            );
        }
        assert!(sys.falling_bodies[0].resting, "Dusuk hizla birakilan blok temizce oturmali");
        assert_eq!(sys.falling_bodies[0].vel, Vec3::ZERO);
    }

    #[test]
    fn test_felled_tree_impact_breaks_contact_leaves_and_branches() {
        let mut sys = DebrisSystem::new(99);
        let mut voxels = Vec::new();
        for y in 0u16..8 {
            for x in 2u16..4 {
                for z in 2u16..4 {
                    voxels.push(([x, y, z], material::WOOD));
                }
            }
        }
        for y in 0u16..6 {
            for x in 0u16..6 {
                for z in 0u16..6 {
                    if !(2..=3).contains(&x) || !(2..=3).contains(&z) {
                        voxels.push(([x, y, z], material::LEAVES));
                    }
                }
            }
        }
        let before = voxels.len();
        let mut body = make_sim_body(5, voxels, Vec3::new(0.0, 10.08, 0.0), [6, 8, 6], false);
        body.vel = Vec3::new(0.0, -7.5, 0.0);
        sys.falling_bodies.push(body);

        let mut any_remesh = false;
        for _ in 0..4 {
            let (_moved, impacts, _scrapes) = sys.update_falling_bodies(
                1.0 / 60.0,
                Vec3::new(0.0, 12.0, -5.0),
                Vec3::Z,
                |p| p.y <= 10.0,
                |_| material::GRASS,
            );
            if impacts.iter().any(|im| im.remesh_body) {
                any_remesh = true;
            }
        }
        let b = &sys.falling_bodies[0];
        assert!(
            b.voxel_count < before && b.voxel_count >= 32,
            "Agac carpmasinda temas yaprak/dallari kirilmali ama govde yok olmamali (once={before}, sonra={})",
            b.voxel_count
        );
        assert!(any_remesh, "Dal/yaprak kirilmasi remesh tetiklemeli");
    }

    #[test]
    fn test_small_resting_block_never_despawns_after_20_seconds() {
        let mut voxels = Vec::new();
        for x in 0u16..2 {
            for y in 0u16..2 {
                for z in 0u16..2 {
                    voxels.push(([x, y, z], material::STONE));
                }
            }
        }
        let mut sys = DebrisSystem::new(55);
        let mut b = make_sim_body(20, voxels, Vec3::new(0.0, 0.0, 0.0), [2, 2, 2], false);
        b.resting = true;
        sys.falling_bodies.push(b);

        for _ in 0..550 {
            sys.update_falling_bodies(
                0.05,
                Vec3::ZERO,
                Vec3::Z,
                |p| p.y <= 0.0,
                |p| if p.y <= 0.0 { material::STONE } else { material::AIR },
            );
        }
        assert_eq!(
            sys.falling_bodies.len(),
            1,
            "Kucuk bloklar bile sure dolunca pat diye yok olmamali"
        );
    }

    #[test]
    fn test_thrown_dirt_and_sand_blocks_never_vanish_on_impact() {
        for mat in [material::DIRT, material::SAND, material::SNOW] {
            let mut voxels = Vec::new();
            for x in 0u16..6 {
                for y in 0u16..6 {
                    for z in 0u16..6 {
                        voxels.push(([x, y, z], mat));
                    }
                }
            }
            let mut sys = DebrisSystem::new(77);
            let mut b = make_sim_body(30, voxels, Vec3::new(0.0, 0.15, 0.0), [6, 6, 6], false);
            b.vel = Vec3::new(14.0, -16.0, 0.0);
            sys.falling_bodies.push(b);

            let (_, impacts, _) = sys.update_falling_bodies(
                1.0 / 60.0,
                Vec3::ZERO,
                Vec3::Z,
                |p| p.y <= 0.0,
                |p| if p.y <= 0.0 { material::STONE } else { material::AIR },
            );
            assert_eq!(
                sys.falling_bodies.len(),
                1,
                "Firlatilan toprak/kum/kar blok da pat diye yok olmamali (mat={mat})"
            );
            assert!(
                impacts.iter().all(|im| !im.shatter_all),
                "Hicbir blok shatter_all ile silinmemeli"
            );
        }
    }

    #[test]
    fn test_moving_body_collides_and_wakes_resting_body() {
        let mut voxels = Vec::new();
        for x in 0u16..4 {
            for y in 0u16..4 {
                for z in 0u16..4 {
                    voxels.push(([x, y, z], material::STONE));
                }
            }
        }
        let mut sys = DebrisSystem::new(99);
        let mut mover = make_sim_body(1, voxels.clone(), Vec3::new(0.0, 10.05, 0.0), [4, 4, 4], false);
        mover.vel = Vec3::new(10.0, 0.0, 0.0);

        let start_x = 0.52;
        let mut target = make_sim_body(2, voxels, Vec3::new(start_x, 10.0, 0.0), [4, 4, 4], false);
        target.resting = true;

        sys.falling_bodies.push(mover);
        sys.falling_bodies.push(target);

        for _ in 0..3 {
            sys.update_falling_bodies(
                1.0 / 60.0,
                Vec3::ZERO,
                Vec3::Z,
                |p| p.y <= 10.0,
                |p| if p.y <= 10.0 { material::STONE } else { material::AIR },
            );
        }
        let m_after = &sys.falling_bodies[0];
        let t_after = &sys.falling_bodies[1];
        assert!(
            !t_after.resting && t_after.vel.x > 0.5 && t_after.origin.x > start_x,
            "Carpan blok uyuyan blogu uyandirip ileri itmeli (mover=({:?},{:?},rest={}), target=(resting={}, vel.x={}, origin.x={}))",
            m_after.origin,
            m_after.vel,
            m_after.resting,
            t_after.resting,
            t_after.vel.x,
            t_after.origin.x
        );
    }

    #[test]
    fn test_held_scrape_triggers_event_and_wears_soft_block() {
        let mut voxels = Vec::new();
        for x in 0u16..4 {
            for y in 0u16..4 {
                for z in 0u16..4 {
                    voxels.push(([x, y, z], material::DIRT));
                }
            }
        }
        let init_len = voxels.len();
        let mut sys = DebrisSystem::new(101);
        let mut held_body =
            make_sim_body(7, voxels, Vec3::new(0.0, 10.0, 2.5), [4, 4, 4], true);
        held_body.hold_dist = 2.5;
        sys.falling_bodies.push(held_body);

        let mut total_scrapes = 0usize;
        let mut remeshed = false;
        for step in 0..12 {
            let yaw = step as f32 * 0.14;
            let fwd = Vec3::new(yaw.sin(), -0.18, yaw.cos()).normalize();
            let (_, _, scrapes) = sys.update_falling_bodies(
                1.0 / 60.0,
                Vec3::new(0.0, 10.6, 0.0),
                fwd,
                |p| p.y <= 10.0,
                |p| if p.y <= 10.0 { material::STONE } else { material::AIR },
            );
            total_scrapes += scrapes.len();
            if scrapes.iter().any(|ev| ev.remesh_body) {
                remeshed = true;
            }
        }
        assert!(
            total_scrapes >= 1 && remeshed && sys.falling_bodies[0].voxels.len() < init_len,
            "Tas uzerinde surtulen yumusak toprak blok ScrapeEvent uretmeli ve kendi altindan asinmali (scrapes={}, remeshed={}, len={}/{})",
            total_scrapes,
            remeshed,
            sys.falling_bodies[0].voxels.len(),
            init_len
        );
    }

    #[test]
    fn test_nan_body_is_dropped_without_poisoning_sim() {
        // FIX(B5/NaN) regresyon: NaN duruma dusen govde sessizce silinmeli, sim bozulmali.
        let mut voxels = Vec::new();
        for x in 0u16..4 {
            for y in 0u16..4 {
                for z in 0u16..4 {
                    voxels.push(([x, y, z], material::STONE));
                }
            }
        }
        let mut sys = DebrisSystem::new(7);
        let mut b = make_sim_body(101, voxels.clone(), Vec3::new(0.0, 2.0, 0.0), [4, 4, 4], false);
        b.origin = Vec3::new(f32::NAN, 2.0, 0.0);
        sys.falling_bodies.push(b);
        let mut ok = make_sim_body(102, voxels, Vec3::new(10.0, 2.0, 0.0), [4, 4, 4], false);
        ok.vel = Vec3::new(0.0, -0.1, 0.0);
        sys.falling_bodies.push(ok);

        sys.update_falling_bodies(
            1.0 / 60.0,
            Vec3::ZERO,
            Vec3::Z,
            |p| p.y <= 0.0,
            |_| material::AIR,
        );
        assert_eq!(
            sys.falling_bodies.len(),
            1,
            "NaN govde silinmeli, saglam govde kalmali"
        );
        assert!(sys.falling_bodies[0].origin.is_finite());
    }

    #[test]
    fn test_impact_frame_applies_safe_traversed_path() {
        // FIX(B1) regresyon: alt-adimlarin kat ettigi son guvenli yol carpma karesinde
        // origin'e yazilmali; yoksa her temas karesinde ~0.06 m hareket kaybolur.
        let mut voxels = Vec::new();
        for x in 0u16..4 {
            for y in 0u16..4 {
                for z in 0u16..4 {
                    voxels.push(([x, y, z], material::STONE));
                }
            }
        }
        let mut sys = DebrisSystem::new(11);
        let mut b = make_sim_body(201, voxels, Vec3::new(0.0, 0.30, 0.0), [4, 4, 4], false);
        b.vel = Vec3::new(0.0, -12.0, 0.0);
        sys.falling_bodies.push(b);

        sys.update_falling_bodies(
            1.0 / 60.0,
            Vec3::ZERO,
            Vec3::Z,
            |p| p.y <= 0.0,
            |p| if p.y <= 0.0 { material::STONE } else { material::AIR },
        );
        // Hiz -12 m/s @60Hz -> 0.2 m yol; zemine kalan 0.30 m'nin buyuk kismi kat edilmeli.
        assert!(
            sys.falling_bodies[0].origin.y < 0.18,
            "Carpma karesinde guvenli yol origin'e yazilmadi (y={})",
            sys.falling_bodies[0].origin.y
        );
    }

    #[test]
    fn test_fixed_timestep_accumulator_advances_deterministic_steps() {
        // FIX(sabit-adim) regresyon: degisken dt yalnizca birikir; sim 1/60 adimlariyla ilerler.
        let mut voxels = Vec::new();
        for x in 0u16..4 {
            for y in 0u16..4 {
                for z in 0u16..4 {
                    voxels.push(([x, y, z], material::STONE));
                }
            }
        }
        let mut sys = DebrisSystem::new(21);
        let b = make_sim_body(301, voxels, Vec3::new(0.0, 200.0, 0.0), [4, 4, 4], false);
        sys.falling_bodies.push(b);

        for _ in 0..10 {
            sys.update_falling_bodies(
                1.0 / 30.0, // dt spike'lari dahil sabit adima parcalanmali
                Vec3::ZERO,
                Vec3::Z,
                |_| false,
                |_| material::AIR,
            );
        }
        let expected = 10.0 / 30.0; // ~20 sabit adim
        assert!(
            (sys.falling_bodies[0].age - expected).abs() < 1e-3,
            "Birikimli sabit adim yaasi {} beklenen ~{}",
            sys.falling_bodies[0].age,
            expected
        );
    }

    #[test]
    fn test_pair_position_correction_does_not_bury_body_in_world() {
        // FIX(B2) regresyon: cisim-cifti pozisyon duzeltmesi bloku zemine gomerse
        // Lift_out_of_solid geri cikarmali; gomulu uyuma birikmemeli.
        let mut voxels = Vec::new();
        for x in 0u16..4 {
            for y in 0u16..4 {
                for z in 0u16..4 {
                    voxels.push(([x, y, z], material::STONE));
                }
            }
        }
        let mut sys = DebrisSystem::new(31);
        // Alt bloklar 0.05 m boslukla havada; ustteki A bloklari 0.2 m asagi bastiriyor
        // (AABB cozumu A'yi asagi iter -> zemin sondasi 0.07 m altindaki tas zemine girer).
        for i in 0..3 {
            let mut a = make_sim_body(400 + i, voxels.clone(), Vec3::new(1.0, 0.15, 0.0), [4, 4, 4], false);
            a.vel = Vec3::new(0.0, -6.0, 0.0);
            sys.falling_bodies.push(a);
            let b = make_sim_body(450 + i, voxels.clone(), Vec3::new(1.0, 0.30, 0.0), [4, 4, 4], false);
            sys.falling_bodies.push(b);
        }
        // zemin: y<=0.07'de tas -> duzgun A duzeltmesi tabani 0.07 alti sigmaya sokar
        for _ in 0..6 {
            sys.update_falling_bodies(
                1.0 / 60.0,
                Vec3::ZERO,
                Vec3::Z,
                |p| p.y <= 0.07,
                |p| if p.y <= 0.07 { material::STONE } else { material::AIR },
            );
        }
        let solid = |p: DVec3| p.y <= 0.07;
        for fb in &sys.falling_bodies {
            assert!(
                !fb.any_bottom_voxel_penetrating(fb.origin, &solid),
                "Cisim-cifti duzeltmesi sonrasi govde zemine gomulu kaliyor (id={}, y={})",
                fb.id,
                fb.origin.y
            );
        }
    }
}
