//! Prosedürel 3B Bitki Örtüsü Mesh Atlası (GPU Instancing: Çimen, Çiçek, Çalı, Çam, Meşe, Yağmur Ormanı, Kaktüs, Kaya).

use bytemuck::{Pod, Zeroable};

pub const FLORA_SPECIES_COUNT: usize = 11;

pub const SPECIES_GRASS: usize = 0;
pub const SPECIES_FLOWER: usize = 1;
pub const SPECIES_BUSH: usize = 2;
pub const SPECIES_PINE: usize = 3;
pub const SPECIES_OAK: usize = 4;
pub const SPECIES_JUNGLE: usize = 5;
pub const SPECIES_CACTUS: usize = 6;
pub const SPECIES_BOULDER: usize = 7;
pub const SPECIES_BIRD: usize = 8;
pub const SPECIES_FISH: usize = 9;
pub const SPECIES_FIREFLY: usize = 10;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct FloraVertex {
    /// `xyz`: yerel konum (m), `w`: rüzgar esneme katsayısı (`0.0` = kök/gövde/kaya, `1.0` = çimen ucu / yaprak tacı)
    pub pos_wind: [f32; 4],
    /// `xyz`: yüzey normali, `w`: taban->tepe AO (`0.45..1.0`)
    pub norm_ao: [f32; 4],
    /// `rgb`: taban renk, `a`: renk tonlama maskesi (`0.0` = kahverengi gövde sabit kalsın, `1.0` = yaprak/çiçek tonlansın)
    pub color_tint: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct FloraInstance {
    /// `xyz`: `flora_anchor` referansına göre yerel konum (m), `w`: ölçek
    pub pos_scale: [f32; 4],
    /// `x`: Y-ekseni dönüşü (rad), `yzw`: örnek renk tonu çarpanı (`tint_rgb`)
    pub rot_color: [f32; 4],
}

#[derive(Clone, Copy, Debug, Default)]
pub struct FloraMeshRange {
    pub index_offset: u32,
    pub index_count: u32,
    pub vertex_offset: i32,
}

fn push_tri(
    verts: &mut Vec<FloraVertex>,
    idxs: &mut Vec<u32>,
    base_v: u32,
    a: [f32; 3],
    b: [f32; 3],
    c: [f32; 3],
    wa: f32,
    wb: f32,
    wc: f32,
    ao_a: f32,
    ao_b: f32,
    ao_c: f32,
    col: [f32; 3],
    tint_mask: f32,
) {
    let ab = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let ac = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
    let mut n = [
        ab[1] * ac[2] - ab[2] * ac[1],
        ab[2] * ac[0] - ab[0] * ac[2],
        ab[0] * ac[1] - ab[1] * ac[0],
    ];
    let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt().max(1e-5);
    n[0] /= len;
    n[1] /= len;
    n[2] /= len;

    let i0 = (verts.len() as u32) - base_v;
    verts.push(FloraVertex {
        pos_wind: [a[0], a[1], a[2], wa],
        norm_ao: [n[0], n[1], n[2], ao_a],
        color_tint: [col[0], col[1], col[2], tint_mask],
    });
    verts.push(FloraVertex {
        pos_wind: [b[0], b[1], b[2], wb],
        norm_ao: [n[0], n[1], n[2], ao_b],
        color_tint: [col[0], col[1], col[2], tint_mask],
    });
    verts.push(FloraVertex {
        pos_wind: [c[0], c[1], c[2], wc],
        norm_ao: [n[0], n[1], n[2], ao_c],
        color_tint: [col[0], col[1], col[2], tint_mask],
    });
    idxs.extend_from_slice(&[i0, i0 + 1, i0 + 2]);
}

/// Mikro-voksel (`6.25 cm` / `12.5 cm`) dikdörtgen prizma ekler (`y0 <= 0.001` taban rüzgara sabit).
fn add_voxel_box(
    verts: &mut Vec<FloraVertex>,
    idxs: &mut Vec<u32>,
    base_v: u32,
    cx: f32,
    cz: f32,
    hx: f32,
    hz: f32,
    y0: f32,
    y1: f32,
    w0: f32,
    w1: f32,
    ao0: f32,
    ao1: f32,
    col: [f32; 3],
    tint_mask: f32,
) {
    let x0 = cx - hx;
    let x1 = cx + hx;
    let z0 = cz - hz;
    let z1 = cz + hz;
    let mut push_quad = |p0: [f32; 3], p1: [f32; 3], p2: [f32; 3], p3: [f32; 3], wa: f32, wb: f32, wc: f32, wd: f32, aa: f32, ab: f32, ac: f32, ad: f32| {
        push_tri(verts, idxs, base_v, p0, p1, p2, wa, wb, wc, aa, ab, ac, col, tint_mask);
        push_tri(verts, idxs, base_v, p0, p2, p3, wa, wc, wd, aa, ac, ad, col, tint_mask);
    };
    // +Z, -Z, +X, -X, +Y, -Y (alt yüzey dahil tam 3B voksel küp!)
    push_quad([x0, y0, z1], [x1, y0, z1], [x1, y1, z1], [x0, y1, z1], w0, w0, w1, w1, ao0, ao0, ao1, ao1);
    push_quad([x1, y0, z0], [x0, y0, z0], [x0, y1, z0], [x1, y1, z0], w0, w0, w1, w1, ao0, ao0, ao1, ao1);
    push_quad([x1, y0, z1], [x1, y0, z0], [x1, y1, z0], [x1, y1, z1], w0, w0, w1, w1, ao0, ao0, ao1, ao1);
    push_quad([x0, y0, z0], [x0, y0, z1], [x0, y1, z1], [x0, y1, z0], w0, w0, w1, w1, ao0, ao0, ao1, ao1);
    push_quad([x0, y1, z1], [x1, y1, z1], [x1, y1, z0], [x0, y1, z0], w1, w1, w1, w1, ao1, ao1, ao1, ao1);
    push_quad([x0, y0, z0], [x1, y0, z0], [x1, y0, z1], [x0, y0, z1], w0, w0, w0, w0, ao0, ao0, ao0, ao0);
}

/// Dikey eksende koni veya kesik koni (gövde, çam katmanı, kaktüs kolu) ekler.
#[allow(clippy::too_many_arguments)]
fn add_frustum(
    verts: &mut Vec<FloraVertex>,
    idxs: &mut Vec<u32>,
    base_v: u32,
    cx: f32,
    cz: f32,
    y0: f32,
    y1: f32,
    r0: f32,
    r1: f32,
    segs: usize,
    w0: f32,
    w1: f32,
    ao0: f32,
    ao1: f32,
    col: [f32; 3],
    tint_mask: f32,
) {
    for s in 0..segs {
        let a0 = (s as f32 / segs as f32) * std::f32::consts::TAU;
        let a1 = ((s + 1) as f32 / segs as f32) * std::f32::consts::TAU;
        let (c0, s0) = (a0.cos(), a0.sin());
        let (c1, s1) = (a1.cos(), a1.sin());
        let p00 = [cx + c0 * r0, y0, cz + s0 * r0];
        let p10 = [cx + c1 * r0, y0, cz + s1 * r0];
        let p01 = [cx + c0 * r1, y1, cz + s0 * r1];
        let p11 = [cx + c1 * r1, y1, cz + s1 * r1];
        push_tri(
            verts, idxs, base_v, p00, p10, p11, w0, w0, w1, ao0, ao0, ao1, col, tint_mask,
        );
        if r1 > 0.002 {
            push_tri(
                verts, idxs, base_v, p00, p11, p01, w0, w1, w1, ao0, ao1, ao1, col, tint_mask,
            );
        }
    }
}

/// Organik düşük-poligon yaprak tacı / çalı / kaya topağı (oktahedron-küre varyasyonu).
#[allow(clippy::too_many_arguments)]
fn add_blob(
    verts: &mut Vec<FloraVertex>,
    idxs: &mut Vec<u32>,
    base_v: u32,
    center: [f32; 3],
    rx: f32,
    ry: f32,
    rz: f32,
    wind_w: f32,
    col: [f32; 3],
    tint_mask: f32,
    irregular: f32,
) {
    let rings = 3usize;
    let segs = 7usize;
    let mut ring_pts: Vec<Vec<[f32; 3]>> = Vec::with_capacity(rings + 2);
    let top = [center[0], center[1] + ry, center[2]];
    let bot = [center[0], center[1] - ry * 0.82, center[2]];
    ring_pts.push(vec![bot]);
    for r in 1..=rings {
        let phi = (r as f32 / (rings + 1) as f32) * std::f32::consts::PI - std::f32::consts::FRAC_PI_2;
        let cp = phi.cos();
        let sp = phi.sin();
        let mut row = Vec::with_capacity(segs);
        for s in 0..segs {
            let th = (s as f32 / segs as f32) * std::f32::consts::TAU + (r as f32) * 0.45;
            let jitter = 1.0 + irregular * ((th * 3.0 + phi * 2.0).sin() * 0.16);
            row.push([
                center[0] + th.cos() * cp * rx * jitter,
                center[1] + sp * ry * jitter,
                center[2] + th.sin() * cp * rz * jitter,
            ]);
        }
        ring_pts.push(row);
    }
    ring_pts.push(vec![top]);

    // Alt kapak
    for s in 0..segs {
        let sn = (s + 1) % segs;
        push_tri(
            verts,
            idxs,
            base_v,
            bot,
            ring_pts[1][sn],
            ring_pts[1][s],
            wind_w * 0.7,
            wind_w * 0.85,
            wind_w * 0.85,
            0.52,
            0.68,
            0.68,
            col,
            tint_mask,
        );
    }
    // Orta kuşaklar
    for r in 1..rings {
        let ao_lo = 0.65 + (r as f32) * 0.10;
        let ao_hi = (ao_lo + 0.12).min(1.0);
        for s in 0..segs {
            let sn = (s + 1) % segs;
            let a = ring_pts[r][s];
            let b = ring_pts[r][sn];
            let c = ring_pts[r + 1][sn];
            let d = ring_pts[r + 1][s];
            push_tri(
                verts, idxs, base_v, a, b, c, wind_w, wind_w, wind_w, ao_lo, ao_lo, ao_hi, col,
                tint_mask,
            );
            push_tri(
                verts, idxs, base_v, a, c, d, wind_w, wind_w, wind_w, ao_lo, ao_hi, ao_hi, col,
                tint_mask,
            );
        }
    }
    // Üst kapak
    let last = rings;
    for s in 0..segs {
        let sn = (s + 1) % segs;
        push_tri(
            verts,
            idxs,
            base_v,
            ring_pts[last][s],
            ring_pts[last][sn],
            top,
            wind_w,
            wind_w,
            wind_w * 1.1,
            0.88,
            0.88,
            1.0,
            col,
            tint_mask,
        );
    }
}

/// 8 biyom bitki/ağaç/kaya türünü tek statik GPU Vertex+Index atlasında üretir.
pub fn build_flora_mesh_atlas() -> (Vec<FloraVertex>, Vec<u32>, [FloraMeshRange; FLORA_SPECIES_COUNT]) {
    let mut verts = Vec::with_capacity(2048);
    let mut idxs = Vec::with_capacity(4096);
    let mut ranges = [FloraMeshRange::default(); FLORA_SPECIES_COUNT];

    let mut finish_species = |sp: usize, v_start: usize, i_start: usize, idxs: &Vec<u32>| {
        ranges[sp] = FloraMeshRange {
            index_offset: i_start as u32,
            index_count: (idxs.len() - i_start) as u32,
            vertex_offset: v_start as i32,
        };
    };

    // 0: GERÇEK 3B MİKRO-VOKSEL ÇİMEN ÖBEĞİ (2D PNG/quad değil, kademeli 3B voksel saplar!)
    {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        let col_mid = [0.36, 0.58, 0.16];
        let col_hi = [0.44, 0.65, 0.20];
        let col_lo = [0.28, 0.49, 0.14];
        let vox = 0.085f32;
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
                &mut verts,
                &mut idxs,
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
        finish_species(SPECIES_GRASS, vs, is, &idxs);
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
            &mut verts, &mut idxs, base_v, 0.0, 0.0, 0.028, 0.028, 0.0, 0.30, 0.0, 0.65, 0.55,
            0.90, stem_col, 0.0,
        );
        // 3B yaprakçık
        add_voxel_box(
            &mut verts, &mut idxs, base_v, 0.045, 0.0, 0.030, 0.024, 0.11, 0.16, 0.25, 0.35, 0.72,
            0.85, stem_col, 0.0,
        );
        // Altın çiçek özü (tint_mask = 0.0 -> altın kalsın)
        add_voxel_box(
            &mut verts, &mut idxs, base_v, 0.0, 0.0, 0.036, 0.036, 0.29, 0.36, 0.65, 0.85, 0.92,
            1.0, center_col, 0.0,
        );
        // 4 adet 3B taç yaprak (tint_mask = 1.0 -> örnek çiçek rengini alır)
        for &(px, pz) in &[(0.065, 0.0), (-0.065, 0.0), (0.0, 0.065), (0.0, -0.065)] {
            add_voxel_box(
                &mut verts, &mut idxs, base_v, px, pz, 0.034, 0.034, 0.28, 0.34, 0.65, 0.85, 0.88,
                1.0, petal_col, 1.0,
            );
        }
        finish_species(SPECIES_FLOWER, vs, is, &idxs);
    }

    // 2: 3B MİKRO-VOKSEL ÇALI / EĞRELTİ ÖBEĞİ (`SPECIES_BUSH`)
    {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        let bush_lo = [0.22, 0.45, 0.14];
        let bush_hi = [0.34, 0.60, 0.18];
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.0, 0.16, 0.16, 0.0, 0.24, 0.0, 0.45, 0.50, 0.85, bush_lo, 1.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.14, 0.08, 0.11, 0.11, 0.06, 0.30, 0.15, 0.65, 0.60, 0.95, bush_hi, 1.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, -0.13, -0.09, 0.12, 0.12, 0.04, 0.28, 0.12, 0.60, 0.58, 0.92, bush_hi, 1.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.02, -0.14, 0.10, 0.10, 0.08, 0.34, 0.20, 0.75, 0.65, 1.0, bush_hi, 1.0);
        finish_species(SPECIES_BUSH, vs, is, &idxs);
    }

    // 3: 3B MİKRO-VOKSEL MANTAR KÜMESİ (`SPECIES_PINE` boş slotu)
    {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        let stem = [0.92, 0.88, 0.80];
        let cap = [0.84, 0.20, 0.16];
        let spot = [0.98, 0.96, 0.92];
        // Büyük mantar
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.0, 0.032, 0.032, 0.0, 0.14, 0.0, 0.2, 0.60, 0.85, stem, 0.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.0, 0.095, 0.095, 0.14, 0.21, 0.2, 0.3, 0.85, 1.0, cap, 1.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.04, 0.03, 0.028, 0.028, 0.20, 0.225, 0.3, 0.35, 0.95, 1.0, spot, 0.0);
        // Küçük eşlikçi mantar
        add_voxel_box(&mut verts, &mut idxs, base_v, -0.11, 0.07, 0.022, 0.022, 0.0, 0.09, 0.0, 0.15, 0.60, 0.85, stem, 0.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, -0.11, 0.07, 0.060, 0.060, 0.09, 0.14, 0.15, 0.25, 0.85, 1.0, cap, 1.0);
        finish_species(SPECIES_PINE, vs, is, &idxs);
    }

    // 4: 3B MİKRO-VOKSEL GÖL SAZLIĞI (`SPECIES_OAK` boş slotu)
    {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        let stalk_c = [0.30, 0.52, 0.16];
        let head_c = [0.42, 0.24, 0.12];
        for &(sx, sz, h) in &[(0.0f32, 0.0f32, 0.85f32), (0.09, -0.06, 0.68), (-0.08, 0.07, 0.74)] {
            add_voxel_box(&mut verts, &mut idxs, base_v, sx, sz, 0.026, 0.026, 0.0, h, 0.0, 0.95, 0.55, 0.95, stalk_c, 1.0);
            add_voxel_box(&mut verts, &mut idxs, base_v, sx, sz, 0.040, 0.040, h * 0.68, h * 0.88, 0.70, 0.90, 0.85, 1.0, head_c, 0.0);
        }
        finish_species(SPECIES_OAK, vs, is, &idxs);
    }

    // 5: GERÇEK 3B KÜPÇÜKLÜ KELEBEK (`SPECIES_JUNGLE` slotu, ao < 0 -> kanat çırpma & uçuş animasyonu)
    {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        let body = [0.22, 0.18, 0.18];
        let wing = [0.98, 0.98, 0.98];
        // Kalın 3B gövde + baş küpü
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.0, 0.035, 0.10, 0.0, 0.065, 0.0, 0.0, -1.0, -1.0, body, 0.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.12, 0.040, 0.040, 0.02, 0.085, 0.0, 0.0, -1.0, -1.0, body, 0.0);
        // Kalın kademeli 3B voksel kanatlar (her açıdan belirgin 3B küpler!)
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.095, 0.03, 0.060, 0.075, 0.025, 0.080, 0.7, 0.7, -1.0, -1.0, wing, 1.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, -0.095, 0.03, 0.060, 0.075, 0.025, 0.080, 0.7, 0.7, -1.0, -1.0, wing, 1.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.18, 0.05, 0.050, 0.065, 0.055, 0.115, 1.0, 1.0, -1.0, -1.0, wing, 1.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, -0.18, 0.05, 0.050, 0.065, 0.055, 0.115, 1.0, 1.0, -1.0, -1.0, wing, 1.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.085, -0.08, 0.045, 0.050, 0.020, 0.068, 0.65, 0.65, -1.0, -1.0, wing, 1.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, -0.085, -0.08, 0.045, 0.050, 0.020, 0.068, 0.65, 0.65, -1.0, -1.0, wing, 1.0);
        finish_species(SPECIES_JUNGLE, vs, is, &idxs);
    }

    // 6: GERÇEK 3B KÜPÇÜKLÜ YUSUFÇUK / BÖCEK (`SPECIES_CACTUS` slotu, ao < 0 -> uçuş & kanat çırpma)
    {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        let shell = [0.22, 0.75, 0.62];
        let wing = [0.85, 0.94, 1.00];
        // Kalın 3B gövde + kuyruk + baş
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.0, 0.032, 0.12, 0.0, 0.058, 0.0, 0.0, -1.0, -1.0, shell, 1.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.14, 0.042, 0.042, 0.01, 0.072, 0.0, 0.0, -1.0, -1.0, shell, 1.0);
        // Kalın 3B kanatlar
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.11, 0.03, 0.080, 0.030, 0.035, 0.080, 1.0, 1.0, -1.0, -1.0, wing, 0.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, -0.11, 0.03, 0.080, 0.030, 0.035, 0.080, 1.0, 1.0, -1.0, -1.0, wing, 0.0);
        finish_species(SPECIES_CACTUS, vs, is, &idxs);
    }

    // 7: MİKRO-VOKSEL ÇAKIL KÜMESİ (12.5 cm & 6.25 cm yüzey taşları — rüzgar=0)
    {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        let rock = [0.48, 0.46, 0.43];
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.0, 0.09375, 0.09375, 0.0, 0.125, 0.0, 0.0, 0.65, 0.95, rock, 0.5);
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.11, 0.06, 0.0625, 0.0625, 0.0, 0.09375, 0.0, 0.0, 0.65, 0.95, rock, 0.5);
        add_voxel_box(&mut verts, &mut idxs, base_v, -0.09, -0.07, 0.0625, 0.0625, 0.0, 0.0625, 0.0, 0.0, 0.65, 0.95, rock, 0.5);
        finish_species(SPECIES_BOULDER, vs, is, &idxs);
    }

    // 8: 3B MİKRO-VOKSEL KUŞ (`SPECIES_BIRD`, norm_ao.w = -2.0 -> geniş kanat çırpma & süzülme)
    {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        let body = [0.92, 0.90, 0.88];
        let wing = [0.76, 0.78, 0.84];
        let beak = [0.95, 0.68, 0.22];
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.0, 0.10, 0.22, 0.0, 0.14, 0.0, 0.0, -2.0, -2.0, body, 1.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.24, 0.075, 0.075, 0.06, 0.19, 0.0, 0.0, -2.0, -2.0, body, 1.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.34, 0.03, 0.045, 0.09, 0.14, 0.0, 0.0, -2.0, -2.0, beak, 0.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, -0.26, 0.07, 0.10, 0.06, 0.12, 0.15, 0.15, -2.0, -2.0, wing, 1.0);
        // İç kanatlar
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.22, 0.02, 0.16, 0.11, 0.07, 0.12, 0.45, 0.45, -2.0, -2.0, wing, 1.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, -0.22, 0.02, 0.16, 0.11, 0.07, 0.12, 0.45, 0.45, -2.0, -2.0, wing, 1.0);
        // Dış kanat uçları (geniş çırpma ağırlığı = 1.0)
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.48, -0.02, 0.16, 0.085, 0.08, 0.12, 1.0, 1.0, -2.0, -2.0, wing, 1.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, -0.48, -0.02, 0.16, 0.085, 0.08, 0.12, 1.0, 1.0, -2.0, -2.0, wing, 1.0);
        finish_species(SPECIES_BIRD, vs, is, &idxs);
    }

    // 9: 3B MİKRO-VOKSEL BALIK (`SPECIES_FISH`, norm_ao.w = -3.0 -> su altı yüzme & kuyruk salınımı)
    {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        let body = [0.88, 0.92, 0.96];
        let fin = [0.96, 0.72, 0.42];
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.04, 0.065, 0.16, 0.0, 0.12, 0.05, 0.05, -3.0, -3.0, body, 1.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.20, 0.045, 0.06, 0.02, 0.10, 0.0, 0.0, -3.0, -3.0, body, 1.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.0, 0.015, 0.07, 0.12, 0.17, 0.15, 0.20, -3.0, -3.0, fin, 0.6);
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, -0.14, 0.035, 0.06, 0.03, 0.09, 0.55, 0.55, -3.0, -3.0, body, 1.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, -0.23, 0.018, 0.07, -0.01, 0.13, 1.0, 1.0, -3.0, -3.0, fin, 0.8);
        finish_species(SPECIES_FISH, vs, is, &idxs);
    }

    // 10: 3B MİKRO-VOKSEL ATEŞ BÖCEĞİ (`SPECIES_FIREFLY`, norm_ao.w = -4.0 -> gece/alacakaranlık parıltısı)
    {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        let glow = [1.0, 0.96, 0.45];
        let head = [0.18, 0.16, 0.14];
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.0, 0.035, 0.045, 0.0, 0.065, 0.0, 0.0, -4.0, -4.0, glow, 1.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.05, 0.024, 0.024, 0.015, 0.05, 0.0, 0.0, -4.0, -4.0, head, 0.0);
        finish_species(SPECIES_FIREFLY, vs, is, &idxs);
    }

    let _ = (add_frustum, add_blob, add_voxel_box);
    (verts, idxs, ranges)
}
