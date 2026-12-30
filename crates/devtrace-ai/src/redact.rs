//! Sensitive-data redaction.
//!
//! Detects and redacts API keys, access tokens, passwords, private
//! credentials, common secret formats, and identifiable personal information
//! before any data is sent to an external AI provider.
//!
//! Regexes are compiled once via [`std::sync::OnceLock`] so redaction stays
//! cheap.

use regex::Regex;
use serde::Serialize;
use std::sync::OnceLock;

fn bearer_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)Bearer\s+\S+").unwrap())
}

fn secret_kv_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r#"(?i)"?(api[_-]?key|secret|token|password|passwd|private[_-]?key|authorization)"?\s*[:=]\s*["']?([^"'\s,}]+)"#).unwrap()
    })
}

fn hex_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\b[0-9a-fA-F]{32,}\b").unwrap())
}

fn email_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\b[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}\b").unwrap())
}

/// Redact sensitive values from a serializable structure.
pub fn redact<T: Serialize + ?Sized>(value: &T) -> String {
    let json = serde_json::to_string(value).unwrap_or_default();
    redact_json_string(&json)
}

/// Redact sensitive values from plain text without JSON-quoting the result.
pub fn redact_text(text: &str) -> String {
    let mut out = text.to_string();

    // Bearer tokens / API keys anywhere in the payload.
    out = bearer_re()
        .replace_all(&out, "Bearer [REDACTED]")
        .to_string();

    // Common secret key-value patterns (json: "api_key": "secret").
    out = secret_kv_re()
        .replace_all(&out, "$1=\"[REDACTED]\"")
        .to_string();

    // Long hexadecimal strings that look like keys/hashes (32+ hex chars).
    out = hex_re().replace_all(&out, "[REDACTED]").to_string();

    // Email-like identifiers.
    out = email_re().replace_all(&out, "[REDACTED]").to_string();

    out
}

/// Redact sensitive values within a raw JSON string.
pub fn redact_json_string(json: &str) -> String {
    redact_text(json)
}

/// Redact an investigation context for safe display/logging.
pub fn redact_context<T: Serialize + ?Sized>(value: &T) -> String {
    redact(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_bearer_token() {
        let out = redact_json_string(r#"{"Authorization": "Bearer abc123secret"}"#);
        assert!(!out.contains("abc123secret"));
        assert!(out.contains("[REDACTED]"));
    }

    #[test]
    fn redacts_secret_kv() {
        let out = redact_json_string(r#"{"api_key": "sk-live-1234567890"}"#);
        assert!(!out.contains("sk-live-1234567890"));
        assert!(out.contains("[REDACTED]"));
    }

    #[test]
    fn redacts_email() {
        let out = redact_json_string(r#"{"user": "admin@example.com"}"#);
        assert!(!out.contains("admin@example.com"));
        assert!(out.contains("[REDACTED]"));
    }

    #[test]
    fn preserves_non_sensitive() {
        let out = redact_json_string(r#"{"message": "service failed"}"#);
        assert!(out.contains("service failed"));
    }

    #[test]
    fn redacts_plain_text_prompt_without_quoting() {
        let out = redact_text("Investigate admin@example.com failure");
        assert!(!out.contains("admin@example.com"));
        assert!(out.contains("Investigate"));
        assert!(!out.starts_with('"'));
    }
}
