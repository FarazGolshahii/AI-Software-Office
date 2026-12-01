use office_protocol::{ErrorCode, ErrorInfo};

/// Sandbox failure.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum SandboxError {
    /// The action broke the policy (`ERR_SANDBOX_VIOLATION`). `security` marks attempts that
    /// raise a Security alert (escapes, secrets, denied commands).
    #[error("sandbox violation: {reason}")]
    Violation { reason: String, security: bool },
    /// The command needs the CEO's approval first.
    #[error("needs approval: {reason}")]
    NeedsApproval {
        kind: office_protocol::ApprovalKind,
        reason: String,
        pattern: String,
    },
    /// The tool ran and reported an error (bad patch, missing file, …).
    #[error("{kind}: {message}")]
    Tool { kind: String, message: String },
    /// The guest ran out of fuel or time (SEC-FS-04).
    #[error("tool stopped: {0}")]
    Exhausted(String),
    /// The tool modules are missing or do not load.
    #[error("tool unavailable: {0}")]
    Unavailable(String),
    #[error("io: {0}")]
    Io(String),
    #[error("git: {0}")]
    Git(String),
    #[error("cancelled")]
    Cancelled,
}

impl SandboxError {
    pub fn violation(reason: impl Into<String>) -> Self {
        SandboxError::Violation {
            reason: reason.into(),
            security: true,
        }
    }

    pub fn denied(reason: impl Into<String>) -> Self {
        SandboxError::Violation {
            reason: reason.into(),
            security: false,
        }
    }

    pub fn is_violation(&self) -> bool {
        matches!(self, SandboxError::Violation { .. })
    }

    pub fn is_security(&self) -> bool {
        matches!(self, SandboxError::Violation { security: true, .. })
    }
}

impl From<std::io::Error> for SandboxError {
    fn from(e: std::io::Error) -> Self {
        SandboxError::Io(e.to_string())
    }
}

impl From<SandboxError> for ErrorInfo {
    fn from(e: SandboxError) -> Self {
        let code = match &e {
            SandboxError::Violation { .. } => ErrorCode::ErrSandboxViolation,
            SandboxError::NeedsApproval { .. } => ErrorCode::ErrSandboxViolation,
            SandboxError::Tool { kind, .. } if kind == "not_found" => ErrorCode::ErrNotFound,
            SandboxError::Tool { .. } => ErrorCode::ErrInvalidArgument,
            SandboxError::Unavailable(_) => ErrorCode::ErrUnsupported,
            _ => ErrorCode::ErrInternal,
        };
        ErrorInfo::new(code, e.to_string())
    }
}

pub type SandboxResult<T> = Result<T, SandboxError>;
