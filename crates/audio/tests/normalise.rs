//! Fixture-driven tests for `clearspeak_audio::normalise`. Fixtures come from `gen_fixtures.sh`.

use std::path::PathBuf;
use std::time::Instant;

use clearspeak_audio::{AudioError, Limits, normalise};

fn fx(name: &str) -> Vec<u8> {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    std::fs::read(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

fn ok(name: &str, ct: &str) -> clearspeak_audio::NormalisedAudio {
    normalise(&fx(name), ct, &Limits::default()).unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// The 4 s source has speech at 0.5..3.5 s; trimmed output should be ~3.0 s + 2*100 ms.
fn assert_four_second_clip(a: &clearspeak_audio::NormalisedAudio, what: &str) {
    assert!(
        (2900..=3600).contains(&a.duration_ms),
        "{what}: duration {} ms",
        a.duration_ms
    );
    assert_eq!(a.samples.len() as u32 * 1000 / 16_000, a.duration_ms);
    assert!(a.quality.snr_db > 15.0, "{what}: snr {}", a.quality.snr_db);
    assert!(!a.quality.clipped && !a.quality.too_short, "{what}");
}

#[test]
fn webm_opus() {
    assert_four_second_clip(&ok("speech.webm", "audio/webm"), "webm");
}

#[test]
fn content_type_parameters_are_tolerated() {
    assert_four_second_clip(&ok("speech.webm", "audio/webm;codecs=opus"), "webm params");
    assert_four_second_clip(&ok("speech.ogg", "Audio/Ogg; codecs=opus"), "ogg params");
}

#[test]
fn ogg_opus() {
    assert_four_second_clip(&ok("speech.ogg", "audio/ogg"), "ogg");
}

#[test]
fn mp4_aac_plain_and_fragmented() {
    assert_four_second_clip(&ok("speech.m4a", "audio/mp4"), "m4a");
    assert_four_second_clip(&ok("speech_frag.mp4", "audio/mp4"), "fragmented mp4");
}

#[test]
fn wav_variants() {
    // 0.8 s clip: 0.1 s lead, 0.6 s speech, 0.1 s tail. Output must be mono 16 kHz.
    for (name, ct) in [
        ("speech_stereo_44k.wav", "audio/wav"),
        ("speech_mono_16k_s24.wav", "audio/x-wav"),
        ("speech_mono_24k_f32.wav", "audio/wav"),
    ] {
        let a = ok(name, ct);
        assert!(
            (600..=830).contains(&a.duration_ms),
            "{name}: {} ms",
            a.duration_ms
        );
        assert!(a.quality.snr_db > 10.0, "{name}: snr {}", a.quality.snr_db);
    }
}

/// Peak levels measured by ffmpeg's own decoders (`volumedetect`) on the same fixtures:
/// webm/ogg -5.3 dB, m4a -2.1 dB (the AAC encode is simply 3 dB hotter). Ours must agree.
#[test]
fn decoders_match_ffmpeg_levels() {
    let peak_db = |a: &clearspeak_audio::NormalisedAudio| {
        20.0 * a.samples.iter().fold(0f32, |m, s| m.max(s.abs())).log10()
    };
    let w = ok("speech.webm", "audio/webm");
    let o = ok("speech.ogg", "audio/ogg");
    let m = ok("speech.m4a", "audio/mp4");
    assert!((peak_db(&w) - -5.3).abs() < 0.3, "webm {}", peak_db(&w));
    assert!((peak_db(&o) - -5.3).abs() < 0.3, "ogg {}", peak_db(&o));
    assert!((peak_db(&m) - -2.1).abs() < 0.3, "m4a {}", peak_db(&m));
}

#[test]
fn silence_short_and_clipped_are_rejected() {
    let l = Limits::default();
    assert_eq!(
        normalise(&fx("silence.wav"), "audio/wav", &l)
            .unwrap_err()
            .code(),
        "audio_silent"
    );
    let e = normalise(&fx("short.wav"), "audio/wav", &l).unwrap_err();
    assert!(matches!(e, AudioError::TooShort { .. }), "{e}");
    assert_eq!(e.code(), "audio_too_short");
    let e = normalise(&fx("clipped.wav"), "audio/wav", &l).unwrap_err();
    assert!(matches!(e, AudioError::Clipped { .. }), "{e}");
    assert_eq!(e.code(), "audio_clipped");
}

fn wav_bytes(rate: u32, samples: &[i16]) -> Vec<u8> {
    let data = samples.len() as u32 * 2;
    let mut w = b"RIFF".to_vec();
    w.extend((36 + data).to_le_bytes());
    w.extend(b"WAVEfmt ");
    w.extend(16u32.to_le_bytes());
    w.extend([1, 0, 1, 0]);
    w.extend(rate.to_le_bytes());
    w.extend((rate * 2).to_le_bytes());
    w.extend([2, 0, 16, 0]);
    w.extend(b"data");
    w.extend(data.to_le_bytes());
    for s in samples {
        w.extend(s.to_le_bytes());
    }
    w
}

#[test]
fn too_long_is_rejected() {
    let n = 8000 * 31;
    let s: Vec<i16> = (0..n)
        .map(|i| ((i as f32 * 0.1).sin() * 8000.0) as i16)
        .collect();
    let e = normalise(&wav_bytes(8000, &s), "audio/wav", &Limits::default()).unwrap_err();
    assert!(matches!(e, AudioError::TooLong { .. }), "{e}");
    assert_eq!(e.code(), "audio_too_long");
}

#[test]
fn payload_and_media_type_and_garbage() {
    let l = Limits {
        max_bytes: 1000,
        ..Limits::default()
    };
    let e = normalise(&fx("speech.webm"), "audio/webm", &l).unwrap_err();
    assert_eq!((e.code(), e.http_status()), ("payload_too_large", 413));

    let e = normalise(&fx("speech.webm"), "audio/mpeg", &Limits::default()).unwrap_err();
    assert_eq!((e.code(), e.http_status()), ("unsupported_media_type", 415));
    let e = normalise(&fx("speech.webm"), "", &Limits::default()).unwrap_err();
    assert_eq!(e.code(), "unsupported_media_type");

    let e = normalise(
        b"definitely not audio at all",
        "audio/webm",
        &Limits::default(),
    )
    .unwrap_err();
    assert_eq!((e.code(), e.http_status()), ("audio_undecodable", 422));
    // Valid header, truncated body.
    let w = fx("speech.webm");
    let e = normalise(&w[..40], "audio/webm", &Limits::default()).unwrap_err();
    assert_eq!(e.code(), "audio_undecodable");
    // Truncated mid-stream still decodes what is there.
    let _ = normalise(&w[..w.len() / 2], "audio/webm", &Limits::default());
}

#[test]
fn output_encoders_round_trip() {
    let a = ok("speech.webm", "audio/webm");
    let pcm = a.to_pcm16();
    assert_eq!(pcm.len(), a.samples.len() * 2);
    let wav = a.to_wav_bytes();
    assert_eq!(&wav[0..4], b"RIFF");
    assert_eq!(wav.len(), 44 + pcm.len());
    // Our own WAV must be accepted back and keep its length.
    let back = normalise(&wav, "audio/wav", &Limits::default()).unwrap();
    assert!((back.duration_ms as i64 - a.duration_ms as i64).abs() < 250);
}

/// Prints decode+normalise latency for a 4 s WebM/Opus clip.
/// Run: `cargo test -p clearspeak-audio --release --test normalise latency -- --nocapture`
#[test]
fn latency_4s_webm_opus() {
    let bytes = fx("speech.webm");
    let l = Limits::default();
    let _ = normalise(&bytes, "audio/webm", &l).unwrap(); // warm-up
    let mut times: Vec<f64> = (0..30)
        .map(|_| {
            let t = Instant::now();
            let a = normalise(&bytes, "audio/webm;codecs=opus", &l).unwrap();
            std::hint::black_box(&a);
            t.elapsed().as_secs_f64() * 1000.0
        })
        .collect();
    times.sort_by(|a, b| a.total_cmp(b));
    let (med, max) = (times[times.len() / 2], times[times.len() - 1]);
    println!(
        "normalise 4 s WebM/Opus: median {med:.2} ms, max {max:.2} ms (30 runs, debug_assertions={})",
        cfg!(debug_assertions)
    );
    if !cfg!(debug_assertions) {
        assert!(med < 30.0, "median {med} ms exceeds the 30 ms budget");
    }
}
