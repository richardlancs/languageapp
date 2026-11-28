//! In-process implementations of the [`crate::ports`] traits.
//!
//! Used by tests, and by the gateway in local dev until the real crates land
//! (`clearspeak-audio`, `clearspeak-blobstore`, `clearspeak-engine`).

use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use bytes::Bytes;
use clearspeak_domain::{
    AudioQuality, FeedbackTip, PhoneError, PhoneScore, Phoneme, ScoringResult, SkillId,
    TipSeverity, WordScore,
};
use time::OffsetDateTime;
use tokio::sync::broadcast;
use uuid::Uuid;

use crate::error::ErrorCode;
use crate::ports::{
    AttemptNotifier, AttemptUpdate, AudioNormaliser, AudioRejection, BlobError, BlobStore,
    FeedbackComposer, NormalisedAudio, PresignedPut, ScoreInput, Scorer, ScoringFailure,
};

/// Accepts any non-empty upload as already-normalised PCM16. Uploads starting
/// with `SILENT` are rejected as `audio_silent` (to exercise the failure path).
#[derive(Debug, Default, Clone, Copy)]
pub struct PassthroughAudio;

impl AudioNormaliser for PassthroughAudio {
    fn normalise(
        &self,
        bytes: &[u8],
        _content_type: &str,
    ) -> Result<NormalisedAudio, AudioRejection> {
        if bytes.is_empty() {
            return Err(AudioRejection {
                code: ErrorCode::AudioUndecodable,
                detail: "Empty upload.".into(),
            });
        }
        if bytes.starts_with(b"SILENT") {
            return Err(AudioRejection {
                code: ErrorCode::AudioSilent,
                detail: ErrorCode::AudioSilent.learner_detail().into(),
            });
        }
        let duration_ms = u32::try_from(bytes.len() / 32).unwrap_or(u32::MAX).max(1);
        Ok(NormalisedAudio {
            duration_ms,
            wav: bytes.to_vec(),
            pcm16: bytes.to_vec(),
        })
    }
}

#[derive(Debug, Clone)]
struct PendingPut {
    key: String,
    content_type: String,
    max_bytes: u64,
    expires_at: OffsetDateTime,
}

/// An in-memory blob store. Presigned PUT URLs point at
/// `{public_base}/_dev/blobs/{token}`, which the gateway serves in dev mode
/// via [`MemoryBlobStore::accept_presigned_put`].
#[derive(Debug, Default)]
pub struct MemoryBlobStore {
    public_base: String,
    objects: Mutex<HashMap<String, (Bytes, String)>>,
    pending: Mutex<HashMap<String, PendingPut>>,
    deletes: AtomicU64,
}

impl MemoryBlobStore {
    /// A store whose presigned URLs start with `public_base` (for example `http://127.0.0.1:8080`).
    pub fn new(public_base: impl Into<String>) -> Self {
        MemoryBlobStore {
            public_base: public_base.into().trim_end_matches('/').to_owned(),
            ..Default::default()
        }
    }

    /// Complete a presigned PUT. `Err` carries an HTTP status for the dev route.
    pub fn accept_presigned_put(
        &self,
        token: &str,
        content_type: &str,
        bytes: Bytes,
    ) -> Result<(), u16> {
        let p = self
            .pending
            .lock()
            .map_err(|_| 500u16)?
            .get(token)
            .cloned()
            .ok_or(403u16)?;
        if p.expires_at < OffsetDateTime::now_utc() {
            return Err(403);
        }
        if !content_type.eq_ignore_ascii_case(&p.content_type) {
            return Err(403);
        }
        if bytes.len() as u64 > p.max_bytes {
            return Err(413);
        }
        self.objects
            .lock()
            .map_err(|_| 500u16)?
            .insert(p.key, (bytes, p.content_type));
        Ok(())
    }

    /// Whether an object exists.
    pub fn contains(&self, key: &str) -> bool {
        self.objects
            .lock()
            .map(|o| o.contains_key(key))
            .unwrap_or(false)
    }

    /// Number of stored objects.
    pub fn len(&self) -> usize {
        self.objects.lock().map(|o| o.len()).unwrap_or(0)
    }

    /// Whether the store is empty.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Number of delete calls.
    pub fn delete_calls(&self) -> u64 {
        self.deletes.load(Ordering::Relaxed)
    }
}

fn poisoned<T>(_: T) -> BlobError {
    BlobError("poisoned lock".into())
}

#[async_trait::async_trait]
impl BlobStore for MemoryBlobStore {
    async fn put(&self, key: &str, bytes: Bytes, content_type: &str) -> Result<(), BlobError> {
        self.objects
            .lock()
            .map_err(poisoned)?
            .insert(key.to_owned(), (bytes, content_type.to_owned()));
        Ok(())
    }

    async fn get(&self, key: &str) -> Result<Option<Bytes>, BlobError> {
        Ok(self
            .objects
            .lock()
            .map_err(poisoned)?
            .get(key)
            .map(|(b, _)| b.clone()))
    }

    async fn head(&self, key: &str) -> Result<Option<u64>, BlobError> {
        Ok(self
            .objects
            .lock()
            .map_err(poisoned)?
            .get(key)
            .map(|(b, _)| b.len() as u64))
    }

    async fn presign_put(
        &self,
        key: &str,
        content_type: &str,
        max_bytes: u64,
        ttl: Duration,
    ) -> Result<PresignedPut, BlobError> {
        let token = crate::security::random_token().map_err(|e| BlobError(e.to_string()))?;
        let expires_at = OffsetDateTime::now_utc() + ttl;
        self.pending.lock().map_err(poisoned)?.insert(
            token.clone(),
            PendingPut {
                key: key.to_owned(),
                content_type: content_type.to_owned(),
                max_bytes,
                expires_at,
            },
        );
        let mut headers = BTreeMap::new();
        headers.insert("Content-Type".to_owned(), content_type.to_owned());
        Ok(PresignedPut {
            url: format!("{}/_dev/blobs/{token}", self.public_base),
            headers,
            expires_at,
        })
    }

    async fn presign_get(&self, key: &str, _ttl: Duration) -> Result<String, BlobError> {
        Ok(format!("{}/_dev/blobs/get/{key}", self.public_base))
    }

    async fn delete(&self, key: &str) -> Result<(), BlobError> {
        self.deletes.fetch_add(1, Ordering::Relaxed);
        self.objects.lock().map_err(poisoned)?.remove(key);
        Ok(())
    }
}

/// How [`FakeScorer`] behaves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FakeScorerMode {
    /// Return a plausible result.
    Ok,
    /// Fail as unavailable.
    Unavailable,
    /// Sleep past any deadline.
    Hang,
}

/// A scorer that returns one word per token of the item text, each with a
/// substituted first phone, after an optional delay.
#[derive(Debug)]
pub struct FakeScorer {
    mode: Mutex<FakeScorerMode>,
    delay: Duration,
    calls: AtomicU64,
}

impl FakeScorer {
    /// A scorer in `mode` that waits `delay` before answering.
    pub fn new(mode: FakeScorerMode, delay: Duration) -> Self {
        FakeScorer {
            mode: Mutex::new(mode),
            delay,
            calls: AtomicU64::new(0),
        }
    }

    /// Change behaviour.
    pub fn set_mode(&self, mode: FakeScorerMode) {
        if let Ok(mut m) = self.mode.lock() {
            *m = mode;
        }
    }

    /// Calls so far.
    pub fn calls(&self) -> u64 {
        self.calls.load(Ordering::Relaxed)
    }
}

/// A deterministic result for `attempt_id` and `text` (used by fake scorers).
pub fn sample_result(attempt_id: Uuid, text: &str) -> ScoringResult {
    let words = text
        .split_whitespace()
        .filter(|w| *w != "/")
        .enumerate()
        .map(|(i, w)| {
            let start = u32::try_from(i).unwrap_or(0) * 400;
            WordScore {
                text: w.to_owned(),
                start_ms: start,
                end_ms: start + 400,
                score_0_100: 62,
                stress: None,
                phones: vec![
                    PhoneScore {
                        expected: Phoneme::Th,
                        recognized: Some(Phoneme::S),
                        start_ms: start,
                        end_ms: start + 200,
                        gop: -3.25,
                        score_0_100: 18,
                        error: Some(PhoneError::Substitution),
                        confidence: 0.88,
                    },
                    PhoneScore {
                        expected: Phoneme::Ih,
                        recognized: Some(Phoneme::Ih),
                        start_ms: start + 200,
                        end_ms: start + 400,
                        gop: -0.5,
                        score_0_100: 91,
                        error: None,
                        confidence: 0.75,
                    },
                ],
            }
        })
        .collect();
    ScoringResult {
        attempt_id,
        model_version: "fake-scorer-0".into(),
        audio_quality: AudioQuality {
            snr_db: 24.5,
            clipped: false,
            too_short: false,
        },
        words,
        prosody: None,
        overall_0_100: 62,
    }
}

#[async_trait::async_trait]
impl Scorer for FakeScorer {
    async fn score(&self, input: ScoreInput) -> Result<ScoringResult, ScoringFailure> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        let mode = self.mode.lock().map(|m| *m).unwrap_or(FakeScorerMode::Ok);
        if !self.delay.is_zero() {
            tokio::time::sleep(self.delay).await;
        }
        match mode {
            FakeScorerMode::Ok => Ok(sample_result(input.attempt_id, &input.target_text)),
            FakeScorerMode::Unavailable => Err(ScoringFailure::Unavailable("fake".into())),
            FakeScorerMode::Hang => {
                tokio::time::sleep(Duration::from_secs(3600)).await;
                Err(ScoringFailure::Timeout)
            }
        }
    }
}

/// A minimal rule-based composer: one tip per confident error, at most three.
/// Stand-in for `clearspeak_engine::FeedbackComposer` until P1-ENG-1 lands.
#[derive(Debug, Default, Clone, Copy)]
pub struct RuleFeedback;

impl FeedbackComposer for RuleFeedback {
    fn compose(
        &self,
        result: &ScoringResult,
        _l1: Option<&str>,
        _ui_lang: &str,
    ) -> Vec<FeedbackTip> {
        let mut tips = Vec::new();
        for (wi, w) in result.words.iter().enumerate() {
            for (pi, p) in w.phones.iter().enumerate() {
                let Some(err) = p.error else { continue };
                if p.confidence < 0.5 || tips.len() >= 3 {
                    continue;
                }
                let Ok(skill_id) = format!("phone:{}", p.expected).parse::<SkillId>() else {
                    continue;
                };
                let (severity, message) = match (err, p.recognized) {
                    (PhoneError::Substitution, Some(r)) => (
                        TipSeverity::Major,
                        format!(
                            "In \"{}\", aim for /{}/; it sounded like /{}/.",
                            w.text, p.expected, r
                        ),
                    ),
                    (PhoneError::Deletion, _) => (
                        TipSeverity::Major,
                        format!("In \"{}\", the /{}/ sound was missing.", w.text, p.expected),
                    ),
                    _ => (
                        TipSeverity::Minor,
                        format!("In \"{}\", work on the /{}/ sound.", w.text, p.expected),
                    ),
                };
                tips.push(FeedbackTip {
                    skill_id,
                    word_index: u32::try_from(wi).ok(),
                    phone_index: u32::try_from(pi).ok(),
                    severity,
                    message,
                });
            }
        }
        tips
    }
}

/// Records every update and re-broadcasts it (tests await on [`Self::subscribe`]).
#[derive(Debug)]
pub struct RecordingNotifier {
    tx: broadcast::Sender<(Uuid, AttemptUpdate)>,
    log: Mutex<Vec<(Uuid, AttemptUpdate)>>,
}

impl Default for RecordingNotifier {
    fn default() -> Self {
        RecordingNotifier {
            tx: broadcast::channel(1024).0,
            log: Mutex::new(Vec::new()),
        }
    }
}

impl RecordingNotifier {
    /// Subscribe to future updates.
    pub fn subscribe(&self) -> broadcast::Receiver<(Uuid, AttemptUpdate)> {
        self.tx.subscribe()
    }

    /// Everything so far.
    pub fn updates(&self) -> Vec<(Uuid, AttemptUpdate)> {
        self.log.lock().map(|l| l.clone()).unwrap_or_default()
    }
}

impl AttemptNotifier for RecordingNotifier {
    fn notify(&self, user_id: Uuid, update: AttemptUpdate) {
        if let Ok(mut l) = self.log.lock() {
            l.push((user_id, update.clone()));
        }
        let _ = self.tx.send((user_id, update));
    }
}
