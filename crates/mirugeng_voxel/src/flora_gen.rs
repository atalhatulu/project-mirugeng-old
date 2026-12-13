//! Biyom-Uyumlu Deterministik Bitki Örtüsü, Orman, Çiçek ve Kaya Dağıtıcısı.
//!
//! Kamera etrafındaki sabit dünya ızgarasında deterministik olarak örnekler üretir:
//! - Yakın (`72 m`): rüzgarda sallanan çimen + kır çiçekleri (gelincik, papatya, sarı düğünçiçeği, lavanta)
//! - Orta (`165 m`): çalılar ve biyoma özgü kayalar
//! - Uzak (`460 m`): tayga çamları, ılıman meşeler, ekvator yağmur ormanı ağaçları, çöl kaktüsleri

use crate::greedy_mesher::{
    sample_landscape_height_m, sample_planet_climate, LANDSCAPE_WATER_Y_M, MICRO_VOXEL_M,
};
use crate::terrain_noise::sample_landscape_full_m;

/// Bitki/ağaç tabanını doğrudan 12.5 cm (`MICRO_VOXEL_M`) voksellerin kesin üst yüzeyine oturtur.
#[inline]
fn exact_voxel_top_12_5cm(surf_h: f32) -> f32 {
    ((surf_h + MICRO_VOXEL_M * 0.5) / MICRO_VOXEL_M).floor() * MICRO_VOXEL_M
}

pub const SPECIES_TREE_BASE: usize = 15;
pub const TREE_LOD_COUNT: usize = crate::procedural_trees::TREE_LOD_COUNT;
pub const SPECIES_PROP_BASE: usize =
    SPECIES_TREE_BASE + crate::procedural_trees::TREE_ATLAS_SLOTS; // 45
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
pub const SPECIES_CREATURE_BASE: usize = SPECIES_OBJ_BASE + 6; // 65
pub const SPECIES_LILYPAD: usize = SPECIES_CREATURE_BASE + 5;
pub const SPECIES_TULIP_CLUSTER: usize = SPECIES_CREATURE_BASE + 6;
pub const SPECIES_VM_BASE: usize = SPECIES_CREATURE_BASE + 7; // 72
pub const SPECIES_TOOL_BASE: usize = SPECIES_VM_BASE;
pub const FLORA_SPECIES_COUNT: usize = SPECIES_VM_BASE + 10; // 82

const _: () = assert!(SPECIES_PROP_BASE == 45);
const _: () = assert!(SPECIES_OBJ_BASE == 59);
const _: () = assert!(SPECIES_CREATURE_BASE == 65);
const _: () = assert!(SPECIES_VM_BASE == 72);
const _: () = assert!(FLORA_SPECIES_COUNT == 82);
/// Çevresel canlıları (kuş, balık, kelebek, yusufçuk, ateşböceği) aç/kapat.
pub const ENABLE_LIVING_CREATURES: bool = true;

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

/// GPU `FloraInstance` ile birebir aynı 32-bayt düzen (`[pos_x, pos_y, pos_z, scale]` + `[yaw, r, g, b]`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct FloraInstanceRaw {
    pub pos_scale: [f32; 4],
    pub rot_color: [f32; 4],
}

#[inline]
fn hash_cell(gx: i32, gz: i32, salt: u64, seed: u64) -> u64 {
    let mut h = (gx as i64 as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (gz as i64 as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9)
        ^ salt
        ^ seed;
    h = (h ^ (h >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h = (h ^ (h >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    h ^ (h >> 31)
}

#[inline]
fn rand_u64(h: &mut u64) -> f32 {
    *h = h.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *h;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    (((z ^ (z >> 31)) >> 40) as f32) / ((1u32 << 24) as f32)
}

/// Orman öbekleri ve doğal çayır açıklıkları için hızlı 2B kümeleme gürültüsü (`0..1`).
#[inline]
fn grove_noise(wx: f32, wz: f32, seed: u64) -> f32 {
    let x = wx * 0.0085;
    let z = wz * 0.0085;
    let ix = x.floor() as i32;
    let iz = z.floor() as i32;
    let fx = x - ix as f32;
    let fz = z - iz as f32;
    let sx = fx * fx * (3.0 - 2.0 * fx);
    let sz = fz * fz * (3.0 - 2.0 * fz);
    let h00 = ((hash_cell(ix, iz, 0x55AA, seed) >> 40) as f32) / ((1u32 << 24) as f32);
    let h10 = ((hash_cell(ix + 1, iz, 0x55AA, seed) >> 40) as f32) / ((1u32 << 24) as f32);
    let h01 = ((hash_cell(ix, iz + 1, 0x55AA, seed) >> 40) as f32) / ((1u32 << 24) as f32);
    let h11 = ((hash_cell(ix + 1, iz + 1, 0x55AA, seed) >> 40) as f32) / ((1u32 << 24) as f32);
    let a = h00 + (h10 - h00) * sx;
    let b = h01 + (h11 - h01) * sx;
    a + (b - a) * sz
}

#[inline]
fn approx_slope(wx: f32, wz: f32, h: f32, step: f32, seed: u64) -> f32 {
    let hx = sample_landscape_height_m(wx + step, wz, seed);
    let hz = sample_landscape_height_m(wx, wz + step, seed);
    ((hx - h).abs() + (hz - h).abs()) / step
}

/// Verilen `(anchor_x, anchor_z)` merkezi etrafında tüm biyom bitki/ağaç/canlı türleri için GPU-Instanced listeler üretir.
pub fn generate_flora_around(
    anchor_x: f64,
    anchor_z: f64,
    seed: u64,
) -> [Vec<FloraInstanceRaw>; FLORA_SPECIES_COUNT] {
    generate_flora_around_quality(anchor_x, anchor_z, seed, 2)
}

/// LOD kalite profiline (`0=DUSUK, 1=ORTA, 2=YUKSEK, 3=COK YUKSEK`) göre bitki, ağaç ve doğa objesi yarıçaplarını ölçekleyerek üretir.
pub fn generate_flora_around_quality(
    anchor_x: f64,
    anchor_z: f64,
    seed: u64,
    lod_quality: u8,
) -> [Vec<FloraInstanceRaw>; FLORA_SPECIES_COUNT] {
    let q = lod_quality.min(3);
    let (rad_cells, bird_rad, tree_rad, tree_max_r, tree_lod0_r, tree_lod1_r, prop_rad, prop_max_r) =
        match q {
            0 => (36i32, 6i32, 24i32, 280.0f32, 32.0f32, 95.0f32, 15i32, 150.0f32),
            1 => (52, 8, 36, 410.0, 42.0, 125.0, 21, 205.0),
            2 => (68, 9, 48, 560.0, 52.0, 155.0, 26, 240.0),
            _ => (86, 11, 60, 680.0, 64.0, 190.0, 32, 305.0),
        };
    let mut lists: [Vec<FloraInstanceRaw>; FLORA_SPECIES_COUNT] = std::array::from_fn(|sp| match sp {
        SPECIES_GRASS => Vec::with_capacity(16384),
        SPECIES_FLOWER => Vec::with_capacity(3072),
        SPECIES_BOULDER => Vec::with_capacity(2048),
        SPECIES_BIRD | SPECIES_CORAL => Vec::with_capacity(256),
        SPECIES_FISH | SPECIES_FIREFLY | SPECIES_KELP => Vec::with_capacity(512),
        s if s >= SPECIES_TREE_BASE => Vec::with_capacity(256),
        _ => Vec::new(),
    });

    // 1. MİKRO-VOKSEL ÇİMEN, ÇİÇEK, EĞRELTİ, SAZLIK & BİYOM KAYALARI
    {
        let cell = 1.80f64;
        let cx0 = (anchor_x / cell).floor() as i32;
        let cz0 = (anchor_z / cell).floor() as i32;
        for dz in -rad_cells..=rad_cells {
            for dx in -rad_cells..=rad_cells {
                if dx * dx + dz * dz > rad_cells * rad_cells {
                    continue;
                }
                let gx = cx0 + dx;
                let gz = cz0 + dz;
                let mut h_rng = hash_cell(gx, gz, 0x1010_2020, seed);
                let jx = rand_u64(&mut h_rng);
                let jz = rand_u64(&mut h_rng);
                let wx = (gx as f64 + jx as f64) * cell;
                let wz = (gz as f64 + jz as f64) * cell;
                let wx_f = wx as f32;
                let wz_f = wz as f32;

                let (surf_h, _, local_water_y) = sample_landscape_full_m(wx_f, wz_f, seed);
                let is_ocean = local_water_y <= LANDSCAPE_WATER_Y_M + 0.5;
                let rx = (wx - anchor_x) as f32;
                let rz = (wz - anchor_z) as f32;

                // Su altı ekosistemi: deniz yosunu (`SPECIES_KELP`), mercan (`SPECIES_CORAL`) ve balık (`SPECIES_FISH`)
                if surf_h < local_water_y - 0.7 {
                    let ground_y = exact_voxel_top_12_5cm(surf_h);
                    let sea_roll = rand_u64(&mut h_rng);
                    let yaw_sea = rand_u64(&mut h_rng) * std::f32::consts::TAU;
                    if surf_h < local_water_y - 1.2 && sea_roll < 0.22 {
                        let k_scale = (0.65 + rand_u64(&mut h_rng) * 0.85)
                            .min((local_water_y - ground_y - 0.25) / 1.45);
                        if k_scale > 0.35 {
                            let kv = 0.85 + rand_u64(&mut h_rng) * 0.30;
                            lists[SPECIES_KELP].push(FloraInstanceRaw {
                                pos_scale: [rx, ground_y, rz, k_scale],
                                rot_color: [yaw_sea, 0.20 * kv, 0.68 * kv, 0.34 * kv],
                            });
                        }
                    } else if is_ocean && surf_h > local_water_y - 8.5 && sea_roll > 0.86 {
                        let cr = rand_u64(&mut h_rng);
                        let c_col = if cr < 0.34 {
                            [0.98, 0.46, 0.44]
                        } else if cr < 0.68 {
                            [0.98, 0.66, 0.26]
                        } else {
                            [0.74, 0.48, 0.94]
                        };
                        let c_scale = 0.75 + rand_u64(&mut h_rng) * 0.65;
                        lists[SPECIES_CORAL].push(FloraInstanceRaw {
                            pos_scale: [rx, ground_y, rz, c_scale],
                            rot_color: [yaw_sea, c_col[0], c_col[1], c_col[2]],
                        });
                    }

                    // Sığ ve sakin sularda yüzen nilüfer + renkli lotus çiçekleri (`SPECIES_LILYPAD`; Bataklıkta çok yoğun!)
                    if surf_h > local_water_y - 3.2 && sea_roll > 0.52 && sea_roll <= 0.86 {
                        let (abs_lat_w, temp_w, moist_w, _) =
                            sample_planet_climate(wx_f, wz_f, surf_h, seed);
                        let biome_w = crate::biome_gen::classify_biome_dithered(
                            abs_lat_w, temp_w, moist_w, wx_f, wz_f, seed,
                        );
                        let allow_lily = if biome_w == crate::biome_gen::BiomeId::Swamp {
                            true
                        } else if biome_w == crate::biome_gen::BiomeId::Tundra
                            || biome_w == crate::biome_gen::BiomeId::Volcanic
                            || temp_w < 0.16
                        {
                            false
                        } else {
                            sea_roll > 0.72
                        };
                        if allow_lily {
                            let lr = rand_u64(&mut h_rng);
                            let l_col = if lr < 0.35 {
                                [1.00, 0.54, 0.76] // Pembe lotus
                            } else if lr < 0.70 {
                                [1.00, 0.96, 0.92] // Beyaz nilüfer
                            } else {
                                [0.98, 0.74, 0.42] // Şeftali lotus
                            };
                            let l_scale = 0.78 + rand_u64(&mut h_rng) * 0.55;
                            lists[SPECIES_LILYPAD].push(FloraInstanceRaw {
                                pos_scale: [rx, local_water_y + 0.01, rz, l_scale],
                                rot_color: [yaw_sea, l_col[0], l_col[1], l_col[2]],
                            });
                        }
                    }

                    if ENABLE_LIVING_CREATURES && surf_h < local_water_y - 1.5 {
                        let fish_prob = rand_u64(&mut h_rng);
                        if fish_prob < 0.045 && (rx * rx + rz * rz) < 95.0 * 95.0 {
                            let depth_span = (local_water_y - 0.5 - (surf_h + 0.5)).max(0.4);
                            let school_cnt = 1 + (rand_u64(&mut h_rng) * 3.0) as usize;
                            for fi in 0..school_cnt {
                                let fy = surf_h + 0.5 + rand_u64(&mut h_rng) * depth_span;
                                let fox = (rand_u64(&mut h_rng) - 0.5) * 1.6;
                                let foz = (rand_u64(&mut h_rng) - 0.5) * 1.6;
                                let f_yaw = rand_u64(&mut h_rng) * std::f32::consts::TAU;
                                let f_scale = 0.72 + rand_u64(&mut h_rng) * 0.55;
                                let fc_r = rand_u64(&mut h_rng);
                                let f_col = if fc_r < 0.38 {
                                    [0.58, 0.78, 0.96] // Gümüş mavi
                                } else if fc_r < 0.72 {
                                    [0.98, 0.56, 0.24] // Mercan turuncusu
                                } else {
                                    [0.96, 0.84, 0.34] // Altın sazan
                                };
                                let _ = fi;
                                lists[SPECIES_FISH].push(FloraInstanceRaw {
                                    pos_scale: [rx + fox, fy, rz + foz, f_scale],
                                    rot_color: [f_yaw, f_col[0], f_col[1], f_col[2]],
                                });
                            }
                        }
                    }
                    continue;
                }

                if surf_h < local_water_y - 0.15 || surf_h > 980.0 {
                    continue;
                }
                let ground_y = exact_voxel_top_12_5cm(surf_h);
                let (abs_lat, temp, moist, _) = sample_planet_climate(wx_f, wz_f, surf_h, seed);
                let biome =
                    crate::biome_gen::classify_biome_dithered(abs_lat, temp, moist, wx_f, wz_f, seed);
                let slope = approx_slope(wx_f, wz_f, surf_h, 1.5, seed);
                if slope > 1.15 {
                    continue;
                }

                let yaw = rand_u64(&mut h_rng) * std::f32::consts::TAU;
                let prob = rand_u64(&mut h_rng);

                // Su kıyısı sazlıkları (`SPECIES_OAK` slotu): gerçek su kenarında (`local_water_y - 0.15 .. +0.85`) kümelenir
                let near_water = surf_h < local_water_y + 2.8;
                let reed_zone =
                    surf_h >= local_water_y - 0.15 && surf_h <= local_water_y + 0.85;
                if reed_zone
                    && slope < 0.72
                    && matches!(
                        biome,
                        crate::biome_gen::BiomeId::Plains
                            | crate::biome_gen::BiomeId::TemperateForest
                            | crate::biome_gen::BiomeId::Swamp
                            | crate::biome_gen::BiomeId::Jungle
                            | crate::biome_gen::BiomeId::Savanna
                            | crate::biome_gen::BiomeId::Taiga
                    )
                {
                    let reed_cluster = grove_noise(wx_f * 2.2, wz_f * 2.2, seed ^ 0x3EED);
                    let (min_cluster, max_prob) = if biome == crate::biome_gen::BiomeId::Swamp {
                        (0.24, 0.64)
                    } else {
                        (0.36, 0.46)
                    };
                    if reed_cluster > min_cluster && prob < max_prob {
                        let scale = 0.78 + rand_u64(&mut h_rng) * 0.62;
                        let r_tint = if biome == crate::biome_gen::BiomeId::Savanna {
                            [1.06, 0.96, 0.74]
                        } else if biome == crate::biome_gen::BiomeId::Swamp {
                            [0.84, 0.96, 0.80]
                        } else {
                            [0.92, 1.02, 0.88]
                        };
                        lists[SPECIES_OAK].push(FloraInstanceRaw {
                            pos_scale: [rx, ground_y, rz, scale],
                            rot_color: [yaw, r_tint[0], r_tint[1], r_tint[2]],
                        });
                        continue;
                    }
                }

                // Su altı/çok alçak kıyıya çimen/çiçek basma
                if surf_h < local_water_y + 0.9 {
                    continue;
                }

                // Biyom-uyumlu kayalar ve çakıllar (`SPECIES_BOULDER`) — dik yamaçlarda daha sık
                let rock_prob = if slope > 0.78 {
                    0.34
                } else if biome == crate::biome_gen::BiomeId::Badlands {
                    0.24
                } else if biome == crate::biome_gen::BiomeId::Volcanic {
                    0.16
                } else if temp < 0.16 || (moist < 0.28 && temp > 0.44) {
                    0.18
                } else if near_water {
                    0.12
                } else {
                    0.06
                };
                if prob < rock_prob {
                    let v = 0.80 + rand_u64(&mut h_rng) * 0.34;
                    let scale = if slope > 0.78 {
                        0.85 + rand_u64(&mut h_rng) * 0.85
                    } else {
                        0.58 + rand_u64(&mut h_rng) * 0.72
                    };
                    let b_col = match biome {
                        crate::biome_gen::BiomeId::Desert | crate::biome_gen::BiomeId::Savanna => {
                            [1.10 * v, 0.92 * v, 0.72 * v] // Sıcak kumtaşı / aşı boyası
                        }
                        crate::biome_gen::BiomeId::Badlands => {
                            [1.16 * v, 0.62 * v, 0.42 * v] // Kızıl kanyon taşı
                        }
                        crate::biome_gen::BiomeId::Volcanic => {
                            [0.34 * v, 0.32 * v, 0.34 * v] // Kömürleşmiş bazalt taşı
                        }
                        crate::biome_gen::BiomeId::Tundra => {
                            [0.90 * v, 0.96 * v, 1.04 * v] // Buzul grisi
                        }
                        crate::biome_gen::BiomeId::Jungle => {
                            [0.72 * v, 0.88 * v, 0.70 * v] // Yosunlu dere taşı
                        }
                        crate::biome_gen::BiomeId::Swamp => {
                            [0.64 * v, 0.76 * v, 0.60 * v] // Koyu yosunlu bataklık taşı
                        }
                        crate::biome_gen::BiomeId::Taiga => {
                            [0.82 * v, 0.85 * v, 0.90 * v] // Soğuk granit
                        }
                        crate::biome_gen::BiomeId::Plains => {
                            [0.96 * v, 0.95 * v, 0.92 * v] // Açık çayır çakılı
                        }
                        crate::biome_gen::BiomeId::TemperateForest => {
                            if near_water {
                                [0.76 * v, 0.90 * v, 0.74 * v]
                            } else {
                                [0.92 * v, 0.92 * v, 0.90 * v]
                            }
                        }
                    };
                    lists[SPECIES_BOULDER].push(FloraInstanceRaw {
                        pos_scale: [rx, ground_y, rz, scale],
                        rot_color: [yaw, b_col[0], b_col[1], b_col[2]],
                    });
                    continue;
                }

                if slope > 0.78 || biome == crate::biome_gen::BiomeId::Volcanic {
                    continue;
                }
                if biome == crate::biome_gen::BiomeId::Tundra || temp < 0.16 {
                    // Tundra ve yüksek alpin: buz-grisi liken/yosun + bordo alpin funda öbekleri
                    if prob < 0.28 && surf_h < 520.0 {
                        let lv = 0.85 + rand_u64(&mut h_rng) * 0.28;
                        if rand_u64(&mut h_rng) < 0.28 {
                            lists[SPECIES_BUSH].push(FloraInstanceRaw {
                                pos_scale: [rx, ground_y, rz, 0.55 + rand_u64(&mut h_rng) * 0.42],
                                rot_color: [yaw, 0.52 * lv, 0.36 * lv, 0.40 * lv], // Alpin bordo funda
                            });
                        } else {
                            lists[SPECIES_GRASS].push(FloraInstanceRaw {
                                pos_scale: [rx, ground_y, rz, 0.52 + rand_u64(&mut h_rng) * 0.38],
                                rot_color: [yaw, 0.48 * lv, 0.58 * lv, 0.54 * lv],
                            });
                        }
                    }
                    continue;
                }
                if biome == crate::biome_gen::BiomeId::Badlands {
                    // Kanyon / Badlands: seyrek kuru çalı, kızıl-altın kuru ot ve dik sukulent öbekleri
                    if prob < 0.18 {
                        let dv = 0.84 + rand_u64(&mut h_rng) * 0.28;
                        let r_b = rand_u64(&mut h_rng);
                        if r_b < 0.52 {
                            lists[SPECIES_BUSH].push(FloraInstanceRaw {
                                pos_scale: [rx, ground_y, rz, 0.56 + rand_u64(&mut h_rng) * 0.44],
                                rot_color: [yaw, 0.78 * dv, 0.56 * dv, 0.34 * dv], // Kuru kanyon çalısı
                            });
                        } else if r_b < 0.84 {
                            lists[SPECIES_GRASS].push(FloraInstanceRaw {
                                pos_scale: [rx, ground_y, rz, 0.54 + rand_u64(&mut h_rng) * 0.38],
                                rot_color: [yaw, 1.14 * dv, 0.86 * dv, 0.44 * dv], // Kuru sarı-kızıl çalı otu
                            });
                        } else {
                            lists[SPECIES_OAK].push(FloraInstanceRaw {
                                pos_scale: [rx, ground_y, rz, 0.64 + rand_u64(&mut h_rng) * 0.42],
                                rot_color: [yaw, 0.34 * dv, 0.58 * dv, 0.28 * dv], // Kuru sukulent
                            });
                        }
                    }
                    continue;
                }
                if biome == crate::biome_gen::BiomeId::Desert || (moist < 0.24 && temp > 0.52) {
                    // Çöl: kuru çalı + kaktüs-yeşili sukulent/saz kümeleri + sıcak kumtaşı çakılları + su kenarı vaha!
                    if surf_h < local_water_y + 3.2 && prob < 0.52 {
                        let ov = 0.88 + rand_u64(&mut h_rng) * 0.24;
                        lists[SPECIES_GRASS].push(FloraInstanceRaw {
                            pos_scale: [rx, ground_y, rz, 0.80 + rand_u64(&mut h_rng) * 0.70],
                            rot_color: [yaw, 0.42 * ov, 0.88 * ov, 0.36 * ov], // Vaha yeşili
                        });
                    } else if prob < 0.24 {
                        let dv = 0.84 + rand_u64(&mut h_rng) * 0.28;
                        let r_d = rand_u64(&mut h_rng);
                        if r_d < 0.34 {
                            // Kaktüs-yeşili dik sukulent öbeği
                            lists[SPECIES_OAK].push(FloraInstanceRaw {
                                pos_scale: [rx, ground_y, rz, 0.72 + rand_u64(&mut h_rng) * 0.55],
                                rot_color: [yaw, 0.26 * dv, 0.62 * dv, 0.26 * dv],
                            });
                        } else if r_d < 0.68 {
                            // Kuru çöl çalısı
                            lists[SPECIES_BUSH].push(FloraInstanceRaw {
                                pos_scale: [rx, ground_y, rz, 0.60 + rand_u64(&mut h_rng) * 0.48],
                                rot_color: [yaw, 0.68 * dv, 0.58 * dv, 0.32 * dv],
                            });
                        } else {
                            // Altın kuru çöl otu
                            lists[SPECIES_GRASS].push(FloraInstanceRaw {
                                pos_scale: [rx, ground_y, rz, 0.58 + rand_u64(&mut h_rng) * 0.42],
                                rot_color: [yaw, 1.18 * dv, 0.96 * dv, 0.52 * dv],
                            });
                        }
                    }
                    continue;
                }

                let grove = grove_noise(wx_f, wz_f, seed);
                let patch = grove_noise(wx_f * 3.1, wz_f * 3.1, seed ^ 0xF10E);
                // Her yeri eşit çimenle kaplamak yerine doğal öbekler + açık çayır boşlukları bırak!
                let (min_patch, min_grove) = if biome == crate::biome_gen::BiomeId::Plains {
                    (0.36, 0.46)
                } else if biome == crate::biome_gen::BiomeId::Swamp {
                    (0.38, 0.46)
                } else {
                    (0.44, 0.52)
                };
                if patch < min_patch && grove < min_grove {
                    continue;
                }
                let density = (0.22 + moist * 0.26 + grove * 0.16).clamp(0.16, 0.56);
                if prob > density {
                    continue;
                }

                let roll = rand_u64(&mut h_rng);
                if ENABLE_LIVING_CREATURES {
                    // Ateş böcekleri (`SPECIES_FIREFLY`): bataklık, orman, yağmur ormanı ve su kıyılarında parlayan böcekler
                    let swamp_firefly = biome == crate::biome_gen::BiomeId::Swamp && roll > 0.78;
                    let forest_firefly = matches!(
                        biome,
                        crate::biome_gen::BiomeId::TemperateForest
                            | crate::biome_gen::BiomeId::Jungle
                            | crate::biome_gen::BiomeId::Taiga
                    ) && (grove > 0.44 || near_water)
                        && roll > 0.915;
                    if (swamp_firefly || forest_firefly) && (rx * rx + rz * rz) < 95.0 * 95.0 {
                        let ff_y = ground_y + 0.65 + rand_u64(&mut h_rng) * 1.85;
                        let ff_scale = 0.85 + rand_u64(&mut h_rng) * 0.55;
                        lists[SPECIES_FIREFLY].push(FloraInstanceRaw {
                            pos_scale: [rx, ff_y, rz, ff_scale],
                            rot_color: [yaw, 0.92, 1.00, 0.36],
                        });
                    }

                    // Su kıyısı yusufçukları (`SPECIES_CACTUS`) ve kelebekler (`SPECIES_JUNGLE`) — doğal ~0.18..0.26 m boyut!
                    if temp > 0.24
                        && surf_h < local_water_y + 4.8
                        && (roll > 0.942
                            || (biome == crate::biome_gen::BiomeId::Swamp && roll > 0.89))
                    {
                        let fly_y = ground_y + 0.55 + rand_u64(&mut h_rng) * 0.9;
                        let d_scale = 0.47 + rand_u64(&mut h_rng) * 0.21;
                        lists[SPECIES_CACTUS].push(FloraInstanceRaw {
                            pos_scale: [rx, fly_y, rz, d_scale],
                            rot_color: [yaw, 0.28, 0.86, 0.74],
                        });
                    } else if matches!(
                        biome,
                        crate::biome_gen::BiomeId::Plains
                            | crate::biome_gen::BiomeId::TemperateForest
                            | crate::biome_gen::BiomeId::Swamp
                            | crate::biome_gen::BiomeId::Jungle
                            | crate::biome_gen::BiomeId::Savanna
                    ) && (roll > 0.935 || (patch > 0.60 && roll > 0.86))
                    {
                        let bp = rand_u64(&mut h_rng);
                        let b_col = if bp < 0.25 {
                            [0.24, 0.72, 1.00]
                        } else if bp < 0.50 {
                            [1.00, 0.56, 0.14]
                        } else if bp < 0.75 {
                            [1.00, 0.92, 0.28]
                        } else {
                            [0.98, 0.55, 0.82]
                        };
                        let fly_y = ground_y + 0.85 + rand_u64(&mut h_rng) * 1.45;
                        let b_scale = 0.39 + rand_u64(&mut h_rng) * 0.175;
                        lists[SPECIES_JUNGLE].push(FloraInstanceRaw {
                            pos_scale: [rx, fly_y, rz, b_scale],
                            rot_color: [yaw, b_col[0], b_col[1], b_col[2]],
                        });
                    }
                }

                // Eğrelti & Çalı öbekleri (`SPECIES_BUSH`): doğal zeytin tonlu, yalnızca koruluk altlarında
                let bush_chance = match biome {
                    crate::biome_gen::BiomeId::Jungle => 0.16,
                    crate::biome_gen::BiomeId::Swamp => 0.14,
                    crate::biome_gen::BiomeId::TemperateForest => 0.11,
                    crate::biome_gen::BiomeId::Taiga => 0.09,
                    crate::biome_gen::BiomeId::Savanna => 0.06,
                    crate::biome_gen::BiomeId::Plains => 0.04,
                    _ => 0.03,
                };
                if (grove > 0.44 || biome == crate::biome_gen::BiomeId::Swamp) && roll < bush_chance {
                    let v = 0.86 + rand_u64(&mut h_rng) * 0.24;
                    let scale = if biome == crate::biome_gen::BiomeId::Jungle {
                        0.72 + rand_u64(&mut h_rng) * 0.60
                    } else {
                        0.66 + rand_u64(&mut h_rng) * 0.54
                    };
                    let f_tint = match biome {
                        crate::biome_gen::BiomeId::Jungle => [0.84 * v, 0.92 * v, 0.62 * v],
                        crate::biome_gen::BiomeId::Swamp => [0.70 * v, 0.86 * v, 0.56 * v],
                        crate::biome_gen::BiomeId::Savanna => [1.08 * v, 0.90 * v, 0.48 * v],
                        crate::biome_gen::BiomeId::Taiga => [0.74 * v, 0.86 * v, 0.68 * v],
                        crate::biome_gen::BiomeId::Plains => [0.96 * v, 1.02 * v, 0.68 * v],
                        _ => [0.90 * v, 0.95 * v, 0.68 * v],
                    };
                    lists[SPECIES_BUSH].push(FloraInstanceRaw {
                        pos_scale: [rx, ground_y, rz, scale],
                        rot_color: [yaw, f_tint[0], f_tint[1], f_tint[2]],
                    });
                } else if matches!(
                    biome,
                    crate::biome_gen::BiomeId::Plains
                        | crate::biome_gen::BiomeId::TemperateForest
                        | crate::biome_gen::BiomeId::Jungle
                        | crate::biome_gen::BiomeId::Savanna
                ) && (patch > 0.66 && roll > 0.86 && roll <= 0.94)
                {
                    // Seyrek doğal kır çiçeği demetleri (konfeti yerine nadir vurgu)
                    let tc = rand_u64(&mut h_rng);
                    let t_col = if tc < 0.28 {
                        [0.88, 0.34, 0.32]
                    } else if tc < 0.56 {
                        [0.92, 0.78, 0.28]
                    } else if tc < 0.80 {
                        [0.92, 0.90, 0.82]
                    } else {
                        [0.64, 0.52, 0.86]
                    };
                    let t_scale = 0.58 + rand_u64(&mut h_rng) * 0.36;
                    lists[SPECIES_TULIP_CLUSTER].push(FloraInstanceRaw {
                        pos_scale: [rx, ground_y, rz, t_scale],
                        rot_color: [yaw, t_col[0], t_col[1], t_col[2]],
                    });
                } else if matches!(
                    biome,
                    crate::biome_gen::BiomeId::TemperateForest
                        | crate::biome_gen::BiomeId::Taiga
                        | crate::biome_gen::BiomeId::Swamp
                        | crate::biome_gen::BiomeId::Jungle
                ) && (grove > 0.58 || biome == crate::biome_gen::BiomeId::Swamp)
                    && roll < bush_chance + 0.014
                {
                    let pal_m = rand_u64(&mut h_rng);
                    let m_tint = if pal_m < 0.35 {
                        [0.92, 0.86, 0.80]
                    } else if pal_m < 0.70 {
                        [0.80, 0.62, 0.44]
                    } else {
                        [0.98, 0.72, 0.56]
                    };
                    let scale = 0.58 + rand_u64(&mut h_rng) * 0.52;
                    let m_var = (rand_u64(&mut h_rng) * (PROP_MUSHROOM_VARIANTS as f32 + 1.0)) as usize;
                    let m_sp = if m_var >= PROP_MUSHROOM_VARIANTS {
                        SPECIES_PINE
                    } else {
                        SPECIES_PROP_MUSHROOM_BASE + m_var
                    };
                    lists[m_sp].push(FloraInstanceRaw {
                        pos_scale: [rx, ground_y, rz, scale],
                        rot_color: [yaw, m_tint[0], m_tint[1], m_tint[2]],
                    });
                } else if temp > 0.26
                    && moist > 0.32
                    && ((biome == crate::biome_gen::BiomeId::Plains && patch > 0.64 && roll < 0.22)
                        || (patch > 0.74 && roll < 0.14))
                {
                    // Kümelenmiş kır çiçekleri: nadir, doğal ölçekli
                    let pal_r = (patch * 0.65 + rand_u64(&mut h_rng) * 0.35).clamp(0.0, 0.999);
                    let tint = if pal_r < 0.35 {
                        [0.92, 0.90, 0.82] // Papatya beyazı
                    } else if pal_r < 0.65 {
                        [0.92, 0.80, 0.30] // Altın sarısı
                    } else if pal_r < 0.85 {
                        [0.68, 0.52, 0.86] // Yumuşak lavanta
                    } else {
                        [0.86, 0.48, 0.62] // Doğal kır pembesi
                    };
                    let scale = 0.64 + rand_u64(&mut h_rng) * 0.40;
                    lists[SPECIES_FLOWER].push(FloraInstanceRaw {
                        pos_scale: [rx, ground_y, rz, scale],
                        rot_color: [yaw, tint[0], tint[1], tint[2]],
                    });
                } else {
                    let v = 0.84 + rand_u64(&mut h_rng) * 0.28;
                    let tint = match biome {
                        crate::biome_gen::BiomeId::Plains => [1.00 * v, 1.04 * v, 0.68 * v],
                        crate::biome_gen::BiomeId::Swamp => [0.72 * v, 0.88 * v, 0.58 * v],
                        crate::biome_gen::BiomeId::Savanna => [1.14 * v, 0.96 * v, 0.52 * v],
                        crate::biome_gen::BiomeId::Taiga => [0.76 * v, 0.88 * v, 0.66 * v],
                        crate::biome_gen::BiomeId::Jungle => [0.88 * v, 0.94 * v, 0.64 * v],
                        _ => [0.94 * v, 0.96 * v, 0.70 * v],
                    };
                    let scale = if biome == crate::biome_gen::BiomeId::Savanna {
                        0.72 + rand_u64(&mut h_rng) * 0.64
                    } else {
                        0.54 + rand_u64(&mut h_rng) * 0.62
                    };
                    lists[SPECIES_GRASS].push(FloraInstanceRaw {
                        pos_scale: [rx, ground_y, rz, scale],
                        rot_color: [yaw, tint[0], tint[1], tint[2]],
                    });
                    // Yalnızca yoğun çayır öbeklerinin merkezinde (< 14 m) tek ek tutam
                    let dist2_g = rx * rx + rz * rz;
                    if patch > 0.68 && dist2_g < 14.0 * 14.0 {
                        let extra_tufts = 1;
                        for _ in 0..extra_tufts {
                            let ox = (rand_u64(&mut h_rng) - 0.5) * 1.45;
                            let oz = (rand_u64(&mut h_rng) - 0.5) * 1.45;
                            let (sub_h, _, sub_water_y) =
                                sample_landscape_full_m(wx_f + ox, wz_f + oz, seed);
                            if sub_h >= sub_water_y + 0.55 {
                                let sub_ground_y = exact_voxel_top_12_5cm(sub_h);
                                let sub_yaw = rand_u64(&mut h_rng) * std::f32::consts::TAU;
                                let sub_scale = 0.55 + rand_u64(&mut h_rng) * 0.95;
                                let sv = 0.82 + rand_u64(&mut h_rng) * 0.34;
                                lists[SPECIES_GRASS].push(FloraInstanceRaw {
                                    pos_scale: [rx + ox, sub_ground_y, rz + oz, sub_scale],
                                    rot_color: [sub_yaw, tint[0] * sv, tint[1] * sv, tint[2] * sv],
                                });
                            }
                        }
                    }
                }
            }
        }
    }

    // 2. GÖKYÜZÜ KUŞ SÜRÜLERİ (`SPECIES_BIRD`, 25..95 m yükseklikte deterministik süzülen sürüler)
    if ENABLE_LIVING_CREATURES {
        let bird_cell = 28.0f64;
        let bx0 = (anchor_x / bird_cell).floor() as i32;
        let bz0 = (anchor_z / bird_cell).floor() as i32;
        for dz in -bird_rad..=bird_rad {
            for dx in -bird_rad..=bird_rad {
                if dx * dx + dz * dz > bird_rad * bird_rad {
                    continue;
                }
                let gx = bx0 + dx;
                let gz = bz0 + dz;
                let mut h_rng = hash_cell(gx, gz, 0xB14D_5EED, seed);
                if rand_u64(&mut h_rng) > 0.24 {
                    continue;
                }
                let wx = (gx as f64 + rand_u64(&mut h_rng) as f64) * bird_cell;
                let wz = (gz as f64 + rand_u64(&mut h_rng) as f64) * bird_cell;
                let wx_f = wx as f32;
                let wz_f = wz as f32;
                let (surf_h, _, local_water_y) = sample_landscape_full_m(wx_f, wz_f, seed);
                let (abs_lat, temp, moist, _) = sample_planet_climate(wx_f, wz_f, surf_h, seed);
                let biome =
                    crate::biome_gen::classify_biome_dithered(abs_lat, temp, moist, wx_f, wz_f, seed);
                if biome == crate::biome_gen::BiomeId::Volcanic
                    && surf_h >= local_water_y + 4.0
                {
                    continue;
                }
                let base_sky_y = surf_h.max(local_water_y) + 25.0 + rand_u64(&mut h_rng) * 70.0;
                let flock_yaw = rand_u64(&mut h_rng) * std::f32::consts::TAU;
                let flock_cnt = 2 + (rand_u64(&mut h_rng) * 3.0) as usize;
                let rx = (wx - anchor_x) as f32;
                let rz = (wz - anchor_z) as f32;

                for bi in 0..flock_cnt {
                    let ox = (bi as f32 - 1.0) * 2.2 + (rand_u64(&mut h_rng) - 0.5) * 2.8;
                    let oz = (bi as f32 * 1.4) + (rand_u64(&mut h_rng) - 0.5) * 2.8;
                    let oy = (rand_u64(&mut h_rng) - 0.5) * 4.5;
                    let b_scale = 0.85 + rand_u64(&mut h_rng) * 0.55;
                    let b_col = if surf_h < local_water_y + 4.0 {
                        [0.96, 0.96, 0.98] // Deniz martısı
                    } else if biome == crate::biome_gen::BiomeId::Jungle {
                        [0.94, 0.34, 0.26] // Tropik papağan
                    } else {
                        [0.34, 0.30, 0.28] // Orman şahini / kuzgun
                    };
                    lists[SPECIES_BIRD].push(FloraInstanceRaw {
                        pos_scale: [rx + ox, base_sky_y + oy, rz + oz, b_scale],
                        rot_color: [flock_yaw + (rand_u64(&mut h_rng) - 0.5) * 0.3, b_col[0], b_col[1], b_col[2]],
                    });
                }
            }
        }
    }

    // 3. BAĞIMSIZ ATOMİK ÇOK-LOD'LU VOKSEL AĞAÇLAR (0..560 m):
    // Her ağaç arazi chunk'larından bağımsız tek örnek olarak yerleştirilir; mesafeye göre
    // tüm ağaç için TEK bir voksel LOD (0: 20 cm, 1: 40 cm, 2: 80 cm) seçilir -> sıfır bölünme!
    {
        use crate::biome_gen::{classify_biome_dithered, BiomeId};
        use crate::procedural_trees::tree_kind_index;

        let tree_cell = 10.5f64;
        let tcx0 = (anchor_x / tree_cell).floor() as i32;
        let tcz0 = (anchor_z / tree_cell).floor() as i32;
        for dz in -tree_rad..=tree_rad {
            for dx in -tree_rad..=tree_rad {
                if dx * dx + dz * dz > tree_rad * tree_rad {
                    continue;
                }
                let gx = tcx0 + dx;
                let gz = tcz0 + dz;
                let mut h_rng = hash_cell(gx, gz, 0x7A3E_0001, seed);
                let h0 = rand_u64(&mut h_rng);
                let jx = (rand_u64(&mut h_rng) - 0.5) * 6.0;
                let jz = (rand_u64(&mut h_rng) - 0.5) * 6.0;
                let wx = (((gx as f64 + 0.5) * tree_cell + jx as f64) * 8.0).round() * 0.125;
                let wz = (((gz as f64 + 0.5) * tree_cell + jz as f64) * 8.0).round() * 0.125;
                let wx_f = wx as f32;
                let wz_f = wz as f32;

                // Lay of the Land / Valheim tarzı makro orman kümeleme + açık çayır boşlukları:
                // Not: `grove_noise` içeride zaten `0.0085` (~118 m dalga boyu) uygular!
                // Açık çayır (<0.38 -> 0 ağaç), orman kenarı (0.38..0.52 -> %32), sık orman kümesi (>=0.52 -> %82)!
                let forest_density = grove_noise(wx_f, wz_f, seed ^ 0xF0E5);
                if forest_density < 0.38 && h0 < 0.46 {
                    continue;
                }
                let min_h0 = if forest_density < 0.52 { 0.68 } else { 0.18 };
                if forest_density >= 0.38 && h0 < min_h0 {
                    continue;
                }

                // Doğuş noktasını açık bırak
                if wx_f * wx_f + wz_f * wz_f < 49.0 {
                    continue;
                }

                let rx = (wx - anchor_x) as f32;
                let rz = (wz - anchor_z) as f32;
                let dist2 = rx * rx + rz * rz;
                if dist2 > tree_max_r * tree_max_r {
                    continue;
                }

                let (surf_h, _, local_water_y) = sample_landscape_full_m(wx_f, wz_f, seed);
                if surf_h < local_water_y + 1.2 || surf_h > 1020.0 {
                    continue;
                }
                let slope = approx_slope(wx_f, wz_f, surf_h, 1.5, seed);
                if slope > 0.95 {
                    continue;
                }
                let (abs_lat, temp, moist, _) = sample_planet_climate(wx_f, wz_f, surf_h, seed);
                let biome = classify_biome_dithered(abs_lat, temp, moist, wx_f, wz_f, seed);
                let h_feat = rand_u64(&mut h_rng);
                if forest_density < 0.38
                    && !(biome == BiomeId::Desert && surf_h < local_water_y + 5.5)
                {
                    continue;
                }
                let Some(kind) = pick_tree_kind_for_biome(
                    biome,
                    surf_h,
                    local_water_y,
                    temp,
                    moist,
                    h0,
                    h_feat,
                ) else {
                    continue;
                };

                let lod_idx = if dist2 < tree_lod0_r * tree_lod0_r {
                    0usize
                } else if dist2 < tree_lod1_r * tree_lod1_r {
                    1usize
                } else {
                    2usize
                };
                let sp = SPECIES_TREE_BASE + tree_kind_index(kind) * TREE_LOD_COUNT + lod_idx;
                // 90° katları + 1.0 ölçek + 12.5 cm ızgara hizası: ilk vuruşta 0 şekil değişimi, %100 tam voksel kutuları!
                let yaw = ((rand_u64(&mut h_rng) * 4.0) as u32 & 3) as f32 * std::f32::consts::FRAC_PI_2;
                let scale = 1.0f32;
                let tint_r = 0.90 + rand_u64(&mut h_rng) * 0.20;
                let tint_g = 0.90 + rand_u64(&mut h_rng) * 0.20;
                let tint_b = 0.90 + rand_u64(&mut h_rng) * 0.20;
                let base_y = exact_voxel_top_12_5cm(surf_h) - 0.25;

                lists[sp].push(FloraInstanceRaw {
                    pos_scale: [rx, base_y, rz, scale],
                    rot_color: [yaw, tint_r, tint_g, tint_b],
                });
            }
        }
    }

    // 4. HARİCİ PROSEDÜREL DOĞA OBJELERİ (Kaktüs, Biyom Kayası, Orman Mantarı, Devrik Kütük — 0..240 m):
    // Arazi chunk geometrisini asla bölmeden her birine farklı varyant, yön, ölçek ve renk tonu verir.
    {
        use crate::biome_gen::{classify_biome_dithered, BiomeId};

        let prop_cell = 9.0f64;
        let pcx0 = (anchor_x / prop_cell).floor() as i32;
        let pcz0 = (anchor_z / prop_cell).floor() as i32;
        for dz in -prop_rad..=prop_rad {
            for dx in -prop_rad..=prop_rad {
                if dx * dx + dz * dz > prop_rad * prop_rad {
                    continue;
                }
                let gx = pcx0 + dx;
                let gz = pcz0 + dz;
                let mut h_rng = hash_cell(gx, gz, 0x9F11_C4C7, seed);
                let p0 = rand_u64(&mut h_rng);
                if p0 < 0.62 {
                    continue;
                }
                let jx = (rand_u64(&mut h_rng) - 0.5) * 6.4;
                let jz = (rand_u64(&mut h_rng) - 0.5) * 6.4;
                let wx = (gx as f64 + 0.5) * prop_cell + jx as f64;
                let wz = (gz as f64 + 0.5) * prop_cell + jz as f64;
                let wx_f = wx as f32;
                let wz_f = wz as f32;
                if wx_f * wx_f + wz_f * wz_f < 36.0 {
                    continue;
                }
                let rx = (wx - anchor_x) as f32;
                let rz = (wz - anchor_z) as f32;
                if rx * rx + rz * rz > prop_max_r * prop_max_r {
                    continue;
                }
                let (surf_h, _, local_water_y) = sample_landscape_full_m(wx_f, wz_f, seed);
                if surf_h < local_water_y + 1.1 || surf_h > 960.0 {
                    continue;
                }
                let slope = approx_slope(wx_f, wz_f, surf_h, 1.5, seed);
                if slope > 0.85 {
                    continue;
                }
                let (abs_lat, temp, moist, _) = sample_planet_climate(wx_f, wz_f, surf_h, seed);
                let biome = classify_biome_dithered(abs_lat, temp, moist, wx_f, wz_f, seed);
                let yaw = rand_u64(&mut h_rng) * std::f32::consts::TAU;
                let v_pick = rand_u64(&mut h_rng);
                let c_var = 0.84 + rand_u64(&mut h_rng) * 0.28;
                let base_y = exact_voxel_top_12_5cm(surf_h) - 0.04;

                match biome {
                    BiomeId::Desert => {
                        if slope < 0.52 && p0 > 0.80 {
                            let cv = ((v_pick * PROP_CACTUS_VARIANTS as f32) as usize)
                                % PROP_CACTUS_VARIANTS;
                            let sc = 0.78 + rand_u64(&mut h_rng) * 0.52;
                            lists[SPECIES_PROP_CACTUS_BASE + cv].push(FloraInstanceRaw {
                                pos_scale: [rx, base_y, rz, sc],
                                rot_color: [yaw, 0.90 * c_var, 1.04 * c_var, 0.86 * c_var],
                            });
                        } else if p0 > 0.72 {
                            let rv = if v_pick > 0.55 { 2 } else { (v_pick * 3.0) as usize % 3 };
                            let sc = 0.70 + rand_u64(&mut h_rng) * 0.65;
                            lists[SPECIES_PROP_ROCK_BASE + rv].push(FloraInstanceRaw {
                                pos_scale: [rx, base_y, rz, sc],
                                rot_color: [yaw, 1.08 * c_var, 0.90 * c_var, 0.68 * c_var],
                            });
                        }
                    }
                    BiomeId::Badlands => {
                        if p0 > 0.70 {
                            let rv = if v_pick > 0.45 { 2 } else { 3 };
                            let sc = 0.75 + rand_u64(&mut h_rng) * 0.85;
                            lists[SPECIES_PROP_ROCK_BASE + rv].push(FloraInstanceRaw {
                                pos_scale: [rx, base_y, rz, sc],
                                rot_color: [yaw, 1.16 * c_var, 0.60 * c_var, 0.42 * c_var],
                            });
                        }
                    }
                    BiomeId::Volcanic => {
                        if p0 > 0.68 {
                            let rv = if v_pick > 0.40 { 3 } else { 1 };
                            let sc = 0.80 + rand_u64(&mut h_rng) * 0.95;
                            lists[SPECIES_PROP_ROCK_BASE + rv].push(FloraInstanceRaw {
                                pos_scale: [rx, base_y, rz, sc],
                                rot_color: [yaw, 0.34 * c_var, 0.32 * c_var, 0.35 * c_var],
                            });
                        }
                    }
                    BiomeId::Tundra => {
                        if p0 > 0.74 {
                            let rv = if v_pick > 0.60 { 3 } else { 0 };
                            let sc = 0.75 + rand_u64(&mut h_rng) * 0.85;
                            let tint = if rv == 3 {
                                [0.76 * c_var, 0.90 * c_var, 1.06 * c_var]
                            } else {
                                [0.84 * c_var, 0.88 * c_var, 0.94 * c_var]
                            };
                            lists[SPECIES_PROP_ROCK_BASE + rv].push(FloraInstanceRaw {
                                pos_scale: [rx, base_y, rz, sc],
                                rot_color: [yaw, tint[0], tint[1], tint[2]],
                            });
                        }
                    }
                    BiomeId::TemperateForest | BiomeId::Swamp | BiomeId::Taiga | BiomeId::Jungle => {
                        let grove = grove_noise(wx_f, wz_f, seed);
                        if slope < 0.38 && p0 > 0.88 && (grove > 0.46 || biome == BiomeId::Swamp) {
                            let lv = ((v_pick * PROP_LOG_VARIANTS as f32) as usize)
                                % PROP_LOG_VARIANTS;
                            let sc = 0.85 + rand_u64(&mut h_rng) * 0.32;
                            lists[SPECIES_PROP_LOG_BASE + lv].push(FloraInstanceRaw {
                                pos_scale: [rx, base_y, rz, sc],
                                rot_color: [yaw, 0.94 * c_var, 0.96 * c_var, 0.88 * c_var],
                            });
                        } else if p0 > 0.82 && grove > 0.44 {
                            let mv = ((v_pick * PROP_MUSHROOM_VARIANTS as f32) as usize)
                                % PROP_MUSHROOM_VARIANTS;
                            let sc = 0.80 + rand_u64(&mut h_rng) * 0.60;
                            let mtint = if mv == 3 {
                                [0.88, 0.82, 0.62]
                            } else {
                                [0.96 * c_var, 0.88 * c_var, 0.84 * c_var]
                            };
                            lists[SPECIES_PROP_MUSHROOM_BASE + mv].push(FloraInstanceRaw {
                                pos_scale: [rx, base_y, rz, sc],
                                rot_color: [yaw, mtint[0], mtint[1], mtint[2]],
                            });
                        } else if p0 > 0.72 {
                            let rv = ((v_pick * 3.0) as usize) % 3;
                            let sc = 0.72 + rand_u64(&mut h_rng) * 0.75;
                            let rtint = if biome == BiomeId::Swamp || biome == BiomeId::Jungle {
                                [0.68 * c_var, 0.82 * c_var, 0.62 * c_var]
                            } else {
                                [0.82 * c_var, 0.84 * c_var, 0.82 * c_var]
                            };
                            lists[SPECIES_PROP_ROCK_BASE + rv].push(FloraInstanceRaw {
                                pos_scale: [rx, base_y, rz, sc],
                                rot_color: [yaw, rtint[0], rtint[1], rtint[2]],
                            });
                        }
                    }
                    BiomeId::Savanna | BiomeId::Plains => {
                        if p0 > 0.78 {
                            let rv = ((v_pick * 3.0) as usize) % 3;
                            let sc = 0.65 + rand_u64(&mut h_rng) * 0.60;
                            let rtint = if biome == BiomeId::Savanna {
                                [1.06 * c_var, 0.92 * c_var, 0.72 * c_var]
                            } else {
                                [0.92 * c_var, 0.92 * c_var, 0.90 * c_var]
                            };
                            lists[SPECIES_PROP_ROCK_BASE + rv].push(FloraInstanceRaw {
                                pos_scale: [rx, base_y, rz, sc],
                                rot_color: [yaw, rtint[0], rtint[1], rtint[2]],
                            });
                        }
                    }
                }
            }
        }
    }

    lists
}

#[allow(clippy::too_many_arguments)]
fn pick_tree_kind_for_biome(
    biome: crate::biome_gen::BiomeId,
    surf_h: f32,
    local_water_y: f32,
    temp: f32,
    moist: f32,
    h0: f32,
    h_feat: f32,
) -> Option<crate::procedural_trees::ProcTreeKind> {
    use crate::biome_gen::{pick_temperate_feature, BiomeId, ForestFeature};
    use crate::procedural_trees::ProcTreeKind;

    match biome {
        BiomeId::Plains => {
            if h0 < 0.78 {
                None
            } else if h_feat < 0.32 {
                Some(ProcTreeKind::Cherry)
            } else {
                Some(ProcTreeKind::Oak)
            }
        }
        BiomeId::TemperateForest => match pick_temperate_feature(h_feat) {
            ForestFeature::Oak => {
                if h0 > 0.76 {
                    Some(ProcTreeKind::Cherry)
                } else {
                    Some(ProcTreeKind::Oak)
                }
            }
            ForestFeature::Birch => Some(ProcTreeKind::Birch),
            ForestFeature::AutumnOak => Some(ProcTreeKind::AutumnOak),
            ForestFeature::WeepingWillow => Some(ProcTreeKind::WeepingWillow),
            _ => None,
        },
        BiomeId::Taiga => {
            if h_feat < 0.18 {
                Some(ProcTreeKind::Birch)
            } else if h_feat < 0.44 {
                Some(ProcTreeKind::Redwood)
            } else {
                Some(ProcTreeKind::Pine)
            }
        }
        BiomeId::Swamp => {
            if h_feat < 0.86 {
                Some(ProcTreeKind::WeepingWillow)
            } else {
                Some(ProcTreeKind::Oak)
            }
        }
        BiomeId::Jungle => {
            if surf_h < local_water_y + 4.8 && h_feat < 0.28 {
                Some(ProcTreeKind::Palm)
            } else if h_feat < 0.78 {
                Some(ProcTreeKind::Jungle)
            } else {
                Some(ProcTreeKind::WeepingWillow)
            }
        }
        BiomeId::Savanna => {
            if h0 < 0.70 {
                None
            } else {
                Some(ProcTreeKind::Acacia)
            }
        }
        BiomeId::Desert => {
            if surf_h < local_water_y + 5.5
                && (local_water_y <= LANDSCAPE_WATER_Y_M + 0.5 || moist > 0.16)
                && h0 > 0.45
            {
                Some(ProcTreeKind::Palm)
            } else {
                None
            }
        }
        BiomeId::Tundra => {
            if h0 > 0.88 && temp > 0.08 && surf_h < 340.0 {
                Some(ProcTreeKind::Pine)
            } else {
                None
            }
        }
        BiomeId::Badlands | BiomeId::Volcanic => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_flora_gen_produces_plants_and_living_creatures() {
        let seed = 421337u64;
        // Okyanus üzerinde canlılar ENABLE_LIVING_CREATURES ayarına göre üretilir veya askıda kalır
        let planet_r = crate::active_world_gen_config().planet_radius_m();
        let max_span = planet_r * std::f32::consts::PI;
        const GOLDEN_ANGLE: f32 = 2.399_963_2;
        let mut ocean_pos = None;
        let total = 512usize;
        for i in 0..total {
            let frac = ((i as f32 + 0.5) / total as f32).sqrt();
            let r = frac * max_span;
            let theta = i as f32 * GOLDEN_ANGLE;
            let wx = theta.cos() * r;
            let wz = theta.sin() * r;
            let h = sample_landscape_height_m(wx, wz, seed);
            if h < LANDSCAPE_WATER_Y_M - 3.0 {
                ocean_pos = Some((wx as f64, wz as f64));
                break;
            }
        }
        let ocean_pos = ocean_pos.expect("En az bir okyanus bolgesi bulunmali");
        let ocean_lists = generate_flora_around(ocean_pos.0, ocean_pos.1, seed);
        if ENABLE_LIVING_CREATURES {
            assert!(
                !ocean_lists[SPECIES_BIRD].is_empty(),
                "Gokyuzunde kus suruleri uretilmeli"
            );
        } else {
            assert!(ocean_lists[SPECIES_BIRD].is_empty());
            assert!(ocean_lists[SPECIES_FISH].is_empty());
            assert!(ocean_lists[SPECIES_FIREFLY].is_empty());
            assert!(ocean_lists[SPECIES_JUNGLE].is_empty());
            assert!(ocean_lists[SPECIES_CACTUS].is_empty());
        }

        // Kara üzerinde çimen ve bitki örtüsü üretildiğini doğrula
        let mut land_pos = None;
        'search: for iz in 0..80 {
            for ix in 0..80 {
                let wx = (ix as f32 - 40.0) * 12_000.0;
                let wz = (iz as f32 - 40.0) * 12_000.0;
                let h = sample_landscape_height_m(wx, wz, seed);
                if h > LANDSCAPE_WATER_Y_M + 2.0 && h < 500.0 {
                    let (_, temp, moist, _) = sample_planet_climate(wx, wz, h, seed);
                    if temp > 0.25 && moist > 0.35 {
                        land_pos = Some((wx as f64, wz as f64));
                        break 'search;
                    }
                }
            }
        }
        let land_pos = land_pos.expect("En az bir yesil kara bolgesi bulunmali");
        let land_lists = generate_flora_around(land_pos.0, land_pos.1, seed);
        assert!(
            !land_lists[SPECIES_GRASS].is_empty(),
            "Kara uzerinde cimen ornekleri uretilmeli"
        );
        let total_trees: usize = (SPECIES_TREE_BASE..FLORA_SPECIES_COUNT)
            .map(|sp| land_lists[sp].len())
            .sum();
        assert!(
            total_trees > 0,
            "Kara uzerinde bagimsiz cok-LOD'lu voksel agaclar uretilmeli"
        );
        let baked = crate::procedural_trees::bake_procedural_tree_lod_meshes();
        for ki in 0..crate::procedural_trees::TREE_KIND_COUNT {
            let c0 = baked.ranges[ki * TREE_LOD_COUNT].index_count;
            let c1 = baked.ranges[ki * TREE_LOD_COUNT + 1].index_count;
            let c2 = baked.ranges[ki * TREE_LOD_COUNT + 2].index_count;
            assert!(
                c0 > c1 && c1 > c2 && c2 > 0,
                "Tur {ki} icin LOD indeks sayisi azalmali: {c0} > {c1} > {c2} > 0"
            );
        }
        if ENABLE_LIVING_CREATURES {
            assert!(
                !land_lists[SPECIES_BIRD].is_empty(),
                "Kara uzerinde de kus suruleri uretilmeli"
            );
        } else {
            assert!(land_lists[SPECIES_BIRD].is_empty());
        }
    }

    #[test]
    fn test_flora_gen_covers_all_10_biomes_and_10_tree_kinds() {
        use crate::biome_gen::{classify_biome, BiomeId};
        use crate::procedural_trees::{tree_kind_index, ALL_TREE_KINDS, ProcTreeKind, TREE_KIND_COUNT};

        assert_eq!(TREE_KIND_COUNT, 10);
        assert_eq!(SPECIES_PROP_BASE, 45);
        assert_eq!(PROP_SPECIES_COUNT, 14);
        assert_eq!(SPECIES_OBJ_BASE, 59);
        assert_eq!(SPECIES_CREATURE_BASE, 65);
        assert_eq!(SPECIES_VM_BASE, 72);
        assert_eq!(FLORA_SPECIES_COUNT, 82);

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

        // 1. Tüm 10 biyom için ağaç eşlemesinin ve tüm 10 ağaç türünün kapsandığını doğrula
        let mut seen_trees = [false; TREE_KIND_COUNT];
        for &b in &all_biomes {
            for i in 0..40 {
                let h0 = 0.50 + (i as f32 / 40.0) * 0.49;
                for j in 0..20 {
                    let h_feat = (j as f32 + 0.25) / 20.0;
                    if let Some(kind) = pick_tree_kind_for_biome(
                        b,
                        LANDSCAPE_WATER_Y_M + 2.0,
                        LANDSCAPE_WATER_Y_M,
                        0.55,
                        0.45,
                        h0,
                        h_feat,
                    ) {
                        seen_trees[tree_kind_index(kind)] = true;
                    }
                }
            }
        }
        for (idx, kind) in ALL_TREE_KINDS.iter().enumerate() {
            assert!(seen_trees[idx], "{kind:?} en az bir biyomda secilmeli");
        }
        // Özel yerleşim kuralları: Badlands ve Volcanic ağaç üretmemeli, Taiga Redwood, Swamp WeepingWillow, Plains/TemperateForest Cherry, Desert/Jungle kıyı Palm
        assert!(pick_tree_kind_for_biome(
            BiomeId::Badlands,
            100.0,
            LANDSCAPE_WATER_Y_M,
            0.7,
            0.2,
            0.95,
            0.5,
        )
        .is_none());
        assert!(pick_tree_kind_for_biome(
            BiomeId::Volcanic,
            100.0,
            LANDSCAPE_WATER_Y_M,
            0.8,
            0.1,
            0.95,
            0.5,
        )
        .is_none());
        assert_eq!(
            pick_tree_kind_for_biome(
                BiomeId::Taiga,
                100.0,
                LANDSCAPE_WATER_Y_M,
                0.25,
                0.5,
                0.80,
                0.30,
            ),
            Some(ProcTreeKind::Redwood)
        );
        assert_eq!(
            pick_tree_kind_for_biome(
                BiomeId::Desert,
                LANDSCAPE_WATER_Y_M + 2.0,
                LANDSCAPE_WATER_Y_M,
                0.75,
                0.20,
                0.70,
                0.50,
            ),
            Some(ProcTreeKind::Palm)
        );

        // 2. Gerçek dünya koordinatlarında tüm 10 biyomu bul ve generate_flora_around çıktılarını doğrula
        let seed = crate::DEFAULT_WORLD_SEED;
        let planet_r = crate::active_world_gen_config().planet_radius_m();
        let max_span = planet_r * std::f32::consts::PI;
        const GOLDEN_ANGLE: f32 = 2.399_963_2;
        let mut found_coords: [Option<(f64, f64)>; 10] = [None; 10];
        let total = 2048usize;
        for i in 0..total {
            let frac = ((i as f32 + 0.5) / total as f32).sqrt();
            let r = frac * max_span;
            let theta = i as f32 * GOLDEN_ANGLE;
            let wx = theta.cos() * r;
            let wz = theta.sin() * r;
            let h = sample_landscape_height_m(wx, wz, seed);
            if h < LANDSCAPE_WATER_Y_M + 2.0 {
                continue;
            }
            let (abs_lat, temp, moist, _) = sample_planet_climate(wx, wz, h, seed);
            let b = classify_biome(abs_lat, temp, moist);
            let bi = all_biomes.iter().position(|&x| x == b).unwrap();
            if found_coords[bi].is_none() {
                found_coords[bi] = Some((wx as f64, wz as f64));
                if found_coords.iter().all(|c| c.is_some()) {
                    break;
                }
            }
        }

        for (bi, &b) in all_biomes.iter().enumerate() {
            let (wx, wz) = found_coords[bi].unwrap_or_else(|| {
                panic!("{b:?} biyomu DEFAULT_WORLD_SEED uzerinde bulunamadi");
            });
            let lists = generate_flora_around(wx, wz, seed);
            match b {
                BiomeId::Volcanic => {
                    assert!(
                        !lists[SPECIES_BOULDER].is_empty(),
                        "Volcanic biyomda bazalt kayalar uretilmeli"
                    );
                }
                BiomeId::Badlands => {
                    assert!(
                        !lists[SPECIES_BOULDER].is_empty(),
                        "Badlands biyomda kizil kayalar uretilmeli"
                    );
                }
                BiomeId::Tundra => {
                    assert!(
                        !lists[SPECIES_BOULDER].is_empty() || !lists[SPECIES_GRASS].is_empty(),
                        "Tundra biyomda kaya veya liken uretilmeli"
                    );
                }
                BiomeId::Desert => {
                    let cactus_kinds = (0..PROP_CACTUS_VARIANTS)
                        .filter(|&v| !lists[SPECIES_PROP_CACTUS_BASE + v].is_empty())
                        .count();
                    let rock_kinds = (0..PROP_ROCK_VARIANTS)
                        .filter(|&v| !lists[SPECIES_PROP_ROCK_BASE + v].is_empty())
                        .count();
                    assert!(
                        cactus_kinds >= 2 || rock_kinds >= 1 || !lists[SPECIES_BOULDER].is_empty(),
                        "Desert biyomda harici prosedurel kaktus/kaya uretilmeli (c={cactus_kinds}, r={rock_kinds})"
                    );
                }
                _ => {
                    assert!(
                        !lists[SPECIES_GRASS].is_empty() || !lists[SPECIES_BOULDER].is_empty(),
                        "{b:?} biyomda bitki ortusu veya kaya uretilmeli"
                    );
                }
            }
        }
    }

    #[test]
    fn test_flora_gen_lod_quality_scales_object_distances() {
        let seed = 421337u64;
        let low = generate_flora_around_quality(0.0, 0.0, seed, 0);
        let ultra = generate_flora_around_quality(0.0, 0.0, seed, 3);
        let total_low: usize = low.iter().map(|v| v.len()).sum();
        let total_ultra: usize = ultra.iter().map(|v| v.len()).sum();
        assert!(
            total_ultra > total_low,
            "COK YUKSEK LOD profili ({total_ultra}) DUSUK profilden ({total_low}) daha fazla nesne/bitki uretmeli"
        );
    }
}
