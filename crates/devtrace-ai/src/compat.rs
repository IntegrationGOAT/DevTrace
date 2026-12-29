//! Generic OpenAI-compatible AI provider.
//!
//! Most hosted and local LLM APIs expose an OpenAI-style `/chat/completions`
//! and `/models` interface. Built-in providers use their hardcoded official
//! base URL, while custom providers use the user-supplied base URL configured
//! from the UI. An empty model is resolved dynamically from the provider's
//! available models.

use std::time::Duration;

use async_trait::async_trait;
use reqwest::Client;
use serde::{Deserialize, Serialize};

use super::provider::{AiProvider, InvestigationRequest, InvestigationResponse};
use crate::Result;

/// Built-in provider identifiers shown in the UI. Any other non-empty provider
/// name is also accepted and treated as OpenAI-compatible.
pub const SUPPORTED_PROVIDERS: &[&str] = &[
    "groq",
    "openai",
    "anthropic",
    "gemini",
    "openrouter",
    "together",
    "deepseek",
    "mistral",
    "xai",
    "perplexity",
    "fireworks",
    "cerebras",
    "ollama",
    "lmstudio",
    "custom",
];

/// An API key is required for every provider before any inference is allowed.
pub fn requires_api_key(_provider: &str) -> bool {
    true
}

/// Whether a discovered model id looks like a chat/completion model.
pub fn is_usable_model(_provider: &str, id: &str) -> bool {
    let id = id.trim();
    if id.is_empty() {
        return false;
    }
    let lower = id.to_ascii_lowercase();
    const SKIP: &[&str] = &[
        "embed",
        "whisper",
        "tts",
        "dall-e",
        "moderation",
        "audio",
        "realtime",
        "transcribe",
        "transcription",
        "rerank",
        "speech",
        "image",
        "video",
        "sora",
        "aqa",
        "orpheus",
        "canopylabs",
        "prompt-guard",
        "guard",
    ];
    !SKIP.iter().any(|s| lower.contains(s))
}

/// Wire protocol used by a provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Protocol {
    OpenAiCompatible,
    Anthropic,
    Gemini,
}

pub fn protocol_for(provider: &str) -> Protocol {
    match provider.trim().to_ascii_lowercase().as_str() {
        "anthropic" => Protocol::Anthropic,
        "gemini" => Protocol::Gemini,
        _ => Protocol::OpenAiCompatible,
    }
}

/// Hardcoded official API base URL for each built-in provider.
///
/// Built-in providers always use these values; only unknown/custom provider
/// ids require a user-supplied base URL.
pub fn default_base_url(provider: &str) -> Option<&'static str> {
    match provider.trim().to_ascii_lowercase().as_str() {
        "openai" => Some("https://api.openai.com/v1"),
        "anthropic" => Some("https://api.anthropic.com/v1"),
        "gemini" => Some("https://generativelanguage.googleapis.com/v1beta"),
        "groq" => Some("https://api.groq.com/openai/v1"),
        "openrouter" => Some("https://openrouter.ai/api/v1"),
        "together" => Some("https://api.together.xyz/v1"),
        "deepseek" => Some("https://api.deepseek.com/v1"),
        "mistral" => Some("https://api.mistral.ai/v1"),
        "xai" => Some("https://api.x.ai/v1"),
        "perplexity" => Some("https://api.perplexity.ai"),
        "fireworks" => Some("https://api.fireworks.ai/inference/v1"),
        "cerebras" => Some("https://api.cerebras.ai/v1"),
        "ollama" => Some("http://localhost:11434/v1"),
        "lmstudio" => Some("http://localhost:1234/v1"),
        _ => None,
    }
}

/// Any non-empty provider name is supported. The three native protocols are
/// selected by [`protocol_for`]; everything else uses OpenAI-compatible HTTP.
pub fn is_supported_provider(provider: &str) -> bool {
    !provider.trim().is_empty()
        && provider
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ' '))
}

/// Configuration for an AI provider. Built-in providers use hardcoded base
/// URLs, custom providers must supply one, and model may be blank for dynamic
/// discovery at request time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiConfig {
    pub provider: String,
    pub api_key: String,
    pub model: String,
    pub base_url: Option<String>,
    pub timeout_secs: u64,
}

impl ApiConfig {
    /// Normalize the provider id (lowercase, trimmed).
    pub fn normalized_provider(&self) -> String {
        self.provider.trim().to_ascii_lowercase()
    }

    /// Resolve the base URL: hardcoded for built-in providers, user-supplied
    /// and mandatory for unknown/custom providers.
    pub(crate) fn resolve_base_url(&self) -> Result<String> {
        let provider = self.normalized_provider();
        if !is_supported_provider(&provider) {
            return Err(crate::DevTraceError::Ai("provider is required".into()));
        }
        let base = if let Some(default) = default_base_url(&provider) {
            default.to_string()
        } else {
            self.base_url
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .ok_or_else(|| {
                    crate::DevTraceError::Ai(format!(
                        "base URL is required for provider '{provider}'"
                    ))
                })?
        };

        if !(base.starts_with("http://") || base.starts_with("https://")) {
            return Err(crate::DevTraceError::Ai(
                "base URL must start with http:// or https://".into(),
            ));
        }
        Ok(base.trim_end_matches('/').to_string())
    }

    /// Resolve the full chat-completions endpoint URL (OpenAI-compatible).
    pub fn endpoint(&self) -> Result<String> {
        let base = self.resolve_base_url()?;
        if base.ends_with("/chat/completions") {
            Ok(base)
        } else {
            Ok(format!("{base}/chat/completions"))
        }
    }

    /// Resolve the models endpoint URL (OpenAI-compatible).
    pub(crate) fn models_endpoint(&self) -> Result<String> {
        let base = self.resolve_base_url()?;
        if let Some(prefix) = base.strip_suffix("/chat/completions") {
            return Ok(format!("{prefix}/models"));
        }
        if base.ends_with("/models") {
            Ok(base)
        } else {
            Ok(format!("{base}/models"))
        }
    }

    /// Configured model name, or empty when the provider should choose one of
    /// its currently available models at request time.
    pub fn effective_model(&self) -> String {
        self.model.trim().to_string()
    }

    /// Validate the connection fields (provider, API key, base URL).
    pub fn validate_endpoint(&self) -> Result<()> {
        let provider = self.normalized_provider();
        if !is_supported_provider(&provider) {
            return Err(crate::DevTraceError::Ai("provider is required".into()));
        }
        if requires_api_key(&provider) && self.api_key.trim().is_empty() {
            return Err(crate::DevTraceError::Ai(format!(
                "API key is required for provider '{provider}'"
            )));
        }
        self.resolve_base_url()?;
        Ok(())
    }

    /// Validate that the configuration can be used to make requests. Model is
    /// optional and discovered from the provider when blank.
    pub fn validate(&self) -> Result<()> {
        self.validate_endpoint()
    }
}

/// Build an HTTP client using the configured timeout.
pub(crate) fn build_http_client(timeout_secs: u64) -> Result<Client> {
    let timeout = if timeout_secs == 0 { 60 } else { timeout_secs };
    Client::builder()
        .timeout(Duration::from_secs(timeout))
        .build()
        .map_err(|e| crate::DevTraceError::Ai(format!("build http client: {e}")))
}

/// OpenAI-compatible provider implementation.
pub struct OpenAiCompatibleProvider {
    client: Client,
    config: ApiConfig,
}

impl OpenAiCompatibleProvider {
    pub fn new(config: ApiConfig) -> Result<Self> {
        config.validate()?;
        let client = build_http_client(config.timeout_secs)?;
        Ok(Self { client, config })
    }
}

pub(crate) const SYSTEM_PROMPT: &str = "You are DevTrace, a Linux diagnostics assistant. \
Return ONLY a JSON object with keys: summary, probable_root_cause, \
confidence (0..1), severity, supporting_evidence (array), \
possible_solutions (array), required_diagnostic_info (array), \
suggested_verification_steps (array), one_line_fix (string). \
possible_solutions and suggested_verification_steps MUST contain literal, \
ready-to-paste bash commands for a Linux terminal (one command per array item; \
no prose, no explanations, no markdown fences). one_line_fix MUST be a single \
valid one-line bash command that can be pasted directly into a terminal and \
runs the fix using the commands from possible_solutions. Do not fabricate \
system facts. If evidence is insufficient, say so and list what is needed.";

#[derive(Serialize, Deserialize)]
pub(crate) struct ChatMessage {
    pub role: String,
    pub content: String,
}

#[derive(Serialize)]
pub(crate) struct ChatRequest {
    pub model: String,
    pub messages: Vec<ChatMessage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub temperature: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_tokens: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub response_format: Option<ResponseFormat>,
}

impl ChatRequest {
    fn new(model: String, messages: Vec<ChatMessage>) -> Self {
        Self {
            model,
            messages,
            temperature: Some(0.2),
            max_tokens: None,
            response_format: Some(ResponseFormat {
                r#type: "json_object".into(),
            }),
        }
    }

    fn verification(model: String) -> Self {
        // Deliberately omit token/temperature caps: reasoning models (for
        // example gpt-oss on Groq) can spend a tiny cap entirely on reasoning
        // tokens and return an empty final message.
        Self {
            model,
            messages: vec![ChatMessage {
                role: "user".into(),
                content: "Reply with OK.".into(),
            }],
            temperature: None,
            max_tokens: None,
            response_format: None,
        }
    }
}

#[derive(Serialize, Clone)]
pub(crate) struct ResponseFormat {
    pub r#type: String,
}

fn json_value_text(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Array(items) => items
            .iter()
            .map(json_value_text)
            .collect::<Vec<_>>()
            .join(""),
        serde_json::Value::Object(obj) => obj
            .get("text")
            .or_else(|| obj.get("content"))
            .map(json_value_text)
            .unwrap_or_default(),
        _ => String::new(),
    }
}

/// Extract assistant text from an OpenAI-compatible chat completion response.
/// Handles string content, array-of-parts content, and reasoning-only replies
/// (some reasoning models expose their visible text in `reasoning`).
fn extract_chat_text(body: &str) -> Result<String> {
    let value: serde_json::Value = serde_json::from_str(body)
        .map_err(|e| crate::DevTraceError::Ai(format!("parse provider response: {e}")))?;
    let choices = value
        .get("choices")
        .and_then(|v| v.as_array())
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let Some(choice) = choices.first() else {
        return Err(crate::DevTraceError::Ai(format!(
            "empty provider response (no choices): {}",
            error_preview(body)
        )));
    };
    let message = choice.get("message");
    let candidates = [
        message.and_then(|m| m.get("content")),
        message.and_then(|m| m.get("reasoning_content")),
        message.and_then(|m| m.get("reasoning")),
        choice.get("text"),
    ];
    for candidate in candidates.into_iter().flatten() {
        let text = json_value_text(candidate);
        if !text.trim().is_empty() {
            return Ok(text.trim().to_string());
        }
    }
    let finish = choice
        .get("finish_reason")
        .and_then(|v| v.as_str())
        .unwrap_or("unknown");
    Err(crate::DevTraceError::Ai(format!(
        "empty provider response (finish_reason={finish}): {}",
        error_preview(body)
    )))
}

fn error_preview(body: &str) -> String {
    let trimmed = body.trim();
    let preview: String = trimmed.chars().take(300).collect();
    if preview.is_empty() {
        "<empty body>".into()
    } else {
        preview
    }
}

pub(crate) fn strip_code_fence(content: &str) -> &str {
    let trimmed = content.trim();
    if let Some(rest) = trimmed.strip_prefix("```") {
        // Drop an optional language tag on the opening fence line.
        let rest = match rest.find('\n') {
            Some(idx) => &rest[idx + 1..],
            None => rest,
        };
        return rest.strip_suffix("```").map(str::trim).unwrap_or(rest);
    }
    trimmed
}

fn parse_content(body: &str) -> Result<String> {
    extract_chat_text(body)
}

fn parse_response(body: &str) -> Result<InvestigationResponse> {
    let content = parse_content(body)?;
    let json_text = strip_code_fence(&content);
    let investigation: InvestigationResponse = serde_json::from_str(json_text)
        .map_err(|e| crate::DevTraceError::Ai(format!("validate structured response: {e}")))?;
    Ok(investigation)
}

/// Fetch usable model ids from an OpenAI-compatible `/models` endpoint.
pub(crate) async fn fetch_models(config: &ApiConfig) -> Result<Vec<String>> {
    config.validate_endpoint()?;
    let client = build_http_client(config.timeout_secs)?;
    let endpoint = config.models_endpoint()?;
    let provider = config.normalized_provider();

    let mut req = client
        .get(&endpoint)
        .header("Authorization", format!("Bearer {}", config.api_key.trim()));
    if provider == "openrouter" {
        req = req
            .header("HTTP-Referer", "https://devtrace.local")
            .header("X-Title", "DevTrace");
    }
    let resp = req
        .send()
        .await
        .map_err(|e| crate::DevTraceError::Ai(format!("fetch models failed: {e}")))?;
    let status = resp.status();
    let body = resp
        .text()
        .await
        .map_err(|e| crate::DevTraceError::Ai(format!("read models response: {e}")))?;
    if !status.is_success() {
        return Err(crate::DevTraceError::Ai(format!(
            "{provider} models http {}: {}",
            status, body
        )));
    }

    let value: serde_json::Value = serde_json::from_str(&body)
        .map_err(|e| crate::DevTraceError::Ai(format!("parse models response: {e}")))?;
    let entries = value
        .get("data")
        .or_else(|| value.get("models"))
        .and_then(|v| v.as_array())
        .or_else(|| value.as_array())
        .cloned()
        .unwrap_or_default();

    let mut models = Vec::new();
    for entry in entries {
        // Prefer provider metadata when available: skip inactive entries and
        // models whose output is not text (audio/TTS/transcription/etc.).
        if entry.get("active").and_then(|v| v.as_bool()) == Some(false) {
            continue;
        }
        if let Some(modalities) = entry.get("output_modalities").and_then(|v| v.as_array()) {
            if !modalities.is_empty()
                && !modalities.iter().any(|m| {
                    m.as_str()
                        .map(|s| s.eq_ignore_ascii_case("text"))
                        .unwrap_or(false)
                })
            {
                continue;
            }
        }
        let id = entry
            .as_str()
            .map(str::to_string)
            .or_else(|| entry.get("id").and_then(|v| v.as_str()).map(str::to_string))
            .or_else(|| {
                entry
                    .get("name")
                    .and_then(|v| v.as_str())
                    .map(|s| s.trim_start_matches("models/").to_string())
            });
        if let Some(id) = id {
            let id = id.trim().to_string();
            if !id.is_empty()
                && is_usable_model(&provider, &id)
                && !models.iter().any(|m: &String| m == &id)
            {
                models.push(id);
            }
        }
    }
    Ok(models)
}

/// Send a tiny live chat request to verify the key, base URL, and model.
pub(crate) async fn verify_model(config: &ApiConfig, model: &str) -> Result<()> {
    config.validate_endpoint()?;
    if model.trim().is_empty() {
        return Err(crate::DevTraceError::Ai("model is required".into()));
    }
    let client = build_http_client(config.timeout_secs)?;
    let endpoint = config.endpoint()?;
    let provider = config.normalized_provider();
    let payload = ChatRequest::verification(model.trim().to_string());

    let mut req = client
        .post(&endpoint)
        .header("Content-Type", "application/json")
        .header("Authorization", format!("Bearer {}", config.api_key.trim()))
        .json(&payload);
    if provider == "openrouter" {
        req = req
            .header("HTTP-Referer", "https://devtrace.local")
            .header("X-Title", "DevTrace");
    }
    let resp = req
        .send()
        .await
        .map_err(|e| crate::DevTraceError::Ai(format!("verification request failed: {e}")))?;
    let status = resp.status();
    let body = resp
        .text()
        .await
        .map_err(|e| crate::DevTraceError::Ai(format!("read verification response: {e}")))?;
    if !status.is_success() {
        return Err(crate::DevTraceError::Ai(format!(
            "{provider} verification failed (http {}): {}",
            status, body
        )));
    }
    parse_content(&body)?;
    Ok(())
}

#[async_trait]
impl AiProvider for OpenAiCompatibleProvider {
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
        let provider = self.config.normalized_provider();
        let endpoint = self.config.endpoint()?;
        let model = crate::resolve_model_for_config(&self.config).await?;

        let user_prompt = serde_json::to_string(request)
            .map_err(|e| crate::DevTraceError::Ai(format!("serialize request: {e}")))?;

        let messages = vec![
            ChatMessage {
                role: "system".into(),
                content: SYSTEM_PROMPT.into(),
            },
            ChatMessage {
                role: "user".into(),
                content: user_prompt,
            },
        ];
        let payload = ChatRequest::new(model.clone(), messages);

        let add_headers = |mut req: reqwest::RequestBuilder| {
            req = req.header("Content-Type", "application/json").header(
                "Authorization",
                format!("Bearer {}", self.config.api_key.trim()),
            );
            if provider == "openrouter" {
                req = req
                    .header("HTTP-Referer", "https://devtrace.local")
                    .header("X-Title", "DevTrace");
            }
            req
        };

        let req = add_headers(self.client.post(&endpoint).json(&payload));
        let resp = req
            .send()
            .await
            .map_err(|e| crate::DevTraceError::Ai(format!("request failed: {e}")))?;

        let status = resp.status();
        let body = resp
            .text()
            .await
            .map_err(|e| crate::DevTraceError::Ai(format!("read response: {e}")))?;

        if !status.is_success() {
            // Some OpenAI-compatible servers reject `response_format`; retry
            // once without it before surfacing the error.
            if status.as_u16() == 400 && body.to_ascii_lowercase().contains("response_format") {
                let mut retry_payload = ChatRequest::new(
                    model,
                    vec![
                        ChatMessage {
                            role: "system".into(),
                            content: SYSTEM_PROMPT.into(),
                        },
                        ChatMessage {
                            role: "user".into(),
                            content: serde_json::to_string(request).map_err(|e| {
                                crate::DevTraceError::Ai(format!("serialize request: {e}"))
                            })?,
                        },
                    ],
                );
                retry_payload.response_format = None;
                let retry_req = add_headers(self.client.post(&endpoint).json(&retry_payload));
                let retry_resp = retry_req
                    .send()
                    .await
                    .map_err(|e| crate::DevTraceError::Ai(format!("request failed: {e}")))?;
                let retry_status = retry_resp.status();
                let retry_body = retry_resp
                    .text()
                    .await
                    .map_err(|e| crate::DevTraceError::Ai(format!("read response: {e}")))?;
                if !retry_status.is_success() {
                    return Err(crate::DevTraceError::Ai(format!(
                        "{provider} http {}: {}",
                        retry_status, retry_body
                    )));
                }
                return parse_response(&retry_body);
            }
            return Err(crate::DevTraceError::Ai(format!(
                "{provider} http {}: {}",
                status, body
            )));
        }

        parse_response(&body)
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

    fn cfg(provider: &str, key: &str, model: &str, base: Option<&str>) -> ApiConfig {
        ApiConfig {
            provider: provider.into(),
            api_key: key.into(),
            model: model.into(),
            base_url: base.map(str::to_string),
            timeout_secs: 60,
        }
    }

    #[test]
    fn endpoint_uses_configured_base_url() {
        let c = cfg(
            "openai",
            "k",
            "gpt-4o-mini",
            Some("https://api.openai.com/v1"),
        );
        assert_eq!(
            c.endpoint().unwrap(),
            "https://api.openai.com/v1/chat/completions"
        );
        let custom = cfg("custom", "k", "local", Some("http://localhost:8080/v1"));
        assert_eq!(
            custom.endpoint().unwrap(),
            "http://localhost:8080/v1/chat/completions"
        );
    }

    #[test]
    fn builtin_base_urls_are_hardcoded() {
        assert_eq!(
            default_base_url("openai"),
            Some("https://api.openai.com/v1")
        );
        assert_eq!(
            default_base_url("anthropic"),
            Some("https://api.anthropic.com/v1")
        );
        assert_eq!(
            default_base_url("gemini"),
            Some("https://generativelanguage.googleapis.com/v1beta")
        );
        assert_eq!(
            default_base_url("groq"),
            Some("https://api.groq.com/openai/v1")
        );
        assert_eq!(default_base_url("custom"), None);
        assert_eq!(default_base_url("mycorp"), None);

        // A supplied override is ignored for a built-in provider.
        let c = cfg("openai", "k", "", Some("https://evil.example/v1"));
        assert_eq!(c.resolve_base_url().unwrap(), "https://api.openai.com/v1");
        assert_eq!(
            c.endpoint().unwrap(),
            "https://api.openai.com/v1/chat/completions"
        );
    }

    #[test]
    fn api_key_and_custom_base_url_are_mandatory() {
        // Built-in provider gets its base URL automatically.
        assert!(cfg("openai", "k", "", None).validate().is_ok());
        assert!(cfg("ollama", "k", "llama3.1", None).validate().is_ok());
        // Unknown/custom providers still require a base URL.
        assert!(cfg("mycorp", "k", "", None).validate().is_err());
        // API key is mandatory for every provider.
        assert!(cfg("openai", "", "m", None).validate().is_err());
        assert!(cfg("ollama", "", "llama3.1", None).validate().is_err());
        assert!(cfg("mycorp", "", "m", Some("http://localhost:8080/v1"))
            .validate()
            .is_err());
        assert!(cfg("mycorp", "k", "", Some("http://localhost:8080/v1"))
            .validate()
            .is_ok());
    }

    #[test]
    fn strips_json_code_fence() {
        assert_eq!(strip_code_fence("```json\n{\"a\":1}\n```"), "{\"a\":1}");
        assert_eq!(strip_code_fence("{\"a\":1}"), "{\"a\":1}");
    }

    #[test]
    fn filters_non_chat_models() {
        assert!(is_usable_model("openai", "gpt-4o"));
        assert!(!is_usable_model("openai", "text-embedding-3-small"));
        assert!(!is_usable_model("openai", "whisper-1"));
        assert!(!is_usable_model("groq", "canopylabs/orpheus-v1-english"));
        assert!(!is_usable_model(
            "groq",
            "meta-llama/llama-prompt-guard-2-22m"
        ));
        assert!(is_usable_model("groq", "openai/gpt-oss-120b"));
        assert!(!is_usable_model("gemini", "gemini-2.5-flash-preview-tts"));
        assert!(is_usable_model("gemini", "gemini-2.5-flash"));
    }

    #[test]
    fn verification_has_no_token_cap() {
        let value = serde_json::to_value(ChatRequest::verification("m".into())).unwrap();
        assert!(value.get("max_tokens").is_none());
        assert!(value.get("temperature").is_none());
        assert!(value.get("response_format").is_none());
    }

    #[test]
    fn parses_content_variants_and_reasoning() {
        let plain = r#"{"choices":[{"message":{"role":"assistant","content":"OK"}}]}"#;
        assert_eq!(parse_content(plain).unwrap(), "OK");

        let parts = r#"{"choices":[{"message":{"content":[{"type":"text","text":"O"},{"type":"text","text":"K"}]}}]}"#;
        assert_eq!(parse_content(parts).unwrap(), "OK");

        let reasoning = r#"{"choices":[{"message":{"content":"","reasoning":"Thinking..."},"finish_reason":"length"}]}"#;
        assert_eq!(parse_content(reasoning).unwrap(), "Thinking...");

        let empty = r#"{"choices":[{"message":{"content":""},"finish_reason":"length"}]}"#;
        let err = parse_content(empty).unwrap_err().to_string();
        assert!(err.contains("empty provider response"), "{err}");
        assert!(err.contains("finish_reason=length"), "{err}");
    }
}
