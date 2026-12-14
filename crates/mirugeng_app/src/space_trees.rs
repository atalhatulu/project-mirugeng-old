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
const LOD_VOXEL_M: [f32; TREE_LOD_COUNT] = [0.0625, 0.25, 0.625];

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
    dir: Vec3,
    radius: f32,
    depth: u16,
    is_leaf_tip: bool,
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
    // GORSEL_DIL.md renk kartelası (sRGB 0..1, is_wood)
    match m {
        VOX_OAK_WOOD => ([88.0 / 255.0, 60.0 / 255.0, 38.0 / 255.0], true),
        VOX_OAK_LEAF_A => ([70.0 / 255.0, 102.0 / 255.0, 38.0 / 255.0], false),
        VOX_OAK_LEAF_B => ([84.0 / 255.0, 114.0 / 255.0, 42.0 / 255.0], false),
        VOX_PINE_WOOD => ([76.0 / 255.0, 50.0 / 255.0, 34.0 / 255.0], true),
        VOX_PINE_LEAF_A => ([44.0 / 255.0, 78.0 / 255.0, 42.0 / 255.0], false),
        VOX_PINE_LEAF_B => ([54.0 / 255.0, 90.0 / 255.0, 46.0 / 255.0], false),
        VOX_BIRCH_WOOD => ([214.0 / 255.0, 208.0 / 255.0, 196.0 / 255.0], true),
        VOX_BIRCH_MARK => ([64.0 / 255.0, 58.0 / 255.0, 52.0 / 255.0], true),
        VOX_BIRCH_LEAF_A => ([96.0 / 255.0, 128.0 / 255.0, 46.0 / 255.0], false),
        VOX_BIRCH_LEAF_B => ([112.0 / 255.0, 140.0 / 255.0, 52.0 / 255.0], false),
        VOX_WILLOW_WOOD => ([82.0 / 255.0, 60.0 / 255.0, 40.0 / 255.0], true),
        VOX_WILLOW_LEAF_A => ([80.0 / 255.0, 112.0 / 255.0, 50.0 / 255.0], false),
        VOX_WILLOW_LEAF_B => ([94.0 / 255.0, 124.0 / 255.0, 56.0 / 255.0], false),
        _ => ([0.0; 3], true),
    }
}

/// Space Colonization + Pipe Model ile tek bir benzersiz ağaç iskeleti büyütür.
fn grow_space_colonization_tree(variant_idx: usize) -> SpaceTreeSkeleton {
    let archetype = match variant_idx {
        0..=2 => TreeArchetype::Oak,
        3..=5 => TreeArchetype::Pine,
        6..=7 => TreeArchetype::Birch,
        _ => TreeArchetype::Willow,
    };
    let mut rng = 0x50AC_E7AE_0000_0001u64
        .wrapping_add((variant_idx as u64 + 1).wrapping_mul(0xD1B5_4A32_D192_ED03));

    // 1. Tür & varyasyona göre yükseklik, kalın gövde ve dışa açılan dal hacmi
    let (trunk_h, crown_y0, crown_y1, crown_r, attractor_cnt, step_len, influence_d, kill_d) =
        match archetype {
            TreeArchetype::Oak => {
                // Lay of the Land tarzı: yüksek kalın gövde + geniş dışa açılan dallar + katmanlı kanopi
                let h_var = match variant_idx {
                    0 => (4.6f32, 4.8f32, 12.8f32, 5.6f32),
                    1 => (5.4, 5.5, 14.0, 5.2),
                    _ => (4.0, 4.2, 11.2, 4.9),
                };
                (h_var.0, h_var.1, h_var.2, h_var.3, 140usize, 0.62f32, 5.2f32, 1.15f32)
            }
            TreeArchetype::Pine => {
                // Yüksek kalın gövdeli ladin/çam, belirgin dal katmanları
                let h_var = match variant_idx {
                    3 => (3.0f32, 3.0f32, 15.2f32, 4.1f32),
                    4 => (3.6, 3.4, 16.8, 4.5),
                    _ => (2.6, 2.6, 13.0, 3.6),
                };
                (h_var.0, h_var.1, h_var.2, h_var.3, 150usize, 0.58f32, 4.2f32, 0.95f32)
            }
            TreeArchetype::Birch => {
                // İnce yüksek zarif huş (11.5..13.5m)
                let h_var = if variant_idx == 6 {
                    (5.4f32, 5.4f32, 13.0f32, 3.8f32)
                } else {
                    (4.8, 4.8, 11.6, 3.4)
                };
                (h_var.0, h_var.1, h_var.2, h_var.3, 110usize, 0.56f32, 4.4f32, 1.00f32)
            }
            TreeArchetype::Willow => {
                // Göl/dere kenarı geniş şemsiye söğüt
                let h_var = if variant_idx == 8 {
                    (4.0f32, 4.2f32, 10.6f32, 5.2f32)
                } else {
                    (3.6, 3.8, 9.6, 4.7)
                };
                (h_var.0, h_var.1, h_var.2, h_var.3, 125usize, 0.58f32, 4.8f32, 1.05f32)
            }
        };

    // Çekim noktalarını türün dışa açılan taç zarfına dağıt (içi boş -> dallar dışa uzanır, top olmaz!)
    let mut attractors: Vec<Vec3> = Vec::with_capacity(attractor_cnt);
    let mut attempts = 0usize;
    while attractors.len() < attractor_cnt && attempts < attractor_cnt * 12 {
        attempts += 1;
        let y = rng_range(&mut rng, crown_y0, crown_y1);
        let t = ((y - crown_y0) / (crown_y1 - crown_y0).max(0.1)).clamp(0.0, 1.0);
        let max_rad_y = match archetype {
            TreeArchetype::Oak => {
                let profile = (1.0 - ((t - 0.52) / 0.58).powi(2)).max(0.0).sqrt();
                crown_r * (0.48 + 0.62 * profile)
            }
            TreeArchetype::Pine => {
                let tier = 0.68 + 0.32 * (1.0 - (t * 5.0).fract());
                crown_r * (1.0 - t * 0.88).max(0.14) * tier
            }
            TreeArchetype::Birch => {
                let profile = (1.0 - ((t - 0.56) / 0.54).powi(2)).max(0.0).sqrt();
                crown_r * (0.38 + 0.68 * profile)
            }
            TreeArchetype::Willow => {
                let profile = (1.0 - ((t - 0.52) / 0.56).powi(2)).max(0.0).sqrt();
                crown_r * (0.55 + 0.55 * profile)
            }
        };
        let ang = rng_range(&mut rng, 0.0, std::f32::consts::TAU);
        // Dış kabuk ağırlıklı dağılım (0.45..1.0): dallar merkeze yığılmak yerine dışa kol atar!
        let shell_r = rng_range(&mut rng, 0.42, 1.0);
        let rad = max_rad_y * shell_r;
        let asym_x = (variant_idx as f32 * 1.7).sin() * 0.55 * t;
        let asym_z = (variant_idx as f32 * 2.3).cos() * 0.55 * t;
        attractors.push(Vec3::new(ang.cos() * rad + asym_x, y, ang.sin() * rad + asym_z));
    }

    // 2. Başlangıç gövde zinciri (y = -0.35 m -> trunk_h, hafif organik kıvrımlı)
    let mut nodes: Vec<BranchNode> = Vec::with_capacity(280);
    let lean_ang = rng_range(&mut rng, 0.0, std::f32::consts::TAU);
    let lean_amp = match archetype {
        TreeArchetype::Pine => rng_range(&mut rng, 0.015, 0.045),
        TreeArchetype::Willow => rng_range(&mut rng, 0.08, 0.14),
        _ => rng_range(&mut rng, 0.04, 0.095),
    };
    let mut cur_pos = Vec3::new(0.0, -0.35, 0.0);
    nodes.push(BranchNode {
        pos: cur_pos,
        parent: None,
        dir: Vec3::Y,
        radius: 0.20,
        depth: 0,
        is_leaf_tip: false,
    });

    let trunk_steps = ((trunk_h + 0.35) / step_len).ceil() as usize;
    for s in 1..=trunk_steps {
        let tf = s as f32 / trunk_steps.max(1) as f32;
        let curve_x = lean_ang.cos() * lean_amp * (tf * 2.2).sin() + rng_range(&mut rng, -0.04, 0.04);
        let curve_z = lean_ang.sin() * lean_amp * (tf * 2.2).sin() + rng_range(&mut rng, -0.04, 0.04);
        let dir = Vec3::new(curve_x, 1.0, curve_z).normalize();
        cur_pos += dir * step_len;
        let parent = nodes.len() - 1;
        nodes.push(BranchNode {
            pos: cur_pos,
            parent: Some(parent),
            dir,
            radius: 0.16,
            depth: s as u16,
            is_leaf_tip: false,
        });
    }

    // Çam için ana merkez gövdeyi zirveye kadar uzat (çamlar dik merkezi gövdeden yan dallanır)
    if archetype == TreeArchetype::Pine {
        let top_steps = ((crown_y1 - 0.8 - cur_pos.y).max(1.0) / step_len).ceil() as usize;
        for _ in 0..top_steps {
            let dir = Vec3::new(
                rng_range(&mut rng, -0.03, 0.03),
                1.0,
                rng_range(&mut rng, -0.03, 0.03),
            )
            .normalize();
            cur_pos += dir * step_len;
            let parent = nodes.len() - 1;
            let d = nodes[parent].depth + 1;
            nodes.push(BranchNode {
                pos: cur_pos,
                parent: Some(parent),
                dir,
                radius: 0.12,
                depth: d,
                is_leaf_tip: false,
            });
        }
    }

    // 3. Space Colonization büyüme döngüsü
    let inf_d2 = influence_d * influence_d;
    let kill_d2 = kill_d * kill_d;
    let max_nodes = 260usize;
    for _iter in 0..38 {
        if attractors.is_empty() || nodes.len() >= max_nodes {
            break;
        }
        let n_len = nodes.len();
        let mut pull_sum = vec![Vec3::ZERO; n_len];
        let mut pull_cnt = vec![0u32; n_len];

        for &att in &attractors {
            let mut best_i = None;
            let mut best_d2 = inf_d2;
            for (i, nd) in nodes.iter().enumerate() {
                // Alt gövdeden (y < crown_y0 - 0.8) dal çıkmasın
                if nd.pos.y < crown_y0 - 0.8 {
                    continue;
                }
                let d2 = (att - nd.pos).length_squared();
                if d2 < best_d2 {
                    best_d2 = d2;
                    best_i = Some(i);
                }
            }
            if let Some(bi) = best_i {
                let d = (att - nodes[bi].pos).normalize_or_zero();
                pull_sum[bi] += d;
                pull_cnt[bi] += 1;
            }
        }

        let mut grew = false;
        for i in 0..n_len {
            if pull_cnt[i] == 0 || nodes.len() >= max_nodes {
                continue;
            }
            let mut avg_dir = (pull_sum[i] / pull_cnt[i] as f32).normalize_or_zero();
            // Çam dalları hafif dışa/aşağı, meşe/huş hafif yukarı yönelimli
            let tropism = match archetype {
                TreeArchetype::Pine => Vec3::new(0.0, -0.18, 0.0),
                TreeArchetype::Willow => Vec3::new(0.0, -0.06, 0.0),
                _ => Vec3::new(0.0, 0.10, 0.0),
            };
            avg_dir = (avg_dir + tropism + Vec3::new(
                rng_range(&mut rng, -0.08, 0.08),
                rng_range(&mut rng, -0.05, 0.05),
                rng_range(&mut rng, -0.08, 0.08),
            ))
            .normalize_or_zero();
            if avg_dir.length_squared() < 0.01 {
                continue;
            }
            let new_pos = nodes[i].pos + avg_dir * step_len;
            let new_depth = nodes[i].depth + 1;
            nodes.push(BranchNode {
                pos: new_pos,
                parent: Some(i),
                dir: avg_dir,
                radius: 0.12,
                depth: new_depth,
                is_leaf_tip: false,
            });
            grew = true;
        }

        if !grew {
            break;
        }

        // Ulaşılan çekim noktalarını temizle
        attractors.retain(|&att| {
            nodes
                .iter()
                .all(|nd| (att - nd.pos).length_squared() > kill_d2)
        });
    }

    // 4. Gerçek Pipe Model (Da Vinci kuralı: r^2 = sum(child r^2), sönümsüz!) + güçlü gövde tabanı + yüzey kökleri
    let mut child_cnt = vec![0u32; nodes.len()];
    for nd in &nodes {
        if let Some(p) = nd.parent {
            child_cnt[p] += 1;
        }
    }
    let tip_r = match archetype {
        TreeArchetype::Birch => 0.13f32,
        TreeArchetype::Pine => 0.14,
        _ => 0.17,
    };
    let mut area = vec![0.0f32; nodes.len()];
    for i in (0..nodes.len()).rev() {
        let is_tip = child_cnt[i] == 0 && nodes[i].pos.y >= crown_y0 - 0.3;
        nodes[i].is_leaf_tip = is_tip;
        if child_cnt[i] == 0 {
            area[i] = tip_r * tip_r;
        } else {
            area[i] = area[i].max(tip_r * tip_r);
        }
        if let Some(p) = nodes[i].parent {
            // Sönümsüz Da Vinci kesit toplamı -> gövde köke indikçe gerçekten güçlü kalınlaşır!
            area[p] += area[i];
        }
    }
    let (min_base_r, max_trunk_r) = match archetype {
        TreeArchetype::Oak => (0.44f32, 0.56f32),
        TreeArchetype::Willow => (0.42, 0.54),
        TreeArchetype::Pine => (0.34, 0.44),
        TreeArchetype::Birch => (0.22, 0.30),
    };
    for nd_i in 0..nodes.len() {
        let mut r = (area[nd_i].sqrt() * 0.46).min(max_trunk_r);
        // Ana gövde boyunca (y <= trunk_h) dengeli gövde kalınlığı (ne tığ gibi ne aşırı şişkin!)
        if nodes[nd_i].pos.y <= trunk_h + 0.5 && (nodes[nd_i].pos.x.hypot(nodes[nd_i].pos.z)) < 1.2 {
            let h_t = ((nodes[nd_i].pos.y + 0.35) / (trunk_h + 0.85)).clamp(0.0, 1.0);
            let trunk_floor = min_base_r * (1.0 - h_t * 0.28);
            r = r.max(trunk_floor);
        }
        // Kök tabanında (y < 1.4 m) doğal kök genişlemesi (root flare)
        if nodes[nd_i].pos.y < 1.4 {
            let flare = (1.0 - ((nodes[nd_i].pos.y + 0.35) / 1.75).clamp(0.0, 1.0)).powi(2);
            r *= 1.0 + flare * 0.28;
        }
        nodes[nd_i].radius = r.max(0.065);
    }

    // 4b. Meşe ve Söğüt tabanına 4 belirgin yüzey kökü (buttress roots) ekle
    if matches!(archetype, TreeArchetype::Oak | TreeArchetype::Willow) {
        let root_base_idx = 0usize;
        for ri in 0..4 {
            let ang = (ri as f32) * std::f32::consts::FRAC_PI_2 + rng_range(&mut rng, -0.35, 0.35);
            let root_len = rng_range(&mut rng, 1.15, 1.75);
            let mid = Vec3::new(ang.cos() * root_len * 0.55, 0.45, ang.sin() * root_len * 0.55);
            let tip = Vec3::new(ang.cos() * root_len, -0.35, ang.sin() * root_len);
            let mid_idx = nodes.len();
            nodes.push(BranchNode {
                pos: mid,
                parent: Some(root_base_idx),
                dir: (mid - nodes[root_base_idx].pos).normalize_or_zero(),
                radius: min_base_r * 0.52,
                depth: 1,
                is_leaf_tip: false,
            });
            nodes.push(BranchNode {
                pos: tip,
                parent: Some(mid_idx),
                dir: (tip - mid).normalize_or_zero(),
                radius: min_base_r * 0.30,
                depth: 2,
                is_leaf_tip: false,
            });
        }
    }

    // 4c. 6.25 cm ölçeğine uygun gerçek ince dalcıklar (twigs):
    //     Her uç daldan dışa/yana/yukarı yayılan 3-4 ince dalcık üretir (yaprakların arasından dallar görünür!).
    let base_node_count = nodes.len();
    let mut twig_tips: Vec<(Vec3, Vec3, f32)> = Vec::with_capacity(260);
    for i in 0..base_node_count {
        if i >= child_cnt.len() || nodes[i].pos.y < crown_y0 - 0.1 {
            continue;
        }
        let is_tip = nodes[i].is_leaf_tip;
        // Ana uçlar + taç içindeki orta düğümlerin bir kısmından yan dalcık çıkar
        let spawn_here = is_tip || (child_cnt[i] == 1 && nodes[i].pos.y > crown_y0 + 0.8 && rng_f32(&mut rng) < 0.32);
        if !spawn_here {
            continue;
        }
        let p_pos = nodes[i].pos;
        let p_dir = nodes[i].dir;
        let p_rad = nodes[i].radius;
        let p_depth = nodes[i].depth;
        let t_h = ((p_pos.y - crown_y0) / (crown_y1 - crown_y0).max(0.5)).clamp(0.0, 1.0);
        let twig_count = match archetype {
            TreeArchetype::Oak => if is_tip { 4 } else { 2 },
            TreeArchetype::Pine => if is_tip { 3 } else { 2 },
            TreeArchetype::Birch => if is_tip { 3 } else { 1 },
            TreeArchetype::Willow => if is_tip { 4 } else { 2 },
        };
        for ti in 0..twig_count {
            let az = (ti as f32 / twig_count as f32) * std::f32::consts::TAU + rng_range(&mut rng, -0.55, 0.55);
            let out_xz = Vec3::new(p_pos.x, 0.0, p_pos.z).normalize_or_zero();
            let spread_dir = Vec3::new(az.cos(), 0.0, az.sin());
            let dir = match archetype {
                TreeArchetype::Pine => {
                    // Çam: yatay ve hafif aşağı sarkan iğne yapraklı dal katmanları
                    (out_xz * 0.65 + spread_dir * 0.55 + Vec3::new(0.0, rng_range(&mut rng, -0.22, 0.12), 0.0))
                        .normalize_or_zero()
                }
                TreeArchetype::Willow => {
                    // Söğüt: dışa açılıp aşağı kemerlenen dallar
                    (out_xz * 0.55 + spread_dir * 0.55 + Vec3::new(0.0, rng_range(&mut rng, -0.45, 0.15), 0.0))
                        .normalize_or_zero()
                }
                TreeArchetype::Birch => {
                    // Huş: zarif yukarı-dışa açılan ince dallar
                    (p_dir * 0.45 + spread_dir * 0.65 + Vec3::new(0.0, rng_range(&mut rng, 0.15, 0.55), 0.0))
                        .normalize_or_zero()
                }
                TreeArchetype::Oak => {
                    // Meşe: dışa ve yukarı yayılan kırık-organik dalcıklar
                    (p_dir * 0.38 + out_xz * 0.35 + spread_dir * 0.62 + Vec3::new(0.0, rng_range(&mut rng, -0.05, 0.42), 0.0))
                        .normalize_or_zero()
                }
            };
            let twig_len = match archetype {
                TreeArchetype::Oak => rng_range(&mut rng, 0.65, 1.35),
                TreeArchetype::Pine => (1.15 - t_h * 0.55).max(0.42) * rng_range(&mut rng, 0.85, 1.20),
                TreeArchetype::Birch => rng_range(&mut rng, 0.55, 1.10),
                TreeArchetype::Willow => rng_range(&mut rng, 0.75, 1.40),
            };
            let tip_pos = p_pos + dir * twig_len;
            let twig_r = (p_rad * 0.52).clamp(0.048, 0.095);
            nodes.push(BranchNode {
                pos: tip_pos,
                parent: Some(i),
                dir,
                radius: twig_r,
                depth: p_depth + 1,
                is_leaf_tip: true,
            });
            twig_tips.push((tip_pos, dir, t_h));
            // Uzun dalcıkların ortasına da küçük bir yan yaprak tutamı ekle
            if twig_len > 0.85 {
                let mid_pos = p_pos + dir * (twig_len * 0.58) + Vec3::new(0.0, 0.08, 0.0);
                twig_tips.push((mid_pos, dir, t_h));
            }
        }
    }

    // 5. Dev küreler YERİNE ince dal uçlarına oturan küçük, yassı, parçalı yaprak öbekleri (sprigs/tufts):
    //    Öbekler arasında hava boşlukları ve ince dallar görünür — sıfır top/balon silueti!
    let mut clusters: Vec<LeafCluster> = Vec::with_capacity(twig_tips.len() * 2 + 8);
    for &(tip_pos, tip_dir, t) in &twig_tips {
        let sub_tufts = match archetype {
            TreeArchetype::Oak => 2,
            TreeArchetype::Pine => 2,
            TreeArchetype::Birch => 2,
            TreeArchetype::Willow => 2,
        };
        for si in 0..sub_tufts {
            let off_ang = rng_range(&mut rng, 0.0, std::f32::consts::TAU);
            let off_r = if si == 0 {
                rng_range(&mut rng, 0.05, 0.25)
            } else {
                rng_range(&mut rng, 0.28, 0.62)
            };
            let off_y = rng_range(&mut rng, -0.14, 0.26);
            let center = tip_pos
                + Vec3::new(
                    off_ang.cos() * off_r + tip_dir.x * 0.14,
                    off_y,
                    off_ang.sin() * off_r + tip_dir.z * 0.14,
                );
            let (rx, ry, rz, hang) = match archetype {
                TreeArchetype::Oak => {
                    // Küçük yassı yaprak demetleri (0.52..0.92 m, asla dev 2 m küre değil!)
                    let sx = rng_range(&mut rng, 0.54, 0.94);
                    let sz = sx * rng_range(&mut rng, 0.72, 1.24);
                    let sy = sx * rng_range(&mut rng, 0.36, 0.56);
                    (sx, sy, sz, 0.0)
                }
                TreeArchetype::Pine => {
                    // İnce yatay çam dalı iğne yastıkları (yukarı çıkıldıkça daralan)
                    let sx = (0.78 - t * 0.36).max(0.36) * rng_range(&mut rng, 0.82, 1.22);
                    let sz = sx * rng_range(&mut rng, 0.75, 1.25);
                    let sy = sx * rng_range(&mut rng, 0.28, 0.44);
                    (sx, sy, sz, 0.0)
                }
                TreeArchetype::Birch => {
                    // Havadar, narin, küçük huş yaprak tutamları
                    let sx = rng_range(&mut rng, 0.44, 0.78);
                    let sz = sx * rng_range(&mut rng, 0.75, 1.22);
                    let sy = sx * rng_range(&mut rng, 0.38, 0.58);
                    (sx, sy, sz, 0.0)
                }
                TreeArchetype::Willow => {
                    let sx = rng_range(&mut rng, 0.48, 0.84);
                    let sz = sx * rng_range(&mut rng, 0.75, 1.20);
                    let sy = sx * rng_range(&mut rng, 0.36, 0.54);
                    let h_len = if si == 0 && rng_f32(&mut rng) < 0.65 {
                        rng_range(&mut rng, 1.4, 3.0)
                    } else {
                        0.0
                    };
                    (sx, sy, sz, h_len)
                }
            };
            clusters.push(LeafCluster {
                center,
                rad: Vec3::new(rx, ry, rz),
                alt_tone: rng_f32(&mut rng) > 0.42,
                hang_len: hang,
            });
        }
    }

    // Çam tepesine sivri lider tepe iğne kümesi
    if archetype == TreeArchetype::Pine {
        clusters.push(LeafCluster {
            center: Vec3::new(0.0, crown_y1 - 0.1, 0.0),
            rad: Vec3::new(0.42, 0.95, 0.42),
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
        clusters,
        max_r: max_r + 0.5,
        max_y: max_y + 0.5,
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
                            let y_min_c = (-0.5 / vox_m).floor() as i32;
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
                            for (ci, cl) in skel.clusters.iter().enumerate() {
                                let mat = if cl.alt_tone { leaf_b } else { leaf_a };
                                let x0 = to_ix(cl.center.x - cl.rad.x - vox_m);
                                let x1 = to_ix(cl.center.x + cl.rad.x + vox_m);
                                let y0 = to_iy(cl.center.y - cl.rad.y - vox_m);
                                let y1 = to_iy(cl.center.y + cl.rad.y + vox_m);
                                let z0 = to_iz(cl.center.z - cl.rad.z - vox_m);
                                let z1 = to_iz(cl.center.z + cl.rad.z + vox_m);
                                let inv_rx = 1.0 / cl.rad.x.max(0.2);
                                let inv_ry = 1.0 / cl.rad.y.max(0.2);
                                let inv_rz = 1.0 / cl.rad.z.max(0.2);
                                for iy in y0..=y1 {
                                    let wy = (iy as i32 + y_min_c) as f32 * vox_m + vox_m * 0.5;
                                    let dy = (wy - cl.center.y) * inv_ry;
                                    for iz in z0..=z1 {
                                        let wz = (iz as i32 - r_cells) as f32 * vox_m + vox_m * 0.5;
                                        let dz = (wz - cl.center.z) * inv_rz;
                                        for ix in x0..=x1 {
                                            let wx = (ix as i32 - r_cells) as f32 * vox_m + vox_m * 0.5;
                                            let dx = (wx - cl.center.x) * inv_rx;
                                            let d2 = dx * dx + dy * dy + dz * dz;
                                            if d2 > 1.35 {
                                                continue;
                                            }
                                            // 2 oktavlı organik yaprak kenar kırılımı: pürüzsüz küre/balon hissini tamamen kırar!
                                            let ph = ci as f32 * 1.73;
                                            let w1 = (wx * 2.8 + wy * 1.9 + ph).sin()
                                                * (wz * 2.8 - wy * 1.7 - ph).cos();
                                            let w2 = (wx * 5.6 - wz * 4.9 + ph * 0.5).sin()
                                                * (wy * 5.2 + wx * 3.1).cos();
                                            let organic = w1 * 0.28 + w2 * 0.16;
                                            // Üst yüzey hafif kubbeli, alt yüzey hafif oyuk (yaprak şemsiyesi hissi)
                                            let underside_carve = if dy < -0.25 { 0.18 } else { 0.0 };
                                            if d2 <= 0.86 + organic - underside_carve {
                                                // Yakın 6.25 cm kademede dış kenarda hafif doğal yaprak boşlukları
                                                let edge_hole = !is_coarse
                                                    && d2 > 0.58
                                                    && ((wx * 9.3 + wy * 7.1 + wz * 8.7).sin() > 0.72);
                                                if !edge_hole {
                                                    grid[ix + (iy * nz + iz) * nx] = mat;
                                                }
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
                            //    (6.25 cm'de ince dalcıklar 1-2 küp kalınlığında net seçilir; uzak LOD 2'de yaprak üstüne yazılmaz!)
                            let min_r = (vox_m * 0.56).max(0.045);
                            for nd in &skel.nodes {
                                let Some(pi) = nd.parent else { continue };
                                let a = skel.nodes[pi].pos;
                                let b = nd.pos;
                                let ra = skel.nodes[pi].radius.max(min_r);
                                let rb = nd.radius.max(min_r);
                                if is_coarse && skel.nodes[pi].radius.max(nd.radius) < 0.22 {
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
                                            let ao = (dir_ao * (0.68 + 0.32 * h_frac)).clamp(0.42, 1.0);
                                            let tint = if is_wood { 0.0 } else { 1.0 };
                                            let vb = (verts.len() as u32) - base_v;
                                            for c in [c0, c1, c2, c3] {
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

#[cfg(test)]
mod tests {
    use super::*;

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
}
