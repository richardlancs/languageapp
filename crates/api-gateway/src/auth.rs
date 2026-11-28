//! Session extraction, CSRF double-submit, cookies and client keys.

use std::net::SocketAddr;

use axum::extract::{ConnectInfo, FromRequestParts};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue, Method, header};
use clearspeak_core::auth::Principal;
use clearspeak_core::security::ct_eq;
use clearspeak_core::{CoreError, ErrorCode};

use crate::app::AppState;
use crate::problem::ApiError;

/// Session cookie.
pub const SESSION_COOKIE: &str = "cs_session";
/// CSRF cookie (readable by JS, echoed in `X-CSRF-Token`).
pub const CSRF_COOKIE: &str = "cs_csrf";
/// CSRF header.
pub const CSRF_HEADER: &str = "x-csrf-token";
/// OAuth state-binding cookie.
pub const OAUTH_STATE_COOKIE: &str = "cs_oauth_state";

/// Value of cookie `name` across all `Cookie` headers.
pub fn cookie(headers: &HeaderMap, name: &str) -> Option<String> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|kv| kv.trim().split_once('='))
        .find(|(k, _)| *k == name)
        .map(|(_, v)| v.trim().to_owned())
}

/// Where the token came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenSource {
    /// `Authorization: Bearer`.
    Bearer,
    /// `cs_session` cookie.
    Cookie,
}

/// The raw session token on a request, if any.
pub fn token(headers: &HeaderMap) -> Option<(String, TokenSource)> {
    if let Some(v) = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
    {
        let (scheme, rest) = v.split_once(' ')?;
        return scheme
            .eq_ignore_ascii_case("bearer")
            .then(|| (rest.trim().to_owned(), TokenSource::Bearer));
    }
    cookie(headers, SESSION_COOKIE).map(|t| (t, TokenSource::Cookie))
}

fn is_unsafe(m: &Method) -> bool {
    !matches!(*m, Method::GET | Method::HEAD | Method::OPTIONS)
}

/// Double-submit check: header equals cookie, and both match the session's CSRF hash.
pub fn csrf_ok(headers: &HeaderMap, principal: &Principal) -> bool {
    let (Some(h), Some(c)) = (
        headers.get(CSRF_HEADER).and_then(|v| v.to_str().ok()),
        cookie(headers, CSRF_COOKIE),
    ) else {
        return false;
    };
    ct_eq(h.as_bytes(), c.as_bytes()) && principal.csrf_matches(h)
}

/// An authenticated request. Cookie-authenticated unsafe requests must pass CSRF.
#[derive(Debug, Clone)]
pub struct Authed {
    /// The caller.
    pub principal: Principal,
    /// Token source.
    pub source: TokenSource,
    /// The raw token (for logout).
    pub token: String,
}

impl FromRequestParts<AppState> for Authed {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let unauth = || ApiError(CoreError::new(ErrorCode::Unauthenticated));
        let (token, source) = token(&parts.headers).ok_or_else(unauth)?;
        let principal = state.core.authenticate(&token).await?.ok_or_else(unauth)?;
        if source == TokenSource::Cookie
            && is_unsafe(&parts.method)
            && !csrf_ok(&parts.headers, &principal)
        {
            return Err(ApiError::new(
                ErrorCode::Forbidden,
                "Missing or invalid CSRF token.",
            ));
        }
        Ok(Authed {
            principal,
            source,
            token,
        })
    }
}

/// Rate-limit key for the client: the peer IP (forwarding headers are not
/// trusted in Phase 1, which runs without a proxy).
#[derive(Debug, Clone)]
pub struct ClientKey(pub String);

impl<S: Send + Sync> FromRequestParts<S> for ClientKey {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Self::Rejection> {
        let ip = parts
            .extensions
            .get::<ConnectInfo<SocketAddr>>()
            .map(|c| c.0.ip().to_string())
            .unwrap_or_else(|| "local".to_owned());
        Ok(ClientKey(ip))
    }
}

/// `Set-Cookie` values for a new session.
pub fn session_cookies(token: &str, csrf: &str, max_age: u64, secure: bool) -> Vec<HeaderValue> {
    let sec = if secure { "; Secure" } else { "" };
    [
        format!("{SESSION_COOKIE}={token}; Path=/; HttpOnly; SameSite=Lax; Max-Age={max_age}{sec}"),
        format!("{CSRF_COOKIE}={csrf}; Path=/; SameSite=Lax; Max-Age={max_age}{sec}"),
    ]
    .into_iter()
    .filter_map(|c| HeaderValue::from_str(&c).ok())
    .collect()
}

/// `Set-Cookie` values that clear the session.
pub fn clear_session_cookies(secure: bool) -> Vec<HeaderValue> {
    let sec = if secure { "; Secure" } else { "" };
    [
        format!("{SESSION_COOKIE}=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0{sec}"),
        format!("{CSRF_COOKIE}=; Path=/; SameSite=Lax; Max-Age=0{sec}"),
    ]
    .into_iter()
    .filter_map(|c| HeaderValue::from_str(&c).ok())
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_cookies_and_bearer() {
        let mut h = HeaderMap::new();
        h.insert(
            header::COOKIE,
            HeaderValue::from_static("a=1; cs_session=tok; cs_csrf=c"),
        );
        assert_eq!(cookie(&h, "cs_csrf").as_deref(), Some("c"));
        assert_eq!(token(&h), Some(("tok".into(), TokenSource::Cookie)));
        h.insert(
            header::AUTHORIZATION,
            HeaderValue::from_static("Bearer abc"),
        );
        assert_eq!(token(&h), Some(("abc".into(), TokenSource::Bearer)));
        h.insert(header::AUTHORIZATION, HeaderValue::from_static("Basic abc"));
        assert_eq!(token(&h), None);
    }
}
