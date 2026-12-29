//! Event processing engine for DevTrace.
//!
//! Responsibilities:
//! - Normalize raw events into a common structure.
//! - Classify events by severity with explainable, rule-based logic.
//! - Generate stable fingerprints for repeated errors.
//! - Deduplicate repeated identical messages within a time window.
//! - Group related events into incidents.
//! - Correlate events by time, application, service, and package transactions.
//!
//! The engine is deliberately dependency-light and fully unit-testable.

mod classify;
mod correlate;
mod dedup;
mod filter;
mod fingerprint;
mod group;
mod normalize;

pub use classify::classify_severity;
pub use correlate::{correlate, CorrelationHint};
pub use dedup::Deduplicator;
pub use filter::is_noise_message;
pub use fingerprint::fingerprint_event;
pub use group::{group_events_into_incidents, group_title};
pub use normalize::normalize_message;

use devtrace_common::{Event, Incident};

/// Engine configuration.
#[derive(Debug, Clone)]
pub struct EngineConfig {
    /// Time window (seconds) within which identical fingerprints are
    /// deduplicated.
    pub dedup_window_secs: i64,
    /// Time window (seconds) within which events may be correlated.
    pub correlation_window_secs: i64,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            dedup_window_secs: 60,
            correlation_window_secs: 300,
        }
    }
}

/// The event processing engine.
pub struct Engine {
    config: EngineConfig,
    deduplicator: Deduplicator,
}

impl Engine {
    pub fn new(config: EngineConfig) -> Self {
        Self {
            deduplicator: Deduplicator::new(config.dedup_window_secs),
            config,
        }
    }

    /// Process a batch of raw events: normalize, classify, fingerprint, and
    /// deduplicate. Returns the events that should be persisted (duplicates
    /// within the window are dropped).
    pub fn process_batch(&mut self, events: Vec<Event>) -> Vec<Event> {
        let mut out = Vec::with_capacity(events.len());
        for mut event in events {
            // Fingerprint uses the normalized message so repeated errors with
            // varying PIDs/addresses produce a stable identity.
            let normalized = normalize_message(&event.original_message);
            event.normalized_message = normalized;
            event.fingerprint = fingerprint_event(&event);

            // Deduplicate identical fingerprints inside the time window.
            if self.deduplicator.should_keep(&event) {
                out.push(event);
            }
        }
        out
    }

    /// Group processed events into incidents. Each group becomes one incident;
    /// grouping is by fingerprint (the stable identity of a recurring error).
    pub fn group(&self, events: &[Event]) -> Vec<Incident> {
        group_events_into_incidents(events)
    }

    /// Correlate an event with recent context events. Returns hints that are
    /// presented as "possibly related" — never as proof of causation.
    pub fn correlate(&self, event: &Event, context: &[Event]) -> Vec<CorrelationHint> {
        correlate(event, context, self.config.correlation_window_secs)
    }

    /// Classify severity for an event (rule-based, explainable).
    pub fn severity(&self, event: &Event) -> devtrace_common::Severity {
        classify_severity(event)
    }
}

impl Default for Engine {
    fn default() -> Self {
        Self::new(EngineConfig::default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Duration, Utc};
    use devtrace_common::{Priority, Source, Uuid};

    pub(crate) fn make_event(priority: Priority, message: &str) -> Event {
        Event {
            id: Uuid::new_v4(),
            source: Source::SystemJournal,
            timestamp: Utc::now(),
            priority,
            application: Some("sshd".into()),
            service: Some("sshd.service".into()),
            pid: Some(1234),
            original_message: message.into(),
            normalized_message: message.into(),
            fingerprint: String::new(),
            metadata: serde_json::json!({}),
        }
    }

    #[test]
    fn process_batch_dedups_identical_events() {
        let mut engine = Engine::default();
        let e1 = make_event(Priority::Error, "connection refused from 10.0.0.5");
        let e2 = make_event(Priority::Error, "connection refused from 10.0.0.5");
        let out = engine.process_batch(vec![e1, e2]);
        assert_eq!(
            out.len(),
            1,
            "identical messages in the same window should dedup to one"
        );
    }

    #[test]
    fn process_batch_keeps_different_messages() {
        let mut engine = Engine::default();
        let e1 = make_event(Priority::Error, "connection refused");
        let e2 = make_event(Priority::Error, "connection reset by peer");
        let out = engine.process_batch(vec![e1, e2]);
        assert_eq!(out.len(), 2);
    }

    #[test]
    fn process_batch_normalizes_and_fingerprints() {
        let mut engine = Engine::default();
        let out = engine
            .process_batch(vec![make_event(Priority::Error, "failed for pid 999")])
            .remove(0);
        assert!(!out.fingerprint.is_empty());
        assert!(out.normalized_message.contains("<num>"));
    }

    #[test]
    fn dedup_expires_after_window() {
        let mut engine = Engine::default();
        let mut e1 = make_event(Priority::Error, "timeout");
        e1.timestamp = Utc::now() - Duration::seconds(120);
        let e2 = make_event(Priority::Error, "timeout");
        // Process e1 (old timestamp), then e2 (now): outside the 60s window,
        // so both are kept.
        let out = engine.process_batch(vec![e1, e2]);
        assert_eq!(out.len(), 2);
    }

    #[test]
    fn grouping_by_fingerprint_merges_repeats() {
        let mut engine = Engine::default();
        // Two occurrences outside the dedup window both survive, then group.
        let mut e1 = make_event(Priority::Error, "disk error sector 123");
        e1.timestamp = Utc::now() - Duration::seconds(300);
        let e2 = make_event(Priority::Error, "disk error sector 456");
        let events = engine.process_batch(vec![e1, e2]);
        assert_eq!(
            events.len(),
            2,
            "occurrences outside the dedup window survive"
        );
        let incidents = engine.group(&events);
        assert_eq!(
            incidents.len(),
            1,
            "same normalized message => one incident"
        );
        assert_eq!(incidents[0].event_count, 2);
        assert!(!incidents[0].fingerprint.is_empty());
    }

    #[test]
    fn never_classifies_text_error_as_critical() {
        let e = make_event(Priority::Info, "error: minor cosmetic issue");
        assert_eq!(
            classify_severity(&e),
            devtrace_common::Severity::Information
        );
    }

    #[test]
    fn correlation_returns_hints_not_causation() {
        let engine = Engine::default();
        let target = make_event(Priority::Error, "service died");
        let context = make_event(Priority::Warning, "restart scheduled");
        let hints = engine.correlate(&target, &[context]);
        // Hints are advisory; detailed behavior is covered in correlate.rs.
        assert!(hints.len() <= 1);
    }
}
