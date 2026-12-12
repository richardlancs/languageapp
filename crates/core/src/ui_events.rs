//! Product events from the app (dashboard plan P1-5): which parts of Today get
//! used, so each change can be judged. Stored in `analytics_events` only for
//! learners with an active `analytics` consent (the same rule as the event
//! pipeline's sink), and covered by DSAR export and deletion with that table.

use serde::Deserialize;
use serde_json::{Map, Value};
use uuid::Uuid;

use crate::Core;
use crate::error::{CoreError, CoreResult};
use clearspeak_store::repo;

/// Event names the app may send. Anything else is refused, so the table never
/// fills with free text.
pub const UI_EVENTS: &[&str] = &[
    "today_view",
    "today_primary_start",
    "today_review_start",
    "focus_tile_practice",
    "goal_set",
    "goal_met_seen",
    "recent_take_open",
    "noisy_hint_seen",
];

/// At most this many properties per event, each a short string, number or boolean.
pub const MAX_PROPS: usize = 8;
/// Longest string property.
pub const MAX_PROP_LEN: usize = 64;

/// `UiEvent` (`POST /v1/events`).
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UiEvent {
    /// Client-made ID; a retry with the same ID is stored once.
    pub id: Uuid,
    /// One of [`UI_EVENTS`].
    pub name: String,
    /// Small flat properties (layout, hero kind, skill ID...).
    #[serde(default)]
    pub props: Map<String, Value>,
}

/// Check an event's name and properties.
pub fn validate(e: &UiEvent) -> CoreResult<()> {
    if !UI_EVENTS.contains(&e.name.as_str()) {
        return Err(CoreError::field(
            "/name",
            "unknown_event",
            "Not a known event name.",
        ));
    }
    if e.props.len() > MAX_PROPS {
        return Err(CoreError::field(
            "/props",
            "too_many",
            "At most 8 properties.",
        ));
    }
    for (k, v) in &e.props {
        let key_ok = !k.is_empty()
            && k.len() <= 32
            && k.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
        let value_ok = match v {
            Value::Bool(_) | Value::Number(_) => true,
            Value::String(s) => s.chars().count() <= MAX_PROP_LEN,
            _ => false,
        };
        if !key_ok || !value_ok {
            return Err(CoreError::field(
                &format!("/props/{k}"),
                "invalid",
                "Properties are short strings, numbers or booleans.",
            ));
        }
    }
    Ok(())
}

impl Core {
    /// Record a UI event if the learner consented to analytics. Returns whether it
    /// was stored (false without consent or for a repeated ID); the API answers 204
    /// either way, so the client cannot tell and never retries for consent.
    pub async fn record_ui_event(&self, user_id: Uuid, e: UiEvent) -> CoreResult<bool> {
        validate(&e)?;
        let payload = serde_json::json!({ "name": e.name, "props": Value::Object(e.props) });
        Ok(repo::outbox::insert_analytics(
            &self.pool,
            &format!("ui:{}", e.id),
            &format!("ui.{}", e.name),
            user_id,
            &payload,
        )
        .await?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(name: &str, props: Value) -> UiEvent {
        UiEvent {
            id: Uuid::nil(),
            name: name.into(),
            props: props.as_object().cloned().unwrap_or_default(),
        }
    }

    #[test]
    fn accepts_known_events_with_small_props() {
        assert!(
            validate(&ev(
                "today_view",
                serde_json::json!({"layout": "returning", "tiles": 3, "goal": true})
            ))
            .is_ok()
        );
    }

    #[test]
    fn refuses_unknown_names_and_nested_or_long_props() {
        assert!(validate(&ev("anything", serde_json::json!({}))).is_err());
        assert!(validate(&ev("today_view", serde_json::json!({"a": {"b": 1}}))).is_err());
        assert!(validate(&ev("today_view", serde_json::json!({"a": "x".repeat(65)}))).is_err());
        assert!(validate(&ev("today_view", serde_json::json!({"Bad-Key": 1}))).is_err());
        let many: Map<String, Value> = (0..9).map(|i| (format!("k{i}"), Value::from(i))).collect();
        assert!(
            validate(&UiEvent {
                id: Uuid::nil(),
                name: "today_view".into(),
                props: many
            })
            .is_err()
        );
    }
}
