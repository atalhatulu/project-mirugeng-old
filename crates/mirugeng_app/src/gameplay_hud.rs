//! Oyun içi HUD bileşenleri:
//! 1. Sol-Üst: Yarım daire Güneş/Ay yayı, saat (`HH:MM`), mevsim, gün sayısı ve sıcaklık (`°C`).
//! 2. Üst-Orta: Kayar yön pusulası (`N / NE / E / SE / S / SW / W / NW` + derece).
//! 3. Sol-Alt: Hayatta kalma göstergeleri (susuzluk, açlık, taşıma ağırlığı + parçalı sağlık/enerji).
//! 4. Sağ-Üst: Köşe braketli kare canlı mini harita (arazi, kıyı, ağaç örtüsü ve oyuncu yön oku).

use glam::Vec3;
use mirugeng_render::flora::{FloraInstance, SPECIES_TREE_BASE, TREE_KIND_COUNT, TREE_LOD_COUNT};
use mirugeng_render::hud::{
    DebugHudCanvas, HUD_BG, HUD_BORDER, HUD_CYAN, HUD_GAME_TOP_Y, HUD_GOLD, HUD_GREEN,
    HUD_ICON_FLAME, HUD_ICON_YELLOW, HUD_INPUT_BG, HUD_MINIMAP_Y, HUD_MUTED, HUD_RED, HUD_SHADOW,
    HUD_SURVIVAL_Y, HUD_TOTAL_HEIGHT, HUD_TRANSPARENT, HUD_WHITE, MAP_DEEP_OCEAN, MAP_DESERT,
    MAP_MOUNTAIN, MAP_POLAR_SNOW, MAP_RAINFOREST, MAP_RED_CANYON, MAP_SAVANNA, MAP_SHALLOW_OCEAN,
    MAP_TAIGA, MAP_TEMPERATE, MAP_TROPICAL_REEF, MAP_TUNDRA,
};
use mirugeng_voxel::biome_gen::BiomeId;
use mirugeng_voxel::terrain_noise::sample_biome_at;
use mirugeng_voxel::{sample_landscape_height_m, LANDSCAPE_WATER_Y_M};

use crate::inventory::{slot_mass_kg, InventoryState};
use crate::weather::WeatherSystem;

/// 1 mevsim = 10 oyun günü.
const DAYS_PER_SEASON: u32 = 10;

/// Oyun içi hayatta kalma durumları ve gün sayacı.
pub struct SurvivalVitals {
    pub health: f32,
    pub energy: f32,
    pub hunger: f32,
    pub thirst: f32,
    pub day_count: u32,
    pub damage_flash: f32,
    prev_hour: f32,
}

impl Default for SurvivalVitals {
    fn default() -> Self {
        Self::new(0.26)
    }
}

impl SurvivalVitals {
    pub fn new(initial_sun_angle: f32) -> Self {
        Self {
            health: 100.0,
            energy: 100.0,
            hunger: 100.0,
            thirst: 100.0,
            day_count: 1,
            damage_flash: 0.0,
            prev_hour: sun_angle_to_hour(initial_sun_angle),
        }
    }

    pub fn reset(&mut self, sun_angle: f32) {
        self.health = 100.0;
        self.energy = 100.0;
        self.hunger = 100.0;
        self.thirst = 100.0;
        self.day_count = 1;
        self.damage_flash = 0.0;
        self.prev_hour = sun_angle_to_hour(sun_angle);
    }

    /// Ölüm sonrası başlangıca dönüş: gün sayacını koruyarak canlılık değerlerini yeniler.
    pub fn respawn_restore(&mut self) {
        self.health = 100.0;
        self.energy = 100.0;
        self.hunger = 100.0;
        self.thirst = 100.0;
        self.damage_flash = 0.0;
    }

    /// Survival hasar uygular; sağlık `0.0`'a indiyse `true` (ölüm) döner.
    pub fn apply_damage(&mut self, dmg: f32) -> bool {
        if dmg <= 0.0 {
            return false;
        }
        self.health = (self.health - dmg).max(0.0);
        self.damage_flash = (self.damage_flash + (dmg / 35.0).clamp(0.35, 1.0)).min(1.0);
        self.health <= 0.0
    }

    /// Düşük can / açlık / susuzluk veya anlık darbe için ekran kenarı kırmızı vinyet şiddeti (`0..=255`).
    pub fn low_vitals_vignette_u8(&self, time_s: f32, creative_mode: bool) -> u8 {
        if creative_mode {
            return 0;
        }
        let mut danger = 0.0f32;
        if self.health < 25.0 {
            danger = danger.max(((25.0 - self.health) / 25.0).clamp(0.0, 1.0));
        }
        if self.hunger < 15.0 {
            danger = danger.max(((15.0 - self.hunger) / 15.0).clamp(0.0, 1.0) * 0.72);
        }
        if self.thirst < 15.0 {
            danger = danger.max(((15.0 - self.thirst) / 15.0).clamp(0.0, 1.0) * 0.72);
        }
        let pulse = 0.65 + 0.35 * (time_s * 4.2).sin().abs();
        let level = (danger * pulse).max(self.damage_flash * 0.95).clamp(0.0, 1.0);
        (level * 255.0).round() as u8
    }

    pub fn update(
        &mut self,
        dt: f32,
        sun_angle: f32,
        sprinting: bool,
        moving: bool,
        in_water: bool,
        creative_mode: bool,
    ) {
        let dt = dt.clamp(0.0, 0.1);
        let cur_hour = sun_angle_to_hour(sun_angle);
        // Gece yarısı geçişinde (23:xx -> 00:xx) gün sayacını 1 artır
        if self.prev_hour > 20.0 && cur_hour < 4.0 {
            self.day_count = self.day_count.saturating_add(1);
        }
        self.prev_hour = cur_hour;

        self.damage_flash = (self.damage_flash - dt * 2.2).max(0.0);

        if creative_mode {
            self.health = 100.0;
            self.energy = 100.0;
            self.hunger = 100.0;
            self.thirst = 100.0;
            self.damage_flash = 0.0;
            return;
        }

        // Enerji: koşarken azalır, yürürken/dururken yenilenir
        if sprinting && moving {
            self.energy = (self.energy - dt * 11.0).max(0.0);
        } else {
            let regen = if moving { 7.5 } else { 14.0 };
            self.energy = (self.energy + dt * regen).min(100.0);
        }

        // Açlık ve susuzluk yavaş ve gerçekçi hızda azalır; suda susuzluk yenilenir
        let hunger_rate = if sprinting && moving { 0.12 } else { 0.035 };
        self.hunger = (self.hunger - dt * hunger_rate).max(0.0);
        if in_water {
            self.thirst = (self.thirst + dt * 18.0).min(100.0);
        } else {
            let thirst_rate = if sprinting && moving { 0.18 } else { 0.05 };
            self.thirst = (self.thirst - dt * thirst_rate).max(0.0);
        }

        // Tok ve susuz değilken sağlık yavaşça toparlanır; açlık/susuzluk bitince 0'a inebilir
        if self.hunger > 30.0 && self.thirst > 20.0 {
            self.health = (self.health + dt * 0.8).min(100.0);
        } else if self.hunger <= 0.1 || self.thirst <= 0.1 {
            self.health = (self.health - dt * 1.2).max(0.0);
        }
    }

    pub fn consume_food(&mut self, hunger: f32, thirst: f32, health: f32) {
        self.hunger = (self.hunger + hunger).min(100.0);
        self.thirst = (self.thirst + thirst).min(100.0);
        self.health = (self.health + health).min(100.0);
    }

    pub fn season_index(&self) -> usize {
        (((self.day_count.saturating_sub(1)) / DAYS_PER_SEASON) % 4) as usize
    }

    pub fn season_label(&self) -> &'static str {
        match self.season_index() {
            0 => "YAZ",
            1 => "SONBAHAR",
            2 => "KIS",
            _ => "ILKBAHAR",
        }
    }
}

/// `sun_angle` (0 rad = 06:00 gündoğumu) değerini `0.0..24.0` saatine çevirir.
#[inline]
pub fn sun_angle_to_hour(sun_angle: f32) -> f32 {
    let frac = sun_angle.rem_euclid(std::f32::consts::TAU) / std::f32::consts::TAU;
    (frac * 24.0 + 6.0).rem_euclid(24.0)
}

/// Konum biyomu, irtifa, saat, mevsim ve hava durumuna göre ortam sıcaklığını (°C) hesaplar.
pub fn compute_ambient_temp_c(
    pos: Vec3,
    seed: u64,
    hour_f: f32,
    season_idx: usize,
    weather: &WeatherSystem,
) -> i32 {
    let biome = sample_biome_at(pos.x, pos.z, seed);
    let biome_base = match biome {
        BiomeId::Desert | BiomeId::Badlands => 31.0,
        BiomeId::Savanna | BiomeId::Jungle => 26.0,
        BiomeId::Plains | BiomeId::TemperateForest | BiomeId::Swamp => 19.0,
        BiomeId::Taiga => 10.0,
        BiomeId::Tundra => -3.0,
        BiomeId::Volcanic => 29.0,
    };
    let season_off = match season_idx {
        0 => 4.0,  // Yaz
        1 => -2.0, // Sonbahar
        2 => -9.0, // Kış
        _ => 1.0,  // İlkbahar
    };
    // Öğlen (14:00) en sıcak, gece 02:00 en soğuk (~±5°C)
    let diurnal = -5.0 * (((hour_f - 2.0) / 24.0) * std::f32::consts::TAU).cos();
    // İrtifa soğuması (deniz seviyesi 64 m üstü her 100 m'de -4.5°C)
    let alt_off = -((pos.y - LANDSCAPE_WATER_Y_M).max(0.0) * 0.045);
    let weather_off = -(weather.rain_intensity * 3.5 + weather.snow_intensity * 7.0);
    (biome_base + season_off + diurnal + alt_off + weather_off)
        .round()
        .clamp(-40.0, 55.0) as i32
}

/// Survival 5 dakikalık başlangıç döngüsü rehberi:
/// `1/5 AGAC KES` → `2/5 ALET YAP` → `3/5 TAS TOPLA` → `4/5 MESALE/ISIK YAP` → `5/5 EV INSA ET`.
/// Tüm adımlar tamamlanınca `None` döner ve satır kendiliğinden kaybolur.
pub fn survival_starter_objective(
    inv: &InventoryState,
    built_anything: bool,
) -> Option<&'static str> {
    let has_wood = inv.count_item(2) > 0;
    let has_stone = inv.count_item(1) > 0;
    let has_light = inv.count_item(10) > 0;
    let has_tool = inv.count_item(crate::catalog::ITEM_WOOD_AXE) > 0
        || inv.count_item(crate::catalog::ITEM_WOOD_PICKAXE) > 0
        || inv.count_item(crate::catalog::ITEM_STONE_AXE) > 0
        || inv.count_item(crate::catalog::ITEM_STONE_PICKAXE) > 0;

    if built_anything && has_light {
        return None;
    }
    if !has_wood && !has_tool {
        Some("1/5 AGAC KES VE ODUN TOPLA")
    } else if !has_tool {
        Some("2/5 TAB: AHSAP BALTA/KAZMA YAP")
    } else if !has_stone && !has_light {
        Some("3/5 KAZMA ILE TAS TOPLA")
    } else if !has_light {
        Some("4/5 TAB: MESALE/ISIK YAP")
    } else {
        Some("5/5 I: EV INSA ET VE ISIK KOY")
    }
}

/// 1. Sol-Üst: Yarım daire Güneş/Ay yayı, saat (`HH:MM`), sıcaklık (`°C`), mevsim ve gün sayısı.
pub fn draw_clock_weather_hud(
    canvas: &mut DebugHudCanvas,
    sun_angle: f32,
    vitals: &SurvivalVitals,
    temp_c: i32,
    objective: Option<&str>,
) {
    let y0 = HUD_GAME_TOP_Y;
    canvas.fill_rect(0, y0, 224, 64, HUD_TRANSPARENT);

    // Hafif yarı-saydam zemin şeridi (parlak gökyüzünde okunurluk)
    canvas.fill_rect(2, y0 + 4, 212, 46, HUD_BG);
    canvas.draw_rect_border(2, y0 + 4, 212, 46, 1, HUD_BORDER);

    let hour_f = sun_angle_to_hour(sun_angle);
    let hh = (hour_f.floor() as u32) % 24;
    let mm = ((hour_f.fract() * 60.0).floor() as u32) % 60;
    let is_day = (6.0..18.0).contains(&hour_f);

    // Yarım daire ufuk yayı (x=8..52, ufuk çizgisi y = y0+38)
    let arc_cx = 30i32;
    let arc_cy = (y0 + 38) as i32;
    let arc_r = 18.0f32;

    // Ufuk taban çizgisi
    canvas.fill_rect((arc_cx - 21) as usize, arc_cy as usize, 43, 1, HUD_BORDER);

    // İnce noktalı yarım daire yayı (sol ufuktan sağ ufka 180°..0°)
    for step in 0..=36 {
        let t = step as f32 / 36.0;
        let ang = std::f32::consts::PI * (1.0 - t);
        let px = (arc_cx as f32 + arc_r * ang.cos()).round() as usize;
        let py = (arc_cy as f32 - arc_r * ang.sin()).round() as usize;
        if step % 2 == 0 {
            canvas.set_pixel(px, py, HUD_MUTED);
        }
    }

    // Günün saatine göre yay üzerindeki Güneş (gündüz) veya Hilal Ay (gece) konumu
    let prog = if is_day {
        ((hour_f - 6.0) / 12.0).clamp(0.0, 1.0)
    } else {
        ((hour_f - 18.0).rem_euclid(24.0) / 12.0).clamp(0.0, 1.0)
    };
    let body_ang = std::f32::consts::PI * (1.0 - prog);
    let bx = (arc_cx as f32 + arc_r * body_ang.cos()).round() as i32;
    let by = (arc_cy as f32 - arc_r * body_ang.sin()).round() as i32;

    if is_day {
        // Parlak güneş çekirdeği + 4 yönlü kısa ışın
        draw_filled_circle(canvas, bx, by, 4, HUD_GOLD);
        draw_filled_circle(canvas, bx, by, 2, HUD_ICON_YELLOW);
        for (dx, dy) in [(-6, 0), (6, 0), (0, -6), (0, 6), (-4, -4), (4, -4), (-4, 4), (4, 4)] {
            if bx + dx >= 4 && by + dy >= (y0 + 5) as i32 && by + dy < arc_cy {
                canvas.set_pixel((bx + dx) as usize, (by + dy) as usize, HUD_GOLD);
            }
        }
    } else {
        // Hilal Ay (gümüş-mavi)
        for dy in -4i32..=4 {
            for dx in -4i32..=4 {
                let d2 = dx * dx + dy * dy;
                let cut_dx = dx - 2;
                let cut_dy = dy + 1;
                let cut2 = cut_dx * cut_dx + cut_dy * cut_dy;
                if d2 <= 16 && cut2 > 10 {
                    let px = bx + dx;
                    let py = by + dy;
                    if px >= 4 && py >= (y0 + 5) as i32 && py <= arc_cy {
                        let col = if d2 <= 9 { HUD_WHITE } else { HUD_CYAN };
                        canvas.set_pixel(px as usize, py as usize, col);
                    }
                }
            }
        }
    }

    // Üst satır: Saat (`HH:MM`) + Derece (`+19°C` / `-4°C`)
    let time_str = format!("{hh:02}:{mm:02}");
    canvas.draw_text_at(60, y0 + 11, &time_str, HUD_WHITE, 2);

    let sign = if temp_c >= 0 { "+" } else { "" };
    let temp_num = format!("{sign}{temp_c}");
    let tx = 132usize;
    let temp_col = if temp_c <= 0 {
        HUD_CYAN
    } else if temp_c >= 28 {
        HUD_GOLD
    } else {
        HUD_WHITE
    };
    canvas.draw_text_at(tx, y0 + 15, &temp_num, temp_col, 1);
    let deg_x = tx + temp_num.len() * 6 + 1;
    // Küçük 3x3 derece halkası (`°`)
    draw_degree_symbol(canvas, deg_x, y0 + 15, temp_col);
    canvas.draw_text_at(deg_x + 4, y0 + 15, "C", temp_col, 1);

    // Alt satır: Mevsim ikonu + Mevsim adı ve Gün sayısı
    let sx = 60usize;
    let sy = y0 + 34;
    let season_col = match vitals.season_index() {
        0 => HUD_GOLD,       // Yaz
        1 => HUD_ICON_FLAME, // Sonbahar
        2 => HUD_CYAN,       // Kış
        _ => HUD_GREEN,      // İlkbahar
    };
    draw_filled_circle(canvas, (sx + 3) as i32, (sy + 3) as i32, 2, season_col);
    let season_str = format!("{} - GUN {}", vitals.season_label(), vitals.day_count);
    canvas.draw_text_at(sx + 10, sy, &season_str, HUD_GOLD, 1);

    if let Some(obj) = objective {
        canvas.fill_rect(2, y0 + 52, 212, 11, HUD_BG);
        canvas.draw_text_at(6, y0 + 54, obj, HUD_CYAN, 1);
    }
}

/// 5. Üst-Orta: Kayar yön pusulası (`N / NE / E / SE / S / SW / W / NW` + `209°`).
pub fn draw_compass_hud(canvas: &mut DebugHudCanvas, yaw_rad: f32) {
    let x0 = 224usize;
    let w = 288usize;
    let y0 = HUD_GAME_TOP_Y;
    canvas.fill_rect(x0, y0, w, 64, HUD_TRANSPARENT);

    // -Z = 0° (Kuzey / N), +X = 90° (Doğu / E), +Z = 180° (Güney / S), -X = 270° (Batı / W)
    let heading_deg = (yaw_rad.to_degrees() + 90.0).rem_euclid(360.0);
    let cx = x0 + w / 2;
    let tape_y = y0 + 16;
    let px_per_deg = 1.45f32;
    let half_fov_deg = 92.0f32;

    // İnce ufuk çizgisi (merkeze doğru belirgin)
    canvas.fill_rect(x0 + 16, tape_y + 12, w - 32, 1, HUD_BORDER);

    // 15° aralıklarla yön çizgileri ve ana/ara yön etiketleri
    const CARDINALS: [(f32, &str, bool); 8] = [
        (0.0, "N", true),
        (45.0, "NE", false),
        (90.0, "E", true),
        (135.0, "SE", false),
        (180.0, "S", true),
        (225.0, "SW", false),
        (270.0, "W", true),
        (315.0, "NW", false),
    ];

    for tick_i in 0..24 {
        let deg = tick_i as f32 * 15.0;
        let mut diff = (deg - heading_deg + 540.0).rem_euclid(360.0) - 180.0;
        if diff.abs() > half_fov_deg {
            continue;
        }
        let px = (cx as f32 + diff * px_per_deg).round() as usize;
        if px < x0 + 14 || px >= x0 + w - 14 {
            continue;
        }
        let is_major = tick_i % 3 == 0; // 45° aralıklar
        let is_cardinal = tick_i % 6 == 0; // 90° aralıklar
        if is_major {
            if let Some(&(_, lbl, main_dir)) = CARDINALS
                .iter()
                .find(|&&(d, _, _)| (d - deg).abs() < 0.5)
            {
                let lw = lbl.len() * 6;
                let lx = px.saturating_sub(lw / 2);
                let col = if lbl == "N" {
                    HUD_GOLD
                } else if main_dir {
                    HUD_WHITE
                } else {
                    HUD_MUTED
                };
                if lx >= x0 + 8 && lx + lw < x0 + w - 8 {
                    canvas.draw_text_at(lx, tape_y, lbl, col, 1);
                }
            }
            let tick_h = if is_cardinal { 4 } else { 3 };
            canvas.fill_rect(px, tape_y + 10, 1, tick_h, HUD_WHITE);
        } else {
            canvas.fill_rect(px, tape_y + 3, 1, 5, HUD_MUTED);
        }
        diff = diff.abs();
        let _ = diff;
    }

    // Merkez üstte aşağı bakan küçük işaretçi (`v`)
    canvas.fill_rect(cx - 3, y0 + 6, 7, 1, HUD_GOLD);
    canvas.fill_rect(cx - 2, y0 + 7, 5, 1, HUD_GOLD);
    canvas.fill_rect(cx - 1, y0 + 8, 3, 1, HUD_GOLD);
    canvas.set_pixel(cx, y0 + 9, HUD_GOLD);

    // Merkez altta sayısal yön derecesi (`209°`)
    let deg_int = heading_deg.round() as u32 % 360;
    let deg_str = format!("{deg_int}");
    let dw = deg_str.len() * 6 + 4;
    let dx = cx.saturating_sub(dw / 2);
    canvas.draw_text_at(dx, tape_y + 18, &deg_str, HUD_WHITE, 1);
    draw_degree_symbol(canvas, dx + deg_str.len() * 6 + 1, tape_y + 18, HUD_WHITE);
}

/// 2. Sol-Alt: Susuzluk, Açlık, Taşıma Kapasitesi (dikey) + Sağlık ve Enerji (parçalı yatay).
pub fn draw_survival_vitals_hud(
    canvas: &mut DebugHudCanvas,
    vitals: &SurvivalVitals,
    inv: &InventoryState,
) {
    let y0 = HUD_SURVIVAL_Y;
    canvas.fill_rect(0, y0, 260, 72, HUD_TRANSPARENT);

    // Hafif koyu arka plan
    canvas.fill_rect(2, y0 + 4, 250, 62, HUD_BG);
    canvas.draw_rect_border(2, y0 + 4, 250, 62, 1, HUD_BORDER);

    // Envanter toplam ağırlık oranı (0..1)
    let mut total_kg = 0.0f32;
    for st in inv.slots.iter().flatten() {
        total_kg += slot_mass_kg(*st);
    }
    let max_carry_kg = 500_000.0f32;
    let weight_frac = (total_kg / max_carry_kg).clamp(0.0, 1.0);
    let weight_col = if weight_frac > 0.85 {
        HUD_RED
    } else if weight_frac > 0.60 {
        HUD_GOLD
    } else {
        HUD_WHITE
    };

    // Sol 3 dikey gösterge çubuğu (Susuzluk / Açlık / Taşıma Kapasitesi)
    let bar_h = 38usize;
    let bar_w = 6usize;
    let bar_y = y0 + 10;

    draw_vertical_gauge(
        canvas,
        12,
        bar_y,
        bar_w,
        bar_h,
        (vitals.thirst / 100.0).clamp(0.0, 1.0),
        HUD_CYAN,
    );
    draw_droplet_icon(canvas, 12, bar_y + bar_h + 5, HUD_CYAN);

    draw_vertical_gauge(
        canvas,
        26,
        bar_y,
        bar_w,
        bar_h,
        (vitals.hunger / 100.0).clamp(0.0, 1.0),
        HUD_ICON_FLAME,
    );
    draw_food_icon(canvas, 26, bar_y + bar_h + 5, HUD_ICON_FLAME);

    draw_vertical_gauge(canvas, 40, bar_y, bar_w, bar_h, weight_frac, weight_col);
    draw_weight_icon(canvas, 40, bar_y + bar_h + 5, weight_col);

    // Sağ 2 parçalı yatay gösterge (Sağlık ve Enerji)
    let seg_count = 24usize;
    let seg_x = 76usize;

    // Sağlık satırı (kırmızı kalp + parçalı çubuk + sayı)
    let hp_y = y0 + 15;
    draw_heart_icon(canvas, 58, hp_y + 1, HUD_RED);
    draw_segmented_bar(
        canvas,
        seg_x,
        hp_y,
        seg_count,
        12,
        (vitals.health / 100.0).clamp(0.0, 1.0),
        HUD_RED,
    );
    let hp_str = format!("{}", vitals.health.round() as u32);
    canvas.draw_text_at(seg_x + seg_count * 5 + 8, hp_y + 2, &hp_str, HUD_WHITE, 1);

    // Enerji satırı (sarı şimşek + parçalı çubuk + sayı)
    let en_y = y0 + 38;
    draw_bolt_icon(canvas, 59, en_y + 1, HUD_GOLD);
    draw_segmented_bar(
        canvas,
        seg_x,
        en_y,
        seg_count,
        12,
        (vitals.energy / 100.0).clamp(0.0, 1.0),
        HUD_GOLD,
    );
    let en_str = format!("{}", vitals.energy.round() as u32);
    canvas.draw_text_at(seg_x + seg_count * 5 + 8, en_y + 2, &en_str, HUD_GOLD, 1);
}

/// 4. Sağ-Üst: Canlı üstten görünümlü kare mini harita önbelleği (3. görsel tarzı).
pub struct MinimapCache {
    size: usize,
    pixels: Vec<u8>,
    last_pos: Option<Vec3>,
    last_seed: u64,
}

impl Default for MinimapCache {
    fn default() -> Self {
        Self::new()
    }
}

impl MinimapCache {
    pub const MAP_SIZE: usize = 136;

    pub fn new() -> Self {
        Self {
            size: Self::MAP_SIZE,
            pixels: vec![MAP_DEEP_OCEAN; Self::MAP_SIZE * Self::MAP_SIZE],
            last_pos: None,
            last_seed: 0,
        }
    }

    pub fn invalidate(&mut self) {
        self.last_pos = None;
    }

    /// Oyuncu `>= 1.5 m` hareket ettiğinde veya seed değiştiğinde arazi/ağaç haritasını günceller,
    /// ardından her çağrıda `HUD_MINIMAP_Y` bölgesine çerçeve + yön okuyla çizer.
    pub fn draw(
        &mut self,
        canvas: &mut DebugHudCanvas,
        player_pos: Vec3,
        yaw_rad: f32,
        seed: u64,
        flora_lists: &[Vec<FloraInstance>],
    ) {
        let need_rebuild = self.last_seed != seed
            || match self.last_pos {
                None => true,
                Some(p) => {
                    let dx = p.x - player_pos.x;
                    let dz = p.z - player_pos.z;
                    dx * dx + dz * dz >= 1.5 * 1.5
                }
            };

        if need_rebuild {
            self.rebuild_terrain(player_pos, seed, flora_lists);
            self.last_pos = Some(player_pos);
            self.last_seed = seed;
        }

        let y0 = HUD_MINIMAP_Y;
        let map_x = 8usize;
        let map_y = y0 + 16;
        let s = self.size;
        canvas.fill_rect(0, y0, 152, 160, HUD_TRANSPARENT);

        // Üst kenarda ortalı "N" etiketi + ince dikey işaret
        let n_x = map_x + s / 2 - 3;
        canvas.draw_text_at(n_x, y0 + 2, "N", HUD_WHITE, 1);
        canvas.fill_rect(map_x + s / 2, y0 + 11, 1, 4, HUD_WHITE);

        // Önbellekli harita piksellerini kopyala
        for py in 0..s {
            let row = py * s;
            for px in 0..s {
                canvas.set_pixel(map_x + px, map_y + py, self.pixels[row + px]);
            }
        }

        // İnce çerçeve + 3. görseldeki 4 beyaz köşe braketi
        canvas.draw_rect_border(map_x, map_y, s, s, 1, HUD_BORDER);
        canvas.draw_corner_brackets(map_x - 2, map_y - 2, s + 4, s + 4, 14, 2, HUD_WHITE);

        // Merkezde oyuncunun baktığı yöne dönen beyaz ok
        draw_player_arrow(
            canvas,
            (map_x + s / 2) as f32,
            (map_y + s / 2) as f32,
            yaw_rad,
        );
    }

    fn rebuild_terrain(
        &mut self,
        center: Vec3,
        seed: u64,
        flora_lists: &[Vec<FloraInstance>],
    ) {
        let s = self.size;
        let half = (s as f32) * 0.5;
        let meters_per_px = 1.0f32;
        let mut heights = vec![0.0f32; s * s];

        for py in 0..s {
            let wz = center.z + (py as f32 - half) * meters_per_px;
            for px in 0..s {
                let wx = center.x + (px as f32 - half) * meters_per_px;
                heights[py * s + px] = sample_landscape_height_m(wx, wz, seed);
            }
        }

        for py in 0..s {
            let wz = center.z + (py as f32 - half) * meters_per_px;
            for px in 0..s {
                let wx = center.x + (px as f32 - half) * meters_per_px;
                let h = heights[py * s + px];
                let code = if h < LANDSCAPE_WATER_Y_M - 6.0 {
                    MAP_DEEP_OCEAN
                } else if h < LANDSCAPE_WATER_Y_M - 1.5 {
                    MAP_SHALLOW_OCEAN
                } else if h < LANDSCAPE_WATER_Y_M + 0.3 {
                    MAP_TROPICAL_REEF
                } else if h < LANDSCAPE_WATER_Y_M + 2.2 {
                    MAP_DESERT // kumsal/kıyı şeridi
                } else {
                    let h_l = if px > 0 { heights[py * s + px - 1] } else { h };
                    let h_u = if py > 0 { heights[(py - 1) * s + px] } else { h };
                    let slope = (h - h_l) + (h - h_u);
                    if slope.abs() > 1.35 {
                        if slope > 0.0 {
                            MAP_MOUNTAIN
                        } else {
                            HUD_SHADOW
                        }
                    } else if h > 165.0 {
                        MAP_POLAR_SNOW
                    } else if h > 130.0 {
                        MAP_MOUNTAIN
                    } else {
                        match sample_biome_at(wx, wz, seed) {
                            BiomeId::Desert => MAP_DESERT,
                            BiomeId::Badlands => MAP_RED_CANYON,
                            BiomeId::Savanna => MAP_SAVANNA,
                            BiomeId::Tundra => MAP_TUNDRA,
                            BiomeId::Taiga | BiomeId::Swamp => MAP_TAIGA,
                            BiomeId::Jungle => MAP_RAINFOREST,
                            BiomeId::Volcanic => MAP_MOUNTAIN,
                            BiomeId::Plains | BiomeId::TemperateForest => MAP_TEMPERATE,
                        }
                    }
                };
                self.pixels[py * s + px] = code;
            }
        }

        // Yakındaki ağaç taçlarını haritaya dairesel yeşil benekler olarak bas (3. görsel hissi)
        let max_r = half * meters_per_px + 4.0;
        for vi in 0..TREE_KIND_COUNT {
            let slot = SPECIES_TREE_BASE + vi * TREE_LOD_COUNT;
            let Some(list) = flora_lists.get(slot) else {
                continue;
            };
            for inst in list {
                let dx = inst.pos_scale[0] - center.x;
                let dz = inst.pos_scale[2] - center.z;
                if dx.abs() > max_r || dz.abs() > max_r {
                    continue;
                }
                let mx = (half + dx / meters_per_px).round() as i32;
                let mz = (half + dz / meters_per_px).round() as i32;
                let rad = ((inst.pos_scale[3] * 1.8).round() as i32).clamp(1, 3);
                for oy in -rad..=rad {
                    for ox in -rad..=rad {
                        if ox * ox + oy * oy > rad * rad {
                            continue;
                        }
                        let tx = mx + ox;
                        let tz = mz + oy;
                        if tx >= 0 && tz >= 0 && (tx as usize) < s && (tz as usize) < s {
                            // Üst-sol kenara hafif aydınlık, alt-sağa koyu taç gölgesi
                            let c = if ox + oy < 0 {
                                MAP_RAINFOREST
                            } else {
                                MAP_TAIGA
                            };
                            self.pixels[tz as usize * s + tx as usize] = c;
                        }
                    }
                }
            }
        }
    }
}

fn draw_vertical_gauge(
    canvas: &mut DebugHudCanvas,
    x: usize,
    y: usize,
    w: usize,
    h: usize,
    frac: f32,
    fill_col: u8,
) {
    canvas.fill_rect(x, y, w, h, HUD_INPUT_BG);
    let fill_h = ((h as f32) * frac.clamp(0.0, 1.0)).round() as usize;
    if fill_h > 0 {
        canvas.fill_rect(x, y + (h - fill_h), w, fill_h, fill_col);
    }
}

fn draw_segmented_bar(
    canvas: &mut DebugHudCanvas,
    x: usize,
    y: usize,
    segments: usize,
    h: usize,
    frac: f32,
    fill_col: u8,
) {
    let filled = ((segments as f32) * frac.clamp(0.0, 1.0)).round() as usize;
    for i in 0..segments {
        let sx = x + i * 5;
        let col = if i < filled { fill_col } else { HUD_INPUT_BG };
        canvas.fill_rect(sx, y, 3, h, col);
    }
}

fn draw_filled_circle(canvas: &mut DebugHudCanvas, cx: i32, cy: i32, r: i32, col: u8) {
    let r2 = r * r;
    for dy in -r..=r {
        for dx in -r..=r {
            if dx * dx + dy * dy <= r2 {
                let px = cx + dx;
                let py = cy + dy;
                if px >= 0 && py >= 0 {
                    canvas.set_pixel(px as usize, py as usize, col);
                }
            }
        }
    }
}

fn draw_degree_symbol(canvas: &mut DebugHudCanvas, x: usize, y: usize, col: u8) {
    canvas.set_pixel(x + 1, y, col);
    canvas.set_pixel(x, y + 1, col);
    canvas.set_pixel(x + 2, y + 1, col);
    canvas.set_pixel(x + 1, y + 2, col);
}

fn draw_droplet_icon(canvas: &mut DebugHudCanvas, x: usize, y: usize, col: u8) {
    const ROWS: [u8; 6] = [0b00100, 0b01110, 0b01110, 0b11111, 0b11111, 0b01110];
    draw_mini_bitmap(canvas, x, y, &ROWS, 5, col);
}

fn draw_food_icon(canvas: &mut DebugHudCanvas, x: usize, y: usize, col: u8) {
    const ROWS: [u8; 6] = [0b01110, 0b11111, 0b11110, 0b01100, 0b00110, 0b00011];
    draw_mini_bitmap(canvas, x, y, &ROWS, 5, col);
}

fn draw_weight_icon(canvas: &mut DebugHudCanvas, x: usize, y: usize, col: u8) {
    const ROWS: [u8; 6] = [0b01110, 0b01010, 0b11111, 0b11111, 0b11111, 0b11111];
    draw_mini_bitmap(canvas, x, y, &ROWS, 5, col);
}

fn draw_heart_icon(canvas: &mut DebugHudCanvas, x: usize, y: usize, col: u8) {
    const ROWS: [u16; 8] = [
        0b011001100,
        0b111111110,
        0b111111110,
        0b111111110,
        0b011111100,
        0b001111000,
        0b000110000,
        0b000000000,
    ];
    for (ry, &bits) in ROWS.iter().enumerate() {
        for rx in 0..9usize {
            if (bits & (1 << (8 - rx))) != 0 {
                canvas.set_pixel(x + rx, y + ry, col);
            }
        }
    }
}

fn draw_bolt_icon(canvas: &mut DebugHudCanvas, x: usize, y: usize, col: u8) {
    const ROWS: [u8; 9] = [
        0b001110,
        0b011100,
        0b111000,
        0b111111,
        0b001110,
        0b011100,
        0b111000,
        0b110000,
        0b100000,
    ];
    draw_mini_bitmap(canvas, x, y, &ROWS, 6, col);
}

fn draw_mini_bitmap(
    canvas: &mut DebugHudCanvas,
    x: usize,
    y: usize,
    rows: &[u8],
    width: usize,
    col: u8,
) {
    for (ry, &bits) in rows.iter().enumerate() {
        for rx in 0..width {
            if (bits & (1 << (width - 1 - rx))) != 0 {
                canvas.set_pixel(x + rx, y + ry, col);
            }
        }
    }
}

/// Harita merkezine oyuncunun `yaw_rad` yönüne göre dönmüş beyaz yön oku çizer.
fn draw_player_arrow(canvas: &mut DebugHudCanvas, cx: f32, cy: f32, yaw_rad: f32) {
    let fx = yaw_rad.cos();
    let fz = yaw_rad.sin();
    let rx = -fz;
    let rz = fx;

    // 1 px koyu gölge + parlak beyaz ok üçgeni
    for pass in 0..2 {
        let (off, col) = if pass == 0 {
            (1.0f32, HUD_SHADOW)
        } else {
            (0.0f32, HUD_WHITE)
        };
        for dy in -6i32..=6 {
            for dx in -6i32..=6 {
                let dxf = dx as f32;
                let dyf = dy as f32;
                let along = dxf * fx + dyf * fz;
                let side = (dxf * rx + dyf * rz).abs();
                // Ok ucu along=+5, kanatlar along=-4 (çentikli)
                let in_arrow = along <= 5.2
                    && along >= -4.0
                    && side <= (5.2 - along) * 0.48
                    && !(along < -1.8 && side < (-along - 1.8) * 0.9);
                if in_arrow {
                    let px = (cx + dxf + off).round() as usize;
                    let py = (cy + dyf + off).round() as usize;
                    canvas.set_pixel(px, py, col);
                }
            }
        }
    }
}

/// Sağ-alt ekranda kısa süre görünüp kaybolan eşya/olay bildirimi (`+2.0K ODUN`, `+1 MEYVE`).
#[derive(Debug, Clone)]
pub struct PickupToast {
    pub text: String,
    pub timer: f32,
    pub color: u8,
}

#[derive(Debug, Default)]
pub struct ToastQueue {
    items: Vec<PickupToast>,
}

impl ToastQueue {
    pub fn new() -> Self {
        Self { items: Vec::new() }
    }

    pub fn push(&mut self, text: impl Into<String>, color: u8) {
        let text = text.into();
        if text.is_empty() {
            return;
        }
        // Aynı mesaj üst üste gelirse süresini yenile
        if let Some(last) = self.items.last_mut() {
            if last.text == text {
                last.timer = 2.6;
                last.color = color;
                return;
            }
        }
        self.items.push(PickupToast {
            text,
            timer: 2.6,
            color,
        });
        while self.items.len() > 4 {
            self.items.remove(0);
        }
    }

    pub fn update(&mut self, dt: f32) -> bool {
        if self.items.is_empty() {
            return false;
        }
        let before = self.items.len();
        for t in &mut self.items {
            t.timer -= dt;
        }
        self.items.retain(|t| t.timer > 0.0);
        self.items.len() != before
    }

    #[allow(dead_code)]
    pub fn clear(&mut self) {
        self.items.clear();
    }

    #[allow(dead_code)]
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// `hud_data` içinde `x=260..512, y=HUD_SURVIVAL_Y..HUD_SURVIVAL_Y+72` (`252x72`) alanına çizer.
    pub fn draw(&self, canvas: &mut DebugHudCanvas) {
        let x0 = 260usize;
        let y0 = HUD_SURVIVAL_Y;
        let area_w = 252usize;
        let area_h = 72usize;
        canvas.fill_rect(x0, y0, area_w, area_h, HUD_TRANSPARENT);
        if self.items.is_empty() {
            return;
        }
        let row_h = 16usize;
        let count = self.items.len().min(4);
        let start_y = y0 + area_h.saturating_sub(count * row_h + 2);
        for (i, toast) in self.items.iter().rev().take(4).rev().enumerate() {
            let ry = start_y + i * row_h;
            let text_w = toast.text.len().min(36) * 6;
            let box_w = (text_w + 14).clamp(52, area_w - 4);
            let bx = x0 + area_w - box_w - 2;
            let border_col = if toast.timer < 0.45 {
                HUD_MUTED
            } else {
                HUD_BORDER
            };
            let text_col = if toast.timer < 0.45 {
                HUD_MUTED
            } else {
                toast.color
            };
            canvas.fill_rect(bx, ry, box_w, 14, HUD_BG);
            canvas.draw_rect_border(bx, ry, box_w, 14, 1, border_col);
            canvas.fill_rect(bx + 2, ry + 2, 2, 10, text_col);
            canvas.draw_text_at(bx + 7, ry + 4, &toast.text, text_col, 1);
        }
    }
}

/// Düşük can / açlık / susuzluk veya darbe kırmızı kenar vinyet şiddetini (`0..=255`)
/// `hud_data` köşesindeki `(511, HUD_TOTAL_HEIGHT - 1)` kontrol baytına yazar.
pub fn write_vignette_byte(canvas: &mut DebugHudCanvas, intensity: u8) {
    canvas.set_pixel(511, HUD_TOTAL_HEIGHT - 1, intensity);
}

/// Sağ-alt ekrandaki gerçek 3B voksel raymarched elde tutulan eşya parametrelerini
/// `hud_data` son satırındaki 3 kontrol baytına (`500..=502, 951`) yazar.
/// GPU (`hud.frag`) bu baytları okuyup tam 60+ FPS gerçek 3B mikro-voksel + ateş animasyonu çizer.
pub fn write_held_viewmodel_params(
    canvas: &mut DebugHudCanvas,
    active_item: Option<usize>,
    bob_amp: f32,
    swinging: bool,
) {
    let y = HUD_TOTAL_HEIGHT - 1;
    let item_code = active_item.map(|i| ((i + 1).min(254)) as u8).unwrap_or(0);
    let bob_u8 = ((bob_amp / 0.056).clamp(0.0, 1.0) * 255.0).round() as u8;
    let swing_u8 = if swinging { 255u8 } else { 0u8 };
    canvas.set_pixel(500, y, item_code);
    canvas.set_pixel(501, y, bob_u8);
    canvas.set_pixel(502, y, swing_u8);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_sun_angle_clock_and_day_rollover() {
        assert!((sun_angle_to_hour(0.0) - 6.0).abs() < 0.01);
        assert!((sun_angle_to_hour(std::f32::consts::FRAC_PI_2) - 12.0).abs() < 0.01);
        assert!((sun_angle_to_hour(std::f32::consts::PI) - 18.0).abs() < 0.01);

        let mut v = SurvivalVitals::new(std::f32::consts::PI * 1.45); // ~23:24
        assert_eq!(v.day_count, 1);
        v.update(0.05, std::f32::consts::PI * 1.55, false, false, false, false); // ~00:36
        assert_eq!(v.day_count, 2);
        assert_eq!(v.season_label(), "YAZ");
    }

    #[test]
    fn test_gameplay_hud_draws_without_panic() {
        let mut canvas = DebugHudCanvas::new();
        let vitals = SurvivalVitals::default();
        let inv = InventoryState::empty();
        let mut minimap = MinimapCache::new();
        let empty_flora: Vec<Vec<FloraInstance>> = Vec::new();

        draw_clock_weather_hud(&mut canvas, 0.26, &vitals, 19, Some("1/5 AGAC KES VE ODUN TOPLA"));
        draw_compass_hud(&mut canvas, 1.2);
        draw_survival_vitals_hud(&mut canvas, &vitals, &inv);
        minimap.draw(&mut canvas, Vec3::new(0.0, 80.0, 0.0), 1.2, 42, &empty_flora);
    }

    #[test]
    fn test_consumable_food_restores_and_clamps_vitals() {
        let mut vitals = SurvivalVitals::default();
        vitals.hunger = 40.0;
        vitals.thirst = 70.0;
        vitals.health = 85.0;

        vitals.consume_food(35.0, 15.0, 10.0);
        assert!((vitals.hunger - 75.0).abs() < 1e-4);
        assert!((vitals.thirst - 85.0).abs() < 1e-4);
        assert!((vitals.health - 95.0).abs() < 1e-4);

        // Tekrar tüketim 100.0 üstüne taşmamalı
        vitals.consume_food(35.0, 15.0, 10.0);
        assert!((vitals.hunger - 100.0).abs() < 1e-4);
        assert!((vitals.thirst - 100.0).abs() < 1e-4);
        assert!((vitals.health - 100.0).abs() < 1e-4);
    }

    #[test]
    fn test_fall_damage_death_respawn_and_vignette() {
        let mut vitals = SurvivalVitals::default();
        vitals.day_count = 4;
        assert!(!vitals.apply_damage(80.0));
        assert!((vitals.health - 20.0).abs() < 1e-4);
        assert!(vitals.low_vitals_vignette_u8(1.0, false) > 0);
        assert_eq!(vitals.low_vitals_vignette_u8(1.0, true), 0);

        assert!(vitals.apply_damage(30.0));
        assert_eq!(vitals.health, 0.0);

        vitals.respawn_restore();
        assert_eq!(vitals.health, 100.0);
        assert_eq!(vitals.day_count, 4);
    }

    #[test]
    fn test_toast_queue_and_held_item_draw_without_panic() {
        let mut canvas = DebugHudCanvas::new();
        let mut toasts = ToastQueue::new();
        toasts.push("+2.0K ODUN", HUD_GREEN);
        toasts.push("+1 MEYVE", HUD_GOLD);
        toasts.draw(&mut canvas);
        assert_eq!(toasts.len(), 2);
        assert!(toasts.update(3.0));
        assert_eq!(toasts.len(), 0);

        write_vignette_byte(&mut canvas, 180);
    }
}
