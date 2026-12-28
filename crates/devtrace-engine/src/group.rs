//! Incident grouping.
//!
//! Groups processed events into incidents by fingerprint. Each distinct
//! fingerprint becomes one incident; repeats of the same fingerprint extend
//! the incident's count and last-seen time. Incident titles are derived from
//! the normalized message so recurring problems are recognizable.

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use devtrace_common::{Event, Incident, IncidentStatus, Severity};

use crate::classify::classify_severity;

/// Build a human-readable incident title from the first event of a group.
pub fn group_title(event: &Event) -> String {
    let app = event
        .application
        .as_deref()
        .or(event.service.as_deref())
        .unwrap_or("system");
    let msg = shorten(&event.normalized_message, 72);
    format!("{app}: {msg}")
}

/// Truncate a message for display, respecting char boundaries.
fn shorten(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let truncated: String = s.chars().take(max).collect();
    format!("{truncated}…")
}

/// Group events into incidents by fingerprint.
///
/// All events sharing a fingerprint collapse into a single incident whose
/// severity is the maximum severity observed and whose timestamps span the
/// first and last occurrence.
pub fn group_events_into_incidents(events: &[Event]) -> Vec<Incident> {
    #[derive(Default)]
    struct Group {
        first_seen: Option<DateTime<Utc>>,
        last_seen: Option<DateTime<Utc>>,
        count: u64,
        max_severity: Severity,
        sample: Option<Event>,
    }

    let mut groups: HashMap<String, Group> = HashMap::new();
    for event in events {
        let g = groups.entry(event.fingerprint.clone()).or_default();
        if g.first_seen.is_none() || event.timestamp < g.first_seen.unwrap() {
            g.first_seen = Some(event.timestamp);
        }
        if g.last_seen.is_none() || event.timestamp > g.last_seen.unwrap() {
            g.last_seen = Some(event.timestamp);
        }
        g.count += 1;
        let sev = classify_severity(event);
        if g.sample.is_none() {
            // First occurrence initializes the severity floor.
            g.max_severity = sev;
            g.sample = Some(event.clone());
        } else if sev.rank() > g.max_severity.rank() {
            g.max_severity = sev;
        }
    }

    groups
        .into_iter()
        .filter_map(|(fingerprint, g)| {
            let sample = g.sample?;
            Some(Incident {
                id: devtrace_common::Uuid::new_v4(),
                title: group_title(&sample),
                severity: g.max_severity,
                status: IncidentStatus::Open,
                fingerprint,
                first_seen: g.first_seen?,
                last_seen: g.last_seen?,
                event_count: g.count,
                application: sample.application.clone(),
                service: sample.service.clone(),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;
    use devtrace_common::{Priority, Source, Uuid};

    fn event(app: Option<&str>, msg: &str, fingerprint: &str, offset_secs: i64) -> Event {
        Event {
            id: Uuid::new_v4(),
            source: Source::SystemJournal,
            timestamp: Utc::now() + Duration::seconds(offset_secs),
            priority: Priority::Error,
            application: app.map(String::from),
            service: None,
            pid: None,
            original_message: msg.into(),
            normalized_message: msg.into(),
            fingerprint: fingerprint.into(),
            metadata: serde_json::json!({}),
        }
    }

    #[test]
    fn identical_fingerprints_group_into_one_incident() {
        let incidents = group_events_into_incidents(&[
            event(Some("nginx"), "worker exited", "fp-a", 0),
            event(Some("nginx"), "worker exited", "fp-a", 10),
            event(Some("nginx"), "worker exited", "fp-a", 20),
        ]);
        assert_eq!(incidents.len(), 1);
        assert_eq!(incidents[0].event_count, 3);
        assert!(incidents[0].title.starts_with("nginx: worker exited"));
    }

    #[test]
    fn different_fingerprints_stay_separate() {
        let incidents = group_events_into_incidents(&[
            event(Some("nginx"), "worker exited", "fp-a", 0),
            event(Some("sshd"), "auth failure", "fp-b", 5),
        ]);
        assert_eq!(incidents.len(), 2);
    }

    #[test]
    fn severity_is_max_of_group() {
        let incidents = group_events_into_incidents(&[
            event(Some("a"), "msg", "fp-a", 0),
            event(Some("a"), "msg", "fp-a", 1),
        ]);
        assert_eq!(incidents[0].severity, Severity::Error);
    }

    #[test]
    fn first_and_last_seen_span_occurrences() {
        let incidents = group_events_into_incidents(&[
            event(Some("a"), "msg", "fp-a", 0),
            event(Some("a"), "msg", "fp-a", 100),
        ]);
        let inc = &incidents[0];
        assert!(inc.last_seen > inc.first_seen);
    }

    #[test]
    fn title_is_truncated_safely() {
        let long = "x".repeat(200);
        let t = group_title(&event(Some("app"), &long, "fp", 0));
        assert!(t.chars().count() < 100);
    }
}
