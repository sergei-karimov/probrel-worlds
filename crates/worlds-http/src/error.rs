//! JSON error responses: `{"error": {"code", "message", "path"?, "details"?}}`.
//!
//! Domain failures keep their stable Worlds code (`W....`). Transport-level
//! failures use `API_*` codes documented in the README.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::{Map, Value, json};
use worlds_core::error::{ErrorCode, WorldsError};

#[derive(Debug)]
pub struct ApiError {
    pub status: StatusCode,
    pub code: String,
    pub message: String,
    pub path: Option<String>,
    pub details: Map<String, Value>,
}

impl ApiError {
    pub fn new(status: StatusCode, code: &str, message: impl Into<String>) -> ApiError {
        ApiError {
            status,
            code: code.into(),
            message: message.into(),
            path: None,
            details: Map::new(),
        }
    }

    pub fn not_found(what: &str) -> ApiError {
        ApiError::new(
            StatusCode::NOT_FOUND,
            "API_NOT_FOUND",
            format!("{what} not found"),
        )
    }

    /// A domain error with the HTTP status that fits its code.
    pub fn domain(e: WorldsError) -> ApiError {
        let status = match e.code {
            ErrorCode::W0002 => StatusCode::CONFLICT,
            ErrorCode::W0400 => StatusCode::INTERNAL_SERVER_ERROR,
            _ => StatusCode::UNPROCESSABLE_ENTITY,
        };
        ApiError {
            status,
            code: e.code.as_str().into(),
            message: e.message,
            path: e.path,
            details: e.details,
        }
    }
}

impl From<WorldsError> for ApiError {
    fn from(e: WorldsError) -> ApiError {
        ApiError::domain(e)
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let mut error = json!({"code": self.code, "message": self.message});
        if let Some(path) = self.path {
            error["path"] = Value::from(path);
        }
        if !self.details.is_empty() {
            error["details"] = Value::Object(self.details);
        }
        (self.status, Json(json!({ "error": error }))).into_response()
    }
}
