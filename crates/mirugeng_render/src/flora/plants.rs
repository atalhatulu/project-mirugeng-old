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
    // 0: GERÇEK 3B 6.25 cm MİKRO-VOKSEL ALP ÇİMEN ÖBEĞİ (koyu orman zemin paletiyle %100 uyumlu!)
    {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        let col_mid = [0.21, 0.30, 0.13];
        let col_hi = [0.28, 0.38, 0.16];
        let col_lo = [0.15, 0.23, 0.09];
        let vox = 0.0625f32;
        let h = vox * 0.5;

        // (cx_vox, cz_vox, y0_vox, y1_vox, renk) - taban y0=0 rüzgara sabit, üst kısımlar kademeli saplar
        let stalks: &[(f32, f32, f32, f32, [f32; 3])] = &[
            // Ana uzun sap + üstte yana kıvrılan 2 mikro-voksel uç
            (-0.6, -0.4, 0.0, 4.0, col_mid),
            (-1.2, -0.4, 4.0, 6.0, col_hi),
            (-1.2, -1.0, 5.5, 7.0, col_hi),
            // Sağ ön orta boy sap + yan filiz
            (1.1, 0.8, 0.0, 3.0, col_lo),
            (1.8, 0.8, 2.0, 4.5, col_mid),
            // Arka sağ uzun sap
            (0.6, -1.2, 0.0, 4.5, col_mid),
            (1.2, -1.7, 4.0, 5.8, col_hi),
            // Sol ön kısa sap
            (-1.4, 1.1, 0.0, 2.8, col_lo),
            (-2.0, 1.4, 2.0, 3.6, col_mid),
            // Merkez destek sapı
            (0.1, 0.2, 0.0, 3.5, col_mid),
            (0.1, 0.9, 3.0, 5.0, col_hi),
        ];

        for &(cx, cz, y0_v, y1_v, col) in stalks {
            let y0 = y0_v * vox;
            let y1 = y1_v * vox;
            let w0 = (y0_v / 7.0).clamp(0.0, 1.0);
            let w1 = (y1_v / 7.0).clamp(0.0, 1.0);
            let ao0 = 0.52 + 0.48 * w0;
            let ao1 = 0.52 + 0.48 * w1;
            add_voxel_box(
                verts,
                idxs,
                base_v,
                cx * vox,
                cz * vox,
                h,
                h,
                y0,
                y1,
                w0,
                w1,
                ao0,
                ao1,
                col,
                1.0,
            );
        }
        finish_species(ranges, SPECIES_GRASS, vs, is, idxs);
    }

    // 1: GERÇEK 3B MİKRO-VOKSEL ÇİÇEK (yeşil 3B sap + 3B taç yapraklar + altın öz)
    {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        let stem_col = [0.22, 0.50, 0.15];
        let petal_col = [0.96, 0.96, 0.96];
        let center_col = [1.00, 0.82, 0.18];

        // 3B yeşil sap (tint_mask = 0.0 -> yeşil kalsın)
        add_voxel_box(
            verts, idxs, base_v, 0.0, 0.0, 0.028, 0.028, 0.0, 0.30, 0.0, 0.65, 0.55,
            0.90, stem_col, 0.0,
        );
        // 3B yaprakçık
        add_voxel_box(
            verts, idxs, base_v, 0.045, 0.0, 0.030, 0.024, 0.11, 0.16, 0.25, 0.35, 0.72,
            0.85, stem_col, 0.0,
        );
        // Altın çiçek özü (tint_mask = 0.0 -> altın kalsın)
        add_voxel_box(
            verts, idxs, base_v, 0.0, 0.0, 0.036, 0.036, 0.29, 0.36, 0.65, 0.85, 0.92,
            1.0, center_col, 0.0,
        );
        // 4 adet 3B taç yaprak (tint_mask = 2.0 -> örnek çiçek rengini alır, kök toprağı karışmaz)
        for &(px, pz) in &[(0.065, 0.0), (-0.065, 0.0), (0.0, 0.065), (0.0, -0.065)] {
            add_voxel_box(
                verts, idxs, base_v, px, pz, 0.034, 0.034, 0.28, 0.34, 0.65, 0.85, 0.88,
                1.0, petal_col, 2.0,
            );
        }
        finish_species(ranges, SPECIES_FLOWER, vs, is, idxs);
    }

    // 2: 3B 6.25 cm MİKRO-VOKSEL ALP ÇALI / EĞRELTİ ÖBEĞİ (`SPECIES_BUSH`)
    {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        let bush_lo = [0.14, 0.23, 0.10];
        let bush_hi = [0.22, 0.33, 0.14];
        add_voxel_box(verts, idxs, base_v, 0.0, 0.0, 0.1875, 0.1875, 0.0, 0.25, 0.0, 0.45, 0.46, 0.84, bush_lo, 1.0);
        add_voxel_box(verts, idxs, base_v, 0.156, 0.094, 0.125, 0.125, 0.0625, 0.375, 0.15, 0.65, 0.56, 0.94, bush_hi, 1.0);
        add_voxel_box(verts, idxs, base_v, -0.156, -0.094, 0.125, 0.125, 0.0625, 0.3125, 0.12, 0.60, 0.54, 0.92, bush_hi, 1.0);
        add_voxel_box(verts, idxs, base_v, 0.031, -0.156, 0.125, 0.125, 0.094, 0.4375, 0.20, 0.75, 0.62, 1.0, bush_hi, 1.0);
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

    // 4: 3B 6.25 cm MİKRO-VOKSEL KIYI/GÖL SAZLIĞI (`SPECIES_OAK` slotu)
    {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        let stalk_c = [0.22, 0.34, 0.13];
        let head_c = [0.38, 0.22, 0.11];
        for &(sx, sz, h) in &[(0.0f32, 0.0f32, 0.94f32), (0.094, -0.0625, 0.75), (-0.094, 0.0625, 0.81)] {
            add_voxel_box(verts, idxs, base_v, sx, sz, 0.03125, 0.03125, 0.0, h, 0.0, 0.95, 0.52, 0.95, stalk_c, 1.0);
            add_voxel_box(verts, idxs, base_v, sx, sz, 0.047, 0.047, h * 0.68, h * 0.88, 0.70, 0.90, 0.82, 1.0, head_c, 0.0);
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
