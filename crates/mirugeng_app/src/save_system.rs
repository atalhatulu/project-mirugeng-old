//! Dünya kayıt/yükleme sistemi: kazınan yüzeyler, inşa edilen bloklar (voxel deltaları),
//! oyuncu konumu ve envanter dahil tüm kalıcı durumu tek ikili dosyada saklar.

use std::fs;
use std::path::PathBuf;

use glam::{DVec3, Vec3};
use mirugeng_voxel::{ChunkKey, EditableMicroWorld, GreedyChunkMesh, MICRO_VOXEL_M};

use crate::catalog::CATALOG_ITEMS;
use crate::chat::{ChatLineKind, GameMode};
use crate::inventory::{InventoryState, ItemStack, INV_HOTBAR_SLOTS, INV_TOTAL_SLOTS};
use crate::MirugengApp;

const SAVE_MAGIC: &[u8; 4] = b"MIRV";
const SAVE_VERSION: u32 = 2;

pub fn weather_mode_to_u8(mode: crate::weather::WeatherMode) -> u8 {
    match mode {
        crate::weather::WeatherMode::AutoBiome => 0,
        crate::weather::WeatherMode::Clear => 1,
        crate::weather::WeatherMode::Rain => 2,
        crate::weather::WeatherMode::Storm => 3,
        crate::weather::WeatherMode::Snow => 4,
    }
}

pub fn weather_mode_from_u8(v: u8) -> crate::weather::WeatherMode {
    match v {
        0 => crate::weather::WeatherMode::AutoBiome,
        1 => crate::weather::WeatherMode::Clear,
        2 => crate::weather::WeatherMode::Rain,
        3 => crate::weather::WeatherMode::Storm,
        4 => crate::weather::WeatherMode::Snow,
        _ => crate::weather::WeatherMode::Clear,
    }
}

pub struct SaveData {
    pub seed: u64,
    pub feet: DVec3,
    pub yaw: f32,
    pub pitch: f32,
    pub game_mode: GameMode,
    pub inventory: InventoryState,
    pub sun_angle: f32,
    pub auto_sun: bool,
    pub time_scale: f32,
    pub world_time: f32,
    pub health: f32,
    pub energy: f32,
    pub hunger: f32,
    pub thirst: f32,
    pub day_count: u32,
    pub weather_mode: u8,
    pub deltas: Vec<mirugeng_voxel::editable_world::ChunkVoxelDelta>,
}

pub fn autosave_enabled() -> bool {
    std::env::var_os("MIRUGENG_NO_SAVE").is_none()
}

pub fn save_path() -> PathBuf {
    if let Some(raw) = std::env::var_os("MIRUGENG_SAVE_PATH") {
        if !raw.is_empty() {
            return PathBuf::from(raw);
        }
    }
    let base = if let Some(xdg) = std::env::var_os("XDG_DATA_HOME") {
        PathBuf::from(xdg)
    } else if let Some(home) = std::env::var_os("HOME") {
        PathBuf::from(home).join(".local").join("share")
    } else {
        PathBuf::from(".")
    };
    base.join("mirugeng").join("world.save")
}

fn write_inv(w: &mut Vec<u8>, inv: &InventoryState) {
    w.extend_from_slice(&(inv.active_slot as u32).to_le_bytes());
    for slot in inv.slots.iter() {
        match slot {
            Some(st) => {
                w.push(1);
                w.extend_from_slice(&(st.item as u32).to_le_bytes());
                w.extend_from_slice(&st.count.to_le_bytes());
            }
            None => w.push(0),
        }
    }
    w.extend_from_slice(&(inv.voxel_remainder.len() as u32).to_le_bytes());
    for &rem in inv.voxel_remainder.iter() {
        w.extend_from_slice(&rem.to_le_bytes());
    }
}

fn read_inv(r: &mut &[u8]) -> Result<InventoryState, String> {
    let active = read_u32(r)? as usize;
    let mut inv = InventoryState::empty();
    for i in 0..INV_TOTAL_SLOTS {
        let present = read_u8(r)?;
        if present != 0 {
            let item = read_u32(r)? as usize;
            let count = read_u32(r)?;
            if item < CATALOG_ITEMS.len() && count > 0 {
                inv.slots[i] = Some(ItemStack::new(item, count));
            }
        }
    }
    let rem_len = read_u32(r)? as usize;
    let max_rem = (crate::inventory::INV_VOXELS_PER_ITEM as u16).saturating_sub(1);
    for i in 0..rem_len.min(inv.voxel_remainder.len()) {
        inv.voxel_remainder[i] = read_u16(r)?.min(max_rem);
    }
    for _ in rem_len.min(inv.voxel_remainder.len())..rem_len {
        let _ = read_u16(r)?;
    }
    inv.active_slot = active.min(INV_HOTBAR_SLOTS - 1);
    inv.open = false;
    inv.hover_slot = None;
    inv.craft_hover = None;
    inv.cursor_stack = None;
    Ok(inv)
}

fn write_u32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}
fn write_i32(out: &mut Vec<u8>, v: i32) {
    out.extend_from_slice(&v.to_le_bytes());
}
fn write_u64(out: &mut Vec<u8>, v: u64) {
    out.extend_from_slice(&v.to_le_bytes());
}
fn write_f32(out: &mut Vec<u8>, v: f32) {
    out.extend_from_slice(&v.to_le_bytes());
}
fn write_f64(out: &mut Vec<u8>, v: f64) {
    out.extend_from_slice(&v.to_le_bytes());
}
fn write_u16(out: &mut Vec<u8>, v: u16) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn read_u8(r: &mut &[u8]) -> Result<u8, String> {
    if r.is_empty() {
        return Err("beklenmeyen dosya sonu".into());
    }
    let v = r[0];
    *r = &r[1..];
    Ok(v)
}
fn read_u16(r: &mut &[u8]) -> Result<u16, String> {
    let b = read_bytes(r, 2)?;
    Ok(u16::from_le_bytes([b[0], b[1]]))
}
fn read_u32(r: &mut &[u8]) -> Result<u32, String> {
    let b = read_bytes(r, 4)?;
    Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}
fn read_i32(r: &mut &[u8]) -> Result<i32, String> {
    let b = read_bytes(r, 4)?;
    Ok(i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}
fn read_u64(r: &mut &[u8]) -> Result<u64, String> {
    let b = read_bytes(r, 8)?;
    Ok(u64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]))
}
fn read_f32(r: &mut &[u8]) -> Result<f32, String> {
    Ok(f32::from_bits(read_u32(r)?))
}
fn read_f64(r: &mut &[u8]) -> Result<f64, String> {
    Ok(f64::from_bits(read_u64(r)?))
}
fn read_bytes<'a>(r: &mut &'a [u8], n: usize) -> Result<&'a [u8], String> {
    if r.len() < n {
        return Err("beklenmeyen dosya sonu".into());
    }
    let (a, b) = r.split_at(n);
    *r = b;
    Ok(a)
}

/// Kayıt yüklenirken akış motorunun başlangıçta `loaded` saydığı (bu yüzden tekrar
/// stream etmeyeceği) ama ham arazi ağı boş olduğu için `near_chunks` içinde bulunmayan
/// hava chunk'larına denk gelen düzenlemeleri dünyaya uygular ve GPU yükleme kuyruğuna ekler.
pub fn collect_loaded_edited_uploads(
    world: &mut EditableMicroWorld,
    streamer: &mirugeng_voxel::InfiniteChunkStreamer,
    edited_keys: &[(i32, i32, i32)],
    startup_uploads: &mut std::collections::VecDeque<(ChunkKey, [f32; 3], f32, GreedyChunkMesh)>,
) {
    for &key in edited_keys {
        let ckey = (0u8, key.0, key.1, key.2);
        if !streamer.is_loaded(ckey) || world.is_edited_lod0(key) {
            continue;
        }
        if let Some((origin, mesh)) = world.ensure_streamed_lod0_from_deltas(key) {
            if !mesh.is_empty() {
                startup_uploads.push_back((ckey, origin, MICRO_VOXEL_M, mesh));
            }
        }
    }
}

pub fn load_save_file() -> Result<Option<SaveData>, String> {
    if !autosave_enabled() {
        return Ok(None);
    }
    load_save_file_from(&save_path())
}

pub fn load_save_file_from(path: &std::path::Path) -> Result<Option<SaveData>, String> {
    if !path.exists() {
        return Ok(None);
    }
    let bytes = fs::read(path).map_err(|e| format!("kayit okunamadi ({}): {e}", path.display()))?;
    let mut r: &[u8] = &bytes;
    let magic = read_bytes(&mut r, 4)?;
    if magic != SAVE_MAGIC {
        return Err("gecersiz kayit dosyasi (magic)".into());
    }
    let version = read_u32(&mut r)?;
    if version != 1 && version != SAVE_VERSION {
        return Err(format!("desteklenmeyen kayit surumu: {version}"));
    }
    let seed = read_u64(&mut r)?;
    let feet = DVec3::new(read_f64(&mut r)?, read_f64(&mut r)?, read_f64(&mut r)?);
    let yaw = read_f32(&mut r)?;
    let pitch = read_f32(&mut r)?;
    if !feet.is_finite() || !yaw.is_finite() || !pitch.is_finite() {
        return Err("kayit dosyasi gecersiz oyuncu koordinati (NaN/Inf)".into());
    }
    let game_mode = match read_u8(&mut r)? {
        1 => GameMode::Creative,
        _ => GameMode::Survival,
    };
    let inventory = read_inv(&mut r)?;
    let sun_angle = read_f32(&mut r)?;
    let auto_sun = read_u8(&mut r)? != 0;
    let time_scale = read_f32(&mut r)?;
    let world_time = read_f32(&mut r)?;
    if !sun_angle.is_finite() || !time_scale.is_finite() || !world_time.is_finite() {
        return Err("kayit dosyasi gecersiz zaman/gunes degeri (NaN/Inf)".into());
    }
    let (health, energy, hunger, thirst, day_count, weather_mode) = if version >= 2 {
        let health = read_f32(&mut r)?;
        let energy = read_f32(&mut r)?;
        let hunger = read_f32(&mut r)?;
        let thirst = read_f32(&mut r)?;
        if !health.is_finite() || !energy.is_finite() || !hunger.is_finite() || !thirst.is_finite()
        {
            return Err("kayit dosyasi gecersiz hayatta kalma degeri (NaN/Inf)".into());
        }
        let day_count = read_u32(&mut r)?.max(1);
        let weather_mode = read_u8(&mut r)?;
        (
            health.clamp(0.0, 100.0),
            energy.clamp(0.0, 100.0),
            hunger.clamp(0.0, 100.0),
            thirst.clamp(0.0, 100.0),
            day_count,
            weather_mode,
        )
    } else {
        (
            100.0,
            100.0,
            100.0,
            100.0,
            1,
            weather_mode_to_u8(crate::weather::WeatherMode::Clear),
        )
    };
    let chunk_count = read_u32(&mut r)? as usize;
    if chunk_count > 4_000_000 {
        return Err("kayit dosyasi cok buyuk chunk sayisi".into());
    }
    let mut deltas = Vec::with_capacity(chunk_count.min(65536));
    for _ in 0..chunk_count {
        let cx = read_i32(&mut r)?;
        let cy = read_i32(&mut r)?;
        let cz = read_i32(&mut r)?;
        let n = read_u32(&mut r)? as usize;
        if n > 32_768 {
            return Err("kayit dosyasi gecersiz voxel delta sayisi".into());
        }
        let mut entries = Vec::with_capacity(n);
        for _ in 0..n {
            let idx = read_u16(&mut r)?;
            let mat = read_u8(&mut r)?;
            if idx >= 32_768 || mat == u8::MAX {
                return Err("kayit dosyasi gecersiz voxel delta girdisi".into());
            }
            entries.push((idx, mat));
        }
        if !entries.is_empty() {
            deltas.push(((cx, cy, cz), entries));
        }
    }
    Ok(Some(SaveData {
        seed,
        feet,
        yaw,
        pitch,
        game_mode,
        inventory,
        sun_angle,
        auto_sun,
        time_scale,
        world_time,
        health,
        energy,
        hunger,
        thirst,
        day_count,
        weather_mode,
        deltas,
    }))
}

pub fn write_save_file(data: &SaveData) -> Result<PathBuf, String> {
    let path = save_path();
    write_save_file_to(&path, data)?;
    Ok(path)
}

pub fn write_save_file_to(path: &std::path::Path, data: &SaveData) -> Result<(), String> {
    let mut out: Vec<u8> = Vec::with_capacity(1024 + data.deltas.len() * 64);
    out.extend_from_slice(SAVE_MAGIC);
    write_u32(&mut out, SAVE_VERSION);
    write_u64(&mut out, data.seed);
    write_f64(&mut out, data.feet.x);
    write_f64(&mut out, data.feet.y);
    write_f64(&mut out, data.feet.z);
    write_f32(&mut out, data.yaw);
    write_f32(&mut out, data.pitch);
    out.push(match data.game_mode {
        GameMode::Creative => 1,
        _ => 0,
    });
    write_inv(&mut out, &data.inventory);
    write_f32(&mut out, data.sun_angle);
    out.push(if data.auto_sun { 1 } else { 0 });
    write_f32(&mut out, data.time_scale);
    write_f32(&mut out, data.world_time);
    write_f32(&mut out, data.health);
    write_f32(&mut out, data.energy);
    write_f32(&mut out, data.hunger);
    write_f32(&mut out, data.thirst);
    write_u32(&mut out, data.day_count.max(1));
    out.push(data.weather_mode);
    write_u32(&mut out, data.deltas.len() as u32);
    for ((cx, cy, cz), entries) in &data.deltas {
        write_i32(&mut out, *cx);
        write_i32(&mut out, *cy);
        write_i32(&mut out, *cz);
        write_u32(&mut out, entries.len() as u32);
        for &(idx, mat) in entries {
            write_u16(&mut out, idx);
            out.push(mat);
        }
    }
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("kayit klasoru olusturulamadi ({}): {e}", parent.display()))?;
        }
    }
    let tmp = path.with_extension("save.tmp");
    {
        use std::io::Write;
        let mut f = fs::File::create(&tmp)
            .map_err(|e| format!("kayit yazilamadi ({}): {e}", tmp.display()))?;
        f.write_all(&out)
            .map_err(|e| format!("kayit yazilamadi ({}): {e}", tmp.display()))?;
        f.sync_all()
            .map_err(|e| format!("kayit diske eslenemedi ({}): {e}", tmp.display()))?;
    }
    if let Err(e) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("kayit tamamlanamadi ({}): {e}", path.display()));
    }
    Ok(())
}

impl MirugengApp {
    pub(crate) fn build_save_data(&self) -> SaveData {
        SaveData {
            seed: self.seed,
            feet: self.player.feet_pos,
            yaw: self.player.yaw,
            pitch: self.player.pitch,
            game_mode: self.game_mode,
            inventory: self.inventory.clone(),
            sun_angle: self.sun_angle,
            auto_sun: self.auto_sun,
            time_scale: self.time_scale,
            world_time: self.world_time,
            health: self.vitals.health,
            energy: self.vitals.energy,
            hunger: self.vitals.hunger,
            thirst: self.vitals.thirst,
            day_count: self.vitals.day_count.max(1),
            weather_mode: weather_mode_to_u8(self.weather.mode),
            deltas: self.world.export_deltas(),
        }
    }

    pub(crate) fn save_game_now(&mut self, announce: bool) -> bool {
        let data = self.build_save_data();
        let count = data.deltas.len();
        match write_save_file(&data) {
            Ok(path) => {
                if announce {
                    let msg = format!(
                        "Kaydedildi: {} degisen chunk -> {}",
                        count,
                        path.display()
                    );
                    self.chat.push_line(&msg, ChatLineKind::Success);
                    self.chat.show_timer = self.chat.show_timer.max(4.0);
                    self.menu_dirty = true;
                    println!("[Mirugeng] {msg}");
                }
                true
            }
            Err(e) => {
                eprintln!("[Mirugeng] Kayit hatasi: {e}");
                if announce {
                    let msg = format!("Kayit hatasi: {e}");
                    self.chat.push_line(&msg, ChatLineKind::Error);
                    self.chat.show_timer = self.chat.show_timer.max(5.0);
                    self.menu_dirty = true;
                }
                false
            }
        }
    }

    /// Uygulama içinden (`F4` veya `/load`) kayıt dosyasını yeniden yükler.
    pub(crate) fn load_game_from_disk(&mut self) -> bool {
        let save = match load_save_file_from(&save_path()) {
            Ok(Some(s)) => s,
            Ok(None) => {
                self.chat.push_line("Kayit dosyasi bulunamadi.", ChatLineKind::Info);
                self.chat.show_timer = self.chat.show_timer.max(4.0);
                self.menu_dirty = true;
                return false;
            }
            Err(e) => {
                let msg = format!("Kayit yuklenemedi: {e}");
                self.chat.push_line(&msg, ChatLineKind::Error);
                self.chat.show_timer = self.chat.show_timer.max(5.0);
                self.menu_dirty = true;
                eprintln!("[Mirugeng] {msg}");
                return false;
            }
        };
        let seed = save.seed;
        let feet_v = save.feet.as_vec3();
        let t0 = std::time::Instant::now();
        let mut built = crate::world_gen::build_landscape_parallel(seed, feet_v);
        let near_chunks = std::mem::take(&mut built.near_chunks);
        let initial_keys = std::mem::take(&mut built.initial_keys);
        let mut world = EditableMicroWorld::new_from_chunks(seed, near_chunks);
        let edited_keys: Vec<(i32, i32, i32)> = save
            .deltas
            .iter()
            .filter(|(_, entries)| !entries.is_empty())
            .map(|&(k, _)| k)
            .collect();
        let mut startup_uploads = std::collections::VecDeque::new();
        for (key, origin, mesh) in world.import_deltas(save.deltas) {
            startup_uploads.push_back((key, origin, MICRO_VOXEL_M, mesh));
        }
        let mut streamer = mirugeng_voxel::InfiniteChunkStreamer::new(seed, initial_keys);
        streamer.set_lod_quality(self.lod_quality);
        streamer.set_forward_shift_ratio(self.forward_shift_ratio);
        streamer.register_edited_lod0_chunks(&edited_keys);
        collect_loaded_edited_uploads(&mut world, &streamer, &edited_keys, &mut startup_uploads);

        self.seed = seed;
        self.world = world;
        self.streamer = streamer;
        self.reset_world_state(seed);
        self.pending_gpu_chunk_uploads = startup_uploads;
        self.stream_pending = 0;
        self.player.feet_pos = save.feet;
        self.player.yaw = save.yaw;
        self.player.pitch = save.pitch;
        self.player.vel_y = 0.0;
        self.player.glide_vel = Vec3::ZERO;
        self.player.grounded = false;
        self.player.glide_mode = false;
        self.player.fly_mode = false;
        self.frozen_cull_vp = None;
        self.inventory = save.inventory;
        self.game_mode = save.game_mode;
        self.sun_angle = save.sun_angle;
        self.auto_sun = save.auto_sun;
        self.time_scale = save.time_scale;
        self.world_time = save.world_time;
        self.vitals.reset(save.sun_angle);
        self.vitals.health = save.health;
        self.vitals.energy = save.energy;
        self.vitals.hunger = save.hunger;
        self.vitals.thirst = save.thirst;
        self.vitals.day_count = save.day_count.max(1);
        self.weather.mode = weather_mode_from_u8(save.weather_mode);
        if self.game_mode == GameMode::Survival {
            self.tool_mode = crate::build_mode::ToolMode::DestroyPhysics;
        }
        self.apply_active_hotbar_item();

        if let Some(state) = self.render.as_mut() {
            if let Err(e) = state.pipeline.replace_world_buffers(
                &state.ctx,
                bytemuck::cast_slice(&built.vertices),
                bytemuck::cast_slice(&built.indices),
                built.chunks,
            ) {
                eprintln!("[Mirugeng] GPU kayit yukleme hatasi: {e}");
            }
            if self.trees_enabled {
                let (tree_lists, _) =
                    crate::island_trees::generate_island_trees(seed, feet_v);
                state
                    .pipeline
                    .update_static_flora_instances(DVec3::ZERO, &tree_lists);
                *self.flora_lists = tree_lists;
                self.static_flora_colliders
                    .rebuild(self.flora_lists.as_slice());
            }
        }
        self.menu_dirty = true;
        let msg = format!(
            "Kayit yuklendi (SEED: {}, {} degisiklik, {:.0} ms).",
            seed,
            edited_keys.len(),
            t0.elapsed().as_secs_f32() * 1000.0
        );
        self.chat.push_line(&msg, ChatLineKind::Success);
        self.chat.show_timer = self.chat.show_timer.max(4.0);
        println!("[Mirugeng] {msg}");
        true
    }
}

// Kullanılmayan uyarıları önlemek için tip bağlantısı (ileride hızlı yükleme için hazır).
#[allow(dead_code)]
fn _save_chunk_mesh_type_hint(_: ChunkKey, _: [f32; 3], _: GreedyChunkMesh) {}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::inventory::{ItemStack, INV_TOTAL_SLOTS};

    fn unique_temp_save_path(tag: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "mirugeng_{}_{}_{}.save",
            tag,
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    #[test]
    fn test_save_roundtrip_preserves_deltas_inventory_and_player() {
        let mut inv = InventoryState::empty();
        inv.active_slot = 3;
        inv.slots[0] = Some(ItemStack::new(1, 777));
        inv.slots[7] = Some(ItemStack::new(2, 42));
        inv.voxel_remainder[1] = 321;
        let data = SaveData {
            seed: 123_456_789,
            feet: DVec3::new(12.5, 84.25, -33.75),
            yaw: 1.25,
            pitch: -0.4,
            game_mode: GameMode::Creative,
            inventory: inv,
            sun_angle: 0.7,
            auto_sun: false,
            time_scale: 2.0,
            world_time: 99.5,
            health: 73.5,
            energy: 42.25,
            hunger: 61.0,
            thirst: 18.75,
            day_count: 14,
            weather_mode: weather_mode_to_u8(crate::weather::WeatherMode::Storm),
            deltas: vec![
                ((1, 2, 3), vec![(0u16, 1u8), (17, 0x20), (32767, 1)]),
                ((-4, 5, -6), vec![(10u16, 9u8)]),
            ],
        };
        let path = unique_temp_save_path("save_roundtrip");
        write_save_file_to(&path, &data).expect("save yazilmali");
        let loaded = load_save_file_from(&path)
            .expect("save okunmali")
            .expect("save bulunmali");
        let _ = fs::remove_file(&path);
        assert_eq!(loaded.seed, data.seed);
        assert_eq!(loaded.feet, data.feet);
        assert_eq!(loaded.yaw, data.yaw);
        assert_eq!(loaded.pitch, data.pitch);
        assert_eq!(loaded.game_mode, GameMode::Creative);
        assert_eq!(loaded.inventory.active_slot, 3);
        assert_eq!(loaded.inventory.slots[0].map(|s| (s.item, s.count)), Some((1, 777)));
        assert_eq!(loaded.inventory.slots[7].map(|s| (s.item, s.count)), Some((2, 42)));
        assert_eq!(loaded.inventory.voxel_remainder[1], 321);
        assert_eq!(loaded.deltas, data.deltas);
        assert_eq!(loaded.sun_angle, data.sun_angle);
        assert!(!loaded.auto_sun);
        assert_eq!(loaded.time_scale, data.time_scale);
        assert_eq!(loaded.world_time, data.world_time);
        assert_eq!(loaded.health, data.health);
        assert_eq!(loaded.energy, data.energy);
        assert_eq!(loaded.hunger, data.hunger);
        assert_eq!(loaded.thirst, data.thirst);
        assert_eq!(loaded.day_count, 14);
        assert_eq!(
            weather_mode_from_u8(loaded.weather_mode),
            crate::weather::WeatherMode::Storm
        );
        let _ = INV_TOTAL_SLOTS;
    }

    #[test]
    fn test_save_v1_backward_compat_defaults_v2_fields() {
        let mut out = Vec::new();
        out.extend_from_slice(SAVE_MAGIC);
        write_u32(&mut out, 1);
        write_u64(&mut out, 4242);
        write_f64(&mut out, 1.0);
        write_f64(&mut out, 20.0);
        write_f64(&mut out, -3.0);
        write_f32(&mut out, 0.5);
        write_f32(&mut out, -0.2);
        out.push(0); // Survival
        write_inv(&mut out, &InventoryState::empty());
        write_f32(&mut out, 0.26);
        out.push(1);
        write_f32(&mut out, 1.0);
        write_f32(&mut out, 12.0);
        write_u32(&mut out, 0); // 0 chunk deltas

        let path = unique_temp_save_path("save_v1_compat");
        fs::write(&path, &out).expect("v1 yazilmali");
        let loaded = load_save_file_from(&path)
            .expect("v1 okunmali")
            .expect("v1 bulunmali");
        let _ = fs::remove_file(&path);
        assert_eq!(loaded.seed, 4242);
        assert_eq!(loaded.health, 100.0);
        assert_eq!(loaded.energy, 100.0);
        assert_eq!(loaded.hunger, 100.0);
        assert_eq!(loaded.thirst, 100.0);
        assert_eq!(loaded.day_count, 1);
        assert_eq!(
            weather_mode_from_u8(loaded.weather_mode),
            crate::weather::WeatherMode::Clear
        );
    }

    #[test]
    fn test_save_rejects_invalid_deltas_and_nan_values() {
        let base = SaveData {
            seed: 77,
            feet: DVec3::new(0.0, 10.0, 0.0),
            yaw: 0.0,
            pitch: 0.0,
            game_mode: GameMode::Survival,
            inventory: InventoryState::empty(),
            sun_angle: 0.26,
            auto_sun: true,
            time_scale: 1.0,
            world_time: 1.0,
            health: 90.0,
            energy: 80.0,
            hunger: 70.0,
            thirst: 60.0,
            day_count: 2,
            weather_mode: weather_mode_to_u8(crate::weather::WeatherMode::Rain),
            deltas: Vec::new(),
        };

        // 1. Out-of-bounds voxel delta index (>= 32_768)
        let mut bad_idx = SaveData {
            deltas: vec![((0, 0, 0), vec![(32_768u16, 1u8)])],
            ..base
        };
        let path_idx = unique_temp_save_path("save_bad_delta_idx");
        write_save_file_to(&path_idx, &bad_idx).unwrap();
        assert!(load_save_file_from(&path_idx).is_err());
        let _ = fs::remove_file(&path_idx);

        // 2. Invalid material u8::MAX in delta
        bad_idx.deltas = vec![((0, 0, 0), vec![(5u16, u8::MAX)])];
        let path_mat = unique_temp_save_path("save_bad_delta_mat");
        write_save_file_to(&path_mat, &bad_idx).unwrap();
        assert!(load_save_file_from(&path_mat).is_err());
        let _ = fs::remove_file(&path_mat);

        // 3. NaN in vitals
        bad_idx.deltas.clear();
        bad_idx.health = f32::NAN;
        let path_nan = unique_temp_save_path("save_bad_vitals_nan");
        write_save_file_to(&path_nan, &bad_idx).unwrap();
        assert!(load_save_file_from(&path_nan).is_err());
        let _ = fs::remove_file(&path_nan);

        // 4. NaN in player coordinates
        bad_idx.health = 50.0;
        bad_idx.feet.y = f64::INFINITY;
        let path_inf = unique_temp_save_path("save_bad_feet_inf");
        write_save_file_to(&path_inf, &bad_idx).unwrap();
        assert!(load_save_file_from(&path_inf).is_err());
        let _ = fs::remove_file(&path_inf);
    }
}
