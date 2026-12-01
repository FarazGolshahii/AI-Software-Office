use office_protocol::{ErrorCode, ErrorInfo};

/// Database error.
#[derive(Debug, thiserror::Error)]
pub enum DbError {
    #[error("sqlite: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("json: {0}")]
    Json(#[from] serde_json::Error),
    #[error("{0} not found")]
    NotFound(String),
    #[error("conflict: {0}")]
    Conflict(String),
    #[error("invalid: {0}")]
    Invalid(String),
    #[error("database integrity check failed: {0}")]
    Corrupt(String),
    #[error("io: {0}")]
    Io(String),
    #[error("the database is closed")]
    Closed,
}

pub type DbResult<T> = Result<T, DbError>;

impl DbError {
    /// True for a `UNIQUE` or `CHECK` constraint violation.
    pub fn is_constraint(&self) -> bool {
        matches!(
            self,
            DbError::Sqlite(rusqlite::Error::SqliteFailure(e, _))
                if e.code == rusqlite::ErrorCode::ConstraintViolation
        )
    }
}

impl From<DbError> for ErrorInfo {
    fn from(e: DbError) -> Self {
        let code = match &e {
            DbError::NotFound(_) => ErrorCode::ErrNotFound,
            DbError::Conflict(_) => ErrorCode::ErrConflict,
            DbError::Invalid(_) => ErrorCode::ErrInvalidArgument,
            other if other.is_constraint() => ErrorCode::ErrConflict,
            _ => ErrorCode::ErrInternal,
        };
        ErrorInfo::new(code, e.to_string())
    }
}
