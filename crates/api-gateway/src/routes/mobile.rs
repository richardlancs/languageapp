//! Phase 4: drill packs, offline attempt batches, devices, reminders and native Apple sign-in.

use std::collections::HashMap;

use axum::Json;
use axum::body::Bytes;
use axum::extract::rejection::{PathRejection, QueryRejection};
use axum::extract::{Multipart, Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use clearspeak_core::devices::{DeviceView, RegisterDeviceRequest, ReminderSettings};
use clearspeak_core::drillpack::{DrillPackQuery, DrillPackView};
use clearspeak_core::offline::{OfflineAttemptIn, OfflineAudio, OfflineResult};
use clearspeak_core::{CoreError, ErrorCode};
use serde::Deserialize;
use uuid::Uuid;

use crate::app::AppState;
use crate::auth::{Authed, ClientKey};
use crate::problem::ApiError;
use crate::routes::auth::session_response;
use crate::routes::{body_error, json_body, path_uuid};

/// `GET /v1/drill-packs`.
pub async fn drill_pack(
    State(st): State<AppState>,
    auth: Authed,
    q: Result<Query<DrillPackQuery>, QueryRejection>,
) -> Result<Response, ApiError> {
    let Query(q) =
        q.map_err(|_| ApiError::new(ErrorCode::BadRequest, "Malformed query string."))?;
    let pack: DrillPackView = st.core.drill_pack(auth.principal.user_id, q).await?;
    let mut res = Json(pack).into_response();
    // The audio URLs are presigned for this learner.
    res.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    Ok(res)
}

/// Total body of a batch: 20 recordings of up to 2 MiB, plus the JSON part.
pub const BATCH_BODY_LIMIT: usize = 20 * 2 * 1024 * 1024 + 256 * 1024;

fn multipart_error(e: axum::extract::multipart::MultipartError) -> ApiError {
    if e.status() == StatusCode::PAYLOAD_TOO_LARGE {
        ApiError::new(ErrorCode::PayloadTooLarge, "Batch body too large.")
    } else {
        ApiError::new(ErrorCode::BadRequest, "Malformed multipart body.")
    }
}

/// `POST /v1/attempts/batch`.
pub async fn attempts_batch(
    State(st): State<AppState>,
    auth: Authed,
    mut mp: Multipart,
) -> Result<Response, ApiError> {
    let mut attempts: Option<Vec<OfflineAttemptIn>> = None;
    let mut audio: HashMap<Uuid, OfflineAudio> = HashMap::new();
    while let Some(field) = mp.next_field().await.map_err(multipart_error)? {
        let name = field.name().unwrap_or_default().to_owned();
        if name == "attempts" {
            if attempts.is_some() {
                return Err(ApiError::new(
                    ErrorCode::BadRequest,
                    "Send the `attempts` part once.",
                ));
            }
            let text = field.bytes().await.map_err(multipart_error)?;
            let value: serde_json::Value = serde_json::from_slice(&text).map_err(|_| {
                ApiError::new(ErrorCode::BadRequest, "`attempts` is not valid JSON.")
            })?;
            attempts =
                Some(serde_json::from_value(value).map_err(|e| {
                    ApiError(CoreError::field("/attempts", "invalid", &e.to_string()))
                })?);
        } else if let Some(id) = name
            .strip_prefix("audio_")
            .and_then(|s| Uuid::parse_str(s).ok())
        {
            let content_type = field
                .content_type()
                .unwrap_or("application/octet-stream")
                .to_owned();
            let bytes = field.bytes().await.map_err(multipart_error)?;
            if audio.len() >= clearspeak_core::offline::MAX_BATCH {
                return Err(ApiError::new(
                    ErrorCode::BadRequest,
                    "Too many audio parts.",
                ));
            }
            audio.insert(
                id,
                OfflineAudio {
                    content_type,
                    bytes,
                },
            );
        }
    }
    let attempts = attempts.ok_or_else(|| {
        ApiError(CoreError::field(
            "/attempts",
            "required",
            "Send the `attempts` JSON part.",
        ))
    })?;
    let results: Vec<OfflineResult> = st
        .core
        .submit_offline_batch(auth.principal.user_id, attempts, audio)
        .await?;
    Ok((StatusCode::OK, Json(results)).into_response())
}

/// `POST /v1/devices`.
pub async fn register_device(
    State(st): State<AppState>,
    auth: Authed,
    headers: HeaderMap,
    body: Result<Bytes, axum::extract::rejection::BytesRejection>,
) -> Result<Response, ApiError> {
    let req: RegisterDeviceRequest =
        json_body(&headers, &body.map_err(body_error)?, &["application/json"])?;
    let (code, view) = st.core.register_device(auth.principal.user_id, req).await?;
    Ok((
        StatusCode::from_u16(code).unwrap_or(StatusCode::OK),
        Json(view),
    )
        .into_response())
}

/// `GET /v1/devices`.
pub async fn list_devices(
    State(st): State<AppState>,
    auth: Authed,
) -> Result<Json<serde_json::Value>, ApiError> {
    let devices: Vec<DeviceView> = st.core.list_devices(auth.principal.user_id).await?;
    Ok(Json(serde_json::json!({ "devices": devices })))
}

/// `DELETE /v1/devices/{device_id}`.
pub async fn delete_device(
    State(st): State<AppState>,
    auth: Authed,
    id: Result<Path<String>, PathRejection>,
) -> Result<StatusCode, ApiError> {
    st.core
        .delete_device(auth.principal.user_id, path_uuid(id)?)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `GET /v1/me/reminders`.
pub async fn get_reminders(
    State(st): State<AppState>,
    auth: Authed,
) -> Result<Json<ReminderSettings>, ApiError> {
    Ok(Json(st.core.get_reminders(auth.principal.user_id).await?))
}

/// `PUT /v1/me/reminders`.
pub async fn put_reminders(
    State(st): State<AppState>,
    auth: Authed,
    headers: HeaderMap,
    body: Result<Bytes, axum::extract::rejection::BytesRejection>,
) -> Result<Json<ReminderSettings>, ApiError> {
    let req: ReminderSettings =
        json_body(&headers, &body.map_err(body_error)?, &["application/json"])?;
    Ok(Json(
        st.core.put_reminders(auth.principal.user_id, req).await?,
    ))
}

/// Body of `POST /v1/auth/apple/native`.
#[derive(Debug, Deserialize)]
pub struct AppleNativeRequest {
    /// The identity token (JWT) from the Sign in with Apple sheet.
    pub identity_token: String,
    /// The raw nonce the app passed (hashed) to the sheet.
    pub nonce: String,
}

/// `POST /v1/auth/apple/native`.
pub async fn apple_native(
    State(st): State<AppState>,
    ClientKey(ip): ClientKey,
    headers: HeaderMap,
    body: Result<Bytes, axum::extract::rejection::BytesRejection>,
) -> Result<Response, ApiError> {
    // Disabled providers answer 404 before the body is looked at.
    if !st.core.oidc_enabled("apple") {
        return Err(ApiError::new(
            ErrorCode::NotFound,
            "This sign-in provider is not enabled.",
        ));
    }
    let req: AppleNativeRequest =
        json_body(&headers, &body.map_err(body_error)?, &["application/json"])?;
    let issued = st
        .core
        .apple_native_sign_in(&req.identity_token, &req.nonce, &ip)
        .await?;
    Ok(session_response(
        StatusCode::OK,
        issued,
        st.cfg.cookie_secure,
    ))
}
