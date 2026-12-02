//! `GET/PATCH /v1/me`.

use axum::Json;
use axum::extract::State;
use axum::extract::rejection::BytesRejection;
use axum::http::HeaderMap;
use bytes::Bytes;
use clearspeak_core::views::MeView;

use crate::app::AppState;
use crate::auth::{Authed, AuthedAllowPending};
use crate::problem::ApiError;
use crate::routes::{body_error, json_body};

/// `GET /v1/me`.
pub async fn get_me(
    State(st): State<AppState>,
    AuthedAllowPending(auth): AuthedAllowPending,
) -> Result<Json<MeView>, ApiError> {
    Ok(Json(st.core.me(auth.principal.user_id).await?))
}

/// `PATCH /v1/me` (`application/merge-patch+json`; plain JSON is accepted too).
pub async fn patch_me(
    State(st): State<AppState>,
    auth: Authed,
    headers: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> Result<Json<MeView>, ApiError> {
    let value: serde_json::Value = json_body(
        &headers,
        &body.map_err(body_error)?,
        &["application/merge-patch+json", "application/json"],
    )?;
    // Native clients do not exist yet; record every decision as `web` until they send a platform.
    Ok(Json(
        st.core
            .patch_me(auth.principal.user_id, value, "web")
            .await?,
    ))
}
