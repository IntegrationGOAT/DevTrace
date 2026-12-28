//! Event deduplication.
//!
//! Repeated identical events (same fingerprint) within a configurable time
//! window are dropped so a noisy service does not flood storage or create
//! duplicate incidents. The window slides per fingerprint: each kept event
//! extends the suppression period.

use std::collections::HashMap;

use devtrace_common::Event;

/// Deduplicator with a per-fingerprint sliding time window.
pub struct Deduplicator {
    window_secs: i64,
    /// fingerprint → timestamp of the last *kept* occurrence.
    last_kept: HashMap<String, i64>,
}

impl Deduplicator {
    pub fn new(window_secs: i64) -> Self {
        Self {
            window_secs: window_secs.max(1),
            last_kept: HashMap::new(),
        }
    }

    /// Decide whether to keep an event. Returns true (and records the
    /// occurrence) if no identical fingerprint was kept within the window.
    pub fn should_keep(&mut self, event: &Event) -> bool {
        let ts = event.timestamp.timestamp();
        match self.last_kept.get(&event.fingerprint) {
            Some(last) if ts.saturating_sub(*last) < self.window_secs => false,
            _ => {
                self.last_kept.insert(event.fingerprint.clone(), ts);
                true
            }
        }
    }

    /// Drop tracking state for fingerprints not seen since `keep_after_unix`.
    /// Called periodically by the daemon to bound memory usage.
    pub fn prune(&mut self, keep_after_unix: i64) {
        self.last_kept.retain(|_, ts| *ts >= keep_after_unix);
    }

    /// Number of tracked fingerprints (for health metrics).
    pub fn tracked(&self) -> usize {
        self.last_kept.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{TimeZone, Utc};
    use devtrace_common::{Priority, Source, Uuid};

    fn event_at(unix: i64, fingerprint: &str) -> Event {
        Event {
            id: Uuid::new_v4(),
            source: Source::SystemJournal,
            timestamp: Utc.timestamp_opt(unix, 0).unwrap(),
            priority: Priority::Error,
            application: None,
            service: None,
            pid: None,
            original_message: "msg".into(),
            normalized_message: "msg".into(),
            fingerprint: fingerprint.into(),
            metadata: serde_json::json!({}),
        }
    }

    #[test]
    fn identical_events_within_window_are_dropped() {
        let mut d = Deduplicator::new(60);
        assert!(d.should_keep(&event_at(1000, "fp1")));
        assert!(!d.should_keep(&event_at(1010, "fp1")));
        assert!(!d.should_keep(&event_at(1059, "fp1")));
    }

    #[test]
    fn event_after_window_is_kept() {
        let mut d = Deduplicator::new(60);
        assert!(d.should_keep(&event_at(1000, "fp1")));
        assert!(d.should_keep(&event_at(1061, "fp1")));
    }

    #[test]
    fn different_fingerprints_are_independent() {
        let mut d = Deduplicator::new(60);
        assert!(d.should_keep(&event_at(1000, "fp1")));
        assert!(d.should_keep(&event_at(1000, "fp2")));
    }

    #[test]
    fn keeping_event_extends_window() {
        let mut d = Deduplicator::new(60);
        assert!(d.should_keep(&event_at(1000, "fp1")));
        // Kept at 1061; 1100 is within 60s of 1061 → dropped.
        assert!(d.should_keep(&event_at(1061, "fp1")));
        assert!(!d.should_keep(&event_at(1100, "fp1")));
    }

    #[test]
    fn prune_bounds_memory() {
        let mut d = Deduplicator::new(60);
        d.should_keep(&event_at(100, "old"));
        d.should_keep(&event_at(10_000, "new"));
        d.prune(1000);
        assert_eq!(d.tracked(), 1);
    }

    #[test]
    fn out_of_order_events_are_dropped_if_within_window() {
        // A slightly older duplicate arriving late is still a duplicate.
        let mut d = Deduplicator::new(60);
        assert!(d.should_keep(&event_at(1000, "fp1")));
        assert!(!d.should_keep(&event_at(990, "fp1")));
    }

    #[test]
    fn zero_window_is_clamped_to_one_second() {
        let mut d = Deduplicator::new(0);
        assert!(d.should_keep(&event_at(1000, "fp1")));
        // Window clamps to 1s: same-second duplicates are still dropped.
        assert!(!d.should_keep(&event_at(1000, "fp1")));
    }
}
