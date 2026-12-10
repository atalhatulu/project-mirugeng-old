//! Prosedürel DSP + veri yolu (bus) tabanlı gerçek zamanlı ses motoru (`cpal`).
//!
//! Mimari:
//! - Veri yolları: `Master <- { Sfx, Ambience, Ui }` (kareli kaydırıcı eğrisi, 0'da tam sessizlik)
//! - Ana sınırlayıcı: 0 dBFS taşmasını önleyen yumuşak `tanh` tavanı
//! - Yan zincir (ducking): güçlü darbe/ağaç devrilme seslerinde ortam sesini geçici olarak kısar
//! - Tekrar kırıcı: her çalımda küçük perde (±1 yarım ton) ve ses düzeyi (±1.5 dB) çeşitlemesi
//! - İsteğe bağlı `.wav` geçersiz kılma: `assets/audio/<ad>.wav` (16-bit PCM) varsa prosedürel sesi değiştirir

use std::f32::consts::TAU;
use std::path::Path;
use std::sync::{Arc, Mutex};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

const MAX_VOICES: usize = 24;
const MASTER_HEADROOM: f32 = 0.78;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub enum AudioBus {
    Sfx,
    Ambience,
    Ui,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum SoundId {
    FootstepGrass = 0,
    FootstepStone = 1,
    FootstepSand = 2,
    FootstepSnow = 3,
    FootstepWood = 4,
    FootstepWater = 5,
    Jump = 6,
    Land = 7,
    HitWood = 8,
    HitStone = 9,
    HitDirt = 10,
    HitSoft = 11,
    BlockPlace = 12,
    BlockBreak = 13,
    TreeFall = 14,
    ItemPickup = 15,
    CraftSuccess = 16,
    SplashEnter = 17,
    SplashExit = 18,
    UiClick = 19,
    UiOpen = 20,
}

impl SoundId {
    pub const COUNT: usize = 21;

    pub const ALL: [SoundId; Self::COUNT] = [
        SoundId::FootstepGrass,
        SoundId::FootstepStone,
        SoundId::FootstepSand,
        SoundId::FootstepSnow,
        SoundId::FootstepWood,
        SoundId::FootstepWater,
        SoundId::Jump,
        SoundId::Land,
        SoundId::HitWood,
        SoundId::HitStone,
        SoundId::HitDirt,
        SoundId::HitSoft,
        SoundId::BlockPlace,
        SoundId::BlockBreak,
        SoundId::TreeFall,
        SoundId::ItemPickup,
        SoundId::CraftSuccess,
        SoundId::SplashEnter,
        SoundId::SplashExit,
        SoundId::UiClick,
        SoundId::UiOpen,
    ];

    fn bus(self) -> AudioBus {
        match self {
            SoundId::UiClick | SoundId::UiOpen => AudioBus::Ui,
            _ => AudioBus::Sfx,
        }
    }

    fn wav_name(self) -> &'static str {
        match self {
            SoundId::FootstepGrass => "footstep_grass",
            SoundId::FootstepStone => "footstep_stone",
            SoundId::FootstepSand => "footstep_sand",
            SoundId::FootstepSnow => "footstep_snow",
            SoundId::FootstepWood => "footstep_wood",
            SoundId::FootstepWater => "footstep_water",
            SoundId::Jump => "jump",
            SoundId::Land => "land",
            SoundId::HitWood => "hit_wood",
            SoundId::HitStone => "hit_stone",
            SoundId::HitDirt => "hit_dirt",
            SoundId::HitSoft => "hit_soft",
            SoundId::BlockPlace => "block_place",
            SoundId::BlockBreak => "block_break",
            SoundId::TreeFall => "tree_fall",
            SoundId::ItemPickup => "item_pickup",
            SoundId::CraftSuccess => "craft_success",
            SoundId::SplashEnter => "splash_enter",
            SoundId::SplashExit => "splash_exit",
            SoundId::UiClick => "ui_click",
            SoundId::UiOpen => "ui_open",
        }
    }

    fn duck_strength(self) -> f32 {
        match self {
            SoundId::TreeFall => 0.45,
            SoundId::BlockBreak | SoundId::SplashEnter => 0.25,
            SoundId::Land => 0.15,
            _ => 0.0,
        }
    }
}

/// 0..1 ayar kaydırıcısını algısal olarak dengeli doğrusal kazanca çevirir (0'da tam sessizlik).
#[inline]
pub fn slider_to_gain(slider: f32) -> f32 {
    let s = slider.clamp(0.0, 1.0);
    if s <= 0.001 {
        0.0
    } else {
        s * s
    }
}

struct ActiveVoice {
    samples: Arc<[f32]>,
    pos: f64,
    rate: f64,
    gain_l: f32,
    gain_r: f32,
    bus: AudioBus,
    age: u64,
}

struct AmbienceState {
    wind_target: f32,
    rain_target: f32,
    underwater_target: f32,
    altitude_target: f32,
    wind_cur: f32,
    rain_cur: f32,
    underwater_cur: f32,
    rng: u64,
    wind_lp1: f32,
    wind_lp2: f32,
    rain_lp: f32,
    rain_hp: f32,
    uw_lp: f32,
    uw_phase: f32,
    drop_env: f32,
    drop_phase: f32,
    drop_freq: f32,
}

impl AmbienceState {
    fn new() -> Self {
        Self {
            wind_target: 0.15,
            rain_target: 0.0,
            underwater_target: 0.0,
            altitude_target: 68.0,
            wind_cur: 0.0,
            rain_cur: 0.0,
            underwater_cur: 0.0,
            rng: 0x5EED_A0D1_0F01_1234,
            wind_lp1: 0.0,
            wind_lp2: 0.0,
            rain_lp: 0.0,
            rain_hp: 0.0,
            uw_lp: 0.0,
            uw_phase: 0.0,
            drop_env: 0.0,
            drop_phase: 0.0,
            drop_freq: 900.0,
        }
    }

    #[inline]
    fn next_white(&mut self) -> f32 {
        self.rng = self
            .rng
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let u = ((self.rng >> 40) as f32) / ((1u32 << 24) as f32);
        u * 2.0 - 1.0
    }

    fn next_stereo(&mut self, inv_sr: f32) -> (f32, f32) {
        let smooth = (inv_sr * 3.5).min(0.05);
        self.wind_cur += (self.wind_target - self.wind_cur) * smooth;
        self.rain_cur += (self.rain_target - self.rain_cur) * smooth;
        self.underwater_cur += (self.underwater_target - self.underwater_cur) * (smooth * 2.5);

        let w1 = self.next_white();
        let w2 = self.next_white();

        // Rüzgar: 2-kutuplu alçak geçiren filtre, rüzgar ve irtifa arttıkça açılır
        let alt_boost = ((self.altitude_target - 85.0) / 140.0).clamp(0.0, 1.0);
        let wind_cut = (140.0 + self.wind_cur * 360.0 + alt_boost * 240.0) * inv_sr * TAU;
        let wc = wind_cut.clamp(0.005, 0.35);
        self.wind_lp1 += (w1 - self.wind_lp1) * wc;
        self.wind_lp2 += (self.wind_lp1 - self.wind_lp2) * (wc * 0.75);
        let wind_gain = (0.04 + self.wind_cur * 0.16 + alt_boost * 0.08) * (1.0 - self.underwater_cur * 0.85);
        let wind_l = self.wind_lp2 * wind_gain;
        let wind_r = (self.wind_lp2 * 0.82 + self.wind_lp1 * 0.18) * wind_gain;

        // Yağmur: yüksek bantlı damla hışırtısı + seyrek damla tınısı
        let rain_raw = w2 - self.rain_hp;
        self.rain_hp += rain_raw * (1400.0 * inv_sr * TAU).clamp(0.02, 0.45);
        self.rain_lp += (rain_raw - self.rain_lp) * (5200.0 * inv_sr * TAU).clamp(0.05, 0.75);
        if self.rain_cur > 0.05 && self.drop_env < 0.001 {
            let roll = self.next_white() * 0.5 + 0.5;
            if roll < self.rain_cur * 14.0 * inv_sr {
                self.drop_env = 0.06 * self.rain_cur;
                self.drop_freq = 750.0 + (self.next_white() * 0.5 + 0.5) * 900.0;
                self.drop_phase = 0.0;
            }
        }
        let mut drop_s = 0.0;
        if self.drop_env > 0.0005 {
            self.drop_phase += self.drop_freq * inv_sr * TAU;
            drop_s = self.drop_phase.sin() * self.drop_env;
            self.drop_env *= 1.0 - (48.0 * inv_sr).min(0.2);
        }
        let rain_gain = self.rain_cur * 0.22 * (1.0 - self.underwater_cur * 0.88);
        let rain_l = (self.rain_lp * rain_gain) + drop_s;
        let rain_r = (self.rain_lp * rain_gain * 0.92) + drop_s * 0.8;

        // Su altı: boğuk derin su uğultusu
        let uw_s = if self.underwater_cur > 0.005 {
            self.uw_lp += (w1 - self.uw_lp) * (160.0 * inv_sr * TAU).clamp(0.004, 0.12);
            self.uw_phase = (self.uw_phase + 58.0 * inv_sr * TAU) % TAU;
            let hum = self.uw_phase.sin() * 0.025 + self.uw_lp * 0.22;
            hum * self.underwater_cur
        } else {
            0.0
        };

        (wind_l + rain_l + uw_s, wind_r + rain_r + uw_s)
    }
}

struct MixerState {
    sample_rate: u32,
    master_slider: f32,
    sfx_slider: f32,
    ambience_slider: f32,
    ui_slider: f32,
    voices: Vec<ActiveVoice>,
    voice_counter: u64,
    rng: u64,
    ambience: AmbienceState,
    duck_target: f32,
    duck_env: f32,
}

impl MixerState {
    fn new(sample_rate: u32) -> Self {
        Self {
            sample_rate: sample_rate.max(8_000),
            master_slider: 0.80,
            sfx_slider: 0.85,
            ambience_slider: 0.65,
            ui_slider: 0.75,
            voices: Vec::with_capacity(MAX_VOICES),
            voice_counter: 0,
            rng: 0xC0FF_EE12_3456_789A,
            ambience: AmbienceState::new(),
            duck_target: 0.0,
            duck_env: 0.0,
        }
    }

    #[inline]
    fn next_rand01(&mut self) -> f32 {
        self.rng = self
            .rng
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((self.rng >> 40) as f32) / ((1u32 << 24) as f32)
    }

    fn spawn_voice(
        &mut self,
        samples: Arc<[f32]>,
        bus: AudioBus,
        base_gain: f32,
        pan: f32,
        pitch_jitter: f32,
        gain_jitter: f32,
        duck_strength: f32,
    ) {
        if samples.is_empty() {
            return;
        }
        let r_p = self.next_rand01() * 2.0 - 1.0;
        let r_g = self.next_rand01() * 2.0 - 1.0;
        let rate = (1.0 + r_p * pitch_jitter).clamp(0.5, 2.0) as f64;
        let gain = (base_gain * (1.0 + r_g * gain_jitter)).clamp(0.0, 2.0);
        let p = pan.clamp(-1.0, 1.0);
        let gain_l = gain * ((1.0 - p) * 0.5).sqrt();
        let gain_r = gain * ((1.0 + p) * 0.5).sqrt();

        self.voice_counter = self.voice_counter.wrapping_add(1);
        let voice = ActiveVoice {
            samples,
            pos: 0.0,
            rate,
            gain_l,
            gain_r,
            bus,
            age: self.voice_counter,
        };
        if self.voices.len() < MAX_VOICES {
            self.voices.push(voice);
        } else if let Some((oldest_i, _)) = self
            .voices
            .iter()
            .enumerate()
            .min_by_key(|(_, v)| v.age)
        {
            self.voices[oldest_i] = voice;
        }
        if duck_strength > self.duck_target {
            self.duck_target = duck_strength.clamp(0.0, 0.75);
        }
    }

    fn render_stereo_frames(&mut self, out: &mut [f32], channels: usize) {
        let ch = channels.max(1);
        let frames = out.len() / ch;
        let inv_sr = 1.0 / (self.sample_rate as f32);
        let master = slider_to_gain(self.master_slider);
        let sfx_g = slider_to_gain(self.sfx_slider);
        let amb_g = slider_to_gain(self.ambience_slider);
        let ui_g = slider_to_gain(self.ui_slider);

        let attack_coeff = (inv_sr / 0.015).min(0.25);
        let release_coeff = (inv_sr / 0.400).min(0.05);

        for f in 0..frames {
            if self.duck_target > self.duck_env {
                self.duck_env += (self.duck_target - self.duck_env) * attack_coeff;
            } else {
                self.duck_env += (self.duck_target - self.duck_env) * release_coeff;
            }
            self.duck_target *= 1.0 - (inv_sr * 12.0).min(0.05);

            let (amb_l, amb_r) = self.ambience.next_stereo(inv_sr);
            let duck_mult = (1.0 - self.duck_env).clamp(0.25, 1.0);
            let mut sum_l = amb_l * amb_g * duck_mult;
            let mut sum_r = amb_r * amb_g * duck_mult;

            let mut vi = 0;
            while vi < self.voices.len() {
                let v = &mut self.voices[vi];
                let idx = v.pos as usize;
                if idx >= v.samples.len() {
                    self.voices.swap_remove(vi);
                    continue;
                }
                let frac = (v.pos - idx as f64) as f32;
                let s0 = v.samples[idx];
                let s1 = v.samples.get(idx + 1).copied().unwrap_or(0.0);
                let sample = s0 + (s1 - s0) * frac;
                let bus_g = match v.bus {
                    AudioBus::Sfx => sfx_g,
                    AudioBus::Ambience => amb_g * duck_mult,
                    AudioBus::Ui => ui_g,
                };
                sum_l += sample * v.gain_l * bus_g;
                sum_r += sample * v.gain_r * bus_g;
                v.pos += v.rate;
                vi += 1;
            }

            let out_l = (sum_l * master * MASTER_HEADROOM).tanh();
            let out_r = (sum_r * master * MASTER_HEADROOM).tanh();
            let base = f * ch;
            if ch == 1 {
                out[base] = 0.5 * (out_l + out_r);
            } else {
                out[base] = out_l;
                out[base + 1] = out_r;
                for c in 2..ch {
                    out[base + c] = 0.0;
                }
            }
        }
    }
}

pub struct AudioSystem {
    mixer: Arc<Mutex<MixerState>>,
    buffers: [Arc<[f32]>; SoundId::COUNT],
    _stream: Option<cpal::Stream>,
    pub master_volume: f32,
    pub sfx_volume: f32,
    pub ambience_volume: f32,
}

impl AudioSystem {
    /// Varsayılan ses aygıtını açar; aygıt yoksa veya başsız ortamda sessiz moda geçer.
    pub fn new() -> Self {
        let host = cpal::default_host();
        let Some(device) = host.default_output_device() else {
            return Self::disabled();
        };
        let Ok(config) = device.default_output_config() else {
            return Self::disabled();
        };
        let sample_rate = config.sample_rate().0;
        let channels = config.channels() as usize;
        let mixer = Arc::new(Mutex::new(MixerState::new(sample_rate)));
        let buffers = build_sound_bank(sample_rate);
        let mixer_cb = Arc::clone(&mixer);

        let err_fn = |err| {
            eprintln!("[Mirugeng Audio] akis hatasi: {err}");
        };
        let stream_res = match config.sample_format() {
            cpal::SampleFormat::F32 => device.build_output_stream(
                &config.into(),
                move |data: &mut [f32], _| {
                    if let Ok(mut m) = mixer_cb.try_lock() {
                        m.render_stereo_frames(data, channels);
                    } else {
                        data.fill(0.0);
                    }
                },
                err_fn,
                None,
            ),
            cpal::SampleFormat::I16 => device.build_output_stream(
                &config.into(),
                move |data: &mut [i16], _| {
                    let mut tmp = vec![0.0f32; data.len()];
                    if let Ok(mut m) = mixer_cb.try_lock() {
                        m.render_stereo_frames(&mut tmp, channels);
                    }
                    for (dst, &src) in data.iter_mut().zip(tmp.iter()) {
                        *dst = (src.clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
                    }
                },
                err_fn,
                None,
            ),
            cpal::SampleFormat::U16 => device.build_output_stream(
                &config.into(),
                move |data: &mut [u16], _| {
                    let mut tmp = vec![0.0f32; data.len()];
                    if let Ok(mut m) = mixer_cb.try_lock() {
                        m.render_stereo_frames(&mut tmp, channels);
                    }
                    for (dst, &src) in data.iter_mut().zip(tmp.iter()) {
                        *dst = ((src.clamp(-1.0, 1.0) * 0.5 + 0.5) * u16::MAX as f32) as u16;
                    }
                },
                err_fn,
                None,
            ),
            _ => return Self::disabled(),
        };

        let Ok(stream) = stream_res else {
            return Self::disabled();
        };
        if stream.play().is_err() {
            return Self::disabled();
        }

        Self {
            mixer,
            buffers,
            _stream: Some(stream),
            master_volume: 0.80,
            sfx_volume: 0.85,
            ambience_volume: 0.65,
        }
    }

    /// Testler ve ses aygıtı olmayan ortamlar için sessiz örnek.
    #[allow(dead_code)]
    pub fn disabled() -> Self {
        let sr = 44_100;
        Self {
            mixer: Arc::new(Mutex::new(MixerState::new(sr))),
            buffers: build_sound_bank(sr),
            _stream: None,
            master_volume: 0.80,
            sfx_volume: 0.85,
            ambience_volume: 0.65,
        }
    }

    pub fn play(&self, id: SoundId) {
        self.play_scaled(id, 1.0, 0.0);
    }

    pub fn play_scaled(&self, id: SoundId, gain_scale: f32, pan: f32) {
        let buf = Arc::clone(&self.buffers[id as usize]);
        let (pitch_j, gain_j) = match id.bus() {
            AudioBus::Ui => (0.02, 0.04),
            _ => (0.06, 0.14),
        };
        if let Ok(mut m) = self.mixer.lock() {
            m.spawn_voice(
                buf,
                id.bus(),
                gain_scale.clamp(0.05, 1.6),
                pan,
                pitch_j,
                gain_j,
                id.duck_strength(),
            );
        }
    }

    pub fn set_ambience(
        &self,
        wind_speed: f32,
        rain_intensity: f32,
        altitude_m: f32,
        underwater: bool,
    ) {
        if let Ok(mut m) = self.mixer.lock() {
            m.ambience.wind_target = (wind_speed / 12.0).clamp(0.08, 1.0);
            m.ambience.rain_target = rain_intensity.clamp(0.0, 1.0);
            m.ambience.altitude_target = altitude_m;
            m.ambience.underwater_target = if underwater { 1.0 } else { 0.0 };
        }
    }

    pub fn adjust_master(&mut self, delta: f32) {
        self.master_volume = ((self.master_volume + delta) * 20.0).round() / 20.0;
        self.master_volume = self.master_volume.clamp(0.0, 1.0);
        if let Ok(mut m) = self.mixer.lock() {
            m.master_slider = self.master_volume;
        }
    }

    pub fn adjust_sfx(&mut self, delta: f32) {
        self.sfx_volume = ((self.sfx_volume + delta) * 20.0).round() / 20.0;
        self.sfx_volume = self.sfx_volume.clamp(0.0, 1.0);
        if let Ok(mut m) = self.mixer.lock() {
            m.sfx_slider = self.sfx_volume;
            m.ui_slider = (self.sfx_volume * 0.9).clamp(0.0, 1.0);
        }
    }

    pub fn adjust_ambience(&mut self, delta: f32) {
        self.ambience_volume = ((self.ambience_volume + delta) * 20.0).round() / 20.0;
        self.ambience_volume = self.ambience_volume.clamp(0.0, 1.0);
        if let Ok(mut m) = self.mixer.lock() {
            m.ambience_slider = self.ambience_volume;
        }
    }

    pub fn reset_volumes(&mut self) {
        self.master_volume = 0.80;
        self.sfx_volume = 0.85;
        self.ambience_volume = 0.65;
        if let Ok(mut m) = self.mixer.lock() {
            m.master_slider = self.master_volume;
            m.sfx_slider = self.sfx_volume;
            m.ambience_slider = self.ambience_volume;
            m.ui_slider = 0.75;
        }
    }
}

fn build_sound_bank(sample_rate: u32) -> [Arc<[f32]>; SoundId::COUNT] {
    std::array::from_fn(|i| {
        let id = SoundId::ALL[i];
        let wav_path = format!("assets/audio/{}.wav", id.wav_name());
        if let Some(pcm) = try_load_wav_mono(Path::new(&wav_path), sample_rate) {
            return Arc::from(pcm);
        }
        Arc::from(synthesize_sound(id, sample_rate))
    })
}

/// İsteğe bağlı 16-bit PCM WAV yükleyici (gerçek kayıtlar bırakıldığında otomatik kullanılır).
fn try_load_wav_mono(path: &Path, target_sr: u32) -> Option<Vec<f32>> {
    let bytes = std::fs::read(path).ok()?;
    if bytes.len() < 44 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return None;
    }
    let mut pos = 12usize;
    let mut channels = 1u16;
    let mut src_sr = target_sr;
    let mut bits = 16u16;
    let mut audio_fmt = 1u16;
    let mut data_slice: Option<&[u8]> = None;
    while pos + 8 <= bytes.len() {
        let id = &bytes[pos..pos + 4];
        let sz = u32::from_le_bytes(bytes[pos + 4..pos + 8].try_into().ok()?) as usize;
        let body_start = pos + 8;
        let body_end = body_start.saturating_add(sz).min(bytes.len());
        if id == b"fmt " && body_end - body_start >= 16 {
            audio_fmt = u16::from_le_bytes([bytes[body_start], bytes[body_start + 1]]);
            channels = u16::from_le_bytes([bytes[body_start + 2], bytes[body_start + 3]]);
            src_sr = u32::from_le_bytes(bytes[body_start + 4..body_start + 8].try_into().ok()?);
            bits = u16::from_le_bytes([bytes[body_start + 14], bytes[body_start + 15]]);
        } else if id == b"data" {
            data_slice = Some(&bytes[body_start..body_end]);
        }
        pos = body_end + (sz & 1);
    }
    if audio_fmt != 1 || bits != 16 || channels == 0 || src_sr == 0 {
        return None;
    }
    let raw = data_slice?;
    let ch = channels as usize;
    let frame_bytes = ch * 2;
    let n_frames = raw.len() / frame_bytes;
    if n_frames == 0 {
        return None;
    }
    let mut mono = Vec::with_capacity(n_frames);
    for f in 0..n_frames {
        let mut acc = 0.0f32;
        for c in 0..ch {
            let off = f * frame_bytes + c * 2;
            let s = i16::from_le_bytes([raw[off], raw[off + 1]]) as f32 / 32768.0;
            acc += s;
        }
        mono.push(acc / ch as f32);
    }
    if src_sr == target_sr {
        return Some(mono);
    }
    let out_len = ((mono.len() as f64) * (target_sr as f64) / (src_sr as f64)).round() as usize;
    let mut resampled = Vec::with_capacity(out_len.max(1));
    let ratio = (src_sr as f64) / (target_sr as f64);
    for i in 0..out_len {
        let p = i as f64 * ratio;
        let idx = (p as usize).min(mono.len() - 1);
        let frac = (p - idx as f64) as f32;
        let s0 = mono[idx];
        let s1 = mono.get(idx + 1).copied().unwrap_or(s0);
        resampled.push(s0 + (s1 - s0) * frac);
    }
    Some(resampled)
}

fn synth_noise(rng: &mut u64) -> f32 {
    *rng = rng
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    let u = ((*rng >> 40) as f32) / ((1u32 << 24) as f32);
    u * 2.0 - 1.0
}

fn synthesize_sound(id: SoundId, sr: u32) -> Vec<f32> {
    let sr_f = sr as f32;
    let mut rng = 0x1234_5678_9ABC_DEF0u64 ^ ((id as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15));
    let mut out: Vec<f32> = match id {
        SoundId::FootstepGrass => {
            let n = (0.11 * sr_f) as usize;
            let mut lp = 0.0f32;
            let mut hp = 0.0f32;
            (0..n)
                .map(|i| {
                    let t = i as f32 / sr_f;
                    let env = (t / 0.012).min(1.0) * (-t * 28.0).exp();
                    let w = synth_noise(&mut rng);
                    lp += (w - lp) * 0.22;
                    hp += (lp - hp) * 0.05;
                    let rustle = (lp - hp) * 0.85;
                    let thud = (TAU * (95.0 - t * 250.0).max(40.0) * t).sin() * (-t * 45.0).exp() * 0.25;
                    (rustle + thud) * env * 0.55
                })
                .collect()
        }
        SoundId::FootstepStone => {
            let n = (0.095 * sr_f) as usize;
            let mut lp = 0.0f32;
            (0..n)
                .map(|i| {
                    let t = i as f32 / sr_f;
                    let env = (-t * 42.0).exp();
                    let w = synth_noise(&mut rng);
                    lp += (w - lp) * 0.45;
                    let click = (TAU * 520.0 * t).sin() * (-t * 75.0).exp() * 0.35
                        + (TAU * 1180.0 * t).sin() * (-t * 95.0).exp() * 0.18;
                    (lp * 0.55 + click) * env * 0.62
                })
                .collect()
        }
        SoundId::FootstepSand | SoundId::FootstepSnow => {
            let n = (0.13 * sr_f) as usize;
            let mut lp = 0.0f32;
            let mut hp = 0.0f32;
            let cut = if id == SoundId::FootstepSnow { 0.30 } else { 0.18 };
            (0..n)
                .map(|i| {
                    let t = i as f32 / sr_f;
                    let env = (t / 0.018).min(1.0) * (-t * 22.0).exp();
                    let w = synth_noise(&mut rng);
                    lp += (w - lp) * cut;
                    hp += (lp - hp) * 0.04;
                    (lp - hp) * env * 0.52
                })
                .collect()
        }
        SoundId::FootstepWood => {
            let n = (0.10 * sr_f) as usize;
            let mut lp = 0.0f32;
            (0..n)
                .map(|i| {
                    let t = i as f32 / sr_f;
                    let env = (-t * 36.0).exp();
                    let w = synth_noise(&mut rng);
                    lp += (w - lp) * 0.25;
                    let knock = (TAU * (210.0 - t * 420.0).max(110.0) * t).sin() * 0.55
                        + (TAU * 390.0 * t).sin() * (-t * 58.0).exp() * 0.22;
                    (knock + lp * 0.30) * env * 0.58
                })
                .collect()
        }
        SoundId::FootstepWater => {
            let n = (0.15 * sr_f) as usize;
            let mut lp = 0.0f32;
            let mut hp = 0.0f32;
            (0..n)
                .map(|i| {
                    let t = i as f32 / sr_f;
                    let env = (t / 0.015).min(1.0) * (-t * 18.0).exp();
                    let w = synth_noise(&mut rng);
                    lp += (w - lp) * 0.32;
                    hp += (lp - hp) * 0.08;
                    let bubble = (TAU * (340.0 + t * 900.0) * t).sin() * (-t * 34.0).exp() * 0.18;
                    ((lp - hp) * 0.8 + bubble) * env * 0.56
                })
                .collect()
        }
        SoundId::Jump => {
            let n = (0.12 * sr_f) as usize;
            let mut lp = 0.0f32;
            (0..n)
                .map(|i| {
                    let t = i as f32 / sr_f;
                    let env = (t / 0.015).min(1.0) * (-t * 24.0).exp();
                    let w = synth_noise(&mut rng);
                    lp += (w - lp) * 0.14;
                    let sweep = (TAU * (130.0 + t * 480.0) * t).sin() * 0.32;
                    (sweep + lp * 0.45) * env * 0.48
                })
                .collect()
        }
        SoundId::Land => {
            let n = (0.16 * sr_f) as usize;
            let mut lp = 0.0f32;
            (0..n)
                .map(|i| {
                    let t = i as f32 / sr_f;
                    let env = (-t * 22.0).exp();
                    let w = synth_noise(&mut rng);
                    lp += (w - lp) * 0.12;
                    let thump = (TAU * (92.0 - t * 220.0).max(36.0) * t).sin() * (-t * 26.0).exp() * 0.65;
                    (thump + lp * 0.55) * env * 0.72
                })
                .collect()
        }
        SoundId::HitWood => {
            let n = (0.14 * sr_f) as usize;
            let mut lp = 0.0f32;
            (0..n)
                .map(|i| {
                    let t = i as f32 / sr_f;
                    let env = (-t * 28.0).exp();
                    let w = synth_noise(&mut rng);
                    lp += (w - lp) * 0.28;
                    let body = (TAU * (185.0 - t * 380.0).max(95.0) * t).sin() * 0.65
                        + (TAU * 365.0 * t).sin() * (-t * 48.0).exp() * 0.28;
                    (body + lp * 0.35) * env * 0.76
                })
                .collect()
        }
        SoundId::HitStone => {
            let n = (0.13 * sr_f) as usize;
            let mut lp = 0.0f32;
            (0..n)
                .map(|i| {
                    let t = i as f32 / sr_f;
                    let env = (-t * 34.0).exp();
                    let w = synth_noise(&mut rng);
                    lp += (w - lp) * 0.52;
                    let clink = (TAU * 980.0 * t).sin() * (-t * 52.0).exp() * 0.36
                        + (TAU * 1640.0 * t).sin() * (-t * 68.0).exp() * 0.24;
                    (clink + lp * 0.48) * env * 0.72
                })
                .collect()
        }
        SoundId::HitDirt | SoundId::HitSoft => {
            let n = (0.13 * sr_f) as usize;
            let mut lp = 0.0f32;
            (0..n)
                .map(|i| {
                    let t = i as f32 / sr_f;
                    let env = (-t * 26.0).exp();
                    let w = synth_noise(&mut rng);
                    lp += (w - lp) * 0.18;
                    let thud = (TAU * (115.0 - t * 240.0).max(48.0) * t).sin() * 0.42;
                    (thud + lp * 0.65) * env * 0.66
                })
                .collect()
        }
        SoundId::BlockPlace => {
            let n = (0.11 * sr_f) as usize;
            let mut lp = 0.0f32;
            (0..n)
                .map(|i| {
                    let t = i as f32 / sr_f;
                    let env = (-t * 38.0).exp();
                    let w = synth_noise(&mut rng);
                    lp += (w - lp) * 0.26;
                    let snap = (TAU * (240.0 + t * 220.0) * t).sin() * 0.55
                        + (TAU * 480.0 * t).sin() * (-t * 65.0).exp() * 0.25;
                    (snap + lp * 0.30) * env * 0.68
                })
                .collect()
        }
        SoundId::BlockBreak => {
            let n = (0.20 * sr_f) as usize;
            let mut lp = 0.0f32;
            (0..n)
                .map(|i| {
                    let t = i as f32 / sr_f;
                    let env = (-t * 17.0).exp();
                    let w = synth_noise(&mut rng);
                    lp += (w - lp) * 0.35;
                    let crunch = (TAU * (150.0 - t * 260.0).max(55.0) * t).sin() * (-t * 25.0).exp() * 0.5
                        + lp * (0.7 + 0.3 * (TAU * 45.0 * t).sin());
                    crunch * env * 0.78
                })
                .collect()
        }
        SoundId::TreeFall => {
            let n = (0.68 * sr_f) as usize;
            let mut lp = 0.0f32;
            (0..n)
                .map(|i| {
                    let t = i as f32 / sr_f;
                    let w = synth_noise(&mut rng);
                    lp += (w - lp) * 0.16;
                    // 0..0.28s ahşap çatırdama, 0.28..0.68s yere düşme ve yaprak hışırtısı
                    let creak = if t < 0.32 {
                        let c_env = (t / 0.04).min(1.0) * (1.0 - t / 0.32);
                        let f = 140.0 - t * 180.0;
                        (TAU * f * t).sin() * (0.5 + 0.5 * (TAU * 22.0 * t).sin()) * c_env * 0.55
                    } else {
                        0.0
                    };
                    let crash = if t >= 0.24 {
                        let tc = t - 0.24;
                        let imp = (TAU * (78.0 - tc * 90.0).max(32.0) * tc).sin() * (-tc * 9.0).exp() * 0.75;
                        let leaves = lp * (-tc * 6.5).exp() * 0.65;
                        imp + leaves
                    } else {
                        0.0
                    };
                    (creak + crash) * 0.80
                })
                .collect()
        }
        SoundId::ItemPickup => {
            let n = (0.12 * sr_f) as usize;
            (0..n)
                .map(|i| {
                    let t = i as f32 / sr_f;
                    let env = (t / 0.008).min(1.0) * (-t * 32.0).exp();
                    let freq = 560.0 + t * 3400.0;
                    ((TAU * freq * t).sin() * 0.75 + (TAU * freq * 1.5 * t).sin() * 0.25) * env * 0.45
                })
                .collect()
        }
        SoundId::CraftSuccess => {
            let n = (0.28 * sr_f) as usize;
            (0..n)
                .map(|i| {
                    let t = i as f32 / sr_f;
                    let n1 = (TAU * 523.25 * t).sin() * (-t * 14.0).exp();
                    let n2 = if t > 0.07 {
                        let t2 = t - 0.07;
                        (TAU * 659.25 * t2).sin() * (-t2 * 12.0).exp()
                    } else {
                        0.0
                    };
                    let n3 = if t > 0.14 {
                        let t3 = t - 0.14;
                        (TAU * 783.99 * t3).sin() * (-t3 * 10.0).exp()
                    } else {
                        0.0
                    };
                    (n1 * 0.45 + n2 * 0.45 + n3 * 0.50) * 0.52
                })
                .collect()
        }
        SoundId::SplashEnter | SoundId::SplashExit => {
            let dur = if id == SoundId::SplashEnter { 0.36 } else { 0.22 };
            let n = (dur * sr_f) as usize;
            let mut lp = 0.0f32;
            let mut hp = 0.0f32;
            (0..n)
                .map(|i| {
                    let t = i as f32 / sr_f;
                    let env = (t / 0.015).min(1.0) * (-t * if id == SoundId::SplashEnter { 8.5 } else { 14.0 }).exp();
                    let w = synth_noise(&mut rng);
                    lp += (w - lp) * 0.28;
                    hp += (lp - hp) * 0.05;
                    let plunge = (TAU * (190.0 - t * 240.0).max(65.0) * t).sin() * (-t * 18.0).exp() * 0.32;
                    ((lp - hp) * 0.85 + plunge) * env * 0.72
                })
                .collect()
        }
        SoundId::UiClick => {
            let n = (0.045 * sr_f) as usize;
            (0..n)
                .map(|i| {
                    let t = i as f32 / sr_f;
                    let env = (-t * 95.0).exp();
                    ((TAU * 740.0 * t).sin() * 0.7 + (TAU * 1480.0 * t).sin() * 0.25) * env * 0.38
                })
                .collect()
        }
        SoundId::UiOpen => {
            let n = (0.095 * sr_f) as usize;
            (0..n)
                .map(|i| {
                    let t = i as f32 / sr_f;
                    let env = (t / 0.008).min(1.0) * (-t * 36.0).exp();
                    let f = 380.0 + t * 1800.0;
                    (TAU * f * t).sin() * env * 0.34
                })
                .collect()
        }
    };

    // Son 3 ms'de klik önleyici yumuşak kapanış
    let fade = ((0.003 * sr_f) as usize).min(out.len());
    for i in 0..fade {
        let idx = out.len() - 1 - i;
        out[idx] *= i as f32 / fade.max(1) as f32;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_slider_to_gain_curve_and_mute() {
        assert_eq!(slider_to_gain(0.0), 0.0);
        assert_eq!(slider_to_gain(-0.5), 0.0);
        assert!((slider_to_gain(0.5) - 0.25).abs() < 1e-6);
        assert!((slider_to_gain(1.0) - 1.0).abs() < 1e-6);
        assert!((slider_to_gain(1.5) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn test_procedural_buffers_are_finite_and_bounded() {
        let bank = build_sound_bank(44_100);
        for (i, buf) in bank.iter().enumerate() {
            assert!(!buf.is_empty(), "SoundId {} buffer is empty", i);
            for &s in buf.iter() {
                assert!(s.is_finite(), "SoundId {} produced non-finite sample", i);
                assert!(s.abs() <= 1.05, "SoundId {} peak out of bounds: {}", i, s);
            }
        }
    }

    #[test]
    fn test_mixer_polyphony_limiter_and_ambience_ducking() {
        let mut mixer = MixerState::new(44_100);
        let loud = Arc::from(vec![1.0f32; 4096]);
        for _ in 0..(MAX_VOICES + 10) {
            mixer.spawn_voice(Arc::clone(&loud), AudioBus::Sfx, 1.5, 0.0, 0.0, 0.0, 0.5);
        }
        assert_eq!(mixer.voices.len(), MAX_VOICES);

        let mut out = vec![0.0f32; 512 * 2];
        mixer.render_stereo_frames(&mut out, 2);
        for &s in &out {
            assert!(s.is_finite());
            assert!(s.abs() <= 1.0, "Master limiter exceeded 1.0: {}", s);
        }
        assert!(mixer.duck_env > 0.05, "Ambience ducking envelope did not engage");
    }
}
