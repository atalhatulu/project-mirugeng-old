use std::f32::consts::TAU;
use std::path::Path;
use std::sync::Arc;

use super::SoundId;

pub(super) fn build_sound_bank(sample_rate: u32) -> [Arc<[f32]>; SoundId::COUNT] {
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
            let n = (0.22 * sr_f) as usize;
            let mut lp = 0.0f32;
            let mut lp_rumble = 0.0f32;
            (0..n)
                .map(|i| {
                    let t = i as f32 / sr_f;
                    let env = (-t * 17.5).exp();
                    let w = synth_noise(&mut rng);
                    lp += (w - lp) * 0.14;
                    lp_rumble += (lp - lp_rumble) * 0.05;
                    let thump =
                        (TAU * (96.0 - t * 220.0).max(42.0) * t).sin() * (-t * 25.0).exp() * 0.55;
                    let sub =
                        (TAU * (65.0 - t * 140.0).max(40.0) * t).sin() * (-t * 16.0).exp() * 0.52;
                    let rumble_tail = lp_rumble * 1.45 * (t / 0.015).min(1.0) * (-t * 11.5).exp();
                    ((thump + sub) * env + rumble_tail + lp * env * 0.35) * 0.78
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
            let n = (0.26 * sr_f) as usize;
            let mut lp = 0.0f32;
            let mut hp = 0.0f32;
            let debris_hits = [
                (0.045f32, 420.0f32, 0.30f32),
                (0.092, 610.0, 0.24),
                (0.148, 350.0, 0.18),
                (0.195, 520.0, 0.13),
            ];
            (0..n)
                .map(|i| {
                    let t = i as f32 / sr_f;
                    let w = synth_noise(&mut rng);
                    lp += (w - lp) * 0.34;
                    hp += (w - hp) * 0.18;
                    let crack_hp = w - hp;
                    // 1) Keskin başlangıç çatlama transient'i
                    let transient =
                        (crack_hp * 0.75 + (TAU * 920.0 * t).sin() * 0.35) * (-t * 95.0).exp();
                    // 2) 60-110 Hz arası tok gövde vuruşu
                    let body = (TAU * (110.0 - t * 320.0).max(60.0) * t).sin()
                        * (-t * 24.0).exp()
                        * 0.58;
                    // 3) Kuyrukta zamanı kaydırılmış 4 kısa enkaz/çakıl sekmesi
                    let mut bounces = 0.0f32;
                    for &(dt, freq, amp) in &debris_hits {
                        if t >= dt {
                            let tb = t - dt;
                            let b_env = (-tb * 68.0).exp();
                            bounces += ((TAU * freq * tb).sin() * 0.55 + lp * 0.55) * b_env * amp;
                        }
                    }
                    ((transient * 0.65 + body + lp * (-t * 20.0).exp() * 0.32 + bounces) * 0.80)
                        .clamp(-0.98, 0.98)
                })
                .collect()
        }
        SoundId::TreeFall => {
            let n = (1.05 * sr_f) as usize;
            let mut lp = 0.0f32;
            let mut hp = 0.0f32;
            (0..n)
                .map(|i| {
                    let t = i as f32 / sr_f;
                    let w = synth_noise(&mut rng);
                    lp += (w - lp) * 0.22;
                    hp += (lp - hp) * 0.06;
                    let bp_leaves = lp - hp;

                    // Faz 1 (0..0.46s): Giderek sıklaşan ahşap gerilme ve çatırdama çıtırtıları
                    let creak = if t < 0.46 {
                        let prog = t / 0.46;
                        let c_env = (t / 0.03).min(1.0) * (1.0 - prog * 0.35);
                        let crack_rate = 10.0 + prog * 38.0;
                        let pulse = ((TAU * crack_rate * t).sin().max(0.0)).powf(3.0);
                        let wood_tone = (TAU * (155.0 - prog * 45.0) * t).sin();
                        (wood_tone * 0.45 + bp_leaves * 0.65) * pulse * c_env * 0.72
                    } else {
                        0.0
                    };

                    // Faz 2 (0.22..0.78s): Düşüş sırasında band-pass yaprak ve rüzgar hışırtısı
                    let swoosh = if t >= 0.22 && t < 0.80 {
                        let ts = (t - 0.22) / 0.58;
                        let s_env = (ts * std::f32::consts::PI).sin().powf(0.8);
                        bp_leaves * s_env * 0.68
                    } else {
                        0.0
                    };

                    // Faz 3 (0.60..1.05s): Ağır gövde yere çarpma sub-bass (35-75 Hz) + ikincil dal kırılması
                    let impact = if t >= 0.60 {
                        let tc = t - 0.60;
                        let sub = (TAU * (75.0 - tc * 115.0).max(35.0) * tc).sin()
                            * (-tc * 7.5).exp()
                            * 0.82;
                        let thump_noise = lp * (-tc * 9.0).exp() * 0.48;
                        let branch1 = if tc >= 0.11 {
                            let tb = tc - 0.11;
                            (bp_leaves * 0.7 + (TAU * 280.0 * tb).sin() * 0.35)
                                * (-tb * 28.0).exp()
                                * 0.45
                        } else {
                            0.0
                        };
                        let branch2 = if tc >= 0.22 {
                            let tb = tc - 0.22;
                            (bp_leaves * 0.65 + (TAU * 360.0 * tb).sin() * 0.3)
                                * (-tb * 34.0).exp()
                                * 0.32
                        } else {
                            0.0
                        };
                        sub + thump_noise + branch1 + branch2
                    } else {
                        0.0
                    };

                    ((creak + swoosh + impact) * 0.82).clamp(-0.98, 0.98)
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
            let is_enter = id == SoundId::SplashEnter;
            let dur = if is_enter { 0.38 } else { 0.24 };
            let n = (dur * sr_f) as usize;
            let mut lp = 0.0f32;
            let mut hp = 0.0f32;
            let bubble_count = if is_enter { 5 } else { 3 };
            let mut bubbles = [(0.0f32, 0.0f32, 0.0f32); 5];
            for b in bubbles.iter_mut().take(bubble_count) {
                let r0 = synth_noise(&mut rng) * 0.5 + 0.5;
                let r1 = synth_noise(&mut rng) * 0.5 + 0.5;
                let delay = 0.025 + r0 * (dur * 0.58);
                let f0 = 280.0 + r1 * 340.0;
                let rise = 1100.0 + r0 * 1400.0;
                *b = (delay, f0, rise);
            }
            (0..n)
                .map(|i| {
                    let t = i as f32 / sr_f;
                    let env = (t / 0.015).min(1.0)
                        * (-t * if is_enter { 8.5 } else { 14.0 }).exp();
                    let w = synth_noise(&mut rng);
                    lp += (w - lp) * 0.28;
                    hp += (lp - hp) * 0.05;
                    let plunge = (TAU * (190.0 - t * 240.0).max(65.0) * t).sin()
                        * (-t * 18.0).exp()
                        * 0.32;
                    let mut bub_sum = 0.0f32;
                    for &(delay, f0, rise) in bubbles.iter().take(bubble_count) {
                        if t >= delay {
                            let tb = t - delay;
                            let b_env = (tb / 0.004).min(1.0) * (-tb * 36.0).exp();
                            bub_sum += (TAU * (f0 + tb * rise) * tb).sin() * b_env * 0.16;
                        }
                    }
                    (((lp - hp) * 0.85 + plunge) * env + bub_sum) * 0.72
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
        SoundId::Thunder => {
            let n = (2.15 * sr_f) as usize;
            let mut lp1 = 0.0f32;
            let mut lp2 = 0.0f32;
            (0..n)
                .map(|i| {
                    let t = i as f32 / sr_f;
                    let w = synth_noise(&mut rng);
                    lp1 += (w - lp1) * 0.065;
                    lp2 += (lp1 - lp2) * 0.035;
                    let crack = w * (-t * 14.0).exp() * 0.42;
                    let roll_mod = 0.65
                        + 0.35 * (TAU * 2.3 * t + 0.6).sin()
                        + 0.20 * (TAU * 5.1 * t).cos();
                    let rumble = lp2 * 3.2 * (t / 0.08).min(1.0) * (-t * 1.35).exp() * roll_mod;
                    let sub = (TAU * (46.0 - t * 10.0).max(26.0) * t).sin()
                        * (t / 0.06).min(1.0)
                        * (-t * 1.9).exp()
                        * 0.35;
                    ((crack + rumble + sub) * 0.78).clamp(-0.98, 0.98)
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

