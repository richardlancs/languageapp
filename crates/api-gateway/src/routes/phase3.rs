//! Phase 3 HTTP routes: free speech, intelligibility trend, scenarios and
//! conversations, weekly reports and goals, plans and billing, data requests.
//! Parse, call core, render; no business logic.

use std::collections::HashMap;

use axum::Json;
use axum::body::Bytes;
use axum::extract::rejection::{BytesRejection, PathRejection, QueryRejection};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use clearspeak_core::conversation::{CreateTurnRequest, StartConversationRequest};
use clearspeak_core::dsar::DsarRequest;
use clearspeak_core::reports::GoalRequest;
use clearspeak_core::{CoreError, ErrorCode};
use clearspeak_domain::BillingInterval;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::app::AppState;
use crate::auth::{Authed, AuthedAllowPending};
use crate::problem::ApiError;
use crate::routes::{body_error, json_body, path_uuid};

type Params = Result<Query<HashMap<String, String>>, QueryRejection>;

fn params(q: Params) -> Result<HashMap<String, String>, ApiError> {
    q.map(|Query(m)| m)
        .map_err(|_| ApiError::new(ErrorCode::BadRequest, "Malformed query string."))
}

fn idem(headers: &HeaderMap) -> Result<Option<String>, ApiError> {
    match headers.get("idempotency-key") {
        None => Ok(None),
        Some(v) => match v.to_str() {
            Ok(s) if (8..=128).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_graphic()) => {
                Ok(Some(s.to_owned()))
            }
            _ => Err(ApiError::new(
                ErrorCode::BadRequest,
                "Idempotency-Key must be 8 to 128 printable characters.",
            )),
        },
    }
}

fn status(code: u16) -> StatusCode {
    StatusCode::from_u16(code).unwrap_or(StatusCode::OK)
}

fn body(b: Result<Bytes, BytesRejection>) -> Result<Bytes, ApiError> {
    b.map_err(body_error)
}

/// `GET /v1/attempts/{attempt_id}/free-speech`.
pub async fn free_speech(
    State(st): State<AppState>,
    auth: Authed,
    id: Result<Path<String>, PathRejection>,
) -> Result<Json<clearspeak_domain::FreeSpeechResult>, ApiError> {
    Ok(Json(
        st.core
            .get_free_speech(auth.principal.user_id, path_uuid(id)?)
            .await?,
    ))
}

/// `GET /v1/progress/intelligibility?tz=&days=`.
pub async fn intelligibility(
    State(st): State<AppState>,
    auth: Authed,
    q: Params,
) -> Result<Json<Value>, ApiError> {
    let q = params(q)?;
    Ok(Json(
        st.core
            .intelligibility_trend(
                auth.principal.user_id,
                q.get("tz").map(String::as_str),
                q.get("days").map(String::as_str),
            )
            .await?,
    ))
}

/// `GET /v1/scenarios`.
pub async fn scenarios(State(st): State<AppState>, auth: Authed) -> Result<Json<Value>, ApiError> {
    let s = st.core.list_scenarios(auth.principal.user_id).await?;
    Ok(Json(json!({ "scenarios": s })))
}

/// `POST /v1/conversations`.
pub async fn start_conversation(
    State(st): State<AppState>,
    auth: Authed,
    headers: HeaderMap,
    b: Result<Bytes, BytesRejection>,
) -> Result<Response, ApiError> {
    let key = idem(&headers)?;
    let req: StartConversationRequest = json_body(&headers, &body(b)?, &["application/json"])?;
    let (code, v) = st
        .core
        .start_conversation(auth.principal.user_id, req, key.as_deref())
        .await?;
    Ok((status(code), Json(v)).into_response())
}

/// `GET /v1/conversations/{conversation_id}`.
pub async fn get_conversation(
    State(st): State<AppState>,
    auth: Authed,
    id: Result<Path<String>, PathRejection>,
) -> Result<Json<Value>, ApiError> {
    Ok(Json(
        st.core
            .get_conversation(auth.principal.user_id, path_uuid(id)?)
            .await?,
    ))
}

/// `POST /v1/conversations/{conversation_id}/turns`.
pub async fn create_turn(
    State(st): State<AppState>,
    auth: Authed,
    id: Result<Path<String>, PathRejection>,
    headers: HeaderMap,
    b: Result<Bytes, BytesRejection>,
) -> Result<Response, ApiError> {
    let id = path_uuid(id)?;
    let key = idem(&headers)?;
    let req: CreateTurnRequest = json_body(&headers, &body(b)?, &["application/json"])?;
    let t = st
        .core
        .create_turn(auth.principal.user_id, id, req.audio, key.as_deref())
        .await?;
    Ok((StatusCode::CREATED, Json(t)).into_response())
}

/// `GET /v1/conversations/{conversation_id}/turns/{turn_index}/audio`.
pub async fn turn_audio(
    State(st): State<AppState>,
    auth: Authed,
    p: Result<Path<(String, String)>, PathRejection>,
) -> Result<Response, ApiError> {
    let (cid, idx) = p
        .ok()
        .and_then(|Path((c, i))| {
            Some((
                uuid::Uuid::parse_str(&c).ok()?,
                i.parse::<i16>().ok().filter(|i| (0..=40).contains(i))?,
            ))
        })
        .ok_or_else(|| {
            ApiError::new(ErrorCode::BadRequest, "Bad conversation ID or turn index.")
        })?;
    let wav = st.core.turn_audio(auth.principal.user_id, cid, idx).await?;
    Ok((
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "audio/wav"),
            (header::CACHE_CONTROL, "private, max-age=3600"),
        ],
        wav,
    )
        .into_response())
}

/// `POST /v1/conversations/{conversation_id}/end`.
pub async fn end_conversation(
    State(st): State<AppState>,
    auth: Authed,
    id: Result<Path<String>, PathRejection>,
) -> Result<Json<clearspeak_domain::ConversationSummary>, ApiError> {
    Ok(Json(
        st.core
            .end_conversation(auth.principal.user_id, path_uuid(id)?)
            .await?,
    ))
}

/// `GET /v1/reports/weekly`.
pub async fn list_reports(
    State(st): State<AppState>,
    auth: Authed,
    q: Params,
) -> Result<Json<clearspeak_core::reports::WeeklyReportPage>, ApiError> {
    let q = params(q)?;
    Ok(Json(
        st.core
            .list_reports(
                auth.principal.user_id,
                q.get("limit").map(String::as_str),
                q.get("cursor").map(String::as_str),
            )
            .await?,
    ))
}

/// `GET /v1/reports/weekly/{week}`.
pub async fn get_report(
    State(st): State<AppState>,
    auth: Authed,
    week: Result<Path<String>, PathRejection>,
) -> Result<Json<Value>, ApiError> {
    let Ok(Path(week)) = week else {
        return Err(ApiError::new(ErrorCode::BadRequest, "Bad week."));
    };
    Ok(Json(
        st.core.get_report(auth.principal.user_id, &week).await?,
    ))
}

/// `GET /v1/goals/current`.
pub async fn get_goal(State(st): State<AppState>, auth: Authed) -> Result<Json<Value>, ApiError> {
    let g = st.core.current_goal(auth.principal.user_id).await?;
    Ok(Json(serde_json::to_value(g).unwrap_or(Value::Null)))
}

/// `PUT /v1/goals/current`.
pub async fn put_goal(
    State(st): State<AppState>,
    auth: Authed,
    headers: HeaderMap,
    b: Result<Bytes, BytesRejection>,
) -> Result<Json<clearspeak_domain::WeeklyGoal>, ApiError> {
    let req: GoalRequest = json_body(&headers, &body(b)?, &["application/json"])?;
    Ok(Json(st.core.set_goal(auth.principal.user_id, req).await?))
}

/// `GET /v1/plans?region=` (public).
pub async fn plans(State(st): State<AppState>, q: Params) -> Result<Json<Value>, ApiError> {
    let q = params(q)?;
    let plans = st.core.plans(q.get("region").map(String::as_str))?;
    Ok(Json(json!({ "plans": plans })))
}

/// `GET /v1/billing/entitlements`.
pub async fn entitlements(
    State(st): State<AppState>,
    auth: Authed,
) -> Result<Json<clearspeak_domain::EntitlementState>, ApiError> {
    Ok(Json(st.core.entitlements(auth.principal.user_id).await?))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CheckoutBody {
    plan_id: String,
    interval: BillingInterval,
    #[serde(default)]
    region: Option<String>,
}

/// The web origin the provider redirects back to: the request's `Origin` when it is
/// an allowed origin, else the first allowed origin. Never a caller-chosen URL.
fn return_base(st: &AppState, headers: &HeaderMap) -> Result<String, ApiError> {
    let allowed = &st.cfg.allowed_origins;
    let origin = headers
        .get(header::ORIGIN)
        .and_then(|v| v.to_str().ok())
        .map(|o| o.trim_end_matches('/'));
    match origin {
        Some(o) if allowed.iter().any(|a| a == o) => Ok(o.to_owned()),
        _ => allowed
            .first()
            .cloned()
            .ok_or_else(|| ApiError::new(ErrorCode::Forbidden, "Billing is not available.")),
    }
}

/// `POST /v1/billing/checkout`.
pub async fn checkout(
    State(st): State<AppState>,
    auth: Authed,
    headers: HeaderMap,
    b: Result<Bytes, BytesRejection>,
) -> Result<Response, ApiError> {
    let _ = idem(&headers)?;
    let req: CheckoutBody = json_body(&headers, &body(b)?, &["application/json"])?;
    if req.plan_id != "plus" {
        return Err(ApiError(CoreError::field(
            "/plan_id",
            "invalid_value",
            "Only plus can be bought.",
        )));
    }
    if let Some(r) = &req.region
        && !(r == "default" || (r.len() == 2 && r.bytes().all(|c| c.is_ascii_uppercase())))
    {
        return Err(ApiError(CoreError::field(
            "/region",
            "invalid_format",
            "ISO 3166 alpha-2 or default.",
        )));
    }
    let base = return_base(&st, &headers)?;
    let url = st
        .core
        .checkout(
            auth.principal.user_id,
            req.interval,
            req.region.as_deref(),
            &base,
        )
        .await?;
    Ok((StatusCode::CREATED, Json(json!({ "url": url }))).into_response())
}

/// `POST /v1/billing/portal`.
pub async fn portal(
    State(st): State<AppState>,
    auth: Authed,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let base = return_base(&st, &headers)?;
    let url = st
        .core
        .billing_portal(auth.principal.user_id, &base)
        .await?;
    Ok((StatusCode::CREATED, Json(json!({ "url": url }))).into_response())
}

/// `POST /v1/billing/webhooks/stripe`: signature-authenticated only (no session, no
/// CSRF, its own small body limit). Same outcomes as `clearspeak_billing::http`, as
/// problem+json without detail on failure, and it publishes `subscription.updated` for
/// an applied change.
pub async fn stripe_webhook(
    State(st): State<AppState>,
    headers: HeaderMap,
    b: Result<Bytes, BytesRejection>,
) -> Result<Response, ApiError> {
    let refused = || ApiError(CoreError::new(ErrorCode::BadRequest));
    let payload = b.map_err(|_| refused())?;
    let sig = headers
        .get("stripe-signature")
        .and_then(|v| v.to_str().ok())
        .ok_or_else(refused)?;
    let received = || (StatusCode::OK, Json(json!({ "received": true }))).into_response();
    match st
        .core
        .billing()
        .handle_webhook(&payload, sig, time::OffsetDateTime::now_utc())
        .await
    {
        Ok(clearspeak_billing::WebhookOutcome::Applied {
            event_id,
            user_id,
            plan_id,
            status,
        }) => {
            st.core
                .subscription_changed(user_id, &event_id, plan_id, status)
                .await;
            Ok(received())
        }
        // Not processable yet: a non-2xx makes the provider retry.
        Ok(clearspeak_billing::WebhookOutcome::Deferred(_)) => {
            Err(ApiError(CoreError::new(ErrorCode::InvalidState)))
        }
        Ok(_) => Ok(received()),
        Err(
            clearspeak_billing::BillingError::BadSignature(_)
            | clearspeak_billing::BillingError::BadEvent(_),
        ) => Err(refused()),
        Err(e) => Err(ApiError(CoreError::internal(e))),
    }
}

/// `GET /v1/me/dsar`.
pub async fn dsar_list(
    State(st): State<AppState>,
    AuthedAllowPending(auth): AuthedAllowPending,
) -> Result<Json<Value>, ApiError> {
    let jobs = st.core.dsar_list(auth.principal.user_id).await?;
    Ok(Json(json!({ "jobs": jobs })))
}

/// `POST /v1/me/dsar`.
pub async fn dsar_create(
    State(st): State<AppState>,
    auth: Authed,
    headers: HeaderMap,
    b: Result<Bytes, BytesRejection>,
) -> Result<Response, ApiError> {
    let _ = idem(&headers)?;
    let req: DsarRequest = json_body(&headers, &body(b)?, &["application/json"])?;
    let job = st
        .core
        .dsar_create(auth.principal.user_id, auth.principal.session_id, req)
        .await?;
    Ok((StatusCode::ACCEPTED, Json(job)).into_response())
}

/// `GET /v1/me/dsar/{job_id}`.
pub async fn dsar_get(
    State(st): State<AppState>,
    auth: Authed,
    id: Result<Path<String>, PathRejection>,
) -> Result<Json<clearspeak_core::dsar::DsarJobView>, ApiError> {
    Ok(Json(
        st.core
            .dsar_get(auth.principal.user_id, path_uuid(id)?)
            .await?,
    ))
}

/// `POST /v1/me/dsar/{job_id}/cancel`.
pub async fn dsar_cancel(
    State(st): State<AppState>,
    AuthedAllowPending(auth): AuthedAllowPending,
    id: Result<Path<String>, PathRejection>,
) -> Result<Json<clearspeak_core::dsar::DsarJobView>, ApiError> {
    Ok(Json(
        st.core
            .dsar_cancel(auth.principal.user_id, path_uuid(id)?)
            .await?,
    ))
}

/// `GET /v1/me/dsar/{job_id}/download`: `302` to a 5-minute presigned URL.
pub async fn dsar_download(
    State(st): State<AppState>,
    auth: Authed,
    id: Result<Path<String>, PathRejection>,
) -> Result<Response, ApiError> {
    let url = st
        .core
        .dsar_download(auth.principal.user_id, path_uuid(id)?)
        .await?;
    Ok((
        StatusCode::FOUND,
        [
            (header::LOCATION, url),
            (header::CACHE_CONTROL, "no-store".to_owned()),
        ],
    )
        .into_response())
}
