//! `GET /v1/progress/summary|skills` (`x-stub: true` until Phase 2).

use axum::Json;
use axum::extract::State;
use clearspeak_core::progress::{ProgressSummary, SkillProgressList};

use crate::app::AppState;
use crate::auth::Authed;
use crate::problem::ApiError;

/// `GET /v1/progress/summary`: real attempt counts, the rest placeholders.
pub async fn summary(
    State(st): State<AppState>,
    auth: Authed,
) -> Result<Json<ProgressSummary>, ApiError> {
    Ok(Json(
        st.core.progress_summary(auth.principal.user_id).await?,
    ))
}

/// `GET /v1/progress/skills`: empty until the learner model exists.
pub async fn skills(
    State(st): State<AppState>,
    auth: Authed,
) -> Result<Json<SkillProgressList>, ApiError> {
    Ok(Json(st.core.progress_skills(auth.principal.user_id).await?))
}
