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
        authenticate(parts, state, false).await
    }
}

/// Like [`Authed`], but also accepts an account whose deletion is scheduled (grace period).
/// Only for `GET /v1/me`, listing and cancelling deletion requests.
#[derive(Debug, Clone)]
pub struct AuthedAllowPending(pub Authed);

impl FromRequestParts<AppState> for AuthedAllowPending {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        authenticate(parts, state, true)
            .await
            .map(AuthedAllowPending)
    }
}

async fn authenticate(
    parts: &Parts,
    state: &AppState,
    allow_pending: bool,
) -> Result<Authed, ApiError> {
    let unauth = || ApiError(CoreError::new(ErrorCode::Unauthenticated));
    let (token, source) = token(&parts.headers).ok_or_else(unauth)?;
    let principal = if allow_pending {
        state.core.authenticate_allow_pending(&token).await?
    } else {
        state.core.authenticate(&token).await?
    }
    .ok_or_else(unauth)?;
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

/// An IP network (`10.0.0.0/8`, `fd00::/8`; a bare address is a /32 or /128).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cidr {
    net: std::net::IpAddr,
    bits: u8,
}

impl std::str::FromStr for Cidr {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        let (ip, bits) = s.split_once('/').unwrap_or((s, ""));
        let net: std::net::IpAddr = ip.parse().map_err(|_| format!("bad address in {s:?}"))?;
        let max = if net.is_ipv4() { 32 } else { 128 };
        let bits = if bits.is_empty() {
            max
        } else {
            bits.parse::<u8>()
                .ok()
                .filter(|b| *b <= max)
                .ok_or_else(|| format!("bad prefix length in {s:?}"))?
        };
        Ok(Cidr { net, bits })
    }
}

impl Cidr {
    /// Whether `ip` is inside this network (an IPv4-mapped IPv6 peer counts as IPv4).
    pub fn contains(&self, ip: std::net::IpAddr) -> bool {
        let ip = match ip {
            std::net::IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(ip, std::net::IpAddr::V4),
            v4 => v4,
        };
        let (a, b, total) = match (self.net, ip) {
            (std::net::IpAddr::V4(n), std::net::IpAddr::V4(i)) => {
                (u128::from(u32::from(n)), u128::from(u32::from(i)), 32u32)
            }
            (std::net::IpAddr::V6(n), std::net::IpAddr::V6(i)) => {
                (u128::from(n), u128::from(i), 128)
            }
            _ => return false,
        };
        let shift = total - u32::from(self.bits);
        shift >= 128 || (a >> shift) == (b >> shift)
    }
}

/// The client address for rate limiting: the peer IP, or, only when the peer is inside
/// `TRUSTED_PROXY_CIDRS`, the first `X-Forwarded-For` entry (else `X-Real-IP`).
pub fn client_ip(
    peer: Option<std::net::IpAddr>,
    headers: &axum::http::HeaderMap,
    trusted: &[Cidr],
) -> String {
    let Some(peer) = peer else {
        return "local".to_owned();
    };
    if trusted.iter().any(|c| c.contains(peer)) {
        let fwd = headers
            .get("x-forwarded-for")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.split(',').next())
            .or_else(|| headers.get("x-real-ip").and_then(|v| v.to_str().ok()))
            .and_then(|v| v.trim().parse::<std::net::IpAddr>().ok());
        if let Some(ip) = fwd {
            return ip.to_string();
        }
    }
    peer.to_string()
}

/// Rate-limit key for the client (see [`client_ip`]).
#[derive(Debug, Clone)]
pub struct ClientKey(pub String);

impl FromRequestParts<AppState> for ClientKey {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let peer = parts
            .extensions
            .get::<ConnectInfo<SocketAddr>>()
            .map(|c| c.0.ip());
        Ok(ClientKey(client_ip(
            peer,
            &parts.headers,
            &state.cfg.trusted_proxies,
        )))
    }
}

#[cfg(test)]
mod client_ip_tests {
    use super::*;
    use axum::http::HeaderMap;

    fn h(xff: &str) -> HeaderMap {
        let mut m = HeaderMap::new();
        m.insert("x-forwarded-for", xff.parse().unwrap());
        m
    }

    #[test]
    fn forwarding_headers_only_from_trusted_peers() {
        let trusted: Vec<Cidr> = vec!["172.31.250.0/24".parse().unwrap()];
        let proxy = Some("172.31.250.7".parse().unwrap());
        let other = Some("203.0.113.9".parse().unwrap());
        assert_eq!(
            client_ip(proxy, &h("198.51.100.4, 172.31.250.7"), &trusted),
            "198.51.100.4"
        );
        // An untrusted peer cannot spoof its key.
        assert_eq!(
            client_ip(other, &h("198.51.100.4"), &trusted),
            "203.0.113.9"
        );
        // No trusted proxies configured: headers ignored.
        assert_eq!(client_ip(proxy, &h("198.51.100.4"), &[]), "172.31.250.7");
        // Garbage header from a trusted peer falls back to the peer.
        assert_eq!(client_ip(proxy, &h("not-an-ip"), &trusted), "172.31.250.7");
        assert!("10.0.0.0/33".parse::<Cidr>().is_err());
        assert!(
            "fd00::/8"
                .parse::<Cidr>()
                .unwrap()
                .contains("fd12::1".parse().unwrap())
        );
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
