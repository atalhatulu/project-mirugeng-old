//! Space Colonization (Uzay Kolonizasyonu) + Pipe Model (Da Vinci kalınlık) + Lokal Rasterizasyon
//! tabanlı 12.5 cm mikro-voksel prosedürel ağaç üreteci (GORSEL_DIL.md uyumlu).
//!
//! 10 benzersiz ada ağacı varyasyonu × 3 LOD (`12.5 cm / 30 cm / 65 cm` = 30 atlas slotu):
//! - 0..2: 3 benzersiz Meşe (yüksek kıvrımlı koyu gövde, dolgun zeytin-orman kümeleri)
//! - 3..5: 3 benzersiz Çam (yüksek ladin/çam, soğuk derin çam yeşili katmanlar)
//! - 6..7: 2 benzersiz Huş (krem-beyaz benekli gövde, aydınlık bahar yeşili taç)
//! - 8..9: 2 benzersiz Söğüt (kalın eğimli gövde, göl/dere kenarı sarkan yaprak perdeleri)
//!
//! Özellikler:
//! - Her dal/yaprak kümesi yalnızca kendi lokal AABB kutusuna rasterize edilir (10 tür × 3 LOD < 250 ms).
//! - 2 geçişli kopuk küp temizliği (isolated-voxel pruning): havada asılı tekil yaprak kırıntısı 0!
//! - Uzak LOD 2'de (65 cm) yapraklar gövdeye önceliklidir: kahverengi kütük kule 0!

use glam::Vec3;
use mirugeng_render::flora::{FloraMeshRange, FloraVertex, TREE_ATLAS_SLOTS, TREE_LOD_COUNT};

pub const SPACE_TREE_VARIANTS: usize = 10;
const LOD_VOXEL_M: [f32; TREE_LOD_COUNT] = [0.0625, 0.1875, 0.625];

/// Ağaç varyasyonunun ölçekli taç başlangıç yüksekliği (m); alt gövde kesim hedefidir.
pub(crate) fn tree_crown_start_y(variant_idx: usize, scale: f32) -> f32 {
    let sc = scale.clamp(0.5, 1.8);
    let crown_y0 = match variant_idx {
        0 => 3.0f32,
        1 => 3.4,
        2 => 2.8,
        3 => 3.6,
        4 => 4.0,
        5 => 3.1,
        6 => 3.2,
        7 => 3.2,
        8 => 4.2,
        _ => 3.6,
    };
    (crown_y0 + 0.8) * sc
}

/// Ağaç varyasyonunun ölçekli gövde çarpışma silindiri: `(yarıçap_m, yükseklik_m)`.
pub(crate) fn tree_collider_dims(variant_idx: usize, scale: f32) -> (f32, f32) {
    let sc = scale.clamp(0.5, 1.8);
    let (tree_h, trunk_base_r) = match variant_idx {
        0 => (15.8f32, 0.28f32),
        1 => (18.0, 0.31),
        2 => (14.2, 0.25),
        3 => (16.6, 0.29),
        4 => (18.8, 0.33),
        5 => (15.0, 0.26),
        6 => (16.4, 0.27),
        7 => (10.6, 0.27),
        8 => (20.4, 0.36),
        _ => (12.8, 0.42),
    };
    ((trunk_base_r * 1.30) * sc, tree_h * sc)
}

const VOX_AIR: u8 = 0;
const VOX_OAK_WOOD: u8 = 1;
const VOX_OAK_LEAF_A: u8 = 2;
const VOX_OAK_LEAF_B: u8 = 3;
const VOX_PINE_WOOD: u8 = 4;
const VOX_PINE_LEAF_A: u8 = 5;
const VOX_PINE_LEAF_B: u8 = 6;
const VOX_BIRCH_WOOD: u8 = 7;
const VOX_BIRCH_MARK: u8 = 8;
const VOX_BIRCH_LEAF_A: u8 = 9;
const VOX_BIRCH_LEAF_B: u8 = 10;
const VOX_WILLOW_WOOD: u8 = 11;
const VOX_WILLOW_LEAF_A: u8 = 12;
const VOX_WILLOW_LEAF_B: u8 = 13;

#[derive(Clone, Copy, PartialEq, Eq)]
enum TreeArchetype {
    Oak,
    Pine,
    Birch,
    Willow,
}

struct BranchNode {
    pos: Vec3,
    parent: Option<usize>,
    radius: f32,
    depth: u16,
}

struct LeafCluster {
    center: Vec3,
    rad: Vec3,
    alt_tone: bool,
    hang_len: f32,
}

struct SpaceTreeSkeleton {
    archetype: TreeArchetype,
    nodes: Vec<BranchNode>,
    /// İlk bu kadar düğüm merkezi kalın gövdeye aittir; kalanlar ince dallardır.
    trunk_node_count: usize,
    clusters: Vec<LeafCluster>,
    max_r: f32,
    max_y: f32,
}

pub struct SpaceTreeAtlas {
    pub vertices: Vec<FloraVertex>,
    pub indices: Vec<u32>,
    pub ranges: [FloraMeshRange; TREE_ATLAS_SLOTS],
}

#[inline]
fn next_u64(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

#[inline]
fn rng_f32(state: &mut u64) -> f32 {
    ((next_u64(state) >> 40) as f32) / 16_777_216.0
}

#[inline]
fn rng_range(state: &mut u64, lo: f32, hi: f32) -> f32 {
    lo + rng_f32(state) * (hi - lo)
}

#[inline]
fn hash3_f32(x: i32, y: i32, z: i32, seed: u64) -> f32 {
    let mut h = (x as i64 as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (y as i64 as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9)
        ^ (z as i64 as u64).wrapping_mul(0x94D0_49BB_1331_11EB)
        ^ seed;
    h = (h ^ (h >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h = (h ^ (h >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    (((h ^ (h >> 31)) >> 40) as f32) / 16_777_216.0
}

#[inline]
fn mat_srgb_and_flags(m: u8) -> ([f32; 3], bool) {
    // Soğuk Kuzey / Alp Ladini renk kartelası (4 düşük doygunluklu serin iğne yaprak tonu + soğuk kabuk)
    match m {
        VOX_OAK_WOOD => ([66.0 / 255.0, 56.0 / 255.0, 48.0 / 255.0], true),
        VOX_OAK_LEAF_A => ([40.0 / 255.0, 58.0 / 255.0, 50.0 / 255.0], false), // Derin Kuzey Çamı
        VOX_OAK_LEAF_B => ([54.0 / 255.0, 74.0 / 255.0, 62.0 / 255.0], false),
        VOX_PINE_WOOD => ([74.0 / 255.0, 62.0 / 255.0, 52.0 / 255.0], true),
        VOX_PINE_LEAF_A => ([46.0 / 255.0, 66.0 / 255.0, 54.0 / 255.0], false), // Serin Alp Ladini
        VOX_PINE_LEAF_B => ([62.0 / 255.0, 82.0 / 255.0, 68.0 / 255.0], false),
        VOX_BIRCH_WOOD => ([64.0 / 255.0, 58.0 / 255.0, 54.0 / 255.0], true),
        VOX_BIRCH_MARK => ([50.0 / 255.0, 46.0 / 255.0, 44.0 / 255.0], true),
        VOX_BIRCH_LEAF_A => ([44.0 / 255.0, 62.0 / 255.0, 66.0 / 255.0], false), // Buzul-Mavi Ladin
        VOX_BIRCH_LEAF_B => ([62.0 / 255.0, 82.0 / 255.0, 86.0 / 255.0], false),
        VOX_WILLOW_WOOD => ([58.0 / 255.0, 50.0 / 255.0, 44.0 / 255.0], true),
        VOX_WILLOW_LEAF_A => ([36.0 / 255.0, 52.0 / 255.0, 46.0 / 255.0], false), // Koyu Ardıç Ladini
        VOX_WILLOW_LEAF_B => ([50.0 / 255.0, 68.0 / 255.0, 58.0 / 255.0], false),
        _ => ([0.0; 3], true),
    }
}

/// Voxelbit ilhamlı 10 benzersiz prosedürel Alp Ladini / Çam ağacı iskeleti büyütür:
/// Uzun, ince, sivri tepeli konik siluet + aşağı süpüren doğal dal çelenkleri + katmanlı iğne yaprak öbekleri.
fn grow_space_colonization_tree(variant_idx: usize) -> SpaceTreeSkeleton {
    let archetype = match variant_idx {
        0..=2 => TreeArchetype::Oak,    // Derin Orman Ladini
        3..=5 => TreeArchetype::Pine,   // Sıcak Alp Çamı
        6..=7 => TreeArchetype::Birch,  // Mavi Ladin
        _ => TreeArchetype::Willow,     // Yaşlı Dev Ladin
    };
    let mut rng = 0xA1B2_C3D4_0000_0001u64
        .wrapping_add((variant_idx as u64 + 1).wrapping_mul(0xD1B5_4A32_D192_ED03));

    let is_dead_snag = variant_idx == 7 || variant_idx == 9;
    let is_charred_snag = variant_idx == 9;

    // 10 farklı boy, genişlik, etek başlangıcı ve eğim profili (7=kuru ölü ağaç, 9=yıldırım çarpmış yaşlı gövde)
    let (tree_h, crown_y0, base_r, trunk_base_r) = match variant_idx {
        0 => (15.8f32, 3.0f32, 2.25f32, 0.28f32),
        1 => (18.0, 3.4, 2.45, 0.31),
        2 => (14.2, 2.8, 2.05, 0.25),
        3 => (16.6, 3.6, 2.40, 0.29),
        4 => (18.8, 4.0, 2.55, 0.33),
        5 => (15.0, 3.1, 2.15, 0.26),
        6 => (16.4, 3.2, 2.10, 0.27),
        7 => (10.6, 3.2, 2.10, 0.27), // Kabuğu soyulmuş kuru ölü ağaç
        8 => (20.4, 4.2, 2.65, 0.36),
        _ => (12.8, 3.6, 2.50, 0.42), // Yıldırım çarpmış kömürleşmiş/kırık dev gövde
    };

    let mut nodes: Vec<BranchNode> = Vec::with_capacity(260);
    let mut clusters: Vec<LeafCluster> = Vec::with_capacity(180);

    // 1. Hafif organik eğimli merkezi ladin gövdesi (yüzey kökü 0 -> tree_h; derin gömülü kök yok!)
    let lean_ang = rng_range(&mut rng, 0.0, std::f32::consts::TAU);
    let lean_amp = if is_dead_snag {
        rng_range(&mut rng, 0.065, 0.125)
    } else {
        rng_range(&mut rng, 0.014, 0.038)
    };
    let trunk_step = 0.65f32;
    let trunk_steps = (tree_h / trunk_step).ceil() as usize;
    let mut cur_pos = Vec3::new(0.0, 0.0, 0.0);
    nodes.push(BranchNode {
        pos: cur_pos,
        parent: None,
        radius: trunk_base_r * 1.24,
        depth: 0,
    });

    let mut trunk_indices: Vec<usize> = Vec::with_capacity(trunk_steps + 1);
    trunk_indices.push(0);
    for s in 1..=trunk_steps {
        let tf = s as f32 / trunk_steps.max(1) as f32;
        let cx = lean_ang.cos() * lean_amp * (tf * 1.8).sin() + rng_range(&mut rng, -0.015, 0.015);
        let cz = lean_ang.sin() * lean_amp * (tf * 1.8).sin() + rng_range(&mut rng, -0.015, 0.015);
        let dir = Vec3::new(cx, 1.0, cz).normalize();
        cur_pos += dir * trunk_step;
        let parent = nodes.len() - 1;
        let mut r = trunk_base_r * (1.0 - tf * 0.84).max(0.14);
        if cur_pos.y < 1.5 {
            let flare = (1.0 - (cur_pos.y / 1.50).clamp(0.0, 1.0)).powi(2);
            r *= 1.0 + flare * 0.26;
        }
        nodes.push(BranchNode {
            pos: cur_pos,
            parent: Some(parent),
            radius: r.max(0.048),
            depth: s as u16,
        });
        trunk_indices.push(nodes.len() - 1);
    }

    let trunk_node_count = nodes.len();

    // 2. Kuru/yıldırım çarpmış ölü ağaçlar için çıplak kırık dallar, canlı ladinler için dal çelenkleri
    if is_dead_snag {
        let limb_count = if is_charred_snag { 7usize } else { 9usize };
        let golden_angle = 2.399_963_2f32;
        let mut limb_phase = rng_range(&mut rng, 0.0, std::f32::consts::TAU);
        for li in 0..limb_count {
            let t = (li as f32 + 0.3) / limb_count as f32;
            let y_limb = crown_y0 + t * (tree_h - crown_y0 - 0.8);
            let trunk_i = trunk_indices
                .iter()
                .copied()
                .min_by(|&a, &b| {
                    (nodes[a].pos.y - y_limb)
                        .abs()
                        .partial_cmp(&(nodes[b].pos.y - y_limb).abs())
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
                .unwrap_or(0);
            let origin = Vec3::new(nodes[trunk_i].pos.x, y_limb, nodes[trunk_i].pos.z);
            let ang = limb_phase + rng_range(&mut rng, -0.35, 0.35);
            let len_b = base_r * (1.0 - t * 0.45) * rng_range(&mut rng, 0.65, 1.15);
            let rise = rng_range(&mut rng, 0.12, 0.58);
            let dir1 = Vec3::new(ang.cos(), rise, ang.sin()).normalize();
            let mid_pos = origin + dir1 * (len_b * 0.55);
            let ang2 = ang + rng_range(&mut rng, -0.55, 0.55);
            let dir2 = Vec3::new(ang2.cos(), rise + rng_range(&mut rng, 0.15, 0.55), ang2.sin()).normalize();
            let tip_pos = mid_pos + dir2 * (len_b * 0.52);

            let br_r = (trunk_base_r * 0.42 * (1.0 - t * 0.45)).max(0.068);
            let mid_idx = nodes.len();
            nodes.push(BranchNode {
                pos: mid_pos,
                parent: Some(trunk_i),
                radius: br_r,
                depth: nodes[trunk_i].depth + 1,
            });
            nodes.push(BranchNode {
                pos: tip_pos,
                parent: Some(mid_idx),
                radius: (br_r * 0.58).max(0.052),
                depth: nodes[trunk_i].depth + 2,
            });
            // Çatallanan kırık yan dal (kuru ağaç silüetini belirginleştirir)
            if li % 2 == 0 {
                let fork_ang = ang + if li % 4 == 0 { 0.72 } else { -0.72 };
                let fork_dir = Vec3::new(fork_ang.cos(), rise + 0.38, fork_ang.sin()).normalize();
                nodes.push(BranchNode {
                    pos: mid_pos + fork_dir * (len_b * 0.38),
                    parent: Some(mid_idx),
                    radius: (br_r * 0.52).max(0.050),
                    depth: nodes[trunk_i].depth + 2,
                });
            }
            limb_phase += golden_angle;
        }
    } else {
    let golden_angle = 2.399_963_2f32;
    let mut whorl_phase = rng_range(&mut rng, 0.0, std::f32::consts::TAU);
    let mut y_cur = crown_y0;
    let crown_span = (tree_h - 0.55 - crown_y0).max(2.0);
    let mut tier_i = 0usize;
    while y_cur < tree_h - 0.55 {
        let t = ((y_cur - crown_y0) / crown_span).clamp(0.0, 1.0);
        // En yakın gövde düğümünü bul
        let trunk_i = trunk_indices
            .iter()
            .copied()
            .min_by(|&a, &b| {
                (nodes[a].pos.y - y_cur)
                    .abs()
                    .partial_cmp(&(nodes[b].pos.y - y_cur).abs())
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .unwrap_or(0);
        let origin = Vec3::new(nodes[trunk_i].pos.x, y_cur, nodes[trunk_i].pos.z);

        // Konik ladin zarfı: altta dolgun geniş, yukarıda jilet gibi daralan sivri uç!
        let profile = (1.0 - t).powf(0.86);
        let tier_jitter = rng_range(&mut rng, 0.84, 1.16);
        let bough_len = (base_r * profile * tier_jitter).max(0.28);
        let n_boughs: usize = if t > 0.78 {
            3
        } else if t > 0.42 {
            4
        } else {
            5
        };

        for bi in 0..n_boughs {
            let ang = whorl_phase
                + (bi as f32 / n_boughs as f32) * std::f32::consts::TAU
                + rng_range(&mut rng, -0.26, 0.26);
            let len_b = bough_len * rng_range(&mut rng, 0.82, 1.18);
            // Alt dallar zarifçe aşağı sarkar, üst dallar yatay/hafif yukarı açılır
            let droop = -0.34 * (1.0 - t * 1.15);
            let dir1 = Vec3::new(ang.cos(), droop, ang.sin()).normalize();
            let mid_pos = origin + dir1 * (len_b * 0.56);
            let dir2 = Vec3::new(ang.cos(), droop * 0.35 + 0.10, ang.sin()).normalize();
            let tip_pos = mid_pos + dir2 * (len_b * 0.46);

            let br_r = (0.095 * (1.0 - t * 0.55)).max(0.048);
            let mid_idx = nodes.len();
            nodes.push(BranchNode {
                pos: mid_pos,
                parent: Some(trunk_i),
                radius: br_r,
                depth: nodes[trunk_i].depth + 1,
            });
            nodes.push(BranchNode {
                pos: tip_pos,
                parent: Some(mid_idx),
                radius: (br_r * 0.65).max(0.045),
                depth: nodes[trunk_i].depth + 2,
            });

            // Dal boyunca 2 katmanlı iğne yaprak öbeği (gövdeye yakın dolgun + uçta sivri dal ucu)
            let rad_mid = (0.34 + 0.42 * profile) * rng_range(&mut rng, 0.88, 1.14);
            let rad_tip = (0.26 + 0.32 * profile) * rng_range(&mut rng, 0.86, 1.14);
            clusters.push(LeafCluster {
                center: mid_pos + Vec3::new(0.0, 0.08, 0.0),
                rad: Vec3::new(rad_mid, rad_mid * 0.50, rad_mid),
                alt_tone: t > 0.52,
                hang_len: 0.0,
            });
            clusters.push(LeafCluster {
                center: tip_pos + Vec3::new(dir2.x * 0.10, 0.04, dir2.z * 0.10),
                rad: Vec3::new(rad_tip, rad_tip * 0.44, rad_tip),
                alt_tone: t > 0.38 || (bi % 2 == 0 && t > 0.22),
                hang_len: 0.0,
            });
        }

        whorl_phase += golden_angle;
        tier_i += 1;
        let _ = tier_i;
        let dy_step = (0.72 - t * 0.18) * rng_range(&mut rng, 0.88, 1.12);
        y_cur += dy_step;
    }

    // 3. Sivri Alp ladini zirve iğnesi (üst dal çelengine kesintisiz kaynaşan konik tepe — kuru ağaçta atlanır)
    let top_pos = nodes[*trunk_indices.last().unwrap_or(&0)].pos;
    clusters.push(LeafCluster {
        center: top_pos - Vec3::new(0.0, 0.15, 0.0),
        rad: Vec3::new(0.32, 0.58, 0.32),
        alt_tone: true,
        hang_len: 0.0,
    });
    clusters.push(LeafCluster {
        center: top_pos + Vec3::new(0.0, 0.32, 0.0),
        rad: Vec3::new(0.16, 0.48, 0.16),
        alt_tone: true,
        hang_len: 0.0,
    });
    }

    let mut max_r = 2.0f32;
    let mut max_y = 6.0f32;
    for cl in &clusters {
        let r = (cl.center.x.abs() + cl.rad.x).max(cl.center.z.abs() + cl.rad.z);
        max_r = max_r.max(r);
        max_y = max_y.max(cl.center.y + cl.rad.y);
    }
    for nd in &nodes {
        let r = nd.pos.x.abs().max(nd.pos.z.abs()) + nd.radius;
        max_r = max_r.max(r);
        max_y = max_y.max(nd.pos.y + nd.radius);
    }

    SpaceTreeSkeleton {
        archetype,
        nodes,
        trunk_node_count,
        clusters,
        max_r: max_r + 0.4,
        max_y: max_y + 0.4,
    }
}

/// 10 benzersiz Space Colonization varyasyonunu 3 LOD'da (`12.5 / 30 / 65 cm`) paralel pişirir.
pub fn bake_space_colonization_atlas() -> SpaceTreeAtlas {
    const FACE_DIRS: [([i32; 3], [f32; 3], f32); 6] = [
        ([1, 0, 0], [1.0, 0.0, 0.0], 0.86),
        ([-1, 0, 0], [-1.0, 0.0, 0.0], 0.84),
        ([0, 1, 0], [0.0, 1.0, 0.0], 1.00),
        ([0, -1, 0], [0.0, -1.0, 0.0], 0.60),
        ([0, 0, 1], [0.0, 0.0, 1.0], 0.90),
        ([0, 0, -1], [0.0, 0.0, -1.0], 0.80),
    ];

    let per_variant: Vec<(Vec<FloraVertex>, Vec<u32>, [FloraMeshRange; TREE_LOD_COUNT])> =
        std::thread::scope(|scope| {
            let handles: Vec<_> = (0..SPACE_TREE_VARIANTS)
                .map(|vi| {
                    scope.spawn(move || {
                        let skel = grow_space_colonization_tree(vi);
                        let mut verts = Vec::with_capacity(16_000);
                        let mut idxs = Vec::with_capacity(24_000);
                        let mut v_ranges = [FloraMeshRange::default(); TREE_LOD_COUNT];

                        let (wood_m, leaf_a, leaf_b) = match skel.archetype {
                            TreeArchetype::Oak => (VOX_OAK_WOOD, VOX_OAK_LEAF_A, VOX_OAK_LEAF_B),
                            TreeArchetype::Pine => (VOX_PINE_WOOD, VOX_PINE_LEAF_A, VOX_PINE_LEAF_B),
                            TreeArchetype::Birch => {
                                (VOX_BIRCH_WOOD, VOX_BIRCH_LEAF_A, VOX_BIRCH_LEAF_B)
                            }
                            TreeArchetype::Willow => {
                                (VOX_WILLOW_WOOD, VOX_WILLOW_LEAF_A, VOX_WILLOW_LEAF_B)
                            }
                        };
                        let inv_h = 1.0 / skel.max_y.max(1.0);

                        for (li, &vox_m) in LOD_VOXEL_M.iter().enumerate() {
                            let r_cells = (skel.max_r / vox_m).ceil() as i32 + 1;
                            let y_min_c = 0i32; // gövde yüzeyden başlar; yer altına gömülü kök üretilmez
                            let y_max_c = (skel.max_y / vox_m).ceil() as i32 + 1;
                            let nx = (r_cells * 2 + 1) as usize;
                            let ny = (y_max_c - y_min_c + 1) as usize;
                            let nz = nx;
                            let mut grid = vec![VOX_AIR; nx * ny * nz];

                            let to_ix = |x: f32| ((x / vox_m).floor() as i32 + r_cells).clamp(0, nx as i32 - 1) as usize;
                            let to_iy = |y: f32| ((y / vox_m).floor() as i32 - y_min_c).clamp(0, ny as i32 - 1) as usize;
                            let to_iz = |z: f32| ((z / vox_m).floor() as i32 + r_cells).clamp(0, nz as i32 - 1) as usize;

                            // A) Yaprak kümelerini lokal AABB'lerine rasterize et (hızlı O(clusters * local_box)!)
                            let is_coarse = vox_m >= 0.45;
                            let coarse_pad = if is_coarse { vox_m * 0.44 } else { 0.0 };
                            for (ci, cl) in skel.clusters.iter().enumerate() {
                                let mat = if cl.alt_tone { leaf_b } else { leaf_a };
                                let rx = cl.rad.x + coarse_pad;
                                let ry = cl.rad.y + coarse_pad * 0.72;
                                let rz = cl.rad.z + coarse_pad;
                                let x0 = to_ix(cl.center.x - rx - vox_m);
                                let x1 = to_ix(cl.center.x + rx + vox_m);
                                let y0 = to_iy(cl.center.y - ry - vox_m);
                                let y1 = to_iy(cl.center.y + ry + vox_m);
                                let z0 = to_iz(cl.center.z - rz - vox_m);
                                let z1 = to_iz(cl.center.z + rz + vox_m);
                                let inv_rx = 1.0 / rx.max(0.2);
                                let inv_ry = 1.0 / ry.max(0.2);
                                let inv_rz = 1.0 / rz.max(0.2);
                                for iy in y0..=y1 {
                                    let wy = (iy as i32 + y_min_c) as f32 * vox_m + vox_m * 0.5;
                                    let dy = (wy - cl.center.y) * inv_ry;
                                    for iz in z0..=z1 {
                                        let wz = (iz as i32 - r_cells) as f32 * vox_m + vox_m * 0.5;
                                        let dz = (wz - cl.center.z) * inv_rz;
                                        for ix in x0..=x1 {
                                            let wx = (ix as i32 - r_cells) as f32 * vox_m + vox_m * 0.5;
                                            let dx = (wx - cl.center.x) * inv_rx;
                                            // Yassı üstlü voksel raf formu + 18.75 cm basamaklı organik kırılım ->
                                            // Greedy Meshing büyük düz yüzeyleri birleştirir (3-4x daha az üçgen!)
                                            let dy_s = dy.abs();
                                            let d2 = dx * dx + dz * dz + dy_s * dy_s * dy_s;
                                            if d2 > 1.32 {
                                                continue;
                                            }
                                            let qx = (wx * 5.333).floor() * 0.1875;
                                            let qy = (wy * 5.333).floor() * 0.1875;
                                            let qz = (wz * 5.333).floor() * 0.1875;
                                            let ph = ci as f32 * 1.73;
                                            let w1 = (qx * 2.3 + qy * 1.6 + ph).sin()
                                                * (qz * 2.3 - qy * 1.5 - ph).cos();
                                            let organic = w1 * 0.28;
                                            let underside_carve = if dy < -0.25 { 0.16 } else { 0.0 };
                                            if d2 <= 0.88 + organic - underside_carve {
                                                grid[ix + (iy * nz + iz) * nx] = mat;
                                            }
                                        }
                                    }
                                }
                                // Söğüt sarkan yaprak perdeleri (sadece ana gövdeden dışta, birbirine bağlı şeritler)
                                if cl.hang_len > 0.2 && !is_coarse {
                                    let sx = to_ix(cl.center.x);
                                    let sz = to_iz(cl.center.z);
                                    let hy1 = to_iy(cl.center.y);
                                    let hy0 = to_iy((cl.center.y - cl.hang_len).max(1.4));
                                    for iy in hy0..=hy1 {
                                        grid[sx + (iy * nz + sz) * nx] = mat;
                                    }
                                }
                            }

                            // B) Gövde ve ince dalları lokal kapsül AABB'lerine rasterize et
                            //    (Uzak LOD 2'de ana gövde yere kadar kesintisiz çizilir -> 0 havada süzülen yaprak!)
                            let min_r = (vox_m * 0.56).max(0.045);
                            for nd in &skel.nodes {
                                let Some(pi) = nd.parent else { continue };
                                let a = skel.nodes[pi].pos;
                                let b = nd.pos;
                                let is_central_trunk =
                                    a.x.abs().max(a.z.abs()) < 0.75 && b.x.abs().max(b.z.abs()) < 0.75;
                                let ra = skel.nodes[pi].radius.max(min_r);
                                let rb = nd.radius.max(min_r);
                                if is_coarse && !is_central_trunk && !skel.clusters.is_empty() {
                                    continue;
                                }
                                let r_pad = ra.max(rb) + vox_m;
                                let x0 = to_ix(a.x.min(b.x) - r_pad);
                                let x1 = to_ix(a.x.max(b.x) + r_pad);
                                let y0 = to_iy(a.y.min(b.y) - r_pad);
                                let y1 = to_iy(a.y.max(b.y) + r_pad);
                                let z0 = to_iz(a.z.min(b.z) - r_pad);
                                let z1 = to_iz(a.z.max(b.z) + r_pad);
                                let ab = b - a;
                                let len2 = ab.length_squared().max(1e-6);

                                for iy in y0..=y1 {
                                    let wy = (iy as i32 + y_min_c) as f32 * vox_m + vox_m * 0.5;
                                    for iz in z0..=z1 {
                                        let wz = (iz as i32 - r_cells) as f32 * vox_m + vox_m * 0.5;
                                        for ix in x0..=x1 {
                                            let idx = ix + (iy * nz + iz) * nx;
                                            if is_coarse && grid[idx] != VOX_AIR {
                                                continue;
                                            }
                                            let wx = (ix as i32 - r_cells) as f32 * vox_m + vox_m * 0.5;
                                            let p = Vec3::new(wx, wy, wz);
                                            let t = ((p - a).dot(ab) / len2).clamp(0.0, 1.0);
                                            let r = ra + (rb - ra) * t;
                                            if (p - (a + ab * t)).length_squared() <= r * r {
                                                let wmat = if wood_m == VOX_BIRCH_WOOD
                                                    && vox_m <= 0.15
                                                    && hash3_f32(ix as i32, iy as i32 * 3, iz as i32, 0xB1AC) > 0.87
                                                {
                                                    VOX_BIRCH_MARK
                                                } else {
                                                    wood_m
                                                };
                                                grid[idx] = wmat;
                                            }
                                        }
                                    }
                                }
                            }

                            // C) 2 geçişli kopuk yaprak küpü temizliği (isolated-voxel pruning -> 0 havada kırıntı!)
                            if !is_coarse {
                                let mut to_clear = Vec::new();
                                for _pass in 0..2 {
                                    to_clear.clear();
                                    for iy in 1..(ny - 1) {
                                        for iz in 1..(nz - 1) {
                                            for ix in 1..(nx - 1) {
                                                let idx = ix + (iy * nz + iz) * nx;
                                                let m = grid[idx];
                                                if m == VOX_AIR || mat_srgb_and_flags(m).1 {
                                                    continue;
                                                }
                                                let mut nb = 0u8;
                                                if grid[idx + 1] != VOX_AIR { nb += 1; }
                                                if grid[idx - 1] != VOX_AIR { nb += 1; }
                                                if grid[idx + nx] != VOX_AIR { nb += 1; }
                                                if grid[idx - nx] != VOX_AIR { nb += 1; }
                                                if grid[idx + nx * nz] != VOX_AIR { nb += 1; }
                                                if grid[idx - nx * nz] != VOX_AIR { nb += 1; }
                                                if nb < 2 {
                                                    to_clear.push(idx);
                                                }
                                            }
                                        }
                                    }
                                    for &idx in &to_clear {
                                        grid[idx] = VOX_AIR;
                                    }
                                }
                            }

                            // D) 2B Greedy Meshing
                            let base_v = verts.len() as u32;
                            let base_i = idxs.len() as u32;
                            let get_m = |ix: i32, iy: i32, iz: i32| -> u8 {
                                if ix < 0 || ix as usize >= nx || iy < 0 || iy as usize >= ny || iz < 0 || iz as usize >= nz {
                                    VOX_AIR
                                } else {
                                    grid[ix as usize + (iy as usize * nz + iz as usize) * nx]
                                }
                            };

                            for face_id in 0..6usize {
                                let (d_vec, norm, dir_ao) = FACE_DIRS[face_id];
                                let (d_len, u_len, v_len) = match face_id {
                                    0 | 1 => (nx, ny, nz),
                                    2 | 3 => (ny, nx, nz),
                                    _ => (nz, nx, ny),
                                };
                                let mut mask = vec![VOX_AIR; u_len * v_len];
                                for d_idx in 0..d_len {
                                    mask.fill(VOX_AIR);
                                    for v in 0..v_len {
                                        for u in 0..u_len {
                                            let (ix, iy, iz) = match face_id {
                                                0 | 1 => (d_idx as i32, u as i32, v as i32),
                                                2 | 3 => (u as i32, d_idx as i32, v as i32),
                                                _ => (u as i32, v as i32, d_idx as i32),
                                            };
                                            let m = get_m(ix, iy, iz);
                                            if m != VOX_AIR && get_m(ix + d_vec[0], iy + d_vec[1], iz + d_vec[2]) == VOX_AIR {
                                                mask[u + v * u_len] = m;
                                            }
                                        }
                                    }
                                    for v in 0..v_len {
                                        let mut u = 0usize;
                                        while u < u_len {
                                            let m = mask[u + v * u_len];
                                            if m == VOX_AIR {
                                                u += 1;
                                                continue;
                                            }
                                            let mut w = 1usize;
                                            while u + w < u_len && mask[(u + w) + v * u_len] == m {
                                                w += 1;
                                            }
                                            let mut h = 1usize;
                                            'grow_h: while v + h < v_len {
                                                for du in 0..w {
                                                    if mask[(u + du) + (v + h) * u_len] != m {
                                                        break 'grow_h;
                                                    }
                                                }
                                                h += 1;
                                            }
                                            for dv in 0..h {
                                                for du in 0..w {
                                                    mask[(u + du) + (v + dv) * u_len] = VOX_AIR;
                                                }
                                            }

                                            let (c0, c1, c2, c3, y_mid) = match face_id {
                                                0 => {
                                                    let x = ((d_idx as i32 - r_cells) + 1) as f32 * vox_m;
                                                    let y0 = (u as i32 + y_min_c) as f32 * vox_m;
                                                    let y1 = ((u + w) as i32 + y_min_c) as f32 * vox_m;
                                                    let z0 = (v as i32 - r_cells) as f32 * vox_m;
                                                    let z1 = ((v + h) as i32 - r_cells) as f32 * vox_m;
                                                    ([x, y0, z0], [x, y1, z0], [x, y1, z1], [x, y0, z1], (y0 + y1) * 0.5)
                                                }
                                                1 => {
                                                    let x = (d_idx as i32 - r_cells) as f32 * vox_m;
                                                    let y0 = (u as i32 + y_min_c) as f32 * vox_m;
                                                    let y1 = ((u + w) as i32 + y_min_c) as f32 * vox_m;
                                                    let z0 = (v as i32 - r_cells) as f32 * vox_m;
                                                    let z1 = ((v + h) as i32 - r_cells) as f32 * vox_m;
                                                    ([x, y0, z1], [x, y1, z1], [x, y1, z0], [x, y0, z0], (y0 + y1) * 0.5)
                                                }
                                                2 => {
                                                    let y = ((d_idx as i32 + y_min_c) + 1) as f32 * vox_m;
                                                    let x0 = (u as i32 - r_cells) as f32 * vox_m;
                                                    let x1 = ((u + w) as i32 - r_cells) as f32 * vox_m;
                                                    let z0 = (v as i32 - r_cells) as f32 * vox_m;
                                                    let z1 = ((v + h) as i32 - r_cells) as f32 * vox_m;
                                                    ([x0, y, z0], [x0, y, z1], [x1, y, z1], [x1, y, z0], y)
                                                }
                                                3 => {
                                                    let y = (d_idx as i32 + y_min_c) as f32 * vox_m;
                                                    let x0 = (u as i32 - r_cells) as f32 * vox_m;
                                                    let x1 = ((u + w) as i32 - r_cells) as f32 * vox_m;
                                                    let z0 = (v as i32 - r_cells) as f32 * vox_m;
                                                    let z1 = ((v + h) as i32 - r_cells) as f32 * vox_m;
                                                    ([x0, y, z1], [x0, y, z0], [x1, y, z0], [x1, y, z1], y)
                                                }
                                                4 => {
                                                    let z = ((d_idx as i32 - r_cells) + 1) as f32 * vox_m;
                                                    let x0 = (u as i32 - r_cells) as f32 * vox_m;
                                                    let x1 = ((u + w) as i32 - r_cells) as f32 * vox_m;
                                                    let y0 = (v as i32 + y_min_c) as f32 * vox_m;
                                                    let y1 = ((v + h) as i32 + y_min_c) as f32 * vox_m;
                                                    ([x1, y0, z], [x1, y1, z], [x0, y1, z], [x0, y0, z], (y0 + y1) * 0.5)
                                                }
                                                _ => {
                                                    let z = (d_idx as i32 - r_cells) as f32 * vox_m;
                                                    let x0 = (u as i32 - r_cells) as f32 * vox_m;
                                                    let x1 = ((u + w) as i32 - r_cells) as f32 * vox_m;
                                                    let y0 = (v as i32 + y_min_c) as f32 * vox_m;
                                                    let y1 = ((v + h) as i32 + y_min_c) as f32 * vox_m;
                                                    ([x0, y0, z], [x0, y1, z], [x1, y1, z], [x1, y0, z], (y0 + y1) * 0.5)
                                                }
                                            };

                                            let (col, is_wood) = mat_srgb_and_flags(m);
                                            let h_frac = (y_mid * inv_h).clamp(0.0, 1.0);
                                            let final_col = if is_wood {
                                                col
                                            } else {
                                                let crown_sun = (h_frac * 0.85
                                                    + if face_id == 2 { 0.32 } else if face_id == 3 { -0.26 } else { 0.0 })
                                                    .clamp(0.0, 1.0);
                                                [
                                                    (col[0] * (0.76 + 0.44 * crown_sun)).clamp(0.0, 1.0),
                                                    (col[1] * (0.78 + 0.32 * crown_sun)).clamp(0.0, 1.0),
                                                    (col[2] * (0.84 + 0.10 * crown_sun)).clamp(0.0, 1.0),
                                                ]
                                            };
                                            // Gerçek 3B taç-içi konik/küresel öz-gölgeleme (köşe-başı radyal AO + üst dal kapanımı):
                                            // Her irtifa katmanının kendi koni yarıçapına göre gövdeye yakın iç dallar derin
                                            // kadife gölgeye iner, dış güneşli dal uçları belirgin 3B hacimle öne çıkar!
                                            let x_mid = 0.25 * (c0[0] + c1[0] + c2[0] + c3[0]);
                                            let z_mid = 0.25 * (c0[2] + c1[2] + c2[2] + c3[2]);
                                            let above_ix = to_ix(x_mid);
                                            let above_iz = to_iz(z_mid);
                                            let above_iy1 = to_iy(y_mid + vox_m * 1.4);
                                            let above_iy2 = to_iy(y_mid + vox_m * 3.0);
                                            let mut sky_occ = 0.0f32;
                                            if grid[above_ix + (above_iy1 * nz + above_iz) * nx] != VOX_AIR {
                                                sky_occ += 0.34;
                                            }
                                            if grid[above_ix + (above_iy2 * nz + above_iz) * nx] != VOX_AIR {
                                                sky_occ += 0.24;
                                            }
                                            let tint = if is_wood { 0.0 } else { 1.0 };
                                            let vb = (verts.len() as u32) - base_v;
                                            for c in [c0, c1, c2, c3] {
                                                let vh = (c[1] * inv_h).clamp(0.0, 1.0);
                                                let local_crown_r = (skel.max_r * (1.0 - vh * 0.72)).max(0.45);
                                                let v_rad_t = (c[0].hypot(c[2]) / local_crown_r).clamp(0.0, 1.0);
                                                let crown_occ = if is_wood {
                                                    (0.52 + 0.48 * vh) * (1.0 - sky_occ * 0.65)
                                                } else {
                                                    (0.24 + 0.54 * v_rad_t.powf(0.85) + 0.22 * vh) * (1.0 - sky_occ)
                                                };
                                                let ao = (dir_ao * crown_occ).clamp(0.18, 1.0);
                                                verts.push(FloraVertex {
                                                    pos_wind: [c[0], c[1], c[2], 0.0],
                                                    norm_ao: [norm[0], norm[1], norm[2], ao],
                                                    color_tint: [final_col[0], final_col[1], final_col[2], tint],
                                                });
                                            }
                                            idxs.extend_from_slice(&[vb, vb + 1, vb + 2, vb, vb + 2, vb + 3]);
                                            u += w;
                                        }
                                    }
                                }
                            }

                            v_ranges[li] = FloraMeshRange {
                                index_offset: base_i,
                                index_count: (idxs.len() as u32) - base_i,
                                vertex_offset: base_v as i32,
                            };
                        }
                        (verts, idxs, v_ranges)
                    })
                })
                .collect();
            handles.into_iter().map(|h| h.join().unwrap()).collect()
        });

    let total_v: usize = per_variant.iter().map(|(v, _, _)| v.len()).sum();
    let total_i: usize = per_variant.iter().map(|(_, i, _)| i.len()).sum();
    let mut vertices = Vec::with_capacity(total_v);
    let mut indices = Vec::with_capacity(total_i);
    let mut ranges = [FloraMeshRange::default(); TREE_ATLAS_SLOTS];

    for (vi, (kv, ki_idx, kr)) in per_variant.into_iter().enumerate() {
        let v_off = vertices.len() as i32;
        let i_off = indices.len() as u32;
        vertices.extend(kv);
        indices.extend(ki_idx);
        for li in 0..TREE_LOD_COUNT {
            ranges[vi * TREE_LOD_COUNT + li] = FloraMeshRange {
                index_offset: kr[li].index_offset + i_off,
                index_count: kr[li].index_count,
                vertex_offset: kr[li].vertex_offset + v_off,
            };
        }
    }

    SpaceTreeAtlas {
        vertices,
        indices,
        ranges,
    }
}

/// Statik bir GPU-instanced ağacı gerçek zamanlı fizik/yıkım için `DetachedCluster` mikro-voksel gövdesine çevirir.
/// Gövde ve dallar `6.25 cm` tam çözünürlükte dolu, yaprak kümeleri ise `6.25 cm` kalın kabuk olarak rasterize edilir.
pub(crate) fn voxelize_tree_cluster(
    variant_idx: usize,
    world_pos: Vec3,
    scale: f32,
    yaw: f32,
) -> Option<mirugeng_voxel::editable_world::DetachedCluster> {
    let (vox_map, r_cells, y_min_c, wood_mat) =
        build_tree_voxel_map(variant_idx, scale, yaw, true)?;
    tree_vox_map_to_cluster(world_pos, vox_map, r_cells, y_min_c, wood_mat)
}

/// Devrilen ağaç için yalnızca katı gövdeyi voxeller (yapraklar/dallar düşüş başında yok olur).
#[allow(dead_code)]
pub(crate) fn voxelize_tree_trunk_cluster(
    variant_idx: usize,
    world_pos: Vec3,
    scale: f32,
    yaw: f32,
) -> Option<mirugeng_voxel::editable_world::DetachedCluster> {
    let (vox_map, r_cells, y_min_c, wood_mat) =
        build_tree_voxel_map(variant_idx, scale, yaw, false)?;
    tree_vox_map_to_cluster(world_pos, vox_map, r_cells, y_min_c, wood_mat)
}

/// Kesilen ağacın gövdesini tabandaki kök kütüğü (`stump_cells` voksel yüksekliği) ve
/// ondan ayrılan üst gövde olarak ikiye böler. Kütük ağacın doğal tabanıyla aynı voxellerden oluşur.
pub(crate) fn voxelize_tree_trunk_with_stump(
    variant_idx: usize,
    world_pos: Vec3,
    scale: f32,
    yaw: f32,
    stump_cells: u16,
) -> Option<(
    Option<mirugeng_voxel::editable_world::DetachedCluster>,
    mirugeng_voxel::editable_world::DetachedCluster,
)> {
    let (vox_map, r_cells, y_min_c, wood_mat) =
        build_tree_voxel_map(variant_idx, scale, yaw, false)?;
    let step_m = mirugeng_voxel::MICRO_VOXEL_M;
    let mut stump_voxels: Vec<([u16; 3], u8)> = Vec::new();
    let mut upper_voxels: Vec<([u16; 3], u8)> = Vec::with_capacity(vox_map.len());
    for ((ix, iy, iz), mat) in vox_map {
        let lx = (ix + r_cells).max(0) as u16;
        let ly = (iy - y_min_c).max(0) as u16;
        let lz = (iz + r_cells).max(0) as u16;
        if ly < stump_cells {
            stump_voxels.push(([lx, ly, lz], mat));
        } else {
            upper_voxels.push(([lx, ly, lz], mat));
        }
    }
    if upper_voxels.is_empty() {
        return None;
    }
    let origin_guess = world_pos
        + Vec3::new(
            -(r_cells as f32) * step_m,
            (y_min_c as f32) * step_m,
            -(r_cells as f32) * step_m,
        );
    let upper = crate::flora_physics::build_cluster_from_voxels(
        origin_guess,
        upper_voxels,
        wood_mat,
    )?;
    let stump = if stump_voxels.is_empty() {
        None
    } else {
        crate::flora_physics::build_cluster_from_voxels(origin_guess, stump_voxels, wood_mat)
    };
    Some((stump, upper))
}

fn tree_vox_map_to_cluster(
    world_pos: Vec3,
    vox_map: std::collections::HashMap<(i32, i32, i32), u8>,
    r_cells: i32,
    y_min_c: i32,
    wood_mat: u8,
) -> Option<mirugeng_voxel::editable_world::DetachedCluster> {
    let step_m = mirugeng_voxel::MICRO_VOXEL_M;
    let mut voxels: Vec<([u16; 3], u8)> = Vec::with_capacity(vox_map.len());
    for ((ix, iy, iz), mat) in vox_map {
        let lx = (ix + r_cells).max(0) as u16;
        let ly = (iy - y_min_c).max(0) as u16;
        let lz = (iz + r_cells).max(0) as u16;
        voxels.push(([lx, ly, lz], mat));
    }
    let origin_guess = world_pos
        + Vec3::new(
            -(r_cells as f32) * step_m,
            (y_min_c as f32) * step_m,
            -(r_cells as f32) * step_m,
        );
    crate::flora_physics::build_cluster_from_voxels(origin_guess, voxels, wood_mat)
}

fn build_tree_voxel_map(
    variant_idx: usize,
    scale: f32,
    yaw: f32,
    include_crown: bool,
) -> Option<(std::collections::HashMap<(i32, i32, i32), u8>, i32, i32, u8)> {
    let skel = grow_space_colonization_tree(variant_idx);
    let sc = scale.clamp(0.5, 1.8);
    let step_m = mirugeng_voxel::MICRO_VOXEL_M; // 0.0625 m (statik LOD0 ile birebir aynı!)
    let r_cells = ((skel.max_r * sc) / step_m).ceil() as i32 + 2;
    let y_min_c = 0i32; // yer altına gömülü kök parçaları yok; taban doğrudan zemin hizasında
    let y_max_c = ((skel.max_y * sc) / step_m).ceil() as i32 + 2;

    let (wood_mat, branch_mat, leaf_a, leaf_b) = match skel.archetype {
        TreeArchetype::Oak => (
            mirugeng_voxel::material::WOOD,
            mirugeng_voxel::material::TREE_OAK_BRANCH,
            mirugeng_voxel::material::TREE_OAK_LEAF_A,
            mirugeng_voxel::material::TREE_OAK_LEAF_B,
        ),
        TreeArchetype::Pine => (
            mirugeng_voxel::material::PINE_WOOD,
            mirugeng_voxel::material::TREE_PINE_BRANCH,
            mirugeng_voxel::material::TREE_PINE_LEAF_A,
            mirugeng_voxel::material::TREE_PINE_LEAF_B,
        ),
        TreeArchetype::Birch => (
            mirugeng_voxel::material::BIRCH_WOOD,
            mirugeng_voxel::material::TREE_BIRCH_BRANCH,
            mirugeng_voxel::material::TREE_BIRCH_LEAF_A,
            mirugeng_voxel::material::TREE_BIRCH_LEAF_B,
        ),
        TreeArchetype::Willow => (
            mirugeng_voxel::material::TREE_WILLOW_WOOD,
            mirugeng_voxel::material::TREE_WILLOW_BRANCH,
            mirugeng_voxel::material::TREE_WILLOW_LEAF_A,
            mirugeng_voxel::material::TREE_WILLOW_LEAF_B,
        ),
    };
    let (sy, cy) = yaw.sin_cos();
    let rot_inv = |p: Vec3| -> Vec3 {
        Vec3::new(p.x * cy + p.z * sy, p.y, -p.x * sy + p.z * cy) / sc
    };
    let rot_fwd = |p: Vec3| -> Vec3 {
        Vec3::new(p.x * cy - p.z * sy, p.y, p.x * sy + p.z * cy) * sc
    };

    let mut vox_map: std::collections::HashMap<(i32, i32, i32), u8> =
        std::collections::HashMap::with_capacity(28_000);

    // 1. Gövde ve ana dallar (tam dolu 6.25 cm kapsül taraması)
    for (ni, nd) in skel.nodes.iter().enumerate() {
        let Some(p_idx) = nd.parent else {
            continue;
        };
        let is_trunk_node = ni < skel.trunk_node_count;
        if !include_crown && !is_trunk_node {
            continue;
        }
        let node_mat = if is_trunk_node { wood_mat } else { branch_mat };
        let a = rot_fwd(skel.nodes[p_idx].pos);
        let b = rot_fwd(nd.pos);
        let min_r = (step_m * 0.80).max(0.045);
        let ra = (skel.nodes[p_idx].radius * sc).max(min_r);
        let rb = (nd.radius * sc).max(min_r);
        let r_max = ra.max(rb) + step_m * 0.8;
        let min_p = a.min(b) - Vec3::splat(r_max);
        let max_p = a.max(b) + Vec3::splat(r_max);
        let x0 = (min_p.x / step_m).floor() as i32;
        let x1 = (max_p.x / step_m).ceil() as i32;
        let y0 = ((min_p.y / step_m).floor() as i32).max(y_min_c);
        let y1 = ((max_p.y / step_m).ceil() as i32).min(y_max_c);
        let z0 = (min_p.z / step_m).floor() as i32;
        let z1 = (max_p.z / step_m).ceil() as i32;
        let ab = b - a;
        let ab_len2 = ab.length_squared().max(1e-6);
        for iy in y0..=y1 {
            for iz in z0..=z1 {
                for ix in x0..=x1 {
                    if ix.abs() > r_cells || iz.abs() > r_cells {
                        continue;
                    }
                    let p = Vec3::new(ix as f32 + 0.5, iy as f32 + 0.5, iz as f32 + 0.5) * step_m;
                    let t = ((p - a).dot(ab) / ab_len2).clamp(0.0, 1.0);
                    let r = ra + (rb - ra) * t;
                    let q = a + ab * t;
                    if (p - q).length_squared() <= r * r {
                        // Öncelik sırası: gövde (wood) > dal (branch) > yaprak.
                        // Dallar gövdeyle kesiştiği hücrelerde gövde malzemesini EZMEZ; aksi halde
                        // taç dökülünce gövde halka halka oyulur ve ağaç kopuk parçalara ayrılır.
                        vox_map.entry((ix, iy, iz)).or_insert(node_mat);
                    }
                }
            }
        }
    }

    // 2. Yaprak kümeleri (6.25 cm tam çözünürlük, basamaklı organik kırılım — top elipsoit yerine doğal taç!)
    if include_crown {
    for (ci, cl) in skel.clusters.iter().enumerate() {
        let c_loc = rot_fwd(cl.center);
        let r_m = cl.rad * sc * 1.18;
        let min_p = c_loc - r_m;
        let max_p = c_loc + r_m;
        let x0 = (min_p.x / step_m).floor() as i32;
        let x1 = (max_p.x / step_m).ceil() as i32;
        let y0 = ((min_p.y / step_m).floor() as i32).max(y_min_c);
        let y1 = ((max_p.y / step_m).ceil() as i32).min(y_max_c);
        let z0 = (min_p.z / step_m).floor() as i32;
        let z1 = (max_p.z / step_m).ceil() as i32;
        let inv_r = Vec3::new(
            1.0 / cl.rad.x.max(0.2),
            1.0 / cl.rad.y.max(0.2),
            1.0 / cl.rad.z.max(0.2),
        );
        for iy in y0..=y1 {
            for iz in z0..=z1 {
                for ix in x0..=x1 {
                    if ix.abs() > r_cells || iz.abs() > r_cells {
                        continue;
                    }
                    let p_world_rel = Vec3::new(ix as f32 + 0.5, iy as f32 + 0.5, iz as f32 + 0.5) * step_m;
                    let p_unrot = rot_inv(p_world_rel);
                    let dvec = (p_unrot - cl.center) * inv_r;
                    let dy_s = dvec.y.abs();
                    let d2 = dvec.x * dvec.x + dvec.z * dvec.z + dy_s * dy_s * dy_s;
                    if d2 > 1.32 {
                        continue;
                    }
                    let qx = (p_unrot.x * 5.333).floor() * 0.1875;
                    let qy = (p_unrot.y * 5.333).floor() * 0.1875;
                    let qz = (p_unrot.z * 5.333).floor() * 0.1875;
                    let ph = ci as f32 * 1.73;
                    let w1 = (qx * 2.3 + qy * 1.6 + ph).sin()
                        * (qz * 2.3 - qy * 1.5 - ph).cos();
                    let organic = w1 * 0.28;
                    let underside_carve = if dvec.y < -0.25 { 0.16 } else { 0.0 };
                    if d2 <= 0.88 + organic - underside_carve {
                        let mat = if cl.alt_tone { leaf_b } else { leaf_a };
                        vox_map.entry((ix, iy, iz)).or_insert(mat);
                    }
                }
            }
        }
    }
    }

    Some((vox_map, r_cells, y_min_c, wood_mat))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_tree_stump_split_separates_bottom_layers() {
        let full = voxelize_tree_trunk_cluster(0, Vec3::ZERO, 1.0, 0.0)
            .expect("tam govde voxellenmeli");
        let (stump, upper) = voxelize_tree_trunk_with_stump(0, Vec3::ZERO, 1.0, 0.0, 8)
            .expect("govde + kutuk ayrilmali");
        let stump = stump.expect("kok kutugu olmali");
        assert_eq!(
            stump.voxels.len() + upper.voxels.len(),
            full.voxels.len(),
            "kutuk + ust govde toplami tam govde voxel sayisina esit olmali"
        );
        assert!(
            (stump.size_m[1] - 0.5).abs() < 1e-3,
            "kutuk yuksekligi 8 voksel = 0.5 m olmali: {}",
            stump.size_m[1]
        );
        assert!(
            upper.origin[1] >= 0.5 - 1e-3,
            "ust govde kutuk seviyesinden baslamali: {}",
            upper.origin[1]
        );
    }

    #[test]
    fn test_bake_space_colonization_atlas_all_30_slots_valid() {
        let atlas = bake_space_colonization_atlas();
        assert!(!atlas.vertices.is_empty());
        assert!(!atlas.indices.is_empty());
        for slot in 0..TREE_ATLAS_SLOTS {
            let r = atlas.ranges[slot];
            assert!(r.index_count > 30, "slot {slot} bos veya cok kucuk: {}", r.index_count);
            assert!((r.index_offset as usize + r.index_count as usize) <= atlas.indices.len());
        }
    }

    #[test]
    fn test_voxelized_tree_trunk_only_cluster_has_no_crown_voxels() {
        for variant in 0..SPACE_TREE_VARIANTS {
            let cl = voxelize_tree_trunk_cluster(variant, Vec3::ZERO, 1.0, 0.0)
                .expect("govde voxellenmeli");
            assert!(!cl.voxels.is_empty());
            assert!(
                cl.voxels.iter().all(|&(_, m)| {
                    !mirugeng_voxel::material::is_leaves(m)
                        && !mirugeng_voxel::material::is_tree_sheddable(m)
                }),
                "Devrilen govde kumesinde yaprak/dal olmamali (varyant={variant})"
            );
        }
    }

    #[test]
    fn test_voxelized_tree_trunk_is_single_connected_piece_after_crown_shed() {
        use std::collections::HashSet;
        fn count_components(voxels: &[([u16; 3], u8)]) -> usize {
            let mut remaining: HashSet<(u16, u16, u16)> =
                voxels.iter().map(|&(c, _)| (c[0], c[1], c[2])).collect();
            let mut comps = 0usize;
            while let Some(&start) = remaining.iter().next() {
                comps += 1;
                remaining.remove(&start);
                let mut stack = vec![start];
                while let Some((x, y, z)) = stack.pop() {
                    let neighbors = [
                        (x.wrapping_add(1), y, z),
                        (x.wrapping_sub(1), y, z),
                        (x, y.wrapping_add(1), z),
                        (x, y.wrapping_sub(1), z),
                        (x, y, z.wrapping_add(1)),
                        (x, y, z.wrapping_sub(1)),
                    ];
                    for nb in neighbors {
                        if remaining.remove(&nb) {
                            stack.push(nb);
                        }
                    }
                }
            }
            comps
        }

        let cases: Vec<(usize, f32)> = (0..SPACE_TREE_VARIANTS)
            .map(|v| (v, 1.0f32))
            .chain([(0usize, 0.55f32), (4, 0.55), (8, 0.55), (0, 1.35), (4, 1.35), (8, 1.35)])
            .collect();
        for (variant, scale) in cases {
            let cl = voxelize_tree_cluster(variant, Vec3::ZERO, scale, 0.0)
                .expect("agac voxelize edilmeli");
            let trunk: Vec<([u16; 3], u8)> = cl
                .voxels
                .iter()
                .copied()
                .filter(|&(_, m)| {
                    !mirugeng_voxel::material::is_leaves(m)
                        && !mirugeng_voxel::material::is_tree_sheddable(m)
                })
                .collect();
            assert!(!trunk.is_empty(), "govde voxeli olmali: varyant={variant} olcek={scale}");
            let comps = count_components(&trunk);
            assert_eq!(
                comps, 1,
                "Tac dokuldugunde agac govdesi tek bagli parca kalmali (varyant={variant}, olcek={scale}, parca={comps})"
            );
            let min_y = trunk.iter().map(|&(p, _)| p[1]).min().unwrap();
            let max_y = trunk.iter().map(|&(p, _)| p[1]).max().unwrap();
            let unique_y: HashSet<u16> = trunk.iter().map(|&(p, _)| p[1]).collect();
            assert_eq!(
                unique_y.len() as u16,
                max_y - min_y + 1,
                "Govde y katmanlari kesintisiz olmali (varyant={variant}, olcek={scale})"
            );
        }
    }

}
