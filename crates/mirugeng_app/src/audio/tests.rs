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
