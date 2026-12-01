//! Error codes on the wire (plan §4.2) and the error type every crate returns to clients.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Stable error codes. The first seven are fixed by the plan; the rest cover ordinary
/// request failures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
#[ts(export)]
pub enum ErrorCode {
    /// A tool or command broke the sandbox policy (security spec §2–§3).
    ErrSandboxViolation,
    /// A topology or task graph would contain an unguarded cycle (TC-DAG-04).
    ErrCyclicDependency,
    /// The budget cap is reached; spending is frozen (TC-BUDGET-01).
    ErrBudgetFrozen,
    /// A task or agent transition the state machine does not allow.
    ErrIllegalTransition,
    /// A file lease was not granted in time.
    ErrLeaseTimeout,
    /// Every provider attempt failed, fallback included.
    ErrProviderUnavailable,
    /// Bad or missing token, or a foreign origin.
    ErrUnauthorized,
    /// The referenced entity does not exist.
    ErrNotFound,
    /// The request is malformed or violates a rule.
    ErrInvalidArgument,
    /// The request conflicts with current state (duplicate name, seat taken, …).
    ErrConflict,
    /// The feature is not available in this build or configuration.
    ErrUnsupported,
    /// A bug or an unexpected I/O failure in the daemon.
    ErrInternal,
}

impl ErrorCode {
    /// The wire string, e.g. `ERR_SANDBOX_VIOLATION`.
    pub fn as_str(self) -> &'static str {
        match self {
            ErrorCode::ErrSandboxViolation => "ERR_SANDBOX_VIOLATION",
            ErrorCode::ErrCyclicDependency => "ERR_CYCLIC_DEPENDENCY",
            ErrorCode::ErrBudgetFrozen => "ERR_BUDGET_FROZEN",
            ErrorCode::ErrIllegalTransition => "ERR_ILLEGAL_TRANSITION",
            ErrorCode::ErrLeaseTimeout => "ERR_LEASE_TIMEOUT",
            ErrorCode::ErrProviderUnavailable => "ERR_PROVIDER_UNAVAILABLE",
            ErrorCode::ErrUnauthorized => "ERR_UNAUTHORIZED",
            ErrorCode::ErrNotFound => "ERR_NOT_FOUND",
            ErrorCode::ErrInvalidArgument => "ERR_INVALID_ARGUMENT",
            ErrorCode::ErrConflict => "ERR_CONFLICT",
            ErrorCode::ErrUnsupported => "ERR_UNSUPPORTED",
            ErrorCode::ErrInternal => "ERR_INTERNAL",
        }
    }
}

impl std::fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// An error as clients see it: a code plus a sentence for people.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, thiserror::Error)]
#[error("{code}: {message}")]
#[ts(export)]
pub struct ErrorInfo {
    pub code: ErrorCode,
    pub message: String,
}

impl ErrorInfo {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    pub fn not_found(what: impl std::fmt::Display) -> Self {
        Self::new(ErrorCode::ErrNotFound, format!("{what} not found"))
    }

    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::ErrInvalidArgument, message)
    }

    pub fn conflict(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::ErrConflict, message)
    }

    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::ErrInternal, message)
    }

    pub fn illegal_transition(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::ErrIllegalTransition, message)
    }

    pub fn sandbox(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::ErrSandboxViolation, message)
    }
}

/// A wire enum string that is not one of the known values.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("unknown {kind} value `{value}`")]
pub struct ParseEnumError {
    pub kind: &'static str,
    pub value: String,
}

/// Encoding or decoding failure.
#[derive(Debug, thiserror::Error)]
pub enum CodecError {
    #[error("MessagePack encode: {0}")]
    MsgPackEncode(#[from] rmp_serde::encode::Error),
    #[error("MessagePack decode: {0}")]
    MsgPackDecode(#[from] rmp_serde::decode::Error),
    #[error("JSON: {0}")]
    Json(#[from] serde_json::Error),
}
