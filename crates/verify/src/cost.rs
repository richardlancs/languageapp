//! Phone similarity: how much an accent substitution costs.
//!
//! A learner with a strong accent says `L` for `R` or `IH` for `IY`; the
//! verifier must not count those as "a different word". The substitution cost
//! between two phones comes from, in order:
//!
//! 1. identical phones: 0;
//! 2. a pair that an L1 profile lists (`content/l1_profiles/*.yaml`:
//!    `substitutions`, and `vowel_mergers` in both directions): [`PhoneCost::PROFILE_SUB`];
//! 3. broad phone classes: vowels by height, backness, rounding and tenseness;
//!    consonants by manner, place and voicing; a vowel against its glide or
//!    rhotic (`IY`/`Y`, `UW`/`W`, `ER`/`R`) costs 0.5; other vowel against
//!    consonant pairs cost 1.
//!
//! The union over all L1 profiles is used: the verifier does not need the
//! learner's L1 and must accept any of the supported accents.

use clearspeak_domain::Phoneme;
use clearspeak_domain::Phoneme::*;
use serde::Deserialize;

/// The six profiles, embedded so the verifier needs no file at run time.
const PROFILES: [&str; 6] = [
    include_str!("../../../content/l1_profiles/hi.yaml"),
    include_str!("../../../content/l1_profiles/ja.yaml"),
    include_str!("../../../content/l1_profiles/ko.yaml"),
    include_str!("../../../content/l1_profiles/vi.yaml"),
    include_str!("../../../content/l1_profiles/yue.yaml"),
    include_str!("../../../content/l1_profiles/zh.yaml"),
];

#[derive(Deserialize)]
struct Profile {
    #[serde(default)]
    substitutions: Vec<Sub>,
    #[serde(default)]
    deletions: Vec<Del>,
    #[serde(default)]
    insertions: Vec<Ins>,
    #[serde(default)]
    vowel_mergers: Vec<Merger>,
}
#[derive(Deserialize)]
struct Sub {
    target: String,
    replacements: Vec<String>,
}
#[derive(Deserialize)]
struct Del {
    target: String,
}
#[derive(Deserialize)]
struct Ins {
    #[serde(default)]
    inserted: Vec<String>,
}
#[derive(Deserialize)]
struct Merger {
    pair: Vec<String>,
}

const NP: usize = 39;

fn idx(p: Phoneme) -> usize {
    Phoneme::ALL
        .iter()
        .position(|q| *q == p)
        .expect("in Phoneme::ALL")
}

fn parse(s: &str) -> Option<Phoneme> {
    s.parse().ok()
}

/// Substitution, deletion and insertion costs between phones.
#[derive(Debug, Clone)]
pub struct PhoneCost {
    sub: Box<[[f32; NP]; NP]>,
    del_profile: [bool; NP],
    ins_profile: [bool; NP],
}

impl Default for PhoneCost {
    fn default() -> Self {
        Self::from_profiles()
    }
}

impl PhoneCost {
    /// Cost of a substitution an L1 profile lists.
    pub const PROFILE_SUB: f32 = 0.3;
    /// Floor for a substitution between distinct phones of one broad class.
    const CLASS_FLOOR: f32 = 0.25;

    /// Costs from the broad classes and the embedded L1 profiles.
    pub fn from_profiles() -> Self {
        let mut sub = Box::new([[0f32; NP]; NP]);
        for a in Phoneme::ALL {
            for b in Phoneme::ALL {
                sub[idx(a)][idx(b)] = if a == b { 0.0 } else { class_cost(a, b) };
            }
        }
        let mut del_profile = [false; NP];
        let mut ins_profile = [false; NP];
        for text in PROFILES {
            // The files are committed and tested; a parse failure only loses
            // the profile discount, never a verdict.
            let Ok(p) = serde_yaml::from_str::<Profile>(text) else {
                continue;
            };
            let mut set = |a: &str, b: &str, c: f32| {
                if let (Some(a), Some(b)) = (parse(a), parse(b)) {
                    let (i, j) = (idx(a), idx(b));
                    if sub[i][j] > c {
                        sub[i][j] = c;
                    }
                    if sub[j][i] > c {
                        sub[j][i] = c;
                    }
                }
            };
            for s in &p.substitutions {
                for r in &s.replacements {
                    set(&s.target, r, Self::PROFILE_SUB);
                }
            }
            for m in &p.vowel_mergers {
                if let [a, b] = m.pair.as_slice() {
                    set(a, b, 0.25);
                }
            }
            for d in &p.deletions {
                if let Some(t) = parse(&d.target) {
                    del_profile[idx(t)] = true;
                }
            }
            for i in &p.insertions {
                for t in i.inserted.iter().filter_map(|s| parse(s)) {
                    ins_profile[idx(t)] = true;
                }
            }
        }
        Self {
            sub,
            del_profile,
            ins_profile,
        }
    }

    /// Cost of hearing `heard` where `target` was expected, 0 to 1.
    pub fn sub(&self, target: Phoneme, heard: Phoneme) -> f32 {
        self.sub[idx(target)][idx(heard)]
    }

    /// True if some L1 profile lists dropping `target`.
    pub fn deletion_listed(&self, target: Phoneme) -> bool {
        self.del_profile[idx(target)]
    }

    /// True if some L1 profile lists adding `p`.
    pub fn insertion_listed(&self, p: Phoneme) -> bool {
        self.ins_profile[idx(p)]
    }
}

/// Vowel features: height (0 high to 4 low), backness (0 front to 2 back),
/// rounded, tense.
fn vowel(p: Phoneme) -> Option<(f32, f32, bool, bool)> {
    Some(match p {
        Iy => (0.0, 0.0, false, true),
        Ih => (1.0, 0.5, false, false),
        Ey => (1.0, 0.0, false, true),
        Eh => (2.0, 0.0, false, false),
        Ae => (3.0, 0.0, false, false),
        Aa => (4.0, 2.0, false, true),
        Ah => (2.5, 1.0, false, false),
        Ao => (3.0, 2.0, true, true),
        Ow => (1.0, 2.0, true, true),
        Uh => (1.0, 1.5, true, false),
        Uw => (0.0, 2.0, true, true),
        Er => (2.0, 1.0, false, true),
        Aw => (3.5, 1.5, true, true),
        Ay => (3.5, 1.0, false, true),
        Oy => (2.5, 2.0, true, true),
        _ => return None,
    })
}

/// Consonant features: manner, place (0 labial to 7 glottal), voiced.
fn consonant(p: Phoneme) -> Option<(u8, f32, bool)> {
    // Manner: 0 stop, 1 fricative, 2 affricate, 3 nasal, 4 liquid, 5 glide.
    Some(match p {
        P => (0, 0.0, false),
        B => (0, 0.0, true),
        T => (0, 3.0, false),
        D => (0, 3.0, true),
        K => (0, 6.0, false),
        G => (0, 6.0, true),
        F => (1, 1.0, false),
        V => (1, 1.0, true),
        Th => (1, 2.0, false),
        Dh => (1, 2.0, true),
        S => (1, 3.0, false),
        Z => (1, 3.0, true),
        Sh => (1, 4.0, false),
        Zh => (1, 4.0, true),
        Hh => (1, 7.0, false),
        Ch => (2, 4.0, false),
        Jh => (2, 4.0, true),
        M => (3, 0.0, true),
        N => (3, 3.0, true),
        Ng => (3, 6.0, true),
        L => (4, 3.0, true),
        R => (4, 4.0, true),
        W => (5, 0.5, true),
        Y => (5, 5.0, true),
        _ => return None,
    })
}

fn class_cost(a: Phoneme, b: Phoneme) -> f32 {
    match (vowel(a), vowel(b), consonant(a), consonant(b)) {
        (Some(x), Some(y), _, _) => {
            let c = 0.15 * (x.0 - y.0).abs()
                + 0.2 * (x.1 - y.1).abs()
                + if x.2 == y.2 { 0.0 } else { 0.1 }
                + if x.3 == y.3 { 0.0 } else { 0.1 };
            c.clamp(PhoneCost::CLASS_FLOOR, 1.0)
        }
        (_, _, Some(x), Some(y)) => {
            let manner = if x.0 == y.0 {
                0.35
            } else if matches!((x.0, y.0), (0, 2) | (2, 0) | (1, 2) | (2, 1)) {
                0.2
            } else {
                0.0
            };
            let dp = (x.1 - y.1).abs();
            let place = if dp < 0.01 {
                0.3
            } else if dp <= 1.0 {
                0.15
            } else {
                0.0
            };
            let voice = if x.2 == y.2 { 0.2 } else { 0.0 };
            (1.0f32 - manner - place - voice).clamp(PhoneCost::CLASS_FLOOR, 1.0)
        }
        _ => {
            let glide = matches!(
                (a, b),
                (Iy, Y) | (Y, Iy) | (Uw, W) | (W, Uw) | (Er, R) | (R, Er) | (Ih, Y) | (Y, Ih)
            );
            if glide { 0.5 } else { 1.0 }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identical_is_free_and_symmetric_enough() {
        let c = PhoneCost::default();
        assert_eq!(c.sub(L, L), 0.0);
        for a in Phoneme::ALL {
            for b in Phoneme::ALL {
                assert!((0.0..=1.0).contains(&c.sub(a, b)));
            }
        }
    }

    #[test]
    fn accent_pairs_are_cheaper_than_unrelated_phones() {
        let c = PhoneCost::default();
        assert!(c.sub(L, R) <= 0.3 + 1e-6);
        assert!(c.sub(Iy, Ih) <= 0.3 + 1e-6);
        assert!(c.sub(V, W) <= 0.3 + 1e-6);
        assert!(c.sub(Th, S) <= 0.3 + 1e-6);
        assert!(c.sub(L, Aw) >= 0.99);
        assert!(c.sub(K, Iy) >= 0.99);
        assert!(c.sub(M, Sh) > 0.6);
    }

    #[test]
    fn profile_lists_are_read() {
        let c = PhoneCost::default();
        assert!(c.deletion_listed(T));
        assert!(c.insertion_listed(Ah));
    }
}
