//! Event schemas, NATS subjects and the publisher/handler ports (P2-BE-2).
//!
//! Subjects and JetStream layout are in [`subjects`] and [`jetstream`]. A
//! message body is the JSON of [`Event`] (`{"subject": ..., "data": {...}}`),
//! with header `Nats-Msg-Id` set to [`Event::dedupe_key`]. Delivery is
//! at-least-once; handlers must be idempotent on the dedupe key.
//!
//! Transports: [`nats::NatsBus`] (JetStream publisher and durable pull consumers)
//! when `NATS_URL` is set, else [`bus::InProcessBus`] (same contract, in memory).
//! [`LogPublisher`] and [`MemoryPublisher`] remain for tools and tests.

#![forbid(unsafe_code)]

pub mod bus;
pub mod nats;

use std::sync::Mutex;

use clearspeak_domain::{
    DsarKind, FreeSpeechTask, PlanId, SessionKind, SkillId, SubscriptionStatus,
};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use uuid::Uuid;

pub mod subjects {
    //! NATS subject names, one per event type.

    /// [`super::AttemptScored`].
    pub const ATTEMPT_SCORED: &str = "attempt.scored";
    /// [`super::ConsentRevoked`].
    pub const CONSENT_REVOKED: &str = "consent.revoked";
    /// [`super::MasteryUpdated`].
    pub const MASTERY_UPDATED: &str = "mastery.updated";
    /// [`super::SessionCompleted`].
    pub const SESSION_COMPLETED: &str = "session.completed";
    /// [`super::PlacementCompleted`].
    pub const PLACEMENT_COMPLETED: &str = "placement.completed";
    /// [`super::FreeSpeechScored`] (Phase 3).
    pub const FREE_SPEECH_SCORED: &str = "free_speech.scored";
    /// [`super::ConversationEnded`] (Phase 3).
    pub const CONVERSATION_ENDED: &str = "conversation.ended";
    /// [`super::ReportGenerated`] (Phase 3).
    pub const REPORT_GENERATED: &str = "report.generated";
    /// [`super::SubscriptionUpdated`] (Phase 3).
    pub const SUBSCRIPTION_UPDATED: &str = "subscription.updated";
    /// [`super::DsarCompleted`] (Phase 3).
    pub const DSAR_COMPLETED: &str = "dsar.completed";
    /// Every subject.
    pub const ALL: [&str; 10] = [
        ATTEMPT_SCORED,
        CONSENT_REVOKED,
        MASTERY_UPDATED,
        SESSION_COMPLETED,
        PLACEMENT_COMPLETED,
        FREE_SPEECH_SCORED,
        CONVERSATION_ENDED,
        REPORT_GENERATED,
        SUBSCRIPTION_UPDATED,
        DSAR_COMPLETED,
    ];
}

pub mod jetstream {
    //! JetStream layout, created idempotently by the backend at startup.

    /// The one stream holding every Clearspeak event (limits retention, file storage).
    pub const STREAM: &str = "CLEARSPEAK_EVENTS";
    /// Subjects bound to [`STREAM`].
    pub const STREAM_SUBJECTS: [&str; 10] = super::subjects::ALL;
    /// Retention, days.
    pub const MAX_AGE_DAYS: u32 = 30;
    /// Publish dedupe window, seconds.
    pub const DUPLICATE_WINDOW_S: u64 = 120;
    /// Durable consumer updating the learner model (filter: `attempt.scored`).
    pub const CONSUMER_ENGINE: &str = "engine-learner";
    /// Durable consumer writing the analytics store (all subjects).
    pub const CONSUMER_ANALYTICS: &str = "analytics-sink";
    /// Ack wait, seconds.
    pub const ACK_WAIT_S: u64 = 30;
    /// Deliveries before a message is left for inspection.
    pub const MAX_DELIVER: i64 = 10;
    /// Header carrying [`super::Event::dedupe_key`].
    pub const HEADER_MSG_ID: &str = "Nats-Msg-Id";
    /// Header carrying [`SCHEMA_VERSION`].
    pub const HEADER_SCHEMA_VERSION: &str = "Cs-Schema-Version";
    /// Current payload schema version.
    pub const SCHEMA_VERSION: &str = "1";
    /// Env var with the NATS URL (empty = no NATS, use the log publisher).
    pub const ENV_NATS_URL: &str = "NATS_URL";
}

/// `attempt.scored { user_id, item_id, scoring_result_ref, ts }`
/// (docs/02-system-architecture.md, contract 2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttemptScored {
    /// Learner.
    pub user_id: Uuid,
    /// Item practised.
    pub item_id: Uuid,
    /// The attempt.
    pub attempt_id: Uuid,
    /// Reference to the stored result (`attempt_results/<attempt_id>`).
    pub scoring_result_ref: String,
    /// Overall score, for cheap consumers.
    pub overall_0_100: u8,
    /// Event time.
    #[serde(with = "time::serde::rfc3339")]
    pub ts: OffsetDateTime,
}

/// `consent.revoked { user_id, consent_type, consent_id, ts }` (consent model §5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConsentRevoked {
    /// Learner.
    pub user_id: Uuid,
    /// Consent type string.
    pub consent_type: String,
    /// The revoked `consents` row.
    pub consent_id: Uuid,
    /// Event time.
    #[serde(with = "time::serde::rfc3339")]
    pub ts: OffsetDateTime,
}

/// `mastery.updated`: one skill's state changed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MasteryUpdated {
    /// Learner.
    pub user_id: Uuid,
    /// Skill.
    pub skill_id: SkillId,
    /// New `p_mastery`.
    pub p_mastery: f32,
    /// New uncertainty.
    pub uncertainty: f32,
    /// New FSRS stability, days.
    pub stability: f32,
    /// Next review time.
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub due_at: Option<OffsetDateTime>,
    /// What caused it: the attempt ID (or placement ID).
    pub cause_id: Uuid,
    /// Event time.
    #[serde(with = "time::serde::rfc3339")]
    pub ts: OffsetDateTime,
}

/// `session.completed { user_id, session_id, items, duration_s }`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionCompleted {
    /// Learner.
    pub user_id: Uuid,
    /// Session.
    pub session_id: Uuid,
    /// Kind.
    pub kind: SessionKind,
    /// Items with a scored attempt.
    pub items: u32,
    /// Duration, seconds.
    pub duration_s: u32,
    /// Mean overall score.
    pub average_overall_0_100: Option<u8>,
    /// Event time.
    #[serde(with = "time::serde::rfc3339")]
    pub ts: OffsetDateTime,
}

/// `placement.completed`: the learner model was initialised.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlacementCompleted {
    /// Learner.
    pub user_id: Uuid,
    /// Placement (= session) ID.
    pub placement_id: Uuid,
    /// Focus skills, highest priority first.
    pub focus_skills: Vec<SkillId>,
    /// Answers used.
    pub items_answered: u8,
    /// Event time.
    #[serde(with = "time::serde::rfc3339")]
    pub ts: OffsetDateTime,
}

/// `free_speech.scored`: a free-speech answer or conversation turn was scored (Phase 3).
/// The full result is in `attempt_free_speech`; the engine consumer reads it by `attempt_id`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FreeSpeechScored {
    /// Learner.
    pub user_id: Uuid,
    /// The attempt.
    pub attempt_id: Uuid,
    /// Prompt item, if any.
    pub item_id: Option<Uuid>,
    /// Conversation, for a conversation turn.
    pub conversation_id: Option<Uuid>,
    /// Task.
    pub task: FreeSpeechTask,
    /// Audio length, milliseconds.
    pub duration_ms: u32,
    /// Share of words scored.
    pub scored_word_ratio: f32,
    /// Overall score of the scored words.
    pub overall_0_100: Option<u8>,
    /// Reliable intelligibility score, if any.
    pub intelligibility_0_100: Option<u8>,
    /// Event time.
    #[serde(with = "time::serde::rfc3339")]
    pub ts: OffsetDateTime,
}

/// `conversation.ended` (Phase 3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConversationEnded {
    /// Learner.
    pub user_id: Uuid,
    /// Conversation.
    pub conversation_id: Uuid,
    /// Scenario.
    pub scenario_id: String,
    /// Learner turns.
    pub learner_turns: u32,
    /// Wall time, seconds.
    pub duration_s: u32,
    /// Event time.
    #[serde(with = "time::serde::rfc3339")]
    pub ts: OffsetDateTime,
}

/// `report.generated` (Phase 3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReportGenerated {
    /// Learner.
    pub user_id: Uuid,
    /// ISO week, `2026-W48`.
    pub week: String,
    /// True if an email was sent (opt-in only).
    pub emailed: bool,
    /// Event time.
    #[serde(with = "time::serde::rfc3339")]
    pub ts: OffsetDateTime,
}

/// `subscription.updated`: a verified provider webhook changed a subscription (Phase 3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubscriptionUpdated {
    /// Learner.
    pub user_id: Uuid,
    /// Plan.
    pub plan_id: PlanId,
    /// New status.
    pub status: SubscriptionStatus,
    /// Provider event ID (`evt_...`), the dedupe key.
    pub provider_event_id: String,
    /// Event time.
    #[serde(with = "time::serde::rfc3339")]
    pub ts: OffsetDateTime,
}

/// `dsar.completed`: an export is ready or a deletion finished (Phase 3).
/// On `delete`, every consumer purges what it holds for `user_id`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DsarCompleted {
    /// Learner.
    pub user_id: Uuid,
    /// Job.
    pub job_id: Uuid,
    /// Kind.
    pub kind: DsarKind,
    /// Event time.
    #[serde(with = "time::serde::rfc3339")]
    pub ts: OffsetDateTime,
}

/// Every event the backend publishes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "subject", content = "data")]
pub enum Event {
    /// An attempt result was persisted.
    #[serde(rename = "attempt.scored")]
    AttemptScored(AttemptScored),
    /// A consent was revoked.
    #[serde(rename = "consent.revoked")]
    ConsentRevoked(ConsentRevoked),
    /// A skill's mastery changed.
    #[serde(rename = "mastery.updated")]
    MasteryUpdated(MasteryUpdated),
    /// A session ended.
    #[serde(rename = "session.completed")]
    SessionCompleted(SessionCompleted),
    /// A placement finished.
    #[serde(rename = "placement.completed")]
    PlacementCompleted(PlacementCompleted),
    /// A free-speech answer was scored.
    #[serde(rename = "free_speech.scored")]
    FreeSpeechScored(FreeSpeechScored),
    /// A conversation ended.
    #[serde(rename = "conversation.ended")]
    ConversationEnded(ConversationEnded),
    /// A weekly report was generated.
    #[serde(rename = "report.generated")]
    ReportGenerated(ReportGenerated),
    /// A subscription changed.
    #[serde(rename = "subscription.updated")]
    SubscriptionUpdated(SubscriptionUpdated),
    /// A data-subject request finished.
    #[serde(rename = "dsar.completed")]
    DsarCompleted(DsarCompleted),
}

impl Event {
    /// The subject (NATS subject name).
    pub fn subject(&self) -> &'static str {
        match self {
            Event::AttemptScored(_) => subjects::ATTEMPT_SCORED,
            Event::ConsentRevoked(_) => subjects::CONSENT_REVOKED,
            Event::MasteryUpdated(_) => subjects::MASTERY_UPDATED,
            Event::SessionCompleted(_) => subjects::SESSION_COMPLETED,
            Event::PlacementCompleted(_) => subjects::PLACEMENT_COMPLETED,
            Event::FreeSpeechScored(_) => subjects::FREE_SPEECH_SCORED,
            Event::ConversationEnded(_) => subjects::CONVERSATION_ENDED,
            Event::ReportGenerated(_) => subjects::REPORT_GENERATED,
            Event::SubscriptionUpdated(_) => subjects::SUBSCRIPTION_UPDATED,
            Event::DsarCompleted(_) => subjects::DSAR_COMPLETED,
        }
    }

    /// Stable dedupe key (also the `Nats-Msg-Id` header).
    pub fn dedupe_key(&self) -> String {
        match self {
            Event::AttemptScored(e) => format!("attempt.scored:{}", e.attempt_id),
            Event::ConsentRevoked(e) => format!("consent.revoked:{}", e.consent_id),
            Event::MasteryUpdated(e) => format!(
                "mastery.updated:{}:{}:{}",
                e.user_id, e.skill_id, e.cause_id
            ),
            Event::SessionCompleted(e) => format!("session.completed:{}", e.session_id),
            Event::PlacementCompleted(e) => format!("placement.completed:{}", e.placement_id),
            Event::FreeSpeechScored(e) => format!("free_speech.scored:{}", e.attempt_id),
            Event::ConversationEnded(e) => format!("conversation.ended:{}", e.conversation_id),
            Event::ReportGenerated(e) => format!("report.generated:{}:{}", e.user_id, e.week),
            Event::SubscriptionUpdated(e) => {
                format!("subscription.updated:{}", e.provider_event_id)
            }
            Event::DsarCompleted(e) => format!("dsar.completed:{}", e.job_id),
        }
    }

    /// The learner the event is about.
    pub fn user_id(&self) -> Uuid {
        match self {
            Event::AttemptScored(e) => e.user_id,
            Event::ConsentRevoked(e) => e.user_id,
            Event::MasteryUpdated(e) => e.user_id,
            Event::SessionCompleted(e) => e.user_id,
            Event::PlacementCompleted(e) => e.user_id,
            Event::FreeSpeechScored(e) => e.user_id,
            Event::ConversationEnded(e) => e.user_id,
            Event::ReportGenerated(e) => e.user_id,
            Event::SubscriptionUpdated(e) => e.user_id,
            Event::DsarCompleted(e) => e.user_id,
        }
    }

    /// Message body.
    pub fn to_json_bytes(&self) -> Result<Vec<u8>, serde_json::Error> {
        serde_json::to_vec(self)
    }

    /// Parse a message body.
    pub fn from_json_bytes(bytes: &[u8]) -> Result<Self, serde_json::Error> {
        serde_json::from_slice(bytes)
    }
}

/// A publish failure.
#[derive(Debug, Clone)]
pub struct PublishError(pub String);

impl std::fmt::Display for PublishError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "publish failed: {}", self.0)
    }
}

impl std::error::Error for PublishError {}

/// Publishes events. Publishing is best effort from the request path: a failure
/// is logged and never fails the learner's request.
#[async_trait::async_trait]
pub trait EventPublisher: Send + Sync + 'static {
    /// Publish one event.
    async fn publish(&self, event: Event) -> Result<(), PublishError>;
}

/// A handler failure. `retryable` decides nak (redeliver) or term.
#[derive(Debug, Clone)]
pub struct HandleError {
    /// What went wrong.
    pub message: String,
    /// True to redeliver.
    pub retryable: bool,
}

impl std::fmt::Display for HandleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "event handling failed: {}", self.message)
    }
}

impl std::error::Error for HandleError {}

/// Consumes events from one durable consumer. Must be idempotent on
/// [`Event::dedupe_key`] (record it in the same transaction as the change).
#[async_trait::async_trait]
pub trait EventHandler: Send + Sync + 'static {
    /// Durable consumer name (one of `jetstream::CONSUMER_*`).
    fn consumer(&self) -> &'static str;
    /// Subjects to receive.
    fn subjects(&self) -> &'static [&'static str];
    /// Handle one event.
    async fn handle(&self, event: &Event) -> Result<(), HandleError>;
}

/// Logs events at `info` (IDs only). Used until NATS is wired.
#[derive(Debug, Default, Clone, Copy)]
pub struct LogPublisher;

#[async_trait::async_trait]
impl EventPublisher for LogPublisher {
    async fn publish(&self, event: Event) -> Result<(), PublishError> {
        tracing::info!(subject = event.subject(), key = %event.dedupe_key(), "event published");
        Ok(())
    }
}

/// Collects events in memory (tests).
#[derive(Debug, Default)]
pub struct MemoryPublisher {
    events: Mutex<Vec<Event>>,
}

impl MemoryPublisher {
    /// Events published so far.
    pub fn events(&self) -> Vec<Event> {
        self.events.lock().map(|e| e.clone()).unwrap_or_default()
    }
}

#[async_trait::async_trait]
impl EventPublisher for MemoryPublisher {
    async fn publish(&self, event: Event) -> Result<(), PublishError> {
        self.events
            .lock()
            .map_err(|_| PublishError("poisoned lock".into()))?
            .push(event);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn memory_publisher_collects_and_serialises() {
        let p = MemoryPublisher::default();
        let ev = Event::AttemptScored(AttemptScored {
            user_id: Uuid::nil(),
            item_id: Uuid::nil(),
            attempt_id: Uuid::nil(),
            scoring_result_ref: "attempt_results/0".into(),
            overall_0_100: 50,
            ts: OffsetDateTime::UNIX_EPOCH,
        });
        p.publish(ev.clone()).await.unwrap();
        assert_eq!(p.events(), vec![ev.clone()]);
        let json = serde_json::to_value(&ev).unwrap();
        assert_eq!(json["subject"], "attempt.scored");
        assert_eq!(ev.subject(), "attempt.scored");
        assert!(ev.dedupe_key().ends_with(&Uuid::nil().to_string()));
    }

    #[test]
    fn mastery_updated_round_trips() {
        let ev = Event::MasteryUpdated(MasteryUpdated {
            user_id: Uuid::nil(),
            skill_id: "contrast:L-R".parse().unwrap(),
            p_mastery: 0.25,
            uncertainty: 0.125,
            stability: 2.0,
            due_at: None,
            cause_id: Uuid::nil(),
            ts: OffsetDateTime::UNIX_EPOCH,
        });
        let bytes = ev.to_json_bytes().unwrap();
        assert_eq!(Event::from_json_bytes(&bytes).unwrap(), ev);
        assert_eq!(ev.subject(), subjects::MASTERY_UPDATED);
        assert!(subjects::ALL.contains(&ev.subject()));
    }

    #[test]
    fn phase3_events_round_trip() {
        let ts = OffsetDateTime::UNIX_EPOCH;
        let evs = [
            Event::FreeSpeechScored(FreeSpeechScored {
                user_id: Uuid::nil(),
                attempt_id: Uuid::nil(),
                item_id: None,
                conversation_id: Some(Uuid::nil()),
                task: FreeSpeechTask::ConversationTurn,
                duration_ms: 12_000,
                scored_word_ratio: 0.75,
                overall_0_100: Some(71),
                intelligibility_0_100: None,
                ts,
            }),
            Event::SubscriptionUpdated(SubscriptionUpdated {
                user_id: Uuid::nil(),
                plan_id: PlanId::Plus,
                status: SubscriptionStatus::Active,
                provider_event_id: "evt_test_1".into(),
                ts,
            }),
            Event::DsarCompleted(DsarCompleted {
                user_id: Uuid::nil(),
                job_id: Uuid::nil(),
                kind: DsarKind::Delete,
                ts,
            }),
        ];
        for ev in evs {
            let back = Event::from_json_bytes(&ev.to_json_bytes().unwrap()).unwrap();
            assert_eq!(back, ev);
            assert!(subjects::ALL.contains(&ev.subject()));
            assert!(ev.dedupe_key().starts_with(ev.subject()));
        }
    }
}
