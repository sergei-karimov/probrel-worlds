//! Stable Worlds error codes (specification § 18) and the error value.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// Stable diagnostic codes. Codes are never reassigned.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ErrorCode {
    /// Pack or document format: missing or malformed field.
    W0001,
    /// Unsupported schema or ABI version.
    W0002,
    /// World resolution.
    W0100,
    /// Parameter path or value.
    W0101,
    /// Forbidden intervention.
    W0102,
    /// Noise schema (M0 supports only the empty bundle).
    W0200,
    /// Event or fuel budget exhausted.
    W0300,
    /// Model execution error of a trajectory.
    W0301,
    /// Worlds ABI mismatch.
    W0302,
    /// Damaged or incomplete run.
    W0400,
}

impl ErrorCode {
    pub fn as_str(self) -> &'static str {
        match self {
            ErrorCode::W0001 => "W0001",
            ErrorCode::W0002 => "W0002",
            ErrorCode::W0100 => "W0100",
            ErrorCode::W0101 => "W0101",
            ErrorCode::W0102 => "W0102",
            ErrorCode::W0200 => "W0200",
            ErrorCode::W0300 => "W0300",
            ErrorCode::W0301 => "W0301",
            ErrorCode::W0302 => "W0302",
            ErrorCode::W0400 => "W0400",
        }
    }
}

impl std::fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A domain error with a stable code, a human message, an optional JSON
/// pointer it refers to and structured details.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, thiserror::Error)]
#[error("{code}: {message}")]
pub struct WorldsError {
    pub code: ErrorCode,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub details: Map<String, Value>,
}

impl WorldsError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> WorldsError {
        WorldsError {
            code,
            message: message.into(),
            path: None,
            details: Map::new(),
        }
    }

    pub fn at(mut self, path: impl Into<String>) -> WorldsError {
        self.path = Some(path.into());
        self
    }

    pub fn with_detail(mut self, key: &str, value: impl Into<Value>) -> WorldsError {
        self.details.insert(key.to_string(), value.into());
        self
    }

    pub fn code(&self) -> ErrorCode {
        self.code
    }
}
