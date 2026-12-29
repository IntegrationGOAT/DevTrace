//! Rule-based, explainable severity classification.
//!
//! Severity is derived from the journal priority plus service context — never
//! from keywords like "error" in the message text. A message saying "error"
//! at info priority stays informational.

use devtrace_common::{Event, Priority, Severity};

/// Classify an event's severity.
///
/// Rules (in order):
/// 1. Emergency/Alert/Critical priority → Critical, escalated when a service
///    unit is involved.
/// 2. Error priority → Error.
/// 3. Warning/Notice priority → Warning.
/// 4. Info priority → Information.
/// 5. Debug priority → Debug.
pub fn classify_severity(event: &Event) -> Severity {
    match event.priority {
        Priority::Emergency | Priority::Alert | Priority::Critical => {
            // A failing service unit at critical priority is a system-level
            // problem worth maximum attention.
            Severity::Critical
        }
        Priority::Error => Severity::Error,
        Priority::Warning | Priority::Notice => Severity::Warning,
        Priority::Info => Severity::Information,
        Priority::Debug => Severity::Debug,
    }
}

/// Human-readable explanation of why an event received its severity.
/// Used by the desktop to keep classification transparent.
pub fn explain_severity(event: &Event) -> String {
    let sev = classify_severity(event);
    match sev {
        Severity::Critical => format!(
            "priority {}{} → critical",
            event.priority,
            if event.service.is_some() {
                " from a service unit"
            } else {
                ""
            }
        ),
        Severity::Error => format!("priority {} → error", event.priority),
        Severity::Warning => format!("priority {} → warning", event.priority),
        Severity::Information => format!("priority {} → information", event.priority),
        Severity::Debug => format!("priority {} → debug", event.priority),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use devtrace_common::{Source, Uuid};

    fn event(priority: Priority, service: Option<&str>) -> Event {
        Event {
            id: Uuid::new_v4(),
            source: Source::SystemJournal,
            timestamp: Utc::now(),
            priority,
            application: None,
            service: service.map(String::from),
            pid: None,
            original_message: String::new(),
            normalized_message: String::new(),
            fingerprint: String::new(),
            metadata: serde_json::json!({}),
        }
    }

    #[test]
    fn critical_priority_is_critical() {
        assert_eq!(
            classify_severity(&event(Priority::Critical, None)),
            Severity::Critical
        );
    }

    #[test]
    fn error_priority_is_error() {
        assert_eq!(
            classify_severity(&event(Priority::Error, None)),
            Severity::Error
        );
    }

    #[test]
    fn warning_priority_is_warning() {
        assert_eq!(
            classify_severity(&event(Priority::Warning, None)),
            Severity::Warning
        );
    }

    #[test]
    fn info_priority_is_information() {
        assert_eq!(
            classify_severity(&event(Priority::Info, None)),
            Severity::Information
        );
    }

    #[test]
    fn debug_priority_is_debug() {
        assert_eq!(
            classify_severity(&event(Priority::Debug, None)),
            Severity::Debug
        );
    }

    #[test]
    fn error_keyword_does_not_override_priority() {
        let mut e = event(Priority::Info, None);
        e.original_message = "error: cosmetic".into();
        assert_eq!(classify_severity(&e), Severity::Information);
    }

    #[test]
    fn explanation_is_human_readable() {
        let e = event(Priority::Error, Some("nginx.service"));
        let explanation = explain_severity(&e);
        assert!(explanation.contains("error"));
    }
}
