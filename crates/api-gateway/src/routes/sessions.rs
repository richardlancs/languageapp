//! `/v1/sessions` (P2-BE-1): start, get, next, skip, end.

use axum::Json;
use axum::body::Bytes;
use axum::extract::rejection::{BytesRejection, PathRejection};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use clearspeak_core::ErrorCode;
use clearspeak_core::sessions::{SessionNextView, SessionView, StartSessionRequest};
use clearspeak_domain::SessionSummary;

use crate::app::AppState;
use crate::auth::Authed;
use crate::problem::ApiError;
use crate::routes::{body_error, json_body, path_uuid};

/// The `Idempotency-Key` header, if any.
pub(crate) fn idempotency_key(headers: &HeaderMap) -> Result<Option<String>, ApiError> {
    match headers.get("idempotency-key") {
        None => Ok(None),
        Some(v) => v
            .to_str()
            .map(|s| Some(s.to_owned()))
            .map_err(|_| ApiError::new(ErrorCode::BadRequest, "Idempotency-Key must be ASCII.")),
    }
}

/// `POST /v1/sessions`.
pub async fn start(
    State(st): State<AppState>,
    auth: Authed,
    headers: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> Result<Response, ApiError> {
    let idem = idempotency_key(&headers)?;
    let body = body.map_err(body_error)?;
    let req: StartSessionRequest = json_body(&headers, &body, &["application/json"])?;
    let (code, view) = st
        .core
        .start_session(auth.principal.user_id, req, idem.as_deref())
        .await?;
    Ok((
        StatusCode::from_u16(code).unwrap_or(StatusCode::CREATED),
        Json(view),
    )
        .into_response())
}

/// `GET /v1/sessions/{session_id}`.
pub async fn get_one(
    State(st): State<AppState>,
    auth: Authed,
    id: Result<Path<String>, PathRejection>,
) -> Result<Json<SessionView>, ApiError> {
    Ok(Json(
        st.core
            .get_session(auth.principal.user_id, path_uuid(id)?)
            .await?,
    ))
}

/// `GET /v1/sessions/{session_id}/next`.
pub async fn next(
    State(st): State<AppState>,
    auth: Authed,
    id: Result<Path<String>, PathRejection>,
) -> Result<Json<SessionNextView>, ApiError> {
    Ok(Json(
        st.core
            .next_session_item(auth.principal.user_id, path_uuid(id)?)
            .await?,
    ))
}

/// `POST /v1/sessions/{session_id}/skip`.
pub async fn skip(
    State(st): State<AppState>,
    auth: Authed,
    id: Result<Path<String>, PathRejection>,
) -> Result<Json<SessionNextView>, ApiError> {
    Ok(Json(
        st.core
            .skip_session_item(auth.principal.user_id, path_uuid(id)?)
            .await?,
    ))
}

/// `POST /v1/sessions/{session_id}/end`.
pub async fn end(
    State(st): State<AppState>,
    auth: Authed,
    id: Result<Path<String>, PathRejection>,
) -> Result<Json<SessionSummary>, ApiError> {
    Ok(Json(
        st.core
            .end_session(auth.principal.user_id, path_uuid(id)?)
            .await?,
    ))
}
