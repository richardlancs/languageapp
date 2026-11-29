//! Energy voice-activity measurements (copied in reduced form from
//! `crates/freespeech/src/vad.rs`, which this crate does not depend on).
//!
//! Frames are 20 ms. A frame is speech when its level is above
//! `max(floor_dbfs, min(noise + margin, p95 - 6 dB))`, `noise` being the 2nd
//! percentile frame level. On top of that, [`Speech::dynamic_range_db`]
//! (p95 minus p2) tells steady noise (a few dB) from speech (20 dB or more):
//! the adaptive threshold alone would call steady noise speech.

const FRAME: usize = 320;
const FRAME_MS: u32 = 20;
const MARGIN_DB: f32 = 12.0;
const FLOOR_DBFS: f32 = -55.0;

/// What the energy contour says about a clip.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Speech {
    /// Frames that count as speech, milliseconds.
    pub speech_ms: u32,
    /// Share of frames that count as speech, 0 to 1.
    pub ratio: f32,
    /// Level of the 95th percentile frame minus the 2nd, dB.
    pub dynamic_range_db: f32,
    /// 95th percentile frame level, dBFS.
    pub loud_dbfs: f32,
}

fn level_db(frame: &[f32]) -> f32 {
    let e = frame.iter().map(|v| v * v).sum::<f32>() / frame.len().max(1) as f32;
    (10.0 * e.max(1e-10).log10()).max(-100.0)
}

fn pct(sorted: &[f32], p: f32) -> f32 {
    if sorted.is_empty() {
        return -100.0;
    }
    let i = ((sorted.len() - 1) as f32 * p).round() as usize;
    sorted[i.min(sorted.len() - 1)]
}

/// Measure `samples` (16 kHz mono, -1..1).
pub fn measure(samples: &[f32]) -> Speech {
    let db: Vec<f32> = samples
        .as_chunks::<FRAME>()
        .0
        .iter()
        .map(|f| level_db(f))
        .collect();
    if db.is_empty() {
        return Speech {
            speech_ms: 0,
            ratio: 0.0,
            dynamic_range_db: 0.0,
            loud_dbfs: -100.0,
        };
    }
    let mut s = db.clone();
    s.sort_by(f32::total_cmp);
    let noise = pct(&s, 0.02);
    let loud = pct(&s, 0.95);
    let t = (noise + MARGIN_DB).min(loud - 6.0).max(FLOOR_DBFS);
    let n = db.iter().filter(|d| **d > t).count();
    Speech {
        speech_ms: n as u32 * FRAME_MS,
        ratio: n as f32 / db.len() as f32,
        dynamic_range_db: loud - noise,
        loud_dbfs: loud,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(n: usize, amp: f32) -> Vec<f32> {
        (0..n)
            .map(|i| amp * (i as f32 * 0.3).sin() * (1.0 + (i as f32 * 0.002).sin()))
            .collect()
    }

    #[test]
    fn silence_has_no_speech_and_no_range() {
        let m = measure(&vec![0.0; 32_000]);
        assert_eq!(m.speech_ms, 0);
        assert!(m.dynamic_range_db < 1.0);
    }

    #[test]
    fn speech_between_silences() {
        let mut x = vec![0.001; 16_000];
        x.extend(tone(16_000, 0.3));
        x.extend(vec![0.001; 16_000]);
        let m = measure(&x);
        assert!(m.speech_ms >= 800 && m.speech_ms <= 1_300, "{m:?}");
        assert!(m.dynamic_range_db > 20.0);
    }
}
