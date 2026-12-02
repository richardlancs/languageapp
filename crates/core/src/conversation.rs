//! Conversations with the AI partner (P3-ENG-1 wiring).
//!
//! Turn 0 is the scenario's opening line. A learner turn is a free-speech attempt
//! (task `conversation_turn`, on the retired system item `sys-conversation-turn`),
//! streamed on `/v1/ws` or uploaded. When its final result is persisted,
//! [`Core::on_learner_turn_scored`] stores the transcript, asks the partner for a reply
//! (one retry, then a scripted line), stores and pushes the partner turn's text, then
//! synthesises it and pushes the same turn again with its `audio_url`. Pronunciation
//! evidence goes to the learner model through `free_speech.scored` at the conversation
//! weight. Only scenario text, this conversation's turn texts, L1 and level reach the
//! partner.

use std::str::FromStr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bytes::Bytes;
use clearspeak_conversation::{HistoryTurn, PartnerReply, PartnerRequest, WeakWord};
use clearspeak_domain::{
    CefrLevel, CoachSource, ConversationStatus, ConversationSummary, FreeSpeechResult,
    MAX_CONVERSATION_TURNS, Recast, Scenario, SkillId, TurnRole, UsageKind,
};
use clearspeak_events::{ConversationEnded, Event};
use clearspeak_store::repo;
use clearspeak_store::repo::conversations::{ConversationRow, TurnRow};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::Core;
use crate::attempts::{AudioDescriptor, original_key};
use crate::error::{CoreError, CoreResult, ErrorCode};
use crate::ports::AttemptUpdate;
use crate::security::sha256;
use crate::validate;
use crate::views::UploadTarget;

/// Content ID of the system item conversation-turn attempts point at (migration 08).
pub const SYSTEM_TURN_ITEM: &str = "sys-conversation-turn";
/// Turns of history the partner sees.
pub const HISTORY_TURNS: usize = 12;

const FALLBACK_LINE: &str = "Thank you. Could you tell me a little more about that?";
const FALLBACK_WRAP_UP: &str = "Thank you, that was very helpful. That is all for today.";

/// `StartConversationRequest`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StartConversationRequest {
    /// Scenario.
    pub scenario_id: String,
}

/// `CreateTurnRequest`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateTurnRequest {
    /// `null` when the audio is streamed.
    pub audio: Option<AudioDescriptor>,
}

/// `TurnCreated`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TurnCreated {
    /// Index of the learner turn.
    pub turn_index: u32,
    /// Its attempt.
    pub attempt_id: Uuid,
    /// Presigned upload (`None` when streaming).
    pub upload: Option<UploadTarget>,
}

fn status_of(s: &str) -> ConversationStatus {
    serde_json::from_value(Value::String(s.to_owned())).unwrap_or(ConversationStatus::Abandoned)
}

fn status_str(s: ConversationStatus) -> &'static str {
    match s {
        ConversationStatus::Active => "active",
        ConversationStatus::PartnerTurn => "partner_turn",
        ConversationStatus::Ended => "ended",
        ConversationStatus::Abandoned => "abandoned",
    }
}

fn rfc3339(t: OffsetDateTime) -> String {
    t.format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_default()
}

/// The OpenAPI `ConversationTurn` of a row.
pub fn turn_json(conversation_id: Uuid, t: &TurnRow) -> Value {
    json!({
        "index": t.turn_index,
        "role": t.role,
        "text": t.text,
        "attempt_id": t.attempt_id,
        "audio_url": t.audio_key.as_ref().map(|_| format!(
            "/v1/conversations/{conversation_id}/turns/{}/audio", t.turn_index
        )),
        "recasts": t.recasts,
        "latency_ms": t.latency_ms,
        "created_at": rfc3339(t.created_at),
    })
}

fn turn_audio_key(user_id: Uuid, conversation_id: Uuid, index: i16) -> String {
    format!("audio/{user_id}/conversations/{conversation_id}/turn-{index}.wav")
}

impl Core {
    fn scenario(&self, id: &str) -> CoreResult<&Scenario> {
        self.p3
            .scenarios
            .get(id)
            .ok_or_else(|| CoreError::with_detail(ErrorCode::NotFound, "No such scenario."))
    }

    /// `GET /v1/scenarios`: closest level first, then scenarios tagged for the L1.
    pub async fn list_scenarios(&self, user_id: Uuid) -> CoreResult<Vec<Scenario>> {
        let profile = repo::users::get_profile(&self.pool, user_id).await?;
        let level = profile
            .as_ref()
            .and_then(|p| p.level.as_deref())
            .and_then(|l| serde_json::from_value::<CefrLevel>(Value::String(l.to_owned())).ok());
        let l1 = profile.and_then(|p| p.l1);
        let rank = |l: CefrLevel| l as i32;
        let mut v: Vec<Scenario> = self.p3.scenarios.all().cloned().collect();
        v.sort_by_key(|s| {
            (
                level.map_or(0, |l| (rank(s.level) - rank(l)).abs()),
                !l1.as_ref().is_some_and(|x| s.l1_tags.contains(x)),
                s.id.clone(),
            )
        });
        Ok(v)
    }

    async fn conversation_view(&self, c: &ConversationRow) -> CoreResult<Value> {
        let scenario =
            self.p3.scenarios.get(&c.scenario_id).ok_or_else(|| {
                CoreError::internal("conversation scenario missing from the bank")
            })?;
        let turns = repo::conversations::turns(&self.pool, c.id).await?;
        Ok(json!({
            "id": c.id,
            "scenario": scenario,
            "status": c.status,
            "turns": turns.iter().map(|t| turn_json(c.id, t)).collect::<Vec<_>>(),
            "started_at": rfc3339(c.started_at),
            "ended_at": c.ended_at.map(rfc3339),
        }))
    }

    async fn owned_conversation(&self, user_id: Uuid, id: Uuid) -> CoreResult<ConversationRow> {
        repo::conversations::get_owned(&self.pool, id, user_id)
            .await?
            .ok_or_else(|| CoreError::new(ErrorCode::NotFound))
    }

    /// `POST /v1/conversations`.
    pub async fn start_conversation(
        self: &Arc<Self>,
        user_id: Uuid,
        req: StartConversationRequest,
        idempotency_key: Option<&str>,
    ) -> CoreResult<(u16, Value)> {
        let valid = !req.scenario_id.is_empty()
            && req.scenario_id.len() <= 64
            && req
                .scenario_id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
        if !valid {
            return Err(CoreError::field(
                "/scenario_id",
                "invalid_format",
                "Must match ^[a-z0-9-]{1,64}$.",
            ));
        }
        self.recording_gate(user_id).await?;
        let scenario = self.scenario(&req.scenario_id)?.clone();
        if self
            .remaining_usage(user_id, UsageKind::ConversationTurns)
            .await?
            == Some(0)
        {
            return Err(CoreError::with_detail(
                ErrorCode::QuotaExceeded,
                "You have used today's conversation turns. They reset at midnight.",
            ));
        }
        let fp = sha256(format!("conversation|{}", scenario.id).as_bytes());
        let (status, body) = self
            .idempotent_json(user_id, idempotency_key, fp, |id| {
                let scenario = scenario.clone();
                async move {
                    let mut tx = self.pool.begin().await?;
                    repo::conversations::abandon_live(&mut *tx, user_id).await?;
                    let row =
                        repo::conversations::insert(&mut *tx, id, user_id, &scenario.id).await?;
                    repo::conversations::insert_turn(
                        &mut *tx,
                        &repo::conversations::NewTurn {
                            conversation_id: id,
                            turn_index: 0,
                            user_id,
                            role: "partner",
                            text: &scenario.opening_line,
                            attempt_id: None,
                            recasts: &json!([]),
                            latency_ms: None,
                        },
                    )
                    .await?;
                    tx.commit().await?;
                    Ok((201, self.conversation_view(&row).await?))
                }
            })
            .await?;
        if status == 201
            && let Some(id) = body["id"].as_str().and_then(|s| Uuid::parse_str(s).ok())
        {
            let core = Arc::clone(self);
            tokio::spawn(async move {
                core.speak_turn(user_id, id, 0, None).await;
            });
        }
        Ok((status, body))
    }

    /// `GET /v1/conversations/{id}`.
    pub async fn get_conversation(&self, user_id: Uuid, id: Uuid) -> CoreResult<Value> {
        let c = self.owned_conversation(user_id, id).await?;
        self.conversation_view(&c).await
    }

    /// `POST /v1/conversations/{id}/turns` (and `stream.start` without an attempt):
    /// create the learner turn and its attempt. `409 invalid_state` unless the
    /// conversation is `active` with no learner turn pending.
    pub async fn create_turn(
        self: &Arc<Self>,
        user_id: Uuid,
        conversation_id: Uuid,
        audio: Option<AudioDescriptor>,
        idempotency_key: Option<&str>,
    ) -> CoreResult<TurnCreated> {
        let c = self.owned_conversation(user_id, conversation_id).await?;
        let gate = self.recording_gate(user_id).await?;
        let mime = match &audio {
            None => "audio/wav",
            Some(a) => {
                if a.size_bytes == Some(0)
                    || a.size_bytes.is_some_and(|n| n > self.cfg.max_audio_bytes)
                {
                    return Err(CoreError::field(
                        "/audio/size_bytes",
                        "out_of_range",
                        "Recordings are 1 byte to 2 MiB.",
                    ));
                }
                validate::audio_content_type(&a.content_type).ok_or_else(|| {
                    CoreError::with_detail(
                        ErrorCode::UnsupportedMediaType,
                        "Send WebM/Opus, Ogg/Opus or WAV audio.",
                    )
                })?
            }
        };
        let scenario = self.scenario(&c.scenario_id)?.clone();
        let fp = sha256(
            format!(
                "turn|{conversation_id}|{mime}|{:?}",
                audio.as_ref().and_then(|a| a.size_bytes)
            )
            .as_bytes(),
        );
        let (_, created) = self
            .idempotent_json(user_id, idempotency_key, fp, |attempt_id| async move {
                let mut tx = self.pool.begin().await?;
                let Some(conv) = repo::conversations::lock(&mut *tx, conversation_id).await? else {
                    return Err(CoreError::new(ErrorCode::NotFound));
                };
                if conv.status != "active" {
                    return Err(CoreError::with_detail(
                        ErrorCode::InvalidState,
                        "The conversation is not waiting for you to speak.",
                    ));
                }
                let mut turns = repo::conversations::turns(&mut *tx, conversation_id).await?;
                if let Some(last) = turns.last()
                    && last.role == "learner"
                {
                    let failed = match last.attempt_id {
                        Some(a) => repo::attempts::get(&mut *tx, a)
                            .await?
                            .is_none_or(|r| r.status == "failed"),
                        None => true,
                    };
                    if !failed {
                        return Err(CoreError::with_detail(
                            ErrorCode::InvalidState,
                            "Your previous turn is still being processed.",
                        ));
                    }
                    repo::conversations::delete_turn(&mut *tx, conversation_id, last.turn_index)
                        .await?;
                    turns.pop();
                }
                let learner_turns = turns.iter().filter(|t| t.role == "learner").count();
                let next = turns.last().map_or(0, |t| t.turn_index) + 1;
                if learner_turns >= usize::from(scenario.max_learner_turns)
                    || u32::try_from(next).unwrap_or(u32::MAX) >= MAX_CONVERSATION_TURNS
                {
                    return Err(CoreError::with_detail(
                        ErrorCode::InvalidState,
                        "This conversation has no turns left; end it to see your summary.",
                    ));
                }
                self.consume_usage(user_id, UsageKind::ConversationTurns, 1)
                    .await?;
                let (item_id,): (Uuid,) =
                    sqlx::query_as("SELECT id FROM items WHERE content_id = $1")
                        .bind(SYSTEM_TURN_ITEM)
                        .fetch_one(&mut *tx)
                        .await?;
                let prefix = format!("audio/{user_id}/{attempt_id}/");
                repo::attempts::insert(
                    &mut *tx,
                    &repo::attempts::NewAttempt {
                        id: attempt_id,
                        user_id,
                        item_id,
                        session_id: None,
                        audio_key: &prefix,
                        audio_mime: mime,
                        audio_retain_until: self.retain_until(gate.keep_audio),
                        task: Some("conversation_turn"),
                    },
                )
                .await?;
                repo::conversations::insert_turn(
                    &mut *tx,
                    &repo::conversations::NewTurn {
                        conversation_id,
                        turn_index: next,
                        user_id,
                        role: "learner",
                        text: "",
                        attempt_id: Some(attempt_id),
                        recasts: &json!([]),
                        latency_ms: None,
                    },
                )
                .await?;
                tx.commit().await?;
                let upload = match &audio {
                    None => None,
                    Some(a) => {
                        let put = self
                            .blobs
                            .presign_put(
                                &original_key(&prefix),
                                mime,
                                a.size_bytes.unwrap_or(self.cfg.max_audio_bytes),
                                self.cfg.upload_url_ttl,
                            )
                            .await
                            .map_err(CoreError::internal)?;
                        Some(UploadTarget {
                            method: "PUT".to_owned(),
                            url: put.url,
                            headers: put.headers,
                            expires_at: put.expires_at,
                        })
                    }
                };
                Ok((
                    201,
                    TurnCreated {
                        turn_index: u32::try_from(next).unwrap_or(0),
                        attempt_id,
                        upload,
                    },
                ))
            })
            .await?;
        Ok(created)
    }

    /// `GET /v1/conversations/{id}/turns/{index}/audio`: 24 kHz WAV of a partner turn.
    pub async fn turn_audio(&self, user_id: Uuid, id: Uuid, index: i16) -> CoreResult<Bytes> {
        self.owned_conversation(user_id, id).await?;
        let key = repo::conversations::turn(&self.pool, id, index)
            .await?
            .and_then(|t| t.audio_key)
            .ok_or_else(|| CoreError::new(ErrorCode::NotFound))?;
        self.blobs
            .get(&key)
            .await
            .map_err(CoreError::internal)?
            .ok_or_else(|| CoreError::new(ErrorCode::NotFound))
    }

    /// Scenario words that bias the ASR for a conversation turn.
    pub(crate) async fn conversation_hint(
        &self,
        user_id: Uuid,
        conversation_id: Uuid,
    ) -> CoreResult<Option<String>> {
        let c = self.owned_conversation(user_id, conversation_id).await?;
        Ok(self
            .p3
            .scenarios
            .get(&c.scenario_id)
            .map(|s| s.target_words.join(" "))
            .filter(|h| !h.is_empty()))
    }

    /// Synthesise a partner turn, store it, set its latency and push it with `audio_url`.
    async fn speak_turn(
        &self,
        user_id: Uuid,
        conversation_id: Uuid,
        index: i16,
        since: Option<Instant>,
    ) {
        let Some(tts) = self.p3.tts.clone() else {
            return;
        };
        let Ok(Some(turn)) = repo::conversations::turn(&self.pool, conversation_id, index).await
        else {
            return;
        };
        let accent = repo::users::get_profile(&self.pool, user_id)
            .await
            .ok()
            .flatten()
            .map(|p| p.target_accent)
            .unwrap_or_else(|| "us".into());
        let req = clearspeak_tts::TtsRequest {
            text: turn.text.clone(),
            voice: None,
            accent: if accent == "uk" {
                clearspeak_domain::Accent::Uk
            } else {
                clearspeak_domain::Accent::Us
            },
            speed: 1.0,
            timeout_ms: u64::try_from(self.cfg.tts_timeout.as_millis()).unwrap_or(u64::MAX),
        };
        let audio = match tokio::time::timeout(self.cfg.tts_timeout, tts.synthesize(&req)).await {
            Ok(Ok(a)) => a,
            other => {
                tracing::warn!(%conversation_id, index, outcome = ?other.map(|r| r.err()), "tts failed");
                self.notifier.notify(
                    user_id,
                    AttemptUpdate::StreamError {
                        code: ErrorCode::TtsUnavailable,
                        detail: "The partner's voice is unavailable; read the reply instead."
                            .into(),
                    },
                );
                return;
            }
        };
        let key = turn_audio_key(user_id, conversation_id, index);
        if let Err(e) = self
            .blobs
            .put(&key, Bytes::from(audio.to_wav_bytes()), "audio/wav")
            .await
        {
            tracing::warn!(%conversation_id, error = %e, "storing partner audio failed");
            return;
        }
        let latency = since.map(|s| i32::try_from(s.elapsed().as_millis()).unwrap_or(i32::MAX));
        if let Ok(Some(t)) =
            repo::conversations::set_turn_audio(&self.pool, conversation_id, index, &key, latency)
                .await
        {
            self.notifier.notify(
                user_id,
                AttemptUpdate::ConversationTurn {
                    conversation_id,
                    turn: turn_json(conversation_id, &t),
                },
            );
        }
    }

    fn set_status_notify(&self, user_id: Uuid, conversation_id: Uuid, s: ConversationStatus) {
        self.notifier.notify(
            user_id,
            AttemptUpdate::ConversationStatus {
                conversation_id,
                status: s,
            },
        );
    }

    async fn partner_reply(&self, req: &PartnerRequest) -> PartnerReply {
        for attempt in 0..2 {
            match tokio::time::timeout(self.cfg.partner_timeout, self.p3.partner.reply(req)).await {
                Ok(Ok(r)) if clearspeak_conversation::check_reply(req, &r).is_ok() => return r,
                other => {
                    tracing::warn!(attempt, outcome = ?other.map(|r| r.err()), "partner reply refused")
                }
            }
        }
        let wrap_up = req.learner_turns_left == 0;
        PartnerReply {
            text: if wrap_up {
                FALLBACK_WRAP_UP
            } else {
                FALLBACK_LINE
            }
            .to_owned(),
            recasts: Vec::new(),
            wrap_up,
        }
    }

    /// A learner turn was scored: transcript, partner reply text, then partner audio.
    pub(crate) async fn on_learner_turn_scored(
        self: Arc<Self>,
        user_id: Uuid,
        conversation_id: Uuid,
        attempt_id: Uuid,
        result: FreeSpeechResult,
    ) {
        if let Err(e) = self
            .partner_turn(user_id, conversation_id, attempt_id, result)
            .await
        {
            tracing::error!(%conversation_id, error = %e, "partner turn failed");
            if let Ok(Some(_)) = repo::conversations::set_status(
                &self.pool,
                conversation_id,
                &["partner_turn"],
                "active",
            )
            .await
            {
                self.set_status_notify(user_id, conversation_id, ConversationStatus::Active);
            }
        }
    }

    async fn partner_turn(
        &self,
        user_id: Uuid,
        conversation_id: Uuid,
        attempt_id: Uuid,
        result: FreeSpeechResult,
    ) -> CoreResult<()> {
        let started = Instant::now();
        let Some(learner) = repo::conversations::turn_by_attempt(&self.pool, attempt_id).await?
        else {
            return Ok(());
        };
        repo::conversations::set_turn_text(
            &self.pool,
            conversation_id,
            learner.turn_index,
            &result.transcript,
        )
        .await?;
        let Some(conv) = repo::conversations::set_status(
            &self.pool,
            conversation_id,
            &["active"],
            "partner_turn",
        )
        .await?
        else {
            return Ok(()); // ended or abandoned meanwhile
        };
        self.set_status_notify(user_id, conversation_id, ConversationStatus::PartnerTurn);
        let turns = repo::conversations::turns(&self.pool, conversation_id).await?;
        if let Some(t) = turns.iter().find(|t| t.turn_index == learner.turn_index) {
            self.notifier.notify(
                user_id,
                AttemptUpdate::ConversationTurn {
                    conversation_id,
                    turn: turn_json(conversation_id, t),
                },
            );
        }
        let scenario = self.scenario(&conv.scenario_id)?.clone();
        let profile = repo::users::get_profile(&self.pool, user_id).await?;
        let learner_turns = turns.iter().filter(|t| t.role == "learner").count();
        let left = usize::from(scenario.max_learner_turns).saturating_sub(learner_turns);
        let next = turns.last().map_or(0, |t| t.turn_index) + 1;
        let left = if u32::try_from(next + 1).unwrap_or(u32::MAX) >= MAX_CONVERSATION_TURNS {
            0
        } else {
            left
        };
        let mut weak: Vec<WeakWord> = result
            .words
            .iter()
            .filter_map(|w| w.score.as_ref())
            .filter(|s| s.score_0_100 < 70)
            .map(|s| WeakWord {
                word: s.text.clone(),
                skill_id: s
                    .phones
                    .iter()
                    .filter(|p| p.error.is_some())
                    .find_map(|p| SkillId::from_str(&format!("phone:{}", p.expected)).ok()),
                score_0_100: s.score_0_100,
            })
            .collect();
        weak.sort_by_key(|w| w.score_0_100);
        weak.dedup_by(|a, b| a.word == b.word);
        weak.truncate(3);
        let history: Vec<HistoryTurn> = turns
            .iter()
            .filter(|t| t.turn_index != learner.turn_index)
            .map(|t| HistoryTurn {
                role: if t.role == "learner" {
                    TurnRole::Learner
                } else {
                    TurnRole::Partner
                },
                text: t.text.clone(),
            })
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .take(HISTORY_TURNS)
            .rev()
            .collect();
        let req = PartnerRequest {
            scenario: scenario.clone(),
            history,
            learner_text: result.transcript.clone(),
            weak_words: weak,
            l1: profile.as_ref().and_then(|p| p.l1.clone()),
            level: profile
                .as_ref()
                .and_then(|p| p.level.as_deref())
                .and_then(|l| serde_json::from_value(Value::String(l.to_owned())).ok()),
            learner_turns_left: u8::try_from(left).unwrap_or(u8::MAX),
        };
        let reply = self.partner_reply(&req).await;
        let recasts: Vec<Recast> = reply.recasts.clone();
        let partner = repo::conversations::insert_turn(
            &self.pool,
            &repo::conversations::NewTurn {
                conversation_id,
                turn_index: next,
                user_id,
                role: "partner",
                text: &reply.text,
                attempt_id: None,
                recasts: &serde_json::to_value(&recasts).map_err(CoreError::internal)?,
                latency_ms: None,
            },
        )
        .await?;
        self.notifier.notify(
            user_id,
            AttemptUpdate::ConversationTurn {
                conversation_id,
                turn: turn_json(conversation_id, &partner),
            },
        );
        self.speak_turn(user_id, conversation_id, next, Some(started))
            .await;
        if reply.wrap_up || left == 0 {
            self.finish(user_id, conversation_id, &["partner_turn"])
                .await?;
        } else if repo::conversations::set_status(
            &self.pool,
            conversation_id,
            &["partner_turn"],
            "active",
        )
        .await?
        .is_some()
        {
            self.set_status_notify(user_id, conversation_id, ConversationStatus::Active);
        }
        Ok(())
    }

    async fn summary(&self, c: &ConversationRow) -> CoreResult<ConversationSummary> {
        let turns = repo::conversations::turns(&self.pool, c.id).await?;
        let mut learner_turns = 0u32;
        let mut speaking_ms = 0u64;
        let mut words = 0u32;
        let mut intel = Vec::new();
        let mut weak: Vec<(u8, String)> = Vec::new();
        for t in turns.iter().filter(|t| t.role == "learner") {
            let Some(a) = t.attempt_id else { continue };
            let Some(row) = repo::freespeech::get(&self.pool, a).await? else {
                continue;
            };
            let Ok(r) = serde_json::from_value::<FreeSpeechResult>(row.result) else {
                continue;
            };
            learner_turns += 1;
            speaking_ms += u64::from(r.duration_ms);
            words += u32::try_from(r.words.len()).unwrap_or(0);
            if let Some(i) = r.intelligibility.filter(|i| i.reliable) {
                intel.push(u32::from(i.score_0_100));
            }
            weak.extend(
                r.words
                    .iter()
                    .filter_map(|w| w.score.as_ref())
                    .filter(|s| s.score_0_100 < 70)
                    .map(|s| (s.score_0_100, s.text.clone())),
            );
        }
        weak.sort();
        let mut focus: Vec<String> = Vec::new();
        for (_, w) in weak {
            if !focus.contains(&w) {
                focus.push(w);
            }
            if focus.len() == 3 {
                break;
            }
        }
        let scenario = self.scenario(&c.scenario_id)?;
        let text = if learner_turns == 0 {
            // Ended before the learner said anything: no praise, nothing to review.
            "You stopped before saying anything, so there is nothing to review yet.".to_owned()
        } else if focus.is_empty() {
            "Well done: you kept the conversation going. Try a harder scenario next.".to_owned()
        } else {
            let quoted: Vec<String> = focus.iter().map(|w| format!("\"{w}\"")).collect();
            format!(
                "Good conversation. Next time, practice {} slowly before you speak.",
                quoted.join(" and ")
            )
        };
        let avg = (!intel.is_empty())
            .then(|| u8::try_from(intel.iter().sum::<u32>() / intel.len() as u32).unwrap_or(100));
        Ok(ConversationSummary {
            conversation_id: c.id,
            learner_turns,
            speaking_s: u32::try_from(speaking_ms / 1000).unwrap_or(u32::MAX),
            words_spoken: words,
            average_intelligibility_0_100: avg,
            focus_words: focus,
            skills_practiced: scenario.target_skills.clone(),
            text,
            source: CoachSource::Template,
        })
    }

    /// End (from `from` statuses), store the summary, publish `conversation.ended`.
    async fn finish(
        &self,
        user_id: Uuid,
        id: Uuid,
        from: &[&str],
    ) -> CoreResult<Option<ConversationSummary>> {
        let Some(c) = repo::conversations::set_status(&self.pool, id, from, "ended").await? else {
            return Ok(None);
        };
        let s = self.summary(&c).await?;
        repo::conversations::set_summary(
            &self.pool,
            id,
            &serde_json::to_value(&s).map_err(CoreError::internal)?,
        )
        .await?;
        self.set_status_notify(user_id, id, ConversationStatus::Ended);
        let duration_s = c
            .ended_at
            .map(|e| u32::try_from((e - c.started_at).whole_seconds().max(0)).unwrap_or(0))
            .unwrap_or(0);
        self.publish(Event::ConversationEnded(ConversationEnded {
            user_id,
            conversation_id: id,
            scenario_id: c.scenario_id.clone(),
            learner_turns: s.learner_turns,
            duration_s,
            ts: OffsetDateTime::now_utc(),
        }))
        .await;
        Ok(Some(s))
    }

    /// `POST /v1/conversations/{id}/end` (idempotent).
    pub async fn end_conversation(
        &self,
        user_id: Uuid,
        id: Uuid,
    ) -> CoreResult<ConversationSummary> {
        let c = self.owned_conversation(user_id, id).await?;
        if let Some(s) = c.summary.clone() {
            return serde_json::from_value(s).map_err(CoreError::internal);
        }
        if let Some(s) = self
            .finish(user_id, id, &["active", "partner_turn"])
            .await?
        {
            return Ok(s);
        }
        // Abandoned (or ended by a concurrent call): summarise what is there.
        let c = self.owned_conversation(user_id, id).await?;
        match c.summary.clone() {
            Some(s) => serde_json::from_value(s).map_err(CoreError::internal),
            None => {
                let s = self.summary(&c).await?;
                if status_of(&c.status) == ConversationStatus::Abandoned {
                    repo::conversations::set_summary(
                        &self.pool,
                        id,
                        &serde_json::to_value(&s).map_err(CoreError::internal)?,
                    )
                    .await?;
                }
                Ok(s)
            }
        }
    }

    /// Partner turn text length guard used by tests.
    pub fn conversation_status_str(s: ConversationStatus) -> &'static str {
        status_str(s)
    }

    /// Wait helper for callers that poll (tests): how long the partner may take.
    pub fn partner_budget(&self) -> Duration {
        self.cfg.partner_timeout + self.cfg.tts_timeout
    }
}
