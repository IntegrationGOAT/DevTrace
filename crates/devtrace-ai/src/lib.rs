//! AI investigation engine for DevTrace.
//!
//! Integrates with native Anthropic/Gemini and OpenAI-compatible providers,
//! prepares investigation context, redacts sensitive data, discovers usable
//! models, verifies credentials with a live request, and validates structured
//! responses. The API key is never exposed to the frontend.

mod compat;
mod context;
mod native;
mod provider;
mod redact;

pub use compat::{
    default_base_url, is_supported_provider, is_usable_model, protocol_for, requires_api_key,
    ApiConfig, OpenAiCompatibleProvider, Protocol, SUPPORTED_PROVIDERS,
};
pub use context::{ContextPreprocessor, InvestigationContext};
pub use devtrace_common::DevTraceError;
pub use devtrace_common::Result;
pub use native::{AnthropicProvider, GeminiProvider};
pub use provider::{AiProvider, InvestigationRequest, InvestigationResponse};
pub use redact::redact;

use devtrace_common::{Diagnosis, Event, Incident, Uuid};

/// Result of a live provider verification.
#[derive(Debug, Clone)]
pub struct VerificationOutcome {
    /// Model used for the verification request.
    pub resolved_model: String,
    /// Usable models discovered from the provider (when discovery was needed).
    pub models: Vec<String>,
}

/// Fetch every usable model exposed by the provider's models endpoint.
pub async fn list_models(config: &ApiConfig) -> Result<Vec<String>> {
    config.validate_endpoint()?;
    match protocol_for(&config.normalized_provider()) {
        Protocol::Anthropic => native::fetch_anthropic_models(config).await,
        Protocol::Gemini => native::fetch_gemini_models(config).await,
        Protocol::OpenAiCompatible => compat::fetch_models(config).await,
    }
}

/// Return the configured model, or discover the first usable model currently
/// offered by the provider when the model field is blank.
pub async fn resolve_model_for_config(config: &ApiConfig) -> Result<String> {
    let configured = config.effective_model();
    if !configured.is_empty() {
        return Ok(configured);
    }
    let models = list_models(config).await?;
    models.into_iter().next().ok_or_else(|| {
        DevTraceError::Ai(format!(
            "provider '{}' returned no usable models; enter a model manually",
            config.normalized_provider()
        ))
    })
}

async fn verify_model_with(config: &ApiConfig, model: &str) -> Result<()> {
    match protocol_for(&config.normalized_provider()) {
        Protocol::Anthropic => native::verify_anthropic_model(config, model).await,
        Protocol::Gemini => native::verify_gemini_model(config, model).await,
        Protocol::OpenAiCompatible => compat::verify_model(config, model).await,
    }
}

/// Verify the supplied provider/key/base URL (and optional model) by sending a
/// tiny live request and requiring a successful response. If model is blank,
/// discovers the provider's currently available usable models and verifies
/// with the first one.
pub async fn verify_config(config: &ApiConfig) -> Result<VerificationOutcome> {
    config.validate_endpoint()?;
    let configured = config.effective_model();
    if !configured.is_empty() {
        verify_model_with(config, &configured).await?;
        return Ok(VerificationOutcome {
            resolved_model: configured,
            models: Vec::new(),
        });
    }

    let models = list_models(config).await?;
    let model = models.first().cloned().ok_or_else(|| {
        DevTraceError::Ai(format!(
            "provider '{}' returned no usable models; enter a model manually",
            config.normalized_provider()
        ))
    })?;
    verify_model_with(config, &model).await?;
    Ok(VerificationOutcome {
        resolved_model: model,
        models,
    })
}

/// Build the appropriate AI provider client for the given configuration.
pub fn create_provider(config: ApiConfig) -> Result<Box<dyn AiProvider>> {
    match protocol_for(&config.normalized_provider()) {
        Protocol::Anthropic => Ok(Box::new(AnthropicProvider::new(config)?)),
        Protocol::Gemini => Ok(Box::new(GeminiProvider::new(config)?)),
        Protocol::OpenAiCompatible => Ok(Box::new(OpenAiCompatibleProvider::new(config)?)),
    }
}

/// Submit an investigation request to a provider and return a validated
/// structured response. The request is redacted of sensitive data before
/// being sent to the AI provider.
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
    let mut response = provider.validate_response(&response)?;

    // Normalize solution commands so only executable shell commands are
    // presented and the one-line fix is always paste-ready bash.
    let original_solutions = response.possible_solutions.clone();
    let mut cleaned_solutions: Vec<String> = Vec::new();
    for raw in &original_solutions {
        if let Some(cmd) = provider::clean_shell_command(raw) {
            if provider::looks_like_shell_command(&cmd)
                && !cleaned_solutions.iter().any(|c| c == &cmd)
            {
                cleaned_solutions.push(cmd);
            }
        }
    }
    if cleaned_solutions.is_empty() {
        cleaned_solutions = original_solutions;
    }
    response.possible_solutions = cleaned_solutions;
    response.one_line_fix = response.one_line_fix();
    Ok(response)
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
