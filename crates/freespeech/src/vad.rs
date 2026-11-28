//! Energy voice-activity detection and chunking of long answers.
//!
//! Frames are 20 ms. A frame is speech when its level is above an adaptive
//! threshold: `max(floor_dbfs, min(noise + margin, p95 - 6 dB))`, where
//! `noise` is the 2nd percentile frame level (low, so answers with few
//! pauses still have a floor). Chunks end in a silence of at
//! least `min_silence_ms`, once they are `chunk_target_ms` long, and never run
//! past `chunk_max_ms` (then the quietest frame in the allowed window is the
//! cut). Whisper sees one chunk at a time (its window is 30 s), and streaming
//! sends a partial result per chunk.

/// Frame length, milliseconds.
pub const FRAME_MS: u32 = 20;
/// Frame length, samples at 16 kHz.
pub const FRAME: usize = 320;

/// VAD and chunking tunables.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VadConfig {
    /// A silence at least this long can end a chunk.
    pub min_silence_ms: u32,
    /// Chunks are cut at the first silence after this length.
    pub chunk_target_ms: u32,
    /// Hard limit on a chunk (Whisper's window is 30 s).
    pub chunk_max_ms: u32,
    /// Speech is this many dB above the noise floor.
    pub margin_db: f32,
    /// Frames quieter than this are never speech, dBFS.
    pub floor_dbfs: f32,
}

impl Default for VadConfig {
    fn default() -> Self {
        Self {
            min_silence_ms: 300,
            chunk_target_ms: 6_000,
            chunk_max_ms: 20_000,
            margin_db: 12.0,
            floor_dbfs: -55.0,
        }
    }
}

/// Frame levels of a growing buffer.
#[derive(Debug, Clone, Default)]
pub struct Vad {
    db: Vec<f32>,
    carry: Vec<f32>,
    cfg: VadConfig,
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

impl Vad {
    /// Empty VAD.
    pub fn new(cfg: VadConfig) -> Self {
        Self {
            cfg,
            ..Default::default()
        }
    }

    /// VAD over a complete buffer.
    pub fn over(samples: &[f32], cfg: VadConfig) -> Self {
        let mut v = Self::new(cfg);
        v.push(samples);
        v
    }

    /// The configuration.
    pub fn config(&self) -> VadConfig {
        self.cfg
    }

    /// Append samples (a trailing partial frame waits for the next push).
    pub fn push(&mut self, samples: &[f32]) {
        self.carry.extend_from_slice(samples);
        let whole = self.carry.len() / FRAME * FRAME;
        for f in self.carry[..whole].chunks(FRAME) {
            self.db.push(level_db(f));
        }
        self.carry.drain(..whole);
    }

    /// Complete frames so far.
    pub fn frames(&self) -> usize {
        self.db.len()
    }

    /// Noise floor estimate, dBFS.
    pub fn noise_db(&self) -> f32 {
        let mut s = self.db.clone();
        s.sort_by(f32::total_cmp);
        pct(&s, 0.02)
    }

    /// Current speech threshold, dBFS.
    pub fn threshold_db(&self) -> f32 {
        let mut s = self.db.clone();
        s.sort_by(f32::total_cmp);
        let noise = pct(&s, 0.02);
        let loud = pct(&s, 0.95);
        (noise + self.cfg.margin_db)
            .min(loud - 6.0)
            .max(self.cfg.floor_dbfs)
    }

    /// Speech flags per frame under the current threshold.
    pub fn speech_flags(&self) -> Vec<bool> {
        let t = self.threshold_db();
        self.db.iter().map(|d| *d > t).collect()
    }

    fn frame_range(&self, start_ms: u32, end_ms: u32) -> (usize, usize) {
        let a = (start_ms / FRAME_MS) as usize;
        let b = (end_ms.div_ceil(FRAME_MS) as usize).min(self.db.len());
        (a.min(b), b)
    }

    /// Share of frames in `[start_ms, end_ms)` that are speech (0 when empty).
    pub fn speech_ratio(&self, start_ms: u32, end_ms: u32) -> f32 {
        let (a, b) = self.frame_range(start_ms, end_ms);
        if b <= a {
            return 0.0;
        }
        let t = self.threshold_db();
        let n = self.db[a..b].iter().filter(|d| **d > t).count();
        n as f32 / (b - a) as f32
    }

    /// Speech milliseconds in `[start_ms, end_ms)`.
    pub fn speech_ms(&self, start_ms: u32, end_ms: u32) -> u32 {
        let (a, b) = self.frame_range(start_ms, end_ms);
        let t = self.threshold_db();
        self.db[a..b].iter().filter(|d| **d > t).count() as u32 * FRAME_MS
    }

    /// First and last speech frame times in `[start_ms, end_ms)`, if any.
    pub fn speech_span(&self, start_ms: u32, end_ms: u32) -> Option<(u32, u32)> {
        let (a, b) = self.frame_range(start_ms, end_ms);
        let t = self.threshold_db();
        let first = (a..b).find(|&i| self.db[i] > t)?;
        let last = (a..b).rev().find(|&i| self.db[i] > t)?;
        Some((first as u32 * FRAME_MS, (last as u32 + 1) * FRAME_MS))
    }

    /// Stretches of speech in `[start_ms, end_ms)` outside every `covered`
    /// span, joining stretches less than `join_ms` apart.
    pub fn uncovered_speech(
        &self,
        start_ms: u32,
        end_ms: u32,
        covered: &[(u32, u32)],
        join_ms: u32,
    ) -> Vec<(u32, u32)> {
        let (a, b) = self.frame_range(start_ms, end_ms);
        let t = self.threshold_db();
        let mut out: Vec<(u32, u32)> = Vec::new();
        for (i, &d) in self.db.iter().enumerate().take(b).skip(a) {
            let (s, e) = (i as u32 * FRAME_MS, (i as u32 + 1) * FRAME_MS);
            if d <= t || covered.iter().any(|&(cs, ce)| s < ce && e > cs) {
                continue;
            }
            match out.last_mut() {
                Some(last) if s <= last.1 + join_ms => last.1 = e,
                _ => out.push((s, e)),
            }
        }
        out
    }

    /// Signal-to-noise ratio of `[start_ms, end_ms)`: mean level of its speech
    /// frames over the answer's noise floor, dB. `None` without speech frames.
    pub fn snr_db(&self, start_ms: u32, end_ms: u32) -> Option<f32> {
        let (a, b) = self.frame_range(start_ms, end_ms);
        let t = self.threshold_db();
        let sp: Vec<f32> = self.db[a..b].iter().copied().filter(|d| *d > t).collect();
        if sp.is_empty() {
            return None;
        }
        // Mean in the power domain.
        let mean_pow = sp.iter().map(|d| 10f32.powf(d / 10.0)).sum::<f32>() / sp.len() as f32;
        Some(10.0 * mean_pow.log10() - self.noise_db())
    }

    /// Where the chunk starting at frame `from` should end, if it can end yet.
    /// With `final_flush` the caller takes the remainder itself; this only
    /// reports cuts inside the buffer.
    pub fn next_cut(&self, from: usize) -> Option<usize> {
        let cfg = self.cfg;
        let n = self.db.len();
        let min_sil = (cfg.min_silence_ms / FRAME_MS).max(1) as usize;
        let target = (cfg.chunk_target_ms / FRAME_MS) as usize;
        let max = (cfg.chunk_max_ms / FRAME_MS).max(1) as usize;
        let speech = self.speech_flags();
        let mut run = 0usize;
        let mut seen_speech = false;
        for (i, &is_speech) in speech.iter().enumerate().take(n.min(from + max)).skip(from) {
            if is_speech {
                run = 0;
                seen_speech = true;
                continue;
            }
            run += 1;
            if run == min_sil && seen_speech {
                // Cut half a minimum silence after the speech ended.
                let cut = i + 1 - min_sil + min_sil / 2;
                if cut - from >= target {
                    return Some(cut);
                }
            }
        }
        if n - from >= max {
            // No usable silence: cut at the quietest frame of the last part.
            let lo = from + target.min(max - 1);
            let hi = from + max;
            let q = (lo..hi)
                .min_by(|&a, &b| self.db[a].total_cmp(&self.db[b]))
                .unwrap_or(hi);
            return Some(q.max(from + 1));
        }
        None
    }

    /// Split a complete buffer of `total_samples` into chunk sample ranges.
    pub fn chunks(&self, total_samples: usize) -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        let mut from = 0usize;
        while let Some(cut) = self.next_cut(from) {
            out.push((from * FRAME, cut * FRAME));
            from = cut;
        }
        if from * FRAME < total_samples {
            out.push((from * FRAME, total_samples));
        }
        out
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// `pattern` of (speech?, ms) pieces as 16 kHz samples.
    pub(crate) fn audio(pattern: &[(bool, u32)]) -> Vec<f32> {
        let mut out = Vec::new();
        for &(sp, ms) in pattern {
            let n = (ms * 16) as usize;
            for i in 0..n {
                out.push(if sp {
                    (i as f32 * 0.07).sin() * 0.3
                } else {
                    0.0005 * (i as f32 * 1.3).sin()
                });
            }
        }
        out
    }

    #[test]
    fn chunks_end_in_silences_after_the_target_length() {
        // 4 s speech, 0.5 s pause, 4 s speech, 0.5 s pause, 2 s speech.
        let a = audio(&[
            (true, 4_000),
            (false, 500),
            (true, 4_000),
            (false, 500),
            (true, 2_000),
        ]);
        let v = Vad::over(&a, VadConfig::default());
        let c = v.chunks(a.len());
        // The first pause comes before the 6 s target; the second is used.
        assert_eq!(c.len(), 2, "{c:?}");
        let cut_ms = c[0].1 as u32 / 16;
        assert!((8_600..8_700).contains(&cut_ms), "{cut_ms}");
        assert_eq!(c[1].1, a.len());
        assert!(v.speech_ratio(0, 4_000) > 0.95);
        assert!(v.speech_ratio(4_050, 4_450) < 0.05);
        assert!(v.snr_db(0, 4_000).unwrap() > 30.0);
        let u = v.uncovered_speech(0, 11_000, &[(0, 4_000), (4_500, 8_500)], 300);
        assert_eq!(u, vec![(9_000, 11_000)]);
    }

    #[test]
    fn long_speech_without_pauses_is_cut_at_the_limit() {
        let a = audio(&[(true, 50_000)]);
        let v = Vad::over(&a, VadConfig::default());
        let c = v.chunks(a.len());
        assert!(c.len() >= 3, "{c:?}");
        assert!(c.iter().all(|(s, e)| e - s <= 20_000 * 16));
        assert_eq!(c.last().unwrap().1, a.len());
    }

    #[test]
    fn silence_is_not_speech() {
        let a = vec![0.0; 16_000 * 3];
        let v = Vad::over(&a, VadConfig::default());
        assert_eq!(v.speech_ms(0, 3_000), 0);
        assert!(v.speech_span(0, 3_000).is_none());
        assert_eq!(v.chunks(a.len()), vec![(0, a.len())]);
    }

    #[test]
    fn incremental_push_matches_one_shot() {
        let a = audio(&[(true, 3_000), (false, 700), (true, 5_000), (false, 600)]);
        let mut inc = Vad::new(VadConfig::default());
        for c in a.chunks(1_234) {
            inc.push(c);
        }
        let one = Vad::over(&a, VadConfig::default());
        assert_eq!(inc.frames(), one.frames());
        assert_eq!(inc.chunks(a.len()), one.chunks(a.len()));
    }
}
