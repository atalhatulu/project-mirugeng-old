use crate::vox_loader::{mesh_vox_to_flora, VoxMeshConfig};
use super::{
    add_voxel_box, finish_species, try_load_vox, FloraMeshRange, FloraVertex,
    PROP_CACTUS_VARIANTS, PROP_LOG_VARIANTS, PROP_MUSHROOM_VARIANTS, PROP_ROCK_VARIANTS,
    SPECIES_OBJ_CAMPFIRE, SPECIES_OBJ_CUBE, SPECIES_OBJ_FURNACE, SPECIES_OBJ_LAMP,
    SPECIES_OBJ_TORCH, SPECIES_OBJ_WORKBENCH, SPECIES_PROP_CACTUS_BASE, SPECIES_PROP_LOG_BASE,
    SPECIES_PROP_MUSHROOM_BASE, SPECIES_PROP_ROCK_BASE,
};

pub(super) fn append_props_and_objects(
    verts: &mut Vec<FloraVertex>,
    idxs: &mut Vec<u32>,
    ranges: &mut [FloraMeshRange],
    vox_loaded_count: &mut usize,
) {
    // 45..59: PROSEDÜREL HARİCİ DOĞA OBJELERİ (4 kaktüs, 4 kaya/taş, 4 mantar, 2 kütük/kök)
    // Her biri deterministik tohumdan farklı boyut, dal/kol ve blok silüetiyle üretilir;
    // arazi chunk geometrisini asla bölmez!
    let prop_rng = |s: u64| -> Box<dyn FnMut() -> f32> {
        let mut st = s ^ 0xA5A5_1234_5678_9ABC;
        Box::new(move || {
            st = st.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((st >> 40) as f32) / ((1u32 << 24) as f32)
        })
    };

    // 45..49: 4 Prosedürel Çöl Kaktüsü varyantı
    for vi in 0..PROP_CACTUS_VARIANTS {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        let mut rnd = prop_rng(0xCA00 + vi as u64 * 97);
        let stem_h = 1.65 + (vi as f32) * 0.42 + rnd() * 0.35;
        let stem_r = 0.17 + (vi % 2) as f32 * 0.03;
        let col_main = [0.24, 0.54, 0.21];
        let col_rib = [0.30, 0.62, 0.24];
        let col_dark = [0.18, 0.43, 0.16];
        // Ana gövde + üst kubbe
        add_voxel_box(
            verts, idxs, base_v, 0.0, 0.0, stem_r, stem_r, 0.0, stem_h, 0.0, 0.0,
            0.55, 0.96, col_main, 1.0,
        );
        add_voxel_box(
            verts,
            idxs,
            base_v,
            0.0,
            0.0,
            stem_r * 0.72,
            stem_r * 0.72,
            stem_h,
            stem_h + 0.16,
            0.0,
            0.0,
            0.90,
            1.0,
            col_rib,
            1.0,
        );
        // Kaburga çıkıntıları
        for &(rx, rz) in &[(stem_r * 0.92, 0.0), (-stem_r * 0.92, 0.0), (0.0, stem_r * 0.92), (0.0, -stem_r * 0.92)] {
            add_voxel_box(
                verts,
                idxs,
                base_v,
                rx,
                rz,
                0.045,
                0.045,
                0.08,
                stem_h - 0.10,
                0.0,
                0.0,
                0.62,
                0.92,
                col_dark,
                1.0,
            );
        }
        // Asimetrik 1..3 kol (her varyantta farklı sayı, yükseklik ve yön)
        let arm_count = match vi {
            0 => 2,
            1 => 1,
            2 => 3,
            _ => 2,
        };
        for ai in 0..arm_count {
            let ang = (ai as f32) * 2.15 + (vi as f32) * 0.85 + (rnd() - 0.5) * 0.4;
            let dx = ang.cos();
            let dz = ang.sin();
            let ay = stem_h * (0.34 + 0.18 * ai as f32 + rnd() * 0.12);
            let reach = 0.36 + rnd() * 0.18;
            let arm_r = stem_r * 0.72;
            let arm_rise = 0.48 + rnd() * 0.46;
            // Yatay dirsek
            add_voxel_box(
                verts,
                idxs,
                base_v,
                dx * reach * 0.55,
                dz * reach * 0.55,
                (dx.abs() * reach * 0.5).max(arm_r),
                (dz.abs() * reach * 0.5).max(arm_r),
                ay - arm_r * 0.8,
                ay + arm_r * 0.8,
                0.0,
                0.0,
                0.70,
                0.90,
                col_main,
                1.0,
            );
            // Dikey kol uzantısı
            add_voxel_box(
                verts,
                idxs,
                base_v,
                dx * reach,
                dz * reach,
                arm_r,
                arm_r,
                ay - arm_r * 0.6,
                ay + arm_rise,
                0.0,
                0.0,
                0.76,
                0.98,
                col_rib,
                1.0,
            );
        }
        // Bazı varyantların tepesinde çöl kaktüs çiçeği
        if vi % 2 == 1 {
            let bloom = if vi == 1 {
                [0.95, 0.42, 0.56]
            } else {
                [0.98, 0.82, 0.24]
            };
            add_voxel_box(
                verts,
                idxs,
                base_v,
                0.0,
                0.0,
                0.075,
                0.075,
                stem_h + 0.14,
                stem_h + 0.28,
                0.0,
                0.0,
                0.95,
                1.0,
                bloom,
                0.0,
            );
        }
        finish_species(ranges, SPECIES_PROP_CACTUS_BASE + vi, vs, is, idxs);
    }

    // 49..53: SIFIRDAN 4 Prosedürel 6.25 cm Yosunlu Alp Kayası (gerçek 6.25 cm çözünürlük, üstte yosun + 3B komşuluk AO)
    for vi in 0..PROP_ROCK_VARIANTS {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        let mut rnd = prop_rng(0x80C4 + vi as u64 * 131);
        const V: f32 = 0.0625;
        let (rx_v, ry_v, rz_v, flat_top): (f32, f32, f32, bool) = match vi {
            0 => (7.5, 5.2, 6.4, false), // Dolgun Alp orman kayası
            1 => (6.6, 6.8, 5.8, false), // Katmanlı yüksek granit blok
            2 => (8.8, 3.8, 7.2, true),  // Yassı kıyı / dere taşı
            _ => (5.6, 8.2, 5.4, false), // Köşeli sivri dağ kayası
        };
        let gx_min = -(rx_v.ceil() as i32) - 2;
        let gx_max = (rx_v.ceil() as i32) + 2;
        let gz_min = -(rz_v.ceil() as i32) - 2;
        let gz_max = (rz_v.ceil() as i32) + 2;
        let gy_max = (ry_v.ceil() as i32) + 1;

        let nx = (gx_max - gx_min + 1) as usize;
        let ny = (gy_max + 3) as usize; // y = -2..=gy_max
        let nz = (gz_max - gz_min + 1) as usize;
        let mut grid = vec![false; nx * ny * nz];
        let gidx = |x: i32, y: i32, z: i32| -> Option<usize> {
            let ix = x - gx_min;
            let iy = y + 2;
            let iz = z - gz_min;
            if ix < 0 || iy < 0 || iz < 0 || ix as usize >= nx || iy as usize >= ny || iz as usize >= nz {
                None
            } else {
                Some(((iy as usize) * nz + (iz as usize)) * nx + (ix as usize))
            }
        };

        let p0 = rnd() * 6.28;
        let p1 = rnd() * 6.28;
        let p2 = rnd() * 6.28;
        for y in -2..=gy_max {
            for z in gz_min..=gz_max {
                for x in gx_min..=gx_max {
                    let xf = x as f32 / rx_v;
                    let yf = (y.max(0) as f32) / ry_v;
                    let zf = z as f32 / rz_v;
                    let mut d = (xf * xf + yf * yf * 1.15 + zf * zf).sqrt();
                    let n1 = (x as f32 * 0.42 + p0).sin() * (z as f32 * 0.38 + p1).cos() * 0.17;
                    let n2 = (y as f32 * 0.55 + x as f32 * 0.34 + p2).sin() * 0.13;
                    let n3 = ((x * 13 + z * 29 + y * 7) as f32 * 0.65).sin() * 0.05;
                    d += n1 + n2 + n3;
                    if flat_top && y as f32 > ry_v * 0.62 {
                        d += 0.36;
                    }
                    // İkincil yan kaya omuzu (doğal küme silüeti)
                    let side_d = if vi <= 1 {
                        let sx = (x as f32 - rx_v * 0.62) / (rx_v * 0.56);
                        let sy = (y.max(0) as f32) / (ry_v * 0.54);
                        let sz = (z as f32 + rz_v * 0.36) / (rz_v * 0.54);
                        (sx * sx + sy * sy + sz * sz).sqrt() + n2 * 0.8
                    } else {
                        9.0
                    };
                    if d <= 0.96 || side_d <= 0.90 {
                        if let Some(i) = gidx(x, y, z) {
                            grid[i] = true;
                        }
                    }
                }
            }
        }

        let is_solid = |x: i32, y: i32, z: i32| -> bool {
            gidx(x, y, z).is_some_and(|i| grid[i])
        };

        for y in -2..=gy_max {
            for z in gz_min..=gz_max {
                for x in gx_min..=gx_max {
                    if !is_solid(x, y, z) {
                        continue;
                    }
                    let top_open = !is_solid(x, y + 1, z);
                    let exposed = top_open
                        || !is_solid(x + 1, y, z)
                        || !is_solid(x - 1, y, z)
                        || !is_solid(x, y - 1, z)
                        || !is_solid(x, y, z + 1)
                        || !is_solid(x, y, z - 1);
                    if !exposed {
                        continue;
                    }
                    let h_t = ((y + 2) as f32 / (gy_max + 3) as f32).clamp(0.0, 1.0);
                    let jitter = (((x * 37 ^ y * 17 ^ z * 53) & 15) as f32 / 15.0 - 0.5) * 0.12;
                    // Üst açık yüzlerde doğal koyu Alp yosunu yamaları (varyant 0, 1 ve 2'de)
                    let moss_n = (x as f32 * 0.48 + p1).sin() * (z as f32 * 0.44 + p0).cos();
                    let is_moss_cap = vi < 3 && top_open && y >= 1 && moss_n > 0.12;
                    let (col, tint_mask) = if is_moss_cap {
                        let m_sh = (0.85 + jitter).clamp(0.72, 1.05);
                        ([0.19 * m_sh, 0.29 * m_sh, 0.12 * m_sh], 0.0)
                    } else {
                        let shade = (0.48 + h_t * 0.26 + jitter).clamp(0.38, 0.80);
                        ([shade * 0.96, shade * 0.98, shade * 1.04], 1.0)
                    };
                    // 3B komşuluk AO: alt ve girintili taş yüzeyleri koyu, tepe kenarları aydınlık
                    let mut occ = 0u32;
                    for &(ox, oz) in &[(1, 0), (-1, 0), (0, 1), (0, -1)] {
                        if is_solid(x + ox, y + 1, z + oz) {
                            occ += 1;
                        }
                    }
                    let ao_base = (0.44 + h_t * 0.36 - occ as f32 * 0.07).clamp(0.32, 0.92);
                    let ao_top = (ao_base + 0.14).clamp(0.42, 1.0);
                    add_voxel_box(
                        verts,
                        idxs,
                        base_v,
                        x as f32 * V,
                        z as f32 * V,
                        V * 0.5,
                        V * 0.5,
                        y as f32 * V,
                        (y + 1) as f32 * V,
                        0.0,
                        0.0,
                        ao_base,
                        ao_top,
                        col,
                        tint_mask,
                    );
                }
            }
        }
        finish_species(ranges, SPECIES_PROP_ROCK_BASE + vi, vs, is, idxs);
    }

    // 53..57: SIFIRDAN 4 Prosedürel 6.25 cm Orman Mantarı Kümesi (kubbeli şapka, kavisli sap, alt gölge)
    for vi in 0..PROP_MUSHROOM_VARIANTS {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        const V: f32 = 0.0625;
        let stem = [0.86, 0.81, 0.72];
        let cap = [0.88, 0.84, 0.78]; // Örnek tint (tarçın / krem / kahve) ile renklenir
        let gill = [0.52, 0.45, 0.36];
        let specs: &[(f32, f32, i32, f32)] = match vi {
            0 => &[(0.0, 0.0, 4, 2.2), (-2.6, 1.6, 2, 1.3), (2.2, 1.9, 3, 1.5)],
            1 => &[(0.0, 0.0, 5, 1.7), (2.0, -1.4, 4, 1.4), (-1.8, -1.6, 3, 1.2)],
            2 => &[(0.0, 0.0, 3, 2.8), (-3.0, -1.2, 2, 1.5)],
            _ => &[(0.0, 0.0, 3, 1.6), (1.9, 1.3, 2, 1.2), (-1.6, 1.5, 3, 1.4), (-0.7, -1.9, 2, 1.1)],
        };
        for &(mx, mz, mh, cap_r) in specs {
            // Sap
            add_voxel_box(
                verts,
                idxs,
                base_v,
                mx * V,
                mz * V,
                V * 0.48,
                V * 0.48,
                0.0,
                mh as f32 * V,
                0.0,
                0.15,
                0.48,
                0.80,
                stem,
                0.0,
            );
            let cy = mh as f32 * V;
            // Alt lamel halkası (koyu AO)
            add_voxel_box(
                verts,
                idxs,
                base_v,
                mx * V,
                mz * V,
                cap_r * V * 0.85,
                cap_r * V * 0.85,
                cy - V * 0.2,
                cy + V * 0.3,
                0.14,
                0.18,
                0.42,
                0.56,
                gill,
                0.0,
            );
            // Ana şapka + üst kubbe
            add_voxel_box(
                verts,
                idxs,
                base_v,
                mx * V,
                mz * V,
                cap_r * V,
                cap_r * V,
                cy + V * 0.2,
                cy + V * 1.15,
                0.16,
                0.24,
                0.82,
                0.96,
                cap,
                3.0,
            );
            add_voxel_box(
                verts,
                idxs,
                base_v,
                mx * V,
                mz * V,
                cap_r * V * 0.62,
                cap_r * V * 0.62,
                cy + V * 1.1,
                cy + V * 1.75,
                0.20,
                0.26,
                0.90,
                1.0,
                cap,
                3.0,
            );
        }
        finish_species(ranges, SPECIES_PROP_MUSHROOM_BASE + vi, vs, is, idxs);
    }

    // 57..59: SIFIRDAN 2 Prosedürel 6.25 cm Yosunlu Devrilmiş Ladin Kütüğü & Eski Kök
    for vi in 0..PROP_LOG_VARIANTS {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        const V: f32 = 0.0625;
        let bark_lo = [0.22, 0.14, 0.09];
        let bark_hi = [0.31, 0.21, 0.13];
        let heart = [0.54, 0.39, 0.23];
        let moss_lo = [0.16, 0.26, 0.11];
        let moss_hi = [0.23, 0.35, 0.14];

        if vi == 0 {
            // 6.25 cm silindirik devrilmiş ladin gövdesi (2.5 m uzunluk, kırık uç, üstü yosunlu, kırık dal)
            let half_len = 20i32;
            let rad = 3.2f32;
            for ix in -half_len..=half_len {
                let end_cut = ix.abs() == half_len;
                for iy in -1..=6i32 {
                    for iz in -4..=4i32 {
                        let dy = iy as f32 - 2.2;
                        let dz = iz as f32;
                        let r = (dy * dy + dz * dz).sqrt();
                        let bark_n = ((ix * 19 ^ iy * 31 ^ iz * 13) & 7) as f32 * 0.06;
                        if r > rad + bark_n - 0.15 {
                            continue;
                        }
                        // Yalnızca kabuk ve kesik uç vokselleri (iç boş -> 0 gereksiz üçgen!)
                        let is_shell = end_cut || r >= rad - 1.05;
                        if !is_shell {
                            continue;
                        }
                        let is_top_moss = !end_cut
                            && iy >= 4
                            && dz.abs() <= 2.0
                            && ((ix as f32 * 0.38).sin() + (iz as f32 * 0.7).cos()) > 0.05;
                        let (col, tint_mask) = if is_top_moss {
                            (if (ix + iz) & 1 == 0 { moss_lo } else { moss_hi }, 0.0)
                        } else if end_cut && r < rad - 0.75 {
                            (heart, 0.0)
                        } else if ((ix * 7 + iy * 11 + iz * 5) & 3) == 0 {
                            (bark_hi, 1.0)
                        } else {
                            (bark_lo, 1.0)
                        };
                        let ao_b = (0.40 + ((iy + 1) as f32 / 7.0) * 0.46).clamp(0.36, 0.90);
                        let ao_t = (ao_b + 0.12).clamp(0.45, 1.0);
                        add_voxel_box(
                            verts,
                            idxs,
                            base_v,
                            ix as f32 * V,
                            iz as f32 * V,
                            V * 0.5,
                            V * 0.5,
                            iy as f32 * V,
                            (iy + 1) as f32 * V,
                            0.0,
                            0.0,
                            ao_b,
                            ao_t,
                            col,
                            tint_mask,
                        );
                    }
                }
            }
            // Yanından çıkan küçük kırık dal çıkıntısı
            for s in 0..5i32 {
                add_voxel_box(
                    verts,
                    idxs,
                    base_v,
                    (6 + s / 2) as f32 * V,
                    (3 + s) as f32 * V,
                    V * 0.55,
                    V * 0.55,
                    (2 + s) as f32 * V,
                    (3 + s) as f32 * V,
                    0.0,
                    0.0,
                    0.62,
                    0.88,
                    if s == 4 { heart } else { bark_lo },
                    if s == 4 { 0.0 } else { 1.0 },
                );
            }
        } else {
            // 6.25 cm yosunlu yaşlı ladin kütüğü (köklü, tırtıklı kesik üst yüz, yosun yamalı)
            for iy in -1..=8i32 {
                let rad = 5.4 - (iy.max(0) as f32) * 0.24;
                for iz in -7..=7i32 {
                    for ix in -7..=7i32 {
                        let r = ((ix * ix + iz * iz) as f32).sqrt();
                        // Tabanda 4 yöne uzanan kök çıkıntıları
                        let ang = (iz as f32).atan2(ix as f32);
                        let root_flange = if iy <= 2 {
                            (ang * 4.0).cos().max(0.0) * (3 - iy.max(0)) as f32 * 0.85
                        } else {
                            0.0
                        };
                        let eff_r = rad + root_flange;
                        if r > eff_r {
                            continue;
                        }
                        let is_top = iy == 8 || (iy == 7 && (ix + iz).abs() % 3 == 0);
                        let is_shell = is_top || r >= eff_r - 1.1;
                        if !is_shell {
                            continue;
                        }
                        let is_moss = (iy >= 7 && ix > 0 && iz > -2)
                            || (iy <= 2 && r > rad + 0.5 && (ix + iz) & 1 == 0);
                        let (col, tint_mask) = if is_moss {
                            (if (ix ^ iz) & 1 == 0 { moss_lo } else { moss_hi }, 0.0)
                        } else if is_top && r < eff_r - 0.9 {
                            (heart, 0.0)
                        } else if ((ix * 13 + iy * 7 + iz * 19) & 3) == 0 {
                            (bark_hi, 1.0)
                        } else {
                            (bark_lo, 1.0)
                        };
                        let ao_b = (0.42 + ((iy + 1) as f32 / 9.0) * 0.48).clamp(0.38, 0.92);
                        let ao_t = (ao_b + 0.10).clamp(0.48, 1.0);
                        add_voxel_box(
                            verts,
                            idxs,
                            base_v,
                            ix as f32 * V,
                            iz as f32 * V,
                            V * 0.5,
                            V * 0.5,
                            iy as f32 * V,
                            (iy + 1) as f32 * V,
                            0.0,
                            0.0,
                            ao_b,
                            ao_t,
                            col,
                            tint_mask,
                        );
                    }
                }
            }
        }
        finish_species(ranges, SPECIES_PROP_LOG_BASE + vi, vs, is, idxs);
    }

    // 45: TEK PARÇA 1 m × 1 m × 1 m ATOMİK BLOK / IŞIK BLOĞU (`SPECIES_OBJ_CUBE`)
    {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        add_voxel_box(
            verts,
            idxs,
            base_v,
            0.0,
            0.0,
            0.50,
            0.50,
            0.0,
            1.0,
            0.0,
            0.0,
            0.88,
            1.0,
            [1.0, 1.0, 1.0],
            1.0,
        );
        finish_species(ranges, SPECIES_OBJ_CUBE, vs, is, idxs);
    }

    // 46: TEK PARÇA 3B VOKSEL MEŞALE (`SPECIES_OBJ_TORCH`: ahşap sap + HDR parlayan alev ucu)
    {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        if let Some(vox) = try_load_vox("torch.vox") {
            mesh_vox_to_flora(
                &vox,
                VoxMeshConfig {
                    voxel_size: 0.055,
                    ..VoxMeshConfig::default()
                },
                verts,
                idxs,
                base_v,
            );
            *vox_loaded_count += 1;
        } else {
            let wood = [0.42, 0.26, 0.13];
            let band = [0.22, 0.20, 0.19];
            let flame = [1.0, 0.88, 0.55];
            add_voxel_box(verts, idxs, base_v, 0.0, 0.0, 0.075, 0.075, 0.0, 0.62, 0.0, 0.0, 0.72, 0.92, wood, 0.0);
            add_voxel_box(verts, idxs, base_v, 0.0, 0.0, 0.095, 0.095, 0.56, 0.65, 0.0, 0.0, 0.80, 0.95, band, 0.0);
            // Parlayan alev (tint_mask = 3.0 -> HDR emissive)
            add_voxel_box(verts, idxs, base_v, 0.0, 0.0, 0.09, 0.09, 0.65, 0.84, 0.0, 0.0, 1.0, 1.0, flame, 3.0);
            add_voxel_box(verts, idxs, base_v, 0.0, 0.0, 0.05, 0.05, 0.84, 0.94, 0.0, 0.0, 1.0, 1.0, [1.0, 0.96, 0.78], 3.0);
        }
        finish_species(ranges, SPECIES_OBJ_TORCH, vs, is, idxs);
    }

    // 47: TEK PARÇA 3B FENER / KRİSTAL LAMBA (`SPECIES_OBJ_LAMP`)
    {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        if let Some(vox) = try_load_vox("lantern.vox") {
            mesh_vox_to_flora(
                &vox,
                VoxMeshConfig {
                    voxel_size: 0.058,
                    ..VoxMeshConfig::default()
                },
                verts,
                idxs,
                base_v,
            );
            *vox_loaded_count += 1;
        } else {
            let iron = [0.18, 0.20, 0.24];
            add_voxel_box(verts, idxs, base_v, 0.0, 0.0, 0.24, 0.24, 0.0, 0.09, 0.0, 0.0, 0.72, 0.88, iron, 0.0);
            add_voxel_box(verts, idxs, base_v, 0.0, 0.0, 0.24, 0.24, 0.54, 0.64, 0.0, 0.0, 0.85, 0.95, iron, 0.0);
            add_voxel_box(verts, idxs, base_v, 0.0, 0.0, 0.14, 0.14, 0.64, 0.74, 0.0, 0.0, 0.90, 1.0, iron, 0.0);
            // Parlayan cam çekirdek (tint_mask = 3.0 -> inst_rot_color.yzw ile renklendirilen HDR parıltı)
            add_voxel_box(verts, idxs, base_v, 0.0, 0.0, 0.19, 0.19, 0.09, 0.54, 0.0, 0.0, 1.0, 1.0, [1.0, 1.0, 1.0], 3.0);
        }
        finish_species(ranges, SPECIES_OBJ_LAMP, vs, is, idxs);
    }

    // 48: TEK PARÇA 3B KAMP ATEŞİ (`SPECIES_OBJ_CAMPFIRE`)
    {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        let log = [0.32, 0.20, 0.11];
        let stone = [0.36, 0.36, 0.38];
        add_voxel_box(verts, idxs, base_v, 0.0, 0.0, 0.44, 0.10, 0.0, 0.18, 0.0, 0.0, 0.70, 0.88, log, 0.0);
        add_voxel_box(verts, idxs, base_v, 0.0, 0.0, 0.10, 0.44, 0.0, 0.18, 0.0, 0.0, 0.70, 0.88, log, 0.0);
        add_voxel_box(verts, idxs, base_v, 0.36, 0.36, 0.12, 0.12, 0.0, 0.16, 0.0, 0.0, 0.72, 0.88, stone, 0.0);
        add_voxel_box(verts, idxs, base_v, -0.36, 0.36, 0.12, 0.12, 0.0, 0.16, 0.0, 0.0, 0.72, 0.88, stone, 0.0);
        add_voxel_box(verts, idxs, base_v, 0.36, -0.36, 0.12, 0.12, 0.0, 0.16, 0.0, 0.0, 0.72, 0.88, stone, 0.0);
        add_voxel_box(verts, idxs, base_v, -0.36, -0.36, 0.12, 0.12, 0.0, 0.16, 0.0, 0.0, 0.72, 0.88, stone, 0.0);
        // Parlayan kor ve alev çekirdeği
        add_voxel_box(verts, idxs, base_v, 0.0, 0.0, 0.22, 0.22, 0.06, 0.28, 0.0, 0.0, 1.0, 1.0, [1.0, 0.62, 0.22], 3.0);
        add_voxel_box(verts, idxs, base_v, 0.0, 0.0, 0.12, 0.12, 0.28, 0.50, 0.0, 0.0, 1.0, 1.0, [1.0, 0.86, 0.42], 3.0);
        finish_species(ranges, SPECIES_OBJ_CAMPFIRE, vs, is, idxs);
    }

    // 49: TEK PARÇA 3B ÇALIŞMA MASASI (`SPECIES_OBJ_WORKBENCH`: 4 bacak, alt raf, ızgaralı tezgah + üstte çekiç/testere!)
    {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        let leg = [0.34, 0.21, 0.11];
        let plank = [0.64, 0.44, 0.23];
        let top_dark = [0.46, 0.29, 0.15];
        let steel = [0.76, 0.80, 0.86];
        // 4 sağlam köşe ayağı
        for &(lx, lz) in &[(-0.38, -0.38), (0.38, -0.38), (-0.38, 0.38), (0.38, 0.38)] {
            add_voxel_box(verts, idxs, base_v, lx, lz, 0.09, 0.09, 0.0, 0.78, 0.0, 0.0, 0.68, 0.90, leg, 0.0);
        }
        // Alt çapraz raf
        add_voxel_box(verts, idxs, base_v, 0.0, 0.0, 0.40, 0.40, 0.20, 0.27, 0.0, 0.0, 0.72, 0.86, top_dark, 0.0);
        // Kalın meşe tezgah tablası + yan çerçeve
        add_voxel_box(verts, idxs, base_v, 0.0, 0.0, 0.50, 0.50, 0.78, 0.94, 0.0, 0.0, 0.82, 0.98, plank, 0.0);
        // Üstte ızgara çizgileri (çalışma tezgahı deseni)
        add_voxel_box(verts, idxs, base_v, -0.14, 0.0, 0.018, 0.44, 0.94, 0.955, 0.0, 0.0, 0.88, 0.95, top_dark, 0.0);
        add_voxel_box(verts, idxs, base_v, 0.14, 0.0, 0.018, 0.44, 0.94, 0.955, 0.0, 0.0, 0.88, 0.95, top_dark, 0.0);
        add_voxel_box(verts, idxs, base_v, 0.0, -0.14, 0.44, 0.018, 0.94, 0.955, 0.0, 0.0, 0.88, 0.95, top_dark, 0.0);
        add_voxel_box(verts, idxs, base_v, 0.0, 0.14, 0.44, 0.018, 0.94, 0.955, 0.0, 0.0, 0.88, 0.95, top_dark, 0.0);
        // Tezgah üstünde 3B çekiç (ahşap sap + çelik baş) ve küçük testere
        add_voxel_box(verts, idxs, base_v, -0.24, 0.22, 0.14, 0.03, 0.94, 0.99, 0.0, 0.0, 0.90, 1.0, leg, 0.0);
        add_voxel_box(verts, idxs, base_v, -0.11, 0.22, 0.045, 0.085, 0.94, 1.01, 0.0, 0.0, 0.92, 1.0, steel, 0.0);
        add_voxel_box(verts, idxs, base_v, 0.24, -0.22, 0.15, 0.045, 0.94, 0.98, 0.0, 0.0, 0.92, 1.0, steel, 0.0);
        finish_species(ranges, SPECIES_OBJ_WORKBENCH, vs, is, idxs);
    }

    // 50: TEK PARÇA 3B TAŞ FIRIN (`SPECIES_OBJ_FURNACE`: taş duvarlar, ön ateş ağzı, kor/alev, baca!)
    {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        let stone_dark = [0.30, 0.31, 0.34];
        let stone_mid = [0.46, 0.47, 0.50];
        let stone_top = [0.38, 0.39, 0.42];
        let soot = [0.10, 0.09, 0.10];
        // Alt taş kaide
        add_voxel_box(verts, idxs, base_v, 0.0, 0.0, 0.49, 0.49, 0.0, 0.16, 0.0, 0.0, 0.72, 0.88, stone_dark, 0.0);
        // Arka duvar + sol/sağ yan duvarlar (ön +Z ateş ağzı açık kalır)
        add_voxel_box(verts, idxs, base_v, 0.0, -0.12, 0.48, 0.36, 0.16, 0.88, 0.0, 0.0, 0.78, 0.94, stone_mid, 0.0);
        add_voxel_box(verts, idxs, base_v, -0.35, 0.28, 0.13, 0.20, 0.16, 0.88, 0.0, 0.0, 0.76, 0.92, stone_mid, 0.0);
        add_voxel_box(verts, idxs, base_v, 0.35, 0.28, 0.13, 0.20, 0.16, 0.88, 0.0, 0.0, 0.76, 0.92, stone_mid, 0.0);
        // Ön kemer üstü + üst taş tabla + kısa baca
        add_voxel_box(verts, idxs, base_v, 0.0, 0.34, 0.24, 0.14, 0.54, 0.88, 0.0, 0.0, 0.78, 0.94, stone_dark, 0.0);
        add_voxel_box(verts, idxs, base_v, 0.0, 0.0, 0.50, 0.50, 0.88, 0.98, 0.0, 0.0, 0.84, 0.98, stone_top, 0.0);
        add_voxel_box(verts, idxs, base_v, 0.0, -0.16, 0.20, 0.20, 0.98, 1.16, 0.0, 0.0, 0.80, 0.95, stone_dark, 0.0);
        // Ateş haznesi içi koyu is + HDR parlayan kor/alev çekirdeği!
        add_voxel_box(verts, idxs, base_v, 0.0, 0.26, 0.22, 0.04, 0.16, 0.54, 0.0, 0.0, 0.50, 0.65, soot, 0.0);
        add_voxel_box(verts, idxs, base_v, 0.0, 0.34, 0.20, 0.10, 0.16, 0.32, 0.0, 0.0, 1.0, 1.0, [1.0, 0.48, 0.14], 3.0);
        add_voxel_box(verts, idxs, base_v, 0.0, 0.36, 0.12, 0.07, 0.32, 0.46, 0.0, 0.0, 1.0, 1.0, [1.0, 0.84, 0.34], 3.0);
        finish_species(ranges, SPECIES_OBJ_FURNACE, vs, is, idxs);
    }

}
