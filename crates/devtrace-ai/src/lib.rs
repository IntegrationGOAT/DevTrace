//! AI investigation engine for DevTrace.
//!
//! Integrates with native Anthropic/Gemini clients and standard Inference API providers,
//! prepares investigation context, redacts sensitive data, discovers usable
//! models, verifies credentials with a live request, and validates structured
//! responses. The API key is never exposed to the frontend.

mod brief;
mod compat;
mod context;
mod native;
mod provider;
mod redact;

pub use brief::{brief_log_message, is_big_log};
pub use compat::{
    default_base_url, is_supported_provider, is_usable_model, protocol_for, requires_api_key,
    ApiConfig, InferenceProvider, Protocol, SUPPORTED_PROVIDERS,
};
pub use context::{ContextPreprocessor, InvestigationContext};
pub use devtrace_common::DevTraceError;
pub use devtrace_common::Result;
pub use native::{AnthropicProvider, GeminiProvider};
pub use provider::{AiProvider, InvestigationRequest, InvestigationResponse};
pub use redact::{redact, redact_text};

use devtrace_common::{Diagnosis, Event, Incident, Uuid};

/// Condensed AI requests keep the incident summary, system metadata, and
/// related logs within 7,000 tokens, with 1,000 tokens reserved for the prompt.
pub const CONDENSED_LOG_TOKEN_LIMIT: usize = 7_000;
pub const PROMPT_TOKEN_LIMIT: usize = 1_000;
const CONDENSED_CONTEXT_TOKEN_LIMIT: usize = CONDENSED_LOG_TOKEN_LIMIT + PROMPT_TOKEN_LIMIT;
/// Hard input cap for condensed requests. Provider TPM limits (for example
/// Groq's free-tier 8,000 TPM) count the system prompt, JSON framing, and
/// user prompt too, so keep the whole input under 7,000 tokens and leave
/// headroom for the response.
const CONDENSED_REQUEST_INPUT_TOKEN_LIMIT: usize = 7_000;
const CHAT_FRAMING_RESERVE_TOKENS: usize = 32;

/// Count tokens using the o200k_harmony tokenizer used by Groq/OpenAI
/// gpt-oss models. This matches the provider-side token count closely and
/// avoids char-based estimates undercounting dense logs.
pub fn estimate_tokens(text: &str) -> usize {
    if text.is_empty() {
        return 0;
    }
    tiktoken_rs::o200k_harmony_singleton()
        .encode_ordinary(text)
        .len()
}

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
        Protocol::Inference => compat::fetch_models(config).await,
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
        Protocol::Inference => compat::verify_model(config, model).await,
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
        Protocol::Inference => Ok(Box::new(InferenceProvider::new(config)?)),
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
        incident_summary: redact_text(&request.incident_summary),
        related_events: request
            .related_events
            .iter()
            .map(|s| redact_text(s))
            .collect(),
        package_context: request.package_context.as_deref().map(redact_text),
        system_metadata: redact_text(&request.system_metadata),
        context_limit: request.context_limit,
        user_prompt: request.user_prompt.as_deref().map(redact_text),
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
    build_request_with_prompt(incident, related_events, system_metadata, None)
}

fn truncate_to_tokens(text: &str, max_tokens: usize) -> String {
    let bpe = tiktoken_rs::o200k_harmony_singleton();
    let tokens = bpe.encode_ordinary(text);
    if tokens.len() <= max_tokens {
        return text.to_string();
    }
    if max_tokens == 0 {
        return String::new();
    }
    if max_tokens == 1 {
        return "…".to_string();
    }
    // Reserve two tokens for the appended ellipsis, then decode the prefix.
    let keep = max_tokens.saturating_sub(2).max(1);
    let bytes = bpe.decode_bytes(&tokens[..keep]).unwrap_or_default();
    let mut out = String::from_utf8_lossy(&bytes).to_string();
    out.push('…');
    while estimate_tokens(&out) > max_tokens && out.chars().count() > 1 {
        out.pop();
    }
    if estimate_tokens(&out) > max_tokens {
        return String::new();
    }
    out
}

fn serialized_request_tokens(request: &InvestigationRequest) -> usize {
    let body = serde_json::to_string(request).unwrap_or_default();
    estimate_tokens(compat::SYSTEM_PROMPT) + estimate_tokens(&body)
}

fn condensed_request_input_tokens(request: &InvestigationRequest) -> usize {
    serialized_request_tokens(request) + CHAT_FRAMING_RESERVE_TOKENS
}

/// Keep formatted event lines within a token budget. When the total is
/// already within budget, small logs remain completely untouched.
fn fit_events_to_budget(lines: Vec<String>, budget_tokens: usize) -> Vec<String> {
    if lines.is_empty() {
        return lines;
    }
    let counts: Vec<usize> = lines.iter().map(|line| estimate_tokens(line)).collect();
    let total: usize = counts.iter().sum();
    if total <= budget_tokens {
        return lines;
    }
    if budget_tokens == 0 {
        return Vec::new();
    }

    let avg = (total / lines.len()).max(1);
    let max_events = (budget_tokens / avg).max(1);
    let mut selected: Vec<String> = Vec::new();
    if lines.len() > max_events {
        let head = (max_events / 2).max(1);
        let tail = max_events.saturating_sub(head);
        let omitted = lines.len().saturating_sub(head + tail);
        selected.extend(lines.iter().take(head).cloned());
        selected.push(format!(
            "[{omitted} additional event(s) omitted to stay within the AI context limit]"
        ));
        if tail > 0 {
            selected.extend(lines.iter().skip(lines.len().saturating_sub(tail)).cloned());
        }
    } else {
        selected = lines;
    }

    let per_event = (budget_tokens / selected.len().max(1)).max(1);
    selected
        .into_iter()
        .map(|line| truncate_to_tokens(&line, per_event))
        .collect()
}

/// Build an [`InvestigationRequest`] with optional user-provided instructions.
///
/// By default big logs are condensed to a 5–7 line relevant excerpt before
/// being sent to the AI. Callers can explicitly opt into sending full logs.
pub fn build_request_with_prompt(
    incident: &Incident,
    related_events: &[Event],
    system_metadata: String,
    user_prompt: Option<String>,
) -> InvestigationRequest {
    build_request_with_options(
        incident,
        related_events,
        system_metadata,
        user_prompt,
        false,
    )
}

/// Build an [`InvestigationRequest`] with explicit control over whether full
/// logs are sent. `full_logs = false` (the default) sends condensed 5–7 line
/// excerpts for big logs; `full_logs = true` sends the complete original logs.
pub fn build_request_with_options(
    incident: &Incident,
    related_events: &[Event],
    system_metadata: String,
    user_prompt: Option<String>,
    full_logs: bool,
) -> InvestigationRequest {
    let formatted_events: Vec<String> = related_events
        .iter()
        .map(|event| {
            let normalized = if event.normalized_message.trim().is_empty() {
                event.original_message.as_str()
            } else {
                event.normalized_message.as_str()
            };
            let message = if full_logs {
                if !event.original_message.trim().is_empty() {
                    event.original_message.clone()
                } else {
                    normalized.to_string()
                }
            } else {
                let big_log = is_big_log(&event.original_message) || is_big_log(normalized);
                if big_log {
                    // Never send a complete big log to the AI by default:
                    // condense it to a short 5–7 line excerpt of relevant lines.
                    let source = if is_big_log(&event.original_message) {
                        event.original_message.as_str()
                    } else {
                        normalized
                    };
                    brief_log_message(source)
                } else {
                    normalized.to_string()
                }
            };
            format!(
                "{} [{}] {}: {}",
                event.timestamp,
                event.priority,
                event.application.as_deref().unwrap_or("?"),
                message
            )
        })
        .collect();

    let summary = format!(
        "{} (severity: {}, first seen: {}, events: {})",
        incident.title, incident.severity, incident.first_seen, incident.event_count
    );
    let prompt = user_prompt
        .map(|p| p.trim().to_string())
        .filter(|p| !p.is_empty());

    if full_logs {
        // Sending full logs is an explicit user choice with no limit.
        return InvestigationRequest {
            incident_summary: summary,
            related_events: formatted_events,
            package_context: None,
            system_metadata,
            context_limit: 12_000usize,
            user_prompt: prompt,
        };
    }

    // Condensed mode:
    // - incident + metadata + logs <= 7,000 tokens
    // - user prompt <= 1,000 tokens
    // - whole serialized input (including system prompt/JSON/framing) <= 7,000
    //   tokens so an 8,000 TPM provider such as Groq does not reject it.
    let user_prompt = prompt.map(|p| truncate_to_tokens(&p, PROMPT_TOKEN_LIMIT));
    let prompt_tokens = user_prompt.as_deref().map(estimate_tokens).unwrap_or(0);
    let system_tokens = estimate_tokens(compat::SYSTEM_PROMPT);
    let max_content_budget = CONDENSED_REQUEST_INPUT_TOKEN_LIMIT
        .saturating_sub(prompt_tokens)
        .saturating_sub(system_tokens)
        .saturating_sub(CHAT_FRAMING_RESERVE_TOKENS);
    let content_budget = CONDENSED_LOG_TOKEN_LIMIT.min(max_content_budget);

    let metadata_budget = content_budget / 4;
    let system_metadata = truncate_to_tokens(&system_metadata, metadata_budget);
    let metadata_tokens = estimate_tokens(&system_metadata);
    let remaining = content_budget.saturating_sub(metadata_tokens);
    let summary_budget = (remaining / 4).min(remaining);
    let incident_summary = truncate_to_tokens(&summary, summary_budget);
    let summary_tokens = estimate_tokens(&incident_summary);
    let mut event_budget = remaining.saturating_sub(summary_tokens);

    let mut related_events = fit_events_to_budget(formatted_events.clone(), event_budget);
    let mut request = InvestigationRequest {
        incident_summary,
        related_events,
        package_context: None,
        system_metadata,
        context_limit: CONDENSED_CONTEXT_TOKEN_LIMIT,
        user_prompt,
    };

    // JSON escaping (newlines, quotes, etc.) can add tokens beyond the raw
    // field sizes, so verify the exact serialized payload and trim events
    // until the full input fits the safe provider budget.
    loop {
        let total = condensed_request_input_tokens(&request);
        if total <= CONDENSED_REQUEST_INPUT_TOKEN_LIMIT {
            break;
        }
        let excess = total - CONDENSED_REQUEST_INPUT_TOKEN_LIMIT;
        let step = excess.max(16);
        if event_budget <= step {
            related_events = Vec::new();
            event_budget = 0;
        } else {
            event_budget -= step;
            related_events = fit_events_to_budget(formatted_events.clone(), event_budget);
        }
        let empty = related_events.is_empty();
        request.related_events = related_events;
        if empty {
            break;
        }
    }

    // Defensive fallback for pathological escaping in metadata/summary/prompt:
    // shrink non-event fields until the whole serialized input fits.
    while condensed_request_input_tokens(&request) > CONDENSED_REQUEST_INPUT_TOKEN_LIMIT {
        let excess = condensed_request_input_tokens(&request) - CONDENSED_REQUEST_INPUT_TOKEN_LIMIT;
        let summary_tokens = estimate_tokens(&request.incident_summary);
        if summary_tokens > 16 {
            let target = summary_tokens.saturating_sub(excess.max(8)).max(16);
            request.incident_summary = truncate_to_tokens(&request.incident_summary, target);
            continue;
        }
        let metadata_tokens = estimate_tokens(&request.system_metadata);
        if metadata_tokens > 16 {
            let target = metadata_tokens.saturating_sub(excess.max(8)).max(16);
            request.system_metadata = truncate_to_tokens(&request.system_metadata, target);
            continue;
        }
        let prompt_tokens = request
            .user_prompt
            .as_deref()
            .map(estimate_tokens)
            .unwrap_or(0);
        if prompt_tokens > 0 {
            let target = prompt_tokens.saturating_sub(excess.max(8));
            let trimmed = request
                .user_prompt
                .as_deref()
                .map(|p| truncate_to_tokens(p, target))
                .unwrap_or_default();
            request.user_prompt = if trimmed.is_empty() {
                None
            } else {
                Some(trimmed)
            };
            continue;
        }
        break;
    }

    request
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

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{TimeZone, Utc};
    use devtrace_common::{IncidentStatus, Priority, Severity, Source};

    fn sample_incident() -> Incident {
        let at = Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap();
        Incident {
            id: Uuid::new_v4(),
            title: "svc: error".into(),
            severity: Severity::Error,
            status: IncidentStatus::Open,
            fingerprint: "fp".into(),
            first_seen: at,
            last_seen: at,
            event_count: 1,
            application: Some("svc".into()),
            service: None,
        }
    }

    fn sample_event(message: &str) -> Event {
        let at = Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap();
        Event {
            id: Uuid::new_v4(),
            source: Source::SystemJournal,
            timestamp: at,
            priority: Priority::Error,
            application: Some("svc".into()),
            service: None,
            pid: Some(42),
            original_message: message.into(),
            normalized_message: message.into(),
            fingerprint: "fp".into(),
            metadata: serde_json::json!({}),
        }
    }

    #[test]
    fn small_logs_are_forwarded_verbatim() {
        let msg = "svc: connection refused";
        let req = build_request_with_prompt(
            &sample_incident(),
            &[sample_event(msg)],
            String::new(),
            None,
        );
        assert_eq!(req.related_events.len(), 1);
        assert!(req.related_events[0].ends_with(msg));
        assert!(!req.related_events[0].contains("condensed log"));
    }

    #[test]
    fn big_logs_are_briefed_before_sending() {
        let mut msg = String::from("INFO startup\n");
        for _ in 0..400 {
            msg.push_str("DEBUG repeating verbose noise line\n");
        }
        msg.push_str("FATAL failed to open database: permission denied\n");
        let req = build_request_with_prompt(
            &sample_incident(),
            &[sample_event(&msg)],
            String::new(),
            None,
        );
        assert_eq!(req.related_events.len(), 1);
        let line = &req.related_events[0];
        assert!(line.chars().count() < 1500);
        assert!(line.contains("FATAL failed to open database"));
        assert!(line.contains("condensed log"));
        assert!(
            line.lines()
                .filter(|l| l.contains("repeating verbose noise line"))
                .count()
                <= 4
        );
        assert!(!line.contains(&msg));
        // Metadata prefix shares the first line; the excerpt itself is 5–7 lines.
        assert!((5..=7).contains(&line.lines().count()));
    }

    #[test]
    fn full_logs_are_sent_only_when_explicitly_requested() {
        let mut msg = String::from("INFO startup\n");
        for _ in 0..400 {
            msg.push_str("DEBUG repeating verbose noise line\n");
        }
        msg.push_str("FATAL failed to open database: permission denied\n");
        let req = build_request_with_options(
            &sample_incident(),
            &[sample_event(&msg)],
            String::new(),
            None,
            true,
        );
        assert_eq!(req.related_events.len(), 1);
        let line = &req.related_events[0];
        assert!(line.contains(&msg));
        assert!(!line.contains("condensed log"));
    }

    fn request_context_tokens(req: &InvestigationRequest) -> usize {
        let mut tokens = estimate_tokens(&req.incident_summary)
            + estimate_tokens(&req.system_metadata)
            + req
                .package_context
                .as_deref()
                .map(estimate_tokens)
                .unwrap_or(0);
        tokens += req
            .related_events
            .iter()
            .map(|line| estimate_tokens(line))
            .sum::<usize>();
        tokens
    }

    #[test]
    fn event_context_stays_within_budget() {
        let events: Vec<Event> = (0..600)
            .map(|i| sample_event(&format!("WARN request failed with timeout id {i}")))
            .collect();
        let req = build_request_with_prompt(&sample_incident(), &events, String::new(), None);
        assert!(request_context_tokens(&req) <= CONDENSED_LOG_TOKEN_LIMIT);
        assert!(req
            .related_events
            .iter()
            .any(|line| line.contains("additional event(s) omitted")));
    }

    #[test]
    fn condensed_request_caps_incident_and_logs_at_7000_tokens_and_prompt_at_1000() {
        let mut events: Vec<Event> = (0..300)
            .map(|i| sample_event(&format!("WARN failure event number {i}")))
            .collect();
        events.push(sample_event(&format!(
            "FATAL failed to mount filesystem: permission denied\n{}",
            "DEBUG verbose payload line\n".repeat(500)
        )));
        let huge_metadata = "Linux host 6.18 x86_64\n".repeat(2000);
        let huge_prompt = "focus on disk errors ".repeat(1000);
        let req = build_request_with_prompt(
            &sample_incident(),
            &events,
            huge_metadata,
            Some(huge_prompt),
        );

        assert!(request_context_tokens(&req) <= CONDENSED_LOG_TOKEN_LIMIT);
        assert!(
            condensed_request_input_tokens(&req) <= CONDENSED_REQUEST_INPUT_TOKEN_LIMIT,
            "serialized input must fit the provider TPM-safe budget"
        );
        assert_eq!(
            req.context_limit,
            CONDENSED_LOG_TOKEN_LIMIT + PROMPT_TOKEN_LIMIT
        );
        let prompt = req.user_prompt.as_deref().unwrap_or_default();
        assert!(estimate_tokens(prompt) <= PROMPT_TOKEN_LIMIT);
        assert!(!prompt.is_empty());
        assert!(!req.system_metadata.is_empty());
        assert!(!req.incident_summary.is_empty());
        assert!(!req.related_events.is_empty());
    }

    #[test]
    fn full_logs_have_no_token_limit() {
        let mut msg = String::from("INFO startup\n");
        for _ in 0..400 {
            msg.push_str("DEBUG repeating verbose noise line\n");
        }
        msg.push_str("FATAL failed to open database: permission denied\n");
        let events: Vec<Event> = (0..50).map(|_| sample_event(&msg)).collect();
        let huge_prompt = "focus on disk errors ".repeat(1000);
        let req = build_request_with_options(
            &sample_incident(),
            &events,
            "metadata".repeat(5000),
            Some(huge_prompt.clone()),
            true,
        );
        assert_eq!(req.related_events.len(), events.len());
        assert!(req.related_events.iter().all(|line| line.contains(&msg)));
        assert!(!req
            .related_events
            .iter()
            .any(|line| line.contains("omitted")));
        assert!(request_context_tokens(&req) > CONDENSED_LOG_TOKEN_LIMIT);
        assert_eq!(req.user_prompt.as_deref(), Some(huge_prompt.trim()));
        assert_eq!(req.context_limit, 12_000);
    }
}
