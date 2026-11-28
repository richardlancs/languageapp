//! `GET /v1/items`, `GET /v1/items/{item_id}`.

use axum::Json;
use axum::extract::rejection::{PathRejection, QueryRejection};
use axum::extract::{Path, Query, State};
use clearspeak_core::ErrorCode;
use clearspeak_core::items::ItemQuery;
use clearspeak_core::views::{ItemPage, ItemView};

use crate::app::AppState;
use crate::auth::Authed;
use crate::problem::ApiError;
use crate::routes::path_uuid;

/// `GET /v1/items`.
pub async fn list(
    State(st): State<AppState>,
    _auth: Authed,
    q: Result<Query<ItemQuery>, QueryRejection>,
) -> Result<Json<ItemPage>, ApiError> {
    let Query(q) =
        q.map_err(|_| ApiError::new(ErrorCode::BadRequest, "Malformed query string."))?;
    Ok(Json(st.core.list_items(q).await?))
}

/// `GET /v1/items/{item_id}`.
pub async fn get_one(
    State(st): State<AppState>,
    _auth: Authed,
    id: Result<Path<String>, PathRejection>,
) -> Result<Json<ItemView>, ApiError> {
    Ok(Json(st.core.get_item(path_uuid(id)?).await?))
}
