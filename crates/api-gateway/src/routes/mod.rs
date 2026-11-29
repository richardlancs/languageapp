//! Route handlers: parse, call core, render. No business logic here.

pub mod attempts;
pub mod auth;
pub mod courses;
pub mod items;
pub mod me;
pub mod mobile;
pub mod oauth;
pub mod phase3;
pub mod placement;
pub mod progress;
pub mod sessions;

use axum::Json;
use axum::extract::rejection::BytesRejection;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use bytes::Bytes;
use clearspeak_core::{CoreError, ErrorCode};
use serde::de::DeserializeOwned;
use serde_json::json;

use crate::app::AppState;
use crate::problem::ApiError;

/// The bare media type of a request.
pub(crate) fn media_type(headers: &HeaderMap) -> String {
    headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        .map(|v| v.trim().to_ascii_lowercase())
        .unwrap_or_default()
}

/// Map a body-read failure.
pub(crate) fn body_error(e: BytesRejection) -> ApiError {
    if e.status() == StatusCode::PAYLOAD_TOO_LARGE {
        ApiError::new(ErrorCode::PayloadTooLarge, "Request body too large.")
    } else {
        ApiError::new(ErrorCode::BadRequest, "Could not read the request body.")
    }
}

/// Parse JSON: 415 for another media type, 400 for invalid JSON, 422 when the
/// JSON does not have the expected shape.
pub(crate) fn json_body<T: DeserializeOwned>(
    headers: &HeaderMap,
    body: &Bytes,
    accept: &[&str],
) -> Result<T, ApiError> {
    let mt = media_type(headers);
    if !accept.contains(&mt.as_str()) {
        return Err(ApiError::new(
            ErrorCode::UnsupportedMediaType,
            format!("Send {}.", accept.join(" or ")),
        ));
    }
    let value: serde_json::Value = serde_json::from_slice(body)
        .map_err(|_| ApiError::new(ErrorCode::BadRequest, "Request body is not valid JSON."))?;
    serde_json::from_value(value)
        .map_err(|e| ApiError(CoreError::field("", "invalid", &e.to_string())))
}

/// Path UUID, or `400 bad_request`.
pub(crate) fn path_uuid(
    p: Result<Path<String>, axum::extract::rejection::PathRejection>,
) -> Result<uuid::Uuid, ApiError> {
    p.ok()
        .and_then(|Path(s)| uuid::Uuid::parse_str(&s).ok())
        .ok_or_else(|| ApiError::new(ErrorCode::BadRequest, "Path parameter must be a UUID."))
}

/// `GET /v1/config`: public feature flags (no authentication).
pub async fn public_config(State(st): State<AppState>) -> Json<serde_json::Value> {
    Json(json!({
        "oauth": {
            "google": st.core.oidc_enabled("google"),
            "apple": st.core.oidc_enabled("apple"),
        },
        "push": {
            "web": st.core.web_push_public_key().is_some(),
            "web_push_public_key": st.core.web_push_public_key(),
        },
        "locales": clearspeak_domain::UiLocale::ALL.iter().map(|l| l.as_str()).collect::<Vec<_>>(),
        "billing": st.core.billing_configured(),
    }))
}

/// `GET /healthz`.
pub async fn health(State(st): State<AppState>) -> Response {
    match sqlx_ping(&st).await {
        true => Json(json!({ "status": "ok" })).into_response(),
        false => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "status": "db_unavailable" })),
        )
            .into_response(),
    }
}

async fn sqlx_ping(st: &AppState) -> bool {
    st.core.pool().acquire().await.is_ok()
}

/// `PUT /_dev/blobs/{token}`: completes a presigned upload against the in-memory
/// blob store. Mounted only when that store is in use (local dev, tests).
pub async fn dev_blob_put(
    State(st): State<AppState>,
    Path(token): Path<String>,
    headers: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> Result<StatusCode, ApiError> {
    let store = st
        .dev_blobs
        .as_ref()
        .ok_or_else(|| ApiError(CoreError::new(ErrorCode::NotFound)))?;
    let body = body.map_err(body_error)?;
    let ct = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    match store.accept_presigned_put(&token, ct, body) {
        Ok(()) => Ok(StatusCode::OK),
        Err(413) => Err(ApiError::new(
            ErrorCode::PayloadTooLarge,
            "Upload exceeds the presigned size.",
        )),
        Err(_) => Err(ApiError::new(
            ErrorCode::Forbidden,
            "Invalid or expired upload URL.",
        )),
    }
}
