use std::sync::Arc;
use glam::{DVec3, Quat, Vec3};
use mirugeng_voxel::editable_world::normalize_cluster_voxels;
use mirugeng_voxel::{material, MICRO_VOXEL_M};

use super::body::{
    compute_voxel_material_stats, ClusterImpact, FallingClusterBody, MovedSubChunk, ScrapeEvent,
};
use super::collision::aabb_hits_solid;
use crate::physics::{DebrisSystem, GRAVITY_MPS2};

/// Malzeme sertliği, darbe dayanımı ve kütle basıncına göre sürtünme cevabı:
/// `(zemin_oyma_derinligi_voxel, govde_yontma_butcesi_voxel, sert_kaya_oyabilir)`.
fn scrape_material_response(
    body_hardness: f32,
    body_toughness: f32,
    mass_kg: f32,
    ground_hardness: f32,
) -> (i32, usize, bool) {
    let bh = body_hardness.max(0.4);
    let gh = ground_hardness.max(0.4);
    let ratio = bh / gh;
    // Ağır kütle daha yüksek temas basıncı uygular; hafif parçalar zemini pek çizmez.
    let pressure = (0.65 + (mass_kg.max(1.0) / 140.0).powf(0.24)).clamp(0.75, 1.85);
    let toughness = body_toughness.max(0.25);
    // Aynı/yakın sertlikte karşılıklı aşınma: sertlik farkı olmasa da sürtünen yüzeyler
    // basınç / darbe dayanımına göre birbirinden ince parçalar kaybeder.
    let mutual_wear = (pressure / toughness.powf(0.85)).round() as usize;
    if ratio >= 0.85 {
        let power = ((ratio - 0.80) * pressure).max(0.0);
        let depth = (1.0 + power * 0.90).round().clamp(1.0, 4.0) as i32;
        // Zemine çok yakın sertlikte gövde kendi temas kenarlarını yavaşça kaybeder.
        let self_wear = if ratio < 1.08 {
            let edge_wear = (((1.08 - ratio) * 4.0 * pressure) / toughness.powf(0.85))
                .floor() as usize;
            mutual_wear.max(edge_wear)
        } else {
            0
        };
        (depth, self_wear.min(4), ratio >= 0.98)
    } else {
        // Yumuşak gövde sert zeminde: zemin aşınmaz, gövdenin temas eden yüzü yenir.
        let adv = gh / bh - 1.0;
        let wear = (adv * 5.0 * pressure / toughness.powf(0.85)).round() as usize;
        (0, wear.clamp(1, 8), false)
    }
}

/// Yere çarpan devrilmiş ağaç gövdesini uzun eksen (yerel Y) boyunca ~1.8 m'lik
/// kütük parçalarına ayırır. Her parça aynı dönüşü korur, aynı enlemde kalır ve
/// toplam odun ödülünü parçalar arasında paylaştırır.
fn build_fallen_tree_log_segments(
    b: &FallingClusterBody,
) -> Vec<(Vec3, Vec3, Vec<([u16; 3], u8)>, Quat, Vec3, u8, u16)> {
    let wood: Vec<([u16; 3], u8)> = b
        .voxels
        .iter()
        .copied()
        .filter(|&(_, m)| !material::is_leaves(m) && !material::is_tree_sheddable(m))
        .collect();
    if wood.len() < 48 {
        return Vec::new();
    }
    let min_y = wood.iter().map(|&(p, _)| p[1]).min().unwrap_or(0);
    let max_y = wood.iter().map(|&(p, _)| p[1]).max().unwrap_or(0);
    let span_y = max_y.saturating_sub(min_y) as f32 + 1.0;
    let trunk_len_m = span_y * MICRO_VOXEL_M;
    // Görseldeki gibi gövde boyunca belirli ölçülerde kütük parçaları (3..8 adet).
    let n_seg = ((trunk_len_m / 1.8).round() as usize).clamp(3, 8);
    let band = span_y / n_seg as f32;
    let mut buckets: Vec<Vec<([u16; 3], u8)>> = vec![Vec::new(); n_seg];
    for &(cell, mat) in &wood {
        let rel = cell[1].saturating_sub(min_y) as f32;
        let idx = ((rel / band).floor() as usize).min(n_seg - 1);
        buckets[idx].push((cell, mat));
    }
    buckets.retain(|bucket| !bucket.is_empty());
    if buckets.len() < 2 {
        return Vec::new();
    }
    let world_pivot = b.origin + b.com_local;
    let axis_world = (b.rot * Vec3::Y).normalize_or_zero();
    let frac_gen = b.fracture_gen.saturating_add(1);
    let mut raw: Vec<(Vec3, Vec3, Vec<([u16; 3], u8)>, Quat, Vec3, u8)> =
        Vec::with_capacity(buckets.len());
    let bucket_count = buckets.len();
    for (bi, mut seg) in buckets.into_iter().enumerate() {
        if seg.len() < 24 {
            continue;
        }
        let fallback = seg.first().map(|v| v.1).unwrap_or(b.dominant_material);
        let (shift_local, s_size) = normalize_cluster_voxels(Vec3::ZERO, &mut seg);
        let (_, _, _, _, new_com) = compute_voxel_material_stats(&seg, fallback);
        let s_orig = world_pivot + b.rot * (shift_local - b.com_local + new_com) - new_com;
        let seg_com_world = s_orig + new_com;
        let _ = seg_com_world;
        let sep = if bucket_count > 1 {
            ((bi as f32) / (bucket_count - 1) as f32 - 0.5) * 0.18
        } else {
            0.0
        };
        // Parçalar aynı hizada düz yatsın: yatay spin/tumble verme, hafif ayrılma + aşağı hız.
        let seg_vel = Vec3::new(
            axis_world.x * sep,
            (b.vel.y * 0.15).clamp(-1.2, 0.0),
            axis_world.z * sep,
        );
        raw.push((s_orig, s_size, seg, b.rot, seg_vel, frac_gen));
    }
    if raw.len() < 2 {
        return Vec::new();
    }
    let count = raw.len() as u32;
    let total_drops = (b.break_drop_items as u32).max(count);
    let base = total_drops / count;
    let rem = total_drops % count;
    raw.into_iter()
        .enumerate()
        .map(|(i, (o, sz, vox, rot, vel, fgen))| {
            let drop = base + if (i as u32) < rem { 1 } else { 0 };
            (o, sz, vox, rot, vel, fgen, drop as u16)
        })
        .collect()
}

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
        let mut acc = (self.step_accum + dt.max(0.0)).min(4.0 * Self::PHYS_STEP_S);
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
        let active_moving_count = self
            .falling_bodies
            .iter()
            .filter(|b| !b.resting && !b.held && b.crumble_stage == 0)
            .count();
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
                let mut scrape_dust: Vec<(Vec3, u8, Vec3)> = Vec::new();
                let mut scrape_center = Vec3::ZERO;
                let (moved_subs, maybe_scrape, scrape_dust) = {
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
                    let old_com = b.world_com();
                    let was_unearth = b.held_unearth_s > 0.0;
                    if was_unearth {
                        b.held_unearth_s = 0.0;
                    }
                    let body_pen = |origin: Vec3, body: &FallingClusterBody| -> bool {
                        body.any_bottom_voxel_penetrating(origin, &is_solid_ext)
                            || body.any_voxel_penetrating(origin, &is_solid_ext)
                    };
                    let path_blocked = |to_com: Vec3| -> bool {
                        let seg = to_com - old_com;
                        let len = seg.length();
                        if len < 1e-3 {
                            return false;
                        }
                        let n = (len / 0.125).ceil() as usize;
                        for k in 1..n {
                            let p = old_com + seg * (k as f32 / n as f32);
                            if is_solid_ext(p.as_dvec3()) {
                                return true;
                            }
                        }
                        false
                    };
                    b.scrape_cd = (b.scrape_cd - step_dt).max(0.0);
                    b.side_scrape_cd = (b.side_scrape_cd - step_dt).max(0.0);
                    // Fiziksel çarpışmalı taşıma (dev kütlelerde de ince kaldırma adımıyla temas penceresini korur)
                    let (wmin0, wmax0) = b.world_aabb();
                    let wsize = wmax0 - wmin0;
                    let woff = wmin0 - b.origin;
                    let is_huge_tree = b.voxels.len() > 8_000;
                    // Ağırlık merkezini nişan çizgisine oturt; gövde yarıçapı kadar ek mesafe bırak ki
                    // büyük bloklar oyuncunun içine girmesin.
                    let forward_half = (forward.x.abs() * wsize.x
                        + forward.y.abs() * wsize.y
                        + forward.z.abs() * wsize.z)
                        * 0.5;
                    let min_d = (forward_half + 0.65).clamp(1.6, 5.0);
                    let mut best_origin = eye + forward * min_d - b.com_local;
                    let n_steps = if is_huge_tree { 2 } else { 4 };
                    // Kaldırma sınırı gövde boyuna ölçeklenir: dev kütleler zemine/engele
                    // gömülü kalmasın; yüksek duvarlarda ise path_blocked zaten engeller.
                    let max_lift_m = if was_unearth {
                        6.0
                    } else if is_huge_tree {
                        1.5
                    } else {
                        (wsize.y.max(0.5) + 1.25).clamp(0.75, 5.0)
                    };
                    let cand_ok = |cand: Vec3, body: &FallingClusterBody| -> bool {
                        if body.voxels.is_empty() {
                            !aabb_hits_solid(cand + woff, wsize, &is_solid_ext)
                        } else {
                            !body_pen(cand, body)
                                && !is_solid_ext((cand + body.com_local).as_dvec3())
                        }
                    };
                    // Yukarı doğru ikili arama: 0.0625 m'lik onlarca kare kontrolü yerine
                    // log2 adımda ilk temiz yüksekliği bulur (büyük gövdelerde hızlı ve güvenli).
                    let lift_clear = |base: Vec3,
                                      max_lift: f32,
                                      body: &FallingClusterBody|
                     -> Option<Vec3> {
                        if cand_ok(base, body) {
                            return Some(base);
                        }
                        let top = base.y + max_lift;
                        if !cand_ok(Vec3::new(base.x, top, base.z), body) {
                            return None;
                        }
                        let mut lo = base.y;
                        let mut hi = top;
                        for _ in 0..9 {
                            let mid = (lo + hi) * 0.5;
                            if cand_ok(Vec3::new(base.x, mid, base.z), body) {
                                hi = mid;
                            } else {
                                lo = mid;
                            }
                        }
                        let mut clear = Vec3::new(base.x, hi, base.z);
                        if cand_ok(Vec3::new(base.x, clear.y - 0.03125, base.z), body) {
                            clear.y -= 0.03125;
                        }
                        Some(clear)
                    };
                    for step in 0..n_steps {
                        let frac = 1.0 - (step as f32 / n_steps as f32) * 0.60;
                        // Yeni koparılan kütle önce güvenli en yakın tutma mesafesine (`min_d`)
                        // çekilir; böylece hedef zemine/duvara gömülüp oyukta sıkışmaz.
                        let d = if was_unearth {
                            min_d
                        } else {
                            (b.hold_dist * frac).max(min_d)
                        };
                        let cand = eye + forward * d - b.com_local;
                        if !was_unearth && !b.voxels.is_empty() && path_blocked(cand + b.com_local) {
                            continue;
                        }
                        if let Some(clear) = lift_clear(cand, max_lift_m, b) {
                            best_origin = clear;
                            break;
                        }
                    }
                    // FIX(B4): hicbir aday guvenli degilse (sikisik magara/duvara yapisik) tutus
                    // mesafesini kademeli kisalt; bloku dünya geometrisine gomulu birakma.
                    if !cand_ok(best_origin, b) {
                        for pull in [0.65, 0.4] {
                            let cand = eye + forward * (min_d * pull) - b.com_local;
                            if let Some(clear) = lift_clear(cand, max_lift_m, b) {
                                best_origin = clear;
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
                    if was_unearth {
                        // Yeni koparılan küre/kütle kendi oyuğuna sıkışmasın: ilk fizik adımında
                        // güvenli tutma noktasına doğrudan çıkar.
                        if cand_ok(best_origin, b) {
                            b.origin = best_origin;
                        } else {
                            b.origin = old_origin;
                            b.held_unearth_s = Self::PHYS_STEP_S;
                        }
                    } else {
                        // Ağır kütleler nişangahın hafif altına sarkar; zemine daha çok sürtünür.
                        let weight_sag = (b.mass_kg / 1100.0).clamp(0.0, 0.30);
                        let target_p = Vec3::new(
                            best_origin.x,
                            best_origin.y - weight_sag,
                            best_origin.z,
                        );
                        b.origin.x += (target_p.x - b.origin.x) * alpha;
                        b.origin.z += (target_p.z - b.origin.z) * alpha;
                        b.origin.y += (target_p.y - b.origin.y) * alpha_y;
                        if !cand_ok(b.origin, b) {
                            if let Some(clear) = lift_clear(b.origin, max_lift_m, b) {
                                b.origin = clear;
                            } else {
                                // Temiz konum bulunamadiysa onceki guvenli konuma don.
                                b.origin = old_origin;
                                if let Some(rescued) = lift_clear(old_origin, max_lift_m, b) {
                                    b.origin = rescued;
                                }
                            }
                        }
                    }
                    let delta = b.origin - old_origin;
                    b.vel = if was_unearth { Vec3::ZERO } else { delta / step_dt };
                    // Elde taşırken kullanıcının döndürdüğü açıyı koru; sadece eski açısal hızı sönümle
                    b.ang_vel *= (-step_dt * 12.0).exp();

                    let horiz_move = if was_unearth {
                        0.0
                    } else {
                        (delta.x * delta.x + delta.z * delta.z).sqrt()
                    };
                    let touching_ground = !was_unearth
                        && b.bottom_supported_at(b.origin - Vec3::Y * 0.03, &is_solid_ext);
                    let (mut wmin_cur, mut wmax_cur) = b.world_aabb();
                    let mut remesh_body = false;
                    let mut old_keys = Vec::new();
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
                    let mut side_can_erode_stone = false;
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
                                let mut side_mat = sample_mat_at((probe + dir_xz * 0.05).as_dvec3());
                                if side_mat == material::AIR {
                                    side_mat = sample_mat_at(probe.as_dvec3());
                                }
                                let side_hard = if side_mat == material::AIR {
                                    1.2
                                } else {
                                    material::props(side_mat).hardness.max(0.4)
                                };
                                let body_side_h = b.contact_hardness_along(dir_xz).max(0.4);
                                let (side_depth, side_wear, can_hard_side) =
                                    scrape_material_response(
                                        body_side_h,
                                        b.avg_toughness,
                                        b.mass_kg,
                                        side_hard,
                                    );
                                if side_depth > 0 || side_wear > 0 {
                                    b.side_scrape_cd = 0.18;
                                    scrape_center = probe;
                                    let dust_mat = if side_mat == material::AIR {
                                        b.dominant_material
                                    } else {
                                        side_mat
                                    };
                                    scrape_dust.push((probe, dust_mat, b.vel));
                                    if side_wear > 0 {
                                        let keys: Vec<_> =
                                            b.sub_chunks.iter().map(|&(k, _, _)| k).collect();
                                        if b.wear_face_along(dir_xz, side_wear, &mut scrape_debris)
                                            > 0
                                        {
                                            old_keys = keys;
                                            remesh_body = true;
                                            let (nmin, nmax) = b.world_aabb();
                                            wmin_cur = nmin;
                                            wmax_cur = nmax;
                                        }
                                    }
                                    if side_depth > 0 {
                                        side_dir_xz = Some(dir_xz);
                                        side_erode_vox = side_depth;
                                        side_can_erode_stone = can_hard_side;
                                    }
                                }
                            }
                        }
                    }

                    let mut ground_erode_vox = 0;
                    let mut can_erode_stone = false;
                    if touching_ground && b.scrape_dist >= 0.35 && b.scrape_cd <= 0.0 {
                        b.scrape_dist = 0.0;
                        b.scrape_cd = 0.14;
                        // Ayak izinin 5 noktasından zemin malzemesini örnekle (tek nokta yerine
                        // karışık çim/toprak/taş zeminleri doğru temsil etsin).
                        let sample_y = (wmin_cur.y - 0.06) as f64;
                        let gx0 = wmin_cur.x;
                        let gx1 = wmax_cur.x;
                        let gz0 = wmin_cur.z;
                        let gz1 = wmax_cur.z;
                        let mut gnd_mat = material::AIR;
                        let mut hard_sum = 0.0f32;
                        let mut hard_max = 0.0f32;
                        let mut hard_cnt = 0usize;
                        for (fx, fz) in [
                            (0.5f32, 0.5f32),
                            (0.2, 0.2),
                            (0.8, 0.2),
                            (0.2, 0.8),
                            (0.8, 0.8),
                        ] {
                            let px = gx0 + (gx1 - gx0) * fx;
                            let pz = gz0 + (gz1 - gz0) * fz;
                            let m = sample_mat_at(DVec3::new(px as f64, sample_y, pz as f64));
                            if m != material::AIR {
                                if gnd_mat == material::AIR {
                                    gnd_mat = m;
                                }
                                let h = material::props(m).hardness.max(0.4);
                                hard_sum += h;
                                hard_max = hard_max.max(h);
                                hard_cnt += 1;
                            }
                        }
                        let gnd_hard = if hard_cnt > 0 {
                            let avg = hard_sum / hard_cnt as f32;
                            hard_max * 0.60 + avg * 0.40
                        } else {
                            1.2
                        };
                        let body_contact_h = b.contact_hardness_bottom().max(0.4);
                        let (depth, body_wear, can_hard) = scrape_material_response(
                            body_contact_h,
                            b.avg_toughness,
                            b.mass_kg,
                            gnd_hard,
                        );
                        ground_erode_vox = depth;
                        can_erode_stone = can_hard;
                        let ground_contact = Vec3::new(
                            (wmin_cur.x + wmax_cur.x) * 0.5,
                            wmin_cur.y,
                            (wmin_cur.z + wmax_cur.z) * 0.5,
                        );
                        if depth > 0 || body_wear > 0 {
                            scrape_dust.push((ground_contact, gnd_mat, b.vel));
                        }
                        if body_wear > 0 {
                            let keys: Vec<_> =
                                b.sub_chunks.iter().map(|&(k, _, _)| k).collect();
                            if b.wear_face_along(Vec3::NEG_Y, body_wear, &mut scrape_debris) > 0 {
                                if old_keys.is_empty() {
                                    old_keys = keys;
                                }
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
                                side_can_erode_stone,
                                can_erode_stone,
                                remesh_body,
                                dominant_material: b.dominant_material,
                            })
                        } else {
                            None
                        };

                    let mut subs = Vec::with_capacity(b.sub_chunks.len());
                    b.emit_moved_sub_chunks(&mut subs);
                    (subs, maybe_scrape, scrape_dust)
                };
                let body_empty = self.falling_bodies[i].voxels.is_empty();
                let remesh_ev = maybe_scrape.as_ref().is_some_and(|ev| ev.remesh_body);
                moved.extend(moved_subs);
                if !scrape_debris.is_empty() {
                    self.spawn_carve_debris(&scrape_debris, scrape_center);
                }
                for (dust_pos, dust_mat, dust_vel) in scrape_dust {
                    self.spawn_scrape_dust(dust_pos, dust_mat, dust_vel, 2);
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
                if self.falling_bodies[i].anchored {
                    // Dikili ağaç/köklü kütle: yalnızca hasar sonucu kök bağlantısı kopunca serbest bırakılır.
                    i += 1;
                    continue;
                }
                // Altındaki zemin veya alttaki blok sonradan kaldırıldıysa otomatik uyanıp tekrar düşsün!
                let (left, right) = self.falling_bodies.split_at_mut(i);
                let (b, right_rest) = right.split_first_mut().unwrap();
                let b_min_y = b.world_aabb().0.y;
                let is_solid_ext = |p: DVec3| -> bool {
                    if is_solid_at(p) {
                        return true;
                    }
                    left.iter().chain(right_rest.iter()).any(|o| {
                        o.resting
                            && !o.held
                            && o.crumble_stage == 0
                            && o.world_aabb().1.y <= b_min_y + 0.14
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
                            b.ground_contact_prev = false;
                            b.vel = Vec3::new(0.0, -0.35, 0.0);
                            b.age = 0.0;
                        }
                        Some((_sup_c, min_xz, max_xz)) => {
                            let w_com = b.world_com();
                            let dx = w_com.x - w_com.x.clamp(min_xz.x, max_xz.x);
                            let dz = w_com.z - w_com.z.clamp(min_xz.y, max_xz.y);
                            let up_y = (b.rot * Vec3::Y).y;
                            let allow_tip = !b.is_tall_elongated() || b.is_felled_tree || up_y.abs() > 0.08;
                            // Uyuyan cisim yalnızca gerçekten destek alanından tamamen taşarsa uyansın;
                            // küçük temas örnekleme/kenar farkları onu sonsuza dek uyandırıp titretmesin.
                            let wake_margin = (b.stability_margin() + 0.18).max(0.24);
                            if allow_tip && (dx * dx + dz * dz).sqrt() > wake_margin {
                                b.resting = false;
                                b.ground_contact_prev = false;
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
                let b_min_y = b.world_aabb().0.y;
                let is_solid_ext = |p: DVec3| -> bool {
                    if is_solid_at(p) {
                        return true;
                    }
                    left.iter().chain(right_rest.iter()).any(|o| {
                        o.resting
                            && !o.held
                            && o.crumble_stage == 0
                            && o.world_aabb().1.y <= b_min_y + 0.14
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
                        let center_hit = [0.0, -dy_off, dy_off].iter().any(|&oy| {
                            is_solid_at(DVec3::new(fx as f64, (fy + oy) as f64, fz as f64))
                        });
                        center_hit || b.front_hull_hits_solid(cand_origin, dir, &is_solid_at)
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
                let was_contact_prev = self.falling_bodies[i].ground_contact_prev;
                let is_first_contact = (hit_bot || hit_front) && !was_contact_prev;
                self.falling_bodies[i].ground_contact_prev = hit_bot || hit_front;
                self.falling_bodies[i].origin = next_origin;
                let speed = self.falling_bodies[i].vel.length();
                let impact_vel = self.falling_bodies[i].vel;
                // Darbe/aşınma enerjisi normal yöndeki gerçek çarpma hızından gelir; yatay
                // kayma her karede krater açmasın (o ayrı sürekli sürtünme aşınmasıyla işlenir).
                let impact_speed = if hit_bot && !hit_front {
                    impact_vel.y.abs()
                } else {
                    speed
                };
                let _avg_toughness = self.falling_bodies[i].avg_toughness;
                let _avg_hardness = self.falling_bodies[i].avg_hardness;
                let _dom_material = self.falling_bodies[i].dominant_material;
                let _frac_gen = self.falling_bodies[i].fracture_gen;
                let body_contact_h = self.falling_bodies[i].contact_hardness_bottom().max(0.4);
                let mass_kg = self.falling_bodies[i].mass_kg.max(1.0);
                // Çarpılan zemin/blok malzemesini örnekle (kar/kum/toprak/taş ayrımı!)
                let (bwmin, bwmax) = self.falling_bodies[i].world_aabb();
                let probe_pt = if hit_bot {
                    DVec3::new(
                        ((bwmin.x + bwmax.x) * 0.5) as f64,
                        (bwmin.y - 0.08) as f64,
                        ((bwmin.z + bwmax.z) * 0.5) as f64,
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
                // Darbe aşınması kütle-bağımsız sabit joule eşiği yerine malzeme cevabı +
                // çarpma hızına göre ölçeklenir; normal boyutlu bloklar da fırlatılınca/düşünce iz bırakır.
                let (base_depth, base_wear, base_can_hard) = scrape_material_response(
                    body_contact_h,
                    self.falling_bodies[i].avg_toughness,
                    mass_kg,
                    gnd_hard,
                );
                let impact_scale = if impact_speed > 1.2 {
                    let norm = (impact_speed / 10.0).clamp(0.0, 1.0);
                    let rise = ((impact_speed - 1.2) / 3.0).clamp(0.25, 1.0);
                    (0.35 + 0.65 * norm) * rise
                } else {
                    0.0
                };
                let mut can_erode_stone = base_can_hard && impact_speed >= 2.0;
                let mut erode_depth_vox = 0i32;
                let mut self_chip_layers: u16 = 0;
                if base_depth > 0 && impact_speed >= 1.2 && impact_scale > 0.0 {
                    let scaled = ((base_depth as f32) * impact_scale).round() as i32;
                    erode_depth_vox = scaled
                        .max(if impact_speed >= 2.0 { 1 } else { 0 })
                        .clamp(0, 6);
                }
                if base_wear > 0 && impact_speed >= 1.5 && impact_scale > 0.0 {
                    let layers = ((base_wear as f32) / 3.0 * impact_scale).ceil() as u16;
                    self_chip_layers = layers.clamp(1, 3);
                }
                let mut chipped_world: Vec<([f32; 3], u8)> = Vec::new();
                let mut shed_world: Vec<([f32; 3], u8, Vec3)> = Vec::new();
                let mut tree_segments: Vec<(
                    Vec3,
                    Vec3,
                    Vec<([u16; 3], u8)>,
                    Quat,
                    Vec3,
                    u8,
                    u16,
                )> = Vec::new();
                let mut remove_tree_parent = false;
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
                        side_impact_dir,
                        side_erode_vox,
                    ) = {
                        let (left, right) = self.falling_bodies.split_at_mut(i);
                        let (b, right_rest) = right.split_first_mut().unwrap();
                        let b_min_y = b.world_aabb().0.y;
                        let is_solid_ext = |p: DVec3| -> bool {
                            if is_solid_at(p) {
                                return true;
                            }
                            left.iter().chain(right_rest.iter()).any(|o| {
                                o.resting
                                    && !o.held
                                    && o.crumble_stage == 0
                                    && o.world_aabb().1.y <= b_min_y + 0.14
                                    && o.contains_world_point(p.x, p.y, p.z)
                            })
                        };
                        let mut remesh = false;
                        // Ağaç gövdesi bütün halde çarpar; çarpma anında dallar/yapraklar
                        // gövdeden kopup gövdenin hızını miras alarak düşer (animasyonlu dökülme).
                        let step = (b.voxels.len() / 512).max(1);
                        let is_tree_body = material::is_tree_part(b.dominant_material)
                            || b.voxels.iter().step_by(step).any(|&(_, m)| material::is_tree_part(m));
                        let has_tree_parts = b.voxels.iter().step_by(step).any(|&(_, m)| {
                            material::is_leaves(m) || material::is_tree_sheddable(m)
                        });
                        // Destekli pivot eğilmesi sırasında (ağaç dikilirken/yeni devrilirken)
                        // taç dökme/parçalama yapma; yalnızca ağacın ÜST GÖVDESİ gerçekten
                        // zemine değdiğinde tetikle. Kök teması tek başına yetmez (ağaç hâlâ
                        // havada eğiliyor olabilir).
                        let up_y = (b.rot * Vec3::Y).y.abs();
                        let tree_ground_impact = if is_tree_body && b.is_felled_tree {
                            let mut upper_contact = false;
                            // Tüm gövde voxellerini taramak yerine ~1024 yüzey örneğini kullan;
                            // üst üçte birlik (taç dahil) bölgenin en alçak noktası zemine değdi mi?
                            if up_y < 0.75 && !b.hull_samples.is_empty() {
                                let mut min_y = u16::MAX;
                                let mut max_y = 0u16;
                                for c in &b.hull_samples {
                                    min_y = min_y.min(c[1]);
                                    max_y = max_y.max(c[1]);
                                }
                                if max_y > min_y {
                                    let cutoff = min_y + ((max_y - min_y) * 2) / 3;
                                    let world_pivot = b.origin + b.com_local;
                                    let com = b.com_local;
                                    let rot = b.rot;
                                    let mut min_wy = f32::INFINITY;
                                    let mut min_wp = Vec3::ZERO;
                                    for c in &b.hull_samples {
                                        if c[1] < cutoff {
                                            continue;
                                        }
                                        let lp = Vec3::new(
                                            (c[0] as f32 + 0.5) * MICRO_VOXEL_M,
                                            (c[1] as f32 + 0.5) * MICRO_VOXEL_M,
                                            (c[2] as f32 + 0.5) * MICRO_VOXEL_M,
                                        );
                                        let wp = world_pivot + rot * (lp - com);
                                        if wp.y < min_wy {
                                            min_wy = wp.y;
                                            min_wp = wp;
                                        }
                                    }
                                    if min_wy.is_finite() {
                                        let probe = DVec3::new(
                                            min_wp.x as f64,
                                            (min_wp.y - MICRO_VOXEL_M * 0.9) as f64,
                                            min_wp.z as f64,
                                        );
                                        upper_contact = is_solid_ext(probe);
                                    }
                                }
                            }
                            upper_contact
                        } else {
                            is_tree_body
                                && ((is_first_contact && impact_speed >= 2.0)
                                    || (hit_bot
                                        && up_y < 0.28
                                        && (speed > 0.8 || b.ang_vel.length() > 0.5)))
                        };
                        if is_tree_body && has_tree_parts && tree_ground_impact {
                            let orig = b.origin;
                            let com = b.com_local;
                            let rot = b.rot;
                            let world_com = orig + com;
                            let body_vel = b.vel;
                            let body_ang = b.ang_vel;
                            let before_len = b.voxels.len();
                            let sample_stride = (before_len / 640).max(1);
                            let mut kept = Vec::with_capacity(before_len);
                            for (vi, &([lx, ly, lz], mat)) in b.voxels.iter().enumerate() {
                                if material::is_leaves(mat) || material::is_tree_sheddable(mat) {
                                    if vi % sample_stride == 0 {
                                        let lp = Vec3::new(
                                            (lx as f32 + 0.5) * MICRO_VOXEL_M,
                                            (ly as f32 + 0.5) * MICRO_VOXEL_M,
                                            (lz as f32 + 0.5) * MICRO_VOXEL_M,
                                        );
                                        let wp = world_com + rot * (lp - com);
                                        let inherited =
                                            body_vel + body_ang.cross(wp - world_com);
                                        shed_world.push((wp.to_array(), mat, inherited));
                                    }
                                } else {
                                    kept.push(([lx, ly, lz], mat));
                                }
                            }
                            if kept.len() < before_len && !kept.is_empty() {
                                b.voxels = kept;
                                b.normalize_and_rebuild_occupancy();
                                remesh = true;
                            }
                        }
                        // Devrilmiş ağaç yere değince bütün gövde belirli ölçülerde kütük
                        // parçalarına ayrılır; ebeveyn fizik gövdesi kaldırılır.
                        if tree_ground_impact
                            && is_tree_body
                            && b.is_felled_tree
                            && b.fracture_gen == 0
                            && !has_tree_parts
                            && b.voxels.len() >= 64
                        {
                            let segs = build_fallen_tree_log_segments(b);
                            if segs.len() >= 2 {
                                tree_segments = segs;
                                remove_tree_parent = true;
                                remesh = true;
                            }
                        }
                        if !is_tree_body && self_chip_layers > 0 && b.voxels.len() > 24 {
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
                                    // Coulomb teğetsel sürtünme impulsu: temas noktasındaki kayma
                                    // hem yatay hızı azaltır hem de gövdeye yuvarlanma spin kazandırır.
                                    let v_contact = b.vel + b.ang_vel.cross(r);
                                    let v_n_now = v_contact.dot(surface_n);
                                    let v_t = v_contact - surface_n * v_n_now;
                                    let vt_len = v_t.length();
                                    if vt_len > 1e-3 && j > 0.0 {
                                        let t_dir = v_t / vt_len;
                                        let rxt = r.cross(t_dir);
                                        let ang_t = b.world_inv_inertia_mul(rxt).dot(rxt);
                                        let j_stop = vt_len / (inv_mass + ang_t).max(1e-5);
                                        let mu = friction.clamp(0.05, 1.2);
                                        let j_t = j_stop.min(mu * j);
                                        if j_t > 1e-4 {
                                            let impulse = -t_dir * j_t;
                                            b.vel += impulse * inv_mass;
                                            b.ang_vel = (b.ang_vel
                                                + b.world_inv_inertia_mul(r.cross(impulse)))
                                            .clamp_length_max(6.0);
                                        }
                                    }
                                    if vn.abs() > 0.65 {
                                        b.sleep_timer = 0.0;
                                    }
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
                        // Duvara hızlı çarpma (`hit_front`): malzeme sertliği ve kinetik enerjiye göre
                        // ya duvara yatay krater/delik açar ya da fırlatılan bloğun ön yüzünü ezer/parçalar!
                        let mut side_impact_dir: Option<Vec3> = None;
                        let mut side_erode_vox: i32 = 0;
                        if hit_front && speed >= 3.5 && !b.held && b.voxels.len() > 24 {
                            let dir_xz = Vec3::new(impact_vel.x, 0.0, impact_vel.z).normalize_or_zero();
                            if dir_xz.length_squared() > 0.25 {
                                let probe_pt = b.origin
                                    + b.size_m * 0.5
                                    + dir_xz * (b.size_m.x.max(b.size_m.z) * 0.5 + 0.08);
                                let wall_mat = sample_mat_at(probe_pt.as_dvec3());
                                let wall_hard = if wall_mat == material::AIR || wall_mat == material::WATER {
                                    gnd_hard
                                } else {
                                    material::props(wall_mat).hardness.max(0.4)
                                };
                                let body_h = b.contact_hardness_bottom().max(0.4);
                                let wall_ratio = (body_h / wall_hard).clamp(0.25, 3.0);
                                let ke_wall = 0.5 * b.mass_kg * speed * speed;
                                if wall_ratio >= 1.15
                                    || (wall_ratio >= 0.85 && ke_wall >= 6_000.0 && speed >= 5.5)
                                {
                                    let depth = ((ke_wall / 1_200.0).powf(0.32) * wall_ratio)
                                        .round()
                                        .clamp(2.0, 10.0) as i32;
                                    side_impact_dir = Some(dir_xz);
                                    side_erode_vox = depth;
                                    if speed >= 7.0 && ke_wall >= 8_000.0 && wall_ratio >= 0.85 {
                                        can_erode_stone = true;
                                    }
                                    // Duvara gömülüp delerken lastik gibi geri sekme; kısmi ileri momentum koru
                                    if depth >= 4 {
                                        b.vel.x = impact_vel.x * 0.28;
                                        b.vel.z = impact_vel.z * 0.28;
                                    }
                                    // Aynı malzeme çarpışmasında kendi ön yüzünden de 1-2 katman dökülsün
                                    if wall_ratio < 1.20
                                        && b.wear_face_along(dir_xz, 1, &mut chipped_world) > 0
                                    {
                                        remesh = true;
                                    }
                                } else if wall_ratio < 0.85 && speed >= 4.5 {
                                    // Yumuşak blok sert duvara çarptı: duvar sağlam kalır, bloğun ön yüzü ezilir!
                                    let wear = if speed >= 9.0 { 3 } else { 2 };
                                    if b.wear_face_along(dir_xz, wear, &mut chipped_world) > 0 {
                                        remesh = true;
                                    }
                                }
                            }
                        }
                        // Yerde yuvarlanan/kayan gövde: yığılı 4+ cisim birbirine sürtünürken
                        // sürekli aşınma/remesh tetikleyip FPS'yi düşürmesin (yalnız gerçek hızda çalışır).
                        let mut sliding_abrade = false;
                        if !hit_bot || active_moving_count > 3 {
                            b.scrape_dist = 0.0;
                        } else if !b.held && b.voxels.len() > 24 {
                            let lin_spd = glam::Vec2::new(b.vel.x, b.vel.z).length();
                            let spin_contact_spd =
                                b.ang_vel.length() * (b.size_m.length() * 0.35).max(0.10);
                            let contact_motion = lin_spd.max(spin_contact_spd);
                            if contact_motion > 0.45 {
                                b.scrape_dist += contact_motion * step_dt;
                                if b.scrape_dist >= 0.40 {
                                    b.scrape_dist = 0.0;
                                    let (depth, body_wear, can_hard) =
                                        scrape_material_response(
                                            b.contact_hardness_bottom().max(0.4),
                                            b.avg_toughness,
                                            b.mass_kg,
                                            gnd_hard,
                                        );
                                    if depth > 0 || body_wear > 0 {
                                        erode_depth_vox = erode_depth_vox.max(depth);
                                        can_erode_stone |= can_hard;
                                        sliding_abrade = depth > 0 || body_wear > 0;
                                        if body_wear > 0
                                            && b.wear_face_along(
                                                Vec3::NEG_Y,
                                                body_wear,
                                                &mut chipped_world,
                                            ) > 0
                                        {
                                            remesh = true;
                                        }
                                    }
                                }
                            } else {
                                b.scrape_dist = 0.0;
                            }
                        }
                        // GERÇEK Ağırlık Merkezi (CoM) destek alanı kontrolü yalnızca zemin temasında (`hit_bot`) çalışır;
                        // havada dikey duvara çarpıldığında (`hit_front && !hit_bot`) bloğu duvara tırmandırma,
                        // yerçekimiyle duvar dibine doğal düşsün.
                        let still_tipping = if hit_bot || body_age_over {
                            b.step_support_tipping_with_friction(
                                step_dt,
                                &is_solid_ext,
                                friction,
                            )
                        } else {
                            if b.push_out_of_wall(&is_solid_ext).is_none() {
                                if let Some(dir_xz) = side_impact_dir {
                                    if b.any_bottom_voxel_penetrating(b.origin, &is_solid_ext) {
                                        b.origin.x -= dir_xz.x * 0.08;
                                        b.origin.z -= dir_xz.z * 0.08;
                                    }
                                }
                            }
                            b.resting = false;
                            false
                        };
                        let old_keys = if remesh {
                            b.sub_chunks.iter().map(|&(k, _, _)| k).collect()
                        } else {
                            Vec::new()
                        };
                        b.emit_moved_sub_chunks(&mut moved);
                        // Sürekli sürtünme aşınması ve gerçek darbe aşınması devrilme sırasında da işler;
                        // yalnızca düşük hızlı temas (dinlenme) krater açmaz.
                        let _ = still_tipping;
                        let emit_impact = remesh
                            || side_erode_vox > 0
                            || (sliding_abrade && erode_depth_vox > 0)
                            || (impact_speed >= 1.5 && erode_depth_vox > 0);
                        let footprint_occ = (emit_impact && erode_depth_vox > 0)
                            .then(|| Arc::clone(&b.occupancy));
                        (b.id, old_keys, b.origin, b.size_m, b.com_local, b.rot.to_array(), footprint_occ, b.dominant_material, remesh, emit_impact, side_impact_dir, side_erode_vox)
                    };
                    if !chipped_world.is_empty() {
                        self.spawn_carve_debris(&chipped_world, land_origin + size_m * 0.5);
                    }
                    if !shed_world.is_empty() {
                        self.spawn_tree_shed_debris(&shed_world);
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
                            side_impact_dir,
                            side_erode_vox,
                            shatter_all: false,
                            remesh_body,
                            dominant_material: dom_mat,
                            shatter_shards: tree_segments,
                            granular_pile: None,
                        });
                    }
                    if remove_tree_parent {
                        if i < self.falling_bodies.len() && self.falling_bodies[i].id == body_id {
                            self.falling_bodies.remove(i);
                        } else if let Some(pos) = self
                            .falling_bodies
                            .iter()
                            .position(|x| x.id == body_id)
                        {
                            self.falling_bodies.remove(pos);
                        }
                        continue;
                    }
                    i += 1;
            } else {
                let b = &mut self.falling_bodies[i];
                b.ground_contact_prev = false;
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

    /// İki dönmüş voksel gövdesinin gerçekten çakışıp çakışmadığını (AABB yerine voxel dolulukları)
    /// test eder. En fazla ~96 dış-kabuk merkezi örneğiyle O(1) hızlı dar-faz kontrolü yapar.
    fn bodies_voxels_overlap(a: &FallingClusterBody, b: &FallingClusterBody) -> bool {
        if a.voxels.is_empty() || b.voxels.is_empty() {
            return false;
        }
        let (sampler, other) = if a.hull_samples.len() <= b.hull_samples.len() {
            (a, b)
        } else {
            (b, a)
        };
        if sampler.hull_samples.is_empty() || other.voxels.is_empty() {
            return false;
        }
        let eps = (MICRO_VOXEL_M * 0.02) as f32;
        let inv_vox = 1.0 / MICRO_VOXEL_M as f32;
        let other_pivot = other.origin + other.com_local;
        let other_inv_rot = other.rot.inverse();
        let (omin, omax) = (
            Vec3::new(eps, eps, eps),
            other.size_m - Vec3::splat(eps),
        );
        let (oa_min, oa_max) = other.world_aabb();
        let sampler_pivot = sampler.origin + sampler.com_local;
        let step = (sampler.hull_samples.len() / 96).max(1);
        for &[lx, ly, lz] in sampler.hull_samples.iter().step_by(step) {
            let local_c = Vec3::new(
                (lx as f32 + 0.5) * MICRO_VOXEL_M as f32,
                (ly as f32 + 0.5) * MICRO_VOXEL_M as f32,
                (lz as f32 + 0.5) * MICRO_VOXEL_M as f32,
            );
            let wp = sampler_pivot + sampler.rot * (local_c - sampler.com_local);
            if wp.x < oa_min.x
                || wp.y < oa_min.y
                || wp.z < oa_min.z
                || wp.x > oa_max.x
                || wp.y > oa_max.y
                || wp.z > oa_max.z
            {
                continue;
            }
            let lp = other_inv_rot * (wp - other_pivot) + other.com_local;
            if lp.x <= omin.x
                || lp.y <= omin.y
                || lp.z <= omin.z
                || lp.x >= omax.x
                || lp.y >= omax.y
                || lp.z >= omax.z
            {
                continue;
            }
            let ix = (lp.x * inv_vox).floor() as i32;
            let iy = (lp.y * inv_vox).floor() as i32;
            let iz = (lp.z * inv_vox).floor() as i32;
            if other.occupancy.contains(ix, iy, iz) {
                return true;
            }
        }
        false
    }

    /// Hareketli fiziksel blokların birbiriyle ve uyuyan bloklarla kütle oranlı (voksel dar-fazlı) çarpışması.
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

                // Geniş AABB örtüşmesi çakışma demek değildir: gerçek voxel dar-fazı yoksa dokunma.
                if !Self::bodies_voxels_overlap(ba, bb) {
                    continue;
                }

                // Sadece gerçek bir çarpma hızı uyuyan gövdeyi uyandırır; yavaş temas/oturma
                // uyuyan gövdeyi dürtmez (aksi halde iki kütük birbirine değince sonsuz uyanma döngüsü olur).
                let vn = (bb.vel - ba.vel).dot(n_col);
                const PAIR_WAKE_SPEED: f32 = 0.8;
                if vn < -PAIR_WAKE_SPEED {
                    if ba.resting && !ba.anchored && !ba.held {
                        ba.resting = false;
                        ba.ground_contact_prev = false;
                        ba.age = 0.0;
                        ba.sleep_timer = 0.0;
                    }
                    if bb.resting && !bb.anchored && !bb.held {
                        bb.resting = false;
                        bb.ground_contact_prev = false;
                        bb.age = 0.0;
                        bb.sleep_timer = 0.0;
                    }
                }
                // Uyuyan (veya kenetli) gövde bu temas için hareketsiz destek gibi davranır.
                let a_free = !ba.resting;
                let b_free = !bb.resting;
                if !a_free && !b_free {
                    continue;
                }
                let inv_ma = if a_free { 1.0 / ba.mass_kg.max(1.0) } else { 0.0 };
                let inv_mb = if b_free { 1.0 / bb.mass_kg.max(1.0) } else { 0.0 };
                let inv_sum = inv_ma + inv_mb;
                if inv_sum <= 0.0 {
                    continue;
                }

                // Voxeller arasındaki gerçek iç içe geçme derinliğini bul (3 adım ikili arama: hızlı + kararlı).
                // Üst üste yığılmada alttaki gövde zemine değiyorsa onu aşağı itme, tüm yukarı ayrılmayı üsttekine ver.
                let orig_a = ba.origin;
                let orig_b = bb.origin;
                let (frac_a, frac_b) = if n_col.y > 0.5 && ba.ground_contact_prev && b_free {
                    (0.0, 1.0)
                } else if n_col.y < -0.5 && bb.ground_contact_prev && a_free {
                    (1.0, 0.0)
                } else {
                    (inv_ma / inv_sum, inv_mb / inv_sum)
                };
                let mut lo = 0.0f32;
                let mut hi = pen.clamp(0.002, 0.28) + 0.001;
                for _ in 0..3 {
                    let mid = (lo + hi) * 0.5;
                    ba.origin = orig_a - n_col * (mid * frac_a);
                    bb.origin = orig_b + n_col * (mid * frac_b);
                    if Self::bodies_voxels_overlap(ba, bb) {
                        lo = mid;
                    } else {
                        hi = mid;
                    }
                }
                let pen = hi.min(0.28);
                ba.origin = orig_a - n_col * (pen * frac_a);
                bb.origin = orig_b + n_col * (pen * frac_b);
                if a_free && frac_a > 0.0 && !ba.voxels.is_empty() {
                    ba.lift_out_of_solid(is_solid_at);
                }
                if b_free && frac_b > 0.0 && !bb.voxels.is_empty() {
                    bb.lift_out_of_solid(is_solid_at);
                }

                let mut changed = pen > 1e-4;
                if vn < 0.0 {
                    // Düşük hızlı üst üste yığılmada ve sert/ağır ezilmede sıçrama yok (restitution = 0.0).
                    let rel_spd = -vn;
                    let heavy_crush = rel_spd >= 4.0
                        && (ba.mass_kg > bb.mass_kg * 2.0
                            || bb.mass_kg > ba.mass_kg * 2.0
                            || (ba.avg_hardness - bb.avg_hardness).abs() >= 0.8);
                    let restitution = if a_free && b_free && rel_spd >= 2.2 && !heavy_crush {
                        0.06
                    } else {
                        0.0
                    };
                    let j = -(1.0 + restitution) * vn / inv_sum;
                    let impulse = n_col * j;
                    if a_free {
                        ba.vel -= impulse * inv_ma;
                    }
                    if b_free {
                        bb.vel += impulse * inv_mb;
                    }
                    // Teğet sürtünme (Coulomb): üst üste gelen bloklar kayıp titremek yerine tutunup otursun.
                    let rel_v = bb.vel - ba.vel;
                    let v_tan = rel_v - n_col * rel_v.dot(n_col);
                    let tan_spd = v_tan.length();
                    if tan_spd > 1e-4 {
                        let mu = FallingClusterBody::surface_friction(
                            ba.dominant_material,
                            bb.dominant_material,
                        );
                        let jt = (tan_spd / inv_sum).min(j * mu);
                        let f_imp = (v_tan / tan_spd) * jt;
                        if a_free {
                            ba.vel += f_imp * inv_ma;
                        }
                        if b_free {
                            bb.vel -= f_imp * inv_mb;
                        }
                    }
                    if rel_spd < 1.5 {
                        // Sakin yığılma teması: dönmeyi sönümle, fırlatma torku ekleme;
                        // üst üste duran gövdeler titremek yerine hızla uykuya geçsin.
                        if a_free {
                            ba.ang_vel *= 0.80;
                            if rel_spd < 0.35 && tan_spd < 0.30 && (bb.resting || bb.ground_contact_prev) {
                                ba.sleep_timer += 1.0 / 60.0;
                                if ba.sleep_timer >= 0.30 && ba.vel.length_squared() < 0.09 {
                                    ba.vel = Vec3::ZERO;
                                    ba.ang_vel = Vec3::ZERO;
                                    ba.resting = true;
                                }
                            }
                        }
                        if b_free {
                            bb.ang_vel *= 0.80;
                            if rel_spd < 0.35 && tan_spd < 0.30 && (ba.resting || ba.ground_contact_prev) {
                                bb.sleep_timer += 1.0 / 60.0;
                                if bb.sleep_timer >= 0.30 && bb.vel.length_squared() < 0.09 {
                                    bb.vel = Vec3::ZERO;
                                    bb.ang_vel = Vec3::ZERO;
                                    bb.resting = true;
                                }
                            }
                        }
                    } else {
                        let contact_pt = (a_min.max(b_min) + a_max.min(b_max)) * 0.5;
                        let torque_scale = if heavy_crush { 0.12 } else { 0.22 };
                        if a_free {
                            let com_a = ba.world_com();
                            ba.ang_vel = (ba.ang_vel
                                + ba.world_inv_inertia_mul((contact_pt - com_a).cross(-impulse))
                                    * torque_scale)
                            .clamp_length_max(2.6);
                        }
                        if b_free {
                            let com_b = bb.world_com();
                            bb.ang_vel = (bb.ang_vel
                                + bb.world_inv_inertia_mul((contact_pt - com_b).cross(impulse))
                                    * torque_scale)
                            .clamp_length_max(2.6);
                        }
                    }
                    changed = true;
                }
                if changed {
                    if a_free {
                        ba.emit_moved_sub_chunks(moved);
                    }
                    if b_free {
                        bb.emit_moved_sub_chunks(moved);
                    }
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
            held_unearth_s: 0.0,
            resting: false,
            anchored: false,
            is_felled_tree: false,
            break_drop_items: 0,
            ground_contact_prev: false,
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

    #[test]
    fn test_held_body_centers_com_on_aim_and_keeps_player_clearance() {
        // Tek voksel ama 8x8x8 kutu boyutlu asimetrik govde: CoM (0.03125) != size/2 (0.25).
        let voxels = vec![([0u16, 0, 0], material::STONE)];
        let mut sys = DebrisSystem::new(77);
        let mut b = make_sim_body(801, voxels, Vec3::new(0.0, 9.0, 1.5), [8, 8, 8], true);
        b.hold_dist = 3.0;
        sys.falling_bodies.push(b);

        let eye = Vec3::new(0.0, 10.0, 0.0);
        let fwd = Vec3::Z;
        for _ in 0..120 {
            sys.update_falling_bodies(1.0 / 60.0, eye, fwd, |_| false, |_| material::AIR);
        }
        let com = sys.falling_bodies[0].world_com();
        let target = eye + fwd * 3.0;
        assert!(
            (com - target).length() < 0.05,
            "Tutulan govdenin agirlik merkezi nisangah hedefinde olmali: com={com:?}, target={target:?}"
        );
    }

    #[test]
    fn test_held_body_pulls_closer_instead_of_climbing_tall_wall() {
        let mut voxels = Vec::new();
        for x in 0u16..4 {
            for y in 0u16..4 {
                for z in 0u16..4 {
                    voxels.push(([x, y, z], material::STONE));
                }
            }
        }
        let mut sys = DebrisSystem::new(88);
        let mut b = make_sim_body(802, voxels, Vec3::new(0.0, 1.675, 1.8), [4, 4, 4], true);
        b.hold_dist = 5.0;
        sys.falling_bodies.push(b);

        let eye = Vec3::new(0.0, 1.8, 0.0);
        let fwd = Vec3::Z;
        let wall_z = 3.0f32;
        let solid = |p: DVec3| -> bool {
            p.y <= 0.0
                || (p.x.abs() < 2.0 && p.z >= wall_z as f64 && p.z < (wall_z + 0.2) as f64 && p.y < 3.2)
        };
        for _ in 0..120 {
            sys.update_falling_bodies(
                1.0 / 60.0,
                eye,
                fwd,
                |p| solid(p),
                |p| if solid(p) { material::STONE } else { material::AIR },
            );
        }
        let com = sys.falling_bodies[0].world_com();
        assert!(
            com.z + 0.125 < wall_z + 0.02,
            "Yuksek duvarin uzerinden tirmanmamali, duvar onunde kalmali: com={com:?}"
        );
        assert!(
            com.z > 1.9,
            "Engelde blok oyuncuya dogru cekilmeli: com={com:?}"
        );
    }

    #[test]
    fn test_held_scrape_emits_dust_particles() {
        let mut voxels = Vec::new();
        for x in 0u16..4 {
            for y in 0u16..4 {
                for z in 0u16..4 {
                    voxels.push(([x, y, z], material::DIRT));
                }
            }
        }
        let mut sys = DebrisSystem::new(101);
        let mut held_body =
            make_sim_body(803, voxels, Vec3::new(0.0, 10.0, 2.5), [4, 4, 4], true);
        held_body.hold_dist = 2.5;
        sys.falling_bodies.push(held_body);
        for step in 0..12 {
            let yaw = step as f32 * 0.14;
            let fwd = Vec3::new(yaw.sin(), -0.18, yaw.cos()).normalize();
            sys.update_falling_bodies(
                1.0 / 60.0,
                Vec3::new(0.0, 10.6, 0.0),
                fwd,
                |p| p.y <= 10.0,
                |p| if p.y <= 10.0 { material::STONE } else { material::AIR },
            );
        }
        assert!(
            !sys.cubes.is_empty(),
            "Tas uzerinde surtulen blok toz/kiyik parcaciklari uretmeli"
        );
    }


    #[test]
    fn test_dropped_block_settles_flush_on_ground_and_raised_platform() {
        for floor_y in [0.0f32, 0.0625, 0.125] {
            let mut voxels = Vec::new();
            for x in 0u16..4 {
                for y in 0u16..4 {
                    for z in 0u16..4 {
                        voxels.push(([x, y, z], material::STONE));
                    }
                }
            }
            let mut sys = DebrisSystem::new(91);
            let mut b = make_sim_body(
                901,
                voxels,
                Vec3::new(0.0, floor_y + 1.0, 0.0),
                [4, 4, 4],
                false,
            );
            b.vel = Vec3::new(0.0, -8.0, 0.0);
            sys.falling_bodies.push(b);
            let solid = |p: DVec3| p.y <= floor_y as f64;
            for _ in 0..240 {
                sys.update_falling_bodies(
                    1.0 / 60.0,
                    Vec3::ZERO,
                    Vec3::Z,
                    |p| solid(p),
                    |p| if solid(p) { material::STONE } else { material::AIR },
                );
                if sys.falling_bodies[0].resting {
                    break;
                }
            }
            let body = &sys.falling_bodies[0];
            assert!(body.resting, "Blok zemine oturmus olmali (floor={floor_y})");
            let gap = (body.origin.y - floor_y).abs();
            assert!(
                gap < 0.005,
                "Blok zemine tam oturmali, havada kalmamali: origin.y={}, floor={floor_y}, gap={gap}",
                body.origin.y
            );
        }
    }


    #[test]
    fn test_newly_extracted_sphere_escapes_tight_cavity_to_hold_point() {
        let mut voxels = Vec::new();
        for x in 0u16..8 {
            for y in 0u16..8 {
                for z in 0u16..8 {
                    voxels.push(([x, y, z], material::STONE));
                }
            }
        }
        let center = Vec3::new(0.0, -0.1, 1.3);
        let origin = center - Vec3::splat(0.25);
        let mut sys = DebrisSystem::new(314);
        let mut b = make_sim_body(9901, voxels, origin, [8, 8, 8], true);
        b.hold_dist = 1.7;
        b.held_unearth_s = 0.35;
        sys.falling_bodies.push(b);

        // Zemin y<=0 dışında her yer katı; gövde tam oturduğu küre oyuğun içinde başlıyor.
        let cavity_r = 0.48f32;
        let solid = |p: DVec3| -> bool {
            if p.y > 0.0 {
                return false;
            }
            let c = DVec3::new(center.x as f64, center.y as f64, center.z as f64);
            (p - c).length() > cavity_r as f64
        };
        let eye = Vec3::new(0.0, 1.75, 0.0);
        let fwd = Vec3::new(0.0, -0.9, 0.436).normalize();
        for _ in 0..20 {
            sys.update_falling_bodies(
                1.0 / 60.0,
                eye,
                fwd,
                |p| solid(p),
                |p| if solid(p) { material::STONE } else { material::AIR },
            );
        }
        let body = &sys.falling_bodies[0];
        let com = body.world_com();
        assert!(body.held, "Koparilan kure elde tutulmaya devam etmeli");
        assert!(
            !solid(DVec3::new(com.x as f64, com.y as f64, com.z as f64)),
            "Kure oyuktan cikip bos havada tutulmali, com={com:?}"
        );
        assert!(
            (com - center).length() > 0.6,
            "Kure eski oyuk merkezinde sikisip kalmamali: com={com:?}, center={center:?}"
        );
    }


    #[test]
    fn test_scrape_material_response_is_hardness_toughness_and_mass_aware() {
        // Sert taş, yumuşak toprağı derin oyar; kendisi aşınmaz ve sert kayayı oyabilir.
        let (depth, wear, can_hard) = scrape_material_response(7.2, 1.9, 325.0, 2.0);
        assert!(depth >= 3, "Tas topragi belirgin oymali: depth={depth}");
        assert_eq!(wear, 0, "Tas toprakta kendini asindirmamali");
        assert!(can_hard, "Tas, kaya seviyesindeki zemini oyabilmeli");

        // Hafif ayni malzeme daha sig iz birakir.
        let (light_depth, _, _) = scrape_material_response(5.5, 1.35, 2.0, 2.0);
        let (heavy_depth, _, _) = scrape_material_response(5.5, 1.35, 600.0, 2.0);
        assert!(
            heavy_depth > light_depth,
            "Agir kütle daha derin asindirmali: hafif={light_depth}, agir={heavy_depth}"
        );

        // Yumusak govde sert zeminde: zemin oyulmaz, govde asinir; tok ahsap kardan az yipranir.
        let (snow_ground, snow_wear, snow_can) =
            scrape_material_response(0.9, 0.40, 20.0, 7.2);
        assert_eq!(snow_ground, 0, "Kar tasi oymamali");
        assert!(!snow_can);
        assert!(snow_wear >= 5, "Kar tas uzerinde hizla asinmali: {snow_wear}");
        let (wood_ground, wood_wear, _) =
            scrape_material_response(3.4, 2.1, 85.0, 7.2);
        assert_eq!(wood_ground, 0, "Ahsap tasi oymamali");
        assert!(wood_wear >= 1 && wood_wear < snow_wear, "Tok ahsap kardan az asinmali: wood={wood_wear}, snow={snow_wear}");

        // Tas, bazalta surtunurken kendisi hafifce asinir; bazalt tasi ezmez.
        let (stone_vs_basalt, basalt_wear, basalt_can) =
            scrape_material_response(7.2, 1.9, 325.0, 8.5);
        assert_eq!(stone_vs_basalt, 0);
        assert!(!basalt_can);
        assert!(basalt_wear <= 2, "Tas bazalta karsi sadece hafif asinmali: {basalt_wear}");
    }

    fn run_held_side_scrape(body_mat: u8, wall_mat: u8) -> (usize, usize, bool, bool) {
        let mut voxels = Vec::new();
        for x in 0u16..4 {
            for y in 0u16..4 {
                for z in 0u16..4 {
                    voxels.push(([x, y, z], body_mat));
                }
            }
        }
        // 4x4x4 = 0.25 m küp; merkezi (0, 5, 0) olacak şekilde origin.
        let origin = Vec3::new(-0.125, 5.0 - 0.125, -0.125);
        let mut sys = DebrisSystem::new(404);
        let mut b = make_sim_body(9910 + body_mat as i32, voxels, origin, [4, 4, 4], true);
        b.hold_dist = 1.6;
        sys.falling_bodies.push(b);
        let wall_z = 0.45f32;
        let is_solid = |p: DVec3| -> bool { p.z >= wall_z as f64 && p.y > -10.0 && p.y < 10.0 };
        let sample_mat = |p: DVec3| -> u8 {
            if is_solid(p) { wall_mat } else { material::AIR }
        };
        let eye = Vec3::new(0.0, 5.0, 3.0);
        let fwd = Vec3::NEG_Z;
        let mut side_events = 0usize;
        let mut max_side_depth = 0usize;
        let mut any_side_can_hard = false;
        let mut any_remesh = false;
        let before = sys.falling_bodies[0].voxels.len();
        for _ in 0..90 {
            let (_, _, scrapes) = sys.update_falling_bodies(
                1.0 / 60.0,
                eye,
                fwd,
                |p| is_solid(p),
                |p| sample_mat(p),
            );
            for sc in scrapes {
                if sc.side_dir_xz.is_some() {
                    side_events += 1;
                    max_side_depth = max_side_depth.max(sc.side_erode_vox as usize);
                    any_side_can_hard |= sc.side_can_erode_stone;
                }
                if sc.remesh_body {
                    any_remesh = true;
                }
            }
        }
        let lost = before.saturating_sub(sys.falling_bodies[0].voxels.len());
        (side_events, lost, any_side_can_hard, any_remesh)
    }

    #[test]
    fn test_side_scrape_hard_body_erodes_soft_wall_without_self_wear() {
        let (events, lost, _can_hard, remesh) =
            run_held_side_scrape(material::STONE, material::DIRT);
        assert!(events > 0, "Tas blok toprak duvara surtununce duvar oyulmali");
        assert!(lost == 0, "Tas blok yumusak duvarda kendini kaybetmemeli: lost={lost}");
        assert!(!remesh, "Tas blok yumusak duvarda remesh olmamali");
        let (h_events, h_lost, h_can, h_remesh) =
            run_held_side_scrape(material::BASALT, material::STONE);
        assert!(h_events > 0 && h_can, "Bazalt tas duvari oyabilmeli");
        assert!(!h_remesh && h_lost == 0, "Bazalt tas duvarda asinmamali");
    }

    #[test]
    fn test_side_scrape_soft_body_on_hard_wall_wears_body_not_wall() {
        let (events, lost, can_hard, remesh) =
            run_held_side_scrape(material::DIRT, material::STONE);
        assert_eq!(events, 0, "Toprak blok tas duvari oymamali");
        assert!(!can_hard);
        assert!(remesh && lost > 0, "Sert duvarda asinan govde yontulmali: lost={lost}");
        let (_, wood_lost, _, wood_remesh) =
            run_held_side_scrape(material::WOOD, material::STONE);
        assert!(wood_remesh, "Ahsap tas duvarda hafifce asinmali");
        assert!(wood_lost > 0);
    }


    #[test]
    fn test_same_material_rubs_wear_both_ground_and_held_body() {
        // Taş–taş: zemin 1 katman aşınır, taş blok da ince voksel kaybeder.
        let (stone_depth, stone_wear, stone_can) =
            scrape_material_response(7.2, 1.9, 325.0, 7.2);
        assert_eq!(stone_depth, 1, "Tas tastaki asinma sig olmali");
        assert!(stone_can, "Tas ayni sertlikteki tasi da asindirabilmeli");
        assert!(stone_wear >= 1, "Tas blok tas zeminde de ince asinmali: {stone_wear}");

        // Toprak–toprak: yumusak oldugu icin blok daha belirgin kaybeder.
        let (dirt_depth, dirt_wear, _) = scrape_material_response(2.0, 0.75, 22.0, 2.0);
        assert_eq!(dirt_depth, 1, "Toprak zeminde de 1 katman asinma olmali");
        assert!(dirt_wear >= 1, "Toprak blok toprakta asinmali: {dirt_wear}");

        // Tok ahsap ayni malzemede toprak/kardan daha zor yipranir.
        let (wood_depth, wood_wear, _) = scrape_material_response(3.4, 2.1, 85.0, 3.4);
        let (snow_depth, snow_wear, _) = scrape_material_response(0.9, 0.40, 7.0, 0.9);
        assert_eq!(wood_depth, 1);
        assert_eq!(snow_depth, 1);
        assert!(wood_wear <= 1, "Tok ahsap ayni malzemede cok yavas asinmali: {wood_wear}");
        assert!(snow_wear > wood_wear, "Kar ahsaptan hizli asinmali: kar={snow_wear}, ahsap={wood_wear}");
    }

    #[test]
    fn test_same_material_side_scrape_wears_both_stone_wall_and_stone_body() {
        let (events, lost, can_hard, remesh) =
            run_held_side_scrape(material::STONE, material::STONE);
        assert!(events > 0, "Tas blok tas duvara surtununce duvar oyulmali");
        assert!(can_hard, "Tas blok tas duvari asindirabilmeli");
        assert!(remesh && lost > 0, "Tas blok da ayni malzemede ince asinmali: lost={lost}");
    }


    #[test]
    fn test_large_body_collision_samples_stay_dense_and_held_body_clears_ground() {
        let n = 36u16;
        let mut voxels = Vec::with_capacity((n * n * n) as usize);
        for x in 0..n {
            for y in 0..n {
                for z in 0..n {
                    voxels.push(([x, y, z], material::STONE));
                }
            }
        }
        let size_m = Vec3::splat(n as f32 * MICRO_VOXEL_M);
        let mut sys = DebrisSystem::new(707);
        // 2.25 m'lik dev blok; göz zemine yakın ve ileri baktığında hedefin alt yarısı zemine girer.
        let origin = Vec3::new(-size_m.x * 0.5, 0.25 - size_m.y * 0.5, 1.775 - size_m.z * 0.5);
        let mut b = make_sim_body(9920, voxels, origin, [n, n, n], true);
        b.hold_dist = 1.775;
        assert!(
            b.hull_samples.len() >= 600,
            "Buyuk govdede carpisma ornekleri seyrek kalmamali: {}",
            b.hull_samples.len()
        );
        sys.falling_bodies.push(b);

        let eye = Vec3::new(0.0, 0.25, 0.0);
        let fwd = Vec3::Z;
        for _ in 0..60 {
            sys.update_falling_bodies(
                1.0 / 60.0,
                eye,
                fwd,
                |p| p.y <= 0.0,
                |p| if p.y <= 0.0 { material::STONE } else { material::AIR },
            );
        }
        let body = &sys.falling_bodies[0];
        let (wmin, _) = body.world_aabb();
        assert!(
            wmin.y >= -0.05,
            "Dev tutulan govde zemine gomulmemeli, taban y={}",
            wmin.y
        );
    }


    #[test]
    fn test_thrown_body_sliding_abrades_ground_periodically_not_every_frame() {
        let mut voxels = Vec::new();
        for x in 0u16..4 {
            for y in 0u16..4 {
                for z in 0u16..4 {
                    voxels.push(([x, y, z], material::STONE));
                }
            }
        }
        let mut sys = DebrisSystem::new(808);
        let mut b = make_sim_body(9950, voxels, Vec3::ZERO, [4, 4, 4], false);
        b.vel = Vec3::new(5.0, 0.0, 0.0);
        sys.falling_bodies.push(b);
        let solid = |p: DVec3| p.y <= 0.0;
        let mut eroded_events = 0usize;
        for _ in 0..24 {
            let (_, impacts, _) = sys.update_falling_bodies(
                1.0 / 60.0,
                Vec3::ZERO,
                Vec3::Z,
                |p| solid(p),
                |p| if solid(p) { material::DIRT } else { material::AIR },
            );
            eroded_events += impacts.iter().filter(|im| im.erode_depth_vox > 0).count();
        }
        assert!(
            eroded_events >= 1,
            "Yerde kayan tas blok toprak zemini asindirmali"
        );
        assert!(
            eroded_events <= 10,
            "Surekli kayma her karede krater acmamali, mesafeye bagli olmali: {eroded_events}"
        );
    }


    #[test]
    fn test_large_non_elongated_block_does_not_stay_locked_while_unstable() {
        let mut voxels = Vec::new();
        for x in 0u16..16 {
            for y in 0u16..4 {
                for z in 0u16..4 {
                    voxels.push(([x, y, z], material::STONE));
                }
            }
        }
        let mut sys = DebrisSystem::new(909);
        let mut b = make_sim_body(9960, voxels, Vec3::ZERO, [16, 4, 4], false);
        // Kısa ama büyük boyutlu kaya: eski "tall" kuralı yüzünden yan yatmış/eğik halde kilitleniyordu.
        b.size_m = Vec3::splat(5.0);
        b.rot = Quat::from_axis_angle(Vec3::X, std::f32::consts::FRAC_PI_2);
        b.resting = false;
        b.vel = Vec3::ZERO;
        sys.falling_bodies.push(b);
        let ledge_x = 0.10f64;
        let solid = |p: DVec3| p.y <= 0.0 && p.x <= ledge_x || p.y <= -0.6;
        for _ in 0..120 {
            sys.update_falling_bodies(
                1.0 / 60.0,
                Vec3::ZERO,
                Vec3::Z,
                |p| solid(p),
                |p| if solid(p) { material::STONE } else { material::AIR },
            );
        }
        let b = &sys.falling_bodies[0];
        let tilt = b.rot.angle_between(Quat::from_axis_angle(Vec3::X, std::f32::consts::FRAC_PI_2));
        assert!(
            !b.resting || tilt > 0.05 || b.origin.x > 0.1,
            "Buyuk kalas/ kaya kenarda kilitlenmemeli, devrilmeli/ kaymali (resting={}, tilt={tilt}, origin={:?})",
            b.resting,
            b.origin
        );
    }


    #[test]
    fn test_dropped_stone_block_impact_erodes_soft_ground() {
        let mut voxels = Vec::new();
        for x in 0u16..8 {
            for y in 0u16..8 {
                for z in 0u16..8 {
                    voxels.push(([x, y, z], material::STONE));
                }
            }
        }
        let mut sys = DebrisSystem::new(606);
        let mut b = make_sim_body(9970, voxels, Vec3::new(0.0, 5.0, 0.0), [8, 8, 8], false);
        b.vel = Vec3::new(0.0, -2.0, 0.0);
        sys.falling_bodies.push(b);
        let solid = |p: DVec3| p.y <= 0.0;
        let mut eroded = 0usize;
        let mut first_erode_frame: Option<usize> = None;
        for frame in 0..120 {
            let (_, impacts, _) = sys.update_falling_bodies(
                1.0 / 60.0,
                Vec3::ZERO,
                Vec3::Z,
                |p| solid(p),
                |p| if solid(p) { material::GRASS } else { material::AIR },
            );
            let n = impacts.iter().filter(|im| im.erode_depth_vox > 0).count();
            if n > 0 && first_erode_frame.is_none() {
                first_erode_frame = Some(frame);
            }
            eroded += n;
        }
        assert!(eroded >= 1, "Yukaridan dusen tas blok cimen zeminini asindirmali");
        assert!(
            first_erode_frame.is_some_and(|f| f <= 50),
            "Asinma ilk dusus carpismasinda gorulmeli, frame={first_erode_frame:?}"
        );
    }

    #[test]
    fn test_tilted_logs_with_overlapping_aabb_but_disjoint_voxels_do_not_fly_apart() {
        let mut voxels = Vec::new();
        for y in 0u16..24 {
            for x in 0u16..3 {
                for z in 0u16..3 {
                    voxels.push(([x, y, z], material::WOOD));
                }
            }
        }
        let rot = Quat::from_rotation_y(std::f32::consts::FRAC_PI_4);
        let mut a = make_sim_body(601, voxels.clone(), Vec3::new(0.0, 5.0, 0.0), [3, 24, 3], false);
        let mut b = make_sim_body(602, voxels, Vec3::new(0.15, 5.0, 0.15), [3, 24, 3], false);
        a.rot = rot;
        b.rot = rot;
        let mut sys = DebrisSystem::new(41);
        sys.falling_bodies.push(a);
        sys.falling_bodies.push(b);
        for _ in 0..30 {
            sys.update_falling_bodies(
                1.0 / 60.0,
                Vec3::new(0.0, 10.0, -10.0),
                Vec3::Z,
                // Havada: zemin teması yok, sadece düşüş + gövde-gövde dar-fazı test edilir.
                |_p| false,
                |_| material::GRASS,
            );
        }
        let a = sys.falling_bodies.iter().find(|x| x.id == 601).unwrap();
        let b = sys.falling_bodies.iter().find(|x| x.id == 602).unwrap();
        assert!(
            (a.origin.x).abs() < 1e-3 && (a.origin.z).abs() < 1e-3,
            "Voxelleri değmeyen eğik kütük AABB yüzünden itilmemeli: a=({:.3},{:.3})",
            a.origin.x,
            a.origin.z
        );
        assert!(
            (b.origin.x - 0.15).abs() < 1e-3 && (b.origin.z - 0.15).abs() < 1e-3,
            "Voxelleri değmeyen eğik kütük fırlamamalı: b=({:.3},{:.3})",
            b.origin.x,
            b.origin.z
        );
        assert!(
            a.vel.x.abs() < 1e-3 && a.vel.z.abs() < 1e-3 && b.vel.x.abs() < 1e-3 && b.vel.z.abs() < 1e-3,
            "Yatay çarpışma impulsu üretilmemeli"
        );
    }

    #[test]
    fn test_real_trunk_cluster_tips_over_and_splits() {
        for variant in 0..crate::space_trees::SPACE_TREE_VARIANTS {
            let cl = crate::space_trees::voxelize_tree_trunk_cluster(
                variant,
                Vec3::ZERO,
                1.0,
                0.0,
            )
            .expect("trunk cluster");
            let mut sys = DebrisSystem::new(70 + variant as u64);
            sys.register_falling_body(
                cl.origin,
                cl.size_m,
                Vec::new(),
                cl.voxel_count,
                cl.dominant_material,
                cl.voxels,
                Vec::new(),
                false,
                0.0,
            );
            let id = sys.last_body_id().unwrap();
            sys.mark_felled_tree(id);
            sys.apply_tree_tip_impulse(id, Vec3::new(1.0, 0.0, 0.0));
            let mut max_tilt = 0.0f32;
            let mut rest_after = None;
            let mut split = false;
            for frame in 0..600 {
                let (_m, impacts, _s) = sys.update_falling_bodies(
                    1.0 / 60.0,
                    Vec3::new(0.0, 10.0, -10.0),
                    Vec3::Z,
                    |p| p.y <= 0.0,
                    |_| material::GRASS,
                );
                if impacts.iter().any(|im| !im.shatter_shards.is_empty()) {
                    split = true;
                }
                if let Some(b) = sys.falling_bodies.iter().find(|b| b.id == id) {
                    let up_y = (b.rot * Vec3::Y).y.abs();
                    let tilt = up_y.clamp(-1.0, 1.0).acos();
                    max_tilt = max_tilt.max(tilt);
                    if b.resting && rest_after.is_none() {
                        rest_after = Some((frame, tilt));
                    }
                } else {
                    break;
                }
            }
            assert!(
                max_tilt > 1.2,
                "Gerçek ağaç gövdesi devrilmeli (varyant={variant}, max_tilt={max_tilt:.2}, rest={rest_after:?}, split={split})"
            );
            assert!(split, "Gerçek ağaç gövdesi yere çarpınca kütüklere ayrılmalı (varyant={variant})");
        }
    }

    #[test]
    fn test_detached_tree_trunk_tips_over_promptly() {
        let mut voxels = Vec::new();
        for y in 0u16..80 {
            for x in 0u16..3 {
                for z in 0u16..3 {
                    voxels.push(([x, y, z], material::WOOD));
                }
            }
        }
        let mut sys = DebrisSystem::new(7);
        let mut body = make_sim_body(5, voxels, Vec3::new(0.0, 0.0, 0.0), [3, 80, 3], false);
        body.is_felled_tree = true;
        body.break_drop_items = 4;
        sys.falling_bodies.push(body);
        sys.apply_tree_tip_impulse(5, Vec3::new(0.0, 0.0, -1.0));
        let mut max_tilt = 0.0f32;
        let mut last_up_y = 1.0f32;
        let mut split_up_y: Option<f32> = None;
        let mut segments: Vec<(Vec3, Vec3, Vec<([u16; 3], u8)>, Quat, Vec3, u8, u16)> = Vec::new();
        for _ in 0..360 {
            let had_parent = sys.falling_bodies.iter().any(|b| b.id == 5);
            if let Some(b) = sys.falling_bodies.iter().find(|b| b.id == 5) {
                last_up_y = (b.rot * Vec3::Y).y.abs();
            }
            let (_moved, impacts, _scrapes) = sys.update_falling_bodies(
                1.0 / 60.0,
                Vec3::new(0.0, 10.0, -10.0),
                Vec3::Z,
                |p| p.y <= 0.0,
                |_| material::GRASS,
            );
            for im in impacts {
                if !im.shatter_shards.is_empty() {
                    segments.extend(im.shatter_shards);
                }
            }
            if had_parent && !sys.falling_bodies.iter().any(|b| b.id == 5) {
                split_up_y = Some(last_up_y);
            }
            if let Some(b) = sys.falling_bodies.iter().find(|b| b.id == 5) {
                let up_y = (b.rot * Vec3::Y).y.abs();
                let tilt = up_y.clamp(-1.0, 1.0).acos();
                max_tilt = max_tilt.max(tilt);
            }
        }
        assert!(
            split_up_y.is_some_and(|u| u < 0.12),
            "Agac havada/egikken parcalanmamali; bolunme aninda up_y={split_up_y:?}"
        );
        assert!(
            max_tilt > 0.9,
            "Devrilen ağaç gövdesi zamanla yatmalı (max_tilt={max_tilt:.2})"
        );
        assert!(
            (3..=8).contains(&segments.len()),
            "Yere değen ağaç gövdesi 3..=8 kütük parçasına ayrılmalı (adet={})",
            segments.len()
        );
        let total_vox: usize = segments.iter().map(|s| s.2.len()).sum();
        let total_drops: u16 = segments.iter().map(|s| s.6).sum();
        assert!(
            (600..=720).contains(&total_vox),
            "Kütük parçaları gövde voxellerini korumalı (vox={total_vox})"
        );
        assert!(total_drops >= 4, "Kütük parçaları toplam ödülü korumalı (drop={total_drops})");
    }


    #[test]
    fn test_whole_tree_falls_heavily_without_ballooning_and_sheds_crown_on_impact() {
        let mut voxels = Vec::new();
        // 3x80x3 kalın gövde
        for y in 0u16..80 {
            for x in 0u16..3 {
                for z in 0u16..3 {
                    voxels.push(([x, y, z], material::WOOD));
                }
            }
        }
        // Üstte dallar ve yapraklar (bütün halde devrilmeli, çarpınca dökülmeli)
        for x in 3u16..11 {
            voxels.push(([x, 60, 1], material::TREE_OAK_BRANCH));
        }
        for y in 55u16..70 {
            for x in 3u16..12 {
                for z in 0u16..5 {
                    if !voxels.iter().any(|&(c, _)| c == [x, y, z]) {
                        voxels.push(([x, y, z], material::TREE_OAK_LEAF_A));
                    }
                }
            }
        }
        let initial_attached = voxels.len();
        let mut sys = DebrisSystem::new(11);
        let mut body = make_sim_body(9, voxels, Vec3::new(0.0, 0.0, 0.0), [12, 80, 5], false);
        body.is_felled_tree = true;
        body.break_drop_items = 6;
        let initial_com_y = body.world_com().y;
        sys.falling_bodies.push(body);
        sys.apply_tree_tip_impulse(9, Vec3::new(0.0, 0.0, -1.0));
        let mut max_tilt = 0.0f32;
        let mut max_com_y = initial_com_y;
        let mut early_crown_shed = false;
        let mut segments: Vec<(Vec3, Vec3, Vec<([u16; 3], u8)>, Quat, Vec3, u8, u16)> = Vec::new();
        for frame in 0..480 {
            let (_moved, impacts, _scrapes) = sys.update_falling_bodies(
                1.0 / 60.0,
                Vec3::new(0.0, 10.0, -10.0),
                Vec3::Z,
                |p| p.y <= 0.0,
                |_| material::GRASS,
            );
            for im in impacts {
                if !im.shatter_shards.is_empty() {
                    segments.extend(im.shatter_shards);
                }
            }
            let Some(b) = sys.falling_bodies.iter().find(|b| b.id == 9) else {
                break;
            };
            let up_y = (b.rot * Vec3::Y).y.abs();
            max_tilt = max_tilt.max(up_y.clamp(-1.0, 1.0).acos());
            max_com_y = max_com_y.max(b.world_com().y);
            if frame < 15
                && !b.voxels.iter().any(|&(_, m)| material::is_tree_sheddable(m))
            {
                early_crown_shed = true;
            }
        }
        assert!(
            max_tilt > 0.9,
            "Ağaç bütün halde yana yatmalı (max_tilt={max_tilt:.2})"
        );
        assert!(
            max_com_y <= initial_com_y + 0.35,
            "Ağaç balon gibi yukarı kalkmamalı (com_y {:.2} -> {:.2})",
            initial_com_y,
            max_com_y
        );
        assert!(
            !early_crown_shed,
            "Ağaç daha devrilmeden taç/dallar dökülmemeli"
        );
        assert!(
            (3..=8).contains(&segments.len()),
            "Yere değen ağaç gövdesi 3..=8 kütük parçasına ayrılmalı (adet={})",
            segments.len()
        );
        let seg_vox: usize = segments.iter().map(|s| s.2.len()).sum();
        let total_drops: u16 = segments.iter().map(|s| s.6).sum();
        assert!(
            seg_vox >= 600 && seg_vox < initial_attached,
            "Kütük parçaları gövde voxellerini korumalı (vox={seg_vox}/{initial_attached})"
        );
        assert!(
            total_drops >= 6,
            "Kütük parçalarının toplam ödülü korunmalı (drop={total_drops})"
        );
        assert!(
            segments
                .iter()
                .all(|s| s.2.iter().all(|&(_, m)| !material::is_tree_sheddable(m))),
            "Kütük parçalarında dal/yaprak kalmamalı"
        );
    }




    #[test]
    fn test_log_on_uneven_terrain_settles_and_stays_asleep() {
        let mut voxels = Vec::new();
        for y in 0u16..24 {
            for x in 0u16..4 {
                for z in 0u16..4 {
                    voxels.push(([x, y, z], material::WOOD));
                }
            }
        }
        let mut body = make_sim_body(502, voxels, Vec3::new(0.0, 1.2, 0.0), [4, 24, 4], false);
        body.sub_chunks.push(((0, -950_000, 2, 2), Vec3::ZERO, 2.0));
        let mut sys = DebrisSystem::new(32);
        sys.falling_bodies.push(body);
        let ground = |p: DVec3| p.y <= (p.x * 0.45).sin() as f64 * 0.06;
        for _ in 0..900 {
            sys.update_falling_bodies(
                1.0 / 60.0,
                Vec3::new(0.0, 5.0, -5.0),
                Vec3::Z,
                |p| ground(p),
                |_| material::GRASS,
            );
        }
        let log = sys
            .falling_bodies
            .iter()
            .find(|b| b.id == 502)
            .expect("Kütük gövdesi kaybolmamalı");
        assert!(log.resting, "Hafif engebeli zeminde kütük uyumalı");
        let origin = log.origin;
        let rot = log.rot;
        let mut moved = 0usize;
        for _ in 0..600 {
            let (m, _, _) = sys.update_falling_bodies(
                1.0 / 60.0,
                Vec3::new(0.0, 5.0, -5.0),
                Vec3::Z,
                |p| ground(p),
                |_| material::GRASS,
            );
            moved += m.len();
        }
        let log = sys
            .falling_bodies
            .iter()
            .find(|b| b.id == 502)
            .expect("Kütük gövdesi kaybolmamalı");
        assert!(log.resting && moved == 0, "Engebeli zeminde de uyuyan kütük sabit kalmalı");
        assert!(
            (log.origin - origin).length() < 1e-4 && log.rot.angle_between(rot) < 1e-4,
            "Uyuyan kütük engebeli zeminde de kımıldamamalı"
        );
    }

    #[test]
    fn test_two_touching_clusters_settle_without_perpetual_wake_loop() {
        let mut vox = Vec::new();
        for x in 0u16..6 {
            for y in 0u16..6 {
                for z in 0u16..6 {
                    vox.push(([x, y, z], material::WOOD));
                }
            }
        }
        // Alt blok zeminde; üst blok hafif kayık ve 6 cm yukarıda: temas edip oturmalı.
        let a = make_sim_body(701, vox.clone(), Vec3::new(0.0, 0.0, 0.0), [6, 6, 6], false);
        let b = make_sim_body(
            702,
            vox,
            Vec3::new(0.08, 0.375 + 0.06, 0.0),
            [6, 6, 6],
            false,
        );
        let mut sys = DebrisSystem::new(41);
        sys.falling_bodies.push(a);
        sys.falling_bodies.push(b);
        let ground = |p: DVec3| p.y <= 0.0;
        for _ in 0..720 {
            sys.update_falling_bodies(
                1.0 / 60.0,
                Vec3::new(0.0, 5.0, -5.0),
                Vec3::Z,
                |p| ground(p),
                |_| material::GRASS,
            );
        }
        for id in [701, 702] {
            let body = sys
                .falling_bodies
                .iter()
                .find(|c| c.id == id)
                .expect("Vucut kaybolmamali");
            assert!(
                body.resting,
                "Temas eden kutu {id} 12 sn sonra uyumus olmali (resting=false)"
            );
        }
        let rest: Vec<(Vec3, Quat)> = sys
            .falling_bodies
            .iter()
            .map(|c| (c.origin, c.rot))
            .collect();
        let mut moved_total = 0usize;
        for _ in 0..300 {
            let (moved, _, _) = sys.update_falling_bodies(
                1.0 / 60.0,
                Vec3::new(0.0, 5.0, -5.0),
                Vec3::Z,
                |p| ground(p),
                |_| material::GRASS,
            );
            moved_total += moved.len();
        }
        assert_eq!(
            moved_total, 0,
            "Oturmus iki temas eden kutu 5 sn boyunca birbirini uyandirip hareket etmemeli"
        );
        for (i, body) in sys.falling_bodies.iter().enumerate() {
            assert!(
                (body.origin - rest[i].0).length() < 1e-4
                    && body.rot.angle_between(rest[i].1) < 1e-4,
                "Uyuyan temasli kutu sabit kalmali"
            );
        }
    }

    #[test]
    fn test_anchored_cluster_never_wakes_on_impact() {
        let mut vox = Vec::new();
        for x in 0u16..6 {
            for y in 0u16..3 {
                for z in 0u16..6 {
                    vox.push(([x, y, z], material::WOOD));
                }
            }
        }
        let mut anchored =
            make_sim_body(711, vox.clone(), Vec3::new(0.0, 0.0, 0.0), [6, 3, 6], false);
        anchored.anchored = true;
        anchored.resting = true;
        let anchored_origin = anchored.origin;
        let falling = make_sim_body(
            712,
            vox,
            Vec3::new(0.0, 0.9, 0.0),
            [6, 6, 6],
            false,
        );
        let mut sys = DebrisSystem::new(42);
        sys.falling_bodies.push(anchored);
        sys.falling_bodies.push(falling);
        let ground = |p: DVec3| p.y <= 0.0;
        for _ in 0..600 {
            sys.update_falling_bodies(
                1.0 / 60.0,
                Vec3::new(0.0, 5.0, -5.0),
                Vec3::Z,
                |p| ground(p),
                |_| material::GRASS,
            );
        }
        let a = sys
            .falling_bodies
            .iter()
            .find(|c| c.id == 711)
            .expect("Kenetli kok kutugu kaybolmamali");
        assert!(a.resting && a.anchored, "Kenetli govde asla uyanmamali");
        assert!(
            (a.origin - anchored_origin).length() < 1e-5,
            "Kenetli govde carpmayla yerinden oynamamali"
        );
        let b = sys
            .falling_bodies
            .iter()
            .find(|c| c.id == 712)
            .expect("Dusen govde kaybolmamali");
        assert!(b.resting, "Ustune dusen govde kenetli govdede oturup uyumali");
    }

    #[test]
    fn test_resting_log_freezes_and_stays_asleep_without_interaction() {
        let mut voxels = Vec::new();
        for y in 0u16..24 {
            for x in 0u16..3 {
                for z in 0u16..3 {
                    voxels.push(([x, y, z], material::WOOD));
                }
            }
        }
        let mut body = make_sim_body(501, voxels, Vec3::new(0.0, 1.5, 0.0), [3, 24, 3], false);
        body.sub_chunks.push(((0, -950_000, 1, 1), Vec3::ZERO, 2.0));
        let mut sys = DebrisSystem::new(31);
        sys.falling_bodies.push(body);
        let ground = |p: DVec3| p.y <= 0.0;
        // Düşüp oturması için 10 saniye simüle et.
        for _ in 0..600 {
            sys.update_falling_bodies(
                1.0 / 60.0,
                Vec3::new(0.0, 5.0, -5.0),
                Vec3::Z,
                |p| ground(p),
                |_| material::GRASS,
            );
        }
        let log = sys
            .falling_bodies
            .iter()
            .find(|b| b.id == 501)
            .expect("Kütük gövdesi kaybolmamalı");
        assert!(log.resting, "Kütük zemine oturup uyumalı (resting=false kaldı)");
        let rest_origin = log.origin;
        let rest_rot = log.rot;
        let mut moved_while_resting = 0usize;
        let mut impacts_while_resting = 0usize;
        for _ in 0..600 {
            let (moved, impacts, _) = sys.update_falling_bodies(
                1.0 / 60.0,
                Vec3::new(0.0, 5.0, -5.0),
                Vec3::Z,
                |p| ground(p),
                |_| material::GRASS,
            );
            moved_while_resting += moved.len();
            impacts_while_resting += impacts.len();
        }
        let log = sys
            .falling_bodies
            .iter()
            .find(|b| b.id == 501)
            .expect("Kütük gövdesi kaybolmamalı");
        assert!(
            log.resting,
            "Etkileşim olmadan kütük 10 saniye daha uyanık kalmamalı"
        );
        assert_eq!(
            moved_while_resting, 0,
            "Uyuyan kütük etkileşim olmadan GPU transformu üretmemeli"
        );
        assert_eq!(
            impacts_while_resting, 0,
            "Uyuyan kütük etkileşim olmadan çarpma/remesh üretmemeli"
        );
        assert!(
            (log.origin - rest_origin).length() < 1e-4
                && log.rot.angle_between(rest_rot) < 1e-4,
            "Uyuyan kütük konumu ve dönüşü sabit kalmalı (origin={:?}->{:?})",
            rest_origin,
            log.origin
        );
    }

}
