//! `POST /v1/auth/register|login|logout`.

use axum::Json;
use axum::extract::State;
use axum::extract::rejection::BytesRejection;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use bytes::Bytes;
use clearspeak_core::auth::{ClientCtx, Issued, LoginRequest, RegisterRequest};
use clearspeak_core::{CoreError, ErrorCode};

use crate::app::AppState;
use crate::auth::{ClientKey, TokenSource, clear_session_cookies, csrf_ok, session_cookies, token};
use crate::problem::ApiError;
use crate::routes::{body_error, json_body};

/// A session response with `Set-Cookie` for `cs_session` and `cs_csrf`.
pub(crate) fn session_response(status: StatusCode, issued: Issued, secure: bool) -> Response {
    let mut res = (status, Json(&issued.session)).into_response();
    for c in session_cookies(
        &issued.token,
        &issued.csrf_token,
        issued.max_age_secs,
        secure,
    ) {
        res.headers_mut().append(header::SET_COOKIE, c);
    }
    res.headers_mut().insert(
        header::CACHE_CONTROL,
        axum::http::HeaderValue::from_static("no-store"),
    );
    res
}

/// `POST /v1/auth/register`.
pub async fn register(
    State(st): State<AppState>,
    ClientKey(ip): ClientKey,
    headers: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> Result<Response, ApiError> {
    let req: RegisterRequest =
        json_body(&headers, &body.map_err(body_error)?, &["application/json"])?;
    let issued = st
        .core
        .register(
            req,
            &ClientCtx {
                client_key: ip,
                source: "web",
            },
        )
        .await?;
    Ok(session_response(
        StatusCode::CREATED,
        issued,
        st.cfg.cookie_secure,
    ))
}

/// `POST /v1/auth/login`.
pub async fn login(
    State(st): State<AppState>,
    ClientKey(ip): ClientKey,
    headers: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> Result<Response, ApiError> {
    let req: LoginRequest = json_body(&headers, &body.map_err(body_error)?, &["application/json"])?;
    let issued = st
        .core
        .login(
            req,
            &ClientCtx {
                client_key: ip,
                source: "web",
            },
        )
        .await?;
    Ok(session_response(
        StatusCode::OK,
        issued,
        st.cfg.cookie_secure,
    ))
}

/// `POST /v1/auth/logout`: revokes the presented token (idempotent) and clears cookies.
pub async fn logout(State(st): State<AppState>, headers: HeaderMap) -> Result<Response, ApiError> {
    let (tok, source) =
        token(&headers).ok_or_else(|| ApiError(CoreError::new(ErrorCode::Unauthenticated)))?;
    if let Some(p) = st.core.authenticate(&tok).await? {
        if source == TokenSource::Cookie && !csrf_ok(&headers, &p) {
            return Err(ApiError::new(
                ErrorCode::Forbidden,
                "Missing or invalid CSRF token.",
            ));
        }
    }
    st.core.logout(&tok).await?;
    let mut res = StatusCode::NO_CONTENT.into_response();
    for c in clear_session_cookies(st.cfg.cookie_secure) {
        res.headers_mut().append(header::SET_COOKIE, c);
    }
    Ok(res)
}
