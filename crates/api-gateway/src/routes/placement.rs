//! `/v1/placement` (P2-BE-1): start, current step, answers.

use axum::Json;
use axum::body::Bytes;
use axum::extract::rejection::{BytesRejection, PathRejection};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use clearspeak_core::placement::{PlacementAnswerRequest, PlacementStepView};

use crate::app::AppState;
use crate::auth::Authed;
use crate::problem::ApiError;
use crate::routes::sessions::idempotency_key;
use crate::routes::{body_error, json_body, path_uuid};

/// `POST /v1/placement`.
pub async fn start(
    State(st): State<AppState>,
    auth: Authed,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let idem = idempotency_key(&headers)?;
    let (code, view) = st
        .core
        .start_placement(auth.principal.user_id, idem.as_deref())
        .await?;
    Ok((
        StatusCode::from_u16(code).unwrap_or(StatusCode::CREATED),
        Json(view),
    )
        .into_response())
}

/// `GET /v1/placement/{placement_id}`.
pub async fn get_one(
    State(st): State<AppState>,
    auth: Authed,
    id: Result<Path<String>, PathRejection>,
) -> Result<Json<PlacementStepView>, ApiError> {
    Ok(Json(
        st.core
            .get_placement(auth.principal.user_id, path_uuid(id)?)
            .await?,
    ))
}

/// `POST /v1/placement/{placement_id}/answers`.
pub async fn answer(
    State(st): State<AppState>,
    auth: Authed,
    id: Result<Path<String>, PathRejection>,
    headers: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> Result<Json<PlacementStepView>, ApiError> {
    let id = path_uuid(id)?;
    let body = body.map_err(body_error)?;
    let req: PlacementAnswerRequest = json_body(&headers, &body, &["application/json"])?;
    Ok(Json(
        st.core
            .answer_placement(auth.principal.user_id, id, req)
            .await?,
    ))
}
