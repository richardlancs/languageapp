//! Snapshot and property tests for the feedback composer.
//! Snapshots live in `tests/snapshots/` and are committed.

use std::collections::BTreeMap;
use std::collections::HashSet;
use std::path::PathBuf;

use clearspeak_domain::{
    AudioQuality, FeedbackTip, PhoneError, PhoneLevel, PhoneScore, Phoneme, ScoringResult, SkillId,
    TipSeverity, WordScore,
};
use clearspeak_engine::{FeedbackComposer, MAX_ERROR_TIPS};
use uuid::Uuid;

use Phoneme::*;

fn content_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../content")
}

fn composer() -> FeedbackComposer {
    FeedbackComposer::load(&content_dir()).expect("content loads")
}

/// A correct phone.
fn ok(e: Phoneme) -> PhoneScore {
    ph(e, Some(e), None, 0.95, 92)
}

fn ph(
    e: Phoneme,
    r: Option<Phoneme>,
    error: Option<PhoneError>,
    confidence: f32,
    score: u8,
) -> PhoneScore {
    PhoneScore {
        expected: e,
        recognized: r,
        start_ms: 0,
        end_ms: 80,
        gop: -1.0,
        score_0_100: score,
        error,
        confidence,
        level: None,
        p_accented: None,
        p_wrong: None,
    }
}

fn sub(e: Phoneme, r: Phoneme) -> PhoneScore {
    ph(e, Some(r), Some(PhoneError::Substitution), 0.9, 30)
}

fn del(e: Phoneme) -> PhoneScore {
    ph(e, None, Some(PhoneError::Deletion), 0.9, 10)
}

fn ins(e: Phoneme, extra: Phoneme) -> PhoneScore {
    ph(e, Some(extra), Some(PhoneError::Insertion), 0.9, 35)
}

fn dis(e: Phoneme) -> PhoneScore {
    ph(e, Some(e), Some(PhoneError::Distortion), 0.9, 45)
}

fn word(text: &str, phones: Vec<PhoneScore>) -> WordScore {
    WordScore {
        text: text.to_owned(),
        start_ms: 0,
        end_ms: 400,
        score_0_100: 60,
        stress: None,
        phones,
    }
}

fn result(words: Vec<WordScore>, overall: u8) -> ScoringResult {
    ScoringResult {
        attempt_id: Uuid::nil(),
        model_version: "test".to_owned(),
        audio_quality: AudioQuality {
            snr_db: 30.0,
            clipped: false,
            too_short: false,
        },
        words,
        prosody: None,
        overall_0_100: overall,
        utterance_check: None,
        strictness: None,
    }
}

fn think() -> WordScore {
    word("think", vec![sub(Th, S), ok(Ih), ok(Ng), ok(K)])
}

fn right() -> WordScore {
    word("right", vec![sub(R, L), ok(Ay), ok(T)])
}

#[test]
fn error_type_substitution() {
    let tips = composer().compose(&result(vec![think()], 55), None, "en");
    insta::assert_yaml_snapshot!(tips);
}

#[test]
fn error_type_deletion() {
    let w = word("light", vec![ok(L), ok(Ay), del(T)]);
    let tips = composer().compose(&result(vec![w], 60), None, "en");
    insta::assert_yaml_snapshot!(tips);
}

#[test]
fn error_type_insertion() {
    let w = word("street", vec![ins(S, Ah), ok(T), ok(R), ok(Iy), ok(T)]);
    let tips = composer().compose(&result(vec![w], 60), None, "en");
    insta::assert_yaml_snapshot!(tips);
}

#[test]
fn error_type_distortion() {
    let w = word("bird", vec![ok(B), dis(Er), ok(D)]);
    let tips = composer().compose(&result(vec![w], 70), None, "en");
    insta::assert_yaml_snapshot!(tips);
}

#[test]
fn vowel_substitution_uses_vowel_features() {
    let w = word("sheep", vec![ok(Sh), sub(Iy, Ih), ok(P)]);
    let tips = composer().compose(&result(vec![w], 70), None, "en");
    insta::assert_yaml_snapshot!(tips);
}

fn l1_scenarios() -> BTreeMap<&'static str, ScoringResult> {
    let a = result(
        vec![
            right(),
            think(),
            word("very", vec![sub(V, B), ok(Eh), ok(R), ok(Iy)]),
            word("sheep", vec![ok(Sh), sub(Iy, Ih), ok(P)]),
        ],
        50,
    );
    let b = result(
        vec![
            word("books", vec![ok(B), ok(Uh), ok(K), del(S)]),
            word("next", vec![ok(N), ok(Eh), ok(K), del(T)]),
            word("street", vec![ins(S, Uh), ok(T), ok(R), ok(Iy), ok(T)]),
            word("bird", vec![ok(B), dis(Er), ok(D)]),
            word("feel", vec![ok(F), ok(Iy), del(L)]),
            word("book", vec![ok(B), ok(Uh), ins(K, Uh)]),
        ],
        50,
    );
    BTreeMap::from([
        ("a_substitutions", a),
        ("b_deletion_insertion_distortion", b),
    ])
}

fn l1_snapshot(code: Option<&str>) -> BTreeMap<&'static str, Vec<FeedbackTip>> {
    let c = composer();
    l1_scenarios()
        .into_iter()
        .map(|(k, r)| (k, c.compose(&r, code, "en")))
        .collect()
}

macro_rules! l1_test {
    ($name:ident, $code:expr) => {
        #[test]
        fn $name() {
            insta::assert_yaml_snapshot!(l1_snapshot($code));
        }
    };
}

l1_test!(l1_none, None);
l1_test!(l1_zh, Some("zh"));
l1_test!(l1_yue, Some("yue"));
l1_test!(l1_ja, Some("ja"));
l1_test!(l1_ko, Some("ko"));
l1_test!(l1_vi, Some("vi"));
l1_test!(l1_hi, Some("hi"));

#[test]
fn l1_tips_use_skills_from_skills_yaml() {
    let skills = skill_set();
    let c = composer();
    for code in c.l1_codes() {
        for (_, r) in l1_scenarios() {
            for t in c.compose(&r, Some(code), "en") {
                assert!(
                    skills.contains(&t.skill_id.to_string()),
                    "{code}: {}",
                    t.skill_id
                );
            }
        }
    }
}

#[test]
fn l1_profile_sets_contrast_skill() {
    let tips = composer().compose(&result(vec![right()], 60), Some("ja"), "en");
    assert_eq!(tips[0].skill_id.to_string(), "contrast:L-R");
    let tips = composer().compose(&result(vec![right()], 60), None, "en");
    assert_eq!(tips[0].skill_id.to_string(), "phone:R");
}

#[test]
fn low_confidence_is_suppressed() {
    let mut s = sub(Th, S);
    s.confidence = 0.49;
    let mut d = del(T);
    d.confidence = f32::NAN;
    let w = word("think", vec![s, ok(Ih), d]);
    let tips = composer().compose(&result(vec![w], 90), Some("ja"), "en");
    assert!(
        tips.iter().all(|t| t.severity == TipSeverity::Info),
        "{tips:?}"
    );
    insta::assert_yaml_snapshot!(tips);
}

#[test]
fn low_confidence_and_weak_overall_asks_to_retry() {
    let mut s = sub(Th, S);
    s.confidence = 0.2;
    let tips = composer().compose(&result(vec![word("think", vec![s])], 40), None, "en");
    insta::assert_yaml_snapshot!(tips);
}

/// FIX-007: a mid score with every sound judged and nothing wrong must never say "could not hear".
#[test]
fn judged_take_without_errors_never_says_could_not_hear() {
    let words = vec![word("think", vec![ok(Th), ok(Ih), ok(Ng), ok(K)])];
    for overall in [58u8, 79] {
        let tips = composer().compose(&result(words.clone(), overall), None, "en");
        assert_eq!(tips.len(), 1, "{tips:?}");
        assert!(!tips[0].message.contains("could not hear"), "{tips:?}");
        assert!(tips[0].message.starts_with("No single sound"), "{tips:?}");
        assert_eq!(tips[0].severity, TipSeverity::Info);
    }
}

/// The same take in every other UI language is localised, not English.
#[test]
fn keep_going_tip_is_translated() {
    let words = vec![word("think", vec![ok(Th), ok(Ih), ok(Ng), ok(K)])];
    let en = composer().compose(&result(words.clone(), 60), None, "en")[0]
        .message
        .clone();
    for lang in ["ja", "ko", "zh-Hans", "zh-Hant", "vi", "hi"] {
        let m = composer().compose(&result(words.clone(), 60), None, lang)[0]
            .message
            .clone();
        assert_ne!(m, en, "{lang} fell back to English");
    }
}

#[test]
fn repeated_errors_of_one_skill_merge() {
    let words = vec![
        word("light", vec![ok(L), ok(Ay), del(T)]),
        word("sat", vec![ok(S), ok(Ae), del(T)]),
        word("kept", vec![ok(K), ok(Eh), ok(P), del(T)]),
    ];
    let tips = composer().compose(&result(words, 40), Some("zh"), "en");
    assert_eq!(tips.len(), 2, "{tips:?}");
    insta::assert_yaml_snapshot!(tips);
}

#[test]
fn list_is_capped_and_ranked() {
    let words = vec![
        word("bad", vec![ok(B), sub(Ae, Eh), ok(D)]),
        right(),
        think(),
        word("very", vec![sub(V, B), ok(Eh), ok(R), ok(Iy)]),
        word("zoo", vec![sub(Z, S), ok(Uw)]),
        word("light", vec![ok(L), ok(Ay), del(T)]),
    ];
    let tips = composer().compose(&result(words, 30), None, "en");
    assert_eq!(tips.len(), MAX_ERROR_TIPS);
    assert!(tips.windows(2).all(|w| w[0].severity >= w[1].severity));
    insta::assert_yaml_snapshot!(tips);
}

#[test]
fn perfect_attempt_gets_one_positive_tip() {
    let w = word("think", vec![ok(Th), ok(Ih), ok(Ng), ok(K)]);
    let tips = composer().compose(&result(vec![w], 97), Some("ja"), "en");
    assert_eq!(tips.len(), 1);
    assert_eq!(tips[0].severity, TipSeverity::Info);
    insta::assert_yaml_snapshot!(tips);
}

#[test]
fn good_attempt_with_minor_error_gets_both() {
    let w = word("cup", vec![ok(K), dis(Ah), ok(P)]);
    let tips = composer().compose(&result(vec![w], 88), None, "en");
    assert_eq!(tips.len(), 2);
    assert_eq!(tips[0].severity, TipSeverity::Minor);
    assert_eq!(tips[1].severity, TipSeverity::Info);
}

#[test]
fn too_short_audio_gets_no_tips() {
    let mut r = result(vec![think()], 10);
    r.audio_quality.too_short = true;
    assert!(composer().compose(&r, None, "en").is_empty());
}

#[test]
fn unknown_ui_lang_and_l1_fall_back() {
    let c = composer();
    let r = result(vec![right(), think()], 50);
    assert_eq!(c.compose(&r, None, "en"), c.compose(&r, None, "fr"));
    assert_eq!(
        c.compose(&r, None, "en"),
        c.compose(&r, Some("xx"), "en-GB")
    );
    assert_eq!(
        c.compose(&r, Some("ZH-cn"), "en"),
        c.compose(&r, Some("zh"), "en")
    );
}

#[test]
fn every_phone_has_templates_for_every_error_type() {
    let c = composer();
    assert_eq!(Phoneme::ALL.len(), 39);
    for e in Phoneme::ALL {
        // A different phone of the same class to substitute.
        let other = Phoneme::ALL
            .iter()
            .copied()
            .find(|p| *p != e && p.is_vowel() == e.is_vowel())
            .expect("another phone");
        let cases = [
            ("substitution", sub(e, other)),
            ("deletion", del(e)),
            ("insertion", ins(e, other)),
            ("distortion", dis(e)),
        ];
        for (name, p) in cases {
            let w = word("test", vec![ok(B), p, ok(D)]);
            for l1 in std::iter::once(None).chain(c.l1_codes().into_iter().map(Some)) {
                let tips = c.compose(&result(vec![w.clone()], 40), l1, "en");
                let tip = &tips[0];
                assert!(tip.message.len() > 40, "{e} {name}: {}", tip.message);
                assert!(
                    !tip.message.contains('{') && !tip.message.contains('}'),
                    "{e} {name}: {}",
                    tip.message
                );
            }
        }
    }
}

#[test]
fn missing_template_key_fails_load() {
    let dir = std::env::temp_dir().join(format!("engine-content-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("feedback")).unwrap();
    std::fs::create_dir_all(dir.join("l1_profiles")).unwrap();
    for f in ["skills.yaml", "phonemes.json"] {
        std::fs::copy(content_dir().join(f), dir.join(f)).unwrap();
    }
    std::fs::write(
        dir.join("feedback/en.yaml"),
        "lang: en\nstrings:\n  error:\n    deletion: x\n",
    )
    .unwrap();
    let err = FeedbackComposer::load(&dir).unwrap_err().to_string();
    assert!(err.contains("missing keys"), "{err}");
    std::fs::remove_dir_all(&dir).ok();
}

fn skill_set() -> HashSet<String> {
    let text = std::fs::read_to_string(content_dir().join("skills.yaml")).unwrap();
    let v: serde_yaml::Value = serde_yaml::from_str(&text).unwrap();
    v["skills"]
        .as_sequence()
        .unwrap()
        .iter()
        .map(|s| s["id"].as_str().unwrap().to_owned())
        .collect()
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        usize::try_from(self.next() % n as u64).unwrap()
    }
    fn phone(&mut self) -> Phoneme {
        Phoneme::ALL[self.below(39)]
    }
}

fn random_result(rng: &mut Rng) -> ScoringResult {
    let words = (0..rng.below(8))
        .map(|_| {
            let phones = (0..rng.below(9))
                .map(|_| {
                    let error = match rng.below(5) {
                        0 => None,
                        1 => Some(PhoneError::Substitution),
                        2 => Some(PhoneError::Deletion),
                        3 => Some(PhoneError::Insertion),
                        _ => Some(PhoneError::Distortion),
                    };
                    let recognized = match rng.below(3) {
                        0 => None,
                        1 => Some(rng.phone()),
                        _ => None,
                    };
                    let e = rng.phone();
                    ph(
                        e,
                        recognized.or(if rng.below(2) == 0 { Some(e) } else { None }),
                        error,
                        match rng.below(6) {
                            0 => 0.0,
                            1 => 1.0,
                            2 => f32::NAN,
                            _ => (rng.below(1001) as f32) / 1000.0,
                        },
                        u8::try_from(rng.below(101)).unwrap(),
                    )
                })
                .collect();
            word(["think", "", "a{b}c", "naïve ☃"][rng.below(4)], phones)
        })
        .collect();
    let mut r = result(words, u8::try_from(rng.below(101)).unwrap());
    r.audio_quality.too_short = rng.below(10) == 0;
    r
}

#[test]
fn compose_never_panics_on_random_results() {
    let c = composer();
    let skills = skill_set();
    let mut codes: Vec<Option<&str>> = vec![None, Some("xx"), Some("")];
    codes.extend(c.l1_codes().into_iter().map(Some));
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    for _ in 0..3000 {
        let r = random_result(&mut rng);
        for code in &codes {
            for lang in ["en", "zh-CN", ""] {
                let tips = c.compose(&r, *code, lang);
                let errors = tips
                    .iter()
                    .filter(|t| t.severity != TipSeverity::Info)
                    .count();
                assert!(errors <= MAX_ERROR_TIPS);
                assert!(tips.len() <= MAX_ERROR_TIPS + 1);
                let mut seen = HashSet::new();
                for t in &tips {
                    assert!(!t.message.is_empty());
                    assert!(skills.contains(&t.skill_id.to_string()), "{}", t.skill_id);
                    if t.severity != TipSeverity::Info {
                        assert!(seen.insert(t.skill_id.clone()), "duplicate {}", t.skill_id);
                        let w = usize::try_from(t.word_index.unwrap()).unwrap();
                        let p = usize::try_from(t.phone_index.unwrap()).unwrap();
                        assert!(p < r.words[w].phones.len());
                    }
                }
            }
        }
    }
}

#[test]
fn skill_id_roundtrip_in_tips() {
    let tips = composer().compose(&result(vec![right()], 60), Some("ja"), "en");
    let json = serde_json::to_string(&tips).unwrap();
    let back: Vec<FeedbackTip> = serde_json::from_str(&json).unwrap();
    assert_eq!(back, tips);
    let _: SkillId = tips[0].skill_id.clone();
}

#[test]
fn compose_is_fast() {
    let c = composer();
    let words: Vec<WordScore> = (0..30)
        .map(|i| if i % 2 == 0 { right() } else { think() })
        .collect();
    let r = result(words, 50);
    let start = std::time::Instant::now();
    for _ in 0..20 {
        let _ = c.compose(&r, Some("ja"), "en");
    }
    let per_call = start.elapsed() / 20;
    assert!(per_call.as_millis() < 5, "{per_call:?} per call");
}

fn lvl(e: Phoneme, level: PhoneLevel) -> PhoneScore {
    let mut p = ph(e, Some(e), None, 0.9, 60);
    p.level = Some(level);
    p
}

#[test]
fn accented_phone_gets_a_close_tip_not_praise() {
    let w = word(
        "think",
        vec![lvl(Th, PhoneLevel::Accented), ok(Ih), ok(Ng), ok(K)],
    );
    let tips = composer().compose(&result(vec![w], 90), None, "en");
    let msgs: Vec<&str> = tips.iter().map(|t| t.message.as_str()).collect();
    assert!(
        msgs[0].contains("close") && msgs[0].contains("accented"),
        "{msgs:?}"
    );
    assert!(msgs[0].contains("To say"), "{msgs:?}");
    // The closing tip is the "close" one, not "Great job" / "Nice work".
    let last = tips.last().unwrap();
    assert_eq!(last.severity, TipSeverity::Info);
    assert!(last.message.contains("close"), "{msgs:?}");
    assert!(
        !msgs
            .iter()
            .any(|m| m.contains("Great job") || m.contains("Nice work"))
    );
}

#[test]
fn accented_phone_is_never_the_positive_skill_and_wrong_ranks_first() {
    let w = word(
        "think",
        vec![
            lvl(Th, PhoneLevel::Accented),
            ok(Ih),
            lvl(Ng, PhoneLevel::Native),
            sub(K, T),
        ],
    );
    let tips = composer().compose(&result(vec![w], 90), None, "en");
    assert!(
        tips[0].message.contains("In \"think\", you said"),
        "{:?}",
        tips[0].message
    );
    for t in tips.iter().filter(|t| t.severity == TipSeverity::Info) {
        assert_ne!(
            t.skill_id,
            SkillId::Phone {
                phone: Th,
                context: None
            }
        );
    }
}

#[test]
fn unjudged_and_native_levels_give_no_tip() {
    let w = word(
        "think",
        vec![
            lvl(Th, PhoneLevel::Unjudged),
            lvl(Ih, PhoneLevel::Native),
            ok(Ng),
            ok(K),
        ],
    );
    let tips = composer().compose(&result(vec![w], 90), None, "en");
    assert_eq!(tips.len(), 1);
    assert_eq!(tips[0].severity, TipSeverity::Info);
}
