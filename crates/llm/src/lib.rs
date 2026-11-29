//! LLM coach (P2-ENG-5): provider-agnostic client, prompt, guardrails and fallback.
//!
//! Providers implement [`CoachProvider`]: [`OllamaProvider`] (local, free, the
//! default), [`ClaudeProvider`] (paid; only selected with `LLM_PROVIDER=claude`
//! plus `LLM_API_KEY` and `LLM_MODEL`), and [`FakeProvider`] (deterministic, CI).
//! Only scores, words, L1, level and UI language are ever sent: no raw audio,
//! names or email. [`Coach::coach`] never fails: on any provider or guardrail
//! error it returns the rule-template text.
//!
//! Flow of [`Coach::coach`]: in-memory LRU, then the optional
//! [`PersistentCoachCache`], then the provider (under a deadline), then
//! [`validate_output`] (JSON schema plus grounding), then the template
//! fallback. Cached text is stored as a word-free template so it serves every
//! attempt with the same `(L1, error pattern, level, UI language)`, and it is
//! re-validated on each hit. Streaming: the validated text is cut into
//! `coach.delta` chunks ([`chunk_message`]), followed by one `coach.done`
//! ([`CoachMessage`]).

#![forbid(unsafe_code)]

mod cache;
mod claude;
mod guard;
mod phon;
mod prompt;
mod providers;

use std::sync::Arc;
use std::time::{Duration, Instant};

use clearspeak_domain::{
    CefrLevel, CoachDelta, CoachFinding, CoachMessage, CoachRequest, CoachSkillHistory,
    CoachSource, FeedbackTip, PhoneError, Phoneme, ScoringResult, SoundVerdict, TipSeverity,
};
use serde::{Deserialize, Serialize};

pub use cache::{CachedCoach, LruCache, PersistentCoachCache};
pub use claude::{
    ANTHROPIC_VERSION, CLAUDE_BASE_URL, CLAUDE_MIN_MAX_TOKENS, ClaudeProvider, SseEvent, SseParser,
    StreamAccumulator,
};
pub use guard::MAX_MESSAGE_CHARS;
pub use phon::{ipa, parse_any as parse_phoneme};
pub use prompt::{
    PromptFinding, PromptHistory, PromptInput, PromptSound, l1_name, parse_user_message,
    prompt_input, system_prompt, ui_language_name, user_message,
};
pub use providers::{FakeProvider, OllamaProvider};

/// Env var choosing the provider: `ollama` (default), `claude`, `fake` or `off`.
pub const ENV_PROVIDER: &str = "LLM_PROVIDER";
/// Env var with the paid provider's API key.
pub const ENV_API_KEY: &str = "LLM_API_KEY";
/// Env var with the paid provider's model ID.
pub const ENV_MODEL: &str = "LLM_MODEL";
/// Optional env var with the paid provider's effort level (`low`, `medium`, ...).
pub const ENV_EFFORT: &str = "LLM_EFFORT";
/// Env var with the Ollama base URL.
pub const ENV_OLLAMA_URL: &str = "OLLAMA_URL";
/// Env var with the Ollama model tag.
pub const ENV_OLLAMA_MODEL: &str = "OLLAMA_MODEL";
/// Default Ollama base URL.
pub const DEFAULT_OLLAMA_URL: &str = "http://127.0.0.1:11434";
/// Provider deadline used by [`Coach::from_env`] for Ollama, milliseconds.
pub const OLLAMA_TIMEOUT_MS: u64 = 12_000;
/// Default Ollama model (installed locally).
pub const DEFAULT_OLLAMA_MODEL: &str = "qwen2.5:3b";

/// A provider-level completion request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LlmRequest {
    /// System prompt.
    pub system: String,
    /// User message (the serialised [`CoachRequest`] plus instructions).
    pub user: String,
    /// JSON Schema the output must follow ([`output_schema`]).
    pub output_schema: serde_json::Value,
    /// Output token cap.
    pub max_output_tokens: u32,
    /// Sampling temperature.
    pub temperature: f32,
    /// Deadline for the whole call, milliseconds.
    pub timeout_ms: u64,
}

/// A provider-level completion.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LlmResponse {
    /// Raw text (expected to be JSON per the schema).
    pub text: String,
    /// Model that answered.
    pub model: String,
    /// Input tokens, if reported.
    pub input_tokens: Option<u32>,
    /// Output tokens, if reported.
    pub output_tokens: Option<u32>,
}

/// Coach and provider errors.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LlmError {
    /// Missing configuration (key, model, URL).
    #[error("provider not configured: {0}")]
    NotConfigured(String),
    /// Provider unreachable or not implemented.
    #[error("provider unavailable: {0}")]
    Unavailable(String),
    /// Deadline exceeded.
    #[error("provider timed out")]
    Timeout,
    /// Provider answered with something unusable.
    #[error("bad provider response: {0}")]
    BadResponse(String),
    /// Output failed validation or grounding.
    #[error("guardrail rejected output: {0}")]
    Guardrail(String),
}

/// An LLM backend for the coach.
#[async_trait::async_trait]
pub trait CoachProvider: Send + Sync + 'static {
    /// `ollama`, `claude` or `fake`.
    fn name(&self) -> &'static str;
    /// Model ID or tag.
    fn model(&self) -> &str;
    /// True if calls cost money (callers meter and log them).
    fn is_paid(&self) -> bool;
    /// One completion, honouring `request.timeout_ms`.
    async fn complete(&self, request: &LlmRequest) -> Result<LlmResponse, LlmError>;
}

/// The JSON object every provider must return.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CoachOutput {
    /// Explanation and encouragement, in the UI language.
    pub message: String,
    /// Every target word the message mentions (must be in the request).
    pub words: Vec<String>,
    /// Every phoneme the message mentions (must be in the request's findings).
    pub phonemes: Vec<Phoneme>,
}

/// Coach tunables.
#[derive(Debug, Clone, PartialEq)]
pub struct CoachConfig {
    /// Provider deadline, milliseconds.
    pub timeout_ms: u64,
    /// Output token cap.
    pub max_output_tokens: u32,
    /// Sampling temperature.
    pub temperature: f32,
    /// Cache entries kept in memory.
    pub cache_capacity: usize,
    /// Characters per `coach.delta` chunk.
    pub stream_chunk_chars: usize,
}

impl Default for CoachConfig {
    fn default() -> Self {
        Self {
            timeout_ms: 4000,
            max_output_tokens: 400,
            temperature: 0.3,
            cache_capacity: 10_000,
            stream_chunk_chars: 24,
        }
    }
}

/// Everything known about one coach call (for logs, metrics and the audit).
#[derive(Debug, Clone, PartialEq)]
pub struct CoachOutcome {
    /// The message to show (never fails).
    pub message: CoachMessage,
    /// Provider name, when one was asked or the entry came from cache.
    pub provider: Option<String>,
    /// Model, when known.
    pub model: Option<String>,
    /// Wall time spent in provider calls, milliseconds (0 on a cache hit).
    pub provider_ms: u64,
    /// Raw text of the last provider answer, if any.
    pub raw: Option<String>,
    /// Validated output (source `llm` or `cache`).
    pub output: Option<CoachOutput>,
    /// Why the template was used, if it was.
    pub fallback_reason: Option<String>,
    /// Provider calls made.
    pub attempts: u32,
    /// Input and output tokens of the last call, if reported.
    pub tokens: (Option<u32>, Option<u32>),
}

/// The coach: cache, provider, guardrails and template fallback.
pub struct Coach {
    provider: Option<Arc<dyn CoachProvider>>,
    config: CoachConfig,
    memory: cache::MemoryCache,
    persistent: Option<Arc<dyn PersistentCoachCache>>,
    retries: u32,
}

impl Coach {
    /// A coach with an explicit provider (`None` = templates only).
    pub fn new(provider: Option<Arc<dyn CoachProvider>>, config: CoachConfig) -> Self {
        let memory = cache::MemoryCache::new(config.cache_capacity);
        Self {
            provider,
            config,
            memory,
            persistent: None,
            retries: 0,
        }
    }

    /// A coach configured from the environment ([`provider_from_env`]). The
    /// local Ollama model gets a longer deadline ([`OLLAMA_TIMEOUT_MS`]): a
    /// 3B model on a laptop takes about 4 s per reply.
    pub fn from_env() -> Self {
        let provider = provider_from_env();
        let mut config = CoachConfig::default();
        if provider.as_ref().is_some_and(|p| p.name() == "ollama") {
            config.timeout_ms = OLLAMA_TIMEOUT_MS;
        }
        Self::new(provider, config)
    }

    /// Add a durable cache behind the in-memory LRU.
    pub fn with_persistent_cache(mut self, cache: Arc<dyn PersistentCoachCache>) -> Self {
        self.persistent = Some(cache);
        self
    }

    /// Extra provider calls after a guardrail rejection or bad response
    /// (default 0). Each call gets the full deadline.
    pub fn with_retries(mut self, retries: u32) -> Self {
        self.retries = retries;
        self
    }

    /// The active provider.
    pub fn provider(&self) -> Option<&dyn CoachProvider> {
        self.provider.as_deref()
    }

    /// The configuration.
    pub fn config(&self) -> &CoachConfig {
        &self.config
    }

    /// Entries in the in-memory cache.
    pub fn cached_entries(&self) -> usize {
        self.memory.len()
    }

    /// Coach text for one attempt. Never fails.
    pub async fn coach(&self, request: &CoachRequest, fallback: &[FeedbackTip]) -> CoachMessage {
        self.coach_detailed(request, fallback).await.message
    }

    /// Coach text plus the `coach.delta` chunks to stream before `coach.done`.
    pub async fn coach_stream(
        &self,
        request: &CoachRequest,
        fallback: &[FeedbackTip],
    ) -> (CoachMessage, Vec<CoachDelta>) {
        let msg = self.coach(request, fallback).await;
        let deltas = chunk_message(&msg, self.config.stream_chunk_chars);
        (msg, deltas)
    }

    /// Like [`Coach::coach`], with provenance, timing and the raw output.
    pub async fn coach_detailed(
        &self,
        request: &CoachRequest,
        fallback: &[FeedbackTip],
    ) -> CoachOutcome {
        let key = cache_key(request);
        if let Some(out) = self.cached(&key, request).await {
            return out;
        }
        let mut outcome = CoachOutcome {
            message: template_message(request, fallback),
            provider: None,
            model: None,
            provider_ms: 0,
            raw: None,
            output: None,
            fallback_reason: None,
            attempts: 0,
            tokens: (None, None),
        };
        let Some(provider) = self.provider.as_ref() else {
            outcome.fallback_reason = Some("no provider".into());
            return outcome;
        };
        outcome.provider = Some(provider.name().to_owned());
        outcome.model = Some(provider.model().to_owned());
        let llm_req = build_prompt(request, &self.config);
        let deadline = Duration::from_millis(self.config.timeout_ms.saturating_add(250));
        for _ in 0..=self.retries {
            outcome.attempts += 1;
            let started = Instant::now();
            let res = tokio::time::timeout(deadline, provider.complete(&llm_req))
                .await
                .unwrap_or(Err(LlmError::Timeout));
            outcome.provider_ms += elapsed_ms(started);
            let err = match res {
                Ok(resp) => {
                    outcome.model = Some(resp.model.clone());
                    outcome.tokens = (resp.input_tokens, resp.output_tokens);
                    outcome.raw = Some(resp.text.clone());
                    match validate_output(request, &resp.text) {
                        Ok(out) => {
                            self.store(&key, request, &out, provider.as_ref(), &resp.model)
                                .await;
                            outcome.message = CoachMessage {
                                attempt_id: request.attempt_id,
                                text: out.message.clone(),
                                source: CoachSource::Llm,
                            };
                            outcome.output = Some(out);
                            outcome.fallback_reason = None;
                            tracing::debug!(
                                provider = provider.name(),
                                ms = outcome.provider_ms,
                                "coach: llm"
                            );
                            return outcome;
                        }
                        Err(e) => e,
                    }
                }
                Err(e) => e,
            };
            tracing::info!(provider = provider.name(), error = %err, "coach: falling back");
            let retryable = matches!(err, LlmError::Guardrail(_) | LlmError::BadResponse(_));
            outcome.fallback_reason = Some(err.to_string());
            if !retryable {
                break;
            }
        }
        outcome
    }

    async fn cached(&self, key: &str, request: &CoachRequest) -> Option<CoachOutcome> {
        let mut entry = self.memory.get(key);
        if let (None, Some(p)) = (&entry, &self.persistent) {
            entry = p.get(key).await;
            if let Some(e) = &entry {
                self.memory.put(key, e.clone());
            }
        }
        let entry = entry?;
        let out = hydrate(request, &entry)?;
        Some(CoachOutcome {
            message: CoachMessage {
                attempt_id: request.attempt_id,
                text: out.message.clone(),
                source: CoachSource::Cache,
            },
            provider: Some(entry.provider.clone()),
            model: Some(entry.model.clone()),
            provider_ms: 0,
            raw: None,
            output: Some(out),
            fallback_reason: None,
            attempts: 0,
            tokens: (None, None),
        })
    }

    async fn store(
        &self,
        key: &str,
        request: &CoachRequest,
        out: &CoachOutput,
        provider: &dyn CoachProvider,
        model: &str,
    ) {
        let Some(template) = cache::make_template(request, &out.message, &out.words) else {
            return;
        };
        let entry = CachedCoach {
            template,
            source_words: cache::finding_words(request),
            phonemes: out.phonemes.clone(),
            provider: provider.name().to_owned(),
            model: model.to_owned(),
        };
        self.memory.put(key, entry.clone());
        if let Some(p) = &self.persistent {
            p.put(key, &entry).await;
        }
    }
}

fn elapsed_ms(t: Instant) -> u64 {
    u64::try_from(t.elapsed().as_millis()).unwrap_or(u64::MAX)
}

/// Rebuild a cached entry for a new request and re-check it.
fn hydrate(request: &CoachRequest, entry: &CachedCoach) -> Option<CoachOutput> {
    let text = cache::fill_template(request, &entry.template)?;
    let now = cache::finding_words(request);
    let lower = text.to_lowercase();
    if entry
        .source_words
        .iter()
        .any(|w| !now.contains(w) && cache::contains_word(&lower, w))
    {
        return None;
    }
    let words: Vec<String> = now
        .iter()
        .filter(|w| cache::contains_word(&lower, w))
        .cloned()
        .collect();
    let out = CoachOutput {
        message: text,
        words,
        phonemes: entry.phonemes.clone(),
    };
    check_grounding(request, &out).ok()?;
    Some(out)
}

/// Provider from `LLM_PROVIDER`: `off`/`none` gives none; `fake` gives the
/// grounded fake; `claude` gives Claude only when `LLM_API_KEY` and
/// `LLM_MODEL` are set (else none; `LLM_EFFORT` is optional); anything else
/// (including unset) gives Ollama.
pub fn provider_from_env() -> Option<Arc<dyn CoachProvider>> {
    let get = |k: &str| std::env::var(k).ok().filter(|v| !v.trim().is_empty());
    let choice = get(ENV_PROVIDER).unwrap_or_else(|| "ollama".to_owned());
    match choice.as_str() {
        "off" | "none" => None,
        "fake" => shared(FakeProvider::grounded()),
        "claude" => match (get(ENV_API_KEY), get(ENV_MODEL)) {
            (Some(key), Some(model)) => {
                shared(ClaudeProvider::new(key, model).with_effort(get(ENV_EFFORT)))
            }
            _ => None,
        },
        _ => shared(OllamaProvider::new(
            get(ENV_OLLAMA_URL).unwrap_or_else(|| DEFAULT_OLLAMA_URL.to_owned()),
            get(ENV_OLLAMA_MODEL).unwrap_or_else(|| DEFAULT_OLLAMA_MODEL.to_owned()),
        )),
    }
}

fn shared<P: CoachProvider>(p: P) -> Option<Arc<dyn CoachProvider>> {
    Some(Arc::new(p))
}

/// JSON Schema of [`CoachOutput`].
pub fn output_schema() -> serde_json::Value {
    serde_json::json!({
        "type": "object",
        "required": ["message", "words", "phonemes"],
        "additionalProperties": false,
        "properties": {
            "message": { "type": "string", "minLength": 1, "maxLength": 600 },
            "words": { "type": "array", "items": { "type": "string" } },
            "phonemes": { "type": "array", "items": { "type": "string" } }
        }
    })
}

/// Build the provider request: the system prompt and few-shot examples from
/// `content/coach/`, and the reduced input ([`prompt_input`]) as JSON.
pub fn build_prompt(request: &CoachRequest, config: &CoachConfig) -> LlmRequest {
    LlmRequest {
        system: system_prompt().to_owned(),
        user: user_message(&prompt_input(request)),
        output_schema: output_schema(),
        max_output_tokens: config.max_output_tokens,
        temperature: config.temperature,
        timeout_ms: config.timeout_ms,
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawOutput {
    message: String,
    words: Vec<String>,
    phonemes: Vec<String>,
}

/// Strip a Markdown code fence or chatter around the JSON object.
fn json_body(raw: &str) -> &str {
    let t = raw.trim();
    match (t.find('{'), t.rfind('}')) {
        (Some(s), Some(e)) if e > s => &t[s..=e],
        _ => t,
    }
}

/// Parse and ground provider output: valid JSON per the schema, non-empty
/// message, and every word and phoneme listed must appear in the request.
/// The message text itself is scanned too (quoted words, `/IPA/` and
/// `[IPA]` spans, bare ARPAbet symbols, Latin words in a non-Latin UI, UI
/// script, length, links). Phonemes may be given as ARPAbet or IPA.
pub fn validate_output(request: &CoachRequest, raw: &str) -> Result<CoachOutput, LlmError> {
    let parsed: RawOutput =
        serde_json::from_str(json_body(raw)).map_err(|e| LlmError::Guardrail(e.to_string()))?;
    let mut phonemes: Vec<Phoneme> = Vec::new();
    for p in &parsed.phonemes {
        let ph = phon::parse_any(p)
            .ok_or_else(|| LlmError::Guardrail(format!("phoneme {p:?} is not a known phoneme")))?;
        if !phonemes.contains(&ph) {
            phonemes.push(ph);
        }
    }
    let out = CoachOutput {
        message: parsed.message.trim().to_owned(),
        words: parsed.words,
        phonemes,
    };
    check_grounding(request, &out)?;
    Ok(out)
}

/// Grounding check of an already parsed output.
pub fn check_grounding(request: &CoachRequest, out: &CoachOutput) -> Result<(), LlmError> {
    let g = guard::Grounding::new(request);
    if out.message.trim().is_empty() {
        return Err(LlmError::Guardrail("empty message".to_owned()));
    }
    for w in &out.words {
        if !g.word_ok(w) {
            return Err(LlmError::Guardrail(format!(
                "word {w:?} is not in the input"
            )));
        }
    }
    for p in &out.phonemes {
        if !g.phoneme_ok(*p) {
            return Err(LlmError::Guardrail(format!(
                "phoneme {p} is not in the input"
            )));
        }
    }
    g.check_message(&out.message).map_err(LlmError::Guardrail)?;
    guard::check_praise(request, &out.message).map_err(LlmError::Guardrail)
}

/// Confidence below which a sound chip shows no verdict (same as the web UI).
pub const VERDICT_CONFIDENCE: f32 = 0.5;

/// The verdict of a finding's sound: from `request.sounds`, else from its error kind.
fn finding_verdict(request: &CoachRequest, f: &CoachFinding) -> SoundVerdict {
    if let Some(pi) = f.phone_index
        && let Some(s) = request
            .sounds
            .iter()
            .find(|s| s.word_index == f.word_index && s.phone_index == pi)
    {
        return s.verdict;
    }
    match f.error {
        None => SoundVerdict::Unsure,
        Some(PhoneError::Distortion) => SoundVerdict::Close,
        Some(_) => SoundVerdict::Miss,
    }
}

/// The English opening sentence that follows the first finding's chip verdict.
fn verdict_lead(request: &CoachRequest) -> Option<String> {
    let f = request.findings.iter().find(|f| f.expected.is_some())?;
    let p = f.expected?;
    let w = &f.word;
    Some(match (finding_verdict(request, f), f.error, f.recognized) {
        (SoundVerdict::Close, _, _) => format!(
            "Close! Your {p} in \"{w}\" was nearly there. Listen to the example, then try once more."
        ),
        (SoundVerdict::Miss, Some(PhoneError::Deletion), _) => {
            format!("Your {p} in \"{w}\" was left out. Listen to the example, then try again.")
        }
        (SoundVerdict::Miss, _, Some(r)) if r != p => format!(
            "Not quite: your {p} in \"{w}\" came out as {r}. Listen to the example, then try again."
        ),
        (SoundVerdict::Miss, _, _) => format!(
            "Not quite: your {p} in \"{w}\" needs another go. Listen to the example, then try again."
        ),
        _ => return None,
    })
}

/// Rule-template fallback: the composer's tips joined (or, without tips, the
/// findings' template tips). It follows the sound chips: in an English UI it opens
/// with a sentence matching the first finding's verdict (`close` gives "Close! Your L
/// in "lemon" was nearly there. ..."), and any tip that would praise a sound the chips
/// mark `close` or `miss` is dropped.
pub fn template_message(request: &CoachRequest, fallback: &[FeedbackTip]) -> CoachMessage {
    let mut parts: Vec<String> = fallback.iter().map(|t| t.message.clone()).collect();
    if parts.is_empty() {
        parts = request
            .findings
            .iter()
            .map(|f| f.template_tip.clone())
            .collect();
    }
    parts.retain(|p| guard::check_praise(request, p).is_ok());
    let english = matches!(guard::primary_lang(&request.ui_lang).as_str(), "en" | "");
    if english && let Some(lead) = verdict_lead(request) {
        parts.insert(0, lead);
    }
    if parts.is_empty() {
        parts.push(if english {
            "Listen to the example, then try once more.".to_owned()
        } else {
            fallback
                .iter()
                .map(|t| t.message.as_str())
                .collect::<Vec<_>>()
                .join(" ")
        });
    }
    CoachMessage {
        attempt_id: request.attempt_id,
        text: parts.join(" ").trim().to_owned(),
        source: CoachSource::Template,
    }
}

fn overall_band(score: u8) -> &'static str {
    match score {
        0..=49 => "low",
        50..=79 => "mid",
        _ => "high",
    }
}

fn prompt_version() -> &'static str {
    static V: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    V.get_or_init(|| {
        // FNV-1a over the system prompt, so a prompt change starts a new cache.
        let mut h: u32 = 0x811c_9dc5;
        for b in system_prompt().bytes() {
            h ^= u32::from(b);
            h = h.wrapping_mul(0x0100_0193);
        }
        format!("{h:08x}")
    })
}

/// Cache key: `(L1, error pattern, level, UI language)` plus the prompt
/// version. The error pattern is, per finding in order: skill, expected and
/// recognised phone, error kind, severity, which distinct word it is on (slot),
/// and that skill's trend; plus the overall-score band. Words are not in the
/// key: cached text is a template (see the crate docs).
pub fn cache_key(request: &CoachRequest) -> String {
    let words = cache::finding_words(request);
    let pattern: Vec<String> = request
        .findings
        .iter()
        .map(|f| {
            let slot = words
                .iter()
                .position(|w| *w == guard::norm_word(&f.word))
                .map_or("-".to_owned(), |i| i.to_string());
            let trend = request
                .history
                .iter()
                .find(|h| h.skill_id == f.skill_id)
                .and_then(|h| h.trend)
                .map_or("-".to_owned(), |t| format!("{t:?}").to_lowercase());
            format!(
                "{}/{}/{}/{}/{:?}/{slot}/{trend}",
                f.skill_id,
                f.expected.map_or("-", Phoneme::as_str),
                f.recognized.map_or("-", Phoneme::as_str),
                f.error
                    .map_or("-".to_owned(), |e| format!("{e:?}").to_lowercase()),
                f.severity,
            )
        })
        .collect();
    format!(
        "coach:{}|l1={}|lvl={}|ui={}|band={}|{}",
        prompt_version(),
        request
            .l1
            .as_deref()
            .map_or("-".to_owned(), guard::primary_lang),
        request.level.map_or("-".to_owned(), |l| format!("{l:?}")),
        request.ui_lang.to_ascii_lowercase(),
        overall_band(request.overall_0_100),
        pattern.join(";")
    )
}

/// Build a [`CoachRequest`] from a scored attempt and the rule composer's
/// tips. The composer has already chosen and ranked the errors: the first
/// three non-`info` tips that point at a word become the findings. Only
/// history rows for the finding skills are kept.
pub fn coach_request(
    result: &ScoringResult,
    tips: &[FeedbackTip],
    item_text: &str,
    l1: Option<&str>,
    level: Option<CefrLevel>,
    ui_lang: &str,
    history: &[CoachSkillHistory],
) -> CoachRequest {
    let findings: Vec<CoachFinding> = tips
        .iter()
        .filter(|t| t.severity != TipSeverity::Info)
        .filter_map(|t| {
            let wi = t.word_index?;
            let word = result.words.get(usize::try_from(wi).ok()?)?;
            let phone = t
                .phone_index
                .and_then(|pi| word.phones.get(usize::try_from(pi).ok()?));
            Some(CoachFinding {
                skill_id: t.skill_id.clone(),
                word_index: wi,
                word: word.text.clone(),
                phone_index: t.phone_index,
                expected: phone.map(|p| p.expected),
                recognized: phone.and_then(|p| p.recognized),
                error: phone.and_then(|p| p.error),
                severity: t.severity,
                template_tip: t.message.clone(),
            })
        })
        .take(3)
        .collect();
    let history = history
        .iter()
        .filter(|h| findings.iter().any(|f| f.skill_id == h.skill_id))
        .cloned()
        .collect();
    CoachRequest {
        attempt_id: result.attempt_id,
        l1: l1.map(str::to_owned),
        level,
        ui_lang: ui_lang.to_owned(),
        item_text: item_text.to_owned(),
        words: result.words.iter().map(|w| w.text.clone()).collect(),
        overall_0_100: result.overall_0_100,
        findings,
        history,
        sounds: clearspeak_domain::coach_sounds(result, VERDICT_CONFIDENCE),
    }
}

/// Cut a validated message into `coach.delta` chunks of at most `max_chars`
/// characters; the last has `done = true`. Always at least one chunk.
pub fn chunk_message(message: &CoachMessage, max_chars: usize) -> Vec<CoachDelta> {
    let chars: Vec<char> = message.text.chars().collect();
    let mut out: Vec<CoachDelta> = chars
        .chunks(max_chars.max(1))
        .enumerate()
        .map(|(i, c)| CoachDelta {
            attempt_id: message.attempt_id,
            seq: u32::try_from(i).unwrap_or(u32::MAX),
            text_delta: c.iter().collect(),
            done: false,
        })
        .collect();
    if out.is_empty() {
        out.push(CoachDelta {
            attempt_id: message.attempt_id,
            seq: 0,
            text_delta: String::new(),
            done: false,
        });
    }
    if let Some(last) = out.last_mut() {
        last.done = true;
    }
    out
}

#[cfg(test)]
mod tests;
