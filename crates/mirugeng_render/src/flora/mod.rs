//! Prosedürel 3B Bitki Örtüsü Mesh Atlası (GPU Instancing: Çimen, Çiçek, Çalı, Çam, Meşe, Yağmur Ormanı, Kaktüs, Kaya).

mod creatures_vm;
mod plants;
mod props_objects;
#[cfg(test)]
mod tests;

use bytemuck::{Pod, Zeroable};

use crate::sprite_extrude::{load_png_sprite, SpriteImage};
use crate::vox_loader::VoxModel;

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

pub(super) fn push_tri(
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
pub(super) fn add_voxel_box(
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

pub(super) fn try_load_vox(_filename: &str) -> Option<VoxModel> {
    // .vox dosya yüklemesi şimdilik kapalı (tüm varlıklar prosedürel)
    None
}

/// `assets/sprites/<filename>` 2B PNG piksel çizimini diskten arayıp yükler.
pub(super) fn try_load_sprite(filename: &str) -> Option<SpriteImage> {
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

pub(super) fn fox_limb_wind(_cidx: u8, x: f32, y: f32, z: f32) -> f32 {
    if y < 0.24 {
        let w = ((0.24 - y) / 0.24).clamp(0.0, 1.0);
        if (x > 0.0) == (z > 0.0) {
            w
        } else {
            -w
        }
    } else if z < -0.22 {
        let tw = ((-z - 0.22) / 0.30).clamp(0.0, 1.0);
        0.5 * tw
    } else {
        0.0
    }
}

pub(super) fn rabbit_limb_wind(_cidx: u8, _x: f32, y: f32, z: f32) -> f32 {
    if y >= 0.35 {
        ((y - 0.35) / 0.20).clamp(0.0, 1.0)
    } else if y < 0.12 && z > 0.04 {
        ((0.12 - y) / 0.12).clamp(0.0, 1.0)
    } else if y < 0.12 && z < -0.02 {
        -((0.12 - y) / 0.12).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// Gerçek 6.25 cm (`0.0625 m`) tam-sayı 3B voksel küp ızgarası:
/// - Her blok birebir `vox_m × vox_m × vox_m` tam küptür (kesirli/ezik prizma yok, ağaçlarla %100 aynı görsel dil).
/// - Komşu dolu bloklar arasındaki iç yüzler tamamen ayıklanır (sıfır iç üçgen).
/// - Her açık yüz için 3B komşuluk AO'su hesaplanır.
pub(super) struct VoxelPropGrid {
    cells: std::collections::HashMap<(i32, i32, i32), ([f32; 3], f32, f32)>,
}

impl VoxelPropGrid {
    pub(super) fn new() -> Self {
        Self {
            cells: std::collections::HashMap::with_capacity(256),
        }
    }

    #[inline]
    pub(super) fn set(&mut self, x: i32, y: i32, z: i32, col: [f32; 3], tint_mask: f32, wind: f32) {
        self.cells.insert((x, y, z), (col, tint_mask, wind));
    }

    #[inline]
    pub(super) fn contains(&self, x: i32, y: i32, z: i32) -> bool {
        self.cells.contains_key(&(x, y, z))
    }

    pub(super) fn emit(
        &self,
        verts: &mut Vec<FloraVertex>,
        idxs: &mut Vec<u32>,
        base_v: u32,
        vox_m: f32,
    ) {
        const FACES: [([i32; 3], [f32; 3], [[f32; 3]; 4]); 6] = [
            // +X
            (
                [1, 0, 0],
                [1.0, 0.0, 0.0],
                [
                    [1.0, 0.0, 1.0],
                    [1.0, 0.0, 0.0],
                    [1.0, 1.0, 0.0],
                    [1.0, 1.0, 1.0],
                ],
            ),
            // -X
            (
                [-1, 0, 0],
                [-1.0, 0.0, 0.0],
                [
                    [0.0, 0.0, 0.0],
                    [0.0, 0.0, 1.0],
                    [0.0, 1.0, 1.0],
                    [0.0, 1.0, 0.0],
                ],
            ),
            // +Y
            (
                [0, 1, 0],
                [0.0, 1.0, 0.0],
                [
                    [0.0, 1.0, 1.0],
                    [1.0, 1.0, 1.0],
                    [1.0, 1.0, 0.0],
                    [0.0, 1.0, 0.0],
                ],
            ),
            // -Y
            (
                [0, -1, 0],
                [0.0, -1.0, 0.0],
                [
                    [0.0, 0.0, 0.0],
                    [1.0, 0.0, 0.0],
                    [1.0, 0.0, 1.0],
                    [0.0, 0.0, 1.0],
                ],
            ),
            // +Z
            (
                [0, 0, 1],
                [0.0, 0.0, 1.0],
                [
                    [0.0, 0.0, 1.0],
                    [1.0, 0.0, 1.0],
                    [1.0, 1.0, 1.0],
                    [0.0, 1.0, 1.0],
                ],
            ),
            // -Z
            (
                [0, 0, -1],
                [0.0, 0.0, -1.0],
                [
                    [1.0, 0.0, 0.0],
                    [0.0, 0.0, 0.0],
                    [0.0, 1.0, 0.0],
                    [1.0, 1.0, 0.0],
                ],
            ),
        ];

        // Deterministik köşe/yüz sırası
        let mut keys: Vec<(i32, i32, i32)> = self.cells.keys().copied().collect();
        keys.sort_unstable();
        let mut min_y = i32::MAX;
        let mut max_y = i32::MIN;
        for &(_, y, _) in &keys {
            min_y = min_y.min(y);
            max_y = max_y.max(y);
        }
        let y_span = (max_y - min_y + 1).max(1) as f32;

        for (x, y, z) in keys {
            let (col, tint_mask, wind) = self.cells[&(x, y, z)];
            let h_t = ((y - min_y) as f32 / y_span).clamp(0.0, 1.0);

            for &(dir, norm, corners) in &FACES {
                let nx = x + dir[0];
                let ny = y + dir[1];
                let nz = z + dir[2];
                if self.contains(nx, ny, nz) {
                    continue;
                }
                // 3B komşuluk AO: bu açık yüzün dışındaki düzlemde kaç komşu küp ışığı kapatıyor
                let mut occ = 0u32;
                if dir[1] == 0 {
                    // Yan yüz: üst-dış ve yan-dış komşular
                    if self.contains(nx, ny + 1, nz) {
                        occ += 2;
                    }
                    if dir[0] != 0 {
                        if self.contains(nx, ny, nz + 1) { occ += 1; }
                        if self.contains(nx, ny, nz - 1) { occ += 1; }
                    } else {
                        if self.contains(nx + 1, ny, nz) { occ += 1; }
                        if self.contains(nx - 1, ny, nz) { occ += 1; }
                    }
                } else if dir[1] > 0 {
                    // Üst yüz: üst düzlemdeki 4 yan komşu
                    if self.contains(x + 1, y + 1, z) { occ += 1; }
                    if self.contains(x - 1, y + 1, z) { occ += 1; }
                    if self.contains(x, y + 1, z + 1) { occ += 1; }
                    if self.contains(x, y + 1, z - 1) { occ += 1; }
                } else {
                    occ = 3; // Alt yüz doğal olarak koyu
                }
                let face_ao = (0.54 + h_t * 0.42 - occ as f32 * 0.085).clamp(0.32, 1.0);
                let v0 = (verts.len() as u32) - base_v;
                for c in corners {
                    let px = (x as f32 + c[0]) * vox_m;
                    let py = (y as f32 + c[1]) * vox_m;
                    let pz = (z as f32 + c[2]) * vox_m;
                    let w_vert = if c[1] > 0.5 { wind } else { (wind * 0.72).max(0.0) };
                    let ao_vert = (face_ao * if c[1] > 0.5 { 1.0 } else { 0.88 }).clamp(0.30, 1.0);
                    verts.push(FloraVertex {
                        pos_wind: [px, py, pz, w_vert],
                        norm_ao: [norm[0], norm[1], norm[2], ao_vert],
                        color_tint: [col[0], col[1], col[2], tint_mask],
                    });
                }
                idxs.extend_from_slice(&[v0, v0 + 1, v0 + 2, v0, v0 + 2, v0 + 3]);
            }
        }
    }
}

/// 8 biyom bitki/ağaç/kaya türünü tek statik GPU Vertex+Index atlasında üretir.
#[inline]
pub(super) fn finish_species(
    ranges: &mut [FloraMeshRange],
    sp: usize,
    v_start: usize,
    i_start: usize,
    idxs: &[u32],
) {
    ranges[sp] = FloraMeshRange {
        index_offset: i_start as u32,
        index_count: (idxs.len() - i_start) as u32,
        vertex_offset: v_start as i32,
    };
}

/// 8 biyom bitki/ağaç/kaya türünü tek statik GPU Vertex+Index atlasında üretir (diskten yalnızca 1 kez okunur).
pub fn build_flora_mesh_atlas() -> (Vec<FloraVertex>, Vec<u32>, [FloraMeshRange; FLORA_SPECIES_COUNT]) {
    use std::sync::OnceLock;
    static CACHED_ATLAS: OnceLock<(Vec<FloraVertex>, Vec<u32>, [FloraMeshRange; FLORA_SPECIES_COUNT])> =
        OnceLock::new();
    let cached = CACHED_ATLAS.get_or_init(|| {
        let mut verts = Vec::with_capacity(4096);
        let mut idxs = Vec::with_capacity(8192);
        let mut ranges = [FloraMeshRange::default(); FLORA_SPECIES_COUNT];
        let mut vox_loaded_count = 0usize;
        let mut sprite_loaded_count = 0usize;

        plants::append_plants_and_trees(&mut verts, &mut idxs, &mut ranges);
        props_objects::append_props_and_objects(&mut verts, &mut idxs, &mut ranges, &mut vox_loaded_count);
        creatures_vm::append_creatures_and_viewmodel(
            &mut verts,
            &mut idxs,
            &mut ranges,
            &mut vox_loaded_count,
            &mut sprite_loaded_count,
        );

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
    });
    cached.clone()
}

