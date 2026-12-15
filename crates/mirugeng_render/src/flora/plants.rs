use super::{
    add_voxel_box, finish_species, push_tri, FloraMeshRange, FloraVertex, SPECIES_BIRD,
    SPECIES_BOULDER, SPECIES_BUSH, SPECIES_CACTUS, SPECIES_CORAL, SPECIES_DISTANT_PINE,
    SPECIES_DISTANT_TREE, SPECIES_FIREFLY, SPECIES_FISH, SPECIES_FLOWER, SPECIES_GRASS,
    SPECIES_JUNGLE, SPECIES_KELP, SPECIES_OAK, SPECIES_PINE,
};

pub(super) fn append_plants_and_trees(
    verts: &mut Vec<FloraVertex>,
    idxs: &mut Vec<u32>,
    ranges: &mut [FloraMeshRange],
) {
    // 0: SIFIRDAN 6.25 cm ALP ÇİMEN DEMETİ (kökten dışa kavislenen 10 yapraklı dolgun doğal ot öbeği)
    {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        const V: f32 = 0.0625;
        let hv = V * 0.5;
        let col_root = [0.13, 0.20, 0.08];
        let col_mid = [0.20, 0.30, 0.12];
        let col_tip = [0.28, 0.39, 0.16];
        let col_sun = [0.34, 0.43, 0.18];

        // 10 yaprak: (açı_rad, yükseklik_voksel, dışa_eğim_voksel, başlangıç_yarıçap)
        let blades: &[(f32, i32, f32, f32)] = &[
            (0.05, 8, 2.4, 0.4),
            (0.68, 6, 2.0, 0.9),
            (1.32, 9, 2.8, 0.5),
            (1.96, 5, 1.8, 1.1),
            (2.58, 7, 2.3, 0.6),
            (3.22, 9, 2.6, 0.3),
            (3.88, 6, 2.1, 1.0),
            (4.52, 8, 2.5, 0.5),
            (5.15, 5, 1.7, 1.2),
            (5.78, 7, 2.2, 0.7),
        ];

        for &(ang, h_vox, bend, r0) in blades {
            let ca = ang.cos();
            let sa = ang.sin();
            for step in 0..h_vox {
                let t0 = step as f32 / h_vox as f32;
                let t1 = (step + 1) as f32 / h_vox as f32;
                // Parabolik dışa kavis: kökte dik başlar, uca doğru yumuşakça yana eğilir
                let rad = (r0 + bend * t0 * t0) * V;
                let cx = ca * rad;
                let cz = sa * rad;
                let y0 = step as f32 * V;
                let y1 = (step + 1) as f32 * V;
                let w0 = t0 * t0;
                let w1 = t1 * t1;
                let ao0 = 0.42 + 0.56 * t0;
                let ao1 = 0.42 + 0.56 * t1;
                let col = if step < 2 {
                    col_root
                } else if step + 2 < h_vox {
                    col_mid
                } else if h_vox >= 8 && step + 1 == h_vox {
                    col_sun
                } else {
                    col_tip
                };
                // Üst uç biraz daha ince (doğal ot sivrilmesi)
                let half_w = if step + 1 == h_vox { hv * 0.72 } else { hv * 0.88 };
                add_voxel_box(
                    verts, idxs, base_v, cx, cz, half_w, half_w, y0, y1, w0, w1, ao0, ao1, col, 1.0,
                );
            }
        }
        finish_species(ranges, SPECIES_GRASS, vs, is, idxs);
    }

    // 1: SIFIRDAN 6.25 cm ALP KIR ÇİÇEĞİ KÜMESİ (taban yaprakları + 3 farklı boyda kavisli sap + 3B çiçek başı)
    {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        const V: f32 = 0.0625;
        let leaf_lo = [0.16, 0.27, 0.11];
        let leaf_hi = [0.22, 0.35, 0.14];
        let petal_col = [0.95, 0.95, 0.95];
        let center_col = [0.96, 0.78, 0.18];

        // Taban yaprak öbeği (4 yöne açılan 6.25 cm yapraklar)
        for &(ang, len) in &[(0.3f32, 3), (1.9, 2), (3.5, 3), (5.1, 2)] {
            let ca = ang.cos();
            let sa = ang.sin();
            for s in 0..len {
                let r = (0.6 + s as f32 * 0.95) * V;
                let y = (s as f32 * 0.55) * V;
                add_voxel_box(
                    verts,
                    idxs,
                    base_v,
                    ca * r,
                    sa * r,
                    V * 0.48,
                    V * 0.48,
                    y,
                    y + V * 0.75,
                    0.08 * s as f32,
                    0.16 * (s + 1) as f32,
                    0.50 + 0.12 * s as f32,
                    0.66 + 0.12 * s as f32,
                    if s == 0 { leaf_lo } else { leaf_hi },
                    0.0,
                );
            }
        }

        // 3 farklı boyda çiçek sapı ve 3B taç yaprak başı
        for &(ox, oz, h_vox, lean_x, lean_z) in &[
            (0.0f32, 0.0f32, 7i32, 0.35f32, 0.20f32),
            (2.2, -1.5, 5, 0.65, -0.45),
            (-1.9, 1.7, 6, -0.55, 0.50),
        ] {
            for s in 0..h_vox {
                let t0 = s as f32 / h_vox as f32;
                let t1 = (s + 1) as f32 / h_vox as f32;
                let cx = (ox + lean_x * t0 * t0 * 2.0) * V;
                let cz = (oz + lean_z * t0 * t0 * 2.0) * V;
                add_voxel_box(
                    verts,
                    idxs,
                    base_v,
                    cx,
                    cz,
                    V * 0.34,
                    V * 0.34,
                    s as f32 * V,
                    (s + 1) as f32 * V,
                    t0 * 0.65,
                    t1 * 0.65,
                    0.52 + 0.40 * t0,
                    0.52 + 0.40 * t1,
                    leaf_hi,
                    0.0,
                );
            }
            let top_x = (ox + lean_x * 2.0) * V;
            let top_z = (oz + lean_z * 2.0) * V;
            let top_y = h_vox as f32 * V;
            // Altın öz
            add_voxel_box(
                verts,
                idxs,
                base_v,
                top_x,
                top_z,
                V * 0.46,
                V * 0.46,
                top_y - V * 0.15,
                top_y + V * 0.65,
                0.70,
                0.82,
                0.90,
                1.0,
                center_col,
                0.0,
            );
            // 4 adet 6.25 cm taç yaprak (tint_mask = 2.0 -> kır çiçeği rengini alır)
            for &(px, pz) in &[(V * 0.85, 0.0), (-V * 0.85, 0.0), (0.0, V * 0.85), (0.0, -V * 0.85)] {
                add_voxel_box(
                    verts,
                    idxs,
                    base_v,
                    top_x + px,
                    top_z + pz,
                    V * 0.44,
                    V * 0.44,
                    top_y - V * 0.25,
                    top_y + V * 0.45,
                    0.70,
                    0.82,
                    0.86,
                    1.0,
                    petal_col,
                    2.0,
                );
            }
        }
        finish_species(ranges, SPECIES_FLOWER, vs, is, idxs);
    }

    // 2: SIFIRDAN 6.25 cm ALP ORMAN EĞRELTİSİ (`SPECIES_BUSH`: merkezden 7 yöne kavisle açılan gerçek eğrelti yaprakları!)
    {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        const V: f32 = 0.0625;
        let fern_core = [0.11, 0.19, 0.08];
        let fern_mid = [0.18, 0.29, 0.12];
        let fern_tip = [0.25, 0.37, 0.15];

        // Koyu merkez kök göbeği (güçlü temas gölgesi)
        add_voxel_box(
            verts, idxs, base_v, 0.0, 0.0, V * 1.4, V * 1.4, 0.0, V * 2.0, 0.0, 0.10, 0.36, 0.58,
            fern_core, 1.0,
        );

        // 7 kavisli eğrelti yaprağı (frond): yükselir, genişler ve uçta hafif aşağı sarkar
        let fronds: &[(f32, i32, f32)] = &[
            (0.00, 7, 5.2),
            (0.92, 6, 4.4),
            (1.82, 8, 5.8),
            (2.74, 6, 4.2),
            (3.62, 7, 5.0),
            (4.55, 8, 5.5),
            (5.42, 6, 4.6),
        ];
        for &(ang, segs, max_h_v) in fronds {
            let ca = ang.cos();
            let sa = ang.sin();
            let px = -sa;
            let pz = ca;
            for s in 0..segs {
                let t = (s as f32 + 0.5) / segs as f32;
                let r = (1.0 + s as f32 * 1.05) * V;
                // Parabolik yay: ortada en yüksek, uçta hafif aşağı sarkar (gerçek eğrelti silüeti!)
                let arch = (4.0 * t * (1.0 - t * 0.62)).clamp(0.15, 1.0);
                let y = arch * max_h_v * V;
                let w = t * 0.85;
                let ao = 0.46 + 0.52 * t;
                let col = if s < 2 {
                    fern_core
                } else if s + 2 < segs {
                    fern_mid
                } else {
                    fern_tip
                };
                // Merkez damar voksel
                add_voxel_box(
                    verts,
                    idxs,
                    base_v,
                    ca * r,
                    sa * r,
                    V * 0.52,
                    V * 0.52,
                    y,
                    y + V * 0.85,
                    w * 0.85,
                    w,
                    ao * 0.90,
                    ao,
                    col,
                    1.0,
                );
                // Orta segmentlerde sağa-sola açılan yan yaprakçıklar (pinnae)
                if s >= 1 && s + 1 < segs {
                    let wing = if s == 2 || s == 3 { 1.15 * V } else { 0.82 * V };
                    for &side in &[-1.0f32, 1.0f32] {
                        add_voxel_box(
                            verts,
                            idxs,
                            base_v,
                            ca * r + px * side * wing,
                            sa * r + pz * side * wing,
                            V * 0.46,
                            V * 0.46,
                            y - V * 0.12,
                            y + V * 0.62,
                            w * 0.9,
                            w,
                            ao * 0.92,
                            ao,
                            fern_tip,
                            1.0,
                        );
                    }
                }
            }
        }
        finish_species(ranges, SPECIES_BUSH, vs, is, idxs);
    }

    // 3: 3B MİKRO-VOKSEL MANTAR KÜMESİ (`SPECIES_PINE` boş slotu)
    {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        let stem = [0.92, 0.88, 0.80];
        let cap = [0.84, 0.20, 0.16];
        let spot = [0.98, 0.96, 0.92];
        // Büyük mantar (tint_mask = 3.0 -> kırmızı/kahverengi şapka uyumu + kök toprağı koruması)
        add_voxel_box(verts, idxs, base_v, 0.0, 0.0, 0.032, 0.032, 0.0, 0.14, 0.0, 0.2, 0.60, 0.85, stem, 0.0);
        add_voxel_box(verts, idxs, base_v, 0.0, 0.0, 0.095, 0.095, 0.14, 0.21, 0.2, 0.3, 0.85, 1.0, cap, 3.0);
        add_voxel_box(verts, idxs, base_v, 0.04, 0.03, 0.028, 0.028, 0.20, 0.225, 0.3, 0.35, 0.95, 1.0, spot, 0.0);
        // Küçük eşlikçi mantar
        add_voxel_box(verts, idxs, base_v, -0.11, 0.07, 0.022, 0.022, 0.0, 0.09, 0.0, 0.15, 0.60, 0.85, stem, 0.0);
        add_voxel_box(verts, idxs, base_v, -0.11, 0.07, 0.060, 0.060, 0.09, 0.14, 0.15, 0.25, 0.85, 1.0, cap, 3.0);
        finish_species(ranges, SPECIES_PINE, vs, is, idxs);
    }

    // 4: SIFIRDAN 6.25 cm KIYI & GÖL SAZLIĞI (`SPECIES_OAK` slotu: kavisli saz yaprakları + 3 başaklı sap)
    {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        const V: f32 = 0.0625;
        let stalk_lo = [0.16, 0.26, 0.10];
        let stalk_hi = [0.24, 0.36, 0.14];
        let head_c = [0.36, 0.21, 0.11];

        // 5 kavisli saz yaprağı
        for &(ang, h_v) in &[(0.4f32, 10i32), (1.7, 8), (3.0, 11), (4.2, 9), (5.5, 8)] {
            let ca = ang.cos();
            let sa = ang.sin();
            for s in 0..h_v {
                let t = s as f32 / h_v as f32;
                let r = (0.7 + t * t * 3.2) * V;
                add_voxel_box(
                    verts,
                    idxs,
                    base_v,
                    ca * r,
                    sa * r,
                    V * 0.36,
                    V * 0.36,
                    s as f32 * V,
                    (s + 1) as f32 * V,
                    t * t * 0.95,
                    ((s + 1) as f32 / h_v as f32).powi(2) * 0.95,
                    0.46 + 0.50 * t,
                    0.50 + 0.50 * t,
                    if s < 3 { stalk_lo } else { stalk_hi },
                    1.0,
                );
            }
        }
        // 3 dik başaklı saz sapı (cattail)
        for &(sx, sz, h_v) in &[(0.0f32, 0.0f32, 16i32), (1.6, -1.1, 13), (-1.4, 1.3, 14)] {
            let h_m = h_v as f32 * V;
            add_voxel_box(
                verts,
                idxs,
                base_v,
                sx * V,
                sz * V,
                V * 0.34,
                V * 0.34,
                0.0,
                h_m,
                0.0,
                0.92,
                0.48,
                0.95,
                stalk_hi,
                1.0,
            );
            add_voxel_box(
                verts,
                idxs,
                base_v,
                sx * V,
                sz * V,
                V * 0.62,
                V * 0.62,
                h_m * 0.66,
                h_m * 0.88,
                0.62,
                0.85,
                0.82,
                1.0,
                head_c,
                0.0,
            );
        }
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

    // 7: MİKRO-VOKSEL ÇAKIL KÜMESİ (12.5 cm & 6.25 cm yüzey taşları — rüzgar=0)
    {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        let rock = [0.48, 0.46, 0.43];
        add_voxel_box(verts, idxs, base_v, 0.0, 0.0, 0.09375, 0.09375, 0.0, 0.125, 0.0, 0.0, 0.65, 0.95, rock, 0.5);
        add_voxel_box(verts, idxs, base_v, 0.11, 0.06, 0.0625, 0.0625, 0.0, 0.09375, 0.0, 0.0, 0.65, 0.95, rock, 0.5);
        add_voxel_box(verts, idxs, base_v, -0.09, -0.07, 0.0625, 0.0625, 0.0, 0.0625, 0.0, 0.0, 0.65, 0.95, rock, 0.5);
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
        let col_lo = [0.16, 0.48, 0.24];
        let col_hi = [0.24, 0.66, 0.34];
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
