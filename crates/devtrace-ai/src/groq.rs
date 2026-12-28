//! Groq AI provider client.
//!
//! Talks to the Groq chat completions API with structured JSON output. The
//! API key is loaded from configuration/environment and is never logged or
//! returned to the frontend. Offline or misconfigured operation returns a
//! clear error rather than fabricating a diagnosis.

use std::time::Duration;

use async_trait::async_trait;
use reqwest::Client;
use serde::{Deserialize, Serialize};

use super::provider::{AiProvider, InvestigationRequest, InvestigationResponse};
use crate::Result;

const GROQ_API_URL: &str = "https://api.groq.com/openai/v1/chat/completions";
const GROQ_MODEL: &str = "openai/gpt-oss-120b";

/// Configuration for the Groq provider.
#[derive(Debug, Clone)]
pub struct GroqConfig {
    pub api_key: String,
    pub model: String,
    pub timeout_secs: u64,
}

impl GroqConfig {
    pub fn from_env() -> Option<Self> {
        let api_key = std::env::var("GROQ_API_KEY").ok()?;
        Some(Self {
            api_key,
            model: std::env::var("GROQ_MODEL").unwrap_or_else(|_| GROQ_MODEL.to_string()),
            timeout_secs: 60,
        })
    }
}

/// Groq provider implementation.
pub struct GroqProvider {
    client: Client,
    config: GroqConfig,
}

impl GroqProvider {
    pub fn new(config: GroqConfig) -> Result<Self> {
        let client = Client::builder()
            .timeout(Duration::from_secs(config.timeout_secs))
            .build()
            .map_err(|e| crate::DevTraceError::Ai(format!("build http client: {e}")))?;
        Ok(Self { client, config })
    }
}

#[derive(Serialize, Deserialize)]
struct GroqMessage {
    role: String,
    content: String,
}

#[derive(Serialize)]
struct GroqRequest {
    model: String,
    messages: Vec<GroqMessage>,
    temperature: f32,
    response_format: GroqResponseFormat,
}

#[derive(Serialize)]
struct GroqResponseFormat {
    r#type: String,
}

#[derive(Deserialize)]
struct GroqHttpResponse {
    choices: Vec<GroqChoice>,
}

#[derive(Deserialize)]
struct GroqChoice {
    message: GroqMessage,
}

#[async_trait]
impl AiProvider for GroqProvider {
    fn name(&self) -> &str {
        "groq"
    }

    async fn is_configured(&self) -> bool {
        !self.config.api_key.is_empty()
    }

    async fn investigate(
        &self,
        request: &InvestigationRequest,
    ) -> crate::Result<InvestigationResponse> {
        if !self.is_configured().await {
            return Err(crate::DevTraceError::Ai(
                "groq api key not configured".into(),
            ));
        }

        let system_prompt = "You are DevTrace, a Linux diagnostics assistant. \
            Return ONLY a JSON object with keys: summary, probable_root_cause, \
            confidence (0..1), severity, supporting_evidence (array), \
            possible_solutions (array), required_diagnostic_info (array), \
            suggested_verification_steps (array). Do not fabricate system facts. \
            If evidence is insufficient, say so and list what is needed.";

        let user_prompt = serde_json::to_string(request)
            .map_err(|e| crate::DevTraceError::Ai(format!("serialize request: {e}")))?;

        let payload = GroqRequest {
            model: self.config.model.clone(),
            messages: vec![
                GroqMessage {
                    role: "system".into(),
                    content: system_prompt.into(),
                },
                GroqMessage {
                    role: "user".into(),
                    content: user_prompt,
                },
            ],
            temperature: 0.2,
            response_format: GroqResponseFormat {
                r#type: "json_object".into(),
            },
        };

        let resp = self
            .client
            .post(GROQ_API_URL)
            .header("Authorization", format!("Bearer {}", self.config.api_key))
            .header("Content-Type", "application/json")
            .json(&payload)
            .send()
            .await
            .map_err(|e| crate::DevTraceError::Ai(format!("request failed: {e}")))?;

        let status = resp.status();
        let body = resp
            .text()
            .await
            .map_err(|e| crate::DevTraceError::Ai(format!("read response: {e}")))?;

        if !status.is_success() {
            return Err(crate::DevTraceError::Ai(format!(
                "groq http {}: {}",
                status, body
            )));
        }

        let parsed: GroqHttpResponse = serde_json::from_str(&body)
            .map_err(|e| crate::DevTraceError::Ai(format!("parse groq response: {e}")))?;

        let content = parsed
            .choices
            .first()
            .map(|c| c.message.content.clone())
            .ok_or_else(|| crate::DevTraceError::Ai("empty groq response".into()))?;

        let investigation: InvestigationResponse = serde_json::from_str(&content)
            .map_err(|e| crate::DevTraceError::Ai(format!("validate structured response: {e}")))?;

        Ok(investigation)
    }

    fn validate_response(
        &self,
        response: &InvestigationResponse,
    ) -> crate::Result<InvestigationResponse> {
        if response.confidence < 0.0 || response.confidence > 1.0 {
            return Err(crate::DevTraceError::Ai(
                "confidence out of range [0,1]".into(),
            ));
        }
        Ok(response.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_from_env_missing_key() {
        // No key set -> None (offline-safe).
        let _ = std::env::remove_var("GROQ_API_KEY");
        assert!(GroqConfig::from_env().is_none());
    }
}
