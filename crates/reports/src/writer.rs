//! Report writers: grounded LLM narrative with template fallback.

use std::sync::Arc;

use clearspeak_domain::{CoachSource, UiLocale, WeeklyReport};
use clearspeak_llm::{CoachProvider, LlmRequest};
use serde_json::json;

use crate::templates::{goal_text, skill_label, template_narrative};
use crate::{ReportWriter, check_numbers, pct};

/// System prompt (`content/reports/prompt.md`).
pub const SYSTEM_PROMPT: &str = include_str!("../../../content/reports/prompt.md");
/// Longest accepted narrative, characters.
pub const MAX_NARRATIVE_CHARS: usize = 700;

/// Always the template.
#[derive(Debug, Default, Clone, Copy)]
pub struct TemplateWriter;

#[async_trait::async_trait]
impl ReportWriter for TemplateWriter {
    async fn write(&self, report: &WeeklyReport, locale: UiLocale) -> (String, CoachSource) {
        (template_narrative(report, locale), CoachSource::Template)
    }
}

/// Guardrails for LLM text: non-empty, short, no markup or links, no
/// non-ASCII digits, and every number grounded in the report.
pub fn validate_narrative(report: &WeeklyReport, text: &str) -> Result<String, String> {
    let t = text.trim();
    if t.is_empty() {
        return Err("empty".into());
    }
    if t.chars().count() > MAX_NARRATIVE_CHARS {
        return Err("too long".into());
    }
    let lower = t.to_ascii_lowercase();
    if ["http", "www.", "<", ">", "```", "**"]
        .iter()
        .any(|b| lower.contains(b))
    {
        return Err("markup or link".into());
    }
    if t.chars().any(|c| c.is_numeric() && !c.is_ascii_digit()) {
        return Err("non-ASCII digit".into());
    }
    check_numbers(report, t).map_err(|n| format!("ungrounded number {n}"))?;
    Ok(t.to_owned())
}

/// The facts the model may use; numbers equal the report's.
fn facts(report: &WeeklyReport, locale: UiLocale) -> serde_json::Value {
    json!({
        "language": clearspeak_llm::ui_language_name(locale.as_str()),
        "practice_minutes": report.practice_minutes,
        "attempts": report.attempts,
        "active_days": report.active_days,
        "streak_days": report.streak_days,
        "conversations": report.conversations,
        "improved": report.improved.iter().map(|d| json!({
            "skill": skill_label(&d.skill_id),
            "from_percent": d.p_start.map(pct),
            "to_percent": pct(d.p_end),
        })).collect::<Vec<_>>(),
        "focus_next": report.focus_next.iter().map(skill_label).collect::<Vec<_>>(),
        "intelligibility_change_points": report.intelligibility_change,
        "goal_this_week": report.goal.as_ref().map(|g| json!({
            "goal": goal_text(g, UiLocale::En), "met": g.met,
        })),
        "goal_next_week": report.next_goal.as_ref().map(|g| goal_text(g, UiLocale::En)),
    })
}

/// LLM writer over any [`CoachProvider`] (Ollama locally, `FakeProvider` in tests).
pub struct LlmReportWriter {
    provider: Arc<dyn CoachProvider>,
    timeout_ms: u64,
}

impl LlmReportWriter {
    /// Writer with the default timeout.
    pub fn new(provider: Arc<dyn CoachProvider>) -> Self {
        Self {
            provider,
            timeout_ms: clearspeak_llm::OLLAMA_TIMEOUT_MS * 2,
        }
    }

    /// Override the call deadline.
    pub fn with_timeout_ms(mut self, ms: u64) -> Self {
        self.timeout_ms = ms;
        self
    }

    async fn try_llm(&self, report: &WeeklyReport, locale: UiLocale) -> Result<String, String> {
        let req = LlmRequest {
            system: SYSTEM_PROMPT.to_owned(),
            user: format!("Input:\n{}", facts(report, locale)),
            output_schema: json!({
                "type": "object",
                "properties": {"message": {"type": "string"}},
                "required": ["message"],
                "additionalProperties": false,
            }),
            max_output_tokens: 300,
            temperature: 0.2,
            timeout_ms: self.timeout_ms,
        };
        let resp = self
            .provider
            .complete(&req)
            .await
            .map_err(|e| e.to_string())?;
        let v: serde_json::Value =
            serde_json::from_str(resp.text.trim()).map_err(|e| e.to_string())?;
        let msg = v
            .get("message")
            .and_then(|m| m.as_str())
            .ok_or("no message field")?;
        validate_narrative(report, msg)
    }
}

#[async_trait::async_trait]
impl ReportWriter for LlmReportWriter {
    async fn write(&self, report: &WeeklyReport, locale: UiLocale) -> (String, CoachSource) {
        match self.try_llm(report, locale).await {
            Ok(text) => (text, CoachSource::Llm),
            Err(reason) => {
                tracing::warn!(%reason, "report narrative fell back to template");
                (template_narrative(report, locale), CoachSource::Template)
            }
        }
    }
}
