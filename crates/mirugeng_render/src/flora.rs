//! Prosedürel 3B Bitki Örtüsü Mesh Atlası (GPU Instancing: Çimen, Çiçek, Çalı, Çam, Meşe, Yağmur Ormanı, Kaktüs, Kaya).

use bytemuck::{Pod, Zeroable};

use crate::sprite_extrude::{
    builtin_cooked_meat_sprite, builtin_iron_ingot_sprite, builtin_iron_ore_sprite,
    builtin_raw_meat_sprite, load_png_sprite, mesh_sprite_to_flora, SpriteExtrudeConfig,
    SpriteImage,
};
use crate::vox_loader::{load_vox_file, mesh_vox_to_flora, VoxMeshConfig, VoxModel};

pub const SPECIES_TREE_BASE: usize = 15;
pub const TREE_KIND_COUNT: usize = 10;
pub const TREE_LOD_COUNT: usize = 3;
pub const TREE_ATLAS_SLOTS: usize = TREE_KIND_COUNT * TREE_LOD_COUNT; // 30
pub const SPECIES_PROP_BASE: usize = SPECIES_TREE_BASE + TREE_ATLAS_SLOTS; // 45
pub const PROP_CACTUS_VARIANTS: usize = 4;
pub const PROP_ROCK_VARIANTS: usize = 4;
pub const PROP_MUSHROOM_VARIANTS: usize = 4;
pub const PROP_LOG_VARIANTS: usize = 2;
pub const SPECIES_PROP_CACTUS_BASE: usize = SPECIES_PROP_BASE; // 45..49
pub const SPECIES_PROP_ROCK_BASE: usize = SPECIES_PROP_CACTUS_BASE + PROP_CACTUS_VARIANTS; // 49..53
pub const SPECIES_PROP_MUSHROOM_BASE: usize = SPECIES_PROP_ROCK_BASE + PROP_ROCK_VARIANTS; // 53..57
pub const SPECIES_PROP_LOG_BASE: usize = SPECIES_PROP_MUSHROOM_BASE + PROP_MUSHROOM_VARIANTS; // 57..59
pub const PROP_SPECIES_COUNT: usize =
    PROP_CACTUS_VARIANTS + PROP_ROCK_VARIANTS + PROP_MUSHROOM_VARIANTS + PROP_LOG_VARIANTS; // 14
pub const SPECIES_OBJ_BASE: usize = SPECIES_PROP_BASE + PROP_SPECIES_COUNT; // 59
pub const SPECIES_OBJ_CUBE: usize = SPECIES_OBJ_BASE; // 59
pub const SPECIES_OBJ_TORCH: usize = SPECIES_OBJ_BASE + 1; // 60
pub const SPECIES_OBJ_LAMP: usize = SPECIES_OBJ_BASE + 2; // 61
pub const SPECIES_OBJ_CAMPFIRE: usize = SPECIES_OBJ_BASE + 3; // 62
pub const SPECIES_OBJ_WORKBENCH: usize = SPECIES_OBJ_BASE + 4; // 63
pub const SPECIES_OBJ_FURNACE: usize = SPECIES_OBJ_BASE + 5; // 64
pub const OBJ_SPECIES_COUNT: usize = 6;
pub const SPECIES_CREATURE_BASE: usize = SPECIES_OBJ_BASE + OBJ_SPECIES_COUNT; // 65
pub const SPECIES_BUTTERFLY: usize = SPECIES_CREATURE_BASE; // 65
pub const SPECIES_RABBIT: usize = SPECIES_CREATURE_BASE + 1; // 66
pub const SPECIES_FOX: usize = SPECIES_CREATURE_BASE + 2; // 67
pub const SPECIES_DUCK: usize = SPECIES_CREATURE_BASE + 3; // 68
pub const SPECIES_DEER: usize = SPECIES_CREATURE_BASE + 4; // 69
pub const SPECIES_LILYPAD: usize = SPECIES_CREATURE_BASE + 5; // 70
pub const SPECIES_TULIP_CLUSTER: usize = SPECIES_CREATURE_BASE + 6; // 71
pub const CREATURE_SPECIES_COUNT: usize = 7;
pub const SPECIES_VM_BASE: usize = SPECIES_CREATURE_BASE + CREATURE_SPECIES_COUNT; // 72
pub const SPECIES_VM_HAND: usize = SPECIES_VM_BASE; // 72
pub const SPECIES_VM_AXE: usize = SPECIES_VM_BASE + 1; // 73
pub const SPECIES_VM_PICKAXE: usize = SPECIES_VM_BASE + 2; // 74
pub const SPECIES_VM_STICK: usize = SPECIES_VM_BASE + 3; // 75
pub const SPECIES_VM_LOG: usize = SPECIES_VM_BASE + 4; // 76
pub const SPECIES_PARTICLE_CUBE: usize = SPECIES_VM_BASE + 5; // 77
pub const SPECIES_VM_RAW_MEAT: usize = SPECIES_VM_BASE + 6; // 78
pub const SPECIES_VM_COOKED_MEAT: usize = SPECIES_VM_BASE + 7; // 79
pub const SPECIES_VM_IRON_ORE: usize = SPECIES_VM_BASE + 8; // 80
pub const SPECIES_VM_IRON_INGOT: usize = SPECIES_VM_BASE + 9; // 81
pub const VM_SPECIES_COUNT: usize = 10;
pub const FLORA_SPECIES_COUNT: usize = SPECIES_VM_BASE + VM_SPECIES_COUNT; // 82
pub const SPECIES_TOOL_BASE: usize = SPECIES_VM_BASE;
pub const SPECIES_VM_ARM: usize = SPECIES_VM_HAND;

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
pub const SPECIES_KELP: usize = 11;
pub const SPECIES_CORAL: usize = 12;
pub const SPECIES_DISTANT_TREE: usize = 13;
pub const SPECIES_DISTANT_PINE: usize = 14;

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

fn try_load_vox(filename: &str) -> Option<VoxModel> {
    let candidates = [
        std::path::PathBuf::from("assets/models").join(filename),
        std::path::PathBuf::from("../../assets/models").join(filename),
    ];
    for p in candidates {
        if p.exists() {
            if let Ok(m) = load_vox_file(&p) {
                return Some(m);
            }
        }
    }
    None
}

/// `assets/sprites/<filename>` 2B PNG piksel çizimini diskten arayıp yükler.
fn try_load_sprite(filename: &str) -> Option<SpriteImage> {
    let candidates = [
        std::path::PathBuf::from("assets/sprites").join(filename),
        std::path::PathBuf::from("../../assets/sprites").join(filename),
    ];
    for p in &candidates {
        if p.exists() {
            if let Ok(img) = load_png_sprite(p) {
                return Some(img);
            }
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            for up in [dir.to_path_buf(), dir.join("../..")] {
                let p = up.join("assets/sprites").join(filename);
                if p.exists() {
                    if let Ok(img) = load_png_sprite(&p) {
                        return Some(img);
                    }
                }
            }
        }
    }
    None
}

fn fox_limb_wind(_cidx: u8, x: f32, y: f32, z: f32) -> f32 {
    if y < 0.24 {
        if (x > 0.0) == (z > 0.0) {
            1.0
        } else {
            -1.0
        }
    } else if z < -0.22 {
        0.5
    } else {
        0.0
    }
}

fn rabbit_limb_wind(_cidx: u8, _x: f32, y: f32, z: f32) -> f32 {
    if y >= 0.36 {
        1.0
    } else if y < 0.12 && z > 0.04 {
        1.0
    } else if y < 0.12 && z < -0.02 {
        -1.0
    } else {
        0.0
    }
}

/// 8 biyom bitki/ağaç/kaya türünü tek statik GPU Vertex+Index atlasında üretir.
pub fn build_flora_mesh_atlas() -> (Vec<FloraVertex>, Vec<u32>, [FloraMeshRange; FLORA_SPECIES_COUNT]) {
    let mut verts = Vec::with_capacity(4096);
    let mut idxs = Vec::with_capacity(8192);
    let mut ranges = [FloraMeshRange::default(); FLORA_SPECIES_COUNT];
    let mut vox_loaded_count = 0usize;
    let mut sprite_loaded_count = 0usize;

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
        let col_mid = [0.34, 0.45, 0.16];
        let col_hi = [0.42, 0.53, 0.20];
        let col_lo = [0.26, 0.36, 0.13];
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
        // 4 adet 3B taç yaprak (tint_mask = 2.0 -> örnek çiçek rengini alır, kök toprağı karışmaz)
        for &(px, pz) in &[(0.065, 0.0), (-0.065, 0.0), (0.0, 0.065), (0.0, -0.065)] {
            add_voxel_box(
                &mut verts, &mut idxs, base_v, px, pz, 0.034, 0.034, 0.28, 0.34, 0.65, 0.85, 0.88,
                1.0, petal_col, 2.0,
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
        // Büyük mantar (tint_mask = 3.0 -> kırmızı/kahverengi şapka uyumu + kök toprağı koruması)
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.0, 0.032, 0.032, 0.0, 0.14, 0.0, 0.2, 0.60, 0.85, stem, 0.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.0, 0.095, 0.095, 0.14, 0.21, 0.2, 0.3, 0.85, 1.0, cap, 3.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.04, 0.03, 0.028, 0.028, 0.20, 0.225, 0.3, 0.35, 0.95, 1.0, spot, 0.0);
        // Küçük eşlikçi mantar
        add_voxel_box(&mut verts, &mut idxs, base_v, -0.11, 0.07, 0.022, 0.022, 0.0, 0.09, 0.0, 0.15, 0.60, 0.85, stem, 0.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, -0.11, 0.07, 0.060, 0.060, 0.09, 0.14, 0.15, 0.25, 0.85, 1.0, cap, 3.0);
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
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, -0.25, 0.07, 0.10, 0.06, 0.12, 0.0, 0.0, -2.0, -2.0, wing, 1.0);
        // İç kanatlar (gövdeyle x=0.08..0.10 arasında bindirmeli, omuzdan bütün çırpma)
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.22, 0.02, 0.14, 0.105, 0.07, 0.12, 1.0, 1.0, -2.0, -2.0, wing, 1.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, -0.22, 0.02, 0.14, 0.105, 0.07, 0.12, 1.0, 1.0, -2.0, -2.0, wing, 1.0);
        // Dış kanat uçları (iç kanatlarla x=0.33..0.36 arasında bindirmeli, kopmaz)
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.46, -0.01, 0.13, 0.08, 0.075, 0.115, 1.0, 1.0, -2.0, -2.0, wing, 1.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, -0.46, -0.01, 0.13, 0.08, 0.075, 0.115, 1.0, 1.0, -2.0, -2.0, wing, 1.0);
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

    // 11: SU ALTI YOSUN ŞERİDİ (`SPECIES_KELP`, rüzgar/akıntıyla dalgalanan çok boğumlu sap)
    {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        let col_lo = [0.16, 0.48, 0.24];
        let col_hi = [0.24, 0.66, 0.34];
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.0, 0.048, 0.048, 0.0, 0.36, 0.0, 0.22, 0.55, 0.72, col_lo, 2.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.03, 0.02, 0.056, 0.036, 0.34, 0.74, 0.22, 0.52, 0.72, 0.86, col_hi, 2.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, -0.03, -0.02, 0.054, 0.034, 0.72, 1.14, 0.52, 0.86, 0.84, 0.96, col_hi, 2.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.02, -0.03, 0.042, 0.028, 1.12, 1.46, 0.86, 1.12, 0.92, 1.0, col_hi, 2.0);
        finish_species(SPECIES_KELP, vs, is, &idxs);
    }

    // 12: SU ALTI DALLANAN MERCAN KÜMESİ (`SPECIES_CORAL`, sabit deniz tabanı mercanı)
    {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        let base_col = [0.76, 0.44, 0.52];
        let tip_col = [0.96, 0.58, 0.48];
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.0, 0.075, 0.075, 0.0, 0.14, 0.0, 0.0, 0.56, 0.80, base_col, 2.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.08, 0.05, 0.045, 0.045, 0.10, 0.30, 0.0, 0.0, 0.78, 0.96, tip_col, 2.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, -0.08, 0.04, 0.045, 0.045, 0.09, 0.26, 0.0, 0.0, 0.76, 0.95, tip_col, 2.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.01, -0.09, 0.042, 0.042, 0.11, 0.33, 0.0, 0.0, 0.80, 1.0, tip_col, 2.0);
        finish_species(SPECIES_CORAL, vs, is, &idxs);
    }

    // 13 & 14: UZAK CHUNK AĞAÇ BİLLBOARD KARTLARI (Çapraz çift-yüzlü 4+4 üçgen, 70..820 m arası sıfır yük!)
    let mut add_crossed_billboard = |sp: usize, tag_base: f32, half_w: f32, h: f32| {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        let col = [1.0f32, 1.0, 1.0];
        let mut push_double_quad = |p0: [f32; 3], p1: [f32; 3], p2: [f32; 3], p3: [f32; 3]| {
            // Ön yüz (u: 0->1, v: tag_base -> tag_base + 1)
            push_tri(&mut verts, &mut idxs, base_v, p0, p1, p2, 0.0, 1.0, 1.0, tag_base, tag_base, tag_base + 1.0, col, 1.0);
            push_tri(&mut verts, &mut idxs, base_v, p0, p2, p3, 0.0, 1.0, 0.0, tag_base, tag_base + 1.0, tag_base + 1.0, col, 1.0);
            // Arka yüz (cull_mode=BACK iken her açıdan görünür)
            push_tri(&mut verts, &mut idxs, base_v, p1, p0, p3, 1.0, 0.0, 0.0, tag_base, tag_base, tag_base + 1.0, col, 1.0);
            push_tri(&mut verts, &mut idxs, base_v, p1, p3, p2, 1.0, 0.0, 1.0, tag_base, tag_base + 1.0, tag_base + 1.0, col, 1.0);
        };
        push_double_quad([-half_w, 0.0, 0.0], [half_w, 0.0, 0.0], [half_w, h, 0.0], [-half_w, h, 0.0]);
        push_double_quad([0.0, 0.0, -half_w], [0.0, 0.0, half_w], [0.0, h, half_w], [0.0, h, -half_w]);
        finish_species(sp, vs, is, &idxs);
    };
    add_crossed_billboard(SPECIES_DISTANT_TREE, 10.0, 0.45, 1.0);
    add_crossed_billboard(SPECIES_DISTANT_PINE, 12.0, 0.42, 1.0);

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
            &mut verts, &mut idxs, base_v, 0.0, 0.0, stem_r, stem_r, 0.0, stem_h, 0.0, 0.0,
            0.55, 0.96, col_main, 1.0,
        );
        add_voxel_box(
            &mut verts,
            &mut idxs,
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
                &mut verts,
                &mut idxs,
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
                &mut verts,
                &mut idxs,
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
                &mut verts,
                &mut idxs,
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
                &mut verts,
                &mut idxs,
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
        finish_species(SPECIES_PROP_CACTUS_BASE + vi, vs, is, &idxs);
    }

    // 49..53: 4 Prosedürel Biyom Kayası / Taş Kütlesi varyantı
    for vi in 0..PROP_ROCK_VARIANTS {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        let mut rnd = prop_rng(0x80C4 + vi as u64 * 131);
        let c_hi = [0.92, 0.91, 0.89];
        let c_mid = [0.80, 0.79, 0.77];
        let c_lo = [0.66, 0.65, 0.64];
        match vi {
            0 => {
                // Kademeli çok yüzlü yuvarlak kaya öbeği
                add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.0, 0.58, 0.48, -0.10, 0.44, 0.0, 0.0, 0.62, 0.90, c_lo, 1.0);
                add_voxel_box(&mut verts, &mut idxs, base_v, 0.06, -0.05, 0.42, 0.36, 0.36, 0.72, 0.0, 0.0, 0.78, 0.98, c_mid, 1.0);
                add_voxel_box(&mut verts, &mut idxs, base_v, -0.12, 0.10, 0.24, 0.22, 0.62, 0.90, 0.0, 0.0, 0.86, 1.0, c_hi, 1.0);
                add_voxel_box(&mut verts, &mut idxs, base_v, 0.46, 0.24, 0.26, 0.24, -0.08, 0.28, 0.0, 0.0, 0.65, 0.88, c_mid, 1.0);
            }
            1 => {
                // İkiz kırık kaya kümesi
                add_voxel_box(&mut verts, &mut idxs, base_v, -0.16, 0.0, 0.36, 0.42, -0.10, 0.56, 0.0, 0.0, 0.65, 0.92, c_mid, 1.0);
                add_voxel_box(&mut verts, &mut idxs, base_v, -0.14, 0.04, 0.22, 0.26, 0.54, 0.86, 0.0, 0.0, 0.84, 1.0, c_hi, 1.0);
                add_voxel_box(&mut verts, &mut idxs, base_v, 0.30, -0.14, 0.28, 0.28, -0.10, 0.38, 0.0, 0.0, 0.64, 0.88, c_lo, 1.0);
                add_voxel_box(&mut verts, &mut idxs, base_v, 0.14, 0.32, 0.20, 0.18, -0.08, 0.24, 0.0, 0.0, 0.64, 0.85, c_lo, 1.0);
            }
            2 => {
                // Yassı katmanlı kanyon / çöl taşı levhası
                add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.0, 0.72, 0.54, -0.10, 0.24, 0.0, 0.0, 0.62, 0.88, c_lo, 1.0);
                add_voxel_box(&mut verts, &mut idxs, base_v, -0.08, 0.04, 0.50, 0.38, 0.22, 0.44, 0.0, 0.0, 0.76, 0.95, c_mid, 1.0);
                add_voxel_box(&mut verts, &mut idxs, base_v, -0.16, -0.06, 0.28, 0.22, 0.42, 0.58, 0.0, 0.0, 0.86, 1.0, c_hi, 1.0);
            }
            _ => {
                // Dik sivri bazalt / buzul dikiti / anıt kaya
                let h_main = 1.15 + rnd() * 0.45;
                add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.0, 0.40, 0.40, -0.12, 0.42, 0.0, 0.0, 0.60, 0.86, c_lo, 1.0);
                add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.0, 0.26, 0.26, 0.40, h_main * 0.82, 0.0, 0.0, 0.76, 0.95, c_mid, 1.0);
                add_voxel_box(&mut verts, &mut idxs, base_v, 0.03, -0.02, 0.14, 0.14, h_main * 0.78, h_main, 0.0, 0.0, 0.88, 1.0, c_hi, 1.0);
                add_voxel_box(&mut verts, &mut idxs, base_v, -0.34, 0.18, 0.20, 0.20, -0.10, 0.54, 0.0, 0.0, 0.68, 0.92, c_mid, 1.0);
            }
        }
        finish_species(SPECIES_PROP_ROCK_BASE + vi, vs, is, &idxs);
    }

    // 53..57: 4 Prosedürel Mantar varyantı (büyük benekli, üçlü ince, geniş bolete, yığın)
    for vi in 0..PROP_MUSHROOM_VARIANTS {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        let stem = [0.92, 0.88, 0.80];
        let cap = [0.88, 0.24, 0.20];
        let spot = [0.98, 0.96, 0.92];
        match vi {
            0 => {
                // Büyük benekli mantar + yavru mantar
                add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.0, 0.055, 0.055, 0.0, 0.26, 0.0, 0.15, 0.62, 0.88, stem, 0.0);
                add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.0, 0.19, 0.19, 0.24, 0.36, 0.15, 0.25, 0.86, 1.0, cap, 3.0);
                add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.0, 0.12, 0.12, 0.35, 0.41, 0.22, 0.28, 0.90, 1.0, cap, 3.0);
                add_voxel_box(&mut verts, &mut idxs, base_v, 0.08, 0.06, 0.04, 0.04, 0.35, 0.38, 0.25, 0.3, 0.95, 1.0, spot, 0.0);
                add_voxel_box(&mut verts, &mut idxs, base_v, -0.09, -0.05, 0.035, 0.035, 0.34, 0.37, 0.25, 0.3, 0.95, 1.0, spot, 0.0);
                add_voxel_box(&mut verts, &mut idxs, base_v, -0.18, 0.11, 0.03, 0.03, 0.0, 0.14, 0.0, 0.15, 0.64, 0.86, stem, 0.0);
                add_voxel_box(&mut verts, &mut idxs, base_v, -0.18, 0.11, 0.09, 0.09, 0.13, 0.20, 0.15, 0.22, 0.88, 1.0, cap, 3.0);
            }
            1 => {
                // Üçlü uzun ince orman mantarı
                for &(mx, mz, mh, cr) in &[(0.0f32, 0.0f32, 0.34f32, 0.12f32), (0.12, -0.07, 0.25, 0.09), (-0.10, -0.09, 0.19, 0.075)] {
                    add_voxel_box(&mut verts, &mut idxs, base_v, mx, mz, 0.028, 0.028, 0.0, mh, 0.0, 0.25, 0.60, 0.88, stem, 0.0);
                    add_voxel_box(&mut verts, &mut idxs, base_v, mx, mz, cr, cr, mh - 0.02, mh + 0.08, 0.25, 0.35, 0.86, 1.0, cap, 3.0);
                }
            }
            2 => {
                // Geniş kalın gövdeli çörek (bolete) mantarı
                add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.0, 0.085, 0.085, 0.0, 0.18, 0.0, 0.1, 0.64, 0.88, stem, 0.0);
                add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.0, 0.22, 0.22, 0.16, 0.29, 0.1, 0.2, 0.86, 1.0, cap, 3.0);
                add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.0, 0.14, 0.14, 0.28, 0.34, 0.15, 0.22, 0.90, 1.0, cap, 3.0);
            }
            _ => {
                // 4'lü küçük parıltılı/doğal mantar demeti
                for &(mx, mz, mh, cr) in &[(0.0, 0.0, 0.22, 0.095), (0.11, 0.08, 0.16, 0.07), (-0.09, 0.09, 0.18, 0.08), (-0.04, -0.10, 0.13, 0.06)] {
                    add_voxel_box(&mut verts, &mut idxs, base_v, mx, mz, 0.024, 0.024, 0.0, mh, 0.0, 0.15, 0.62, 0.86, stem, 0.0);
                    add_voxel_box(&mut verts, &mut idxs, base_v, mx, mz, cr, cr, mh - 0.01, mh + 0.06, 0.15, 0.22, 0.88, 1.0, cap, 3.0);
                }
            }
        }
        finish_species(SPECIES_PROP_MUSHROOM_BASE + vi, vs, is, &idxs);
    }

    // 57..59: 2 Prosedürel Devrik Kütük / Yosunlu Kök varyantı
    for vi in 0..PROP_LOG_VARIANTS {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        let bark = [0.36, 0.24, 0.14];
        let heart = [0.62, 0.44, 0.25];
        let moss = [0.28, 0.50, 0.20];
        if vi == 0 {
            // Yatay yosunlu devrik kütük
            add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.0, 1.15, 0.24, -0.06, 0.40, 0.0, 0.0, 0.58, 0.86, bark, 1.0);
            add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.0, 1.17, 0.16, 0.04, 0.30, 0.0, 0.0, 0.74, 0.90, heart, 0.0);
            add_voxel_box(&mut verts, &mut idxs, base_v, -0.25, 0.02, 0.48, 0.18, 0.38, 0.46, 0.0, 0.0, 0.86, 0.98, moss, 1.0);
            add_voxel_box(&mut verts, &mut idxs, base_v, 0.45, -0.04, 0.32, 0.15, 0.38, 0.45, 0.0, 0.0, 0.86, 0.98, moss, 1.0);
            add_voxel_box(&mut verts, &mut idxs, base_v, 0.38, 0.28, 0.08, 0.14, 0.18, 0.42, 0.0, 0.0, 0.72, 0.90, bark, 1.0);
        } else {
            // Eski ağaç kökü / kovuklu kütük
            add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.0, 0.36, 0.36, -0.08, 0.56, 0.0, 0.0, 0.62, 0.90, bark, 1.0);
            add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.0, 0.24, 0.24, 0.54, 0.60, 0.0, 0.0, 0.78, 0.94, heart, 0.0);
            for &(rx, rz) in &[(0.38, 0.10), (-0.38, -0.08), (0.08, 0.38), (-0.10, -0.38)] {
                add_voxel_box(&mut verts, &mut idxs, base_v, rx, rz, 0.18, 0.14, -0.08, 0.22, 0.0, 0.0, 0.64, 0.86, bark, 1.0);
            }
            add_voxel_box(&mut verts, &mut idxs, base_v, 0.28, 0.22, 0.12, 0.10, 0.22, 0.32, 0.0, 0.0, 0.88, 1.0, moss, 1.0);
        }
        finish_species(SPECIES_PROP_LOG_BASE + vi, vs, is, &idxs);
    }

    // 45: TEK PARÇA 1 m × 1 m × 1 m ATOMİK BLOK / IŞIK BLOĞU (`SPECIES_OBJ_CUBE`)
    {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        add_voxel_box(
            &mut verts,
            &mut idxs,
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
        finish_species(SPECIES_OBJ_CUBE, vs, is, &idxs);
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
                &mut verts,
                &mut idxs,
                base_v,
            );
            vox_loaded_count += 1;
        } else {
            let wood = [0.42, 0.26, 0.13];
            let band = [0.22, 0.20, 0.19];
            let flame = [1.0, 0.88, 0.55];
            add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.0, 0.075, 0.075, 0.0, 0.62, 0.0, 0.0, 0.72, 0.92, wood, 0.0);
            add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.0, 0.095, 0.095, 0.56, 0.65, 0.0, 0.0, 0.80, 0.95, band, 0.0);
            // Parlayan alev (tint_mask = 3.0 -> HDR emissive)
            add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.0, 0.09, 0.09, 0.65, 0.84, 0.0, 0.0, 1.0, 1.0, flame, 3.0);
            add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.0, 0.05, 0.05, 0.84, 0.94, 0.0, 0.0, 1.0, 1.0, [1.0, 0.96, 0.78], 3.0);
        }
        finish_species(SPECIES_OBJ_TORCH, vs, is, &idxs);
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
                &mut verts,
                &mut idxs,
                base_v,
            );
            vox_loaded_count += 1;
        } else {
            let iron = [0.18, 0.20, 0.24];
            add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.0, 0.24, 0.24, 0.0, 0.09, 0.0, 0.0, 0.72, 0.88, iron, 0.0);
            add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.0, 0.24, 0.24, 0.54, 0.64, 0.0, 0.0, 0.85, 0.95, iron, 0.0);
            add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.0, 0.14, 0.14, 0.64, 0.74, 0.0, 0.0, 0.90, 1.0, iron, 0.0);
            // Parlayan cam çekirdek (tint_mask = 3.0 -> inst_rot_color.yzw ile renklendirilen HDR parıltı)
            add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.0, 0.19, 0.19, 0.09, 0.54, 0.0, 0.0, 1.0, 1.0, [1.0, 1.0, 1.0], 3.0);
        }
        finish_species(SPECIES_OBJ_LAMP, vs, is, &idxs);
    }

    // 48: TEK PARÇA 3B KAMP ATEŞİ (`SPECIES_OBJ_CAMPFIRE`)
    {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        let log = [0.32, 0.20, 0.11];
        let stone = [0.36, 0.36, 0.38];
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.0, 0.44, 0.10, 0.0, 0.18, 0.0, 0.0, 0.70, 0.88, log, 0.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.0, 0.10, 0.44, 0.0, 0.18, 0.0, 0.0, 0.70, 0.88, log, 0.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.36, 0.36, 0.12, 0.12, 0.0, 0.16, 0.0, 0.0, 0.72, 0.88, stone, 0.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, -0.36, 0.36, 0.12, 0.12, 0.0, 0.16, 0.0, 0.0, 0.72, 0.88, stone, 0.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.36, -0.36, 0.12, 0.12, 0.0, 0.16, 0.0, 0.0, 0.72, 0.88, stone, 0.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, -0.36, -0.36, 0.12, 0.12, 0.0, 0.16, 0.0, 0.0, 0.72, 0.88, stone, 0.0);
        // Parlayan kor ve alev çekirdeği
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.0, 0.22, 0.22, 0.06, 0.28, 0.0, 0.0, 1.0, 1.0, [1.0, 0.62, 0.22], 3.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.0, 0.12, 0.12, 0.28, 0.50, 0.0, 0.0, 1.0, 1.0, [1.0, 0.86, 0.42], 3.0);
        finish_species(SPECIES_OBJ_CAMPFIRE, vs, is, &idxs);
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
            add_voxel_box(&mut verts, &mut idxs, base_v, lx, lz, 0.09, 0.09, 0.0, 0.78, 0.0, 0.0, 0.68, 0.90, leg, 0.0);
        }
        // Alt çapraz raf
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.0, 0.40, 0.40, 0.20, 0.27, 0.0, 0.0, 0.72, 0.86, top_dark, 0.0);
        // Kalın meşe tezgah tablası + yan çerçeve
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.0, 0.50, 0.50, 0.78, 0.94, 0.0, 0.0, 0.82, 0.98, plank, 0.0);
        // Üstte ızgara çizgileri (çalışma tezgahı deseni)
        add_voxel_box(&mut verts, &mut idxs, base_v, -0.14, 0.0, 0.018, 0.44, 0.94, 0.955, 0.0, 0.0, 0.88, 0.95, top_dark, 0.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.14, 0.0, 0.018, 0.44, 0.94, 0.955, 0.0, 0.0, 0.88, 0.95, top_dark, 0.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, -0.14, 0.44, 0.018, 0.94, 0.955, 0.0, 0.0, 0.88, 0.95, top_dark, 0.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.14, 0.44, 0.018, 0.94, 0.955, 0.0, 0.0, 0.88, 0.95, top_dark, 0.0);
        // Tezgah üstünde 3B çekiç (ahşap sap + çelik baş) ve küçük testere
        add_voxel_box(&mut verts, &mut idxs, base_v, -0.24, 0.22, 0.14, 0.03, 0.94, 0.99, 0.0, 0.0, 0.90, 1.0, leg, 0.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, -0.11, 0.22, 0.045, 0.085, 0.94, 1.01, 0.0, 0.0, 0.92, 1.0, steel, 0.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.24, -0.22, 0.15, 0.045, 0.94, 0.98, 0.0, 0.0, 0.92, 1.0, steel, 0.0);
        finish_species(SPECIES_OBJ_WORKBENCH, vs, is, &idxs);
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
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.0, 0.49, 0.49, 0.0, 0.16, 0.0, 0.0, 0.72, 0.88, stone_dark, 0.0);
        // Arka duvar + sol/sağ yan duvarlar (ön +Z ateş ağzı açık kalır)
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, -0.12, 0.48, 0.36, 0.16, 0.88, 0.0, 0.0, 0.78, 0.94, stone_mid, 0.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, -0.35, 0.28, 0.13, 0.20, 0.16, 0.88, 0.0, 0.0, 0.76, 0.92, stone_mid, 0.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.35, 0.28, 0.13, 0.20, 0.16, 0.88, 0.0, 0.0, 0.76, 0.92, stone_mid, 0.0);
        // Ön kemer üstü + üst taş tabla + kısa baca
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.34, 0.24, 0.14, 0.54, 0.88, 0.0, 0.0, 0.78, 0.94, stone_dark, 0.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.0, 0.50, 0.50, 0.88, 0.98, 0.0, 0.0, 0.84, 0.98, stone_top, 0.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, -0.16, 0.20, 0.20, 0.98, 1.16, 0.0, 0.0, 0.80, 0.95, stone_dark, 0.0);
        // Ateş haznesi içi koyu is + HDR parlayan kor/alev çekirdeği!
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.26, 0.22, 0.04, 0.16, 0.54, 0.0, 0.0, 0.50, 0.65, soot, 0.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.34, 0.20, 0.10, 0.16, 0.32, 0.0, 0.0, 1.0, 1.0, [1.0, 0.48, 0.14], 3.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.36, 0.12, 0.07, 0.32, 0.46, 0.0, 0.0, 1.0, 1.0, [1.0, 0.84, 0.34], 3.0);
        finish_species(SPECIES_OBJ_FURNACE, vs, is, &idxs);
    }

    // 51: 3B MİKRO-VOKSEL KELEBEK (`SPECIES_BUTTERFLY`, norm_ao.w = -1.0 -> hızlı kanat çırpma)
    {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        let body = [0.14, 0.12, 0.14];
        let wing = [1.0, 1.0, 1.0];
        let spot = [0.16, 0.14, 0.18];
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.0, 0.018, 0.075, 0.04, 0.07, 0.0, 0.0, -1.0, -1.0, body, 0.0);
        // Üst kanatlar (x = ±0.095, wind = 1.0 -> omuzdan hızlı çırpma)
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.095, 0.035, 0.070, 0.060, 0.050, 0.064, 1.0, 1.0, -1.0, -1.0, wing, 1.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, -0.095, 0.035, 0.070, 0.060, 0.050, 0.064, 1.0, 1.0, -1.0, -1.0, wing, 1.0);
        // Alt kanatlar + koyu desen benekleri
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.072, -0.045, 0.048, 0.045, 0.048, 0.060, 1.0, 1.0, -1.0, -1.0, wing, 1.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, -0.072, -0.045, 0.048, 0.045, 0.048, 0.060, 1.0, 1.0, -1.0, -1.0, wing, 1.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.115, 0.045, 0.022, 0.022, 0.052, 0.066, 1.0, 1.0, -1.0, -1.0, spot, 0.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, -0.115, 0.045, 0.022, 0.022, 0.052, 0.066, 1.0, 1.0, -1.0, -1.0, spot, 0.0);
        finish_species(SPECIES_BUTTERFLY, vs, is, &idxs);
    }

    // 52: 3B MİKRO-VOKSEL TAVŞAN (`SPECIES_RABBIT`, norm_ao.w = -5.0 -> zıplayan tavşan + kulak kıpırtısı)
    {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        if let Some(vox) = try_load_vox("rabbit.vox") {
            mesh_vox_to_flora(
                &vox,
                VoxMeshConfig {
                    voxel_size: 0.044,
                    ao_override: Some(-5.0),
                    wind_fn: Some(rabbit_limb_wind),
                    ..VoxMeshConfig::default()
                },
                &mut verts,
                &mut idxs,
                base_v,
            );
            vox_loaded_count += 1;
        } else {
            let fur = [0.95, 0.92, 0.88];
            let belly = [0.98, 0.96, 0.94];
            let ear_in = [0.94, 0.66, 0.68];
            let eye = [0.10, 0.08, 0.08];
            // Gövde (+Z öne bakar)
            add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, -0.02, 0.125, 0.175, 0.0625, 0.275, 0.0, 0.0, -5.0, -5.0, fur, 1.0);
            // Kafa
            add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.17, 0.095, 0.105, 0.16, 0.34, 0.0, 0.0, -5.0, -5.0, fur, 1.0);
            // Pembe burun & gözler
            add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.28, 0.030, 0.024, 0.21, 0.25, 0.0, 0.0, -5.0, -5.0, ear_in, 0.0);
            add_voxel_box(&mut verts, &mut idxs, base_v, 0.092, 0.21, 0.015, 0.025, 0.25, 0.29, 0.0, 0.0, -5.0, -5.0, eye, 0.0);
            add_voxel_box(&mut verts, &mut idxs, base_v, -0.092, 0.21, 0.015, 0.025, 0.25, 0.29, 0.0, 0.0, -5.0, -5.0, eye, 0.0);
            // Uzun kulaklar (wind = 1.0 -> hafif kulak sallanması)
            add_voxel_box(&mut verts, &mut idxs, base_v, 0.055, 0.14, 0.028, 0.032, 0.34, 0.52, 0.0, 1.0, -5.0, -5.0, fur, 1.0);
            add_voxel_box(&mut verts, &mut idxs, base_v, -0.055, 0.14, 0.028, 0.032, 0.34, 0.52, 0.0, 1.0, -5.0, -5.0, fur, 1.0);
            // Pamuk kuyruk
            add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, -0.22, 0.055, 0.055, 0.12, 0.23, 0.0, 0.0, -5.0, -5.0, belly, 0.0);
            // Ön patiler (wind = 1.0) & arka ayaklar (wind = -1.0)
            add_voxel_box(&mut verts, &mut idxs, base_v, 0.075, 0.11, 0.036, 0.045, 0.0, 0.08, 1.0, 1.0, -5.0, -5.0, fur, 1.0);
            add_voxel_box(&mut verts, &mut idxs, base_v, -0.075, 0.11, 0.036, 0.045, 0.0, 0.08, 1.0, 1.0, -5.0, -5.0, fur, 1.0);
            add_voxel_box(&mut verts, &mut idxs, base_v, 0.09, -0.10, 0.045, 0.075, 0.0, 0.11, -1.0, -1.0, -5.0, -5.0, fur, 1.0);
            add_voxel_box(&mut verts, &mut idxs, base_v, -0.09, -0.10, 0.045, 0.075, 0.0, 0.11, -1.0, -1.0, -5.0, -5.0, fur, 1.0);
        }
        finish_species(SPECIES_RABBIT, vs, is, &idxs);
    }

    // 53: 3B MİKRO-VOKSEL TİLKİ (`SPECIES_FOX`, norm_ao.w = -6.0 -> 4 bacaklı yürüyüş + kuyruk sallama)
    {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        if let Some(vox) = try_load_vox("fox.vox") {
            mesh_vox_to_flora(
                &vox,
                VoxMeshConfig {
                    voxel_size: 0.048,
                    ao_override: Some(-6.0),
                    wind_fn: Some(fox_limb_wind),
                    ..VoxMeshConfig::default()
                },
                &mut verts,
                &mut idxs,
                base_v,
            );
            vox_loaded_count += 1;
        } else {
            let orange = [0.92, 0.42, 0.14];
            let cream = [0.96, 0.92, 0.86];
            let dark = [0.16, 0.13, 0.12];
            // Gövde + krem göğüs
            add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.0, 0.145, 0.28, 0.22, 0.48, 0.0, 0.0, -6.0, -6.0, orange, 1.0);
            add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.22, 0.115, 0.08, 0.22, 0.42, 0.0, 0.0, -6.0, -6.0, cream, 0.0);
            // Kafa + sivri burun + gözler + dik kulaklar
            add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.34, 0.125, 0.13, 0.34, 0.56, 0.0, 0.0, -6.0, -6.0, orange, 1.0);
            add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.49, 0.062, 0.075, 0.35, 0.45, 0.0, 0.0, -6.0, -6.0, cream, 0.0);
            add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.56, 0.032, 0.025, 0.40, 0.45, 0.0, 0.0, -6.0, -6.0, dark, 0.0);
            add_voxel_box(&mut verts, &mut idxs, base_v, 0.12, 0.41, 0.015, 0.026, 0.45, 0.49, 0.0, 0.0, -6.0, -6.0, dark, 0.0);
            add_voxel_box(&mut verts, &mut idxs, base_v, -0.12, 0.41, 0.015, 0.026, 0.45, 0.49, 0.0, 0.0, -6.0, -6.0, dark, 0.0);
            add_voxel_box(&mut verts, &mut idxs, base_v, 0.08, 0.31, 0.035, 0.035, 0.56, 0.67, 0.0, 0.0, -6.0, -6.0, dark, 0.0);
            add_voxel_box(&mut verts, &mut idxs, base_v, -0.08, 0.31, 0.035, 0.035, 0.56, 0.67, 0.0, 0.0, -6.0, -6.0, dark, 0.0);
            // Gür kuyruk + beyaz uç (wind = 0.5 -> yatay kuyruk sallama)
            add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, -0.38, 0.075, 0.16, 0.28, 0.42, 0.5, 0.5, -6.0, -6.0, orange, 1.0);
            add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, -0.56, 0.068, 0.085, 0.30, 0.42, 0.5, 0.5, -6.0, -6.0, cream, 0.0);
            // 4 bacak (çapraz faz: wind = 1.0 ve -1.0)
            add_voxel_box(&mut verts, &mut idxs, base_v, 0.09, 0.18, 0.042, 0.042, 0.0, 0.24, 1.0, 1.0, -6.0, -6.0, dark, 0.0);
            add_voxel_box(&mut verts, &mut idxs, base_v, -0.09, -0.18, 0.042, 0.042, 0.0, 0.24, 1.0, 1.0, -6.0, -6.0, dark, 0.0);
            add_voxel_box(&mut verts, &mut idxs, base_v, -0.09, 0.18, 0.042, 0.042, 0.0, 0.24, -1.0, -1.0, -6.0, -6.0, dark, 0.0);
            add_voxel_box(&mut verts, &mut idxs, base_v, 0.09, -0.18, 0.042, 0.042, 0.0, 0.24, -1.0, -1.0, -6.0, -6.0, dark, 0.0);
        }
        finish_species(SPECIES_FOX, vs, is, &idxs);
    }

    // 54: 3B MİKRO-VOKSEL ÖRDEK (`SPECIES_DUCK`, norm_ao.w = -7.0 -> su üstü süzülme)
    {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        let body = [0.76, 0.68, 0.58];
        let wing = [0.46, 0.38, 0.32];
        let head = [0.12, 0.48, 0.28];
        let bill = [0.96, 0.72, 0.14];
        let eye = [0.08, 0.08, 0.08];
        // Gövde + yan kanatlar + kuyruk
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.0, 0.135, 0.21, -0.02, 0.16, 0.0, 0.0, -7.0, -7.0, body, 1.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.14, -0.02, 0.028, 0.14, 0.03, 0.15, 0.5, 0.5, -7.0, -7.0, wing, 0.4);
        add_voxel_box(&mut verts, &mut idxs, base_v, -0.14, -0.02, 0.028, 0.14, 0.03, 0.15, 0.5, 0.5, -7.0, -7.0, wing, 0.4);
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, -0.23, 0.065, 0.065, 0.09, 0.19, 0.5, 0.5, -7.0, -7.0, wing, 0.4);
        // Zümrüt baş & boyun + sarı gaga + gözler
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.16, 0.072, 0.072, 0.15, 0.27, 0.0, 0.0, -7.0, -7.0, head, 0.3);
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.19, 0.082, 0.090, 0.24, 0.36, 0.0, 0.0, -7.0, -7.0, head, 0.3);
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.31, 0.055, 0.068, 0.25, 0.30, 0.0, 0.0, -7.0, -7.0, bill, 0.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.08, 0.23, 0.014, 0.022, 0.29, 0.33, 0.0, 0.0, -7.0, -7.0, eye, 0.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, -0.08, 0.23, 0.014, 0.022, 0.29, 0.33, 0.0, 0.0, -7.0, -7.0, eye, 0.0);
        finish_species(SPECIES_DUCK, vs, is, &idxs);
    }

    // 55: 3B MİKRO-VOKSEL GEYİK (`SPECIES_DEER`, norm_ao.w = -6.0 -> 4 bacaklı yürüyüş)
    {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        let coat = [0.68, 0.44, 0.26];
        let cream = [0.92, 0.86, 0.76];
        let antler = [0.82, 0.76, 0.64];
        let dark = [0.14, 0.11, 0.10];
        // Gövde + açık renk karın & kuyruk
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.0, 0.19, 0.44, 0.56, 0.94, 0.0, 0.0, -6.0, -6.0, coat, 1.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, -0.46, 0.07, 0.07, 0.74, 0.90, 0.5, 0.5, -6.0, -6.0, cream, 0.0);
        // Boyun + kafa + burun + gözler
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.36, 0.105, 0.125, 0.86, 1.24, 0.0, 0.0, -6.0, -6.0, coat, 1.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.48, 0.115, 0.165, 1.12, 1.34, 0.0, 0.0, -6.0, -6.0, coat, 1.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.65, 0.06, 0.05, 1.15, 1.24, 0.0, 0.0, -6.0, -6.0, dark, 0.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.115, 0.53, 0.015, 0.03, 1.22, 1.27, 0.0, 0.0, -6.0, -6.0, dark, 0.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, -0.115, 0.53, 0.015, 0.03, 1.22, 1.27, 0.0, 0.0, -6.0, -6.0, dark, 0.0);
        // Dallanan mikro-voksel boynuzlar
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.09, 0.42, 0.025, 0.025, 1.34, 1.62, 0.0, 0.0, -6.0, -6.0, antler, 0.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, -0.09, 0.42, 0.025, 0.025, 1.34, 1.62, 0.0, 0.0, -6.0, -6.0, antler, 0.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.17, 0.45, 0.075, 0.022, 1.48, 1.54, 0.0, 0.0, -6.0, -6.0, antler, 0.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, -0.17, 0.45, 0.075, 0.022, 1.48, 1.54, 0.0, 0.0, -6.0, -6.0, antler, 0.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.22, 0.45, 0.022, 0.022, 1.54, 1.72, 0.0, 0.0, -6.0, -6.0, antler, 0.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, -0.22, 0.45, 0.022, 0.022, 1.54, 1.72, 0.0, 0.0, -6.0, -6.0, antler, 0.0);
        // 4 ince bacak (çapraz faz)
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.12, 0.28, 0.048, 0.048, 0.0, 0.58, 1.0, 1.0, -6.0, -6.0, coat, 1.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, -0.12, -0.28, 0.048, 0.048, 0.0, 0.58, 1.0, 1.0, -6.0, -6.0, coat, 1.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, -0.12, 0.28, 0.048, 0.048, 0.0, 0.58, -1.0, -1.0, -6.0, -6.0, coat, 1.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.12, -0.28, 0.048, 0.048, 0.0, 0.58, -1.0, -1.0, -6.0, -6.0, coat, 1.0);
        finish_species(SPECIES_DEER, vs, is, &idxs);
    }

    // 56: SU ÜSTÜ NİLÜFER + LOTUS ÇİÇEĞİ (`SPECIES_LILYPAD`)
    {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        let pad = [0.20, 0.56, 0.24];
        let pad_rim = [0.28, 0.66, 0.30];
        let petal = [1.0, 0.96, 0.98];
        let core = [0.98, 0.82, 0.22];
        // Geniş nilüfer yaprağı (su yüzeyi hizasında)
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.0, 0.26, 0.26, 0.0, 0.032, 0.0, 0.0, 0.85, 0.96, pad, 2.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, -0.04, 0.04, 0.18, 0.18, 0.025, 0.045, 0.0, 0.0, 0.88, 0.98, pad_rim, 2.0);
        // Ortada renkli lotus çiçeği (inst_rot_color.yzw ile pembe/beyaz/lila tonlanır)
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.0, 0.095, 0.095, 0.045, 0.115, 0.0, 0.0, 0.92, 1.0, petal, 1.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.0, 0.045, 0.045, 0.115, 0.155, 0.0, 0.0, 0.95, 1.0, core, 0.0);
        finish_species(SPECIES_LILYPAD, vs, is, &idxs);
    }

    // 57: RENKLİ YÜKSEK ÇİÇEK DEMETİ — LALE / LAVANTA / AYÇİÇEĞİ (`SPECIES_TULIP_CLUSTER`)
    {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        let stem = [0.22, 0.54, 0.20];
        let bloom = [1.0, 1.0, 1.0];
        let center = [0.98, 0.86, 0.24];
        let offsets = [(0.0f32, 0.0f32, 0.36f32), (0.11, 0.08, 0.29), (-0.10, -0.07, 0.32)];
        for (ox, oz, h) in offsets {
            add_voxel_box(&mut verts, &mut idxs, base_v, ox, oz, 0.022, 0.022, 0.0, h, 0.0, 0.45, 0.65, 0.92, stem, 2.0);
            add_voxel_box(&mut verts, &mut idxs, base_v, ox, oz, 0.068, 0.068, h - 0.02, h + 0.11, 0.45, 0.55, 0.92, 1.0, bloom, 1.0);
            add_voxel_box(&mut verts, &mut idxs, base_v, ox, oz, 0.032, 0.032, h + 0.10, h + 0.135, 0.55, 0.58, 0.96, 1.0, center, 0.0);
        }
        finish_species(SPECIES_TULIP_CLUSTER, vs, is, &idxs);
    }

    // 58: 1. ŞAHIS MİKRO-VOKSEL SAĞ ÖN KOL + EL (`SPECIES_VM_HAND`, +Z ileri bakar, kök bilekte)
    {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        let skin = [0.89, 0.71, 0.56];
        let skin_shade = [0.78, 0.59, 0.45];
        let skin_hi = [0.94, 0.77, 0.63];
        let sleeve = [0.20, 0.34, 0.49];
        let sleeve_hi = [0.27, 0.43, 0.59];
        let cuff = [0.14, 0.24, 0.36];
        let bracer = [0.42, 0.26, 0.14];
        let buckle = [0.78, 0.64, 0.32];
        // Katmanlı gömlek kolu & dikişli manşet (+X = sağ elin iç/sol tarafı, sağ-elli baz [-R, +U, +F])
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, -0.14, 0.098, 0.15, -0.098, 0.098, 0.0, 0.0, 0.90, 0.96, sleeve, 0.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.04, -0.14, 0.045, 0.145, 0.075, 0.104, 0.0, 0.0, 0.94, 0.99, sleeve_hi, 0.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.015, 0.105, 0.032, -0.105, 0.105, 0.0, 0.0, 0.92, 0.98, cuff, 0.0);
        // Deri bileklik & pirinç toka
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.075, 0.088, 0.034, -0.088, 0.088, 0.0, 0.0, 0.92, 0.98, bracer, 0.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.085, 0.075, 0.012, 0.018, -0.022, 0.022, 0.0, 0.0, 0.96, 1.0, buckle, 0.0);
        // Önkol (üst tonlu + alt gölgeli kas kütlesi)
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.21, 0.080, 0.115, -0.040, 0.082, 0.0, 0.0, 0.94, 1.0, skin, 0.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.20, 0.078, 0.115, -0.082, -0.038, 0.0, 0.0, 0.90, 0.95, skin_shade, 0.0);
        // Avuç içi & eklem sırtı
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.365, 0.088, 0.068, -0.072, 0.078, 0.0, 0.0, 0.95, 1.0, skin_hi, 0.0);
        // 4 katmanlı parmak boğumu (kavrama pozu için öne + hafif içe kıvrık)
        for fi in 0..4 {
            let fy = 0.056 - (fi as f32) * 0.038;
            let fz = 0.445 - (fi as f32) * 0.005;
            add_voxel_box(&mut verts, &mut idxs, base_v, 0.01, fz, 0.068, 0.028, fy - 0.016, fy + 0.016, 0.0, 0.0, 0.94, 1.0, skin, 0.0);
            add_voxel_box(&mut verts, &mut idxs, base_v, 0.062, fz - 0.015, 0.022, 0.022, fy - 0.014, fy + 0.014, 0.0, 0.0, 0.91, 0.96, skin_shade, 0.0);
        }
        // Belirgin başparmak + tırnak
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.090, 0.355, 0.030, 0.052, 0.028, 0.095, 0.0, 0.0, 0.95, 1.0, skin_hi, 0.0);
        add_voxel_box(&mut verts, &mut idxs, base_v, 0.092, 0.398, 0.024, 0.018, 0.068, 0.098, 0.0, 0.0, 0.96, 1.0, skin_shade, 0.0);
        finish_species(SPECIES_VM_HAND, vs, is, &idxs);
    }

    // 59: 3B MİKRO-VOKSEL BALTA (`SPECIES_VM_AXE`: `assets/sprites/axe.png` > `axe.vox` > yordamsal)
    {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        if let Some(sp) = try_load_sprite("axe.png") {
            let ps = (0.72 / sp.height.max(1) as f32).clamp(0.015, 0.055);
            mesh_sprite_to_flora(
                &sp,
                SpriteExtrudeConfig {
                    pixel_size: ps,
                    thickness: ps,
                    ..SpriteExtrudeConfig::default()
                },
                &mut verts,
                &mut idxs,
                base_v,
            );
            sprite_loaded_count += 1;
        } else if let Some(vox) = try_load_vox("axe.vox") {
            mesh_vox_to_flora(
                &vox,
                VoxMeshConfig {
                    voxel_size: 0.040,
                    ..VoxMeshConfig::default()
                },
                &mut verts,
                &mut idxs,
                base_v,
            );
            vox_loaded_count += 1;
        } else {
            let handle = [0.58, 0.37, 0.18];
            let handle_hi = [0.68, 0.45, 0.24];
            let leather = [0.28, 0.17, 0.10];
            let binding = [0.38, 0.34, 0.30];
            let head_back = [0.76, 0.76, 0.80];
            let head_mid = [0.92, 0.92, 0.94];
            let head_edge = [1.00, 1.00, 1.00];
            add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.0, 0.036, 0.042, 0.02, 0.68, 0.0, 0.0, 0.92, 0.98, handle, 0.0);
            add_voxel_box(&mut verts, &mut idxs, base_v, 0.012, 0.014, 0.024, 0.024, 0.22, 0.56, 0.0, 0.0, 0.95, 1.0, handle_hi, 0.0);
            add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, -0.01, 0.048, 0.054, -0.03, 0.05, 0.0, 0.0, 0.91, 0.96, leather, 0.0);
            for g in 0..3 {
                let gy = 0.07 + g as f32 * 0.065;
                add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.0, 0.043, 0.048, gy, gy + 0.038, 0.0, 0.0, 0.92, 0.97, leather, 0.0);
            }
            add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.0, 0.052, 0.056, 0.50, 0.69, 0.0, 0.0, 0.93, 0.99, binding, 0.0);
            add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, -0.075, 0.044, 0.042, 0.54, 0.67, 0.0, 0.0, 0.92, 0.98, head_back, 1.0);
            add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.065, 0.052, 0.075, 0.50, 0.69, 0.0, 0.0, 0.94, 1.0, head_mid, 1.0);
            add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.145, 0.038, 0.058, 0.45, 0.72, 0.0, 0.0, 0.95, 1.0, head_mid, 1.0);
            add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.205, 0.024, 0.042, 0.41, 0.74, 0.0, 0.0, 0.96, 1.0, head_edge, 1.0);
            add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.245, 0.012, 0.028, 0.39, 0.73, 0.0, 0.0, 0.98, 1.0, head_edge, 1.0);
        }
        finish_species(SPECIES_VM_AXE, vs, is, &idxs);
    }

    // 60: 3B MİKRO-VOKSEL KAZMA (`SPECIES_VM_PICKAXE`: `assets/sprites/pickaxe.png` > `pickaxe.vox` > yordamsal)
    {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        if let Some(sp) = try_load_sprite("pickaxe.png") {
            let ps = (0.72 / sp.height.max(1) as f32).clamp(0.015, 0.055);
            mesh_sprite_to_flora(
                &sp,
                SpriteExtrudeConfig {
                    pixel_size: ps,
                    thickness: ps,
                    ..SpriteExtrudeConfig::default()
                },
                &mut verts,
                &mut idxs,
                base_v,
            );
            sprite_loaded_count += 1;
        } else if let Some(vox) = try_load_vox("pickaxe.vox") {
            mesh_vox_to_flora(
                &vox,
                VoxMeshConfig {
                    voxel_size: 0.040,
                    ..VoxMeshConfig::default()
                },
                &mut verts,
                &mut idxs,
                base_v,
            );
            vox_loaded_count += 1;
        } else {
            let handle = [0.58, 0.37, 0.18];
            let handle_hi = [0.68, 0.45, 0.24];
            let leather = [0.28, 0.17, 0.10];
            let binding = [0.38, 0.34, 0.30];
            let head_mid = [0.91, 0.91, 0.94];
            let head_tip = [1.00, 1.00, 1.00];
            add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.0, 0.036, 0.040, 0.02, 0.68, 0.0, 0.0, 0.92, 0.98, handle, 0.0);
            add_voxel_box(&mut verts, &mut idxs, base_v, 0.012, 0.012, 0.022, 0.022, 0.24, 0.56, 0.0, 0.0, 0.95, 1.0, handle_hi, 0.0);
            add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.0, 0.046, 0.050, -0.02, 0.05, 0.0, 0.0, 0.91, 0.96, leather, 0.0);
            for g in 0..3 {
                let gy = 0.07 + g as f32 * 0.065;
                add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.0, 0.042, 0.046, gy, gy + 0.036, 0.0, 0.0, 0.92, 0.97, leather, 0.0);
            }
            add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.0, 0.056, 0.062, 0.54, 0.69, 0.0, 0.0, 0.93, 0.99, binding, 0.0);
            add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.0, 0.052, 0.080, 0.58, 0.71, 0.0, 0.0, 0.94, 1.0, head_mid, 1.0);
            for sgn in [1.0f32, -1.0f32] {
                add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, sgn * 0.125, 0.042, 0.058, 0.56, 0.68, 0.0, 0.0, 0.94, 1.0, head_mid, 1.0);
                add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, sgn * 0.215, 0.030, 0.050, 0.50, 0.62, 0.0, 0.0, 0.95, 1.0, head_mid, 1.0);
                add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, sgn * 0.285, 0.020, 0.038, 0.44, 0.55, 0.0, 0.0, 0.96, 1.0, head_tip, 1.0);
                add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, sgn * 0.340, 0.012, 0.024, 0.38, 0.47, 0.0, 0.0, 0.98, 1.0, head_tip, 1.0);
            }
        }
        finish_species(SPECIES_VM_PICKAXE, vs, is, &idxs);
    }

    // 61: 3B MİKRO-VOKSEL ÇUBUK (`SPECIES_VM_STICK`: `assets/sprites/stick.png` veya yordamsal dal)
    {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        if let Some(sp) = try_load_sprite("stick.png") {
            let ps = (0.68 / sp.height.max(1) as f32).clamp(0.015, 0.055);
            mesh_sprite_to_flora(
                &sp,
                SpriteExtrudeConfig {
                    pixel_size: ps,
                    thickness: ps,
                    ..SpriteExtrudeConfig::default()
                },
                &mut verts,
                &mut idxs,
                base_v,
            );
            sprite_loaded_count += 1;
        } else {
            let wood_lo = [0.56, 0.36, 0.18];
            let wood_hi = [0.64, 0.43, 0.22];
            let knot = [0.40, 0.25, 0.13];
            add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.0, 0.032, 0.032, 0.0, 0.36, 0.0, 0.0, 0.92, 0.98, wood_lo, 0.0);
            add_voxel_box(&mut verts, &mut idxs, base_v, 0.012, 0.008, 0.028, 0.028, 0.34, 0.68, 0.0, 0.0, 0.94, 1.0, wood_hi, 0.0);
            add_voxel_box(&mut verts, &mut idxs, base_v, -0.032, 0.0, 0.018, 0.018, 0.42, 0.48, 0.0, 0.0, 0.93, 0.98, knot, 0.0);
        }
        finish_species(SPECIES_VM_STICK, vs, is, &idxs);
    }

    // 62: 3B MİKRO-VOKSEL KÜTÜK (`SPECIES_VM_LOG`: `log.vox` veya yordamsal yedek)
    {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        if let Some(vox) = try_load_vox("log.vox") {
            mesh_vox_to_flora(
                &vox,
                VoxMeshConfig {
                    voxel_size: 0.06,
                    ..VoxMeshConfig::default()
                },
                &mut verts,
                &mut idxs,
                base_v,
            );
            vox_loaded_count += 1;
        } else {
            let bark = [0.36, 0.23, 0.13];
            let bark_dark = [0.28, 0.17, 0.10];
            let ring_cream = [0.84, 0.68, 0.44];
            let ring_mid = [0.66, 0.48, 0.26];
            let ring_core = [0.88, 0.74, 0.50];
            add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.0, 0.30, 0.30, 0.04, 0.80, 0.0, 0.0, 0.92, 0.98, bark, 0.0);
            add_voxel_box(&mut verts, &mut idxs, base_v, 0.30, 0.0, 0.035, 0.18, 0.04, 0.80, 0.0, 0.0, 0.92, 0.97, bark_dark, 0.0);
            add_voxel_box(&mut verts, &mut idxs, base_v, -0.30, 0.0, 0.035, 0.18, 0.04, 0.80, 0.0, 0.0, 0.92, 0.97, bark_dark, 0.0);
            add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.30, 0.18, 0.035, 0.04, 0.80, 0.0, 0.0, 0.92, 0.97, bark_dark, 0.0);
            add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, -0.30, 0.18, 0.035, 0.04, 0.80, 0.0, 0.0, 0.92, 0.97, bark_dark, 0.0);
            add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.0, 0.25, 0.25, 0.79, 0.84, 0.0, 0.0, 0.95, 1.0, ring_cream, 0.0);
            add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.0, 0.14, 0.14, 0.835, 0.855, 0.0, 0.0, 0.96, 1.0, ring_mid, 0.0);
            add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.0, 0.06, 0.06, 0.85, 0.865, 0.0, 0.0, 0.98, 1.0, ring_core, 0.0);
            add_voxel_box(&mut verts, &mut idxs, base_v, 0.0, 0.0, 0.25, 0.25, 0.0, 0.05, 0.0, 0.0, 0.92, 0.98, ring_cream, 0.0);
        }
        finish_species(SPECIES_VM_LOG, vs, is, &idxs);
    }

    // 63: 3B KIRMA PARÇACIĞI / MİNİ DÜŞEN BLOK KÜPÜ (`SPECIES_PARTICLE_CUBE`: merkezli 0.14m küp, tint_mask=1.0)
    {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        add_voxel_box(
            &mut verts,
            &mut idxs,
            base_v,
            0.0,
            0.0,
            0.07,
            0.07,
            -0.07,
            0.07,
            0.0,
            0.0,
            0.92,
            1.0,
            [1.0, 1.0, 1.0],
            1.0,
        );
        finish_species(SPECIES_PARTICLE_CUBE, vs, is, &idxs);
    }

    // 64..67: 2B Piksel Sprite -> 3B Kabartmalı (Extruded) Eşyalar (`assets/sprites/<ad>.png` veya yerleşik 16x16)
    let sprite_items: [(usize, &str, fn() -> SpriteImage); 4] = [
        (SPECIES_VM_RAW_MEAT, "raw_meat.png", builtin_raw_meat_sprite),
        (SPECIES_VM_COOKED_MEAT, "cooked_meat.png", builtin_cooked_meat_sprite),
        (SPECIES_VM_IRON_ORE, "iron_ore.png", builtin_iron_ore_sprite),
        (SPECIES_VM_IRON_INGOT, "iron_ingot.png", builtin_iron_ingot_sprite),
    ];
    for (sp_id, fname, fallback_fn) in sprite_items {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        let img = if let Some(loaded) = try_load_sprite(fname) {
            sprite_loaded_count += 1;
            loaded
        } else {
            fallback_fn()
        };
        let ps = (0.58 / img.height.max(1) as f32).clamp(0.015, 0.050);
        mesh_sprite_to_flora(
            &img,
            SpriteExtrudeConfig {
                pixel_size: ps,
                thickness: ps * 1.15,
                ..SpriteExtrudeConfig::default()
            },
            &mut verts,
            &mut idxs,
            base_v,
        );
        finish_species(sp_id, vs, is, &idxs);
    }

    if vox_loaded_count > 0 {
        println!("[Mirugeng] {} adet .vox modeli yuklendi (assets/models/)", vox_loaded_count);
    }
    if sprite_loaded_count > 0 {
        println!(
            "[Mirugeng] {} adet 2B->3B kabartmali sprite yuklendi (assets/sprites/)",
            sprite_loaded_count
        );
    }

    (verts, idxs, ranges)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_flora_atlas_species_layout_for_10_trees() {
        assert_eq!(TREE_KIND_COUNT, 10);
        assert_eq!(TREE_ATLAS_SLOTS, 30);
        assert_eq!(SPECIES_PROP_BASE, 45);
        assert_eq!(PROP_SPECIES_COUNT, 14);
        assert_eq!(SPECIES_OBJ_BASE, 59);
        assert_eq!(SPECIES_CREATURE_BASE, 65);
        assert_eq!(SPECIES_VM_BASE, 72);
        assert_eq!(FLORA_SPECIES_COUNT, 82);
    }

    #[test]
    fn test_flora_atlas_loads_starter_vox_models() {
        let (_verts, _idxs, ranges) = build_flora_mesh_atlas();
        for sp in [
            SPECIES_OBJ_LAMP,
            SPECIES_RABBIT,
            SPECIES_FOX,
            SPECIES_VM_AXE,
            SPECIES_VM_PICKAXE,
            SPECIES_VM_LOG,
            SPECIES_VM_RAW_MEAT,
            SPECIES_VM_COOKED_MEAT,
            SPECIES_VM_IRON_ORE,
            SPECIES_VM_IRON_INGOT,
        ] {
            assert!(
                ranges[sp].index_count > 0,
                "tur {sp} icin gecerli .vox mesh uretilmeli"
            );
        }
    }
}
