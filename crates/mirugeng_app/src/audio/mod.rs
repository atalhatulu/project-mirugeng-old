//! Prosedürel DSP + veri yolu (bus) tabanlı gerçek zamanlı ses motoru (`cpal`).
//!
//! Mimari:
//! - Veri yolları: `Master <- { Sfx, Ambience, Ui }` (kareli kaydırıcı eğrisi, 0'da tam sessizlik)
//! - Ana sınırlayıcı: 0 dBFS taşmasını önleyen yumuşak `tanh` tavanı
//! - Yan zincir (ducking): güçlü darbe/ağaç devrilme seslerinde ortam sesini geçici olarak kısar
//! - Tekrar kırıcı: her çalımda küçük perde (±1 yarım ton) ve ses düzeyi (±1.5 dB) çeşitlemesi
//! - İsteğe bağlı `.wav` geçersiz kılma: `assets/audio/<ad>.wav` (16-bit PCM) varsa prosedürel sesi değiştirir

mod mixer;
mod synth;
#[cfg(test)]
mod tests;

use mixer::MixerState;
use synth::build_sound_bank;

use std::sync::Arc;
use parking_lot::Mutex;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

pub(super) const MAX_VOICES: usize = 24;
pub(super) const MASTER_HEADROOM: f32 = 0.78;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AudioBus {
    Sfx,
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
    Thunder = 21,
}

impl SoundId {
    pub const COUNT: usize = 22;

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
        SoundId::Thunder,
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
            SoundId::Thunder => "thunder",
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
                    if let Some(mut m) = mixer_cb.try_lock() {
                        m.render_stereo_frames(data, channels);
                    } else {
                        data.fill(0.0);
                    }
                },
                err_fn,
                None,
            ),
            cpal::SampleFormat::I16 => {
                let mut tmp = vec![0.0f32; 4096];
                device.build_output_stream(
                    &config.into(),
                    move |data: &mut [i16], _| {
                        if tmp.len() < data.len() {
                            tmp.resize(data.len(), 0.0);
                        }
                        let buf = &mut tmp[..data.len()];
                        if let Some(mut m) = mixer_cb.try_lock() {
                            m.render_stereo_frames(buf, channels);
                        } else {
                            buf.fill(0.0);
                        }
                        for (dst, &src) in data.iter_mut().zip(buf.iter()) {
                            *dst = (src.clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
                        }
                    },
                    err_fn,
                    None,
                )
            }
            cpal::SampleFormat::U16 => {
                let mut tmp = vec![0.0f32; 4096];
                device.build_output_stream(
                    &config.into(),
                    move |data: &mut [u16], _| {
                        if tmp.len() < data.len() {
                            tmp.resize(data.len(), 0.0);
                        }
                        let buf = &mut tmp[..data.len()];
                        if let Some(mut m) = mixer_cb.try_lock() {
                            m.render_stereo_frames(buf, channels);
                        } else {
                            buf.fill(0.0);
                        }
                        for (dst, &src) in data.iter_mut().zip(buf.iter()) {
                            *dst = ((src.clamp(-1.0, 1.0) * 0.5 + 0.5) * u16::MAX as f32) as u16;
                        }
                    },
                    err_fn,
                    None,
                )
            }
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
        let mut m = self.mixer.lock();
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

    pub fn set_ambience(
        &self,
        wind_speed: f32,
        rain_intensity: f32,
        altitude_m: f32,
        underwater: bool,
    ) {
        let mut m = self.mixer.lock();
        m.ambience.wind_target = (wind_speed / 12.0).clamp(0.08, 1.0);
        m.ambience.rain_target = rain_intensity.clamp(0.0, 1.0);
        m.ambience.altitude_target = altitude_m;
        m.ambience.underwater_target = if underwater { 1.0 } else { 0.0 };
    }

    pub fn adjust_master(&mut self, delta: f32) {
        self.master_volume = ((self.master_volume + delta) * 20.0).round() / 20.0;
        self.master_volume = self.master_volume.clamp(0.0, 1.0);
        self.mixer.lock().master_slider = self.master_volume;
    }

    pub fn adjust_sfx(&mut self, delta: f32) {
        self.sfx_volume = ((self.sfx_volume + delta) * 20.0).round() / 20.0;
        self.sfx_volume = self.sfx_volume.clamp(0.0, 1.0);
        let mut m = self.mixer.lock();
        m.sfx_slider = self.sfx_volume;
        m.ui_slider = (self.sfx_volume * 0.9).clamp(0.0, 1.0);
    }

    pub fn adjust_ambience(&mut self, delta: f32) {
        self.ambience_volume = ((self.ambience_volume + delta) * 20.0).round() / 20.0;
        self.ambience_volume = self.ambience_volume.clamp(0.0, 1.0);
        self.mixer.lock().ambience_slider = self.ambience_volume;
    }

    pub fn reset_volumes(&mut self) {
        self.master_volume = 0.80;
        self.sfx_volume = 0.85;
        self.ambience_volume = 0.65;
        let mut m = self.mixer.lock();
        m.master_slider = self.master_volume;
        m.sfx_slider = self.sfx_volume;
        m.ambience_slider = self.ambience_volume;
        m.ui_slider = 0.75;
    }
}

