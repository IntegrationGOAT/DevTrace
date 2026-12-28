//! Shared error types for DevTrace.
//!
//! All crates in the workspace use [`DevTraceError`] as the common error type.

use thiserror::Error;

/// The canonical error type used across the DevTrace workspace.
#[derive(Debug, Error)]
pub enum DevTraceError {
    /// An I/O operation failed.
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    /// A serialization/deserialization error occurred.
    #[error("serialization error: {0}")]
    Serialization(#[from] serde_json::Error),

    /// A database operation failed.
    #[error("database error: {0}")]
    Database(String),

    /// An IPC communication error occurred.
    #[error("ipc error: {0}")]
    Ipc(String),

    /// A collector error occurred.
    #[error("collector error: {0}")]
    Collector(String),

    /// An AI provider error occurred.
    #[error("ai error: {0}")]
    Ai(String),

    /// A resolver / fix execution error occurred.
    #[error("resolver error: {0}")]
    Resolver(String),

    /// Configuration is invalid or missing.
    #[error("configuration error: {0}")]
    Config(String),

    /// The requested entity was not found.
    #[error("not found: {0}")]
    NotFound(String),

    /// An operation is not supported in the current context.
    #[error("unsupported: {0}")]
    Unsupported(String),

    /// Permission denied.
    #[error("permission denied: {0}")]
    PermissionDenied(String),

    /// A timeout occurred.
    #[error("timeout: {0}")]
    Timeout(String),

    /// An unexpected internal error.
    #[error("internal error: {0}")]
    Internal(String),
}

pub type Result<T> = std::result::Result<T, DevTraceError>;

impl From<&str> for DevTraceError {
    fn from(s: &str) -> Self {
        DevTraceError::Internal(s.to_string())
    }
}

impl From<String> for DevTraceError {
    fn from(s: String) -> Self {
        DevTraceError::Internal(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_display() {
        let err = DevTraceError::NotFound("incident 42".to_string());
        assert_eq!(err.to_string(), "not found: incident 42");
    }

    #[test]
    fn error_from_str() {
        let err: DevTraceError = "boom".into();
        assert_eq!(err.to_string(), "internal error: boom");
    }
}
