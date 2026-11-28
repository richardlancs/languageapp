//! F0 (pitch) and energy tracking for prosody (P2-ML-1).
//!
//! YIN (de Cheveigné & Kawahara 2002) on audio decimated to 8 kHz: the
//! cumulative-mean-normalised difference function, the absolute threshold, and
//! parabolic interpolation of the lag. Frames are [`HOP_MS`] apart and frame `k`
//! is centred at `k * HOP_MS`. A frame is voiced when its YIN aperiodicity is
//! below [`PitchConfig::voicing_threshold`] and its energy is within
//! [`PitchConfig::silence_db`] of the loudest frame. Post-processing fixes
//! octave jumps against the utterance median, drops voiced islands shorter than
//! [`PitchConfig::min_voiced_frames`] and median-filters each voiced run.
//!
//! Decimating to 8 kHz keeps a 4 s clip at a few milliseconds of CPU (the
//! P2-ML-1 budget for all of prosody is 30 ms per 4 s clip).

use crate::audio::SAMPLE_RATE;

/// Spacing of pitch frames in milliseconds.
pub const HOP_MS: u32 = 10;

/// Tracker settings. `Default` is what the scoring service uses.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PitchConfig {
    /// Lowest F0 searched, Hz.
    pub fmin_hz: f32,
    /// Highest F0 searched, Hz.
    pub fmax_hz: f32,
    /// YIN absolute threshold on the normalised difference.
    pub yin_threshold: f32,
    /// Frames whose best normalised difference is above this are unvoiced.
    pub voicing_threshold: f32,
    /// Frames quieter than the loudest frame by more than this (dB) are unvoiced.
    pub silence_db: f32,
    /// Voiced runs shorter than this many frames are dropped.
    pub min_voiced_frames: usize,
}

impl Default for PitchConfig {
    fn default() -> Self {
        Self {
            fmin_hz: 60.0,
            fmax_hz: 420.0,
            yin_threshold: 0.15,
            voicing_threshold: 0.35,
            silence_db: 35.0,
            min_voiced_frames: 3,
        }
    }
}

/// Pitch and energy of one utterance, one value per [`HOP_MS`] frame.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PitchTrack {
    /// F0 in Hz; `None` = unvoiced or silent.
    pub f0_hz: Vec<Option<f32>>,
    /// Frame energy in dB (RMS over 25 ms at 16 kHz; -100 for digital silence).
    pub energy_db: Vec<f32>,
}

impl PitchTrack {
    /// Number of frames.
    pub fn len(&self) -> usize {
        self.energy_db.len()
    }

    /// True if there are no frames.
    pub fn is_empty(&self) -> bool {
        self.energy_db.is_empty()
    }

    /// Median F0 of the voiced frames, Hz.
    pub fn median_f0(&self) -> Option<f32> {
        let mut v: Vec<f32> = self.f0_hz.iter().flatten().copied().collect();
        if v.is_empty() {
            return None;
        }
        v.sort_by(f32::total_cmp);
        Some(v[v.len() / 2])
    }

    /// Resample the F0 onto frames `out_ms` apart (see [`downsample`]).
    pub fn downsample_f0(&self, out_ms: u32) -> Vec<Option<f32>> {
        downsample(&self.f0_hz, out_ms)
    }
}

/// Resample an F0 series at [`HOP_MS`] onto frames `out_ms` apart (a multiple
/// of [`HOP_MS`]): each output frame is the mean of the voiced input frames it
/// covers, `None` if there are none.
pub fn downsample(f0: &[Option<f32>], out_ms: u32) -> Vec<Option<f32>> {
    let k = (out_ms / HOP_MS).max(1) as usize;
    f0.chunks(k)
        .map(|c| {
            let v: Vec<f32> = c.iter().flatten().copied().collect();
            (!v.is_empty()).then(|| v.iter().sum::<f32>() / v.len() as f32)
        })
        .collect()
}

/// Hz to semitones relative to `reference_hz`.
pub fn semitones(hz: f32, reference_hz: f32) -> f32 {
    12.0 * (hz / reference_hz).log2()
}

/// 15-tap windowed-sinc low-pass at 3.4 kHz, then keep every second sample.
fn decimate_to_8k(x: &[f32]) -> Vec<f32> {
    const TAPS: usize = 15;
    let half = (TAPS / 2) as isize;
    let fc = 3400.0 / SAMPLE_RATE as f32; // cycles per sample
    let mut h = [0f32; TAPS];
    for (i, hi) in h.iter_mut().enumerate() {
        let n = i as isize - half;
        let sinc = if n == 0 {
            2.0 * fc
        } else {
            (2.0 * std::f32::consts::PI * fc * n as f32).sin() / (std::f32::consts::PI * n as f32)
        };
        let w = 0.54 - 0.46 * (2.0 * std::f32::consts::PI * i as f32 / (TAPS - 1) as f32).cos();
        *hi = sinc * w;
    }
    let sum: f32 = h.iter().sum();
    h.iter_mut().for_each(|v| *v /= sum);
    let n = x.len();
    (0..n.div_ceil(2))
        .map(|j| {
            let c = (2 * j) as isize;
            let mut acc = 0.0;
            for (i, hi) in h.iter().enumerate() {
                let t = c + i as isize - half;
                if t >= 0 && (t as usize) < n {
                    acc += hi * x[t as usize];
                }
            }
            acc
        })
        .collect()
}

/// Track F0 and energy over `samples` (16 kHz mono, -1..1).
pub fn track(samples: &[f32], cfg: &PitchConfig) -> PitchTrack {
    let sr = SAMPLE_RATE as usize;
    let hop16 = sr * HOP_MS as usize / 1000;
    let frames = samples.len().div_ceil(hop16);
    if frames == 0 {
        return PitchTrack::default();
    }
    // Energy: 25 ms window centred on the frame.
    let ewin = sr * 25 / 1000;
    let energy_db: Vec<f32> = (0..frames)
        .map(|k| {
            let c = k * hop16;
            let a = c.saturating_sub(ewin / 2);
            let b = (c + ewin / 2).min(samples.len());
            if b <= a {
                return -100.0;
            }
            let e = samples[a..b].iter().map(|v| v * v).sum::<f32>() / (b - a) as f32;
            (10.0 * e.max(1e-10).log10()).max(-100.0)
        })
        .collect();
    let loudest = energy_db.iter().copied().fold(-100.0f32, f32::max);

    let x = decimate_to_8k(samples);
    let sr8 = (SAMPLE_RATE / 2) as f32;
    let tau_min = (sr8 / cfg.fmax_hz).floor().max(2.0) as usize;
    let tau_max = (sr8 / cfg.fmin_hz).ceil() as usize;
    let win = 240usize; // 30 ms at 8 kHz
    let hop8 = hop16 / 2;
    let mut d = vec![0f32; tau_max + 2];
    let mut dn = vec![1f32; tau_max + 2];
    let mut f0: Vec<Option<f32>> = vec![None; frames];
    for (k, slot) in f0.iter_mut().enumerate() {
        if energy_db[k] < loudest - cfg.silence_db {
            continue;
        }
        // Window starts so that it is centred on the frame where possible.
        let need = win + tau_max + 1;
        if x.len() < need {
            continue;
        }
        let start = (k * hop8)
            .saturating_sub((win + tau_max) / 2)
            .min(x.len() - need);
        let seg = &x[start..start + need];
        let frame = &seg[..win];
        d[0] = 0.0;
        for (tau, dt) in d.iter_mut().enumerate().take(tau_max + 2).skip(1) {
            *dt = sq_diff(frame, &seg[tau..tau + win]);
        }
        // Cumulative mean normalised difference.
        let mut cum = 0.0f32;
        dn[0] = 1.0;
        for tau in 1..tau_max + 2 {
            cum += d[tau];
            dn[tau] = if cum > 0.0 {
                d[tau] * tau as f32 / cum
            } else {
                1.0
            };
        }
        // Absolute threshold: first dip below the threshold, then its local min.
        let mut best = None;
        let mut tau = tau_min;
        while tau <= tau_max {
            if dn[tau] < cfg.yin_threshold {
                while tau < tau_max && dn[tau + 1] < dn[tau] {
                    tau += 1;
                }
                best = Some(tau);
                break;
            }
            tau += 1;
        }
        let tau = match best {
            Some(t) => t,
            None => {
                let (t, v) = (tau_min..=tau_max).map(|t| (t, dn[t])).fold(
                    (tau_min, f32::INFINITY),
                    |a, b| if b.1 < a.1 { b } else { a },
                );
                if v > cfg.voicing_threshold {
                    continue;
                }
                t
            }
        };
        if dn[tau] > cfg.voicing_threshold {
            continue;
        }
        // Parabolic interpolation.
        let (a, b, c) = (dn[tau - 1], dn[tau], dn[tau + 1]);
        let den = a - 2.0 * b + c;
        let shift = if den.abs() > 1e-9 {
            (0.5 * (a - c) / den).clamp(-1.0, 1.0)
        } else {
            0.0
        };
        let hz = sr8 / (tau as f32 + shift);
        if (cfg.fmin_hz..=cfg.fmax_hz).contains(&hz) {
            *slot = Some(hz);
        }
    }
    postprocess(&mut f0, cfg);
    PitchTrack {
        f0_hz: f0,
        energy_db,
    }
}

/// `sum (a_i - b_i)^2` with eight independent accumulators, so the compiler
/// can vectorise it (a single f32 accumulator forces a serial order).
fn sq_diff(a: &[f32], b: &[f32]) -> f32 {
    let mut acc = [0f32; 8];
    let (ca, ra) = a.as_chunks::<8>();
    let (cb, rb) = b.as_chunks::<8>();
    for (x, y) in ca.iter().zip(cb) {
        for k in 0..8 {
            let d = x[k] - y[k];
            acc[k] += d * d;
        }
    }
    let tail: f32 = ra.iter().zip(rb).map(|(x, y)| (x - y) * (x - y)).sum();
    acc.iter().sum::<f32>() + tail
}

fn postprocess(f0: &mut [Option<f32>], cfg: &PitchConfig) {
    let median = {
        let mut v: Vec<f32> = f0.iter().flatten().copied().collect();
        if v.is_empty() {
            return;
        }
        v.sort_by(f32::total_cmp);
        v[v.len() / 2]
    };
    // Octave errors: fold values about an octave away from the median back.
    for v in f0.iter_mut().flatten() {
        let r = *v / median;
        if r > 1.75 && (*v / 2.0) >= cfg.fmin_hz {
            *v /= 2.0;
        } else if r < 0.57 && (*v * 2.0) <= cfg.fmax_hz {
            *v *= 2.0;
        }
    }
    // Voiced runs.
    let mut runs = Vec::new();
    let mut i = 0;
    while i < f0.len() {
        if f0[i].is_some() {
            let s = i;
            while i < f0.len() && f0[i].is_some() {
                i += 1;
            }
            runs.push((s, i));
        } else {
            i += 1;
        }
    }
    for (s, e) in runs {
        if e - s < cfg.min_voiced_frames {
            f0[s..e].iter_mut().for_each(|v| *v = None);
            continue;
        }
        // 5-point median filter inside the run.
        let vals: Vec<f32> = f0[s..e].iter().flatten().copied().collect();
        for j in 0..vals.len() {
            let a = j.saturating_sub(2);
            let b = (j + 3).min(vals.len());
            let mut w: Vec<f32> = vals[a..b].to_vec();
            w.sort_by(f32::total_cmp);
            f0[s + j] = Some(w[w.len() / 2]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(hz: f32, secs: f32, amp: f32) -> Vec<f32> {
        // A buzzy tone (fundamental + harmonics) like a voiced vowel.
        (0..(16000.0 * secs) as usize)
            .map(|i| {
                let t = i as f32 / 16000.0;
                let w = 2.0 * std::f32::consts::PI * hz * t;
                amp * (w.sin() + 0.5 * (2.0 * w).sin() + 0.3 * (3.0 * w).sin())
            })
            .collect()
    }

    #[test]
    fn tracks_steady_tones() {
        for hz in [90.0f32, 140.0, 220.0, 330.0] {
            let p = track(&tone(hz, 0.6, 0.3), &PitchConfig::default());
            assert_eq!(p.len(), 60);
            let voiced: Vec<f32> = p.f0_hz[5..55].iter().flatten().copied().collect();
            assert!(voiced.len() >= 45, "{hz}: {} voiced", voiced.len());
            for v in voiced {
                assert!((v - hz).abs() / hz < 0.02, "{hz}: got {v}");
            }
        }
    }

    #[test]
    fn silence_and_noise_are_unvoiced() {
        let mut x = vec![0.0f32; 8000];
        x.extend(tone(150.0, 0.5, 0.3));
        let p = track(&x, &PitchConfig::default());
        assert!(p.f0_hz[..45].iter().all(Option::is_none));
        assert!(p.f0_hz[55..95].iter().all(Option::is_some));
        // Deterministic white-ish noise.
        let mut s = 12345u32;
        let noise: Vec<f32> = (0..16000)
            .map(|_| {
                s = s.wrapping_mul(1_103_515_245).wrapping_add(12345);
                ((s >> 16) as f32 / 32768.0 - 1.0) * 0.3
            })
            .collect();
        let p = track(&noise, &PitchConfig::default());
        let voiced = p.f0_hz.iter().flatten().count();
        assert!(voiced < 10, "{voiced} noise frames voiced");
    }

    #[test]
    fn follows_a_glide_and_downsamples() {
        // 120 Hz rising to 240 Hz over 1 s.
        let n = 16000;
        let mut phase = 0.0f32;
        let x: Vec<f32> = (0..n)
            .map(|i| {
                let hz = 120.0 + 120.0 * i as f32 / n as f32;
                phase += 2.0 * std::f32::consts::PI * hz / 16000.0;
                0.3 * (phase.sin() + 0.5 * (2.0 * phase).sin())
            })
            .collect();
        let p = track(&x, &PitchConfig::default());
        let early = p.f0_hz[20].unwrap();
        let late = p.f0_hz[80].unwrap();
        assert!((early - 144.0).abs() < 8.0, "{early}");
        assert!((late - 216.0).abs() < 10.0, "{late}");
        let d = p.downsample_f0(20);
        assert_eq!(d.len(), 50);
        assert!(d[10].is_some());
        assert!(semitones(240.0, 120.0) - 12.0 < 1e-4);
        assert!(p.median_f0().unwrap() > 150.0);
    }

    #[test]
    fn empty_input() {
        let p = track(&[], &PitchConfig::default());
        assert!(p.is_empty());
        assert!(p.median_f0().is_none());
    }
}
