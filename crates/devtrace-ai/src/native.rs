//! Native (non-OpenAI-compatible) AI provider clients: Anthropic and Gemini.
//!
//! Both use the user-supplied base URL and API key, discover models from the
//! provider when no model is selected, and support a tiny live verification
//! request before configuration is saved.

use async_trait::async_trait;
use reqwest::Client;
use serde::{Deserialize, Serialize};

use super::compat::{
    build_http_client, is_usable_model, strip_code_fence, ApiConfig, SYSTEM_PROMPT,
};
use super::provider::{AiProvider, InvestigationRequest, InvestigationResponse};
use crate::Result;

fn parse_structured(content: &str) -> Result<InvestigationResponse> {
    let json_text = strip_code_fence(content);
    serde_json::from_str(json_text)
        .map_err(|e| crate::DevTraceError::Ai(format!("validate structured response: {e}")))
}

fn validate_confidence(response: &InvestigationResponse) -> Result<InvestigationResponse> {
    if response.confidence < 0.0 || response.confidence > 1.0 {
        return Err(crate::DevTraceError::Ai(
            "confidence out of range [0,1]".into(),
        ));
    }
    Ok(response.clone())
}

fn anthropic_base(config: &ApiConfig) -> Result<String> {
    let base = config.resolve_base_url()?;
    Ok(base
        .strip_suffix("/messages")
        .map(str::to_string)
        .unwrap_or(base))
}

fn anthropic_endpoint(config: &ApiConfig) -> Result<String> {
    let base = config.resolve_base_url()?;
    if base.ends_with("/messages") {
        Ok(base)
    } else {
        Ok(format!("{base}/messages"))
    }
}

fn gemini_base(config: &ApiConfig) -> Result<String> {
    let base = config.resolve_base_url()?;
    Ok(base
        .strip_suffix("/models")
        .map(|s| s.strip_suffix(":generateContent").unwrap_or(s).to_string())
        .unwrap_or(base))
}

fn gemini_models_endpoint(config: &ApiConfig) -> Result<String> {
    let base = gemini_base(config)?;
    Ok(format!("{base}/models"))
}

fn gemini_generate_endpoint(config: &ApiConfig, model: &str) -> Result<String> {
    let base = gemini_base(config)?;
    if base.ends_with(":generateContent") {
        Ok(base)
    } else {
        Ok(format!(
            "{base}/models/{}:generateContent",
            model.trim().trim_start_matches("models/")
        ))
    }
}

/// Anthropic Claude provider using the native `/v1/messages` API.
pub struct AnthropicProvider {
    client: Client,
    config: ApiConfig,
}

impl AnthropicProvider {
    pub fn new(config: ApiConfig) -> Result<Self> {
        config.validate()?;
        let client = build_http_client(config.timeout_secs)?;
        Ok(Self { client, config })
    }
}

#[derive(Serialize)]
struct AnthropicRequest {
    model: String,
    max_tokens: u32,
    temperature: f32,
    system: String,
    messages: Vec<AnthropicMessage>,
}

#[derive(Serialize, Deserialize)]
struct AnthropicMessage {
    role: String,
    content: String,
}

#[derive(Deserialize)]
struct AnthropicResponse {
    #[serde(default)]
    content: Vec<AnthropicContentBlock>,
}

#[derive(Deserialize)]
struct AnthropicContentBlock {
    #[serde(default)]
    text: String,
    #[serde(rename = "type", default)]
    kind: String,
}

fn anthropic_text(body: &str) -> Result<String> {
    let parsed: AnthropicResponse = serde_json::from_str(body)
        .map_err(|e| crate::DevTraceError::Ai(format!("parse anthropic response: {e}")))?;
    let text: String = parsed
        .content
        .into_iter()
        .filter(|b| b.kind == "text" || b.kind.is_empty())
        .map(|b| b.text)
        .collect::<Vec<_>>()
        .join("");
    if text.trim().is_empty() {
        return Err(crate::DevTraceError::Ai("empty anthropic response".into()));
    }
    Ok(text)
}

pub(crate) async fn fetch_anthropic_models(config: &ApiConfig) -> Result<Vec<String>> {
    config.validate_endpoint()?;
    let client = build_http_client(config.timeout_secs)?;
    let endpoint = format!("{}/models", anthropic_base(config)?);
    let resp = client
        .get(&endpoint)
        .header("x-api-key", config.api_key.trim())
        .header("anthropic-version", "2023-06-01")
        .send()
        .await
        .map_err(|e| crate::DevTraceError::Ai(format!("fetch anthropic models failed: {e}")))?;
    let status = resp.status();
    let body = resp
        .text()
        .await
        .map_err(|e| crate::DevTraceError::Ai(format!("read anthropic models: {e}")))?;
    if !status.is_success() {
        return Err(crate::DevTraceError::Ai(format!(
            "anthropic models http {}: {}",
            status, body
        )));
    }
    let value: serde_json::Value = serde_json::from_str(&body)
        .map_err(|e| crate::DevTraceError::Ai(format!("parse anthropic models: {e}")))?;
    let entries = value
        .get("data")
        .or_else(|| value.get("models"))
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let mut models = Vec::new();
    for entry in entries {
        let id = entry
            .get("id")
            .or_else(|| entry.get("name"))
            .and_then(|v| v.as_str())
            .map(|s| s.trim_start_matches("models/").to_string());
        if let Some(id) = id {
            if !id.is_empty()
                && is_usable_model("anthropic", &id)
                && !models.iter().any(|m: &String| m == &id)
            {
                models.push(id);
            }
        }
    }
    Ok(models)
}

pub(crate) async fn verify_anthropic_model(config: &ApiConfig, model: &str) -> Result<()> {
    config.validate_endpoint()?;
    if model.trim().is_empty() {
        return Err(crate::DevTraceError::Ai("model is required".into()));
    }
    let client = build_http_client(config.timeout_secs)?;
    let endpoint = anthropic_endpoint(config)?;
    let payload = AnthropicRequest {
        model: model.trim().to_string(),
        max_tokens: 64,
        temperature: 0.0,
        system: String::new(),
        messages: vec![AnthropicMessage {
            role: "user".into(),
            content: "Reply with OK.".into(),
        }],
    };
    let resp = client
        .post(&endpoint)
        .header("x-api-key", config.api_key.trim())
        .header("anthropic-version", "2023-06-01")
        .header("content-type", "application/json")
        .json(&payload)
        .send()
        .await
        .map_err(|e| crate::DevTraceError::Ai(format!("anthropic verification failed: {e}")))?;
    let status = resp.status();
    let body = resp
        .text()
        .await
        .map_err(|e| crate::DevTraceError::Ai(format!("read anthropic verification: {e}")))?;
    if !status.is_success() {
        return Err(crate::DevTraceError::Ai(format!(
            "anthropic verification failed (http {}): {}",
            status, body
        )));
    }
    anthropic_text(&body)?;
    Ok(())
}

#[async_trait]
impl AiProvider for AnthropicProvider {
    fn name(&self) -> &str {
        &self.config.provider
    }

    async fn is_configured(&self) -> bool {
        self.config.validate().is_ok()
    }

    async fn investigate(
        &self,
        request: &InvestigationRequest,
    ) -> crate::Result<InvestigationResponse> {
        self.config.validate()?;
        let model = crate::resolve_model_for_config(&self.config).await?;
        let endpoint = anthropic_endpoint(&self.config)?;
        let user_prompt = serde_json::to_string(request)
            .map_err(|e| crate::DevTraceError::Ai(format!("serialize request: {e}")))?;

        let payload = AnthropicRequest {
            model,
            max_tokens: 2048,
            temperature: 0.2,
            system: SYSTEM_PROMPT.into(),
            messages: vec![AnthropicMessage {
                role: "user".into(),
                content: user_prompt,
            }],
        };

        let resp = self
            .client
            .post(&endpoint)
            .header("x-api-key", self.config.api_key.trim())
            .header("anthropic-version", "2023-06-01")
            .header("content-type", "application/json")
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
                "anthropic http {}: {}",
                status, body
            )));
        }

        let text = anthropic_text(&body)?;
        parse_structured(&text)
    }

    fn validate_response(
        &self,
        response: &InvestigationResponse,
    ) -> crate::Result<InvestigationResponse> {
        validate_confidence(response)
    }
}

/// Google Gemini provider using the native `generateContent` API.
pub struct GeminiProvider {
    client: Client,
    config: ApiConfig,
}

impl GeminiProvider {
    pub fn new(config: ApiConfig) -> Result<Self> {
        config.validate()?;
        let client = build_http_client(config.timeout_secs)?;
        Ok(Self { client, config })
    }
}

#[derive(Serialize)]
struct GeminiRequest {
    #[serde(rename = "systemInstruction")]
    system_instruction: GeminiContent,
    contents: Vec<GeminiContent>,
    #[serde(rename = "generationConfig")]
    generation_config: GeminiGenerationConfig,
}

#[derive(Serialize)]
struct GeminiContent {
    #[serde(skip_serializing_if = "Option::is_none")]
    role: Option<String>,
    parts: Vec<GeminiPart>,
}

#[derive(Serialize, Deserialize)]
struct GeminiPart {
    #[serde(default)]
    text: String,
}

#[derive(Serialize)]
struct GeminiGenerationConfig {
    temperature: f32,
    #[serde(rename = "responseMimeType")]
    response_mime_type: String,
}

#[derive(Serialize)]
struct GeminiVerifyRequest {
    contents: Vec<GeminiContent>,
}

#[derive(Deserialize)]
struct GeminiResponse {
    #[serde(default)]
    candidates: Vec<GeminiCandidate>,
}

#[derive(Deserialize)]
struct GeminiCandidate {
    content: Option<GeminiContentResponse>,
}

#[derive(Deserialize)]
struct GeminiContentResponse {
    #[serde(default)]
    parts: Vec<GeminiPart>,
}

fn gemini_text(body: &str) -> Result<String> {
    let parsed: GeminiResponse = serde_json::from_str(body)
        .map_err(|e| crate::DevTraceError::Ai(format!("parse gemini response: {e}")))?;
    let text: String = parsed
        .candidates
        .into_iter()
        .next()
        .and_then(|c| c.content)
        .map(|c| {
            c.parts
                .into_iter()
                .map(|p| p.text)
                .collect::<Vec<_>>()
                .join("")
        })
        .unwrap_or_default();
    if text.trim().is_empty() {
        return Err(crate::DevTraceError::Ai("empty gemini response".into()));
    }
    Ok(text)
}

pub(crate) async fn fetch_gemini_models(config: &ApiConfig) -> Result<Vec<String>> {
    config.validate_endpoint()?;
    let client = build_http_client(config.timeout_secs)?;
    let endpoint = gemini_models_endpoint(config)?;
    let resp = client
        .get(&endpoint)
        .query(&[("key", config.api_key.trim())])
        .send()
        .await
        .map_err(|e| crate::DevTraceError::Ai(format!("fetch gemini models failed: {e}")))?;
    let status = resp.status();
    let body = resp
        .text()
        .await
        .map_err(|e| crate::DevTraceError::Ai(format!("read gemini models: {e}")))?;
    if !status.is_success() {
        return Err(crate::DevTraceError::Ai(format!(
            "gemini models http {}: {}",
            status, body
        )));
    }
    let value: serde_json::Value = serde_json::from_str(&body)
        .map_err(|e| crate::DevTraceError::Ai(format!("parse gemini models: {e}")))?;
    let entries = value
        .get("models")
        .or_else(|| value.get("data"))
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let mut models = Vec::new();
    for entry in entries {
        let methods = entry
            .get("supportedGenerationMethods")
            .or_else(|| entry.get("supported_generation_methods"))
            .and_then(|v| v.as_array());
        if let Some(methods) = methods {
            let supports_generate = methods
                .iter()
                .filter_map(|v| v.as_str())
                .any(|m| m.eq_ignore_ascii_case("generateContent"));
            if !supports_generate {
                continue;
            }
        }
        let name = entry
            .get("name")
            .or_else(|| entry.get("id"))
            .and_then(|v| v.as_str())
            .map(|s| s.trim_start_matches("models/").to_string());
        if let Some(id) = name {
            if !id.is_empty()
                && is_usable_model("gemini", &id)
                && !models.iter().any(|m: &String| m == &id)
            {
                models.push(id);
            }
        }
    }
    Ok(models)
}

pub(crate) async fn verify_gemini_model(config: &ApiConfig, model: &str) -> Result<()> {
    config.validate_endpoint()?;
    if model.trim().is_empty() {
        return Err(crate::DevTraceError::Ai("model is required".into()));
    }
    let client = build_http_client(config.timeout_secs)?;
    let endpoint = gemini_generate_endpoint(config, model)?;
    let payload = GeminiVerifyRequest {
        contents: vec![GeminiContent {
            role: Some("user".into()),
            parts: vec![GeminiPart {
                text: "Reply with OK.".into(),
            }],
        }],
    };
    let resp = client
        .post(&endpoint)
        .query(&[("key", config.api_key.trim())])
        .header("content-type", "application/json")
        .json(&payload)
        .send()
        .await
        .map_err(|e| crate::DevTraceError::Ai(format!("gemini verification failed: {e}")))?;
    let status = resp.status();
    let body = resp
        .text()
        .await
        .map_err(|e| crate::DevTraceError::Ai(format!("read gemini verification: {e}")))?;
    if !status.is_success() {
        return Err(crate::DevTraceError::Ai(format!(
            "gemini verification failed (http {}): {}",
            status, body
        )));
    }
    gemini_text(&body)?;
    Ok(())
}

#[async_trait]
impl AiProvider for GeminiProvider {
    fn name(&self) -> &str {
        &self.config.provider
    }

    async fn is_configured(&self) -> bool {
        self.config.validate().is_ok()
    }

    async fn investigate(
        &self,
        request: &InvestigationRequest,
    ) -> crate::Result<InvestigationResponse> {
        self.config.validate()?;
        let model = crate::resolve_model_for_config(&self.config).await?;
        let endpoint = gemini_generate_endpoint(&self.config, &model)?;
        let user_prompt = serde_json::to_string(request)
            .map_err(|e| crate::DevTraceError::Ai(format!("serialize request: {e}")))?;

        let payload = GeminiRequest {
            system_instruction: GeminiContent {
                role: None,
                parts: vec![GeminiPart {
                    text: SYSTEM_PROMPT.into(),
                }],
            },
            contents: vec![GeminiContent {
                role: Some("user".into()),
                parts: vec![GeminiPart { text: user_prompt }],
            }],
            generation_config: GeminiGenerationConfig {
                temperature: 0.2,
                response_mime_type: "application/json".into(),
            },
        };

        let resp = self
            .client
            .post(&endpoint)
            .query(&[("key", self.config.api_key.trim())])
            .header("content-type", "application/json")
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
                "gemini http {}: {}",
                status, body
            )));
        }

        let text = gemini_text(&body)?;
        parse_structured(&text)
    }

    fn validate_response(
        &self,
        response: &InvestigationResponse,
    ) -> crate::Result<InvestigationResponse> {
        validate_confidence(response)
    }
}
