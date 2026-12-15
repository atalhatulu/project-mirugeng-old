use super::{
    add_voxel_box, finish_species, push_tri, FloraMeshRange, FloraVertex, VoxelPropGrid,
    SPECIES_BIRD, SPECIES_BOULDER, SPECIES_BUSH, SPECIES_CACTUS, SPECIES_CORAL,
    SPECIES_DISTANT_PINE, SPECIES_DISTANT_TREE, SPECIES_FIREFLY, SPECIES_FISH, SPECIES_FLOWER,
    SPECIES_GRASS, SPECIES_JUNGLE, SPECIES_KELP, SPECIES_OAK, SPECIES_PINE,
};

pub(super) fn append_plants_and_trees(
    verts: &mut Vec<FloraVertex>,
    idxs: &mut Vec<u32>,
    ranges: &mut [FloraMeshRange],
) {
    // 0: TİP 1 — PROSEDÜREL UZUN DİK 6.25 cm ALP ÇAYIR OTU (`44..75 cm`, 26 dik sap, 0 kopuk küp)
    {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        const V: f32 = 0.0625;
        let mut g = VoxelPropGrid::new();
        let col_root = [0.10, 0.17, 0.10];
        let col_mid = [0.16, 0.25, 0.14];
        let col_tip = [0.24, 0.34, 0.18];
        let col_dry_beige = [0.34, 0.38, 0.22]; // Doğal zeytin-saman Alp otu ucu (soluk nane yeşili yok!)
        let col_dry_amber = [0.28, 0.34, 0.19]; // Zengin kuzey orman yeşili ucu

        let mut st = 0x5EED_6AA5_0001u64;
        let mut next_u = || -> u64 {
            st = st.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            st >> 32
        };
        for blade_i in 0..26 {
            let x0 = (next_u() % 25) as i32 - 12;
            let z0 = (next_u() % 25) as i32 - 12;
            let h_vox = 7 + (next_u() % 6) as i32; // 7..12 küp = 44..75 cm dik uzun ot!
            let lean_dir = (next_u() % 4) as i32;
            let dry_kind = blade_i % 5;
            let (dx, dz) = match lean_dir {
                0 => (1, 0),
                1 => (-1, 0),
                2 => (0, 1),
                _ => (0, -1),
            };
            let mut cx = x0;
            let mut cz = z0;
            for iy in 0..h_vox {
                let t = (iy as f32 + 0.5) / h_vox as f32;
                let (col, tint_mask) = if iy < 2 {
                    (col_root, 1.0)
                } else if iy + 2 < h_vox {
                    (col_mid, 1.0)
                } else if iy + 1 == h_vox {
                    if dry_kind == 0 || dry_kind == 2 {
                        (col_dry_beige, 0.15)
                    } else if dry_kind == 1 || (h_vox >= 10 && dry_kind == 3) {
                        (col_dry_amber, 0.15)
                    } else {
                        (col_tip, 0.75)
                    }
                } else if h_vox >= 10 && dry_kind == 0 {
                    (col_dry_beige, 0.25)
                } else {
                    (col_tip, 0.85)
                };
                let w = (t * t).clamp(0.0, 1.0);
                g.set(cx, iy, cz, col, tint_mask, w);
                // Sadece tepeden 2 küp aşağıda 1 küp zarif eğim (dik silüet korunur, 0 kopuk küp)
                if h_vox >= 9 && iy == h_vox - 2 {
                    cx += dx;
                    cz += dz;
                    g.set(cx, iy, cz, col, tint_mask, w);
                }
            }
        }
        g.emit(verts, idxs, base_v, V);
        finish_species(ranges, SPECIES_GRASS, vs, is, idxs);
    }

    // 1: 1.2m × 1.2m DOĞAL 6.25 cm ALP KIR ÇİÇEĞİ + ÇİMEN ÖBEĞİ (5 çiçek + çevre kısa otlar)
    {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        const V: f32 = 0.0625;
        let mut g = VoxelPropGrid::new();
        let leaf_lo = [0.11, 0.19, 0.11];
        let leaf_hi = [0.18, 0.28, 0.15];
        let leaf_dry = [0.30, 0.35, 0.20];
        let petal_col = [0.94, 0.92, 0.86];
        let center_col = [0.88, 0.72, 0.28];

        // Çevrede kısa 6.25 cm çimen yaprakları (çiçekler çıplak sap gibi durmaz!)
        for &(gx, gz, gh) in &[
            (-5, -4, 3), (-2, -6, 2), (4, -5, 3), (6, 1, 2),
            (-6, 3, 3), (-1, 5, 2), (5, 5, 3), (2, -1, 2),
        ] {
            for iy in 0..gh {
                let (col, tint_mask) = if iy == 0 {
                    (leaf_lo, 1.0)
                } else if iy + 1 == gh && gh >= 3 && (gx + gz) % 2 == 0 {
                    (leaf_dry, 0.20)
                } else {
                    (leaf_hi, 1.0)
                };
                g.set(gx, iy, gz, col, tint_mask, (iy as f32 / gh as f32) * 0.55);
            }
        }

        // 5 doğal Alp kır çiçeği (3..5 küp boyunda, üstte kompakt 3B çiçek başı)
        for &(ox, oz, h_vox) in &[
            (0i32, 0i32, 4i32),
            (4, -3, 3),
            (-4, 2, 4),
            (2, 4, 3),
            (-3, -4, 3),
        ] {
            for iy in 0..h_vox {
                let t = iy as f32 / h_vox as f32;
                g.set(ox, iy, oz, leaf_hi, 0.0, t * 0.60);
            }
            g.set(ox, h_vox, oz, center_col, 0.0, 0.72);
            for &(px, pz) in &[(1, 0), (-1, 0), (0, 1), (0, -1)] {
                g.set(ox + px, h_vox, oz + pz, petal_col, 2.0, 0.76);
            }
        }
        g.emit(verts, idxs, base_v, V);
        finish_species(ranges, SPECIES_FLOWER, vs, is, idxs);
    }

    // 2: ZARİF 6.25 cm ALP ORMAN EĞRELTİSİ (`SPECIES_BUSH`: kaba göbek yok, yere yakın geniş 6 kavisli yaprak!)
    {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        const V: f32 = 0.0625;
        let mut g = VoxelPropGrid::new();
        let fern_core = [0.10, 0.18, 0.11];
        let fern_mid = [0.15, 0.26, 0.15];
        let fern_tip = [0.23, 0.34, 0.19];
        let fern_dry = [0.34, 0.38, 0.22]; // Doğal koyu eğrelti ucu

        // İnce merkez kök (1x2x1 — kaba blok topağı yok!)
        g.set(0, 0, 0, fern_core, 1.0, 0.0);
        g.set(0, 1, 0, fern_core, 1.0, 0.08);

        // 6 zarif eğrelti yaprağı (alçak, geniş, uçta yumuşak kıvrılan 6.25 cm küp kanatları)
        let fronds: &[(f32, i32, f32)] = &[
            (0.05, 7, 3.6),
            (1.10, 6, 3.0),
            (2.14, 7, 3.8),
            (3.18, 6, 3.2),
            (4.22, 7, 3.5),
            (5.26, 6, 3.1),
        ];
        for (frond_i, &(ang, segs, max_h_v)) in fronds.iter().enumerate() {
            let ca = ang.cos();
            let sa = ang.sin();
            let px = -sa;
            let pz = ca;
            let mut prev: Option<(i32, i32, i32)> = Some((0, 1, 0));
            for s in 0..segs {
                let t = (s as f32 + 0.5) / segs as f32;
                let r = 1.0 + s as f32 * 1.05;
                let arch = (4.0 * t * (1.0 - t * 0.68)).clamp(0.20, 1.0);
                let ix = (ca * r).round() as i32;
                let iy = (arch * max_h_v).round() as i32;
                let iz = (sa * r).round() as i32;
                let (col, tint_mask) = if s < 2 {
                    (fern_core, 1.0)
                } else if s + 2 < segs {
                    (fern_mid, 1.0)
                } else if s + 1 == segs && frond_i % 2 == 0 {
                    (fern_dry, 0.20)
                } else {
                    (fern_tip, 0.85)
                };
                // Önceki küple kopukluk olmasın diye ara bağlantı küpü
                if let Some((bx, by, bz)) = prev {
                    if (ix - bx).abs() + (iy - by).abs() + (iz - bz).abs() > 1 {
                        g.set(ix, by, iz, col, tint_mask, t * 0.75);
                    }
                }
                g.set(ix, iy, iz, col, tint_mask, t * 0.80);
                prev = Some((ix, iy, iz));
                // Orta segmentlerde ince yan yaprakçıklar
                if s >= 2 && s + 1 < segs {
                    for &side in &[-1.0f32, 1.0f32] {
                        let wx = (ca * r + px * side * 1.1).round() as i32;
                        let wz = (sa * r + pz * side * 1.1).round() as i32;
                        g.set(wx, iy, wz, fern_tip, 0.85, t * 0.84);
                    }
                }
            }
        }
        g.emit(verts, idxs, base_v, V);
        finish_species(ranges, SPECIES_BUSH, vs, is, idxs);
    }

    // 3: TİP 2 — PROSEDÜREL YÜKSEK BAŞAKLI 6.25 cm ALP ÇAYIRI (`SPECIES_PINE` slotu: 56..94 cm dik çayır + altın başaklar!)
    {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        const V: f32 = 0.0625;
        let mut g = VoxelPropGrid::new();
        let col_root = [0.10, 0.17, 0.10];
        let col_mid = [0.16, 0.26, 0.14];
        let col_tip = [0.24, 0.35, 0.19];
        let col_wheat = [0.42, 0.44, 0.26]; // Doğal zeytin-altın Alp çayır başağı (soluk nane yok!)
        let col_cinnamon = [0.32, 0.37, 0.21]; // Doğal koyu çayır ucu

        let mut st = 0x5EED_6AA5_0002u64;
        let mut next_u = || -> u64 {
            st = st.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            st >> 32
        };
        for i in 0..22 {
            let x0 = (next_u() % 27) as i32 - 13;
            let z0 = (next_u() % 27) as i32 - 13;
            let h_vox = 9 + (next_u() % 7) as i32; // 9..15 küp = 56..94 cm bel hizası çayır!
            let has_seed_head = i % 3 == 0 && h_vox >= 11;
            let lean_dir = (next_u() % 4) as i32;
            let (dx, dz) = match lean_dir {
                0 => (1, 0),
                1 => (-1, 0),
                2 => (0, 1),
                _ => (0, -1),
            };
            let mut cx = x0;
            let mut cz = z0;
            for iy in 0..h_vox {
                let t = (iy as f32 + 0.5) / h_vox as f32;
                let is_head = has_seed_head && iy >= h_vox - 2;
                let (col, tint_mask) = if is_head {
                    (if i % 2 == 0 { col_wheat } else { col_cinnamon }, 0.0)
                } else if iy < 2 {
                    (col_root, 1.0)
                } else if iy + 3 < h_vox {
                    (col_mid, 1.0)
                } else if iy + 1 == h_vox && i % 2 == 1 {
                    (if i % 4 == 1 { col_wheat } else { col_cinnamon }, 0.18)
                } else {
                    (col_tip, 0.85)
                };
                let w = (t * t).clamp(0.0, 1.0);
                g.set(cx, iy, cz, col, tint_mask, w);
                if iy == h_vox - 3 {
                    cx += dx;
                    cz += dz;
                    g.set(cx, iy, cz, col, tint_mask, w);
                }
            }
        }
        g.emit(verts, idxs, base_v, V);
        finish_species(ranges, SPECIES_PINE, vs, is, idxs);
    }

    // 4: TAM 6.25 cm VOKSEL KÜP KIYI & GÖL SAZLIĞI (`SPECIES_OAK` slotu: VoxelPropGrid)
    {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        const V: f32 = 0.0625;
        let mut g = VoxelPropGrid::new();
        let stalk_lo = [0.18, 0.24, 0.13];
        let stalk_hi = [0.28, 0.33, 0.19];
        let stalk_dry = [0.58, 0.50, 0.34];
        let head_c = [0.38, 0.25, 0.16];

        for &(ang, h_v) in &[(0.4f32, 10i32), (1.7, 8), (3.0, 11), (4.2, 9), (5.5, 8)] {
            let ca = ang.cos();
            let sa = ang.sin();
            for iy in 0..h_v {
                let t = iy as f32 / h_v as f32;
                let r = 0.8 + t * t * 3.0;
                let (col, tint_mask) = if iy < 3 {
                    (stalk_lo, 1.0)
                } else if iy + 2 >= h_v {
                    (stalk_dry, 0.20)
                } else {
                    (stalk_hi, 1.0)
                };
                g.set(
                    (ca * r).round() as i32,
                    iy,
                    (sa * r).round() as i32,
                    col,
                    tint_mask,
                    t * t * 0.95,
                );
            }
        }
        for &(sx, sz, h_v) in &[(0i32, 0i32, 16i32), (2, -1, 13), (-2, 1, 14)] {
            for iy in 0..h_v {
                let t = iy as f32 / h_v as f32;
                let is_head = iy >= (h_v * 2) / 3 && iy < h_v - 1;
                g.set(sx, iy, sz, if is_head { head_c } else { stalk_hi }, if is_head { 0.0 } else { 1.0 }, t * 0.92);
            }
        }
        g.emit(verts, idxs, base_v, V);
        finish_species(ranges, SPECIES_OAK, vs, is, idxs);
    }

    // 5: GERÇEK 3B KÜPÇÜKLÜ KELEBEK (`SPECIES_JUNGLE` slotu, ao < 0 -> kanat çırpma & uçuş animasyonu)
    {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        let body = [0.22, 0.18, 0.18];
        let wing = [0.98, 0.98, 0.98];
        // Kalın 3B gövde + baş küpü
        add_voxel_box(verts, idxs, base_v, 0.0, 0.0, 0.035, 0.10, 0.0, 0.065, 0.0, 0.0, -1.0, -1.0, body, 0.0);
        add_voxel_box(verts, idxs, base_v, 0.0, 0.12, 0.040, 0.040, 0.02, 0.085, 0.0, 0.0, -1.0, -1.0, body, 0.0);
        // Kalın kademeli 3B voksel kanatlar (her açıdan belirgin 3B küpler!)
        add_voxel_box(verts, idxs, base_v, 0.095, 0.03, 0.060, 0.075, 0.025, 0.080, 0.7, 0.7, -1.0, -1.0, wing, 1.0);
        add_voxel_box(verts, idxs, base_v, -0.095, 0.03, 0.060, 0.075, 0.025, 0.080, 0.7, 0.7, -1.0, -1.0, wing, 1.0);
        add_voxel_box(verts, idxs, base_v, 0.18, 0.05, 0.050, 0.065, 0.055, 0.115, 1.0, 1.0, -1.0, -1.0, wing, 1.0);
        add_voxel_box(verts, idxs, base_v, -0.18, 0.05, 0.050, 0.065, 0.055, 0.115, 1.0, 1.0, -1.0, -1.0, wing, 1.0);
        add_voxel_box(verts, idxs, base_v, 0.085, -0.08, 0.045, 0.050, 0.020, 0.068, 0.65, 0.65, -1.0, -1.0, wing, 1.0);
        add_voxel_box(verts, idxs, base_v, -0.085, -0.08, 0.045, 0.050, 0.020, 0.068, 0.65, 0.65, -1.0, -1.0, wing, 1.0);
        finish_species(ranges, SPECIES_JUNGLE, vs, is, idxs);
    }

    // 6: GERÇEK 3B KÜPÇÜKLÜ YUSUFÇUK / BÖCEK (`SPECIES_CACTUS` slotu, ao < 0 -> uçuş & kanat çırpma)
    {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        let shell = [0.22, 0.75, 0.62];
        let wing = [0.85, 0.94, 1.00];
        // Kalın 3B gövde + kuyruk + baş
        add_voxel_box(verts, idxs, base_v, 0.0, 0.0, 0.032, 0.12, 0.0, 0.058, 0.0, 0.0, -1.0, -1.0, shell, 1.0);
        add_voxel_box(verts, idxs, base_v, 0.0, 0.14, 0.042, 0.042, 0.01, 0.072, 0.0, 0.0, -1.0, -1.0, shell, 1.0);
        // Kalın 3B kanatlar
        add_voxel_box(verts, idxs, base_v, 0.11, 0.03, 0.080, 0.030, 0.035, 0.080, 1.0, 1.0, -1.0, -1.0, wing, 0.0);
        add_voxel_box(verts, idxs, base_v, -0.11, 0.03, 0.080, 0.030, 0.035, 0.080, 1.0, 1.0, -1.0, -1.0, wing, 0.0);
        finish_species(ranges, SPECIES_CACTUS, vs, is, idxs);
    }

    // 7: TİP 3 — PROSEDÜREL GÜR DİK DEMETLİ 6.25 cm YABANİ ÇAYIR (`SPECIES_BOULDER` slotu: 4 sıkı demet, 38..69 cm!)
    {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        const V: f32 = 0.0625;
        let mut g = VoxelPropGrid::new();
        let col_root = [0.10, 0.17, 0.10];
        let col_mid = [0.15, 0.24, 0.13];
        let col_tip = [0.23, 0.33, 0.18];
        let col_dry_beige = [0.33, 0.37, 0.22];
        let col_dry_cinnamon = [0.26, 0.32, 0.18];

        let mut st = 0x5EED_6AA5_0003u64;
        let mut next_u = || -> u64 {
            st = st.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            st >> 32
        };
        // Mikro 2: Kısa koyu yeşil Alp zemin otu öbeği (4 alt demet, 3..6 küp = 19..38 cm -> basamaklı zemini doldurur!)
        let clumps: &[(i32, i32)] = &[(-7, -6), (7, -5), (-5, 7), (6, 6)];
        for (clump_i, &(bx, bz)) in clumps.iter().enumerate() {
            for blade_j in 0..6 {
                let ox = (next_u() % 5) as i32 - 2;
                let oz = (next_u() % 5) as i32 - 2;
                let h_vox = 3 + (next_u() % 4) as i32; // 3..6 küp = 19..38 cm kısa koyu zemin otu
                let dx = ox.signum();
                let dz = oz.signum();
                let dry_kind = (clump_i * 6 + blade_j) % 4;
                let mut cx = bx + ox;
                let mut cz = bz + oz;
                for iy in 0..h_vox {
                    let t = (iy as f32 + 0.5) / h_vox as f32;
                    let (col, tint_mask) = if iy < 2 {
                        (col_root, 1.0)
                    } else if iy + 2 < h_vox {
                        (col_mid, 1.0)
                    } else if iy + 1 == h_vox && dry_kind == 0 {
                        (col_dry_beige, 0.15)
                    } else if iy + 1 == h_vox && dry_kind == 2 {
                        (col_dry_cinnamon, 0.15)
                    } else if iy + 2 == h_vox && h_vox >= 9 && dry_kind == 0 {
                        (col_dry_beige, 0.25)
                    } else {
                        (col_tip, 0.85)
                    };
                    let w = (t * t).clamp(0.0, 1.0);
                    g.set(cx, iy, cz, col, tint_mask, w);
                    if h_vox >= 8 && iy == h_vox - 2 && (dx != 0 || dz != 0) {
                        if dx != 0 {
                            cx += dx;
                        } else {
                            cz += dz;
                        }
                        g.set(cx, iy, cz, col, tint_mask, w);
                    }
                }
            }
        }
        g.emit(verts, idxs, base_v, V);
        finish_species(ranges, SPECIES_BOULDER, vs, is, idxs);
    }

    // 8: 3B MİKRO-VOKSEL KUŞ (`SPECIES_BIRD`, norm_ao.w = -2.0 -> geniş kanat çırpma & süzülme)
    {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        let body = [0.92, 0.90, 0.88];
        let wing = [0.76, 0.78, 0.84];
        let beak = [0.95, 0.68, 0.22];
        add_voxel_box(verts, idxs, base_v, 0.0, 0.0, 0.10, 0.22, 0.0, 0.14, 0.0, 0.0, -2.0, -2.0, body, 1.0);
        add_voxel_box(verts, idxs, base_v, 0.0, 0.24, 0.075, 0.075, 0.06, 0.19, 0.0, 0.0, -2.0, -2.0, body, 1.0);
        add_voxel_box(verts, idxs, base_v, 0.0, 0.34, 0.03, 0.045, 0.09, 0.14, 0.0, 0.0, -2.0, -2.0, beak, 0.0);
        add_voxel_box(verts, idxs, base_v, 0.0, -0.25, 0.07, 0.10, 0.06, 0.12, 0.0, 0.0, -2.0, -2.0, wing, 1.0);
        // İç kanatlar (gövdeyle x=0.08..0.10 arasında bindirmeli, omuzdan bütün çırpma)
        add_voxel_box(verts, idxs, base_v, 0.22, 0.02, 0.14, 0.105, 0.07, 0.12, 1.0, 1.0, -2.0, -2.0, wing, 1.0);
        add_voxel_box(verts, idxs, base_v, -0.22, 0.02, 0.14, 0.105, 0.07, 0.12, 1.0, 1.0, -2.0, -2.0, wing, 1.0);
        // Dış kanat uçları (iç kanatlarla x=0.33..0.36 arasında bindirmeli, kopmaz)
        add_voxel_box(verts, idxs, base_v, 0.46, -0.01, 0.13, 0.08, 0.075, 0.115, 1.0, 1.0, -2.0, -2.0, wing, 1.0);
        add_voxel_box(verts, idxs, base_v, -0.46, -0.01, 0.13, 0.08, 0.075, 0.115, 1.0, 1.0, -2.0, -2.0, wing, 1.0);
        finish_species(ranges, SPECIES_BIRD, vs, is, idxs);
    }

    // 9: 3B MİKRO-VOKSEL BALIK (`SPECIES_FISH`, norm_ao.w = -3.0 -> su altı yüzme & kuyruk salınımı)
    {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        let body = [0.88, 0.92, 0.96];
        let fin = [0.96, 0.72, 0.42];
        add_voxel_box(verts, idxs, base_v, 0.0, 0.04, 0.065, 0.16, 0.0, 0.12, 0.05, 0.05, -3.0, -3.0, body, 1.0);
        add_voxel_box(verts, idxs, base_v, 0.0, 0.20, 0.045, 0.06, 0.02, 0.10, 0.0, 0.0, -3.0, -3.0, body, 1.0);
        add_voxel_box(verts, idxs, base_v, 0.0, 0.0, 0.015, 0.07, 0.12, 0.17, 0.15, 0.20, -3.0, -3.0, fin, 0.6);
        add_voxel_box(verts, idxs, base_v, 0.0, -0.14, 0.035, 0.06, 0.03, 0.09, 0.55, 0.55, -3.0, -3.0, body, 1.0);
        add_voxel_box(verts, idxs, base_v, 0.0, -0.23, 0.018, 0.07, -0.01, 0.13, 1.0, 1.0, -3.0, -3.0, fin, 0.8);
        finish_species(ranges, SPECIES_FISH, vs, is, idxs);
    }

    // 10: 3B MİKRO-VOKSEL ATEŞ BÖCEĞİ (`SPECIES_FIREFLY`, norm_ao.w = -4.0 -> gece/alacakaranlık parıltısı)
    {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        let glow = [1.0, 0.96, 0.45];
        let head = [0.18, 0.16, 0.14];
        add_voxel_box(verts, idxs, base_v, 0.0, 0.0, 0.035, 0.045, 0.0, 0.065, 0.0, 0.0, -4.0, -4.0, glow, 1.0);
        add_voxel_box(verts, idxs, base_v, 0.0, 0.05, 0.024, 0.024, 0.015, 0.05, 0.0, 0.0, -4.0, -4.0, head, 0.0);
        finish_species(ranges, SPECIES_FIREFLY, vs, is, idxs);
    }

    // 11: SU ALTI YOSUN ŞERİDİ (`SPECIES_KELP`, rüzgar/akıntıyla dalgalanan çok boğumlu sap)
    {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        let col_lo = [0.18, 0.38, 0.24];
        let col_hi = [0.26, 0.50, 0.32];
        add_voxel_box(verts, idxs, base_v, 0.0, 0.0, 0.048, 0.048, 0.0, 0.36, 0.0, 0.22, 0.55, 0.72, col_lo, 2.0);
        add_voxel_box(verts, idxs, base_v, 0.03, 0.02, 0.056, 0.036, 0.34, 0.74, 0.22, 0.52, 0.72, 0.86, col_hi, 2.0);
        add_voxel_box(verts, idxs, base_v, -0.03, -0.02, 0.054, 0.034, 0.72, 1.14, 0.52, 0.86, 0.84, 0.96, col_hi, 2.0);
        add_voxel_box(verts, idxs, base_v, 0.02, -0.03, 0.042, 0.028, 1.12, 1.46, 0.86, 1.12, 0.92, 1.0, col_hi, 2.0);
        finish_species(ranges, SPECIES_KELP, vs, is, idxs);
    }

    // 12: SU ALTI DALLANAN MERCAN KÜMESİ (`SPECIES_CORAL`, sabit deniz tabanı mercanı)
    {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        let base_col = [0.76, 0.44, 0.52];
        let tip_col = [0.96, 0.58, 0.48];
        add_voxel_box(verts, idxs, base_v, 0.0, 0.0, 0.075, 0.075, 0.0, 0.14, 0.0, 0.0, 0.56, 0.80, base_col, 2.0);
        add_voxel_box(verts, idxs, base_v, 0.08, 0.05, 0.045, 0.045, 0.10, 0.30, 0.0, 0.0, 0.78, 0.96, tip_col, 2.0);
        add_voxel_box(verts, idxs, base_v, -0.08, 0.04, 0.045, 0.045, 0.09, 0.26, 0.0, 0.0, 0.76, 0.95, tip_col, 2.0);
        add_voxel_box(verts, idxs, base_v, 0.01, -0.09, 0.042, 0.042, 0.11, 0.33, 0.0, 0.0, 0.80, 1.0, tip_col, 2.0);
        finish_species(ranges, SPECIES_CORAL, vs, is, idxs);
    }

    // 13 & 14: UZAK CHUNK AĞAÇ BİLLBOARD KARTLARI (Çapraz çift-yüzlü 4+4 üçgen, 70..820 m arası sıfır yük!)
    let mut add_crossed_billboard = |sp: usize, tag_base: f32, half_w: f32, h: f32| {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        let col = [1.0f32, 1.0, 1.0];
        let mut push_double_quad = |p0: [f32; 3], p1: [f32; 3], p2: [f32; 3], p3: [f32; 3]| {
            // Ön yüz (u: 0->1, v: tag_base -> tag_base + 1)
            push_tri(verts, idxs, base_v, p0, p1, p2, 0.0, 1.0, 1.0, tag_base, tag_base, tag_base + 1.0, col, 1.0);
            push_tri(verts, idxs, base_v, p0, p2, p3, 0.0, 1.0, 0.0, tag_base, tag_base + 1.0, tag_base + 1.0, col, 1.0);
            // Arka yüz (cull_mode=BACK iken her açıdan görünür)
            push_tri(verts, idxs, base_v, p1, p0, p3, 1.0, 0.0, 0.0, tag_base, tag_base, tag_base + 1.0, col, 1.0);
            push_tri(verts, idxs, base_v, p1, p3, p2, 1.0, 0.0, 1.0, tag_base, tag_base + 1.0, tag_base + 1.0, col, 1.0);
        };
        push_double_quad([-half_w, 0.0, 0.0], [half_w, 0.0, 0.0], [half_w, h, 0.0], [-half_w, h, 0.0]);
        push_double_quad([0.0, 0.0, -half_w], [0.0, 0.0, half_w], [0.0, h, half_w], [0.0, h, -half_w]);
        finish_species(ranges, sp, vs, is, idxs);
    };
    add_crossed_billboard(SPECIES_DISTANT_TREE, 10.0, 0.45, 1.0);
    add_crossed_billboard(SPECIES_DISTANT_PINE, 12.0, 0.42, 1.0);

}
