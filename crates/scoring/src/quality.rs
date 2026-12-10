//! Recording-quality gate (`SCORING_QUALITY_GATE=on`, default off).
//!
//! Heavy noise makes the phone classifier call native phones accented or
//! wrong: on the accent-ladder condition variants (see
//! `ml/accuracy/conditions.py`), at 5 dB SNR most "wrong" flags are false and a
//! third of native clips fall below 80. The gate stops the engine from blaming
//! the speaker for the room. It uses only fields the API already has:
//!
//! 1. [`estimate`] measures the recording: SNR by minimum statistics, and the
//!    energy decay rate after speech offsets (a blind reverberation cue).
//! 2. [`severity`] maps them to 0 (fine) .. 1 (unusable for phone verdicts).
//!    Only the SNR counts today (`use_reverb: false`): on the dev variants,
//!    gating on the decay rate never raised precision on reverberant clips
//!    (the classifier's false flags there are confident) and cost up to 0.036
//!    wrong-phone recall on clean-ish conditions, so the estimate is measured
//!    but not acted on.
//! 3. [`apply`]: when severity is above 0, every `Wrong` or `Accented` phone
//!    whose confidence is below `0.5 + severity * (bar_max - 0.5)` becomes
//!    `Unjudged` (confidence capped at 0.49, no error); gated insertions are
//!    dropped.
//! 4. Scores ([`lift`]): a gated phone is missing evidence, never perfect
//!    evidence. The word and overall scores start from the ungated score (all
//!    flags counted) and may rise toward the judged-only score (gated phones
//!    left out) by at most `(judged - ungated) * max(0, 1 - lift_shrink *
//!    gated share)`, and by at most `lift_cap_per_severity * severity` points.
//!    Scoring only the judged phones lifted strong-accent speakers in heavy
//!    noise above their own clean-audio score (dev, 10 dB SNR: +13.5 points on
//!    average for the bottom quartile); with the bounded lift every accent
//!    band's mean noisy score stays at or below its clean score.
//! 5. At severity `withhold_severity` or above (estimated SNR 7 dB or less),
//!    the scorer withholds the result: the no-speech outcome (overall 0, no
//!    words), the same no-score path as silent audio, so the learner is asked
//!    to record again instead of being given a score.
//!
//! With the gate on, `audio_quality.snr_db` reports the minimum-statistics
//! estimate (the default estimate in `clearspeak_speech::audio::quality`, the
//! 90th over the 10th percentile of frame energy, reads about 6 dB high at a
//! true 5 dB SNR). Thresholds were tuned on the dev half of the condition
//! variants only; the test half was scored once, with the tuned values.

use clearspeak_domain::{PhoneError, PhoneLevel, WordScore};

/// 16 kHz samples per 20 ms frame.
const FRAME: usize = 320;
/// Envelope hop (5 ms) and window (20 ms) for the decay estimate.
const HOP: usize = 80;
const WIN: usize = 320;
const SR: f64 = 16_000.0;

/// Gate thresholds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GateParams {
    /// SNR (dB) at or above which noise adds no severity.
    pub snr_ok: f32,
    /// SNR (dB) at or below which noise severity is 1.
    pub snr_bad: f32,
    /// Offset decay rate (dB/s) at or above which reverberation adds no severity.
    pub rate_ok: f32,
    /// Decay rate (dB/s) at or below which reverberation severity is 1.
    pub rate_bad: f32,
    /// Offsets needed before the decay rate is trusted.
    pub min_offsets: usize,
    /// Let the decay rate add severity (off: see the module docs).
    pub use_reverb: bool,
    /// Confidence bar at severity 1 (0.5 at severity 0).
    pub bar_max: f32,
    /// Severity at or above which the result is withheld (the no-speech
    /// outcome). Above 1 disables withholding.
    pub withhold_severity: f32,
    /// How fast the score lift fades with the gated share (no lift at a gated
    /// share of `1 / lift_shrink` or more).
    pub lift_shrink: f32,
    /// Largest lift above the ungated score, in points per unit of severity.
    pub lift_cap_per_severity: f32,
}

/// Thresholds tuned on the dev half of the condition variants. Verdicts: grid
/// over `snr_ok` 10..18, `snr_bad` 3/5, `bar_max` 0.7..1.0; constraint: clean,
/// gain, SNR 20, phone-band and codec variants unchanged; objective: native
/// false flags and native clips below 80 at SNR 10 and 5. Scores: grid over
/// `lift_shrink` 2..12 and `lift_cap_per_severity` 3..15; constraint: at SNR 10
/// and 5 every accent band's mean score at or below its clean-audio score and
/// no more clips 5+ points above clean than with the gate off (+3 points);
/// objective: native clips below 80.
pub const PARAMS: GateParams = GateParams {
    snr_ok: 15.0,
    snr_bad: 5.0,
    rate_ok: 120.0,
    rate_bad: 80.0,
    min_offsets: 3,
    use_reverb: false,
    bar_max: 0.8,
    withhold_severity: 0.8,
    lift_shrink: 4.0,
    lift_cap_per_severity: 5.0,
};

/// Read `SCORING_QUALITY_GATE` (`on`/`1`/`true` turns the gate on; default off).
pub fn enabled_from_env() -> bool {
    std::env::var("SCORING_QUALITY_GATE")
        .ok()
        .is_some_and(|v| parse_flag(&v))
}

/// `on`, `1` or `true` (any case, surrounding space ignored).
pub fn parse_flag(v: &str) -> bool {
    matches!(v.trim().to_ascii_lowercase().as_str(), "on" | "1" | "true")
}

/// Measured recording quality.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct QualityEstimate {
    /// SNR in dB (minimum statistics), `None` for audio under one frame.
    pub snr_db: Option<f32>,
    /// Median energy decay rate after speech offsets, dB/s (`None` = no offset found).
    pub decay_db_per_s: Option<f32>,
    /// Offsets the decay rate is the median of.
    pub offsets: usize,
}

/// Linear-interpolation percentile of sorted data (numpy's default).
fn percentile_sorted(s: &[f64], q: f64) -> f64 {
    if s.is_empty() {
        return 0.0;
    }
    let pos = q / 100.0 * (s.len() - 1) as f64;
    let (lo, hi) = (pos.floor() as usize, pos.ceil() as usize);
    s[lo] + (s[hi] - s[lo]) * (pos - lo as f64)
}

fn median(v: &mut [f64]) -> f64 {
    v.sort_by(f64::total_cmp);
    let n = v.len();
    if n % 2 == 1 {
        v[n / 2]
    } else {
        (v[n / 2 - 1] + v[n / 2]) / 2.0
    }
}

/// SNR by minimum statistics on 20 ms frames: noise = mean power of the
/// quietest 10% of frames, speech = mean power of the frames within 30 dB of
/// the loudest one minus the noise. Matches the "active speech level"
/// definition `conditions.py` mixes noise at (bias +0.6 / +1.3 / +2.0 dB at a
/// true 20 / 10 / 5 dB on the dev variants).
pub fn snr_min_stats(samples: &[f32]) -> Option<f32> {
    let p: Vec<f64> = samples
        .as_chunks::<FRAME>()
        .0
        .iter()
        .map(|f| f.iter().map(|&v| f64::from(v).powi(2)).sum::<f64>() / FRAME as f64 + 1e-12)
        .collect();
    if p.is_empty() {
        return None;
    }
    let mut s = p.clone();
    s.sort_by(f64::total_cmp);
    let k = ((s.len() as f64 * 0.10) as usize).max(1);
    let noise = s[..k].iter().sum::<f64>() / k as f64;
    let max = s[s.len() - 1];
    let active: Vec<f64> = p.iter().copied().filter(|&v| v >= max * 1e-3).collect();
    let act = active.iter().sum::<f64>() / active.len() as f64;
    Some((10.0 * ((act - noise).max(1e-12) / noise).log10()).clamp(-10.0, 80.0) as f32)
}

/// Blind decay estimate: a 20 ms-window, 5 ms-hop energy envelope in dB. At
/// each loud local maximum (within 15 dB of the clip peak) the envelope is
/// followed down while it keeps falling (1 dB tolerance, at most 300 ms); a
/// fall of at least 15 dB gives one decay rate, the least-squares slope of the
/// envelope between 3 dB below the maximum and 25 dB below it (or 3 dB above the
/// 10th-percentile floor). Returns the median rate and how many offsets were
/// found. Dry speech decays at a median ~225 dB/s on the dev variants;
/// RT60 0.5 s reverberation at ~100 dB/s.
pub fn offset_decay(samples: &[f32]) -> (Option<f32>, usize) {
    if samples.len() < WIN {
        return (None, 0);
    }
    let n = 1 + (samples.len() - WIN) / HOP;
    if n < 20 {
        return (None, 0);
    }
    let env: Vec<f64> = (0..n)
        .map(|i| {
            let f = &samples[i * HOP..i * HOP + WIN];
            let p = f.iter().map(|&v| f64::from(v).powi(2)).sum::<f64>() / WIN as f64;
            10.0 * (p + 1e-12).log10()
        })
        .collect();
    let peak = env.iter().copied().fold(f64::MIN, f64::max);
    let mut sorted = env.clone();
    sorted.sort_by(f64::total_cmp);
    let floor = percentile_sorted(&sorted, 10.0);
    let max_steps = (0.3 * SR / HOP as f64) as usize;
    let mut rates = Vec::new();
    let mut i = 1;
    while i + 4 < n {
        if env[i] >= peak - 15.0 && env[i] >= env[i - 1] && env[i] > env[i + 1] {
            let stop = (i + max_steps).min(n - 1);
            let mut j = i;
            while j < stop && env[j + 1] <= env[j] + 1.0 {
                j += 1;
            }
            let drop = env[i] - env[j];
            let lo_lim = (env[i] - 25.0).max(floor + 3.0);
            let seg: Vec<usize> = (i..=j)
                .filter(|&k| env[i] - 3.0 >= env[k] && env[k] >= lo_lim)
                .collect();
            if drop >= 15.0 && seg.len() >= 3 {
                let t: Vec<f64> = seg.iter().map(|&k| (k * HOP) as f64 / SR).collect();
                let y: Vec<f64> = seg.iter().map(|&k| env[k]).collect();
                let m = t.len() as f64;
                let (mt, my) = (t.iter().sum::<f64>() / m, y.iter().sum::<f64>() / m);
                let sxy: f64 = t.iter().zip(&y).map(|(a, b)| (a - mt) * (b - my)).sum();
                let sxx: f64 = t.iter().map(|a| (a - mt).powi(2)).sum();
                let slope = if sxx > 0.0 { sxy / sxx } else { 0.0 };
                if slope < 0.0 {
                    rates.push(-slope);
                }
            }
            i = j.max(i + 1);
        } else {
            i += 1;
        }
    }
    if rates.is_empty() {
        return (None, 0);
    }
    let k = rates.len();
    (Some(median(&mut rates) as f32), k)
}

/// Both estimates for one recording.
pub fn estimate(samples: &[f32]) -> QualityEstimate {
    let (decay_db_per_s, offsets) = offset_decay(samples);
    QualityEstimate {
        snr_db: snr_min_stats(samples),
        decay_db_per_s,
        offsets,
    }
}

fn ramp(x: f32, ok: f32, bad: f32) -> f32 {
    if ok <= bad {
        return 0.0;
    }
    ((ok - x) / (ok - bad)).clamp(0.0, 1.0)
}

/// 0 (no doubt about the recording) to 1 (too noisy or reverberant for phone
/// verdicts): the larger of the noise and the reverberation severity.
pub fn severity(q: &QualityEstimate, p: &GateParams) -> f32 {
    let noise = q.snr_db.map_or(0.0, |s| ramp(s, p.snr_ok, p.snr_bad));
    let reverb = match q.decay_db_per_s {
        Some(r) if p.use_reverb && q.offsets >= p.min_offsets => ramp(r, p.rate_ok, p.rate_bad),
        _ => 0.0,
    };
    noise.max(reverb)
}

/// Outcome of [`apply`].
#[derive(Debug, Clone, PartialEq)]
pub struct Gated {
    /// Per word, per phone (after gated insertions were dropped): gated by quality.
    pub gated: Vec<Vec<bool>>,
    /// Target phones gated.
    pub n_gated: usize,
    /// Target phones in all.
    pub n_target: usize,
    /// Severity reached `withhold_severity`: withhold the result.
    pub hard: bool,
}

/// Turn low-confidence `Wrong`/`Accented` phones into `Unjudged` (see the
/// module docs). Inserted phones that would be gated are removed.
pub fn apply(words: &mut [WordScore], severity: f32, p: &GateParams) -> Gated {
    let n_target = words
        .iter()
        .flat_map(|w| &w.phones)
        .filter(|ph| ph.error != Some(PhoneError::Insertion))
        .count();
    let mut out = Gated {
        gated: words.iter().map(|w| vec![false; w.phones.len()]).collect(),
        n_gated: 0,
        n_target,
        hard: false,
    };
    if severity <= 0.0 {
        return out;
    }
    let bar = 0.5 + severity.clamp(0.0, 1.0) * (p.bar_max - 0.5);
    for (w, flags) in words.iter_mut().zip(out.gated.iter_mut()) {
        let mut keep = Vec::with_capacity(w.phones.len());
        let mut new_flags = Vec::with_capacity(w.phones.len());
        for mut ph in std::mem::take(&mut w.phones) {
            let doubtful = matches!(ph.level, Some(PhoneLevel::Wrong | PhoneLevel::Accented))
                && ph.confidence < bar;
            if doubtful && ph.error == Some(PhoneError::Insertion) {
                continue;
            }
            if doubtful {
                ph.level = Some(PhoneLevel::Unjudged);
                ph.error = None;
                ph.recognized = Some(ph.expected);
                ph.confidence = ph.confidence.min(0.49);
                out.n_gated += 1;
            }
            new_flags.push(doubtful);
            keep.push(ph);
        }
        w.phones = keep;
        *flags = new_flags;
    }
    out.hard = severity >= p.withhold_severity;
    out
}

/// The score of a word or utterance with gated phones (see the module docs):
/// `ungated` (every flag counted) lifted toward `judged` (gated phones left
/// out) by at most `(judged - ungated) * max(0, 1 - lift_shrink * gated_share)`
/// and at most `lift_cap_per_severity * severity` points. Never below
/// `ungated`, never above `max(ungated, judged)`, and equal to `ungated` when the
/// gated share is `1 / lift_shrink` or more.
pub fn lift(ungated: u8, judged: u8, gated_share: f32, severity: f32, p: &GateParams) -> u8 {
    let room = f32::from(judged.saturating_sub(ungated));
    let keep = (1.0 - p.lift_shrink * gated_share.clamp(0.0, 1.0)).max(0.0);
    let cap = p.lift_cap_per_severity * severity.clamp(0.0, 1.0);
    let up = (room * keep).min(cap).max(0.0);
    (f32::from(ungated) + up).round().min(100.0) as u8
}

/// The words with gated phones removed (and words left empty dropped), for the
/// word and overall scores.
pub fn judged(words: &[WordScore], gated: &[Vec<bool>]) -> Vec<WordScore> {
    words
        .iter()
        .zip(gated)
        .map(|(w, g)| WordScore {
            phones: w
                .phones
                .iter()
                .zip(g)
                .filter(|(_, g)| !**g)
                .map(|(p, _)| *p)
                .collect(),
            ..w.clone()
        })
        .filter(|w| !w.phones.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use clearspeak_domain::{PhoneScore, Phoneme};

    fn tone(n: usize, amp: f32) -> Vec<f32> {
        (0..n)
            .map(|i| amp * (i as f32 * 2.0 * std::f32::consts::PI * 220.0 / 16_000.0).sin())
            .collect()
    }

    fn noise(n: usize, amp: f32, seed: u64) -> Vec<f32> {
        // xorshift: deterministic white noise in -amp..amp
        let mut s = seed.max(1);
        (0..n)
            .map(|_| {
                s ^= s << 13;
                s ^= s >> 7;
                s ^= s << 17;
                amp * ((s >> 11) as f32 / (1u64 << 53) as f32 * 2.0 - 1.0)
            })
            .collect()
    }

    /// 1 s of quiet, eight 150 ms tone bursts each followed by an exponential
    /// release at `release_db_per_s` and a pause, 1 s of quiet; plus white noise.
    fn bursts(amp: f32, noise_amp: f32, release_db_per_s: f32) -> Vec<f32> {
        let mut x = vec![0.0; 16_000];
        for k in 0..8 {
            let b = tone(2_400 + 4_000, amp);
            x.extend(b.iter().enumerate().map(|(i, v)| {
                let t = i.saturating_sub(2_400) as f32 / 16_000.0;
                v * 10f32.powf(-release_db_per_s * t / 20.0)
            }));
            x.extend(vec![0.0; 1_600 + 400 * (k % 2)]);
        }
        x.extend(vec![0.0; 16_000]);
        let n = noise(x.len(), noise_amp, 7);
        x.iter().zip(n).map(|(a, b)| a + b).collect()
    }

    fn speechlike(amp: f32, noise_amp: f32) -> Vec<f32> {
        bursts(amp, noise_amp, 600.0)
    }

    #[test]
    fn snr_tracks_the_noise_level() {
        let quiet = snr_min_stats(&speechlike(0.3, 0.001)).unwrap();
        let noisy = snr_min_stats(&speechlike(0.3, 0.05)).unwrap();
        assert!(quiet > 35.0, "{quiet}");
        assert!(noisy < quiet - 20.0, "{noisy} vs {quiet}");
        // Level-independent.
        let x = speechlike(0.3, 0.05);
        let y: Vec<f32> = x.iter().map(|v| v * 0.1).collect();
        assert!((snr_min_stats(&x).unwrap() - snr_min_stats(&y).unwrap()).abs() < 0.01);
        assert_eq!(snr_min_stats(&[0.1; 100]), None);
    }

    #[test]
    fn decay_rate_follows_the_release() {
        // Dry speech releases fast; a reverberant room (RT60 0.5 s = 120 dB/s)
        // stretches every offset.
        let (dry, nd) = offset_decay(&bursts(0.3, 0.0005, 600.0));
        let (wet, nw) = offset_decay(&bursts(0.3, 0.0005, 120.0));
        assert!(nd >= 3 && nw >= 3, "{nd} {nw}");
        let (dry, wet) = (dry.unwrap(), wet.unwrap());
        assert!((wet - 120.0).abs() < 25.0, "wet {wet} dB/s");
        assert!(dry > 3.0 * wet, "dry {dry} dB/s vs wet {wet} dB/s");
        assert_eq!(offset_decay(&[0.0; 100]), (None, 0));
    }

    #[test]
    fn severity_ramps_between_the_thresholds() {
        let p = GateParams {
            use_reverb: true,
            ..PARAMS
        };
        let q = |snr: f32, rate: Option<f32>, offsets| QualityEstimate {
            snr_db: Some(snr),
            decay_db_per_s: rate,
            offsets,
        };
        assert_eq!(severity(&q(40.0, Some(300.0), 10), &p), 0.0);
        assert_eq!(severity(&q(p.snr_bad, Some(300.0), 10), &p), 1.0);
        let mid = severity(&q((p.snr_ok + p.snr_bad) / 2.0, None, 0), &p);
        assert!((mid - 0.5).abs() < 1e-6);
        assert_eq!(severity(&q(40.0, Some(p.rate_bad), 10), &p), 1.0);
        // Too few offsets: the decay rate is ignored.
        assert_eq!(severity(&q(40.0, Some(p.rate_bad), 1), &p), 0.0);
        // The shipped parameters ignore it altogether.
        assert_eq!(severity(&q(40.0, Some(p.rate_bad), 10), &PARAMS), 0.0);
    }

    fn phone(level: PhoneLevel, conf: f32, err: Option<PhoneError>) -> PhoneScore {
        PhoneScore {
            expected: Phoneme::Aa,
            recognized: Some(Phoneme::Ae),
            start_ms: 0,
            end_ms: 100,
            gop: -1.0,
            score_0_100: 30,
            error: err,
            confidence: conf,
            level: Some(level),
            p_accented: Some(0.9),
            p_wrong: Some(0.8),
        }
    }

    fn word(phones: Vec<PhoneScore>) -> WordScore {
        WordScore {
            text: "w".into(),
            start_ms: 0,
            end_ms: 100,
            score_0_100: 30,
            stress: None,
            phones,
        }
    }

    #[test]
    fn apply_gates_only_doubtful_flags_and_drops_doubtful_insertions() {
        let mut words = vec![
            word(vec![
                phone(PhoneLevel::Wrong, 0.55, Some(PhoneError::Substitution)),
                phone(PhoneLevel::Wrong, 0.95, Some(PhoneError::Substitution)),
                phone(PhoneLevel::Native, 0.6, None),
                phone(PhoneLevel::Wrong, 0.55, Some(PhoneError::Insertion)),
            ]),
            word(vec![phone(PhoneLevel::Accented, 0.6, None)]),
        ];
        let g = apply(&mut words, 1.0, &PARAMS);
        assert_eq!(g.n_target, 4);
        assert_eq!(g.n_gated, 2);
        assert_eq!(g.gated, vec![vec![true, false, false], vec![true]]);
        assert_eq!(
            words[0].phones.len(),
            3,
            "the doubtful insertion is dropped"
        );
        let p = &words[0].phones[0];
        assert_eq!(p.level, Some(PhoneLevel::Unjudged));
        assert_eq!(p.error, None);
        assert!(p.confidence < 0.5);
        assert_eq!(words[0].phones[1].level, Some(PhoneLevel::Wrong));
        assert!(g.hard, "severity 1 withholds");
        let judged = judged(&words, &g.gated);
        assert_eq!(judged.len(), 1, "the all-gated word is dropped");
        assert_eq!(judged[0].phones.len(), 2);
    }

    #[test]
    fn lift_never_goes_above_ungated_more_than_allowed() {
        let p = PARAMS;
        for u in (0..=100u8).step_by(5) {
            for j in (0..=100u8).step_by(5) {
                for gi in 0..=10 {
                    for si in 0..=10 {
                        let (g, s) = (gi as f32 / 10.0, si as f32 / 10.0);
                        let v = lift(u, j, g, s, &p);
                        assert!(v >= u, "never below ungated: {u} {j} {g} {s} -> {v}");
                        assert!(v <= u.max(j), "never above max(ungated, judged)");
                        assert!(
                            f32::from(v) <= f32::from(u) + p.lift_cap_per_severity * s + 0.5,
                            "lift capped by severity: {u} {j} {g} {s} -> {v}"
                        );
                        if g >= 1.0 / p.lift_shrink || s == 0.0 {
                            assert_eq!(v, u, "no lift: {u} {j} {g} {s}");
                        }
                    }
                }
            }
        }
        // Example: 70 ungated, 90 judged, 10% gated, severity 0.5 ->
        // min(20 * 0.6, 2.5) = 2.5 -> 73 (rounded).
        assert_eq!(lift(70, 90, 0.1, 0.5, &p), 73);
    }

    #[test]
    fn severity_zero_changes_nothing_and_withholding_starts_at_its_threshold() {
        let w = vec![word(vec![phone(
            PhoneLevel::Wrong,
            0.55,
            Some(PhoneError::Substitution),
        )])];
        let mut a = w.clone();
        let g = apply(&mut a, 0.0, &PARAMS);
        assert_eq!(a, w);
        assert_eq!(g.n_gated, 0);
        let mut b = w.clone();
        assert!(apply(&mut b, 1.0, &PARAMS).hard);
        let mut c = w.clone();
        let g = apply(&mut c, PARAMS.withhold_severity, &PARAMS);
        assert_eq!(g.n_gated, 1);
        assert!(g.hard, "withheld from withhold_severity up");
        let mut d = w.clone();
        let g = apply(&mut d, PARAMS.withhold_severity - 0.01, &PARAMS);
        assert_eq!(g.n_gated, 1);
        assert!(!g.hard);
    }

    #[test]
    fn flag_parsing() {
        for (v, on) in [
            ("on", true),
            (" 1 ", true),
            ("TRUE", true),
            ("off", false),
            ("0", false),
            ("", false),
        ] {
            assert_eq!(parse_flag(v), on, "{v:?}");
        }
    }
}
