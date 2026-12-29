//! Event correlation.
//!
//! Identifies events that are *possibly related* to a target event within a
//! time window. Correlation hints are advisory: they suggest proximity in
//! time and source, never causation. The desktop presents them as
//! "possibly related events" and the AI receives them with that framing.

use chrono::{DateTime, Utc};
use devtrace_common::{Event, Source};

/// A correlation hint: an event that may be related to a target incident.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CorrelationHint {
    pub event_id: devtrace_common::Uuid,
    pub reason: CorrelationReason,
    pub scored_at: DateTime<Utc>,
}

/// Why two events might be related.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CorrelationReason {
    /// The events occurred within the correlation window.
    TimeProximity,
    /// The events share the same application.
    SameApplication,
    /// The events share the same service unit.
    SameService,
    /// A package transaction happened near the target event — a strong
    /// hint for "broke after an upgrade" situations.
    NearbyPackageTransaction,
}

impl CorrelationReason {
    pub fn label(&self) -> &'static str {
        match self {
            CorrelationReason::TimeProximity => "nearby in time",
            CorrelationReason::SameApplication => "same application",
            CorrelationReason::SameService => "same service",
            CorrelationReason::NearbyPackageTransaction => "package transaction nearby",
        }
    }
}

/// Find context events possibly related to `target`.
///
/// Only events inside `window_secs` are considered. A context event produces
/// at most one hint, choosing the most specific reason available.
pub fn correlate(target: &Event, context: &[Event], window_secs: i64) -> Vec<CorrelationHint> {
    let now = Utc::now();
    let mut hints = Vec::new();

    for other in context {
        if other.id == target.id {
            continue;
        }
        let delta = (other.timestamp - target.timestamp).num_seconds().abs();
        if delta > window_secs {
            continue;
        }

        let reason = if other.source == Source::PacmanLog {
            // Package activity near a failure is the classic post-upgrade
            // breakage signal.
            CorrelationReason::NearbyPackageTransaction
        } else if other.service.is_some() && other.service == target.service {
            CorrelationReason::SameService
        } else if other.application.is_some() && other.application == target.application {
            CorrelationReason::SameApplication
        } else {
            CorrelationReason::TimeProximity
        };

        hints.push(CorrelationHint {
            event_id: other.id,
            reason,
            scored_at: now,
        });
    }

    // Most specific reasons first.
    hints.sort_by_key(|h| match h.reason {
        CorrelationReason::NearbyPackageTransaction => 0,
        CorrelationReason::SameService => 1,
        CorrelationReason::SameApplication => 2,
        CorrelationReason::TimeProximity => 3,
    });

    hints
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;
    use devtrace_common::{Priority, Uuid};

    fn event_at(app: Option<&str>, service: Option<&str>, source: Source, offset: i64) -> Event {
        Event {
            id: Uuid::new_v4(),
            source,
            timestamp: Utc::now() + Duration::seconds(offset),
            priority: Priority::Info,
            application: app.map(String::from),
            service: service.map(String::from),
            pid: None,
            original_message: "m".into(),
            normalized_message: "m".into(),
            fingerprint: format!("fp-{offset}"),
            metadata: serde_json::json!({}),
        }
    }

    #[test]
    fn same_service_wins_over_time_proximity() {
        let target = event_at(
            Some("nginx"),
            Some("nginx.service"),
            Source::SystemJournal,
            0,
        );
        let ctx = event_at(
            Some("nginx"),
            Some("nginx.service"),
            Source::SystemJournal,
            5,
        );
        let hints = correlate(&target, &[ctx], 60);
        assert_eq!(hints.len(), 1);
        assert_eq!(hints[0].reason, CorrelationReason::SameService);
    }

    #[test]
    fn package_transaction_is_most_specific() {
        let target = event_at(
            Some("nginx"),
            Some("nginx.service"),
            Source::SystemJournal,
            0,
        );
        let ctx = event_at(None, None, Source::PacmanLog, 10);
        let hints = correlate(&target, &[ctx], 60);
        assert_eq!(hints[0].reason, CorrelationReason::NearbyPackageTransaction);
    }

    #[test]
    fn events_outside_window_are_ignored() {
        let target = event_at(None, None, Source::SystemJournal, 0);
        let ctx = event_at(None, None, Source::SystemJournal, 1000);
        assert!(correlate(&target, &[ctx], 60).is_empty());
    }

    #[test]
    fn target_is_not_correlated_with_itself() {
        let target = event_at(None, None, Source::SystemJournal, 0);
        assert!(correlate(&target, &[target.clone()], 60).is_empty());
    }

    #[test]
    fn time_proximity_fallback() {
        let target = event_at(Some("a"), None, Source::SystemJournal, 0);
        let ctx = event_at(Some("b"), None, Source::UserJournal, 3);
        let hints = correlate(&target, &[ctx], 60);
        assert_eq!(hints[0].reason, CorrelationReason::TimeProximity);
    }
}
