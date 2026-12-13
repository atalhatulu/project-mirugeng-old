//! Dünya kayıt ve yükleme sistemi (`saves/*.miru`).

use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use flate2::Compression;
use mirugeng_voxel::ChunkVoxelDelta;

const VOXEL_DELTA_MAGIC: &[u8; 4] = b"MVXD";
const VOXEL_DELTA_VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq)]
pub struct SavedObject {
    pub kind_idx: usize,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub yaw: f32,
    pub scale: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SavedWorld {
    pub slug: String,
    pub name: String,
    pub seed: u64,
    pub pos_x: f64,
    pub pos_y: f64,
    pub pos_z: f64,
    pub yaw: f32,
    pub pitch: f32,
    pub fly_mode: bool,
    pub updated_epoch: u64,
    pub survival_mode: bool,
    pub hotbar: Vec<i32>,
    pub counts: Vec<u32>,
    pub objects: Vec<SavedObject>,
    pub chopped_trees: Vec<(i32, i32)>,
    pub world_gen_cfg: mirugeng_voxel::WorldGenConfig,
    pub health: f32,
    pub hunger: f32,
    pub energy: f32,
    pub sun_time: f32,
}

impl SavedWorld {
    pub fn now_epoch() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0)
    }

    pub fn serialize(&self) -> String {
        let mut out = format!(
            "name={}\nseed={}\npos_x={:.3}\npos_y={:.3}\npos_z={:.3}\nyaw={:.5}\npitch={:.5}\nfly={}\nupdated={}\nsurvival={}\n",
            self.name.replace('\n', " "),
            self.seed,
            self.pos_x,
            self.pos_y,
            self.pos_z,
            self.yaw,
            self.pitch,
            if self.fly_mode { 1 } else { 0 },
            self.updated_epoch,
            if self.survival_mode { 1 } else { 0 },
        );
        out.push_str(&format!(
            "wgen={},{},{},{}\n",
            self.world_gen_cfg.size_idx,
            self.world_gen_cfg.sea_idx,
            self.world_gen_cfg.biome_idx,
            self.world_gen_cfg.mountain_idx
        ));
        out.push_str(&format!(
            "health={:.2}\nhunger={:.2}\nenergy={:.2}\nsun_time={:.5}\n",
            self.health, self.hunger, self.energy, self.sun_time
        ));
        if !self.hotbar.is_empty() {
            let hb: Vec<String> = self.hotbar.iter().map(|v| v.to_string()).collect();
            out.push_str(&format!("hotbar={}\n", hb.join(",")));
        }
        if !self.counts.is_empty() {
            let ct: Vec<String> = self.counts.iter().map(|v| v.to_string()).collect();
            out.push_str(&format!("counts={}\n", ct.join(",")));
        }
        for o in &self.objects {
            out.push_str(&format!(
                "obj={},{:.4},{:.4},{:.4},{:.4},{:.4}\n",
                o.kind_idx, o.x, o.y, o.z, o.yaw, o.scale
            ));
        }
        for &(ix, iz) in &self.chopped_trees {
            out.push_str(&format!("tree={},{}\n", ix, iz));
        }
        out
    }

    pub fn deserialize(slug: String, raw: &str) -> Option<Self> {
        let mut name = slug.clone();
        let mut seed = None;
        let mut pos_x = 0.0;
        let mut pos_y = 80.0;
        let mut pos_z = 0.0;
        let mut yaw = 0.0;
        let mut pitch = 0.0;
        let mut fly_mode = false;
        let mut updated_epoch = 0;
        let mut survival_mode = true;
        let mut hotbar = Vec::new();
        let mut counts = Vec::new();
        let mut objects = Vec::new();
        let mut chopped_trees = Vec::new();
        let mut world_gen_cfg = mirugeng_voxel::WorldGenConfig::default();
        let mut health = 100.0f32;
        let mut hunger = 100.0f32;
        let mut energy = 100.0f32;
        let mut sun_time = 0.25f32;

        for line in raw.lines() {
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let v = v.trim();
            match k.trim() {
                "name" if !v.is_empty() => name = v.to_string(),
                "seed" => seed = v.parse::<u64>().ok(),
                "pos_x" => pos_x = v.parse::<f64>().unwrap_or(0.0),
                "pos_y" => pos_y = v.parse::<f64>().unwrap_or(80.0),
                "pos_z" => pos_z = v.parse::<f64>().unwrap_or(0.0),
                "yaw" => yaw = v.parse::<f32>().unwrap_or(0.0),
                "pitch" => pitch = v.parse::<f32>().unwrap_or(0.0),
                "fly" => fly_mode = v == "1" || v.eq_ignore_ascii_case("true"),
                "updated" => updated_epoch = v.parse::<u64>().unwrap_or(0),
                "survival" => survival_mode = v == "1" || v.eq_ignore_ascii_case("true"),
                "hotbar" => {
                    hotbar = v
                        .split(',')
                        .filter_map(|s| s.trim().parse::<i32>().ok())
                        .collect();
                }
                "counts" => {
                    counts = v
                        .split(',')
                        .filter_map(|s| s.trim().parse::<u32>().ok())
                        .collect();
                }
                "obj" => {
                    let parts: Vec<&str> = v.split(',').collect();
                    if parts.len() >= 6 {
                        if let (Ok(kind_idx), Ok(x), Ok(y), Ok(z), Ok(oyaw), Ok(scale)) = (
                            parts[0].trim().parse::<usize>(),
                            parts[1].trim().parse::<f64>(),
                            parts[2].trim().parse::<f64>(),
                            parts[3].trim().parse::<f64>(),
                            parts[4].trim().parse::<f32>(),
                            parts[5].trim().parse::<f32>(),
                        ) {
                            objects.push(SavedObject {
                                kind_idx,
                                x,
                                y,
                                z,
                                yaw: oyaw,
                                scale,
                            });
                        }
                    }
                }
                "tree" => {
                    if let Some((sx, sz)) = v.split_once(',') {
                        if let (Ok(ix), Ok(iz)) = (sx.trim().parse::<i32>(), sz.trim().parse::<i32>()) {
                            chopped_trees.push((ix, iz));
                        }
                    }
                }
                "wgen" => {
                    let p: Vec<u8> = v
                        .split(',')
                        .filter_map(|s| s.trim().parse::<u8>().ok())
                        .collect();
                    if p.len() >= 4 {
                        world_gen_cfg = mirugeng_voxel::WorldGenConfig {
                            size_idx: p[0] % mirugeng_voxel::WorldGenConfig::SIZE_COUNT,
                            sea_idx: p[1] % mirugeng_voxel::WorldGenConfig::SEA_COUNT,
                            biome_idx: p[2] % mirugeng_voxel::WorldGenConfig::BIOME_COUNT,
                            mountain_idx: p[3] % mirugeng_voxel::WorldGenConfig::MOUNTAIN_COUNT,
                        };
                    }
                }
                "health" => {
                    if let Ok(val) = v.parse::<f32>() {
                        if val.is_finite() {
                            health = val.clamp(0.0, 100.0);
                        }
                    }
                }
                "hunger" => {
                    if let Ok(val) = v.parse::<f32>() {
                        if val.is_finite() {
                            hunger = val.clamp(0.0, 100.0);
                        }
                    }
                }
                "energy" => {
                    if let Ok(val) = v.parse::<f32>() {
                        if val.is_finite() {
                            energy = val.clamp(0.0, 100.0);
                        }
                    }
                }
                "sun_time" => {
                    if let Ok(val) = v.parse::<f32>() {
                        if val.is_finite() {
                            sun_time = val;
                        }
                    }
                }
                _ => {}
            }
        }

        Some(Self {
            slug,
            name,
            seed: seed?,
            pos_x,
            pos_y,
            pos_z,
            yaw,
            pitch,
            fly_mode,
            updated_epoch,
            survival_mode,
            hotbar,
            counts,
            objects,
            chopped_trees,
            world_gen_cfg,
            health,
            hunger,
            energy,
            sun_time,
        })
    }
}

pub fn sanitize_slug(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
            out.push(ch.to_ascii_lowercase());
        } else if ch == ' ' && !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    let trimmed = out.trim_matches('-').to_string();
    if trimmed.is_empty() {
        "dunya".to_string()
    } else {
        trimmed
    }
}

pub fn saves_dir() -> PathBuf {
    PathBuf::from("saves")
}

pub fn list_saved_worlds_in(dir: &Path) -> Vec<SavedWorld> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|s| s.to_str()) != Some("miru") {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        if let Ok(raw) = fs::read_to_string(&path) {
            if let Some(w) = SavedWorld::deserialize(stem.to_string(), &raw) {
                out.push(w);
            }
        }
    }
    out.sort_by(|a, b| b.updated_epoch.cmp(&a.updated_epoch));
    out
}

pub fn save_world_in(dir: &Path, world: &SavedWorld) -> std::io::Result<()> {
    fs::create_dir_all(dir)?;
    let path = dir.join(format!("{}.miru", world.slug));
    let tmp_path = dir.join(format!("{}.miru.tmp", world.slug));
    fs::write(&tmp_path, world.serialize())?;
    fs::rename(&tmp_path, &path)
}

pub fn list_saved_worlds() -> Vec<SavedWorld> {
    list_saved_worlds_in(&saves_dir())
}

pub fn save_world(world: &SavedWorld) -> std::io::Result<()> {
    save_world_in(&saves_dir(), world)
}

/// Kalıcı kullanıcı ayarları (`saves/settings.cfg`).
#[derive(Clone, Debug, PartialEq)]
pub struct AppSettings {
    pub lod_quality: u8,
    pub render_chunks: u16,
    pub cloud_mode: u32,
    pub shadows_enabled: bool,
    pub fog_density_mult: f32,
    pub forest_mist_mult: f32,
    pub fps_cap: u32,
    pub master_volume: f32,
    pub sfx_volume: f32,
    pub ambience_volume: f32,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            lod_quality: 0,
            render_chunks: 128,
            cloud_mode: 1,
            shadows_enabled: true,
            fog_density_mult: 1.0,
            forest_mist_mult: 1.0,
            fps_cap: 60,
            master_volume: 0.80,
            sfx_volume: 0.85,
            ambience_volume: 0.65,
        }
    }
}

impl AppSettings {
    pub fn serialize(&self) -> String {
        format!(
            "lod_quality={}\nrender_chunks={}\ncloud_mode={}\nshadows_enabled={}\nfog_density_mult={:.3}\nforest_mist_mult={:.3}\nfps_cap={}\nmaster_volume={:.3}\nsfx_volume={:.3}\nambience_volume={:.3}\n",
            self.lod_quality.min(3),
            self.render_chunks.clamp(64, 2048),
            self.cloud_mode.min(3),
            if self.shadows_enabled { 1 } else { 0 },
            self.fog_density_mult.clamp(0.0, 4.0),
            self.forest_mist_mult.clamp(0.0, 3.0),
            self.fps_cap,
            self.master_volume.clamp(0.0, 1.0),
            self.sfx_volume.clamp(0.0, 1.0),
            self.ambience_volume.clamp(0.0, 1.0),
        )
    }

    pub fn deserialize(raw: &str) -> Self {
        let mut s = Self::default();
        for line in raw.lines() {
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let v = v.trim();
            match k.trim() {
                "lod_quality" => {
                    if let Ok(val) = v.parse::<u8>() {
                        s.lod_quality = val.min(3);
                    }
                }
                "render_chunks" => {
                    if let Ok(val) = v.parse::<u16>() {
                        s.render_chunks = val.clamp(64, 2048);
                    }
                }
                "cloud_mode" => {
                    if let Ok(val) = v.parse::<u32>() {
                        s.cloud_mode = val.min(3);
                    }
                }
                "shadows_enabled" => {
                    s.shadows_enabled = v == "1" || v.eq_ignore_ascii_case("true");
                }
                "fog_density_mult" => {
                    if let Ok(val) = v.parse::<f32>() {
                        if val.is_finite() {
                            s.fog_density_mult = val.clamp(0.0, 4.0);
                        }
                    }
                }
                "forest_mist_mult" => {
                    if let Ok(val) = v.parse::<f32>() {
                        if val.is_finite() {
                            s.forest_mist_mult = val.clamp(0.0, 3.0);
                        }
                    }
                }
                "fps_cap" => {
                    if let Ok(val) = v.parse::<u32>() {
                        s.fps_cap = val;
                    }
                }
                "master_volume" => {
                    if let Ok(val) = v.parse::<f32>() {
                        if val.is_finite() {
                            s.master_volume = val.clamp(0.0, 1.0);
                        }
                    }
                }
                "sfx_volume" => {
                    if let Ok(val) = v.parse::<f32>() {
                        if val.is_finite() {
                            s.sfx_volume = val.clamp(0.0, 1.0);
                        }
                    }
                }
                "ambience_volume" => {
                    if let Ok(val) = v.parse::<f32>() {
                        if val.is_finite() {
                            s.ambience_volume = val.clamp(0.0, 1.0);
                        }
                    }
                }
                _ => {}
            }
        }
        s
    }
}

pub fn load_settings_in(dir: &Path) -> AppSettings {
    let path = dir.join("settings.cfg");
    match fs::read_to_string(&path) {
        Ok(raw) => AppSettings::deserialize(&raw),
        Err(_) => AppSettings::default(),
    }
}

pub fn save_settings_in(dir: &Path, settings: &AppSettings) -> std::io::Result<()> {
    fs::create_dir_all(dir)?;
    let path = dir.join("settings.cfg");
    let tmp_path = dir.join("settings.cfg.tmp");
    fs::write(&tmp_path, settings.serialize())?;
    fs::rename(&tmp_path, &path)
}

#[allow(dead_code)]
pub fn load_settings() -> AppSettings {
    load_settings_in(&saves_dir())
}

pub fn save_settings(settings: &AppSettings) -> std::io::Result<()> {
    save_settings_in(&saves_dir(), settings)
}

/// Kazılan mikro-voksel arazi deltalarını Zlib sıkıştırmalı ve atomik (`.tmp` + `rename`)
/// olarak `saves/<slug>.miru.vox` yan dosyasına kaydeder.
pub fn save_world_voxel_deltas_in(
    dir: &Path,
    slug: &str,
    deltas: &[ChunkVoxelDelta],
) -> std::io::Result<()> {
    let path = dir.join(format!("{slug}.miru.vox"));
    if deltas.is_empty() {
        if path.exists() {
            let _ = fs::remove_file(&path);
        }
        return Ok(());
    }
    fs::create_dir_all(dir)?;
    let mut enc = ZlibEncoder::new(Vec::new(), Compression::fast());
    enc.write_all(VOXEL_DELTA_MAGIC)?;
    enc.write_all(&VOXEL_DELTA_VERSION.to_le_bytes())?;
    enc.write_all(&(deltas.len() as u32).to_le_bytes())?;
    for &((cx, cy, cz), ref entries) in deltas {
        enc.write_all(&cx.to_le_bytes())?;
        enc.write_all(&cy.to_le_bytes())?;
        enc.write_all(&cz.to_le_bytes())?;
        enc.write_all(&(entries.len() as u32).to_le_bytes())?;
        let mut prev_idx = 0u16;
        for &(idx, mat) in entries {
            let delta = idx.wrapping_sub(prev_idx);
            prev_idx = idx;
            enc.write_all(&delta.to_le_bytes())?;
            enc.write_all(&[mat])?;
        }
    }
    let compressed = enc.finish()?;
    let tmp_path = dir.join(format!("{slug}.miru.vox.tmp"));
    fs::write(&tmp_path, compressed)?;
    fs::rename(&tmp_path, &path)
}

/// `saves/<slug>.miru.vox` yan dosyasından sıkıştırılmış voksel deltalarını okur.
/// Dosya yoksa (eski kayıt veya kazı yapılmamış dünya) boş liste döndürür.
pub fn load_world_voxel_deltas_in(dir: &Path, slug: &str) -> Vec<ChunkVoxelDelta> {
    let path = dir.join(format!("{slug}.miru.vox"));
    let Ok(compressed) = fs::read(&path) else {
        return Vec::new();
    };
    let mut dec = ZlibDecoder::new(compressed.as_slice());
    let mut raw = Vec::new();
    if dec.read_to_end(&mut raw).is_err() {
        return Vec::new();
    }
    if raw.len() < 12 || &raw[0..4] != VOXEL_DELTA_MAGIC {
        return Vec::new();
    }
    let ver = u32::from_le_bytes([raw[4], raw[5], raw[6], raw[7]]);
    if ver != VOXEL_DELTA_VERSION {
        return Vec::new();
    }
    let chunk_count = u32::from_le_bytes([raw[8], raw[9], raw[10], raw[11]]) as usize;
    let mut pos = 12usize;
    let mut out = Vec::with_capacity(chunk_count.min(4096));
    for _ in 0..chunk_count {
        if pos + 16 > raw.len() {
            break;
        }
        let cx = i32::from_le_bytes([raw[pos], raw[pos + 1], raw[pos + 2], raw[pos + 3]]);
        let cy = i32::from_le_bytes([raw[pos + 4], raw[pos + 5], raw[pos + 6], raw[pos + 7]]);
        let cz = i32::from_le_bytes([raw[pos + 8], raw[pos + 9], raw[pos + 10], raw[pos + 11]]);
        let count =
            u32::from_le_bytes([raw[pos + 12], raw[pos + 13], raw[pos + 14], raw[pos + 15]])
                as usize;
        pos += 16;
        if pos + count * 3 > raw.len() {
            break;
        }
        let mut entries = Vec::with_capacity(count);
        let mut prev_idx = 0u16;
        for _ in 0..count {
            let delta = u16::from_le_bytes([raw[pos], raw[pos + 1]]);
            let mat = raw[pos + 2];
            pos += 3;
            prev_idx = prev_idx.wrapping_add(delta);
            entries.push((prev_idx, mat));
        }
        out.push(((cx, cy, cz), entries));
    }
    out
}

pub fn save_world_voxel_deltas(slug: &str, deltas: &[ChunkVoxelDelta]) -> std::io::Result<()> {
    save_world_voxel_deltas_in(&saves_dir(), slug, deltas)
}

pub fn load_world_voxel_deltas(slug: &str) -> Vec<ChunkVoxelDelta> {
    load_world_voxel_deltas_in(&saves_dir(), slug)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_world_save_roundtrip_and_sort() {
        let dir = std::env::temp_dir().join("mirugeng_test_saves");
        let _ = fs::remove_dir_all(&dir);

        let w1 = SavedWorld {
            slug: sanitize_slug("Ilk Dunya"),
            name: "Ilk Dunya".to_string(),
            seed: 123456,
            pos_x: 10.5,
            pos_y: 72.25,
            pos_z: -44.0,
            yaw: 1.2,
            pitch: -0.1,
            fly_mode: false,
            updated_epoch: 100,
            survival_mode: true,
            hotbar: vec![7, 6, -1, -1, -1, -1, -1, -1, -1],
            counts: vec![0, 0, 0, 4, 1, 1, 12, 16, 6, 0, 6, 0],
            objects: vec![SavedObject {
                kind_idx: 6,
                x: 12.5,
                y: 70.0,
                z: -40.5,
                yaw: 0.0,
                scale: 0.5,
            }],
            chopped_trees: vec![(104, -40), (-12, 88)],
            world_gen_cfg: mirugeng_voxel::WorldGenConfig {
                size_idx: 1,
                sea_idx: 2,
                biome_idx: 1,
                mountain_idx: 2,
            },
            health: 78.5,
            hunger: 64.25,
            energy: 91.0,
            sun_time: 1.425,
        };
        let w2 = SavedWorld {
            slug: sanitize_slug("Ikinci Dunya"),
            name: "Ikinci Dunya".to_string(),
            seed: 987654,
            pos_x: -300.0,
            pos_y: 120.0,
            pos_z: 88.0,
            yaw: -0.5,
            pitch: 0.2,
            fly_mode: true,
            updated_epoch: 200,
            survival_mode: false,
            hotbar: Vec::new(),
            counts: Vec::new(),
            objects: Vec::new(),
            chopped_trees: Vec::new(),
            world_gen_cfg: mirugeng_voxel::WorldGenConfig::default(),
            health: 100.0,
            hunger: 100.0,
            energy: 100.0,
            sun_time: 0.25,
        };
        save_world_in(&dir, &w1).unwrap();
        save_world_in(&dir, &w2).unwrap();

        let list = list_saved_worlds_in(&dir);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].name, "Ikinci Dunya");
        assert_eq!(list[0].seed, 987654);
        assert!(list[0].fly_mode);
        assert!(!list[0].survival_mode);
        assert_eq!(list[1].name, "Ilk Dunya");
        assert!(list[1].survival_mode);
        assert_eq!(list[1].objects.len(), 1);
        assert_eq!(list[1].objects[0].kind_idx, 6);
        assert_eq!(list[1].counts[7], 16);
        assert_eq!(list[1].chopped_trees, vec![(104, -40), (-12, 88)]);
        assert!(list[0].chopped_trees.is_empty());
        assert!((list[1].health - 78.5).abs() < 0.02);
        assert!((list[1].hunger - 64.25).abs() < 0.02);
        assert!((list[1].energy - 91.0).abs() < 0.02);
        assert!((list[1].sun_time - 1.425).abs() < 0.001);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_legacy_miru_deserialize_defaults_vitals_and_sun_time() {
        let legacy_raw = "\
name=Eski Dunya
seed=424242
pos_x=12.500
pos_y=75.000
pos_z=-18.250
yaw=0.50000
pitch=-0.10000
fly=0
updated=500
survival=1
wgen=0,0,0,0
";
        let loaded = SavedWorld::deserialize("eski-dunya".to_string(), legacy_raw)
            .expect("eski .miru kaydi okunabilmeli");
        assert_eq!(loaded.name, "Eski Dunya");
        assert_eq!(loaded.seed, 424242);
        assert!((loaded.health - 100.0).abs() < f32::EPSILON);
        assert!((loaded.hunger - 100.0).abs() < f32::EPSILON);
        assert!((loaded.energy - 100.0).abs() < f32::EPSILON);
        assert!((loaded.sun_time - 0.25).abs() < f32::EPSILON);
    }

    #[test]
    fn test_app_settings_roundtrip() {
        let dir = std::env::temp_dir().join("mirugeng_test_settings");
        let _ = fs::remove_dir_all(&dir);

        // Dosya yokken varsayilan ayarlar donmeli
        assert_eq!(load_settings_in(&dir), AppSettings::default());

        let custom = AppSettings {
            lod_quality: 2,
            render_chunks: 768,
            cloud_mode: 3,
            shadows_enabled: false,
            fog_density_mult: 1.35,
            forest_mist_mult: 0.50,
            fps_cap: 120,
            master_volume: 0.60,
            sfx_volume: 0.75,
            ambience_volume: 0.40,
        };
        save_settings_in(&dir, &custom).unwrap();
        let loaded = load_settings_in(&dir);
        assert_eq!(loaded.lod_quality, 2);
        assert_eq!(loaded.render_chunks, 768);
        assert_eq!(loaded.cloud_mode, 3);
        assert!(!loaded.shadows_enabled);
        assert!((loaded.fog_density_mult - 1.35).abs() < 0.002);
        assert!((loaded.forest_mist_mult - 0.50).abs() < 0.002);
        assert_eq!(loaded.fps_cap, 120);
        assert!((loaded.master_volume - 0.60).abs() < 0.002);
        assert!((loaded.sfx_volume - 0.75).abs() < 0.002);
        assert!((loaded.ambience_volume - 0.40).abs() < 0.002);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_voxel_delta_compressed_roundtrip() {
        let dir = std::env::temp_dir().join("mirugeng_test_voxel_deltas");
        let _ = fs::remove_dir_all(&dir);

        // 2000 kazılmış mikro-voksel (~6 KB ham) -> Zlib ile belirgin küçülmeli
        let mut entries = Vec::with_capacity(2000);
        for i in 0u16..2000 {
            entries.push((i, 0u8));
        }
        let deltas: Vec<ChunkVoxelDelta> = vec![((-3, 14, 7), entries), ((0, 15, 0), vec![(42, 0)])];
        save_world_voxel_deltas_in(&dir, "kazi-test", &deltas).unwrap();

        let disk_size = fs::metadata(dir.join("kazi-test.miru.vox")).unwrap().len();
        assert!(
            disk_size < 2500,
            "Zlib sıkıştırma 2000 voksel deltayı <2.5 KB altına indirmeli, ölçülen={disk_size}"
        );

        let loaded = load_world_voxel_deltas_in(&dir, "kazi-test");
        assert_eq!(loaded, deltas);
        assert!(load_world_voxel_deltas_in(&dir, "olmayan-dunya").is_empty());

        let _ = fs::remove_dir_all(&dir);
    }
}
