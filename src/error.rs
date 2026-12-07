use axum::http::StatusCode;
use laravel::errors::Status;

/// A domain error with an HTTP status and a stable machine-readable code.
///
/// Handlers return these through `?`; the application's error responder renders
/// them as `{"error": {"code": "...", "message": "..."}}`, which is the shape the
/// bundled frontend has always consumed.
#[derive(Debug, thiserror::Error, Status)]
pub enum AppError {
    #[error("{0}")]
    #[status(400)]
    BadRequest(String),
    #[error("{0}")]
    #[status(401)]
    Unauthorized(String),
    #[error("{0}")]
    #[status(404)]
    NotFound(String),
    #[error("{0}")]
    #[status(409)]
    Conflict(String),
    #[error("{0}")]
    #[status(429)]
    TooManyRequests(String),
    #[error("{0}")]
    #[status(503)]
    ServiceUnavailable(String),
    #[error("{0}")]
    #[status(502)]
    Upstream(String),
    #[error(transparent)]
    #[status(500)]
    Internal(#[from] anyhow::Error),
    #[error(transparent)]
    #[status(500)]
    Sqlx(#[from] sqlx::Error),
}

impl AppError {
    pub fn bad_request(message: impl Into<String>) -> Self {
        Self::BadRequest(message.into())
    }

    pub fn not_found(message: impl Into<String>) -> Self {
        Self::NotFound(message.into())
    }

    pub fn conflict(message: impl Into<String>) -> Self {
        Self::Conflict(message.into())
    }

    pub fn internal(message: impl Into<String>) -> Self {
        Self::Internal(anyhow::anyhow!(message.into()))
    }

    /// A stable code for API clients.
    pub fn code(&self) -> &'static str {
        match self {
            Self::BadRequest(_) => "bad_request",
            Self::Unauthorized(_) => "unauthorized",
            Self::NotFound(_) => "not_found",
            Self::Conflict(_) => "conflict",
            Self::TooManyRequests(_) => "too_many_tasks",
            Self::ServiceUnavailable(_) => "service_unavailable",
            Self::Upstream(_) => "upstream_error",
            Self::Internal(_) | Self::Sqlx(_) => "internal_error",
        }
    }

    /// The message safe to return to a client. Internal details stay in logs.
    pub fn public_message(&self) -> String {
        match self {
            Self::Internal(_) | Self::Sqlx(_) => "Internal server error".to_string(),
            other => other.to_string(),
        }
    }
}

/// Stable code for framework errors that do not carry an `AppError`.
///
/// The API contract test keeps this table and `AppError::code` in sync with
/// the error-code table in `docs/API.md`.
pub fn code_for_status(status: StatusCode) -> &'static str {
    match status.as_u16() {
        400 => "bad_request",
        401 => "unauthorized",
        403 => "forbidden",
        404 => "not_found",
        405 => "method_not_allowed",
        409 => "conflict",
        419 => "page_expired",
        422 => "validation_error",
        429 => "too_many_requests",
        502 => "upstream_error",
        503 => "service_unavailable",
        _ => "error",
    }
}

pub type ApiResult<T> = Result<T, AppError>;
