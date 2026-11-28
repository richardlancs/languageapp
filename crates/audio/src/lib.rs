//! Audio decode, validation and normalisation to 16 kHz mono (P1-BE-2).
//!
//! [`normalise`] takes the raw bytes of a browser recording and returns 16 kHz mono f32 samples
//! with an [`AudioQuality`] estimate, or an [`AudioError`] whose [`AudioError::code`] is the
//! OpenAPI `ErrorCode`.
//!
//! # Codec choices
//!
//! * Containers (WebM/Matroska, Ogg, WAV, MP4) and WAV/AAC decoding: `symphonia` 0.6
//!   (pure Rust, MPL-2.0, which `deny.toml` allows). AAC-LC from Safari's `audio/mp4` is
//!   decoded by symphonia's pure-Rust AAC decoder; no C code is involved. HE-AAC (SBR) is not
//!   supported by it and is rejected as undecodable.
//! * Opus: `opus-pure` 0.2.5 (pure Rust port of libopus, BSD-3-Clause, same licence as libopus).
//!   Chosen after measuring three options on a 4 s clip: `opus-decoder` 0.1 (pure Rust,
//!   MIT/Apache) took 240 ms, which blows the 30 ms budget, and its output did not match
//!   ffmpeg/libopus here; `opus-pure` takes about 2.5 ms and matches ffmpeg's libopus output
//!   to 0.2% RMS error; the `opus` crate (libopus) needs cmake at build time and C code. It
//!   decodes straight to 16 kHz, so Opus needs no resampling. Its MSRV is Rust 1.88.
//! * Resampling (WAV, AAC): `rubato` 5 FFT resampler (MIT).
//!
//! # Quality heuristics
//!
//! A 20 ms energy VAD finds speech frames (above the 10th-percentile noise floor + 10 dB, within
//! 30 dB of the loudest frame, and above -55 dBFS); runs shorter than 60 ms are dropped and
//! gaps up to 80 ms are bridged. `snr_db` is mean speech power over mean non-speech power
//! (clamped to 0..60). `clipped` is set when at least 0.2% of samples are at or above 0.99 of
//! full scale; the request is rejected with `audio_clipped` at [`Limits::max_clipped_fraction`].
//! Leading/trailing silence is trimmed to 100 ms of padding.
//!
//! `AudioQuality::too_short` is true only if the clip is returned with too little speech, which
//! `normalise` never does (it returns `audio_too_short` instead), so it is always `false` on `Ok`.

#![forbid(unsafe_code)]

mod decode;
mod dsp;
mod error;

use clearspeak_domain::AudioQuality;

pub use dsp::TARGET_RATE;
pub use error::AudioError;

/// Validation limits. `Default` matches the OpenAPI spec (30 s, 2 MiB, 0.3 s of speech).
#[derive(Debug, Clone, PartialEq)]
pub struct Limits {
    /// Maximum upload size in bytes.
    pub max_bytes: usize,
    /// Maximum recording length in milliseconds.
    pub max_duration_ms: u32,
    /// Minimum amount of detected speech in milliseconds.
    pub min_speech_ms: u32,
    /// Samples with |x| at or above this (0 to 1) count as clipped.
    pub clip_level: f32,
    /// Reject with `audio_clipped` when the clipped fraction exceeds this.
    pub max_clipped_fraction: f32,
    /// Silence kept before the first and after the last speech frame, in milliseconds.
    pub pad_ms: u32,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_bytes: 2 * 1024 * 1024,
            max_duration_ms: 30_000,
            min_speech_ms: 300,
            clip_level: 0.99,
            max_clipped_fraction: 0.02,
            pad_ms: 100,
        }
    }
}

/// Fraction of clipped samples above which `AudioQuality::clipped` is set.
const CLIPPED_FLAG_FRACTION: f32 = 0.002;

/// A validated recording: 16 kHz mono f32 samples in -1..1.
#[derive(Debug, Clone, PartialEq)]
pub struct NormalisedAudio {
    /// Samples at 16 kHz, mono.
    pub samples: Vec<f32>,
    /// Duration of `samples` in milliseconds (after silence trimming).
    pub duration_ms: u32,
    /// Quality estimate.
    pub quality: AudioQuality,
}

impl NormalisedAudio {
    /// 16-bit little-endian mono PCM at 16 kHz, no header.
    pub fn to_pcm16(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.samples.len() * 2);
        for &s in &self.samples {
            let v = (s.clamp(-1.0, 1.0) * 32767.0).round() as i16;
            out.extend_from_slice(&v.to_le_bytes());
        }
        out
    }

    /// A canonical 44-byte-header WAV file (16 kHz, mono, 16-bit PCM).
    pub fn to_wav_bytes(&self) -> Vec<u8> {
        let pcm = self.to_pcm16();
        let data_len = pcm.len() as u32;
        let mut w = Vec::with_capacity(44 + pcm.len());
        w.extend_from_slice(b"RIFF");
        w.extend_from_slice(&(36 + data_len).to_le_bytes());
        w.extend_from_slice(b"WAVEfmt ");
        w.extend_from_slice(&16u32.to_le_bytes());
        w.extend_from_slice(&1u16.to_le_bytes()); // PCM
        w.extend_from_slice(&1u16.to_le_bytes()); // mono
        w.extend_from_slice(&TARGET_RATE.to_le_bytes());
        w.extend_from_slice(&(TARGET_RATE * 2).to_le_bytes());
        w.extend_from_slice(&2u16.to_le_bytes()); // block align
        w.extend_from_slice(&16u16.to_le_bytes());
        w.extend_from_slice(b"data");
        w.extend_from_slice(&data_len.to_le_bytes());
        w.extend_from_slice(&pcm);
        w
    }
}

/// Decode, validate and normalise a recording to 16 kHz mono.
///
/// `content_type` may carry parameters (`audio/webm;codecs=opus`). The container is detected
/// from the bytes; the declared type only has to be an accepted one.
pub fn normalise(
    bytes: &[u8],
    content_type: &str,
    limits: &Limits,
) -> Result<NormalisedAudio, AudioError> {
    if bytes.len() > limits.max_bytes {
        return Err(AudioError::PayloadTooLarge {
            size: bytes.len(),
            max: limits.max_bytes,
        });
    }
    let base = decode::base_type(content_type);
    if !decode::accepted_type(&base) {
        return Err(AudioError::UnsupportedMediaType(base));
    }
    let container = decode::sniff(bytes)
        .ok_or_else(|| AudioError::Undecodable("not WebM, Ogg, WAV or MP4".into()))?;

    let decoded = decode::decode(bytes, container, limits.max_duration_ms)?;
    let clipped = dsp::clipped_fraction(&decoded.samples, limits.clip_level);
    let rate = decoded.rate;
    let mono = dsp::downmix(decoded.samples, decoded.channels);
    let samples = dsp::resample_to_16k(mono, rate)?;

    let raw_ms = (samples.len() as u64 * 1000 / u64::from(TARGET_RATE)) as u32;
    if raw_ms > limits.max_duration_ms {
        return Err(AudioError::TooLong {
            duration_ms: raw_ms,
            max_ms: limits.max_duration_ms,
        });
    }
    if clipped > limits.max_clipped_fraction {
        return Err(AudioError::Clipped { fraction: clipped });
    }
    let vad = dsp::vad(&samples)?;
    if vad.speech_ms < limits.min_speech_ms {
        return Err(AudioError::TooShort {
            speech_ms: vad.speech_ms,
            min_ms: limits.min_speech_ms,
        });
    }

    let pad = (u64::from(limits.pad_ms) * u64::from(TARGET_RATE) / 1000) as usize;
    let start = vad.first.saturating_sub(pad);
    let end = (vad.last + pad).min(samples.len());
    let samples = samples[start..end].to_vec();
    let duration_ms = (samples.len() as u64 * 1000 / u64::from(TARGET_RATE)) as u32;

    Ok(NormalisedAudio {
        samples,
        duration_ms,
        quality: AudioQuality {
            snr_db: vad.snr_db,
            clipped: clipped >= CLIPPED_FLAG_FRACTION,
            too_short: false,
        },
    })
}
