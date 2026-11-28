//! `POST /v1/attempts`, `POST /v1/attempts/{id}/upload-complete`, `GET /v1/attempts/{id}`.

use axum::Json;
use axum::body::Bytes;
use axum::extract::rejection::PathRejection;
use axum::extract::{FromRequest, Multipart, Path, Request, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use clearspeak_core::attempts::{CreateAttemptRequest, MultipartAttempt};
use clearspeak_core::views::AttemptView;
use clearspeak_core::{CoreError, ErrorCode};

use crate::app::AppState;
use crate::auth::Authed;
use crate::problem::ApiError;
use crate::routes::{body_error, json_body, media_type, path_uuid};

fn status(code: u16) -> StatusCode {
    StatusCode::from_u16(code).unwrap_or(StatusCode::OK)
}

fn multipart_error(e: axum::extract::multipart::MultipartError) -> ApiError {
    if e.status() == StatusCode::PAYLOAD_TOO_LARGE {
        ApiError::new(
            ErrorCode::PayloadTooLarge,
            "Recordings are limited to 2 MiB.",
        )
    } else {
        ApiError::new(ErrorCode::BadRequest, "Malformed multipart body.")
    }
}

async fn read_multipart(mut mp: Multipart) -> Result<MultipartAttempt, ApiError> {
    let (mut item_id, mut session_id, mut audio) = (None, None, None);
    while let Some(field) = mp.next_field().await.map_err(multipart_error)? {
        match field.name() {
            Some("item_id") => item_id = Some(field.text().await.map_err(multipart_error)?),
            Some("session_id") => session_id = Some(field.text().await.map_err(multipart_error)?),
            Some("audio") => {
                let ct = field
                    .content_type()
                    .unwrap_or("application/octet-stream")
                    .to_owned();
                audio = Some((ct, field.bytes().await.map_err(multipart_error)?));
            }
            _ => {}
        }
    }
    let item_id = item_id
        .and_then(|s| uuid::Uuid::parse_str(s.trim()).ok())
        .ok_or_else(|| {
            ApiError(CoreError::field(
                "/item_id",
                "required",
                "item_id must be a UUID.",
            ))
        })?;
    let session_id = match session_id.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(s) => Some(uuid::Uuid::parse_str(s).map_err(|_| {
            ApiError(CoreError::field(
                "/session_id",
                "invalid_format",
                "Must be a UUID.",
            ))
        })?),
    };
    let (content_type, bytes) = audio.ok_or_else(|| {
        ApiError(CoreError::field(
            "/audio",
            "required",
            "Attach the recording as `audio`.",
        ))
    })?;
    Ok(MultipartAttempt {
        item_id,
        session_id,
        content_type,
        bytes,
    })
}

/// `POST /v1/attempts` (JSON for the presigned flow, multipart for direct upload).
pub async fn create(
    State(st): State<AppState>,
    auth: Authed,
    req: Request,
) -> Result<Response, ApiError> {
    let idem = match req.headers().get("idempotency-key") {
        None => None,
        Some(v) => Some(
            v.to_str()
                .map_err(|_| {
                    ApiError::new(ErrorCode::BadRequest, "Idempotency-Key must be ASCII.")
                })?
                .to_owned(),
        ),
    };
    let user_id = auth.principal.user_id;
    let created = if media_type(req.headers()) == "multipart/form-data" {
        let mp = Multipart::from_request(req, &st)
            .await
            .map_err(|_| ApiError::new(ErrorCode::BadRequest, "Malformed multipart body."))?;
        let body = read_multipart(mp).await?;
        st.core
            .create_attempt_multipart(user_id, body, idem.as_deref())
            .await?
    } else {
        let headers = req.headers().clone();
        let bytes = Bytes::from_request(req, &st).await.map_err(body_error)?;
        let body: CreateAttemptRequest = json_body(&headers, &bytes, &["application/json"])?;
        st.core
            .create_attempt_presigned(user_id, body, idem.as_deref())
            .await?
    };
    Ok((status(created.status), Json(created.body)).into_response())
}

/// `POST /v1/attempts/{attempt_id}/upload-complete`.
pub async fn upload_complete(
    State(st): State<AppState>,
    auth: Authed,
    id: Result<Path<String>, PathRejection>,
) -> Result<Response, ApiError> {
    let (code, view) = st
        .core
        .complete_upload(auth.principal.user_id, path_uuid(id)?)
        .await?;
    Ok((status(code), Json(view)).into_response())
}

/// `GET /v1/attempts/{attempt_id}`.
pub async fn get_one(
    State(st): State<AppState>,
    auth: Authed,
    id: Result<Path<String>, PathRejection>,
) -> Result<Json<AttemptView>, ApiError> {
    Ok(Json(
        st.core
            .get_attempt(auth.principal.user_id, path_uuid(id)?)
            .await?,
    ))
}

/// `GET /v1/attempts/{attempt_id}/prosody`.
pub async fn prosody(
    State(st): State<AppState>,
    auth: Authed,
    id: Result<Path<String>, PathRejection>,
) -> Result<Json<clearspeak_domain::ProsodyDetail>, ApiError> {
    Ok(Json(
        st.core
            .get_prosody(auth.principal.user_id, path_uuid(id)?)
            .await?,
    ))
}

/// `GET /v1/attempts/{attempt_id}/coach`.
pub async fn coach(
    State(st): State<AppState>,
    auth: Authed,
    id: Result<Path<String>, PathRejection>,
) -> Result<Json<clearspeak_domain::CoachMessage>, ApiError> {
    Ok(Json(
        st.core
            .get_coach(auth.principal.user_id, path_uuid(id)?)
            .await?,
    ))
}
