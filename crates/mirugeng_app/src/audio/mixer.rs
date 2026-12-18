use std::f32::consts::TAU;
use std::sync::Arc;

use super::{slider_to_gain, AudioBus, MASTER_HEADROOM, MAX_VOICES};

pub(super) struct ActiveVoice {
    samples: Arc<[f32]>,
    pos: f64,
    rate: f64,
    gain_l: f32,
    gain_r: f32,
    bus: AudioBus,
    age: u64,
    lp_state: f32,
    lp_alpha: f32,
}

pub(super) struct AmbienceState {
    pub(super) wind_target: f32,
    pub(super) rain_target: f32,
    pub(super) underwater_target: f32,
    pub(super) altitude_target: f32,
    wind_cur: f32,
    rain_cur: f32,
    underwater_cur: f32,
    rng: u64,
    wind_lp1: f32,
    wind_lp2: f32,
    wind_lfo1: f32,
    wind_lfo2: f32,
    rain_lp: f32,
    rain_hp: f32,
    uw_lp: f32,
    uw_phase: f32,
    uw_phase2: f32,
    uw_bubble_env: f32,
    uw_bubble_phase: f32,
    uw_bubble_freq: f32,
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
            wind_lfo1: 0.0,
            wind_lfo2: 1.1,
            rain_lp: 0.0,
            rain_hp: 0.0,
            uw_lp: 0.0,
            uw_phase: 0.0,
            uw_phase2: 0.7,
            uw_bubble_env: 0.0,
            uw_bubble_phase: 0.0,
            uw_bubble_freq: 180.0,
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

        // Rüzgar: 2-kutuplu alçak geçiren filtre + birbirine tam bölünmeyen 0.11 Hz & 0.27 Hz LFO ile doğal esinti
        self.wind_lfo1 = (self.wind_lfo1 + 0.11 * inv_sr * TAU) % TAU;
        self.wind_lfo2 = (self.wind_lfo2 + 0.27 * inv_sr * TAU) % TAU;
        let swell_l = 0.5 + 0.32 * self.wind_lfo1.sin() + 0.18 * self.wind_lfo2.sin();
        let swell_r = 0.5 + 0.32 * (self.wind_lfo1 + 0.55).sin() + 0.18 * (self.wind_lfo2 - 0.42).sin();
        let swell_avg = 0.5 * (swell_l + swell_r);
        let alt_boost = ((self.altitude_target - 85.0) / 140.0).clamp(0.0, 1.0);
        let wind_cut = (120.0 + self.wind_cur * (260.0 + 180.0 * swell_avg) + alt_boost * 240.0)
            * inv_sr
            * TAU;
        let wc = wind_cut.clamp(0.005, 0.35);
        self.wind_lp1 += (w1 - self.wind_lp1) * wc;
        self.wind_lp2 += (self.wind_lp1 - self.wind_lp2) * (wc * 0.75);
        let base_wind_gain =
            (0.035 + self.wind_cur * 0.16 + alt_boost * 0.08) * (1.0 - self.underwater_cur * 0.85);
        let wind_l = self.wind_lp2 * base_wind_gain * (0.72 + 0.56 * swell_l);
        let wind_r = (self.wind_lp2 * 0.82 + self.wind_lp1 * 0.18)
            * base_wind_gain
            * (0.72 + 0.56 * swell_r);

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

        // Su altı: modüle olan iki yakın alt-frekans + seyrek düşük frekanslı akıntı kabarcığı
        let uw_s = if self.underwater_cur > 0.005 {
            self.uw_lp += (w1 - self.uw_lp) * (160.0 * inv_sr * TAU).clamp(0.004, 0.12);
            let f1 = 54.0 + self.wind_lfo1.sin() * 3.5;
            let f2 = 61.5 + self.wind_lfo2.cos() * 2.5;
            self.uw_phase = (self.uw_phase + f1 * inv_sr * TAU) % TAU;
            self.uw_phase2 = (self.uw_phase2 + f2 * inv_sr * TAU) % TAU;
            if self.uw_bubble_env < 0.001 {
                let roll = self.next_white() * 0.5 + 0.5;
                if roll < 1.8 * inv_sr {
                    self.uw_bubble_env = 0.045;
                    self.uw_bubble_freq = 135.0 + (self.next_white() * 0.5 + 0.5) * 140.0;
                    self.uw_bubble_phase = 0.0;
                }
            }
            let mut uw_bub = 0.0;
            if self.uw_bubble_env > 0.0004 {
                self.uw_bubble_freq += 180.0 * inv_sr;
                self.uw_bubble_phase = (self.uw_bubble_phase + self.uw_bubble_freq * inv_sr * TAU) % TAU;
                uw_bub = self.uw_bubble_phase.sin() * self.uw_bubble_env;
                self.uw_bubble_env *= 1.0 - (18.0 * inv_sr).min(0.15);
            }
            let hum = (self.uw_phase.sin() * 0.016 + self.uw_phase2.sin() * 0.014)
                + self.uw_lp * 0.22
                + uw_bub;
            hum * self.underwater_cur
        } else {
            0.0
        };

        (wind_l + rain_l + uw_s, wind_r + rain_r + uw_s)
    }
}

pub(super) struct MixerState {
    sample_rate: u32,
    pub(super) master_slider: f32,
    pub(super) sfx_slider: f32,
    pub(super) ambience_slider: f32,
    pub(super) ui_slider: f32,
    pub(super) voices: Vec<ActiveVoice>,
    voice_counter: u64,
    rng: u64,
    pub(super) ambience: AmbienceState,
    duck_target: f32,
    pub(super) duck_env: f32,
}

impl MixerState {
    pub(super) fn new(sample_rate: u32) -> Self {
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

    pub(super) fn spawn_voice(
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

        let lp_alpha = if matches!(bus, AudioBus::Ui) {
            1.0
        } else {
            0.45 + self.next_rand01() * 0.55
        };

        self.voice_counter = self.voice_counter.wrapping_add(1);
        let voice = ActiveVoice {
            samples,
            pos: 0.0,
            rate,
            gain_l,
            gain_r,
            bus,
            age: self.voice_counter,
            lp_state: 0.0,
            lp_alpha,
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

    pub(super) fn render_stereo_frames(&mut self, out: &mut [f32], channels: usize) {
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
                v.lp_state += (sample - v.lp_state) * v.lp_alpha;
                let filtered = v.lp_state;
                let bus_g = match v.bus {
                    AudioBus::Sfx => sfx_g,
                    AudioBus::Ui => ui_g,
                };
                sum_l += filtered * v.gain_l * bus_g;
                sum_r += filtered * v.gain_r * bus_g;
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

