//! Modüler Biyom Sınıflandırması ve Biyom Özellik (Feature / Prefab) Üreticisi.
//!
//! Her biyom kendi yüzey dokusu, ağaç/kaya tipleri ve bitki dağılımıyla bağımsız olarak
//! zenginleştirilebilir. Şu an 1. Biyom (`TemperateForest` - Ilıman Yeşil Ova & Orman) aktiftir.

use crate::greedy_mesher::{PaddedChunk, PADDED_SIZE};
use crate::material;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BiomeId {
    TemperateForest,
    Taiga,
    Jungle,
    Savanna,
    Desert,
    Tundra,
}

/// İklim parametrelerinden (`abs_lat`, `temp`, `moisture`) tek merkezli biyom seçimi.
#[inline]
pub fn classify_biome(abs_lat: f32, temp: f32, moisture: f32) -> BiomeId {
    if abs_lat > 0.90 || temp < 0.14 {
        BiomeId::Tundra
    } else if moisture < 0.24 && temp > 0.56 {
        BiomeId::Desert
    } else if moisture < 0.36 && temp > 0.48 {
        BiomeId::Savanna
    } else if moisture > 0.56 && temp > 0.62 {
        BiomeId::Jungle
    } else if temp < 0.34 {
        BiomeId::Taiga
    } else {
        BiomeId::TemperateForest
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ForestFeature {
    Oak,
    Birch,
    AutumnOak,
    WeepingWillow,
    FallenLog,
    MossyBoulder,
}

/// 1. Biyom (`TemperateForest`) için hücre tohumuna göre zengin ağaç / kütük / yosunlu kaya seçer.
#[inline]
pub fn pick_temperate_feature(h_feat: f32) -> ForestFeature {
    if h_feat < 0.36 {
        ForestFeature::Oak
    } else if h_feat < 0.62 {
        ForestFeature::Birch
    } else if h_feat < 0.76 {
        ForestFeature::AutumnOak
    } else if h_feat < 0.86 {
        ForestFeature::WeepingWillow
    } else if h_feat < 0.93 {
        ForestFeature::FallenLog
    } else {
        ForestFeature::MossyBoulder
    }
}

/// 1. Biyom için yeni özellikleri (`Birch`, `AutumnOak`, `FallenLog`, `MossyBoulder`) chunk'a işler.
/// `Oak` mevcut ana prefab yolunu kullanabilir veya buradan ortak işlenir.
#[allow(clippy::too_many_arguments)]
pub fn stamp_temperate_feature(
    chunk: &mut PaddedChunk,
    feature: ForestFeature,
    tx: f32,
    ty: f32,
    tz: f32,
    base_x: f32,
    base_y: f32,
    base_z: f32,
    voxel_m: f32,
    tree_h: f32,
    trunk_r: f32,
    yaw: f32,
    lx0: usize,
    lx1: usize,
    ly0: usize,
    ly1: usize,
    lz0: usize,
    lz1: usize,
) {
    let (cy, sy) = (yaw.cos(), yaw.sin());
    for lz in lz0..=lz1 {
        let wz = base_z + (lz as f32 - 0.5) * voxel_m;
        let dz = wz - tz;
        for lx in lx0..=lx1 {
            let wx = base_x + (lx as f32 - 0.5) * voxel_m;
            let dx = wx - tx;
            let r_xz = (dx * dx + dz * dz).sqrt();
            // Kütük için yerel eksen
            let along = dx * cy + dz * sy;
            let perp = -dx * sy + dz * cy;

            for ly in ly0..=ly1 {
                let wy = base_y + (ly as f32 - 0.5) * voxel_m;
                let dy = wy - ty;
                if dy < -0.2 {
                    continue;
                }
                let mat = match feature {
                    ForestFeature::Birch => {
                        let b_trunk_r = (0.19f32).max(voxel_m * 0.52);
                        if dy <= tree_h * 0.72 && r_xz <= b_trunk_r {
                            material::BIRCH_WOOD
                        } else if dy >= tree_h * 0.42 {
                            let c_y = tree_h * 0.70;
                            let cr = 1.85f32;
                            let d0 = ((dx * dx + dz * dz) / (cr * cr))
                                + ((dy - c_y) * (dy - c_y) / (cr * cr * 0.90));
                            let d1 = (((dx - 0.75 * cy) * (dx - 0.75 * cy)
                                + (dz - 0.75 * sy) * (dz - 0.75 * sy))
                                / (cr * cr * 0.52))
                                + ((dy - (c_y + 0.85)) * (dy - (c_y + 0.85)) / (cr * cr * 0.50));
                            if d0 <= 1.0 || d1 <= 1.0 {
                                material::BIRCH_LEAVES
                            } else {
                                material::AIR
                            }
                        } else {
                            material::AIR
                        }
                    }
                    ForestFeature::AutumnOak => {
                        if dy <= tree_h * 0.62 && r_xz <= trunk_r {
                            material::WOOD
                        } else if dy >= tree_h * 0.44 {
                            let c_y = tree_h * 0.72;
                            let cr = 2.25f32;
                            let d0 = ((dx * dx + dz * dz) / (cr * cr))
                                + ((dy - c_y) * (dy - c_y) / (cr * cr * 0.72));
                            if d0 <= 1.0 {
                                material::AUTUMN_LEAVES
                            } else {
                                material::AIR
                            }
                        } else {
                            material::AIR
                        }
                    }
                    ForestFeature::WeepingWillow => {
                        if dy <= tree_h * 0.66 && r_xz <= trunk_r * 1.1 {
                            material::WOOD
                        } else if dy >= tree_h * 0.25 {
                            let c_y = tree_h * 0.72;
                            let cr = 2.65f32;
                            let in_crown = ((dx * dx + dz * dz) / (cr * cr))
                                + ((dy - c_y) * (dy - c_y) / (cr * cr * 0.48))
                                <= 1.0;
                            let hang_ring = r_xz >= cr * 0.62 && r_xz <= cr * 0.98 && dy <= c_y;
                            let hang_strands = ((wx * 2.7).sin() * (wz * 2.7).cos()) > 0.15;
                            if in_crown || (hang_ring && hang_strands) {
                                material::LEAVES
                            } else {
                                material::AIR
                            }
                        } else {
                            material::AIR
                        }
                    }
                    ForestFeature::FallenLog => {
                        let log_r = (0.34f32).max(voxel_m * 0.58);
                        if along.abs() <= 2.3 && (perp * perp + (dy - log_r * 0.7).powi(2)) <= log_r * log_r {
                            if dy > log_r * 1.15 && (along * 3.1).sin() > 0.25 {
                                material::MOSS_STONE
                            } else {
                                material::WOOD
                            }
                        } else {
                            material::AIR
                        }
                    }
                    ForestFeature::MossyBoulder => {
                        let br = (tree_h * 0.65).max(0.75);
                        let d2 = (dx * dx + dz * dz) / (br * br)
                            + (dy - br * 0.35).powi(2) / (br * br * 0.55);
                        if d2 <= 1.0 {
                            if dy > br * 0.55 {
                                material::MOSS_STONE
                            } else {
                                material::STONE
                            }
                        } else {
                            material::AIR
                        }
                    }
                    ForestFeature::Oak => material::AIR,
                };

                if mat != material::AIR && lx < PADDED_SIZE && ly < PADDED_SIZE && lz < PADDED_SIZE {
                    let cur = chunk.get(lx, ly, lz);
                    if cur == material::AIR || cur == material::LEAVES || cur == material::BIRCH_LEAVES {
                        chunk.set(lx, ly, lz, mat);
                    }
                }
            }
        }
    }
}

/// Tüm biyomlarda araziye doğal olarak yerleştirilen `12.5 cm` mikro-voksel dekorasyon ve anıt objeleri.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BiomeProp {
    MushroomCluster,
    Campfire,
    RuinsPillar,
    DesertCairn,
    IceSpire,
    AncientStoneArch,
    WatchtowerRuin,
    GiantGlowingMushroom,
    OasisPalmBoulder,
}

impl BiomeProp {
    pub const fn max_radius_m(self) -> f32 {
        match self {
            Self::MushroomCluster => 1.35,
            Self::Campfire => 1.25,
            Self::RuinsPillar => 1.15,
            Self::DesertCairn => 1.10,
            Self::IceSpire => 1.15,
            Self::AncientStoneArch => 3.20,
            Self::WatchtowerRuin => 2.60,
            Self::GiantGlowingMushroom => 2.80,
            Self::OasisPalmBoulder => 2.80,
        }
    }

    pub const fn max_height_m(self) -> f32 {
        match self {
            Self::MushroomCluster => 1.45,
            Self::Campfire => 0.95,
            Self::RuinsPillar => 3.80,
            Self::DesertCairn => 2.60,
            Self::IceSpire => 3.20,
            Self::AncientStoneArch => 4.50,
            Self::WatchtowerRuin => 5.20,
            Self::GiantGlowingMushroom => 4.80,
            Self::OasisPalmBoulder => 4.80,
        }
    }
}

/// Biyom kimliği ve deterministik `[0..1)` rastgele değerden dekorasyon objesi seçer.
#[inline]
pub fn pick_biome_prop(biome: BiomeId, h_prop: f32) -> Option<BiomeProp> {
    match biome {
        BiomeId::TemperateForest => {
            if h_prop < 0.22 {
                Some(BiomeProp::MushroomCluster)
            } else if h_prop < 0.34 {
                Some(BiomeProp::Campfire)
            } else if h_prop < 0.44 {
                Some(BiomeProp::RuinsPillar)
            } else if h_prop < 0.54 {
                Some(BiomeProp::AncientStoneArch)
            } else if h_prop < 0.62 {
                Some(BiomeProp::WatchtowerRuin)
            } else if h_prop < 0.68 {
                Some(BiomeProp::GiantGlowingMushroom)
            } else {
                None
            }
        }
        BiomeId::Taiga => {
            if h_prop < 0.20 {
                Some(BiomeProp::Campfire)
            } else if h_prop < 0.36 {
                Some(BiomeProp::MushroomCluster)
            } else if h_prop < 0.48 {
                Some(BiomeProp::RuinsPillar)
            } else if h_prop < 0.58 {
                Some(BiomeProp::WatchtowerRuin)
            } else if h_prop < 0.66 {
                Some(BiomeProp::AncientStoneArch)
            } else {
                None
            }
        }
        BiomeId::Jungle => {
            if h_prop < 0.26 {
                Some(BiomeProp::MushroomCluster)
            } else if h_prop < 0.42 {
                Some(BiomeProp::GiantGlowingMushroom)
            } else if h_prop < 0.56 {
                Some(BiomeProp::AncientStoneArch)
            } else if h_prop < 0.68 {
                Some(BiomeProp::RuinsPillar)
            } else {
                None
            }
        }
        BiomeId::Savanna => {
            if h_prop < 0.22 {
                Some(BiomeProp::Campfire)
            } else if h_prop < 0.38 {
                Some(BiomeProp::RuinsPillar)
            } else if h_prop < 0.52 {
                Some(BiomeProp::OasisPalmBoulder)
            } else if h_prop < 0.62 {
                Some(BiomeProp::WatchtowerRuin)
            } else {
                None
            }
        }
        BiomeId::Desert => {
            if h_prop < 0.30 {
                Some(BiomeProp::DesertCairn)
            } else if h_prop < 0.46 {
                Some(BiomeProp::OasisPalmBoulder)
            } else if h_prop < 0.58 {
                Some(BiomeProp::RuinsPillar)
            } else if h_prop < 0.66 {
                Some(BiomeProp::AncientStoneArch)
            } else {
                None
            }
        }
        BiomeId::Tundra => {
            if h_prop < 0.38 {
                Some(BiomeProp::IceSpire)
            } else if h_prop < 0.52 {
                Some(BiomeProp::Campfire)
            } else if h_prop < 0.62 {
                Some(BiomeProp::AncientStoneArch)
            } else {
                None
            }
        }
    }
}

/// Seçilen [`BiomeProp`] nesnesini dünya `(tx, ty, tz)` merkezine `12.5 cm` vokseller halinde basar.
#[allow(clippy::too_many_arguments)]
pub fn stamp_biome_prop(
    chunk: &mut PaddedChunk,
    prop: BiomeProp,
    tx: f32,
    ty: f32,
    tz: f32,
    base_x: f32,
    base_y: f32,
    base_z: f32,
    voxel_m: f32,
    yaw: f32,
) {
    let max_r = prop.max_radius_m();
    let max_h = prop.max_height_m();
    let lx0 = (((tx - max_r - base_x) / voxel_m).floor() as i32 + 1)
        .clamp(0, PADDED_SIZE as i32 - 1) as usize;
    let lx1 = (((tx + max_r - base_x) / voxel_m).ceil() as i32 + 1)
        .clamp(0, PADDED_SIZE as i32 - 1) as usize;
    let lz0 = (((tz - max_r - base_z) / voxel_m).floor() as i32 + 1)
        .clamp(0, PADDED_SIZE as i32 - 1) as usize;
    let lz1 = (((tz + max_r - base_z) / voxel_m).ceil() as i32 + 1)
        .clamp(0, PADDED_SIZE as i32 - 1) as usize;
    let ly0 = (((ty - 0.15 - base_y) / voxel_m).floor() as i32 + 1)
        .clamp(0, PADDED_SIZE as i32 - 1) as usize;
    let ly1 = (((ty + max_h - base_y) / voxel_m).ceil() as i32 + 1)
        .clamp(0, PADDED_SIZE as i32 - 1) as usize;

    let (cy, sy) = (yaw.cos(), yaw.sin());

    for lz in lz0..=lz1 {
        let wz = base_z + (lz as f32 - 0.5) * voxel_m;
        let dz = wz - tz;
        for lx in lx0..=lx1 {
            let wx = base_x + (lx as f32 - 0.5) * voxel_m;
            let dx = wx - tx;
            let rx = dx * cy + dz * sy;
            let rz = -dx * sy + dz * cy;
            let r_xz = (dx * dx + dz * dz).sqrt();

            for ly in ly0..=ly1 {
                let wy = base_y + (ly as f32 - 0.5) * voxel_m;
                let dy = wy - ty;
                if dy < -0.10 {
                    continue;
                }

                let mat = match prop {
                    BiomeProp::MushroomCluster => {
                        // Ana büyük mantar + yanda 2 küçük mantar
                        let m0 = sample_mushroom(rx, dy, rz, 0.95, 0.58, voxel_m);
                        if m0 != material::AIR {
                            m0
                        } else {
                            let m1 = sample_mushroom(rx - 0.62, dy, rz + 0.36, 0.58, 0.36, voxel_m);
                            if m1 != material::AIR {
                                m1
                            } else {
                                sample_mushroom(rx + 0.54, dy, rz - 0.42, 0.48, 0.30, voxel_m)
                            }
                        }
                    }
                    BiomeProp::Campfire => {
                        if dy <= 0.24 && r_xz >= 0.56 && r_xz <= 0.88 {
                            // Taş çember (hafif aralıklı)
                            let ang = rz.atan2(rx);
                            if (ang * 5.0).sin() > -0.65 {
                                material::STONE
                            } else {
                                material::AIR
                            }
                        } else if dy <= 0.26
                            && ((rx.abs() <= 0.55 && rz.abs() <= 0.14)
                                || (rz.abs() <= 0.55 && rx.abs() <= 0.14))
                        {
                            // Çapraz odunlar
                            material::WOOD
                        } else if r_xz <= 0.32 && dy <= 0.34 {
                            // Parlayan köz tabanı
                            material::CAMPFIRE_EMBER
                        } else if r_xz <= 0.16 && dy > 0.34 && dy <= 0.72 {
                            // Yükselen alev dili
                            material::CRYSTAL
                        } else {
                            material::AIR
                        }
                    }
                    BiomeProp::RuinsPillar => {
                        let base_ok = dy <= 0.42 && rx.abs() <= 0.68 && rz.abs() <= 0.68;
                        let shaft_h = 2.6 + (rx * 0.45 + rz * 0.35);
                        let shaft_ok = dy > 0.42 && dy <= shaft_h && rx.abs() <= 0.42 && rz.abs() <= 0.42;
                        if base_ok || shaft_ok {
                            let moss = ((wx * 2.1).sin() * (wy * 1.9).cos() * (wz * 2.3).sin()) > 0.22;
                            if moss {
                                material::MOSS_STONE
                            } else {
                                material::STONE
                            }
                        } else {
                            material::AIR
                        }
                    }
                    BiomeProp::DesertCairn => {
                        // Daralan 4 katlı çöl taş anıtı
                        let tier_r = if dy < 0.55 {
                            0.62
                        } else if dy < 1.15 {
                            0.46
                        } else if dy < 1.75 {
                            0.32
                        } else if dy < 2.25 {
                            0.18
                        } else {
                            0.0
                        };
                        if tier_r > 0.0 && rx.abs() <= tier_r && rz.abs() <= tier_r {
                            if dy > 1.75 {
                                material::SAND
                            } else {
                                material::STONE
                            }
                        } else {
                            material::AIR
                        }
                    }
                    BiomeProp::IceSpire => {
                        let spire_h = 2.85;
                        if dy <= spire_h {
                            let frac = (1.0 - dy / spire_h).clamp(0.0, 1.0);
                            let rad = 0.68 * frac + 0.10;
                            if r_xz <= rad {
                                if r_xz <= rad * 0.42 && dy > 0.4 {
                                    material::CRYSTAL
                                } else {
                                    material::SNOW
                                }
                            } else {
                                material::AIR
                            }
                        } else {
                            material::AIR
                        }
                    }
                    BiomeProp::AncientStoneArch => {
                        let moss = ((wx * 2.3).sin() * (wy * 1.9).cos() * (wz * 2.1).sin()) > 0.20;
                        let stone_mat = if moss {
                            material::MOSS_STONE
                        } else {
                            material::STONE
                        };
                        let in_base = dy <= 0.36 && rx.abs() <= 2.45 && rz.abs() <= 1.25;
                        let in_pillars =
                            dy > 0.36 && dy <= 2.45 && (rx.abs() - 1.65).abs() <= 0.42 && rz.abs() <= 0.50;
                        let arch_dy = dy - 2.35;
                        let arch_r = (rx * rx + arch_dy * arch_dy).sqrt();
                        let in_arch =
                            dy >= 2.20 && arch_r >= 1.32 && arch_r <= 2.15 && rz.abs() <= 0.48;
                        let in_altar = dy > 0.36 && dy <= 0.92 && rx.abs() <= 0.38 && rz.abs() <= 0.38;
                        let in_crystal =
                            dy > 0.92 && dy <= 1.48 && (rx.abs() + rz.abs()) <= 0.28 * (1.55 - dy);
                        if in_crystal {
                            material::CRYSTAL
                        } else if in_base || in_pillars || in_arch || in_altar {
                            stone_mat
                        } else {
                            material::AIR
                        }
                    }
                    BiomeProp::WatchtowerRuin => {
                        let in_plinth = dy <= 0.55 && rx.abs() <= 1.68 && rz.abs() <= 1.68;
                        let is_corner = rx.abs() >= 1.02
                            && rx.abs() <= 1.45
                            && rz.abs() >= 1.02
                            && rz.abs() <= 1.45;
                        // Bir köşe yıkılmış görünüm için daha kısa bırakılır
                        let post_max_h = if rx > 0.0 && rz > 0.0 { 3.15 } else { 4.65 };
                        let in_post = is_corner && dy > 0.55 && dy <= post_max_h;
                        let plank_gap = ((rx * 3.8).sin() * (rz * 2.4).cos()) > -0.62;
                        let in_deck = dy >= 2.15
                            && dy <= 2.42
                            && rx.abs() <= 1.55
                            && rz.abs() <= 1.55
                            && plank_gap;
                        let in_rail = dy >= 3.05
                            && dy <= 3.30
                            && ((rx.abs() >= 1.25 && rx.abs() <= 1.48 && rz.abs() <= 1.35)
                                || (rz.abs() >= 1.25 && rz.abs() <= 1.48 && rx.abs() <= 1.35))
                            && !(rx > 0.4 && rz > 0.4);
                        let in_brazier =
                            dy > 2.42 && dy <= 2.82 && (rx * rx + rz * rz).sqrt() <= 0.32;
                        if in_brazier {
                            material::CAMPFIRE_EMBER
                        } else if in_plinth {
                            if ((wx * 2.0).sin() * (wz * 2.0).cos()) > 0.3 {
                                material::MOSS_STONE
                            } else {
                                material::STONE
                            }
                        } else if in_post || in_deck || in_rail {
                            material::WOOD
                        } else {
                            material::AIR
                        }
                    }
                    BiomeProp::GiantGlowingMushroom => {
                        let curve_x = (dy * 0.75).sin() * 0.24;
                        let sx = rx - curve_x;
                        let sr = (sx * sx + rz * rz).sqrt();
                        let stem_r = 0.46 - (dy / 3.5).clamp(0.0, 1.0) * 0.14;
                        if dy <= 3.35 && sr <= stem_r {
                            material::BIRCH_WOOD
                        } else if dy >= 2.65 && dy <= 4.55 {
                            let cx = rx - 0.20;
                            let cr = (cx * cx + rz * rz).sqrt();
                            let ny = ((dy - 2.75) / 1.75).clamp(0.0, 1.0);
                            let dome_r = 2.35 * (1.0 - ny * ny * 0.82).sqrt();
                            if cr <= dome_r && dy >= 2.75 + (cr / 2.35) * 0.25 {
                                let spot = ((cx * 3.6).sin() * (rz * 3.6).cos()) > 0.62 && ny > 0.35;
                                if spot {
                                    material::CRYSTAL
                                } else {
                                    material::MUSHROOM_CAP
                                }
                            } else if dy < 2.95
                                && cr >= 0.55
                                && cr <= 2.05
                                && ((cx * 5.2).sin() * (rz * 5.2).cos()) > 0.55
                            {
                                material::CRYSTAL
                            } else {
                                material::AIR
                            }
                        } else {
                            material::AIR
                        }
                    }
                    BiomeProp::OasisPalmBoulder => {
                        let b1 = ((rx + 0.75).powi(2) + (rz + 0.45).powi(2)) / 1.15
                            + (dy - 0.35).powi(2) / 0.65;
                        let b2 = ((rx - 0.85).powi(2) + (rz - 0.55).powi(2)) / 0.85
                            + (dy - 0.25).powi(2) / 0.45;
                        let lean_x = (dy / 4.0).clamp(0.0, 1.0).powi(2) * 1.05;
                        let tr = ((rx - lean_x).powi(2) + rz * rz).sqrt();
                        if b1 <= 1.0 || b2 <= 1.0 {
                            if dy > 0.65 {
                                material::SAND
                            } else {
                                material::STONE
                            }
                        } else if dy <= 3.95 && tr <= 0.26 {
                            material::WOOD
                        } else if dy >= 3.35 && dy <= 4.65 {
                            let fx = rx - 1.05;
                            let fz = rz;
                            let fr = (fx * fx + fz * fz).sqrt();
                            let ang = fz.atan2(fx);
                            let frond_wave = (ang * 6.0).cos();
                            let target_y = 4.15 - (fr * 0.38).powi(2) + frond_wave * 0.12;
                            if fr <= 1.85 && frond_wave > 0.18 && (dy - target_y).abs() <= 0.22 {
                                material::LEAVES
                            } else {
                                material::AIR
                            }
                        } else {
                            material::AIR
                        }
                    }
                };

                if mat != material::AIR && lx < PADDED_SIZE && ly < PADDED_SIZE && lz < PADDED_SIZE {
                    let cur = chunk.get(lx, ly, lz);
                    if cur == material::AIR || cur == material::LEAVES || cur == material::BIRCH_LEAVES {
                        chunk.set(lx, ly, lz, mat);
                    }
                }
            }
        }
    }
}

#[inline]
fn sample_mushroom(rx: f32, dy: f32, rz: f32, height_m: f32, cap_r: f32, voxel_m: f32) -> u8 {
    let r2 = rx * rx + rz * rz;
    let stem_r = (cap_r * 0.28).max(voxel_m * 0.55);
    if dy <= height_m * 0.72 && r2 <= stem_r * stem_r {
        return material::BIRCH_WOOD;
    }
    let cap_base = height_m * 0.62;
    if dy >= cap_base && dy <= height_m {
        let ny = (dy - cap_base) / (height_m - cap_base).max(0.1);
        let dome_r = cap_r * (1.0 - ny * ny * 0.72).sqrt();
        if r2 <= dome_r * dome_r {
            // Şapka üstünde beyaz benekler
            let spot = ((rx * 7.5).sin() * (rz * 7.5).cos()) > 0.58 && ny > 0.35;
            return if spot {
                material::BIRCH_WOOD
            } else {
                material::MUSHROOM_CAP
            };
        }
    }
    material::AIR
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_stamp_biome_props_produce_voxels() {
        for prop in [
            BiomeProp::MushroomCluster,
            BiomeProp::Campfire,
            BiomeProp::RuinsPillar,
            BiomeProp::DesertCairn,
            BiomeProp::IceSpire,
            BiomeProp::AncientStoneArch,
            BiomeProp::WatchtowerRuin,
            BiomeProp::GiantGlowingMushroom,
            BiomeProp::OasisPalmBoulder,
        ] {
            let mut chunk = PaddedChunk::new_empty();
            stamp_biome_prop(&mut chunk, prop, 2.0, 0.5, 2.0, 0.0, 0.0, 0.0, 0.125, 0.4);
            let mut count = 0usize;
            for z in 0..PADDED_SIZE {
                for y in 0..PADDED_SIZE {
                    for x in 0..PADDED_SIZE {
                        if chunk.get(x, y, z) != material::AIR {
                            count += 1;
                        }
                    }
                }
            }
            assert!(count > 10, "{prop:?} en az 10 voksel uretmeli, uretilen={count}");
        }
    }
}
