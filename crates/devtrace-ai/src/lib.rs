//! AI investigation engine for DevTrace.
//!
//! Integrates with Groq (and other providers via the [`AiProvider`] trait),
//! prepares investigation context, redacts sensitive data, and validates
//! structured responses. The API key is never exposed to the frontend.

mod context;
mod groq;
mod provider;
mod redact;

pub use context::{ContextPreprocessor, InvestigationContext};
pub use devtrace_common::DevTraceError;
pub use devtrace_common::Result;
pub use groq::{GroqConfig, GroqProvider};
pub use provider::{AiProvider, InvestigationRequest, InvestigationResponse};
pub use redact::redact;

use devtrace_common::{Diagnosis, Event, Incident, Uuid};

/// Submit an investigation request to a provider and return a validated
/// structured response. The request is redacted of sensitive data before
/// being sent to the AI provider; the API key and any credentials in the
/// context are stripped so only sanitized event information reaches the
/// provider — the frontend never sees raw logs or secret values.
pub async fn investigate(
    provider: &dyn AiProvider,
    request: &InvestigationRequest,
) -> Result<InvestigationResponse> {
    let redacted_request = InvestigationRequest {
        incident_summary: redact(&request.incident_summary),
        related_events: request
            .related_events
            .iter()
            .map(|s| redact(s.as_str()))
            .collect(),
        package_context: request.package_context.as_ref().map(|s| redact(s)),
        system_metadata: redact(&request.system_metadata),
        context_limit: request.context_limit,
    };

    let response = provider.investigate(&redacted_request).await?;
    provider.validate_response(&response)
}

/// Build an [`InvestigationRequest`] from an incident and its related events.
pub fn build_request(
    incident: &Incident,
    related_events: &[Event],
    system_metadata: String,
) -> InvestigationRequest {
    InvestigationRequest {
        incident_summary: format!(
            "{} (severity: {}, first seen: {}, events: {})",
            incident.title, incident.severity, incident.first_seen, incident.event_count
        ),
        related_events: related_events
            .iter()
            .map(|e| {
                format!(
                    "{} [{}] {}: {}",
                    e.timestamp,
                    e.priority,
                    e.application.as_deref().unwrap_or("?"),
                    e.normalized_message
                )
            })
            .collect(),
        package_context: None,
        system_metadata,
        context_limit: 12000,
    }
}

/// Convert a provider response into a stored [`Diagnosis`].
pub fn response_to_diagnosis(incident_id: Uuid, response: &InvestigationResponse) -> Diagnosis {
    Diagnosis {
        id: Uuid::new_v4(),
        incident_id,
        root_cause: response.probable_root_cause.clone(),
        confidence: response.confidence,
        evidence: response.supporting_evidence.clone(),
        explanation: response.summary.clone(),
        created_at: chrono::Utc::now(),
        event_ids: Vec::new(),
    }
}
