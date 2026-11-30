//! Host tests of the mobile core with [`FakeModel`] (fast, always run).

mod common;

use std::sync::Arc;

use clearspeak_domain::{Phoneme, ScoringResult};
use clearspeak_mobile_core::{CoreError, FakeModel, LocalModel, MobileCore, OfflineState, Verdict};
use common::*;

const THINK: &str = "6f1d3f0e-0000-4000-8000-000000000001";
const PAIR: &str = "6f1d3f0e-0000-4000-8000-000000000002";
const LEXWORD: &str = "6f1d3f0e-0000-4000-8000-000000000003";

fn tok(p: &str) -> Option<String> {
    Some(FakeModel::token(p.parse::<Phoneme>().unwrap()))
}

/// Blank, then each phone for two frames, then blank to the end of the clip,
/// so the phones are said once (a clip that repeats the item is off target
/// for the strict utterance check).
fn script(phones: &[&str]) -> Vec<Option<String>> {
    let mut s = vec![None, None];
    for p in phones {
        s.push(tok(p));
        s.push(tok(p));
    }
    s.resize(s.len().max(500), None);
    s
}

fn manual_items() -> Vec<serde_json::Value> {
    vec![
        serde_json::json!({
            "id": THINK, "content_id": "w-think-test", "type": "word", "text": "think",
            "phones": "TH IH1 NG K", "skills": ["phone:TH"], "primary_skill": "phone:TH",
            "level": "A1", "l1_tags": ["zh"],
        }),
        serde_json::json!({
            "id": PAIR, "content_id": "mp-think-sink-test", "type": "minimal_pair",
            "text": "think / sink", "phones": "TH IH1 NG K / S IH1 NG K",
            "skills": ["contrast:S-TH", "phone:TH", "phone:S"], "primary_skill": "contrast:S-TH",
            "level": "A2", "l1_tags": ["zh"],
        }),
        serde_json::json!({
            "id": LEXWORD, "content_id": "ph-test", "type": "phrase", "text": "the sink",
            "phones": "", "skills": ["phone:S"], "primary_skill": "phone:S",
            "level": "A2", "l1_tags": [],
        }),
    ]
}

struct Fixture {
    core: Arc<MobileCore>,
    dir: std::path::PathBuf,
    manifest: serde_json::Value,
}

fn fixture(model: Arc<dyn LocalModel>) -> Fixture {
    let mut items = manual_items();
    items.extend(bank_items("words.jsonl", 60));
    items.extend(bank_items("minimal_pairs.jsonl", 60));
    let dir = temp_dir("pack");
    // A good reference recording for THINK and a corrupt one for PAIR; none on disk for the third.
    let good = b"RIFF-reference-think".to_vec();
    let good_sha = sha256_hex(&good);
    std::fs::write(dir.join(&good_sha), &good).unwrap();
    let corrupt_sha = sha256_hex(b"expected bytes");
    std::fs::write(dir.join(&corrupt_sha), b"tampered bytes").unwrap();
    let missing_sha = sha256_hex(b"never downloaded");
    let first_bank_id = items[3]["id"].clone();
    let manifest = serde_json::json!({
        "pack_id": "7a0c1f00-0000-4000-8000-0000000000aa",
        "version": 3,
        "created_at": "2026-11-28T00:00:00Z",
        "expires_at": "2099-01-01T00:00:00Z",
        "items": items,
        "audio": [
            {"item_id": THINK, "accent": "us", "url": "https://x/a", "sha256": good_sha, "bytes": good.len()},
            {"item_id": PAIR, "accent": "us", "url": "https://x/b", "sha256": corrupt_sha, "bytes": 14},
            {"item_id": first_bank_id, "accent": "us", "url": "https://x/c", "sha256": missing_sha, "bytes": 16},
        ],
    });
    let mut cfg = config();
    cfg.lexicon_path = Some(
        content_dir()
            .join("bank/lexicon_subset.json")
            .display()
            .to_string(),
    );
    let core = MobileCore::with_model(cfg, model).expect("core");
    Fixture {
        core,
        dir,
        manifest,
    }
}

fn load(f: &Fixture) -> clearspeak_mobile_core::PackInfo {
    f.core
        .load_pack(f.manifest.to_string(), f.dir.display().to_string())
        .expect("load pack")
}

fn speech() -> Vec<u8> {
    pcm16(&tone(0.3, 1.0, 0.3))
}

#[test]
fn pack_load_checks_audio() {
    let f = fixture(FakeModel::shared(script(&["TH", "IH", "NG", "K"])));
    let info = load(&f);
    assert_eq!(info.pack_id, "7a0c1f00-0000-4000-8000-0000000000aa");
    assert_eq!(info.version, "3");
    assert_eq!(info.items, 123);
    assert_eq!(info.audio_ok, 1);
    assert_eq!(info.missing_audio.len(), 2);
    assert!(info.missing_audio.contains(&PAIR.to_owned()));
    assert!(!info.expired);

    let bad = f.core.load_pack("{\"pack_id\": 1}".into(), ".".into());
    assert!(matches!(bad, Err(CoreError::Pack { .. })), "{bad:?}");
    let mut unknown = f.manifest.clone();
    unknown["audio"][0]["item_id"] = "6f1d3f0e-0000-4000-8000-0000000000ff".into();
    let bad = f
        .core
        .load_pack(unknown.to_string(), f.dir.display().to_string());
    assert!(matches!(bad, Err(CoreError::Pack { .. })), "{bad:?}");
    let mut expired = f.manifest.clone();
    expired["expires_at"] = "2020-01-01T00:00:00Z".into();
    let info = f
        .core
        .load_pack(expired.to_string(), f.dir.display().to_string())
        .unwrap();
    assert!(info.expired);
}

#[test]
fn score_offline_first_pass() {
    let f = fixture(FakeModel::shared(script(&["TH", "IH", "NG", "K"])));
    assert!(matches!(
        f.core.score_offline(THINK.into(), speech()),
        Err(CoreError::Pack { .. })
    ));
    load(&f);
    let r = f.core.score_offline(THINK.into(), speech()).expect("score");
    assert!(r.first_pass);
    assert!(!r.too_short);
    assert_eq!(r.item_id, THINK);
    assert!(r.model_version.starts_with("fake+"), "{}", r.model_version);
    assert_eq!(r.model_version, f.core.model_version());
    assert_eq!(r.words.len(), 1);
    assert_eq!(r.words[0].text, "think");
    let expected: Vec<&str> = r.phones.iter().map(|p| p.expected.as_str()).collect();
    assert_eq!(expected, ["TH", "IH", "NG", "K"]);
    for p in &r.phones {
        assert!((0.0..=1.0).contains(&p.confidence));
        assert!(p.score_0_100 <= 100);
        assert!(p.start_ms <= p.end_ms);
        assert_eq!(p.word_index, 0);
    }
    assert!(r.overall_0_100 <= 100);
    uuid::Uuid::parse_str(&r.client_attempt_id).unwrap();
    assert_eq!(f.core.pending_local_results(), 1);

    // Minimal pair: per-word phones from the `/` halves.
    let f = fixture(FakeModel::shared(script(&[
        "TH", "IH", "NG", "K", "S", "IH", "NG", "K",
    ])));
    load(&f);
    let r = f.core.score_offline(PAIR.into(), speech()).expect("pair");
    assert_eq!(r.words.len(), 2);
    assert_eq!(r.phones.len(), 8);
    // Phrase without phones: the lexicon supplies them.
    let f = fixture(FakeModel::shared(script(&[
        "DH", "AH", "S", "IH", "NG", "K",
    ])));
    load(&f);
    let r = f
        .core
        .score_offline(LEXWORD.into(), speech())
        .expect("lexicon");
    assert_eq!(r.words.len(), 2);
    assert!(!r.phones.is_empty());
}

#[test]
fn matching_speech_beats_a_substitution() {
    let good = fixture(FakeModel::shared(script(&["TH", "IH", "NG", "K"])));
    let bad = fixture(FakeModel::shared(script(&["S", "IH", "NG", "K"])));
    load(&good);
    load(&bad);
    let g = good.core.score_offline(THINK.into(), speech()).unwrap();
    let b = bad.core.score_offline(THINK.into(), speech()).unwrap();
    assert!(
        g.phones[0].gop > b.phones[0].gop,
        "TH gop {} vs {}",
        g.phones[0].gop,
        b.phones[0].gop
    );
    assert!(g.phones[0].score_0_100 >= b.phones[0].score_0_100);
    assert_eq!(g.phones[0].verdict, Verdict::Correct);
    assert_ne!(b.phones[0].verdict, Verdict::Correct);
}

#[test]
fn audio_validation_matches_the_server_codes() {
    let f = fixture(FakeModel::shared(script(&["TH", "IH", "NG", "K"])));
    load(&f);
    let code = |pcm: Vec<u8>| match f.core.score_offline(THINK.into(), pcm) {
        Err(CoreError::Audio { code, .. }) => code,
        other => panic!("expected an audio error, got {other:?}"),
    };
    assert_eq!(code(vec![0u8; 3]), "audio_undecodable");
    let silent = code(pcm16(&vec![0.0; 16_000]));
    assert!(
        silent == "audio_silent" || silent == "audio_too_short",
        "{silent}"
    );
    assert_eq!(code(pcm16(&tone(0.1, 0.1, 0.3))), "audio_too_short");
    assert_eq!(code(pcm16(&tone(0.2, 1.0, 4.0))), "audio_clipped");
    assert_eq!(code(pcm16(&tone(1.0, 30.0, 0.3))), "audio_too_long");
    assert_eq!(code(pcm16(&vec![0.1; 16_000 * 70])), "payload_too_large");
    assert_eq!(f.core.pending_local_results(), 0);
}

#[test]
fn item_errors() {
    let f = fixture(FakeModel::shared(script(&["TH"])));
    load(&f);
    assert!(matches!(
        f.core.score_offline("not-a-uuid".into(), speech()),
        Err(CoreError::Json { .. })
    ));
    assert!(matches!(
        f.core
            .score_offline("6f1d3f0e-0000-4000-8000-0000000000ff".into(), speech()),
        Err(CoreError::Item { .. })
    ));
    // Without a lexicon, an item with no phones cannot be planned.
    let core = MobileCore::with_model(config(), FakeModel::shared(script(&["S"]))).unwrap();
    core.load_pack(f.manifest.to_string(), f.dir.display().to_string())
        .unwrap();
    assert!(matches!(
        core.score_offline(LEXWORD.into(), speech()),
        Err(CoreError::Item { .. })
    ));
}

#[test]
fn batch_entry_feedback_and_server_replacement() {
    let f = fixture(FakeModel::shared(script(&["S", "IH", "NG", "K"])));
    load(&f);
    let local = f.core.score_offline(THINK.into(), speech()).unwrap();

    // Interface 2 entry.
    let entry: serde_json::Value =
        serde_json::from_str(&f.core.batch_entry_json(local.clone()).unwrap()).unwrap();
    assert_eq!(entry["client_attempt_id"], local.client_attempt_id);
    assert_eq!(entry["item_id"], THINK);
    assert_eq!(entry["recorded_at"], local.recorded_at);
    let lr: ScoringResult = serde_json::from_value(entry["local_result"].clone()).unwrap();
    lr.validate().unwrap();
    assert_eq!(lr.overall_0_100, local.overall_0_100);
    assert_eq!(lr.words[0].phones.len(), 4);

    // Feedback from the server composer, in two UI languages.
    let tips = f
        .core
        .feedback(local.clone(), None, "en".into())
        .expect("feedback");
    assert!(!tips.is_empty());
    assert!(tips.iter().all(|t| !t.message.is_empty()));
    let zh = f
        .core
        .feedback(local.clone(), Some("ja".into()), "zh-Hans".into());
    assert!(zh.is_ok(), "{zh:?}");

    // Batch response links the server id.
    let server_id = "11111111-2222-4333-8444-555555555555";
    let n = f
        .core
        .record_batch_response(
            serde_json::json!([
                {"client_attempt_id": local.client_attempt_id, "attempt_id": server_id, "status": "queued"},
                {"client_attempt_id": "8f8f8f8f-0000-4000-8000-000000000000", "status": "rejected"},
            ])
            .to_string(),
        )
        .unwrap();
    assert_eq!(n, 1);
    assert!(f.core.record_batch_response("{}".into()).is_err());

    // Not scored yet: nothing replaced.
    let pending = f
        .core
        .apply_server_result(
            serde_json::json!({"id": server_id, "status": "queued", "result": null}).to_string(),
        )
        .unwrap();
    assert!(!pending.replaced && pending.result.is_none());
    assert_eq!(
        pending.client_attempt_id.as_deref(),
        Some(local.client_attempt_id.as_str())
    );

    // The server result: every phone correct.
    let mut server = lr.clone();
    server.attempt_id = server_id.parse().unwrap();
    server.model_version = "A.int8+mdd-gbdt-v2".into();
    for p in &mut server.words[0].phones {
        p.error = None;
        p.recognized = None;
        p.score_0_100 = 95;
    }
    server.words[0].score_0_100 = 95;
    server.overall_0_100 = 95;
    let wrong_before = local
        .phones
        .iter()
        .filter(|p| p.verdict != Verdict::Correct)
        .count() as u32;
    let applied = f
        .core
        .apply_server_result(
            serde_json::json!({
                "id": server_id, "item_id": THINK, "status": "scored",
                "created_at": "2026-11-28T10:00:00Z", "result": server,
            })
            .to_string(),
        )
        .unwrap();
    assert!(applied.replaced);
    assert_eq!(applied.attempt_id, server_id);
    assert_eq!(applied.changed_verdicts, wrong_before);
    let r = applied.result.unwrap();
    assert!(!r.first_pass);
    assert_eq!(r.client_attempt_id, local.client_attempt_id);
    assert_eq!(r.overall_0_100, 95);
    assert_eq!(r.model_version, "A.int8+mdd-gbdt-v2");
    assert!(r.phones.iter().all(|p| p.verdict == Verdict::Correct));
    assert_eq!(f.core.pending_local_results(), 0);

    // Applying it again finds nothing to replace.
    let again = f
        .core
        .apply_server_result(serde_json::json!({"id": server_id, "result": server}).to_string())
        .unwrap();
    assert!(!again.replaced);
    assert!(f.core.apply_server_result("not json".into()).is_err());
}

#[test]
fn apply_server_result_by_client_id_field() {
    let f = fixture(FakeModel::shared(script(&["TH", "IH", "NG", "K"])));
    load(&f);
    let local = f.core.score_offline(THINK.into(), speech()).unwrap();
    let entry: serde_json::Value =
        serde_json::from_str(&f.core.batch_entry_json(local.clone()).unwrap()).unwrap();
    let applied = f
        .core
        .apply_server_result(
            serde_json::json!({
                "id": "99999999-2222-4333-8444-555555555555",
                "client_attempt_id": local.client_attempt_id,
                "result": entry["local_result"],
            })
            .to_string(),
        )
        .unwrap();
    assert!(applied.replaced);
    assert_eq!(applied.changed_verdicts, 0);
    assert_eq!(applied.result.unwrap().item_id, THINK);
}

fn offline_state(session_json: Option<String>, now_ms: i64) -> OfflineState {
    OfflineState {
        learner_state_json: None,
        session_json,
        ui_lang: "en".into(),
        now_unix_ms: now_ms,
    }
}

#[test]
fn next_offline_item_runs_a_session() {
    let f = fixture(FakeModel::shared(script(&["TH", "IH", "NG", "K"])));
    assert!(matches!(
        f.core.next_offline_item(offline_state(None, 0)),
        Err(CoreError::Pack { .. })
    ));
    load(&f);
    let now = 1_795_000_000_000i64;
    let mut seen = Vec::new();
    let mut last_session = String::new();
    for i in 0..40 {
        let Some(c) = f
            .core
            .next_offline_item(offline_state(None, now + i * 30_000))
            .unwrap()
        else {
            break;
        };
        assert!(!c.text.is_empty() && !c.why.is_empty());
        assert!((0.0..=1.0).contains(&c.expected_success));
        if c.item_id == THINK {
            let p = c.reference_audio_path.as_deref().expect("cached reference");
            assert!(std::path::Path::new(p).exists());
        } else if c.item_id == PAIR {
            assert!(
                c.reference_audio_path.is_none(),
                "corrupt audio is not offered"
            );
        }
        // Answer it so the session advances.
        let _ = f.core.score_offline(c.item_id.clone(), speech());
        last_session = c.session_json.clone();
        seen.push(c.item_id);
    }
    assert!(!seen.is_empty());
    assert!(seen.len() < 40, "the session ends");
    let plan: serde_json::Value = serde_json::from_str(&last_session).unwrap();
    assert!(plan["steps"].as_array().is_some_and(|s| !s.is_empty()));

    // Resume from a saved session JSON in a fresh core.
    let core2 = MobileCore::with_model(config(), FakeModel::shared(script(&["TH"]))).unwrap();
    core2
        .load_pack(f.manifest.to_string(), f.dir.display().to_string())
        .unwrap();
    let mid: serde_json::Value = {
        let mut p = plan.clone();
        let steps = p["steps"].as_array_mut().unwrap();
        steps.truncate(1);
        p
    };
    let next = core2
        .next_offline_item(offline_state(Some(mid.to_string()), now + 60_000))
        .unwrap();
    assert!(next.is_some());
    assert!(
        core2
            .next_offline_item(offline_state(Some("nope".into()), now))
            .is_err()
    );
}

#[test]
fn new_pack_version_resets_the_session() {
    let f = fixture(FakeModel::shared(script(&["TH", "IH", "NG", "K"])));
    load(&f);
    let now = 1_795_000_000_000i64;
    let a = f
        .core
        .next_offline_item(offline_state(None, now))
        .unwrap()
        .unwrap();
    let sa: serde_json::Value = serde_json::from_str(&a.session_json).unwrap();
    // Same version: the session continues.
    load(&f);
    let b = f
        .core
        .next_offline_item(offline_state(None, now + 1000))
        .unwrap()
        .unwrap();
    let sb: serde_json::Value = serde_json::from_str(&b.session_json).unwrap();
    assert_eq!(sa["session_id"], sb["session_id"]);
    // New version: a new session.
    let mut m = f.manifest.clone();
    m["version"] = 4.into();
    f.core
        .load_pack(m.to_string(), f.dir.display().to_string())
        .unwrap();
    let c = f
        .core
        .next_offline_item(offline_state(None, now + 2000))
        .unwrap()
        .unwrap();
    let sc: serde_json::Value = serde_json::from_str(&c.session_json).unwrap();
    assert!(sa["session_id"].is_string());
    assert_ne!(sa["session_id"], sc["session_id"]);
}

#[test]
fn config_errors() {
    let mut cfg = config();
    cfg.content_dir = "/nonexistent/content".into();
    assert!(matches!(
        MobileCore::with_model(cfg, FakeModel::shared(vec![])),
        Err(CoreError::Config { .. })
    ));
    let mut cfg = config();
    cfg.lexicon_path = Some("/nonexistent/lexicon.dict".into());
    assert!(matches!(
        MobileCore::with_model(cfg, FakeModel::shared(vec![])),
        Err(CoreError::Config { .. })
    ));
    // `new` without a model path.
    assert!(matches!(
        MobileCore::new(config()),
        Err(CoreError::Config { .. })
    ));
    // The trained classifier loads.
    let mut cfg = config();
    cfg.mdd_model_path = Some(
        repo_root()
            .join("ml/mdd/model/mdd-gbdt-v2.json")
            .display()
            .to_string(),
    );
    let core = MobileCore::with_model(cfg, FakeModel::shared(vec![])).unwrap();
    assert!(
        core.model_version().contains("gbdt"),
        "{}",
        core.model_version()
    );
}
