//! Investigation context preparation.
//!
//! Collects incident data, related events, package context, and system
//! metadata into a single structure ready for redaction and submission to
//! the AI provider.

use chrono::{DateTime, Utc};
use serde::Serialize;

use devtrace_common::{Event, Incident};

/// Prepared investigation context.
#[derive(Debug, Clone, Serialize)]
pub struct InvestigationContext {
    pub incident_id: String,
    pub incident_title: String,
    pub incident_severity: String,
    pub incident_status: String,
    pub first_seen: DateTime<Utc>,
    pub last_seen: DateTime<Utc>,
    pub event_count: u64,
    pub related_events: Vec<EventSummary>,
    pub package_context: Option<String>,
    pub system_metadata: String,
    pub context_limit_tokens: usize,
}

/// Summarized view of an event for AI context.
#[derive(Debug, Clone, Serialize)]
pub struct EventSummary {
    pub id: String,
    pub timestamp: String,
    pub priority: String,
    pub application: Option<String>,
    pub service: Option<String>,
    pub message: String,
}

impl InvestigationContext {
    pub fn new(incident: &Incident, related_events: &[Event]) -> Self {
        Self {
            incident_id: incident.id.to_string(),
            incident_title: incident.title.clone(),
            incident_severity: incident.severity.to_string(),
            incident_status: incident.status.to_string(),
            first_seen: incident.first_seen,
            last_seen: incident.last_seen,
            event_count: incident.event_count,
            related_events: related_events
                .iter()
                .map(EventSummary::from_event)
                .collect(),
            package_context: None,
            system_metadata: String::new(),
            context_limit_tokens: 12000,
        }
    }

    pub fn with_package_context(mut self, context: String) -> Self {
        self.package_context = Some(context);
        self
    }

    pub fn with_system_metadata(mut self, metadata: String) -> Self {
        self.system_metadata = metadata;
        self
    }
}

impl EventSummary {
    fn from_event(event: &Event) -> Self {
        Self {
            id: event.id.to_string(),
            timestamp: event.timestamp.to_rfc3339(),
            priority: event.priority.to_string(),
            application: event.application.clone(),
            service: event.service.clone(),
            message: event.normalized_message.clone(),
        }
    }
}

/// Preprocesses raw incident data into an [`InvestigationContext`].
pub struct ContextPreprocessor {}

impl ContextPreprocessor {
    pub fn new() -> Self {
        Self {}
    }
}
