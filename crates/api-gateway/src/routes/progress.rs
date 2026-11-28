//! `/v1/progress/*` (P2-BE-1): summary, skills, skill history, activity.

use std::collections::HashMap;

use axum::Json;
use axum::extract::rejection::{PathRejection, QueryRejection};
use axum::extract::{Path, Query, State};
use clearspeak_core::ErrorCode;
use clearspeak_core::progress::{Activity, ProgressSummary, SkillHistory, SkillProgressList};

use crate::app::AppState;
use crate::auth::Authed;
use crate::problem::ApiError;

type Params = Result<Query<HashMap<String, String>>, QueryRejection>;

fn params(q: Params) -> Result<HashMap<String, String>, ApiError> {
    q.map(|Query(m)| m)
        .map_err(|_| ApiError::new(ErrorCode::BadRequest, "Malformed query string."))
}

/// `GET /v1/progress/summary?tz=`.
pub async fn summary(
    State(st): State<AppState>,
    auth: Authed,
    q: Params,
) -> Result<Json<ProgressSummary>, ApiError> {
    let q = params(q)?;
    Ok(Json(
        st.core
            .progress_summary(auth.principal.user_id, q.get("tz").map(String::as_str))
            .await?,
    ))
}

/// `GET /v1/progress/skills`.
pub async fn skills(
    State(st): State<AppState>,
    auth: Authed,
) -> Result<Json<SkillProgressList>, ApiError> {
    Ok(Json(st.core.progress_skills(auth.principal.user_id).await?))
}

/// `GET /v1/progress/skills/{skill_id}/history?days=&tz=`.
pub async fn history(
    State(st): State<AppState>,
    auth: Authed,
    skill: Result<Path<String>, PathRejection>,
    q: Params,
) -> Result<Json<SkillHistory>, ApiError> {
    let Path(skill) = skill
        .map_err(|_| ApiError::new(ErrorCode::BadRequest, "Path parameter must be a skill ID."))?;
    let q = params(q)?;
    Ok(Json(
        st.core
            .skill_history(
                auth.principal.user_id,
                &skill,
                q.get("days").map(String::as_str),
                q.get("tz").map(String::as_str),
            )
            .await?,
    ))
}

/// `GET /v1/progress/activity?days=&tz=`.
pub async fn activity(
    State(st): State<AppState>,
    auth: Authed,
    q: Params,
) -> Result<Json<Activity>, ApiError> {
    let q = params(q)?;
    Ok(Json(
        st.core
            .progress_activity(
                auth.principal.user_id,
                q.get("days").map(String::as_str),
                q.get("tz").map(String::as_str),
            )
            .await?,
    ))
}
