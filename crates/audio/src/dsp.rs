//! Downmix, resampling, energy-based VAD, SNR and clipping estimates.

use rubato::audioadapter_buffers::direct::InterleavedSlice;
use rubato::{Fft, FixedSync, Resampler};

use crate::error::AudioError;

/// Output sample rate of the pipeline.
pub const TARGET_RATE: u32 = 16_000;
/// VAD frame length: 20 ms at 16 kHz.
pub(crate) const FRAME: usize = 320;
const FRAME_MS: u32 = 20;
/// Absolute energy floor for "speech", in dBFS of frame RMS.
const ABS_FLOOR_DB: f32 = -55.0;
/// Speech must sit this far above the noise floor.
const NOISE_MARGIN_DB: f32 = 10.0;
/// ... and within this many dB of the loudest frame.
const PEAK_WINDOW_DB: f32 = 30.0;
/// Speech runs shorter than this many frames are treated as clicks.
const MIN_RUN: usize = 3;
/// Silent gaps up to this many frames between speech frames are bridged (within-word dips).
const BRIDGE: usize = 4;

/// Fraction of interleaved samples with |x| >= `level`.
pub(crate) fn clipped_fraction(interleaved: &[f32], level: f32) -> f32 {
    if interleaved.is_empty() {
        return 0.0;
    }
    let n = interleaved.iter().filter(|s| s.abs() >= level).count();
    n as f32 / interleaved.len() as f32
}

/// Average channels into mono.
pub(crate) fn downmix(interleaved: Vec<f32>, channels: usize) -> Vec<f32> {
    if channels <= 1 {
        return interleaved;
    }
    let inv = 1.0 / channels as f32;
    interleaved
        .chunks_exact(channels)
        .map(|f| f.iter().sum::<f32>() * inv)
        .collect()
}

/// Resample mono audio to 16 kHz with rubato's FFT resampler.
pub(crate) fn resample_to_16k(mono: Vec<f32>, rate: u32) -> Result<Vec<f32>, AudioError> {
    if rate == TARGET_RATE {
        return Ok(mono);
    }
    let bad = |e: &dyn std::fmt::Display| AudioError::Undecodable(format!("resample: {e}"));
    let mut rs = Fft::<f32>::new(
        rate as usize,
        TARGET_RATE as usize,
        1024,
        1,
        FixedSync::Both,
    )
    .map_err(|e| bad(&e))?;
    let frames = mono.len();
    let input = InterleavedSlice::new(&mono[..], 1, frames).map_err(|e| bad(&e))?;
    let out = rs.process_all(&input, frames, None).map_err(|e| bad(&e))?;
    Ok(out.take_data())
}

/// Result of the VAD pass.
pub(crate) struct Vad {
    /// Total speech in milliseconds (after click removal and gap bridging).
    pub speech_ms: u32,
    /// First speech sample index.
    pub first: usize,
    /// One past the last speech sample index.
    pub last: usize,
    /// Estimated SNR in dB, clamped to 0..=60.
    pub snr_db: f32,
}

fn frame_db(f: &[f32]) -> f32 {
    let p = f.iter().map(|s| s * s).sum::<f32>() / f.len() as f32;
    10.0 * (p + 1e-12).log10()
}

/// Energy-based VAD. Returns `Err(Silent)` when no speech is found.
pub(crate) fn vad(samples: &[f32]) -> Result<Vad, AudioError> {
    let n_frames = samples.len() / FRAME;
    if n_frames == 0 {
        return Err(AudioError::Silent);
    }
    let db: Vec<f32> = samples
        .as_chunks::<FRAME>()
        .0
        .iter()
        .map(|f| frame_db(f))
        .collect();
    let peak_db = db.iter().copied().fold(f32::MIN, f32::max);
    if peak_db < ABS_FLOOR_DB {
        return Err(AudioError::Silent);
    }
    let mut sorted = db.clone();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let noise_db = sorted[(n_frames / 10).min(n_frames - 1)];
    let thr = (noise_db + NOISE_MARGIN_DB)
        .max(peak_db - PEAK_WINDOW_DB)
        .max(ABS_FLOOR_DB);

    let mut mask: Vec<bool> = db.iter().map(|&d| d > thr).collect();
    bridge_gaps(&mut mask);
    drop_short_runs(&mut mask);

    let Some(first_f) = mask.iter().position(|&m| m) else {
        return Err(AudioError::Silent);
    };
    let last_f = mask.iter().rposition(|&m| m).unwrap_or(first_f);
    let speech_frames = mask.iter().filter(|&&m| m).count();

    let power = |d: f32| 10f32.powf(d / 10.0);
    let sig: f32 = db
        .iter()
        .zip(&mask)
        .filter(|(_, m)| **m)
        .map(|(d, _)| power(*d))
        .sum::<f32>()
        / speech_frames as f32;
    let quiet: Vec<f32> = db
        .iter()
        .zip(&mask)
        .filter(|(_, m)| !**m)
        .map(|(d, _)| power(*d))
        .collect();
    let noise = if quiet.len() >= 3 {
        quiet.iter().sum::<f32>() / quiet.len() as f32
    } else {
        // No real pauses: fall back to the quietest tenth of frames.
        let k = (n_frames / 10).max(1);
        sorted[..k].iter().map(|d| power(*d)).sum::<f32>() / k as f32
    };
    let snr_db = (10.0 * (sig / noise.max(1e-12)).log10()).clamp(0.0, 60.0);

    Ok(Vad {
        speech_ms: speech_frames as u32 * FRAME_MS,
        first: first_f * FRAME,
        last: (last_f + 1) * FRAME,
        snr_db,
    })
}

fn bridge_gaps(mask: &mut [bool]) {
    let mut i = 0;
    let mut last_speech: Option<usize> = None;
    while i < mask.len() {
        if mask[i] {
            if let Some(l) = last_speech
                && i - l - 1 <= BRIDGE
            {
                mask[l + 1..i].fill(true);
            }
            last_speech = Some(i);
        }
        i += 1;
    }
}

fn drop_short_runs(mask: &mut [bool]) {
    let mut i = 0;
    while i < mask.len() {
        if mask[i] {
            let start = i;
            while i < mask.len() && mask[i] {
                i += 1;
            }
            if i - start < MIN_RUN {
                mask[start..i].fill(false);
            }
        } else {
            i += 1;
        }
    }
}
