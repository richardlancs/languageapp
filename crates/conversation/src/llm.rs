//! [`LlmPartner`]: the partner over any Phase 2 `CoachProvider` (Ollama,
//! Claude, fake). One completion per attempt (no token streaming): the whole
//! reply is validated before any of it is spoken. Guardrail failure -> one
//! retry with the reason -> the scenario's scripted line.

use std::sync::Arc;
use std::time::{Duration, Instant};

use clearspeak_llm::{CoachProvider, LlmRequest};

use crate::prompt::{
    fallback_reply, finalize, output_schema, parse_output, system_prompt, user_message,
};
use crate::{
    ConversationProvider, LlmError, PartnerOutcome, PartnerReply, PartnerRequest, ReplySource,
    ScenarioBank, SentenceSink, check_reply_with, elapsed_ms, split_sentences,
};

/// Partner tunables.
#[derive(Debug, Clone, PartialEq)]
pub struct PartnerConfig {
    /// Deadline per provider call, milliseconds.
    pub timeout_ms: u64,
    /// Output token cap.
    pub max_output_tokens: u32,
    /// Sampling temperature.
    pub temperature: f32,
    /// Extra calls after a guardrail rejection (the plan: one).
    pub retries: u32,
}

impl Default for PartnerConfig {
    fn default() -> Self {
        Self {
            timeout_ms: 8_000,
            max_output_tokens: 160,
            temperature: 0.6,
            retries: 1,
        }
    }
}

/// The partner over a `CoachProvider`.
pub struct LlmPartner {
    provider: Arc<dyn CoachProvider>,
    bank: Arc<ScenarioBank>,
    config: PartnerConfig,
}

impl std::fmt::Debug for LlmPartner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LlmPartner")
            .field("provider", &self.provider.name())
            .field("model", &self.provider.model())
            .finish()
    }
}

impl LlmPartner {
    /// A partner over `provider`; scenario extras come from `bank`.
    pub fn new(provider: Arc<dyn CoachProvider>, bank: Arc<ScenarioBank>) -> Self {
        Self {
            provider,
            bank,
            config: PartnerConfig::default(),
        }
    }

    /// Replace the tunables.
    pub fn with_config(mut self, config: PartnerConfig) -> Self {
        self.config = config;
        self
    }

    /// A reply with provenance. Never fails: the last resort is the scripted line.
    pub async fn reply_detailed(&self, request: &PartnerRequest) -> PartnerOutcome {
        let t = Instant::now();
        let extras = self.bank.extras(&request.scenario.id);
        let system = system_prompt(request, &extras);
        let mut rejected: Vec<String> = Vec::new();
        let mut attempts = 0;
        for attempt in 0..=self.config.retries {
            attempts += 1;
            let req = LlmRequest {
                system: system.clone(),
                user: user_message(request, &extras, rejected.last().map(String::as_str)),
                output_schema: output_schema(),
                max_output_tokens: self.config.max_output_tokens,
                temperature: if attempt == 0 {
                    self.config.temperature
                } else {
                    (self.config.temperature + 0.3).min(1.2)
                },
                timeout_ms: self.config.timeout_ms,
            };
            let deadline = Duration::from_millis(self.config.timeout_ms.saturating_add(250));
            let res = tokio::time::timeout(deadline, self.provider.complete(&req))
                .await
                .unwrap_or(Err(LlmError::Timeout));
            let checked = res.and_then(|r| {
                let out = parse_output(&r.text)?;
                let reply = finalize(request, &out.text);
                check_reply_with(request, &reply, Some(&extras))?;
                Ok(reply)
            });
            match checked {
                Ok(reply) => {
                    let total_ms = elapsed_ms(t);
                    return PartnerOutcome {
                        reply,
                        source: if attempt == 0 {
                            ReplySource::Llm
                        } else {
                            ReplySource::Retry
                        },
                        attempts,
                        first_sentence_ms: Some(total_ms),
                        total_ms,
                        late_violations: Vec::new(),
                        rejected,
                    };
                }
                Err(e) => {
                    tracing::debug!(provider = self.provider.name(), error = %e, "partner: rejected");
                    rejected.push(e.to_string());
                }
            }
        }
        let reply = fallback_reply(request, &extras);
        let total_ms = elapsed_ms(t);
        PartnerOutcome {
            reply,
            source: ReplySource::Fallback,
            attempts,
            first_sentence_ms: Some(total_ms),
            total_ms,
            late_violations: Vec::new(),
            rejected,
        }
    }
}

#[async_trait::async_trait]
impl ConversationProvider for LlmPartner {
    fn name(&self) -> &'static str {
        self.provider.name()
    }

    fn model(&self) -> &str {
        self.provider.model()
    }

    fn is_paid(&self) -> bool {
        self.provider.is_paid()
    }

    async fn reply(&self, request: &PartnerRequest) -> Result<PartnerReply, LlmError> {
        Ok(self.reply_detailed(request).await.reply)
    }

    async fn reply_streaming(
        &self,
        request: &PartnerRequest,
        sink: &SentenceSink,
    ) -> Result<PartnerOutcome, LlmError> {
        let outcome = self.reply_detailed(request).await;
        for s in split_sentences(&outcome.reply.text) {
            let _ = sink.send(s);
        }
        Ok(outcome)
    }
}
