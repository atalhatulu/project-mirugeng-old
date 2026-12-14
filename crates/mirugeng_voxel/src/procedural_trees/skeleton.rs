use glam::{Vec3, Vec3Swizzles};
use crate::{hash3_f32, material};
use super::{
    dist_sq_point_segment, rng_f32, sample_tree_dims, value_noise_3d, LeafShelf, ProcTreeKind,
    TreeSkeleton,
};

pub fn build_tree_skeleton(kind: ProcTreeKind, tree_seed: u64, voxel_m: f32) -> TreeSkeleton {
    let (trunk_mat, leaf_mat, base_r, base_yaw, lean_x, lean_z, height, mut rng) =
        sample_tree_dims(kind, tree_seed);
    let r0 = base_r.max(voxel_m * 0.58);
    let min_twig_r = (voxel_m * 0.48).max(0.11);
    let mut trunk_segs = Vec::with_capacity(64);
    let mut leaf_shelves = Vec::with_capacity(48);
    let mut willow_strands = Vec::new();

    let mut max_r = 2.5f32;
    let mut max_y = height;

    // 1. Ana gövde
    let trunk_top_frac = match kind {
        ProcTreeKind::Pine => 0.90,
        ProcTreeKind::Redwood => 0.94,
        ProcTreeKind::Palm => 0.90,
        ProcTreeKind::Birch => 0.78,
        ProcTreeKind::Jungle => 0.64,
        ProcTreeKind::Acacia => 0.54,
        ProcTreeKind::Cherry => 0.46,
        _ => 0.56,
    };
    let wiggle_amp = match kind {
        ProcTreeKind::Pine => 0.16,
        ProcTreeKind::Redwood => 0.08,
        ProcTreeKind::Acacia => 0.52,
        ProcTreeKind::Cherry => 0.42,
        ProcTreeKind::Jungle => 0.28,
        _ => 0.34,
    };
    let (eff_lean_x, eff_lean_z) = if kind == ProcTreeKind::Redwood {
        (lean_x * 0.28, lean_z * 0.28)
    } else {
        (lean_x, lean_z)
    };
    let mut prev = Vec3::ZERO;
    if kind == ProcTreeKind::Palm {
        // Palmiye: tek ince, zarif S-kıvrımlı gövde
        let sweep_dir = Vec3::new(base_yaw.cos(), 0.0, base_yaw.sin());
        let perp_dir = Vec3::new(-sweep_dir.z, 0.0, sweep_dir.x);
        let sweep_len = 1.10 + rng_f32(&mut rng) * 1.15;
        let segs = 7usize;
        for s in 1..=segs {
            let f = s as f32 / segs as f32;
            let y = height * trunk_top_frac * f;
            let curve = (f * 1.55).sin() * sweep_len * 0.55 + f * sweep_len * 0.45;
            let sway = (f * 2.6).sin() * 0.16;
            let next = sweep_dir * curve + perp_dir * sway + Vec3::Y * y;
            let ra = if s == 1 {
                r0 * 1.24
            } else {
                (r0 * (1.0 - (f - 1.0 / segs as f32) * 0.42)).max(min_twig_r)
            };
            let rb = (r0 * (1.0 - f * 0.44)).max(min_twig_r);
            trunk_segs.push((prev, next, ra, rb));
            max_r = max_r.max(next.xz().length() + ra + 0.35);
            max_y = max_y.max(next.y + 0.5);
            prev = next;
        }
    } else {
        let segs = if kind == ProcTreeKind::Redwood { 6usize } else { 5usize };
        for s in 1..=segs {
            let f = s as f32 / segs as f32;
            let y = height * trunk_top_frac * f;
            let wiggle_x = (f * 3.7 + base_yaw).sin() * wiggle_amp * f;
            let wiggle_z = (f * 3.1 + base_yaw).cos() * wiggle_amp * f;
            let next = Vec3::new(eff_lean_x * y + wiggle_x, y, eff_lean_z * y + wiggle_z);
            let (ra, rb) = if kind == ProcTreeKind::Redwood {
                let prev_f = (s - 1) as f32 / segs as f32;
                let r_a = if s == 1 {
                    r0 * 1.48
                } else {
                    (r0 * (1.06 - prev_f * 0.78)).max(min_twig_r)
                };
                let r_b = (r0 * (1.06 - f * 0.80)).max(min_twig_r);
                (r_a, r_b)
            } else {
                let r_a = r0 * (1.0 - (f - 1.0 / segs as f32) * 0.52);
                let r_b = (r0 * (1.0 - f * 0.58)).max(min_twig_r);
                (r_a, r_b)
            };
            trunk_segs.push((prev, next, ra, rb));
            max_r = max_r.max(next.xz().length() + ra + 0.30);
            max_y = max_y.max(next.y + 0.5);
            prev = next;
        }
    }
    let trunk_tip = prev;

    // 2. Güçlü, iki segmentli kıvrımlı yüzey/payanda kökleri (eğimde havada kalmaz!)
    let root_cnt = match kind {
        ProcTreeKind::Birch => 3,
        ProcTreeKind::Palm => 4,
        ProcTreeKind::Jungle => 6,
        ProcTreeKind::Redwood => 7,
        _ => 4 + (rng_f32(&mut rng) * 2.0) as usize,
    };
    for ri in 0..root_cnt {
        let ang = base_yaw
            + (ri as f32 / root_cnt as f32) * std::f32::consts::TAU
            + (rng_f32(&mut rng) - 0.5) * 0.45;
        let len = (0.95 + rng_f32(&mut rng) * 0.95)
            * match kind {
                ProcTreeKind::Birch => 0.62,
                ProcTreeKind::Palm => 0.56,
                ProcTreeKind::Jungle => 1.55,
                ProcTreeKind::Redwood => 1.72,
                _ => 1.05,
            };
        let root_h = match kind {
            ProcTreeKind::Redwood => 2.10 + rng_f32(&mut rng) * 1.05,
            ProcTreeKind::Jungle => 1.45 + rng_f32(&mut rng) * 0.65,
            ProcTreeKind::Palm => 0.44 + rng_f32(&mut rng) * 0.18,
            _ => 0.78 + rng_f32(&mut rng) * 0.36,
        };
        let a = Vec3::new(0.0, root_h, 0.0);
        let mid = Vec3::new(ang.cos() * len * 0.52, root_h * 0.32, ang.sin() * len * 0.52);
        let b = Vec3::new(ang.cos() * len, -0.22, ang.sin() * len);
        trunk_segs.push((a, mid, r0 * 0.68, r0 * 0.46));
        trunk_segs.push((mid, b, r0 * 0.46, (voxel_m * 0.48).max(0.14)));
        max_r = max_r.max(b.xz().length() + 0.35);
    }

    let mut seed_idx = 101i32;
    let mut push_shelf =
        |center: Vec3, dir_hint: Vec3, up_hint: Vec3, rx: f32, ry: f32, rz: f32, droop: f32| {
            seed_idx = seed_idx.wrapping_add(37);
            let shelf = LeafShelf::new(
                center,
                dir_hint,
                up_hint,
                Vec3::new(rx, ry, rz),
                droop,
                seed_idx,
            );
            max_r = max_r.max(center.xz().length() + shelf.aabb_half.x.max(shelf.aabb_half.z) + 0.25);
            max_y = max_y.max(center.y + shelf.aabb_half.y + 0.25);
            leaf_shelves.push(shelf);
        };

    if kind == ProcTreeKind::Palm {
        // Palmiye: tepe göbeğinden dışa yayılan ve uçlara doğru hafif sarkan uzun yaprak yelpazeleri
        push_shelf(
            trunk_tip + Vec3::Y * 0.28,
            Vec3::new(base_yaw.cos(), 0.0, base_yaw.sin()),
            Vec3::Y,
            0.48,
            0.34,
            0.48,
            0.05,
        );

        let spokes = 7 + (rng_f32(&mut rng) * 3.0) as usize;
        for fi in 0..spokes {
            let ang = base_yaw
                + (fi as f32 / spokes as f32) * std::f32::consts::TAU
                + (rng_f32(&mut rng) - 0.5) * 0.24;
            let dir = Vec3::new(ang.cos(), 0.0, ang.sin());
            let frond_len = 2.65 + rng_f32(&mut rng) * 1.05;
            let rib_end = trunk_tip + dir * (frond_len * 0.28) + Vec3::Y * 0.34;
            trunk_segs.push((
                trunk_tip,
                rib_end,
                (r0 * 0.34).max(min_twig_r),
                min_twig_r,
            ));

            // 3 kademeli yay çizen ve uca doğru sarkan palmiye yaprağı
            let rise_up = (Vec3::Y - dir * 0.36).normalize();
            let mid_up = (Vec3::Y + dir * 0.14).normalize();
            let tip_up = (Vec3::Y + dir * 0.54).normalize();
            push_shelf(
                trunk_tip + dir * (frond_len * 0.28) + Vec3::Y * (0.44 + rng_f32(&mut rng) * 0.14),
                dir,
                rise_up,
                frond_len * 0.25,
                0.22,
                0.50,
                0.12,
            );
            push_shelf(
                trunk_tip + dir * (frond_len * 0.60) + Vec3::Y * (0.36 + rng_f32(&mut rng) * 0.16),
                dir,
                mid_up,
                frond_len * 0.26,
                0.21,
                0.54,
                0.30,
            );
            push_shelf(
                trunk_tip + dir * (frond_len * 0.90) + Vec3::Y * (-0.22 + rng_f32(&mut rng) * 0.16),
                dir,
                tip_up,
                frond_len * 0.22,
                0.20,
                0.38,
                0.42,
            );
        }

        // Üst taç: daha dik yükselen 4 kısa genç palmiye yaprağı
        for ui in 0..4 {
            let ang = base_yaw + 0.42 + (ui as f32 / 4.0) * std::f32::consts::TAU
                + (rng_f32(&mut rng) - 0.5) * 0.25;
            let dir = Vec3::new(ang.cos(), 0.0, ang.sin());
            let ulen = 1.65 + rng_f32(&mut rng) * 0.45;
            let up_tilt = (Vec3::Y * 0.88 - dir * 0.47).normalize();
            push_shelf(
                trunk_tip + dir * (ulen * 0.42) + Vec3::Y * (0.72 + rng_f32(&mut rng) * 0.18),
                dir,
                up_tilt,
                ulen * 0.34,
                0.22,
                0.42,
                0.16,
            );
            push_shelf(
                trunk_tip + dir * (ulen * 0.84) + Vec3::Y * (0.82 + rng_f32(&mut rng) * 0.18),
                dir,
                (Vec3::Y + dir * 0.25).normalize(),
                ulen * 0.28,
                0.20,
                0.34,
                0.28,
            );
        }
    } else if kind == ProcTreeKind::Pine || kind == ProcTreeKind::Redwood {
        // Çam & Dev Sekoya: katmanlı konik iğne yapraklı taç
        let is_redwood = kind == ProcTreeKind::Redwood;
        let tiers = if is_redwood {
            10 + (rng_f32(&mut rng) * 2.0) as usize
        } else {
            8 + (rng_f32(&mut rng) * 2.0) as usize
        };
        let golden = 2.399_963_2f32;
        for ti in 0..tiers {
            let f = ti as f32 / tiers.max(1) as f32;
            let y = if is_redwood {
                height * (0.42 + f * 0.54)
            } else {
                height * (0.28 + f * 0.66)
            };
            let wiggle_x = (f * 3.7 + base_yaw).sin() * wiggle_amp * f;
            let wiggle_z = (f * 3.1 + base_yaw).cos() * wiggle_amp * f;
            let start = Vec3::new(eff_lean_x * y + wiggle_x, y, eff_lean_z * y + wiggle_z);
            let tier_reach = if is_redwood {
                (3.85 * (1.0 - f * 0.76) + (rng_f32(&mut rng) - 0.5) * 0.40).max(0.82)
            } else {
                (3.65 * (1.0 - f * 0.76) + (rng_f32(&mut rng) - 0.5) * 0.44).max(0.80)
            };
            let spokes = if is_redwood {
                if f < 0.60 { 5 } else { 4 }
            } else if f < 0.55 {
                4
            } else {
                3
            };

            for si in 0..spokes {
                let ang = base_yaw
                    + (ti as f32 * 1.18)
                    + si as f32 * golden
                    + (rng_f32(&mut rng) - 0.5) * 0.36;
                let dir = Vec3::new(ang.cos(), 0.0, ang.sin());
                let side = Vec3::new(-dir.z, 0.0, dir.x);
                let blen = tier_reach * (0.80 + rng_f32(&mut rng) * 0.34);

                // Seviye 1: Ana kol (dirsekli, hafif aşağı sarkan)
                let mid_dy = -0.15 - (1.0 - f) * 0.14;
                let mid = start + dir * (blen * 0.55) + Vec3::Y * mid_dy;
                let tip_dy = -0.44 - (1.0 - f) * 0.28 + rng_f32(&mut rng) * 0.20;
                let tip = start + dir * blen + Vec3::Y * tip_dy;
                let br_r = (r0 * if is_redwood { 0.24 } else { 0.36 }).max(min_twig_r);
                trunk_segs.push((start, mid, br_r, (br_r * 0.72).max(min_twig_r)));
                trunk_segs.push((mid, tip, (br_r * 0.72).max(min_twig_r), min_twig_r));

                let arm_len = (blen * if is_redwood { 0.44 } else { 0.40 }).clamp(0.46, 1.28);
                let arm_w = (arm_len * if is_redwood { 0.46 } else { 0.38 }).clamp(0.28, 0.62);
                let arm_h = if is_redwood {
                    0.32 + rng_f32(&mut rng) * 0.12
                } else {
                    0.28 + rng_f32(&mut rng) * 0.10
                };
                push_shelf(
                    start.lerp(tip, 0.64) + Vec3::Y * 0.14,
                    dir,
                    Vec3::Y,
                    arm_len,
                    arm_h,
                    arm_w,
                    0.22 + rng_f32(&mut rng) * 0.14,
                );
                push_shelf(
                    tip + dir * 0.16 + Vec3::Y * 0.08,
                    dir,
                    Vec3::Y,
                    arm_len * 0.85,
                    arm_h * 0.92,
                    arm_w * 0.88,
                    0.32 + rng_f32(&mut rng) * 0.16,
                );

                // Seviye 2: Ana koldan yanlara ayrılan 2 küçük iğne dalcığı
                if blen > 1.25 {
                    for &lat_sign in &[-1.0f32, 1.0f32] {
                        let lat_dir = (dir * 0.72 + side * (lat_sign * 0.68)).normalize();
                        let lat_start = start.lerp(tip, 0.52 + rng_f32(&mut rng) * 0.18);
                        let lat_len = blen * (0.34 + rng_f32(&mut rng) * 0.12);
                        let lat_tip = lat_start + lat_dir * lat_len + Vec3::Y * (-0.18);
                        trunk_segs.push((lat_start, lat_tip, min_twig_r, min_twig_r * 0.85));
                        push_shelf(
                            lat_tip + lat_dir * 0.08 + Vec3::Y * 0.10,
                            lat_dir,
                            Vec3::Y,
                            (lat_len * 0.62).clamp(0.34, 0.76),
                            if is_redwood { 0.26 } else { 0.22 },
                            0.32 + rng_f32(&mut rng) * 0.14,
                            0.26,
                        );
                    }
                }
            }
        }

        // Sivri ve kademeli konik tepe (boşluk bırakmadan gövde ucuna oturur)
        for sp in 0..4 {
            let sf = sp as f32;
            let s_ang = base_yaw + sf * 1.9;
            let dir = Vec3::new(s_ang.cos(), 0.0, s_ang.sin());
            let off = Vec3::new(dir.x * 0.16, 0.15 + sf * 0.36, dir.z * 0.16);
            let r_top = (if is_redwood { 0.96 } else { 0.86 } - sf * 0.14).max(0.28);
            push_shelf(
                trunk_tip + off,
                dir,
                Vec3::Y,
                r_top,
                if is_redwood { 0.32 } else { 0.28 },
                r_top * 0.65,
                0.18,
            );
        }
    } else {
        // Oak, AutumnOak, Birch, WeepingWillow, Jungle, Acacia, Cherry: 3 Seviyeli Budaklı Dal İskeleti
        let branch_cnt = match kind {
            ProcTreeKind::Jungle => 6 + (rng_f32(&mut rng) * 2.0) as usize,
            ProcTreeKind::Acacia => 4 + (rng_f32(&mut rng) * 2.0) as usize,
            _ => 5 + (rng_f32(&mut rng) * 2.0) as usize,
        };
        let golden = 2.399_963_2f32;

        for bi in 0..branch_cnt {
            let bf = bi as f32 / branch_cnt.max(1) as f32;
            let start_y = match kind {
                ProcTreeKind::Jungle => trunk_tip.y * (0.56 + bf * 0.38),
                ProcTreeKind::Acacia => trunk_tip.y * (0.62 + bf * 0.34),
                ProcTreeKind::Cherry => trunk_tip.y * (0.52 + bf * 0.44),
                ProcTreeKind::Birch => trunk_tip.y * (0.48 + bf * 0.46),
                _ => trunk_tip.y * (0.48 + bf * 0.44),
            };
            let f_t = (start_y / (height * trunk_top_frac)).clamp(0.0, 1.0);
            let start = Vec3::new(
                eff_lean_x * start_y + (f_t * 3.7 + base_yaw).sin() * wiggle_amp * f_t,
                start_y,
                eff_lean_z * start_y + (f_t * 3.1 + base_yaw).cos() * wiggle_amp * f_t,
            );
            let ang = base_yaw + bi as f32 * golden + (rng_f32(&mut rng) - 0.5) * 0.44;
            let b_dir = Vec3::new(ang.cos(), 0.0, ang.sin());
            let blen = match kind {
                ProcTreeKind::Birch => 1.55 + rng_f32(&mut rng) * 1.00,
                ProcTreeKind::WeepingWillow => 2.65 + rng_f32(&mut rng) * 1.30,
                ProcTreeKind::Jungle => 3.25 + rng_f32(&mut rng) * 1.55,
                ProcTreeKind::Acacia => 3.10 + rng_f32(&mut rng) * 1.45,
                ProcTreeKind::Cherry => 2.65 + rng_f32(&mut rng) * 1.30,
                _ => 2.65 + rng_f32(&mut rng) * 1.45,
            };
            let up_dy = match kind {
                ProcTreeKind::Birch => 1.85 + rng_f32(&mut rng) * 1.15,
                ProcTreeKind::WeepingWillow => 1.35 + rng_f32(&mut rng) * 0.95,
                ProcTreeKind::Jungle => 1.95 + rng_f32(&mut rng) * 1.45,
                ProcTreeKind::Acacia => 1.65 + rng_f32(&mut rng) * 0.85,
                ProcTreeKind::Cherry => 1.15 + rng_f32(&mut rng) * 0.95,
                _ => 1.35 + rng_f32(&mut rng) * 1.25,
            };

            // Seviye 1 (Ana Dal): dirsekli iki segment (start -> elbow -> bough_end)
            let elbow_ang = ang + (if bi % 2 == 0 { 0.18 } else { -0.18 });
            let elbow_dir = Vec3::new(elbow_ang.cos(), 0.0, elbow_ang.sin());
            let elbow = start + elbow_dir * (blen * 0.48) + Vec3::Y * (up_dy * 0.52);
            let bough_end_dy = if kind == ProcTreeKind::WeepingWillow {
                up_dy * 0.72
            } else {
                up_dy
            };
            let bough_end = start + b_dir * blen + Vec3::Y * bough_end_dy;

            let br_r = (r0 * 0.48).max(min_twig_r);
            let br_mid_r = (br_r * 0.74).max(min_twig_r);
            let br_end_r = (br_r * 0.56).max(min_twig_r);
            trunk_segs.push((start, elbow, br_r, br_mid_r));
            trunk_segs.push((elbow, bough_end, br_mid_r, br_end_r));

            // Seviye 2 (İkincil Dallar): dirsekten 1, ana dal ucundan 2 ikincil dal
            let sec_configs: [(Vec3, f32, f32); 3] = [
                (elbow, ang + (if bi % 2 == 0 { -0.68 } else { 0.68 }), 0.52),
                (bough_end, ang - 0.52 + (rng_f32(&mut rng) - 0.5) * 0.30, 0.56),
                (bough_end, ang + 0.52 + (rng_f32(&mut rng) - 0.5) * 0.30, 0.56),
            ];

            for &(sec_origin, sec_ang, sec_scale) in &sec_configs {
                let sec_dir = Vec3::new(sec_ang.cos(), 0.0, sec_ang.sin());
                let sec_len = blen * sec_scale * (0.82 + rng_f32(&mut rng) * 0.32);
                let sec_dy = match kind {
                    ProcTreeKind::Birch => 0.65 + rng_f32(&mut rng) * 0.65,
                    ProcTreeKind::WeepingWillow => 0.10 + rng_f32(&mut rng) * 0.35,
                    ProcTreeKind::Acacia => 0.12 + rng_f32(&mut rng) * 0.25,
                    ProcTreeKind::Cherry => 0.22 + rng_f32(&mut rng) * 0.45,
                    _ => 0.25 + rng_f32(&mut rng) * 0.60,
                };
                let sec_end = sec_origin + sec_dir * sec_len + Vec3::Y * sec_dy;
                let sec_r = (br_end_r * 0.76).max(min_twig_r);
                trunk_segs.push((sec_origin, sec_end, br_end_r, sec_r));

                // Seviye 3 (İnce Uç Dallar): her ikincil daldan 2 ince uç dal -> yaprak rafı taşır
                for tw_i in 0..2 {
                    let tw_sign = if tw_i == 0 { -1.0 } else { 1.0 };
                    let tw_ang = sec_ang + tw_sign * (0.42 + rng_f32(&mut rng) * 0.28);
                    let tw_dir = Vec3::new(tw_ang.cos(), 0.0, tw_ang.sin());
                    let tw_len = sec_len * (0.48 + rng_f32(&mut rng) * 0.24);
                    let tw_dy = match kind {
                        ProcTreeKind::Birch => 0.42 + rng_f32(&mut rng) * 0.45,
                        ProcTreeKind::WeepingWillow => -0.18 + rng_f32(&mut rng) * 0.28,
                        ProcTreeKind::Acacia => 0.04 + rng_f32(&mut rng) * 0.16,
                        ProcTreeKind::Cherry => 0.14 + rng_f32(&mut rng) * 0.30,
                        _ => 0.16 + rng_f32(&mut rng) * 0.38,
                    };
                    let tw_tip = sec_end + tw_dir * tw_len + Vec3::Y * tw_dy;
                    trunk_segs.push((sec_end, tw_tip, sec_r, min_twig_r));

                    match kind {
                        ProcTreeKind::Birch => {
                            // Huş: ince yükselen dallar boyunca dağınık, dikey-açılı havadar küçük yaprak öbekleri
                            let up_tilt = (Vec3::Y * 0.82 + tw_dir * 0.57).normalize();
                            let rx = 0.42 + rng_f32(&mut rng) * 0.22;
                            let ry = 0.46 + rng_f32(&mut rng) * 0.22;
                            let rz = 0.34 + rng_f32(&mut rng) * 0.18;
                            push_shelf(
                                tw_tip + tw_dir * 0.12 + Vec3::Y * 0.24,
                                tw_dir,
                                up_tilt,
                                rx,
                                ry,
                                rz,
                                0.05,
                            );
                            if rng_f32(&mut rng) > 0.42 {
                                push_shelf(
                                    sec_end.lerp(tw_tip, 0.45) + Vec3::Y * 0.28,
                                    tw_dir,
                                    up_tilt,
                                    rx * 0.78,
                                    ry * 0.80,
                                    rz * 0.78,
                                    0.04,
                                );
                            }
                        }
                        ProcTreeKind::WeepingWillow => {
                            // Salkım Söğüt: üstte düzensiz yayılan ince raflar + aşağı sarkan yaprak perdeleri
                            let rx = 0.76 + rng_f32(&mut rng) * 0.34;
                            let rz = 0.56 + rng_f32(&mut rng) * 0.28;
                            push_shelf(
                                tw_tip + tw_dir * 0.18 + Vec3::Y * 0.24,
                                tw_dir,
                                Vec3::Y,
                                rx,
                                0.30 + rng_f32(&mut rng) * 0.12,
                                rz,
                                0.28,
                            );
                            // Düzensiz sarkan perde tutamları
                            for st in 0..3 {
                                let t_st = 0.35 + st as f32 * 0.32;
                                let side_w = Vec3::new(-tw_dir.z, 0.0, tw_dir.x);
                                let anchor = sec_end.lerp(tw_tip, t_st)
                                    + side_w * ((rng_f32(&mut rng) - 0.5) * 0.75)
                                    + tw_dir * (rng_f32(&mut rng) * 0.25);
                                let drop_len = 2.4 + rng_f32(&mut rng) * 2.8;
                                let strand_seed = 700 + (bi as i32) * 31 + tw_i * 11 + st * 19;
                                willow_strands.push((anchor, drop_len, strand_seed));
                            }
                        }
                        ProcTreeKind::Jungle => {
                            // Gür Kubbeli Orman Ağacı: dolgun, katmanlı, doğal hacimli yaprak kümeleri
                            let rx = 1.28 + rng_f32(&mut rng) * 0.52;
                            let rz = rx * (0.76 + rng_f32(&mut rng) * 0.22);
                            let ry = 0.78 + rng_f32(&mut rng) * 0.36;
                            push_shelf(
                                tw_tip + tw_dir * 0.20 + Vec3::Y * (0.34 + rng_f32(&mut rng) * 0.24),
                                tw_dir,
                                Vec3::Y,
                                rx,
                                ry,
                                rz,
                                0.14,
                            );
                            if rng_f32(&mut rng) > 0.62 {
                                let vine_seed = 900 + (bi as i32) * 29 + tw_i * 17;
                                willow_strands.push((
                                    tw_tip + Vec3::Y * 0.1,
                                    1.8 + rng_f32(&mut rng) * 2.4,
                                    vine_seed,
                                ));
                            }
                        }
                        ProcTreeKind::Acacia => {
                            // Akasya: ince, yatay olarak genişleyen düz şemsiye yaprak tablaları
                            let rx = 1.15 + rng_f32(&mut rng) * 0.42;
                            let rz = rx * (0.72 + rng_f32(&mut rng) * 0.22);
                            let ry = 0.21 + rng_f32(&mut rng) * 0.08;
                            push_shelf(
                                tw_tip + tw_dir * 0.28 + Vec3::Y * 0.18,
                                tw_dir,
                                Vec3::Y,
                                rx,
                                ry,
                                rz,
                                0.03,
                            );
                        }
                        ProcTreeKind::Cherry => {
                            // Kiraz Ağacı: zarif yayılan dalların üstünde katmanlı pembe çiçek bulutları
                            let rx = 1.05 + rng_f32(&mut rng) * 0.42;
                            let rz = rx * (0.78 + rng_f32(&mut rng) * 0.20);
                            let ry = 0.48 + rng_f32(&mut rng) * 0.22;
                            push_shelf(
                                tw_tip + tw_dir * 0.22 + Vec3::Y * (0.28 + rng_f32(&mut rng) * 0.18),
                                tw_dir,
                                Vec3::Y,
                                rx,
                                ry,
                                rz,
                                0.14,
                            );
                            if rng_f32(&mut rng) > 0.25 {
                                let lat_dir = Vec3::new(-tw_dir.z, 0.0, tw_dir.x) * tw_sign;
                                let sub_c = tw_tip
                                    + lat_dir * (0.40 + rng_f32(&mut rng) * 0.32)
                                    + Vec3::Y * (0.56 + rng_f32(&mut rng) * 0.24);
                                push_shelf(
                                    sub_c,
                                    (tw_dir + lat_dir * 0.45).normalize(),
                                    Vec3::Y,
                                    rx * 0.76,
                                    ry * 0.85,
                                    rz * 0.80,
                                    0.10,
                                );
                            }
                        }
                        ProcTreeKind::Oak | ProcTreeKind::AutumnOak => {
                            // Meşe & Sonbahar Meşesi: dolgun kubbeli, birbirine yaslanan gür yaprak öbekleri
                            let rx = 1.12 + rng_f32(&mut rng) * 0.48;
                            let rz = rx * (0.76 + rng_f32(&mut rng) * 0.22);
                            let ry = 0.72 + rng_f32(&mut rng) * 0.34;
                            push_shelf(
                                tw_tip + tw_dir * 0.20 + Vec3::Y * (0.34 + rng_f32(&mut rng) * 0.20),
                                tw_dir,
                                Vec3::Y,
                                rx,
                                ry,
                                rz,
                                0.12,
                            );
                            // Hacimli üst/yan kubbe alt-öbeği
                            if rng_f32(&mut rng) > 0.22 {
                                let lat_dir = Vec3::new(-tw_dir.z, 0.0, tw_dir.x) * tw_sign;
                                let sub_c = tw_tip
                                    + lat_dir * (0.44 + rng_f32(&mut rng) * 0.34)
                                    + Vec3::Y * (0.58 + rng_f32(&mut rng) * 0.28);
                                push_shelf(
                                    sub_c,
                                    (tw_dir + lat_dir * 0.5).normalize(),
                                    Vec3::Y,
                                    rx * 0.78,
                                    ry * 0.88,
                                    rz * 0.80,
                                    0.10,
                                );
                            }
                        }
                        ProcTreeKind::Pine | ProcTreeKind::Palm | ProcTreeKind::Redwood => {}
                    }
                }
            }
        }

        // Tepe tacı: dikey uzantı + asimetrik, basamaklı küçük raflar
        let top_dir_cnt = if kind == ProcTreeKind::Birch { 3 } else { 4 };
        for ti in 0..top_dir_cnt {
            let t_ang = base_yaw + ti as f32 * 1.65 + (rng_f32(&mut rng) - 0.5) * 0.50;
            let t_dir = Vec3::new(t_ang.cos(), 0.0, t_ang.sin());
            let rad = if ti == top_dir_cnt - 1 {
                0.20
            } else {
                0.75 + rng_f32(&mut rng) * 0.55
            };
            let top_tip = trunk_tip + t_dir * rad + Vec3::Y * (0.75 + ti as f32 * 0.35);
            trunk_segs.push((trunk_tip, top_tip, (r0 * 0.38).max(min_twig_r), min_twig_r));

            let (rx, ry, rz) = match kind {
                ProcTreeKind::Birch => (0.48, 0.45, 0.36),
                ProcTreeKind::WeepingWillow => (0.85, 0.32, 0.62),
                ProcTreeKind::Acacia => (1.18, 0.22, 0.88),
                ProcTreeKind::Jungle => (1.22, 0.36, 0.92),
                ProcTreeKind::Cherry => (1.02 + rng_f32(&mut rng) * 0.25, 0.38, 0.82 + rng_f32(&mut rng) * 0.20),
                _ => (0.95 + rng_f32(&mut rng) * 0.25, 0.32, 0.68 + rng_f32(&mut rng) * 0.20),
            };
            push_shelf(
                top_tip + t_dir * 0.15 + Vec3::Y * 0.22,
                t_dir,
                Vec3::Y,
                rx,
                ry,
                rz,
                0.08,
            );
        }
    }

    for &(anchor, _, _) in &willow_strands {
        max_r = max_r.max(anchor.xz().length() + 0.5);
    }

    let rad_cap = if kind == ProcTreeKind::Jungle {
        11.5
    } else {
        9.2
    };
    TreeSkeleton {
        kind,
        trunk_mat,
        leaf_mat,
        trunk_segs,
        leaf_shelves,
        willow_strands,
        max_radius: max_r.min(rad_cap),
        total_height: (max_y + 0.5).max(height + 1.5),
    }
}

#[inline]
#[allow(clippy::too_many_arguments)]
pub(crate) fn sample_tree_voxel(
    skel: &TreeSkeleton,
    p: Vec3,
    ix: i32,
    iy: i32,
    iz: i32,
    voxel_m: f32,
    strand_r2: f32,
    seed_hash: i32,
    snow_dusted: bool,
) -> u8 {
    if p.y < -0.35 || p.y > skel.total_height {
        return material::AIR;
    }

    // Uzak kaba LOD'larda (voxel_m >= 0.45) gövde/dal şişip yaprakları yutmasın diye
    // önce yaprak rafları kontrol edilir; yakında (LOD 0/1) gövde ve dallar önce gelir.
    let mut hit_trunk = false;
    for &(a, b, ra, rb) in &skel.trunk_segs {
        let (d2, t) = dist_sq_point_segment(p, a, b);
        let r = ra + (rb - ra) * t;
        // Kaba LOD'da sadece ana gövdeyi (r >= 0.20) koru; ince dallar kahverengi kütüğe şişmesin!
        if voxel_m >= 0.45 && ra.max(rb) < 0.24 {
            continue;
        }
        if d2 <= r * r {
            if voxel_m < 0.45 {
                return skel.trunk_mat;
            }
            hit_trunk = true;
            break;
        }
    }

    let mut min_d = 9.0f32;
    let mut best_upper = false;
    let mut canopy_noise_cached: Option<(f32, f32)> = None;

    for shelf in &skel.leaf_shelves {
        let rel = p - shelf.center;
        if rel.x.abs() > shelf.aabb_half.x
            || rel.y.abs() > shelf.aabb_half.y
            || rel.z.abs() > shelf.aabb_half.z
        {
            continue;
        }

        let (n_coarse, n_fine) = *canopy_noise_cached.get_or_insert_with(|| {
            let nc = value_noise_3d(p * 1.18, seed_hash);
            let nf = value_noise_3d(p * 2.55, seed_hash.wrapping_add(73));
            (nc, nf)
        });

        let u = rel.dot(shelf.forward);
        let w = rel.dot(shelf.right);
        let v = rel.dot(shelf.up);

        let nu = u.abs() / shelf.half_extents.x;
        let nw = w.abs() / shelf.half_extents.z;
        let r_uw = (nu * nu + nw * nw).sqrt().min(1.6);

        let v_eff = v + shelf.droop * r_uw * r_uw;
        let nv = v_eff / shelf.half_extents.y;

        let h_angular = nu.max(nw) * 0.72 + (nu + nw) * 0.22;
        let step_q = (p.y / (voxel_m * 2.0)).floor() + (shelf.seed_offset & 7) as f32;
        let terrace_shift = (step_q * 1.618).sin() * 0.16;

        let v_dist = if nv < 0.0 {
            let tooth = if n_fine < -0.26 { -0.22 } else { 0.0 };
            (-nv) * 1.55 + tooth
        } else {
            nv * 1.05
        };

        let base_d = (h_angular + terrace_shift).max(v_dist) * 0.78 + (h_angular + v_dist) * 0.18;
        let d = base_d + n_coarse * 0.42 + n_fine * 0.24;

        if d < min_d {
            min_d = d;
            best_upper = nv > 0.22;
        }
    }

    let mut willow_hang = false;
    if (skel.kind == ProcTreeKind::WeepingWillow || skel.kind == ProcTreeKind::Jungle)
        && min_d > 1.0
        && p.y > 1.1
    {
        for &(anchor, drop_len, s_off) in &skel.willow_strands {
            if p.y <= anchor.y + 0.15 && p.y >= (anchor.y - drop_len).max(1.1) {
                let drop_t = (anchor.y - p.y).max(0.0);
                let sway_x = (drop_t * 1.7 + s_off as f32).sin() * voxel_m * 0.55;
                let sway_z = (drop_t * 1.4 - s_off as f32).cos() * voxel_m * 0.55;
                let ddx = p.x - (anchor.x + sway_x);
                let ddz = p.z - (anchor.z + sway_z);
                if ddx * ddx + ddz * ddz <= strand_r2 {
                    let gap = hash3_f32(ix + s_off, iy, iz - s_off);
                    if gap > 0.18 {
                        willow_hang = true;
                        break;
                    }
                }
            }
        }
    }

    if voxel_m >= 0.45 {
        if min_d <= 1.08 || willow_hang {
            return skel.leaf_mat;
        }
        return if hit_trunk {
            skel.trunk_mat
        } else {
            material::AIR
        };
    }

    if min_d <= 1.0 || willow_hang {
        let (n_coarse, n_fine) = *canopy_noise_cached.get_or_insert_with(|| {
            let nc = value_noise_3d(p * 1.18, seed_hash);
            let nf = value_noise_3d(p * 2.55, seed_hash.wrapping_add(73));
            (nc, nf)
        });
        let sky_pocket = !willow_hang && n_coarse > 0.34 && n_fine > 0.08;
        if !sky_pocket {
            let edge_rnd = hash3_f32(ix + seed_hash, iy, iz - seed_hash);
            if willow_hang || min_d < 0.72 || edge_rnd > 0.24 {
                return if snow_dusted && best_upper && !willow_hang && min_d > 0.52 {
                    material::SNOW
                } else {
                    skel.leaf_mat
                };
            }
        }
    }

    if hit_trunk {
        skel.trunk_mat
    } else {
        material::AIR
    }
}

