//! Modüler Biyom Sınıflandırması ve Biyom Özellik (Feature / Prefab) Üreticisi.
//!
//! Her biyom kendi yüzey dokusu, ağaç/kaya tipleri ve bitki dağılımıyla bağımsız olarak
//! zenginleştirilebilir. 10 gezegen biyomu (`Plains` .. `Volcanic`) desteklenir.

use crate::greedy_mesher::{PaddedChunk, PADDED_SIZE};
use crate::material;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BiomeId {
    Plains,
    TemperateForest,
    Taiga,
    Swamp,
    Jungle,
    Savanna,
    Desert,
    Badlands,
    Tundra,
    Volcanic,
}

/// İklim parametrelerinden (`abs_lat`, `temp`, `moisture`) tek merkezli biyom seçimi.
#[inline]
pub fn classify_biome(abs_lat: f32, temp: f32, moisture: f32) -> BiomeId {
    match crate::terrain_noise::active_world_gen_config().biome_idx {
        1 => return BiomeId::TemperateForest,
        2 => return BiomeId::Taiga,
        3 => return if moisture < 0.30 { BiomeId::Desert } else { BiomeId::Savanna },
        4 => return BiomeId::Jungle,
        _ => {}
    }
    if abs_lat > 0.955 || temp < 0.16 {
        BiomeId::Tundra
    } else if temp < 0.34 {
        BiomeId::Taiga
    } else if moisture < 0.165 && temp > 0.72 {
        BiomeId::Volcanic
    } else if (abs_lat > 0.44 || temp < 0.72) && moisture < 0.26 && temp > 0.56 {
        BiomeId::Badlands
    } else if moisture < 0.25 && temp > 0.56 {
        BiomeId::Desert
    } else if moisture < 0.36 && temp > 0.48 {
        BiomeId::Savanna
    } else if moisture > 0.56 && temp > 0.62 {
        BiomeId::Jungle
    } else if moisture > 0.64 {
        BiomeId::Swamp
    } else if moisture < 0.48 {
        BiomeId::Plains
    } else {
        BiomeId::TemperateForest
    }
}

/// Biyom sınırlarında 20-30 m'lik beneklenmeler yerine geniş (~220 m) makro kıvrımlı geçişli biyom seçimi.
#[inline]
pub fn classify_biome_dithered(
    abs_lat: f32,
    temp: f32,
    moisture: f32,
    wx: f32,
    wz: f32,
    seed: u64,
) -> BiomeId {
    let dt = (crate::terrain_noise::vnoise2(wx * 0.0042, wz * 0.0042, seed ^ 0xB10E) - 0.5) * 0.026;
    let dm = (crate::terrain_noise::vnoise2(wx * 0.0038, wz * 0.0038, seed ^ 0xB10F) - 0.5) * 0.032;
    classify_biome(
        abs_lat,
        (temp + dt).clamp(0.0, 1.0),
        (moisture + dm).clamp(0.0, 1.0),
    )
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

/// 1. Biyom için yeni özellikleri (`FallenLog`, `MossyBoulder`) chunk'a işler.
/// Ağaç türleri (`Oak`, `Birch`, `AutumnOak`, `WeepingWillow`) `procedural_trees` üzerinden işlenir.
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
    let _ = trunk_r;
    let (cy, sy) = (yaw.cos(), yaw.sin());
    for lz in lz0..=lz1 {
        let wz = base_z + (lz as f32 - 0.5) * voxel_m;
        let dz = wz - tz;
        for lx in lx0..=lx1 {
            let wx = base_x + (lx as f32 - 0.5) * voxel_m;
            let dx = wx - tx;
            // Kütük için yerel eksen
            let along = dx * cy + dz * sy;
            let perp = -dx * sy + dz * cy;

            for ly in ly0..=ly1 {
                let wy = base_y + (ly as f32 - 0.5) * voxel_m;
                let dy = wy - ty;
                if dy < -1.20 {
                    continue;
                }
                let mat = match feature {
                    ForestFeature::FallenLog => {
                        let log_r = (0.34f32).max(voxel_m * 0.58);
                        if dy < 0.0 {
                            if along.abs() <= 2.3 && perp.abs() <= log_r * 0.95 {
                                material::DIRT
                            } else {
                                material::AIR
                            }
                        } else if along.abs() <= 2.3
                            && (perp * perp + (dy - log_r * 0.7).powi(2)) <= log_r * log_r
                        {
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
                        if dy < 0.0 {
                            if (dx * dx + dz * dz) <= br * br * 0.85 {
                                material::STONE
                            } else {
                                material::AIR
                            }
                        } else {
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
                    }
                    ForestFeature::Oak
                    | ForestFeature::Birch
                    | ForestFeature::AutumnOak
                    | ForestFeature::WeepingWillow => material::AIR,
                };

                if mat != material::AIR && lx < PADDED_SIZE && ly < PADDED_SIZE && lz < PADDED_SIZE {
                    let cur = chunk.get(lx, ly, lz);
                    if matches!(
                        cur,
                        material::AIR
                            | material::LEAVES
                            | material::BIRCH_LEAVES
                            | material::AUTUMN_LEAVES
                            | material::CHERRY_LEAVES
                    ) {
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
    SwampCattails,
    BadlandsRedRock,
    VolcanicBasaltSpire,
    PlainsBoulder,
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
            Self::OasisPalmBoulder => 3.20,
            Self::SwampCattails => 1.20,
            Self::BadlandsRedRock => 1.65,
            Self::VolcanicBasaltSpire => 1.45,
            Self::PlainsBoulder => 1.30,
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
            Self::SwampCattails => 1.95,
            Self::BadlandsRedRock => 3.40,
            Self::VolcanicBasaltSpire => 3.60,
            Self::PlainsBoulder => 1.35,
        }
    }
}

/// Biyom kimliği ve deterministik `[0..1)` rastgele değerden dekorasyon objesi seçer.
#[inline]
pub fn pick_biome_prop(biome: BiomeId, h_prop: f32) -> Option<BiomeProp> {
    match biome {
        BiomeId::Plains => {
            if h_prop < 0.24 {
                Some(BiomeProp::PlainsBoulder)
            } else if h_prop < 0.38 {
                Some(BiomeProp::Campfire)
            } else if h_prop < 0.50 {
                Some(BiomeProp::RuinsPillar)
            } else if h_prop < 0.60 {
                Some(BiomeProp::AncientStoneArch)
            } else if h_prop < 0.68 {
                Some(BiomeProp::WatchtowerRuin)
            } else {
                None
            }
        }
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
        BiomeId::Swamp => {
            if h_prop < 0.30 {
                Some(BiomeProp::SwampCattails)
            } else if h_prop < 0.46 {
                Some(BiomeProp::MushroomCluster)
            } else if h_prop < 0.58 {
                Some(BiomeProp::GiantGlowingMushroom)
            } else if h_prop < 0.68 {
                Some(BiomeProp::RuinsPillar)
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
        BiomeId::Badlands => {
            if h_prop < 0.36 {
                Some(BiomeProp::BadlandsRedRock)
            } else if h_prop < 0.52 {
                Some(BiomeProp::DesertCairn)
            } else if h_prop < 0.62 {
                Some(BiomeProp::RuinsPillar)
            } else if h_prop < 0.68 {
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
        BiomeId::Volcanic => {
            if h_prop < 0.44 {
                Some(BiomeProp::VolcanicBasaltSpire)
            } else if h_prop < 0.58 {
                Some(BiomeProp::Campfire)
            } else if h_prop < 0.66 {
                Some(BiomeProp::RuinsPillar)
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
    let ly0 = (((ty - 1.25 - base_y) / voxel_m).floor() as i32 + 1)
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
                if dy < -1.20 {
                    continue;
                }

                // Eğimli arazide yokuş aşağı kenarların havada kalmasını önleyen zemin temeli (`-1.20 <= dy < 0.0`)
                if dy < 0.0 {
                    let fnd = match prop {
                        BiomeProp::MushroomCluster => {
                            if r_xz <= 0.32 { material::BIRCH_WOOD } else { material::AIR }
                        }
                        BiomeProp::Campfire => {
                            if r_xz <= 0.88 { material::STONE } else { material::AIR }
                        }
                        BiomeProp::RuinsPillar => {
                            if rx.abs() <= 0.68 && rz.abs() <= 0.68 { material::STONE } else { material::AIR }
                        }
                        BiomeProp::DesertCairn => {
                            if rx.abs() <= 0.62 && rz.abs() <= 0.62 { material::STONE } else { material::AIR }
                        }
                        BiomeProp::IceSpire => {
                            if r_xz <= 0.78 { material::PACKED_ICE } else { material::AIR }
                        }
                        BiomeProp::AncientStoneArch => {
                            if rx.abs() <= 2.45 && rz.abs() <= 1.25 { material::STONE } else { material::AIR }
                        }
                        BiomeProp::WatchtowerRuin => {
                            if rx.abs() <= 1.68 && rz.abs() <= 1.68 { material::STONE } else { material::AIR }
                        }
                        BiomeProp::GiantGlowingMushroom => {
                            if r_xz <= 0.50 { material::BIRCH_WOOD } else { material::AIR }
                        }
                        BiomeProp::OasisPalmBoulder => {
                            if ((rx + 0.75).powi(2) + (rz + 0.45).powi(2)) <= 1.15
                                || ((rx - 0.85).powi(2) + (rz - 0.55).powi(2)) <= 0.85
                            {
                                material::STONE
                            } else {
                                material::AIR
                            }
                        }
                        BiomeProp::SwampCattails => {
                            if r_xz <= 0.82 { material::MOSS_TURF } else { material::AIR }
                        }
                        BiomeProp::BadlandsRedRock => {
                            if r_xz <= 1.25 { material::RED_SANDSTONE } else { material::AIR }
                        }
                        BiomeProp::VolcanicBasaltSpire => {
                            if r_xz <= 1.12 { material::BASALT } else { material::AIR }
                        }
                        BiomeProp::PlainsBoulder => {
                            if r_xz <= 0.96 { material::STONE } else { material::AIR }
                        }
                    };
                    if fnd != material::AIR && lx < PADDED_SIZE && ly < PADDED_SIZE && lz < PADDED_SIZE {
                        let cur = chunk.get(lx, ly, lz);
                        if matches!(
                            cur,
                            material::AIR
                                | material::LEAVES
                                | material::BIRCH_LEAVES
                                | material::AUTUMN_LEAVES
                                | material::CHERRY_LEAVES
                        ) {
                            chunk.set(lx, ly, lz, fnd);
                        }
                    }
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
                                if r_xz <= rad * 0.42 && dy > 0.35 {
                                    material::ICE_CORE
                                } else if dy < 1.25 {
                                    material::PACKED_ICE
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
                        let in_crystal = dy > 0.92
                            && dy <= 1.48
                            && (rx.abs() + rz.abs()) <= (0.36 * (1.65 - dy)).max(0.18);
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
                        // Bir köşe yıkılmış görünüm için daha kısa bırakılır (ama korkuluk üstünde kalır)
                        let post_max_h = if rx > 0.0 && rz > 0.0 { 3.15 } else { 4.65 };
                        let in_post = is_corner && dy > 0.55 && dy <= post_max_h;
                        let on_joist = rx.abs() <= 0.20
                            || rz.abs() <= 0.20
                            || rx.abs() >= 1.12
                            || rz.abs() >= 1.12;
                        let plank_gap = on_joist || ((rx * 3.8).sin() * (rz * 2.4).cos()) > -0.58;
                        let in_deck = dy >= 2.15
                            && dy <= 2.42
                            && rx.abs() <= 1.55
                            && rz.abs() <= 1.55
                            && plank_gap;
                        // Korkuluklar doğrudan döşeme üstüne (dy = 2.42..2.86) ve köşe direklerine bağlanır
                        let in_rail = dy >= 2.42
                            && dy <= 2.86
                            && ((rx.abs() >= 1.25 && rx.abs() <= 1.48 && rz.abs() <= 1.35)
                                || (rz.abs() >= 1.25 && rz.abs() <= 1.48 && rx.abs() <= 1.35));
                        let brazier_r = (rx * rx + rz * rz).sqrt();
                        let in_brazier_base = dy > 2.42 && dy <= 2.62 && brazier_r <= 0.42;
                        let in_brazier = dy > 2.62 && dy <= 2.88 && brazier_r <= 0.28;
                        if in_brazier {
                            material::CAMPFIRE_EMBER
                        } else if in_brazier_base || in_plinth {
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
                        } else if dy >= 2.68 && dy <= 4.55 {
                            let cx = rx - 0.20;
                            let cr = (cx * cx + rz * rz).sqrt();
                            let ny = ((dy - 2.75) / 1.75).clamp(0.0, 1.0);
                            let dome_r = 2.35 * (1.0 - ny * ny * 0.82).sqrt();
                            let cap_floor = 2.75 + (cr / 2.35) * 0.25;
                            if cr <= dome_r && dy >= cap_floor {
                                let spot = ((cx * 3.6).sin() * (rz * 3.6).cos()) > 0.62 && ny > 0.35;
                                let gill_glow = dy <= cap_floor + 0.18
                                    && cr >= 0.45
                                    && ((cx * 5.2).sin() * (rz * 5.2).cos()) > 0.52;
                                if spot || gill_glow {
                                    material::CRYSTAL
                                } else {
                                    material::MUSHROOM_CAP
                                }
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
                            if fr <= 1.85 && (fr <= 0.42 || frond_wave > 0.14) && (dy - target_y).abs() <= 0.22 {
                                material::LEAVES
                            } else {
                                material::AIR
                            }
                        } else {
                            material::AIR
                        }
                    }
                    BiomeProp::SwampCattails => {
                        let stalk = |ox: f32, oz: f32, h: f32| -> u8 {
                            let d = ((rx - ox).powi(2) + (rz - oz).powi(2)).sqrt();
                            if d <= 0.14 && dy <= h {
                                if dy >= h - 0.34 {
                                    material::WOOD
                                } else {
                                    material::REED_LILY
                                }
                            } else {
                                material::AIR
                            }
                        };
                        if dy <= 0.18 && r_xz <= 0.84 {
                            material::MOSS_TURF
                        } else {
                            let s0 = stalk(0.0, 0.0, 1.75);
                            if s0 != material::AIR {
                                s0
                            } else {
                                let s1 = stalk(0.45, -0.32, 1.45);
                                if s1 != material::AIR {
                                    s1
                                } else {
                                    let s2 = stalk(-0.42, 0.36, 1.55);
                                    if s2 != material::AIR {
                                        s2
                                    } else {
                                        stalk(-0.28, -0.44, 1.30)
                                    }
                                }
                            }
                        }
                    }
                    BiomeProp::BadlandsRedRock => {
                        let p1 = ((rx * rx + rz * rz) / 1.45) + (dy / 3.10).powi(2);
                        let p2 = (((rx - 0.72).powi(2) + (rz + 0.48).powi(2)) / 0.70)
                            + (dy / 1.85).powi(2);
                        if p1 <= 1.0 || p2 <= 1.0 {
                            let band = ((dy * 3.2).floor() as i32).rem_euclid(4);
                            if band == 1 {
                                material::SAND
                            } else if band == 3 {
                                material::STONE
                            } else {
                                material::RED_SANDSTONE
                            }
                        } else {
                            material::AIR
                        }
                    }
                    BiomeProp::VolcanicBasaltSpire => {
                        let spire_h = 3.25;
                        let side_h = 1.85;
                        let in_main = if dy <= spire_h {
                            let frac = (1.0 - dy / spire_h).clamp(0.0, 1.0);
                            r_xz <= 0.82 * frac + 0.14
                        } else {
                            false
                        };
                        let side_r = ((rx + 0.65).powi(2) + (rz - 0.42).powi(2)).sqrt();
                        let in_side = dy <= side_h && side_r <= 0.56 * (1.0 - dy / side_h).clamp(0.0, 1.0) + 0.10;
                        if in_main || in_side {
                            if dy <= 0.55 && r_xz <= 0.36 {
                                material::CAMPFIRE_EMBER
                            } else if dy < 0.42 && r_xz > 0.72 {
                                material::VOLCANIC_SAND
                            } else {
                                material::BASALT
                            }
                        } else {
                            material::AIR
                        }
                    }
                    BiomeProp::PlainsBoulder => {
                        let b1 = (rx * rx + rz * rz) / 0.95 + (dy - 0.25).powi(2) / 0.65;
                        let b2 = ((rx - 0.55).powi(2) + (rz + 0.42).powi(2)) / 0.45
                            + (dy - 0.15).powi(2) / 0.35;
                        if b1 <= 1.0 || b2 <= 1.0 {
                            if dy > 0.62 {
                                material::MOSS_STONE
                            } else {
                                material::STONE
                            }
                        } else {
                            material::AIR
                        }
                    }
                };

                if mat != material::AIR && lx < PADDED_SIZE && ly < PADDED_SIZE && lz < PADDED_SIZE {
                    let cur = chunk.get(lx, ly, lz);
                    if matches!(
                        cur,
                        material::AIR
                            | material::LEAVES
                            | material::BIRCH_LEAVES
                            | material::AUTUMN_LEAVES
                            | material::CHERRY_LEAVES
                    ) {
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
            BiomeProp::SwampCattails,
            BiomeProp::BadlandsRedRock,
            BiomeProp::VolcanicBasaltSpire,
            BiomeProp::PlainsBoulder,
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

        // IceSpire içinde sıcak turuncu CRYSTAL yerine soğuk ICE_CORE bulunmalı
        let mut ice_chunk = PaddedChunk::new_empty();
        stamp_biome_prop(&mut ice_chunk, BiomeProp::IceSpire, 2.0, 1.5, 2.0, 0.0, 0.0, 0.0, 0.125, 0.0);
        let mut has_ice_core = false;
        let mut has_orange_crystal = false;
        for z in 0..PADDED_SIZE {
            for y in 0..PADDED_SIZE {
                for x in 0..PADDED_SIZE {
                    let m = ice_chunk.get(x, y, z);
                    if m == material::ICE_CORE {
                        has_ice_core = true;
                    } else if m == material::CRYSTAL {
                        has_orange_crystal = true;
                    }
                }
            }
        }
        assert!(has_ice_core, "IceSpire soguk ICE_CORE icermeli");
        assert!(!has_orange_crystal, "IceSpire sicak turuncu CRYSTAL icermemeli");
        assert!(BiomeProp::OasisPalmBoulder.max_radius_m() >= 3.2);
    }

    #[test]
    fn test_classify_biome_covers_all_10_biomes_and_props() {
        let samples = [
            (0.97, 0.50, 0.50, BiomeId::Tundra),
            (0.20, 0.10, 0.50, BiomeId::Tundra),
            (0.50, 0.25, 0.50, BiomeId::Taiga),
            (0.10, 0.78, 0.12, BiomeId::Volcanic),
            (0.50, 0.68, 0.20, BiomeId::Badlands),
            (0.35, 0.65, 0.20, BiomeId::Badlands),
            (0.30, 0.78, 0.20, BiomeId::Desert),
            (0.30, 0.55, 0.30, BiomeId::Savanna),
            (0.10, 0.75, 0.70, BiomeId::Jungle),
            (0.40, 0.50, 0.75, BiomeId::Swamp),
            (0.40, 0.50, 0.40, BiomeId::Plains),
            (0.40, 0.50, 0.55, BiomeId::TemperateForest),
        ];
        for &(lat, temp, moist, expected) in &samples {
            assert_eq!(
                classify_biome(lat, temp, moist),
                expected,
                "lat={lat}, temp={temp}, moist={moist}"
            );
        }

        let all_biomes = [
            BiomeId::Plains,
            BiomeId::TemperateForest,
            BiomeId::Taiga,
            BiomeId::Swamp,
            BiomeId::Jungle,
            BiomeId::Savanna,
            BiomeId::Desert,
            BiomeId::Badlands,
            BiomeId::Tundra,
            BiomeId::Volcanic,
        ];
        for &biome in &all_biomes {
            let has_prop = (0..20).any(|i| pick_biome_prop(biome, i as f32 * 0.04).is_some());
            assert!(has_prop, "{biome:?} en az bir dekorasyon objesi secebilmeli");
        }
    }
}
