//! API 1.4 courses: `GET /v1/courses`, `GET /v1/courses/{course_id}`,
//! `POST /v1/lessons/{lesson_id}/start`, `GET /v1/me/practice-words`.

use std::collections::HashMap;

use axum::Json;
use axum::extract::rejection::{PathRejection, QueryRejection};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use clearspeak_core::ErrorCode;
use clearspeak_core::courses::{CourseDetailView, CourseListView, PracticeWordList};

use crate::app::AppState;
use crate::auth::Authed;
use crate::problem::ApiError;
use crate::routes::sessions::idempotency_key;

fn path_id(p: Result<Path<String>, PathRejection>, what: &str) -> Result<String, ApiError> {
    p.map(|Path(s)| s).map_err(|_| {
        ApiError::new(
            ErrorCode::BadRequest,
            format!("Path parameter must be a {what} ID."),
        )
    })
}

/// `GET /v1/courses`.
pub async fn list(
    State(st): State<AppState>,
    auth: Authed,
) -> Result<Json<CourseListView>, ApiError> {
    Ok(Json(st.core.list_courses(auth.principal.user_id).await?))
}

/// `GET /v1/courses/{course_id}`.
pub async fn get_one(
    State(st): State<AppState>,
    auth: Authed,
    id: Result<Path<String>, PathRejection>,
) -> Result<Json<CourseDetailView>, ApiError> {
    let id = path_id(id, "course")?;
    Ok(Json(st.core.get_course(auth.principal.user_id, &id).await?))
}

/// `POST /v1/lessons/{lesson_id}/start` (no body).
pub async fn start_lesson(
    State(st): State<AppState>,
    auth: Authed,
    headers: HeaderMap,
    id: Result<Path<String>, PathRejection>,
) -> Result<Response, ApiError> {
    let id = path_id(id, "lesson")?;
    let idem = idempotency_key(&headers)?;
    let (code, view) = st
        .core
        .start_lesson(auth.principal.user_id, &id, idem.as_deref())
        .await?;
    Ok((
        StatusCode::from_u16(code).unwrap_or(StatusCode::CREATED),
        Json(view),
    )
        .into_response())
}

/// `GET /v1/me/practice-words?limit=`.
pub async fn practice_words(
    State(st): State<AppState>,
    auth: Authed,
    q: Result<Query<HashMap<String, String>>, QueryRejection>,
) -> Result<Json<PracticeWordList>, ApiError> {
    let Query(q) =
        q.map_err(|_| ApiError::new(ErrorCode::BadRequest, "Malformed query string."))?;
    Ok(Json(
        st.core
            .practice_words(auth.principal.user_id, q.get("limit").map(String::as_str))
            .await?,
    ))
}
