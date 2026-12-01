use super::*;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};

use clearspeak_domain::{CoachFinding, PhoneError, SkillId, TipSeverity, Trend};
use uuid::Uuid;

fn finding(word: &str, exp: Phoneme, rec: Option<Phoneme>, skill: &str) -> CoachFinding {
    CoachFinding {
        skill_id: skill.parse::<SkillId>().unwrap(),
        word_index: 0,
        word: word.into(),
        phone_index: Some(0),
        expected: Some(exp),
        recognized: rec,
        error: Some(if rec.is_some() {
            PhoneError::Substitution
        } else {
            PhoneError::Deletion
        }),
        severity: TipSeverity::Major,
        template_tip: format!("In \"{word}\", the sound was off. Try it as in \"father\". [ɾ]"),
    }
}

fn request() -> CoachRequest {
    CoachRequest {
        attempt_id: Uuid::nil(),
        l1: Some("ja".into()),
        level: None,
        ui_lang: "en".into(),
        item_text: "think".into(),
        words: vec!["think".into()],
        overall_0_100: 62,
        findings: vec![CoachFinding {
            skill_id: "phone:TH".parse::<SkillId>().unwrap(),
            word_index: 0,
            word: "think".into(),
            phone_index: Some(0),
            expected: Some(Phoneme::Th),
            recognized: Some(Phoneme::S),
            error: Some(PhoneError::Substitution),
            severity: TipSeverity::Major,
            template_tip: "Put your tongue between your teeth.".into(),
        }],
        history: vec![],
        sounds: vec![],
    }
}

fn with_word(word: &str) -> CoachRequest {
    let mut r = request();
    r.item_text = word.into();
    r.words = vec![word.into()];
    r.findings[0].word = word.into();
    r
}

fn out(msg: &str, words: &[&str], ph: &[&str]) -> String {
    serde_json::json!({"message": msg, "words": words, "phonemes": ph}).to_string()
}

#[tokio::test]
async fn fake_provider_output_passes_guardrails() {
    let req = request();
    let out = FakeProvider::default()
        .complete(&build_prompt(&req, &CoachConfig::default()))
        .await
        .unwrap();
    validate_output(&req, &out.text).unwrap();
    let out = FakeProvider::grounded()
        .complete(&build_prompt(&req, &CoachConfig::default()))
        .await
        .unwrap();
    let v = validate_output(&req, &out.text).unwrap();
    assert_eq!(v.words, vec!["think"]);
    assert_eq!(v.phonemes, vec![Phoneme::Th]);
}

#[tokio::test]
async fn grounded_fake_writes_every_ui_language() {
    for ui in ["en", "zh", "zh-Hant", "ja", "ko", "vi", "hi"] {
        let mut req = request();
        req.ui_lang = ui.into();
        let out = FakeProvider::grounded()
            .complete(&build_prompt(&req, &CoachConfig::default()))
            .await
            .unwrap();
        validate_output(&req, &out.text).unwrap_or_else(|e| panic!("{ui}: {e}"));
    }
}

#[test]
fn ungrounded_output_is_rejected() {
    let raw = r#"{"message":"Try sink.","words":["sink"],"phonemes":[]}"#;
    assert!(validate_output(&request(), raw).is_err());
    let raw = r#"{"message":"Mind the R.","words":[],"phonemes":["R"]}"#;
    assert!(validate_output(&request(), raw).is_err());
}

#[test]
fn message_scan_catches_undeclared_mentions() {
    let r = request();
    let bad = [
        out("Say \"thank\" slowly.", &[], &[]), // quoted foreign word
        out("Try /ʃ/ here.", &[], &[]),         // IPA not in findings
        out("Your R was fine.", &[], &[]),      // bare ARPAbet
        out("Like in \"father\".", &[], &[]),   // template example word
        out("Use [ɸ] there.", &[], &[]),        // unknown phonetic span
        out("See https://x.y", &[], &[]),       // link
        out("Hi {name}", &[], &[]),             // placeholder
        out("「think」の音を練習しましょう。", &[], &[]), // wrong language for en
        out("", &[], &[]),
        out(&"a".repeat(601), &[], &[]),
        r#"{"message":"ok","words":[],"phonemes":[],"extra":1}"#.to_owned(),
        r#"{"message":"ok"}"#.to_owned(),
        out("ok", &[], &["XX"]),
    ];
    for b in &bad {
        assert!(validate_output(&r, b).is_err(), "accepted: {b}");
    }
    let good = [
        out(
            "In \"think\", /θ/ came out as /s/. Put your tongue between your teeth.",
            &["think"],
            &["TH", "S"],
        ),
        out(
            "Nice! Say “Think” with your tongue out: TH, not S.",
            &["Think"],
            &["θ"],
        ),
        "```json\n{\"message\":\"Good job.\",\"words\":[],\"phonemes\":[]}\n```".to_owned(),
    ];
    for g in &good {
        validate_output(&r, g).unwrap_or_else(|e| panic!("{g}: {e}"));
    }
}

#[test]
fn phonetic_strings_from_tips_are_grounded() {
    let mut r = request();
    r.findings = vec![finding("think", Phoneme::Th, Some(Phoneme::S), "phone:TH")];
    validate_output(&r, &out("It sounded like [ɾ].", &[], &[])).unwrap();
}

#[test]
fn non_latin_ui_rejects_stray_english() {
    let mut r = request();
    r.ui_lang = "ja".into();
    validate_output(
        &r,
        &out("\"think\" の /θ/ を練習しましょう。", &["think"], &["TH"]),
    )
    .unwrap();
    assert!(validate_output(&r, &out("\"think\" と sink を練習しましょう。", &[], &[])).is_err());
    r.ui_lang = "zh".into();
    validate_output(&r, &out("在 think 里注意 TH 音。", &[], &[])).unwrap();
    assert!(validate_output(&r, &out("注意 tongue 的位置。", &[], &[])).is_err());
    assert!(validate_output(&r, &out("Practice more.", &[], &[])).is_err());
}

#[test]
fn chunks_end_with_done() {
    let msg = CoachMessage {
        attempt_id: Uuid::nil(),
        text: "abcdef".into(),
        source: CoachSource::Llm,
    };
    let d = chunk_message(&msg, 4);
    assert_eq!(d.len(), 2);
    assert!(d[1].done && !d[0].done);
    assert_eq!(
        d.iter().map(|x| x.text_delta.as_str()).collect::<String>(),
        "abcdef"
    );
}

/// Counts calls; replies with a templated grounded message about `word`.
struct Counting {
    calls: AtomicU32,
    reply: Box<dyn Fn(&PromptInput) -> String + Send + Sync>,
}

#[async_trait::async_trait]
impl CoachProvider for Counting {
    fn name(&self) -> &'static str {
        "counting"
    }
    fn model(&self) -> &str {
        "m"
    }
    fn is_paid(&self) -> bool {
        false
    }
    async fn complete(&self, request: &LlmRequest) -> Result<LlmResponse, LlmError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let input = parse_user_message(&request.user).unwrap();
        Ok(LlmResponse {
            text: (self.reply)(&input),
            model: "m".into(),
            input_tokens: None,
            output_tokens: None,
        })
    }
}

fn counting(reply: impl Fn(&PromptInput) -> String + Send + Sync + 'static) -> Arc<Counting> {
    Arc::new(Counting {
        calls: AtomicU32::new(0),
        reply: Box::new(reply),
    })
}

#[tokio::test]
async fn cache_serves_same_pattern_with_new_words() {
    let p = counting(|i| {
        let w = &i.findings[0].word;
        let cap = format!("{}{}", w[..1].to_uppercase(), &w[1..]);
        out(&format!("\"{cap}\": keep /θ/ in \"{w}\"."), &[w], &["TH"])
    });
    let coach = Coach::new(Some(p.clone()), CoachConfig::default());
    let a = coach.coach_detailed(&with_word("think"), &[]).await;
    assert_eq!(a.message.source, CoachSource::Llm);
    let b = coach.coach_detailed(&with_word("three"), &[]).await;
    assert_eq!(b.message.source, CoachSource::Cache);
    assert_eq!(b.message.text, "\"Three\": keep /θ/ in \"three\".");
    assert_eq!(p.calls.load(Ordering::SeqCst), 1);
    assert_eq!(
        cache_key(&with_word("think")),
        cache_key(&with_word("three"))
    );
    // A different L1 is a different key.
    let mut other = with_word("three");
    other.l1 = Some("ko".into());
    assert_ne!(cache_key(&other), cache_key(&with_word("three")));
    assert_eq!(coach.coach(&other, &[]).await.source, CoachSource::Llm);
}

#[tokio::test]
async fn unquoted_words_are_not_cached() {
    let p = counting(|i| {
        let w = &i.findings[0].word;
        out(&format!("Work on {w} and /θ/."), &[w], &["TH"])
    });
    let coach = Coach::new(Some(p.clone()), CoachConfig::default());
    coach.coach(&with_word("think"), &[]).await;
    let b = coach.coach(&with_word("three"), &[]).await;
    assert_eq!(b.source, CoachSource::Llm);
    assert_eq!(b.text, "Work on three and /θ/.");
    assert_eq!(p.calls.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn trend_is_part_of_the_pattern() {
    let mut a = request();
    a.history = vec![CoachSkillHistory {
        skill_id: "phone:TH".parse().unwrap(),
        p_mastery: Some(0.4),
        attempts: 3,
        trend: Some(Trend::Improving),
    }];
    let mut b = a.clone();
    b.history[0].trend = Some(Trend::Declining);
    assert_ne!(cache_key(&a), cache_key(&b));
}

#[derive(Default)]
struct MapCache(Mutex<std::collections::HashMap<String, CachedCoach>>);

#[async_trait::async_trait]
impl PersistentCoachCache for MapCache {
    async fn get(&self, key: &str) -> Option<CachedCoach> {
        self.0.lock().unwrap().get(key).cloned()
    }
    async fn put(&self, key: &str, value: &CachedCoach) {
        self.0.lock().unwrap().insert(key.to_owned(), value.clone());
    }
}

#[tokio::test]
async fn persistent_cache_survives_a_new_coach() {
    let store = Arc::new(MapCache::default());
    let p = counting(|i| {
        out(
            &format!("Keep /θ/ in \"{}\".", i.findings[0].word),
            &[],
            &["TH"],
        )
    });
    let c1 =
        Coach::new(Some(p.clone()), CoachConfig::default()).with_persistent_cache(store.clone());
    c1.coach(&with_word("think"), &[]).await;
    let c2 =
        Coach::new(Some(p.clone()), CoachConfig::default()).with_persistent_cache(store.clone());
    let m = c2.coach(&with_word("both"), &[]).await;
    assert_eq!(m.source, CoachSource::Cache);
    assert_eq!(m.text, "Keep /θ/ in \"both\".");
    assert_eq!(p.calls.load(Ordering::SeqCst), 1);
    assert_eq!(c2.cached_entries(), 1);
}

#[tokio::test]
async fn bad_output_falls_back_to_template_and_retries() {
    let p = counting(|_| out("Say \"sink\".", &["sink"], &[]));
    let coach = Coach::new(Some(p.clone()), CoachConfig::default()).with_retries(1);
    let tips = [FeedbackTip {
        skill_id: "phone:TH".parse().unwrap(),
        word_index: Some(0),
        phone_index: Some(0),
        severity: TipSeverity::Major,
        message: "Template tip.".into(),
    }];
    let o = coach.coach_detailed(&request(), &tips).await;
    assert_eq!(o.message.source, CoachSource::Template);
    assert_eq!(
        o.message.text,
        "Not quite: your TH in \"think\" came out as S. Listen to the example, then try again. Template tip."
    );
    assert_eq!(o.attempts, 2);
    assert!(o.fallback_reason.unwrap().contains("sink"));
    // Without tips, the findings' template tips are used.
    let o = Coach::new(None, CoachConfig::default())
        .coach(&request(), &[])
        .await;
    assert_eq!(
        o.text,
        "Not quite: your TH in \"think\" came out as S. Listen to the example, then try again. Put your tongue between your teeth."
    );
}

struct Slow;

#[async_trait::async_trait]
impl CoachProvider for Slow {
    fn name(&self) -> &'static str {
        "slow"
    }
    fn model(&self) -> &str {
        "slow"
    }
    fn is_paid(&self) -> bool {
        false
    }
    async fn complete(&self, _r: &LlmRequest) -> Result<LlmResponse, LlmError> {
        tokio::time::sleep(Duration::from_secs(30)).await;
        Err(LlmError::Timeout)
    }
}

#[tokio::test]
async fn slow_provider_times_out_to_template() {
    let cfg = CoachConfig {
        timeout_ms: 50,
        ..CoachConfig::default()
    };
    let coach = Coach::new(Some(Arc::new(Slow)), cfg);
    let t = Instant::now();
    let o = coach.coach_detailed(&request(), &[]).await;
    assert!(t.elapsed() < Duration::from_secs(2));
    assert_eq!(o.message.source, CoachSource::Template);
    assert_eq!(o.fallback_reason.as_deref(), Some("provider timed out"));
}

#[tokio::test]
async fn stream_deltas_rebuild_the_message() {
    let coach = Coach::new(
        Some(Arc::new(FakeProvider::grounded())),
        CoachConfig::default(),
    );
    let (msg, deltas) = coach.coach_stream(&request(), &[]).await;
    assert_eq!(msg.source, CoachSource::Llm);
    assert!(deltas.last().unwrap().done);
    let joined: String = deltas.iter().map(|d| d.text_delta.as_str()).collect();
    assert_eq!(joined, msg.text);
}

#[test]
fn prompt_carries_no_ids_and_has_ipa() {
    let mut r = request();
    r.attempt_id = Uuid::from_u128(0x1234_5678_9abc);
    let p = build_prompt(&r, &CoachConfig::default());
    assert!(!p.user.contains(&r.attempt_id.to_string()));
    assert!(p.user.contains("/θ/"));
    assert!(p.user.contains("Japanese"));
    assert!(p.system.contains("Example 1 input"));
    let back = parse_user_message(&p.user).unwrap();
    assert_eq!(back.findings[0].word, "think");
}

#[test]
fn provider_from_env_choices() {
    // Env mutation is `unsafe` in edition 2024 and the crate forbids unsafe,
    // so this only checks the default (no LLM_PROVIDER exported): Ollama.
    if std::env::var(ENV_PROVIDER).is_err() {
        let p = provider_from_env().unwrap();
        assert_eq!(p.name(), "ollama");
        assert_eq!(p.model(), DEFAULT_OLLAMA_MODEL);
        assert!(!p.is_paid());
    }
}

#[test]
fn coach_request_from_scoring_result() {
    use clearspeak_domain::{AudioQuality, PhoneScore, WordScore};
    let ph = |e: Phoneme, r: Option<Phoneme>, err: Option<PhoneError>| PhoneScore {
        expected: e,
        recognized: r,
        start_ms: 0,
        end_ms: 10,
        gop: 0.0,
        score_0_100: 50,
        error: err,
        confidence: 0.9,
        level: None,
        p_accented: None,
        p_wrong: None,
    };
    let result = ScoringResult {
        attempt_id: Uuid::nil(),
        model_version: "t".into(),
        audio_quality: AudioQuality {
            snr_db: 30.0,
            clipped: false,
            too_short: false,
        },
        words: vec![WordScore {
            text: "think".into(),
            start_ms: 0,
            end_ms: 10,
            score_0_100: 50,
            stress: None,
            phones: vec![
                ph(
                    Phoneme::Th,
                    Some(Phoneme::S),
                    Some(PhoneError::Substitution),
                ),
                ph(Phoneme::Ih, Some(Phoneme::Ih), None),
            ],
        }],
        prosody: None,
        overall_0_100: 60,
        utterance_check: None,
        strictness: None,
    };
    let tips = vec![
        FeedbackTip {
            skill_id: "contrast:TH-S".parse().unwrap(),
            word_index: Some(0),
            phone_index: Some(0),
            severity: TipSeverity::Major,
            message: "tip".into(),
        },
        FeedbackTip {
            skill_id: "phone:IH".parse().unwrap(),
            word_index: None,
            phone_index: None,
            severity: TipSeverity::Info,
            message: "good".into(),
        },
    ];
    let hist = vec![CoachSkillHistory {
        skill_id: "phone:R".parse().unwrap(),
        p_mastery: None,
        attempts: 1,
        trend: None,
    }];
    let r = coach_request(&result, &tips, "think", Some("ja"), None, "en", &hist);
    assert_eq!(r.findings.len(), 1);
    assert_eq!(r.findings[0].expected, Some(Phoneme::Th));
    assert_eq!(r.findings[0].recognized, Some(Phoneme::S));
    assert!(r.history.is_empty());
    assert_eq!(r.words, vec!["think"]);
}

#[test]
fn vietnamese_and_ipa_tokens_are_not_english_words() {
    let mut r = request();
    r.ui_lang = "vi".into();
    validate_output(
        &r,
        &out(
            "Rất tốt. Trong \"think\", chú ý âm /θ/.",
            &["think"],
            &["TH"],
        ),
    )
    .unwrap();
    r.ui_lang = "ja".into();
    r.findings[0].expected = Some(Phoneme::Iy);
    validate_output(
        &r,
        &out(
            "\"think\" の /i/ の音に気をつけましょう。",
            &["think"],
            &["IY"],
        ),
    )
    .unwrap();
}

#[test]
fn tips_lose_their_example_words() {
    assert_eq!(
        prompt::clean_tip(
            "To say /i/ (as in \"see\"): raise your tongue. Like /s/ as in \"sun\", not \"ee\"."
        ),
        "To say /i/: raise your tongue. Like /s/, not \"ee\"."
    );
}

/// "lemon" with its L (onset) marked `close` and the other sounds `good`: the case the
/// judge found ('Nice, clear "lemon"' while the L chip said "almost").
fn lemon_close() -> CoachRequest {
    use clearspeak_domain::{CoachSound, SoundVerdict};
    let mut r = request();
    r.item_text = "lemon".into();
    r.words = vec!["lemon".into()];
    r.findings = vec![CoachFinding {
        skill_id: "phone:L@onset".parse::<SkillId>().unwrap(),
        word_index: 0,
        word: "lemon".into(),
        phone_index: Some(0),
        expected: Some(Phoneme::L),
        recognized: Some(Phoneme::L),
        error: Some(PhoneError::Distortion),
        severity: TipSeverity::Minor,
        template_tip: "In \"lemon\", the L sound was close, but not quite clear yet.".into(),
    }];
    let phones = [Phoneme::L, Phoneme::Eh, Phoneme::M, Phoneme::Ah, Phoneme::N];
    r.sounds = phones
        .iter()
        .enumerate()
        .map(|(i, p)| CoachSound {
            word_index: 0,
            word: "lemon".into(),
            phone_index: u32::try_from(i).unwrap(),
            phone: *p,
            verdict: if i == 0 {
                SoundVerdict::Close
            } else {
                SoundVerdict::Good
            },
        })
        .collect();
    r
}

#[test]
fn praise_of_an_almost_sound_is_blocked() {
    let r = lemon_close();
    for msg in [
        "Nice, clear \"lemon\". In \"lemon\", aim for L.",
        "Your L in \"lemon\" was clear.",
        "Good /l/ in \"lemon\"!",
        "Great job, that sounded perfect.",
        "Nice lemon. Keep the tongue tip up for L.",
    ] {
        let err = validate_output(&r, &out(msg, &["lemon"], &["L"])).unwrap_err();
        assert!(err.to_string().contains("praise"), "{msg}: {err}");
    }
    // The coach falls back to the verdict-led template.
    let t = template_message(&r, &[]);
    assert!(
        t.text
            .starts_with("Close! Your L in \"lemon\" was nearly there. Listen to the example, then try once more."),
        "{}",
        t.text
    );
    assert!(
        validate_output(&r, &out(&t.text, &["lemon"], &["L"])).is_ok(),
        "{}",
        t.text
    );
}

#[test]
fn real_praise_and_honest_feedback_pass() {
    let r = lemon_close();
    for msg in [
        // Effort praise is always fine.
        "Good effort! In \"lemon\", the L was close. Touch your tongue tip behind your top teeth.",
        "Nice try. The L in \"lemon\" is not quite clear yet.",
    ] {
        validate_output(&r, &out(msg, &["lemon"], &["L"])).unwrap_or_else(|e| panic!("{msg}: {e}"));
    }
    // Praise of a word whose sounds are all good, next to an honest note on the almost one.
    let mut two = lemon_close();
    two.item_text = "red lemon".into();
    two.words = vec!["red".into(), "lemon".into()];
    for s in &mut two.sounds {
        s.word_index = 1;
    }
    two.findings[0].word_index = 1;
    for (i, p) in [Phoneme::R, Phoneme::Eh, Phoneme::D].iter().enumerate() {
        two.sounds.push(clearspeak_domain::CoachSound {
            word_index: 0,
            word: "red".into(),
            phone_index: u32::try_from(i).unwrap(),
            phone: *p,
            verdict: clearspeak_domain::SoundVerdict::Good,
        });
    }
    let msg = "Nice, clear \"red\". In \"lemon\", the L was nearly there.";
    validate_output(&two, &out(msg, &["red", "lemon"], &["L"])).unwrap_or_else(|e| panic!("{e}"));
    // ...but praising "lemon" itself is still blocked there.
    let msg = "Clear \"red\" and clear \"lemon\".";
    assert!(validate_output(&two, &out(msg, &["red", "lemon"], &[])).is_err());
    // Every sound good: praise of the word passes.
    let mut good = lemon_close();
    good.findings.clear();
    for s in &mut good.sounds {
        s.verdict = clearspeak_domain::SoundVerdict::Good;
    }
    validate_output(
        &good,
        &out("Nice, clear \"lemon\". Great job.", &["lemon"], &[]),
    )
    .unwrap();
}

#[test]
fn template_follows_a_miss_and_drops_contradicting_tips() {
    let r = request(); // TH in "think" said as S, no sounds sent: the finding decides.
    let praise = FeedbackTip {
        skill_id: "phone:TH".parse().unwrap(),
        word_index: Some(0),
        phone_index: Some(0),
        severity: TipSeverity::Info,
        message: "Great job. That sounded clear and easy to understand.".into(),
    };
    let t = template_message(&r, std::slice::from_ref(&praise));
    assert_eq!(
        t.text,
        "Not quite: your TH in \"think\" came out as S. Listen to the example, then try again."
    );
    // Other UI languages keep the composer's tips.
    let mut ja = request();
    ja.ui_lang = "ja".into();
    let tip = FeedbackTip {
        message: "「think」の TH に注意しましょう。".into(),
        ..praise
    };
    assert_eq!(
        template_message(&ja, &[tip]).text,
        "「think」の TH に注意しましょう。"
    );
}

#[test]
fn prompt_carries_the_sound_verdicts() {
    let r = lemon_close();
    let input = crate::prompt::prompt_input(&r);
    assert_eq!(input.sound_verdicts.len(), 1);
    assert_eq!(input.sound_verdicts[0].word, "lemon");
    let v = serde_json::to_value(&input.sound_verdicts[0].sounds[0]).unwrap();
    assert_eq!(
        v,
        serde_json::json!({"arpabet": "L", "ipa": "/l/", "verdict": "close"})
    );
}
