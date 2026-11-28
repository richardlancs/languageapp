//! `GET /v1/auth/oauth/{provider}/start|callback` (OIDC code + PKCE).
//! Providers without `OAUTH_<NAME>_CLIENT_ID` / `_REDIRECT_URL` answer `404 not_found`.

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use clearspeak_core::{CoreError, ErrorCode};
use serde::Deserialize;

use crate::app::AppState;
use crate::auth::{OAUTH_STATE_COOKIE, cookie, session_cookies};
use crate::problem::ApiError;

/// `start` query.
#[derive(Debug, Deserialize)]
pub struct StartQuery {
    /// In-app path to land on after login.
    pub return_to: Option<String>,
}

/// `callback` query.
#[derive(Debug, Deserialize)]
pub struct CallbackQuery {
    /// Authorization code.
    pub code: Option<String>,
    /// State.
    pub state: Option<String>,
    /// Provider error (`access_denied`, ...).
    pub error: Option<String>,
}

fn state_cookie(value: &str, max_age: u32, secure: bool) -> Option<HeaderValue> {
    let sec = if secure { "; Secure" } else { "" };
    HeaderValue::from_str(&format!(
        "{OAUTH_STATE_COOKIE}={value}; Path=/v1/auth/oauth; HttpOnly; SameSite=Lax; Max-Age={max_age}{sec}"
    ))
    .ok()
}

fn redirect(location: &str) -> Result<Response, ApiError> {
    let loc = HeaderValue::from_str(location).map_err(|e| ApiError(CoreError::internal(e)))?;
    let mut res = StatusCode::FOUND.into_response();
    res.headers_mut().insert(header::LOCATION, loc);
    res.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok(res)
}

/// `GET /v1/auth/oauth/{provider}/start`: 302 to the provider.
pub async fn start(
    State(st): State<AppState>,
    Path(provider): Path<String>,
    q: Result<Query<StartQuery>, axum::extract::rejection::QueryRejection>,
) -> Result<Response, ApiError> {
    let Query(q) =
        q.map_err(|_| ApiError::new(ErrorCode::BadRequest, "Malformed query string."))?;
    let s = st.core.oidc_start(&provider, q.return_to).await?;
    let mut res = redirect(&s.authorization_url)?;
    if let Some(c) = state_cookie(&s.state, 600, st.cfg.cookie_secure) {
        res.headers_mut().append(header::SET_COOKIE, c);
    }
    Ok(res)
}

/// `GET /v1/auth/oauth/{provider}/callback`: sets the session and 302s into the web app.
pub async fn callback(
    State(st): State<AppState>,
    Path(provider): Path<String>,
    headers: HeaderMap,
    q: Result<Query<CallbackQuery>, axum::extract::rejection::QueryRejection>,
) -> Result<Response, ApiError> {
    // The state cookie is single-use: clear it whether or not sign-in succeeded.
    let secure = st.cfg.cookie_secure;
    let mut res = match callback_inner(st, Path(provider), headers, q).await {
        Ok(r) => r,
        Err(e) => e.into_response(),
    };
    if let Some(c) = state_cookie("", 0, secure) {
        res.headers_mut().append(header::SET_COOKIE, c);
    }
    Ok(res)
}

async fn callback_inner(
    st: AppState,
    Path(provider): Path<String>,
    headers: HeaderMap,
    q: Result<Query<CallbackQuery>, axum::extract::rejection::QueryRejection>,
) -> Result<Response, ApiError> {
    if !st.core.oidc_enabled(&provider) {
        return Err(ApiError::new(
            ErrorCode::NotFound,
            "This sign-in provider is not enabled.",
        ));
    }
    let Query(q) =
        q.map_err(|_| ApiError::new(ErrorCode::BadRequest, "Malformed query string."))?;
    if q.error.is_some() {
        return Err(ApiError::new(
            ErrorCode::InvalidCredentials,
            "Sign-in was cancelled or refused.",
        ));
    }
    let (code, state) = (q.code.unwrap_or_default(), q.state.unwrap_or_default());
    let bound = cookie(&headers, OAUTH_STATE_COOKIE);
    let (issued, return_to) = st
        .core
        .oidc_finish(&provider, &code, &state, bound.as_deref())
        .await?;
    let mut res = redirect(&format!(
        "{}{}",
        st.cfg.web_base_url.trim_end_matches('/'),
        return_to
    ))?;
    for c in session_cookies(
        &issued.token,
        &issued.csrf_token,
        issued.max_age_secs,
        st.cfg.cookie_secure,
    ) {
        res.headers_mut().append(header::SET_COOKIE, c);
    }
    Ok(res)
}
