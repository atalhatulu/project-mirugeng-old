//! Prosedürel ortam, adım, su ve kazı/inşa sesleri (`crate::audio` tabanlı).
//!
//! Ses cihazı olmayan (headless/CI) ortamlarda bile `AudioStreamDriver` sessiz ring-buffer
//! olarak çalıştığı için ana iş parçacığını bloklamadan güvenli biçimde çalışır.

use crate::audio::{AudioBus, AudioEngine, SoundClip};
use mirugeng_voxel::material;

const SAMPLE_RATE: u32 = 44100;

pub struct AmbientAudio {
    pub engine: AudioEngine,
    step_timer: f32,
    swim_timer: f32,
    ambient_timer: f32,
    ambient_tick: u32,
    was_in_water: bool,
    was_grounded: bool,
    prev_vel_y: f32,
    muted: bool,
}

impl Default for AmbientAudio {
    fn default() -> Self {
        Self::new()
    }
}

impl AmbientAudio {
    pub fn new() -> Self {
        let mut engine = AudioEngine::new();
        engine.set_bus_volume(AudioBus::Master, 0.75);
        engine.set_bus_volume(AudioBus::Sfx, 0.65);
        engine.set_bus_volume(AudioBus::Music, 0.45);
        Self::register_procedural_clips(&mut engine);
        Self {
            engine,
            step_timer: 0.0,
            swim_timer: 0.0,
            ambient_timer: 1.5,
            ambient_tick: 0,
            was_in_water: false,
            was_grounded: false,
            prev_vel_y: 0.0,
            muted: false,
        }
    }

    #[cfg(test)]
    pub fn new_silent() -> Self {
        let mut audio = Self::new();
        audio.engine.stream_driver = None;
        audio
    }

    pub fn set_muted(&mut self, muted: bool) {
        self.muted = muted;
    }

    #[allow(dead_code)]
    pub fn is_muted(&self) -> bool {
        self.muted
    }

    fn register_procedural_clips(engine: &mut AudioEngine) {
        engine.clips.insert(
            "footstep_grass".to_string(),
            synth_filtered_step("footstep_grass", 0.085, 130.0, 0.35, 0x101),
        );
        engine.clips.insert(
            "footstep_sand".to_string(),
            synth_filtered_step("footstep_sand", 0.105, 95.0, 0.55, 0x202),
        );
        engine.clips.insert(
            "footstep_stone".to_string(),
            synth_filtered_step("footstep_stone", 0.065, 210.0, 0.25, 0x303),
        );
        engine.clips.insert(
            "footstep_snow".to_string(),
            synth_filtered_step("footstep_snow", 0.100, 110.0, 0.45, 0x404),
        );
        engine.clips.insert(
            "water_splash".to_string(),
            synth_water_splash("water_splash", 0.24),
        );
        engine.clips.insert(
            "swim_stroke".to_string(),
            synth_swim_stroke("swim_stroke", 0.17),
        );
        engine.clips.insert(
            "dig_carve".to_string(),
            synth_filtered_step("dig_carve", 0.095, 155.0, 0.50, 0x505),
        );
        engine.clips.insert(
            "build_thud".to_string(),
            synth_filtered_step("build_thud", 0.080, 115.0, 0.18, 0x606),
        );
        engine.clips.insert(
            "ambient_breeze".to_string(),
            synth_ambient_swell("ambient_breeze", 0.34, false, 0x707),
        );
        engine.clips.insert(
            "ambient_rain".to_string(),
            synth_ambient_swell("ambient_rain", 0.34, true, 0x808),
        );
        engine.clips.insert(
            "ambient_chime".to_string(),
            synth_nature_chime("ambient_chime", 0.30),
        );
    }

    fn can_push_ambient(&self) -> bool {
        match &self.engine.stream_driver {
            Some(driver) => driver.buffered_samples() < 12288,
            None => true,
        }
    }

    fn play_sfx(&mut self, name: &str, volume: f32) {
        if self.muted {
            return;
        }
        self.engine
            .play_on_bus_with_volume(name, AudioBus::Sfx, volume.clamp(0.0, 1.0));
    }

    pub fn play_dig(&mut self) {
        self.play_sfx("dig_carve", 0.42);
    }

    pub fn play_build(&mut self) {
        self.play_sfx("build_thud", 0.45);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn update(
        &mut self,
        dt: f32,
        horiz_speed: f32,
        grounded: bool,
        in_water: bool,
        flying: bool,
        gliding: bool,
        vel_y: f32,
        ground_material: u8,
        rain_intensity: f32,
        wind_speed: f32,
    ) {
        if self.muted || dt <= 0.0 {
            self.was_in_water = in_water;
            self.was_grounded = grounded;
            self.prev_vel_y = vel_y;
            return;
        }

        // Su giriş sıçraması
        if !self.was_in_water && in_water {
            let splash_vol = (0.35 + (-self.prev_vel_y).max(0.0) * 0.04).clamp(0.32, 0.75);
            self.play_sfx("water_splash", splash_vol);
            self.swim_timer = 0.0;
        }

        // Yere iniş sesi
        if !self.was_grounded && grounded && !in_water && !flying && self.prev_vel_y < -3.8 {
            let land_vol = ((-self.prev_vel_y - 3.0) * 0.05).clamp(0.18, 0.55);
            let clip = footstep_clip_for_material(ground_material);
            self.play_sfx(clip, land_vol);
            self.step_timer = 0.0;
        }

        // Yürüme / koşma adım sesleri
        if grounded && !in_water && !flying && !gliding && horiz_speed > 0.8 {
            self.step_timer += dt;
            let step_interval = (1.85 / horiz_speed.max(1.5)).clamp(0.24, 0.50);
            if self.step_timer >= step_interval {
                self.step_timer -= step_interval;
                let clip = footstep_clip_for_material(ground_material);
                let vol = if horiz_speed > 7.0 { 0.34 } else { 0.24 };
                self.play_sfx(clip, vol);
            }
        } else {
            self.step_timer = 0.0;
        }

        // Yüzme kulaç sesi
        if in_water && !flying && horiz_speed > 0.6 {
            self.swim_timer += dt;
            if self.swim_timer >= 0.62 {
                self.swim_timer = 0.0;
                self.play_sfx("swim_stroke", 0.28);
            }
        } else {
            self.swim_timer = 0.0;
        }

        // Hafif ortam rüzgar / yağmur / doğa tınısı (ring buffer taşmadan)
        self.ambient_timer -= dt;
        if self.ambient_timer <= 0.0 {
            self.ambient_tick = self.ambient_tick.wrapping_add(1);
            if rain_intensity > 0.22 {
                self.ambient_timer = 0.85;
                if self.can_push_ambient() {
                    let vol = (0.14 + rain_intensity * 0.16).clamp(0.12, 0.30);
                    self.engine
                        .play_on_bus_with_volume("ambient_rain", AudioBus::Music, vol);
                }
            } else {
                self.ambient_timer = 2.6;
                if self.can_push_ambient() {
                    if self.ambient_tick % 5 == 0 {
                        self.engine.play_on_bus_with_volume(
                            "ambient_chime",
                            AudioBus::Music,
                            0.14,
                        );
                    } else {
                        let w_vol = (0.10 + wind_speed * 0.015).clamp(0.10, 0.22);
                        self.engine.play_on_bus_with_volume(
                            "ambient_breeze",
                            AudioBus::Music,
                            w_vol,
                        );
                    }
                }
            }
        }

        self.was_in_water = in_water;
        self.was_grounded = grounded;
        self.prev_vel_y = vel_y;
    }
}

fn footstep_clip_for_material(mat: u8) -> &'static str {
    match mat {
        material::SAND => "footstep_sand",
        material::SNOW => "footstep_snow",
        material::STONE | material::BASALT | material::MOSS_STONE | material::CRYSTAL => {
            "footstep_stone"
        }
        _ => "footstep_grass",
    }
}

#[inline]
fn next_noise(state: &mut u32) -> f32 {
    *state = state.wrapping_mul(1664525).wrapping_add(1013904223);
    ((*state >> 16) as f32 / 32768.0) - 1.0
}

fn synth_filtered_step(
    name: &str,
    duration_s: f32,
    base_hz: f32,
    noise_mix: f32,
    seed: u32,
) -> SoundClip {
    let len = (SAMPLE_RATE as f32 * duration_s) as usize;
    let mut samples = Vec::with_capacity(len);
    let mut rng = seed.max(1);
    let mut lp = 0.0f32;
    let mut phase = 0.0f32;
    for i in 0..len {
        let t = i as f32 / len.max(1) as f32;
        let env = (1.0 - t).powf(2.4);
        let freq = base_hz * (1.15 - 0.55 * t);
        phase += std::f32::consts::TAU * freq / SAMPLE_RATE as f32;
        let body = phase.sin();
        let raw_n = next_noise(&mut rng);
        lp += (raw_n - lp) * 0.25;
        let mixed = body * (1.0 - noise_mix) + lp * noise_mix;
        samples.push((mixed * env * 14000.0).clamp(-32767.0, 32767.0) as i16);
    }
    SoundClip {
        name: name.to_string(),
        sample_rate: SAMPLE_RATE,
        samples,
    }
}

fn synth_water_splash(name: &str, duration_s: f32) -> SoundClip {
    let len = (SAMPLE_RATE as f32 * duration_s) as usize;
    let mut samples = Vec::with_capacity(len);
    let mut rng = 0x9E37_79B9u32;
    let mut lp = 0.0f32;
    let mut phase = 0.0f32;
    for i in 0..len {
        let t = i as f32 / len.max(1) as f32;
        let env = (t * 8.0).min(1.0) * (1.0 - t).powf(1.6);
        let bubble_hz = 380.0 - 240.0 * t + (t * 28.0).sin() * 45.0;
        phase += std::f32::consts::TAU * bubble_hz / SAMPLE_RATE as f32;
        let raw_n = next_noise(&mut rng);
        lp += (raw_n - lp) * 0.18;
        let mixed = lp * 0.72 + phase.sin() * 0.28;
        samples.push((mixed * env * 15000.0).clamp(-32767.0, 32767.0) as i16);
    }
    SoundClip {
        name: name.to_string(),
        sample_rate: SAMPLE_RATE,
        samples,
    }
}

fn synth_swim_stroke(name: &str, duration_s: f32) -> SoundClip {
    let len = (SAMPLE_RATE as f32 * duration_s) as usize;
    let mut samples = Vec::with_capacity(len);
    let mut rng = 0x517C_C1B7u32;
    let mut lp = 0.0f32;
    for i in 0..len {
        let t = i as f32 / len.max(1) as f32;
        let env = (t * std::f32::consts::PI).sin().powf(1.4);
        let raw_n = next_noise(&mut rng);
        lp += (raw_n - lp) * 0.12;
        samples.push((lp * env * 11000.0).clamp(-32767.0, 32767.0) as i16);
    }
    SoundClip {
        name: name.to_string(),
        sample_rate: SAMPLE_RATE,
        samples,
    }
}

fn synth_ambient_swell(name: &str, duration_s: f32, rain: bool, seed: u32) -> SoundClip {
    let len = (SAMPLE_RATE as f32 * duration_s) as usize;
    let mut samples = Vec::with_capacity(len);
    let mut rng = seed.max(1);
    let mut lp = 0.0f32;
    let alpha = if rain { 0.22 } else { 0.045 };
    for i in 0..len {
        let t = i as f32 / len.max(1) as f32;
        let env = (t * std::f32::consts::PI).sin();
        let raw_n = next_noise(&mut rng);
        lp += (raw_n - lp) * alpha;
        let amp = if rain { 7500.0 } else { 6500.0 };
        samples.push((lp * env * amp).clamp(-32767.0, 32767.0) as i16);
    }
    SoundClip {
        name: name.to_string(),
        sample_rate: SAMPLE_RATE,
        samples,
    }
}

fn synth_nature_chime(name: &str, duration_s: f32) -> SoundClip {
    let len = (SAMPLE_RATE as f32 * duration_s) as usize;
    let mut samples = Vec::with_capacity(len);
    let mut p1 = 0.0f32;
    let mut p2 = 0.0f32;
    for i in 0..len {
        let t = i as f32 / len.max(1) as f32;
        let env = (t * 10.0).min(1.0) * (1.0 - t).powf(2.0);
        p1 += std::f32::consts::TAU * 528.0 / SAMPLE_RATE as f32;
        p2 += std::f32::consts::TAU * 792.0 / SAMPLE_RATE as f32;
        let sig = p1.sin() * 0.65 + p2.sin() * 0.35;
        samples.push((sig * env * 6000.0).clamp(-32767.0, 32767.0) as i16);
    }
    SoundClip {
        name: name.to_string(),
        sample_rate: SAMPLE_RATE,
        samples,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_procedural_clips_and_events() {
        let mut audio = AmbientAudio::new_silent();
        for key in [
            "footstep_grass",
            "footstep_sand",
            "footstep_stone",
            "footstep_snow",
            "water_splash",
            "swim_stroke",
            "dig_carve",
            "build_thud",
            "ambient_breeze",
            "ambient_rain",
            "ambient_chime",
        ] {
            let clip = audio.engine.clips.get(key).expect("missing procedural clip");
            assert_eq!(clip.sample_rate, SAMPLE_RATE);
            assert!(!clip.samples.is_empty());
        }

        // Footsteps on ground
        for _ in 0..40 {
            audio.update(1.0 / 60.0, 5.0, true, false, false, false, 0.0, material::GRASS, 0.0, 2.0);
        }
        assert_eq!(audio.engine.last_played_sound, "footstep_grass");

        // Water entry splash
        audio.update(1.0 / 60.0, 3.0, false, true, false, false, -5.0, material::WATER, 0.0, 2.0);
        assert_eq!(audio.engine.last_played_sound, "water_splash");

        // Dig & build
        audio.play_dig();
        assert_eq!(audio.engine.last_played_sound, "dig_carve");
        audio.play_build();
        assert_eq!(audio.engine.last_played_sound, "build_thud");
    }
}
