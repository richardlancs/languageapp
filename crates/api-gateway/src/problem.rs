//! RFC 9457 `application/problem+json` responses with the stable `ErrorCode`.
//!
//! [`ApiError`] renders a response carrying the [`Problem`] in an extension;
//! [`fill_problem`] (outermost middleware) writes the body with `instance` set
//! to the request ID, so every error, including extractor and fallback
//! errors, has the same shape. Stack traces and internal messages never reach
//! the body: `internal` errors are logged in core and rendered with no detail.

use axum::extract::Request;
use axum::http::{HeaderValue, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use clearspeak_core::{CoreError, ErrorCode, FieldError, QuotaDetail};
use serde::Serialize;

/// The request-ID header (set by `SetRequestIdLayer`).
pub const REQUEST_ID: &str = "x-request-id";

/// `#/components/schemas/Problem`.
#[derive(Debug, Clone, Serialize)]
pub struct Problem {
    /// `https://clearspeak.app/problems/<code>`.
    #[serde(rename = "type")]
    pub problem_type: String,
    /// Title.
    pub title: String,
    /// HTTP status.
    pub status: u16,
    /// Stable code.
    pub code: ErrorCode,
    /// Detail.
    pub detail: Option<String>,
    /// Request ID.
    pub instance: Option<String>,
    /// Field errors.
    pub errors: Vec<FieldError>,
    /// Limit, usage and reset time (`quota_exceeded` only).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quota: Option<QuotaDetail>,
}

/// An error returned from a handler.
#[derive(Debug)]
pub struct ApiError(pub CoreError);

impl From<CoreError> for ApiError {
    fn from(e: CoreError) -> Self {
        ApiError(e)
    }
}

impl ApiError {
    /// Error with a code and detail.
    pub fn new(code: ErrorCode, detail: impl Into<String>) -> Self {
        ApiError(CoreError::with_detail(code, detail))
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let e = self.0;
        let status = e.code.http_status();
        if status >= 500 || e.code == ErrorCode::ScoringUnavailable {
            clearspeak_telemetry::metrics::record_error(e.code.as_str());
        }
        let detail = if e.code == ErrorCode::Internal {
            None
        } else {
            e.detail
        };
        let problem = Problem {
            problem_type: format!("https://clearspeak.app/problems/{}", e.code.as_str()),
            title: e.code.title().to_owned(),
            status,
            code: e.code,
            detail,
            instance: None,
            errors: e.errors,
            quota: e.quota,
        };
        let mut res = render(&problem);
        if let Some(secs) = e.retry_after_secs
            && let Ok(v) = HeaderValue::from_str(&secs.to_string())
        {
            res.headers_mut().insert(header::RETRY_AFTER, v);
        }
        res.extensions_mut().insert(problem);
        res
    }
}

fn render(p: &Problem) -> Response {
    let status = StatusCode::from_u16(p.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    let body = serde_json::to_vec(p).unwrap_or_default();
    (
        status,
        [(header::CONTENT_TYPE, "application/problem+json")],
        body,
    )
        .into_response()
}

/// Middleware: re-render problems with `instance` = request ID, and turn bare
/// framework errors (405, 413 from body limits) into problems.
pub async fn fill_problem(req: Request, next: Next) -> Response {
    let rid = req
        .headers()
        .get(REQUEST_ID)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let mut res = next.run(req).await;
    let problem = res.extensions_mut().remove::<Problem>();
    let problem = match problem {
        Some(p) => Some(p),
        None if res.status() == StatusCode::METHOD_NOT_ALLOWED => {
            Some(bare(ErrorCode::BadRequest, 405, "Method not allowed."))
        }
        None if res.status() == StatusCode::PAYLOAD_TOO_LARGE => Some(bare(
            ErrorCode::PayloadTooLarge,
            413,
            "Request body too large.",
        )),
        None => None,
    };
    let Some(mut p) = problem else { return res };
    p.instance = rid;
    let headers = res.headers().clone();
    let mut out = render(&p);
    for (k, v) in &headers {
        if k != header::CONTENT_TYPE && k != header::CONTENT_LENGTH {
            out.headers_mut().insert(k.clone(), v.clone());
        }
    }
    out
}

fn bare(code: ErrorCode, status: u16, detail: &str) -> Problem {
    Problem {
        problem_type: format!("https://clearspeak.app/problems/{}", code.as_str()),
        title: code.title().to_owned(),
        status,
        code,
        detail: Some(detail.to_owned()),
        instance: None,
        errors: Vec::new(),
        quota: None,
    }
}

/// Fallback for unknown routes.
pub async fn not_found() -> ApiError {
    ApiError(CoreError::new(ErrorCode::NotFound))
}
