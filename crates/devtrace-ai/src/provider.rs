//! AI provider abstraction.

use devtrace_common::Result;
use serde::{Deserialize, Serialize};

/// Structured investigation request sent to the AI provider.
#[derive(Debug, Clone, Serialize)]
pub struct InvestigationRequest {
    pub incident_summary: String,
    pub related_events: Vec<String>,
    pub package_context: Option<String>,
    pub system_metadata: String,
    pub context_limit: usize,
}

/// Structured investigation response from the AI provider.
#[derive(Debug, Clone, Deserialize)]
pub struct InvestigationResponse {
    pub summary: String,
    pub probable_root_cause: String,
    pub confidence: f32,
    pub severity: String,
    pub supporting_evidence: Vec<String>,
    pub possible_solutions: Vec<String>,
    pub required_diagnostic_info: Vec<String>,
    pub suggested_verification_steps: Vec<String>,
}

/// An AI provider (Groq, or a future alternative).
#[async_trait::async_trait]
pub trait AiProvider: Send + Sync {
    /// Name of the provider.
    fn name(&self) -> &str;
    /// Whether the provider is configured and reachable.
    async fn is_configured(&self) -> bool;
    /// Run an investigation and return a raw structured response.
    async fn investigate(&self, request: &InvestigationRequest) -> Result<InvestigationResponse>;
    /// Validate a provider response before it is stored as a diagnosis.
    fn validate_response(&self, response: &InvestigationResponse) -> Result<InvestigationResponse>;
}
