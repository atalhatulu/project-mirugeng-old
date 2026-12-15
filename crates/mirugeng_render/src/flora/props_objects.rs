use crate::vox_loader::{mesh_vox_to_flora, VoxMeshConfig};
use super::{
    add_voxel_box, finish_species, try_load_vox, FloraMeshRange, FloraVertex, VoxelPropGrid,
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

    // 45..49: 0..1 = 2 Nadir 6.25 cm Yosunlu Kuzey Odak Noktası (Eski Taş Sunak/Harabe + Taş Sınır Anıtı), 2..3 = Çöl Kaktüsü
    for vi in 0..PROP_CACTUS_VARIANTS {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        if vi == 0 {
            // ODak Noktası 1: Yosunlu Eski Taş Sunak / Harabe Kemeri (gerçek 6.25 cm VoxelPropGrid, scale=1.0)
            const V: f32 = 0.0625;
            let mut g = VoxelPropGrid::new();
            let stone_dark = [0.22, 0.25, 0.27];
            let stone_mid = [0.32, 0.36, 0.38];
            let stone_hi = [0.42, 0.46, 0.48];
            let moss_dark = [0.11, 0.24, 0.17];
            let moss_mid = [0.16, 0.32, 0.22];
            // 2 basamaklı yosunlu taş kaide (36x24 küp = 2.25 m x 1.50 m)
            for iy in -2..4i32 {
                let shrink = if iy >= 2 { 4 } else { 0 };
                for iz in (-12 + shrink)..=(12 - shrink) {
                    for ix in (-18 + shrink)..=(18 - shrink) {
                        let h = ((ix * 73 ^ iz * 199 ^ iy * 31) & 255) as f32 / 255.0;
                        // Kırık/aşınmış köşeler
                        if iy >= 2 && ix.abs() > 11 && iz.abs() > 6 && h > 0.65 {
                            continue;
                        }
                        let col = if iy == 3 && h > 0.52 {
                            if h > 0.76 { moss_mid } else { moss_dark }
                        } else if h > 0.65 {
                            stone_hi
                        } else if h < 0.28 {
                            stone_dark
                        } else {
                            stone_mid
                        };
                        g.set(ix, iy, iz, col, 0.35, 0.0);
                    }
                }
            }
            // İki aşınmış taş sütun (x = -10 ve x = +10, yükseklik 38 küp = 2.38 m)
            for &px in &[-10i32, 10i32] {
                let top_h = if px < 0 { 38 } else { 36 };
                for iy in 4..top_h {
                    let cap = if iy <= 7 || iy >= top_h - 3 { 1 } else { 0 };
                    for dz in (-2 - cap)..=(2 + cap) {
                        for dx in (-2 - cap)..=(2 + cap) {
                            let ix = px + dx;
                            let h = ((ix * 53 ^ dz * 131 ^ iy * 29) & 255) as f32 / 255.0;
                            if dx.abs() == 2 + cap && dz.abs() == 2 + cap && h > 0.55 {
                                continue;
                            }
                            let mossy = (iy >= top_h - 6 && h > 0.45) || (iy <= 10 && h > 0.72);
                            let col = if mossy {
                                if h > 0.78 { moss_mid } else { moss_dark }
                            } else if h > 0.68 {
                                stone_hi
                            } else if h < 0.30 {
                                stone_dark
                            } else {
                                stone_mid
                            };
                            g.set(ix, iy, dz, col, 0.35, 0.0);
                        }
                    }
                }
            }
            // Kırık üst taş kiriş (lintel: sol sütundan sağa doğru uzanır, sağ ucu hafif kırık + yosunlu)
            for iy in 36..42i32 {
                for iz in -3..=3i32 {
                    for ix in -14..=12i32 {
                        let h = ((ix * 41 ^ iz * 97 ^ iy * 61) & 255) as f32 / 255.0;
                        if ix > 7 && iy >= 39 && h > 0.35 {
                            continue;
                        }
                        let col = if iy == 41 && h > 0.32 {
                            if h > 0.68 { moss_mid } else { moss_dark }
                        } else if h > 0.62 {
                            stone_hi
                        } else if h < 0.28 {
                            stone_dark
                        } else {
                            stone_mid
                        };
                        g.set(ix, iy, iz, col, 0.35, 0.0);
                    }
                }
            }
            // Orta küçük sunak taşı
            for iy in 4..13i32 {
                for iz in -3..=3i32 {
                    for ix in -4..=4i32 {
                        let h = ((ix * 19 ^ iz * 83 ^ iy * 47) & 255) as f32 / 255.0;
                        let col = if iy == 12 && h > 0.45 { moss_mid } else if h > 0.60 { stone_hi } else { stone_mid };
                        g.set(ix, iy, iz, col, 0.35, 0.0);
                    }
                }
            }
            g.emit(verts, idxs, base_v, V);
            finish_species(ranges, SPECIES_PROP_CACTUS_BASE + vi, vs, is, idxs);
            continue;
        }
        if vi == 1 {
            // Odak Noktası 2: Yosunlu Kuzey Taş Sınır Anıtı (Waymarker Stone Cairn — 6.25 cm VoxelPropGrid, 2.2 m)
            const V: f32 = 0.0625;
            let mut g = VoxelPropGrid::new();
            let stone_dark = [0.21, 0.24, 0.27];
            let stone_mid = [0.31, 0.35, 0.38];
            let stone_hi = [0.43, 0.47, 0.50];
            let moss_col = [0.14, 0.29, 0.20];
            // 5 katmanlı üst üste dizilmiş asimetrik granit taş blokları
            let tiers: &[(i32, i32, i32, i32, i32, i32)] = &[
                (-2, 7, 0, 0, 12, 10),
                (7, 15, 1, -1, 9, 8),
                (15, 22, -1, 1, 7, 6),
                (22, 29, 1, 0, 5, 5),
                (29, 35, 0, 0, 3, 3),
            ];
            for &(y0, y1, ox, oz, rx, rz) in tiers {
                for iy in y0..y1 {
                    for iz in (oz - rz)..=(oz + rz) {
                        for ix in (ox - rx)..=(ox + rx) {
                            let dx = (ix - ox) as f32 / (rx as f32 + 0.5);
                            let dz = (iz - oz) as f32 / (rz as f32 + 0.5);
                            let h = ((ix * 67 ^ iz * 149 ^ iy * 37) & 255) as f32 / 255.0;
                            if dx * dx + dz * dz > 1.05 - h * 0.22 {
                                continue;
                            }
                            let col = if iy == y1 - 1 && h > 0.42 {
                                moss_col
                            } else if h > 0.68 {
                                stone_hi
                            } else if h < 0.28 {
                                stone_dark
                            } else {
                                stone_mid
                            };
                            g.set(ix, iy, iz, col, 0.35, 0.0);
                        }
                    }
                }
            }
            g.emit(verts, idxs, base_v, V);
            finish_species(ranges, SPECIES_PROP_CACTUS_BASE + vi, vs, is, idxs);
            continue;
        }
        if vi == 2 {
            // Meso 3: 6.25 cm Yaban Mersini / Böğürtlen Orman Çalısı (VoxelPropGrid, scale=1.0)
            const V: f32 = 0.0625;
            let mut g = VoxelPropGrid::new();
            let twig = [0.20, 0.16, 0.13];
            let leaf_dark = [0.10, 0.21, 0.12];
            let leaf_mid = [0.16, 0.29, 0.16];
            let leaf_hi = [0.22, 0.36, 0.20];
            let berry_blue = [0.16, 0.22, 0.46];
            let berry_red = [0.62, 0.16, 0.20];
            for iy in -1..=3i32 {
                for iz in -1..=1i32 {
                    for ix in -1..=1i32 {
                        if ix.abs() + iz.abs() <= 1 {
                            g.set(ix, iy, iz, twig, 0.0, 0.0);
                        }
                    }
                }
            }
            let puffs: &[(i32, i32, i32, i32, i32)] = &[
                (0, 5, 0, 6, 4),
                (-5, 4, 2, 5, 3),
                (5, 4, -2, 5, 3),
                (2, 3, 5, 4, 3),
                (-3, 3, -4, 4, 3),
            ];
            for &(cx, cy, cz, rx, ry) in puffs {
                for dy in -ry..=ry {
                    for dz in -rx..=rx {
                        for dx in -rx..=rx {
                            let d2 = (dx * dx + dz * dz) as f32 / (rx * rx) as f32
                                + (dy * dy) as f32 / (ry * ry) as f32;
                            let ix = cx + dx;
                            let iy = cy + dy;
                            let iz = cz + dz;
                            if iy < 0 {
                                continue;
                            }
                            let h = ((ix * 71 ^ iy * 37 ^ iz * 113) & 255) as f32 / 255.0;
                            if d2 > 0.95 - h * 0.28 {
                                continue;
                            }
                            let is_berry = dy >= ry - 1 && h > 0.88;
                            let col = if is_berry {
                                if (ix + iz) & 1 == 0 { berry_blue } else { berry_red }
                            } else if dy >= 1 && h > 0.55 {
                                leaf_hi
                            } else if dy < 0 || h < 0.28 {
                                leaf_dark
                            } else {
                                leaf_mid
                            };
                            g.set(ix, iy, iz, col, if is_berry { 0.0 } else { 0.65 }, (iy as f32 / 10.0).clamp(0.0, 0.55));
                        }
                    }
                }
            }
            g.emit(verts, idxs, base_v, V);
            finish_species(ranges, SPECIES_PROP_CACTUS_BASE + vi, vs, is, idxs);
            continue;
        }
        if vi == 3 {
            // Mikro 5: Zemine Gömülü Küçük Çakıl / Granit Taş Öbeği (6.25 cm VoxelPropGrid, 1.5 m x 1.5 m)
            const V: f32 = 0.0625;
            let mut g = VoxelPropGrid::new();
            let st_dark = [0.24, 0.27, 0.29];
            let st_mid = [0.35, 0.38, 0.40];
            let st_hi = [0.46, 0.49, 0.51];
            let moss = [0.14, 0.27, 0.16];
            let pebbles: &[(i32, i32, i32, i32, i32)] = &[
                (-9, -6, 2, 2, 2),
                (-3, -8, 1, 2, 1),
                (6, -7, 2, 1, 2),
                (10, -1, 1, 1, 1),
                (2, 1, 3, 2, 2),
                (-6, 3, 2, 1, 2),
                (-10, 8, 1, 2, 1),
                (5, 7, 2, 2, 2),
                (-1, 9, 1, 1, 1),
            ];
            for &(px, pz, rx, rz, h_top) in pebbles {
                for iy in -1..h_top {
                    for dz in -rz..=rz {
                        for dx in -rx..=rx {
                            if dx.abs() == rx && dz.abs() == rz && iy >= 1 {
                                continue;
                            }
                            let ix = px + dx;
                            let iz = pz + dz;
                            let h = ((ix * 43 ^ iz * 107 ^ iy * 29) & 255) as f32 / 255.0;
                            let col = if iy == h_top - 1 && h > 0.78 {
                                moss
                            } else if h > 0.64 {
                                st_hi
                            } else if h < 0.30 {
                                st_dark
                            } else {
                                st_mid
                            };
                            g.set(ix, iy, iz, col, 0.45, 0.0);
                        }
                    }
                }
            }
            g.emit(verts, idxs, base_v, V);
            finish_species(ranges, SPECIES_PROP_CACTUS_BASE + vi, vs, is, idxs);
            continue;
        }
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

    // 49..53: TAM 6.25 cm VOKSEL KÜP YOSUNLU ALP KAYALARI (VoxelPropGrid — 0 iç yüz, 3B komşuluk AO, üst yosun!)
    for vi in 0..PROP_ROCK_VARIANTS {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        let mut rnd = prop_rng(0x80C4 + vi as u64 * 131);
        const V: f32 = 0.0625;
        let (rx_v, ry_v, rz_v, flat_top): (f32, f32, f32, bool) = match vi {
            0 => (10.4, 7.2, 8.8, false),
            1 => (9.0, 9.4, 8.0, false),
            2 => (12.0, 5.2, 9.8, true),
            _ => (7.6, 11.2, 7.4, false),
        };
        let gx_min = -(rx_v.ceil() as i32) - 2;
        let gx_max = (rx_v.ceil() as i32) + 2;
        let gz_min = -(rz_v.ceil() as i32) - 2;
        let gz_max = (rz_v.ceil() as i32) + 2;
        let gy_max = (ry_v.ceil() as i32) + 1;

        let p0 = rnd() * 6.28;
        let p1 = rnd() * 6.28;
        let p2 = rnd() * 6.28;
        let mut g = VoxelPropGrid::new();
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
                    let side_d = if vi <= 1 {
                        let sx = (x as f32 - rx_v * 0.62) / (rx_v * 0.56);
                        let sy = (y.max(0) as f32) / (ry_v * 0.54);
                        let sz = (z as f32 + rz_v * 0.36) / (rz_v * 0.54);
                        (sx * sx + sy * sy + sz * sz).sqrt() + n2 * 0.8
                    } else {
                        9.0
                    };
                    if d <= 0.96 || side_d <= 0.90 {
                        let h_t = ((y + 2) as f32 / (gy_max + 3) as f32).clamp(0.0, 1.0);
                        let jitter = (((x * 37 ^ y * 17 ^ z * 53) & 15) as f32 / 15.0 - 0.5) * 0.12;
                        let shade = (0.48 + h_t * 0.26 + jitter).clamp(0.38, 0.80);
                        g.set(x, y, z, [shade * 0.92, shade * 0.97, shade * 1.06], 1.0, 0.0);
                    }
                }
            }
        }
        // Üst açık yüzlerde doğal koyu Alp yosunu şapkası (varyant 0, 1, 2)
        if vi < 3 {
            let mut moss_coords = Vec::new();
            for y in 1..=gy_max {
                for z in gz_min..=gz_max {
                    for x in gx_min..=gx_max {
                        if g.contains(x, y, z) && !g.contains(x, y + 1, z) {
                            let moss_n = (x as f32 * 0.48 + p1).sin() * (z as f32 * 0.44 + p0).cos();
                            if moss_n > -0.10 {
                                moss_coords.push((x, y, z));
                            }
                        }
                    }
                }
            }
            for (x, y, z) in moss_coords {
                let jitter = (((x * 37 ^ y * 17 ^ z * 53) & 15) as f32 / 15.0 - 0.5) * 0.12;
                let m_sh = (0.86 + jitter).clamp(0.72, 1.06);
                g.set(x, y, z, [0.13 * m_sh, 0.30 * m_sh, 0.21 * m_sh], 0.0, 0.0);
            }
        }
        g.emit(verts, idxs, base_v, V);
        finish_species(ranges, SPECIES_PROP_ROCK_BASE + vi, vs, is, idxs);
    }

    // 53..57: TAM 6.25 cm VOKSEL KÜP ORMAN MANTARI KÜMELERİ (VoxelPropGrid)
    for vi in 0..PROP_MUSHROOM_VARIANTS {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        const V: f32 = 0.0625;
        let mut g = VoxelPropGrid::new();
        let stem = [0.86, 0.81, 0.72];
        let cap = [0.88, 0.84, 0.78];
        let specs: &[(i32, i32, i32, i32)] = match vi {
            0 => &[(0, 0, 3, 2), (-3, 2, 2, 1), (2, 2, 2, 1)],
            1 => &[(0, 0, 4, 1), (2, -2, 3, 1), (-2, -2, 2, 1)],
            2 => &[(0, 0, 2, 2), (-3, -1, 2, 1)],
            _ => &[(0, 0, 3, 1), (2, 1, 2, 1), (-2, 2, 2, 1), (-1, -2, 2, 1)],
        };
        for &(mx, mz, mh, cap_r) in specs {
            for iy in 0..mh {
                g.set(mx, iy, mz, stem, 0.0, 0.0);
            }
            for dz in -cap_r..=cap_r {
                for dx in -cap_r..=cap_r {
                    let r2 = dx * dx + dz * dz;
                    if r2 <= cap_r * cap_r + 1 {
                        g.set(mx + dx, mh, mz + dz, cap, 3.0, 0.0);
                    }
                    if cap_r >= 2 && r2 <= 1 {
                        g.set(mx + dx, mh + 1, mz + dz, cap, 3.0, 0.0);
                    }
                }
            }
        }
        g.emit(verts, idxs, base_v, V);
        finish_species(ranges, SPECIES_PROP_MUSHROOM_BASE + vi, vs, is, idxs);
    }

    // 57..59: TAM 6.25 cm VOKSEL KÜP YOSUNLU DEVRİK LADİN KÜTÜĞÜ & ESKİ KÖK (VoxelPropGrid)
    for vi in 0..PROP_LOG_VARIANTS {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        const V: f32 = 0.0625;
        let mut g = VoxelPropGrid::new();
        let bark_lo = [0.17, 0.17, 0.19];
        let bark_hi = [0.26, 0.26, 0.28];
        let heart = [0.52, 0.50, 0.48];
        let moss_lo = [0.11, 0.26, 0.19];
        let moss_hi = [0.17, 0.34, 0.25];

        if vi == 0 {
            let half_len = 28i32;
            let rad = 3.9f32;
            for ix in -half_len..=half_len {
                let end_cut = ix.abs() == half_len;
                for iy in -1..=8i32 {
                    for iz in -5..=5i32 {
                        let dy = iy as f32 - 2.8;
                        let dz = iz as f32;
                        let r = (dy * dy + dz * dz).sqrt();
                        let bark_n = ((ix * 19 ^ iy * 31 ^ iz * 13) & 7) as f32 * 0.06;
                        if r > rad + bark_n - 0.15 {
                            continue;
                        }
                        let is_top_moss = !end_cut
                            && iy >= 5
                            && dz.abs() <= 3.0
                            && ((ix as f32 * 0.38).sin() + (iz as f32 * 0.7).cos()) > -0.45;
                        let (col, tint_mask) = if is_top_moss {
                            (if (ix + iz) & 1 == 0 { moss_lo } else { moss_hi }, 0.0)
                        } else if end_cut && r < rad - 0.75 {
                            (heart, 0.0)
                        } else if ((ix * 7 + iy * 11 + iz * 5) & 3) == 0 {
                            (bark_hi, 1.0)
                        } else {
                            (bark_lo, 1.0)
                        };
                        g.set(ix, iy, iz, col, tint_mask, 0.0);
                    }
                }
            }
            // İki kırık yan dal çıkıntısı + nemli gövde yanında minik raf mantarı
            for s in 0..6i32 {
                g.set(
                    6 + s / 2,
                    2 + s,
                    3 + s,
                    if s == 5 { heart } else { bark_lo },
                    if s == 5 { 0.0 } else { 1.0 },
                    0.0,
                );
                if s < 5 {
                    g.set(
                        -12 - s / 2,
                        3 + s,
                        -3 - s / 2,
                        if s == 4 { heart } else { bark_hi },
                        if s == 4 { 0.0 } else { 1.0 },
                        0.0,
                    );
                }
            }
            let shelf_col = [0.76, 0.64, 0.46];
            for &(sx, sy, sz) in &[(-4, 2, 4), (-3, 2, 4), (-4, 2, 5), (14, 3, -4), (15, 3, -4)] {
                g.set(sx, sy, sz, shelf_col, 0.0, 0.0);
            }
        } else {
            // Meso 1: Detaylı Budaklı, Geniş Köklü Eski Ladin Kütüğü + Dibinde Minik Kök Mantarları!
            let stump_h = 11i32;
            for iy in -2..=stump_h {
                let rad = 5.8 - (iy.max(0) as f32) * 0.16;
                for iz in -10..=10i32 {
                    for ix in -10..=10i32 {
                        let r = ((ix * ix + iz * iz) as f32).sqrt();
                        let ang = (iz as f32).atan2(ix as f32);
                        let root_flange = if iy <= 4 {
                            let rf = (ang * 5.0 + 0.4).cos().max(0.0).powf(1.4);
                            rf * (5 - iy.max(0)) as f32 * 1.15
                        } else {
                            0.0
                        };
                        let bark_ridge = ((ang * 14.0).sin() * 0.35).max(-0.2);
                        let eff_r = rad + root_flange + bark_ridge;
                        if r > eff_r {
                            continue;
                        }
                        let rim_h = stump_h - if (ang * 3.0).sin() > 0.3 { 0 } else if r < rad - 1.4 { 2 } else { 1 };
                        if iy > rim_h {
                            continue;
                        }
                        let is_top = iy == rim_h && r < rad - 0.5;
                        let is_moss = (iy >= rim_h - 1 && ix > -1 && ((ix + iz) & 1 == 0))
                            || (iy <= 3 && r > rad - 0.3 && ((ix * 7 ^ iz * 13) & 3) == 0);
                        let (col, tint_mask) = if is_moss {
                            (if (ix ^ iz) & 1 == 0 { moss_lo } else { moss_hi }, 0.0)
                        } else if is_top {
                            (heart, 0.0)
                        } else if ((ix * 13 + iy * 7 + iz * 19) & 3) == 0 {
                            (bark_hi, 1.0)
                        } else {
                            (bark_lo, 1.0)
                        };
                        g.set(ix, iy, iz, col, tint_mask, 0.0);
                    }
                }
            }
            // Kütük kökünün hemen dibinde 3 minik kızıl-kahve orman mantarı (3. görsel ön plan detayı!)
            let m_stem = [0.86, 0.80, 0.70];
            let m_cap = [0.72, 0.28, 0.16];
            for &(mx, mz, mh) in &[(-8i32, 4i32, 3i32), (-6, 7, 2), (7, -6, 2)] {
                for iy in 0..mh {
                    g.set(mx, iy, mz, m_stem, 0.0, 0.0);
                }
                for dz in -1..=1i32 {
                    for dx in -1..=1i32 {
                        if dx.abs() + dz.abs() <= 1 {
                            g.set(mx + dx, mh, mz + dz, m_cap, 0.0, 0.0);
                        }
                    }
                }
            }
        }
        g.emit(verts, idxs, base_v, V);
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
