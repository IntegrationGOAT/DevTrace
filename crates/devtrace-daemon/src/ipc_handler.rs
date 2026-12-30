//! Real IPC handler for the daemon: serves incidents, kernel events, logs,
//! settings, provider configuration, and AI investigations from storage.

use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use chrono::{DateTime, Utc};
use devtrace_common::{
    DevTraceError, Incident, IncidentStatus, Priority, Result, Severity, Source, Uuid,
};
use devtrace_ipc::{IpcHandler, IpcRequest};
use devtrace_storage::Database;

/// IPC handler backed by the daemon's SQLite database.
pub struct DaemonIpcHandler {
    db: Arc<Database>,
    /// Shared with collector threads: `true` pauses collection.
    paused: Arc<AtomicBool>,
    started_at: DateTime<Utc>,
}

impl DaemonIpcHandler {
    pub fn new(db: Arc<Database>, paused: Arc<AtomicBool>) -> Self {
        Self {
            db,
            paused,
            started_at: Utc::now(),
        }
    }
}

impl IpcHandler for DaemonIpcHandler {
    fn handle(
        &self,
        request: &IpcRequest,
    ) -> Pin<Box<dyn Future<Output = Result<serde_json::Value>> + Send>> {
        let req = request.clone();
        let db = self.db.clone();
        let paused = self.paused.clone();
        let started_at = self.started_at;

        Box::pin(async move {
            match req.method.as_str() {
                "daemon.status" => daemon_status_json(&db, &paused, started_at).await,

                "monitoring.set" => {
                    let enabled = req
                        .params
                        .get("enabled")
                        .and_then(|v| v.as_bool())
                        .ok_or_else(|| {
                            DevTraceError::Ipc("monitoring 'enabled' boolean is required".into())
                        })?;
                    paused.store(!enabled, Ordering::Relaxed);
                    let mut status = daemon_status_json(&db, &paused, started_at).await?;
                    status["monitoring"] = serde_json::json!(enabled);
                    Ok(status)
                }

                "logs.clear" => {
                    let (events, incidents) = db.clear_all_logs().await?;
                    Ok(serde_json::json!({
                        "cleared": true,
                        "events": events,
                        "incidents": incidents,
                    }))
                }

                "autostart.set" => {
                    let enabled = req
                        .params
                        .get("enabled")
                        .and_then(|v| v.as_bool())
                        .ok_or_else(|| {
                            DevTraceError::Ipc("autostart 'enabled' boolean is required".into())
                        })?;
                    let status = crate::autostart::set_enabled(enabled)
                        .map_err(|e| DevTraceError::Ipc(format!("update autostart: {e}")))?;
                    Ok(status.to_json())
                }

                "incidents.list" => {
                    let query = req
                        .params
                        .get("query")
                        .and_then(|v| v.as_str())
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string);
                    let limit = req
                        .params
                        .get("limit")
                        .and_then(|v| v.as_i64())
                        .unwrap_or(200);
                    let incidents = db
                        .search_incidents_excluding_source(
                            query.as_deref(),
                            Source::KernelJournal,
                            None,
                            None,
                            limit,
                        )
                        .await?;
                    let filtered: Vec<_> = incidents
                        .into_iter()
                        .filter(|i| !devtrace_engine::is_noise_message(&i.title))
                        .collect();
                    Ok(serde_json::to_value(filtered).map_err(DevTraceError::Serialization)?)
                }

                "kernel.list" => {
                    let query = req
                        .params
                        .get("query")
                        .and_then(|v| v.as_str())
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string);
                    let limit = req
                        .params
                        .get("limit")
                        .and_then(|v| v.as_i64())
                        .unwrap_or(500);
                    let events = db
                        .search_events(query.as_deref(), Some(Source::KernelJournal), None, limit)
                        .await?;
                    let filtered: Vec<_> = events
                        .into_iter()
                        .filter(|e| {
                            e.priority != Priority::Debug
                                && !devtrace_engine::is_noise_message(&e.original_message)
                        })
                        .collect();
                    Ok(serde_json::to_value(filtered).map_err(DevTraceError::Serialization)?)
                }

                "incidents.get" => {
                    let id = parse_uuid_param(&req.params, "id")?;
                    let incident = db
                        .get_incident(id)
                        .await?
                        .ok_or_else(|| DevTraceError::NotFound(format!("incident {id}")))?;
                    let events = db.list_events_for_incident(id).await?;
                    let diagnoses = db.list_diagnoses_for_incident(id).await?;
                    Ok(serde_json::json!({
                        "incident": incident,
                        "events": events,
                        "diagnoses": diagnoses,
                    }))
                }

                "events.search" => {
                    let query = req
                        .params
                        .get("query")
                        .and_then(|v| v.as_str())
                        .filter(|s| !s.is_empty())
                        .map(|s| s.to_string());
                    let limit = req
                        .params
                        .get("limit")
                        .and_then(|v| v.as_i64())
                        .unwrap_or(200);
                    // Kernel events are only exposed through kernel.list.
                    let events = db
                        .search_events_excluding_source(
                            query.as_deref(),
                            Source::KernelJournal,
                            limit,
                        )
                        .await?;
                    let filtered: Vec<_> = events
                        .into_iter()
                        .filter(|e| !devtrace_engine::is_noise_message(&e.original_message))
                        .collect();
                    Ok(serde_json::to_value(filtered).map_err(DevTraceError::Serialization)?)
                }

                "diagnosis.start" => {
                    let incident_id = if req
                        .params
                        .get("incident_id")
                        .and_then(|v| v.as_str())
                        .is_some()
                    {
                        parse_uuid_param(&req.params, "incident_id")?
                    } else {
                        let event_id = parse_uuid_param(&req.params, "event_id")?;
                        incident_id_for_event(&db, event_id).await?
                    };
                    let prompt = req
                        .params
                        .get("prompt")
                        .and_then(|v| v.as_str())
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string);
                    let full_logs = req
                        .params
                        .get("full_logs")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                    run_diagnosis(&db, incident_id, prompt, full_logs).await
                }

                "history.list" => {
                    let limit = req
                        .params
                        .get("limit")
                        .and_then(|v| v.as_i64())
                        .unwrap_or(100);
                    let items = db.list_diagnosis_history(limit).await?;
                    Ok(serde_json::Value::Array(items))
                }

                "system.info" => {
                    let os = std::fs::read_to_string(devtrace_common::constants::OS_RELEASE_PATH)
                        .unwrap_or_default();
                    Ok(serde_json::json!({ "os_release": os.trim() }))
                }

                "settings.get" => {
                    let retention = db
                        .get_setting("retention_days")
                        .await?
                        .unwrap_or_else(|| "30".into());
                    let monitoring = !paused.load(Ordering::Relaxed);
                    Ok(serde_json::json!({
                        "monitoring_enabled": monitoring,
                        "retention_days": retention.parse::<i64>().unwrap_or(30),
                    }))
                }

                "provider.get" => get_provider(&db).await,

                "provider.update" => update_provider(&db, &req.params).await,

                "provider.models" => list_provider_models(&db, &req.params).await,

                "provider.clear" => {
                    let deleted = db
                        .delete_settings(&[
                            SETTING_PROVIDER,
                            SETTING_API_KEY,
                            SETTING_MODEL,
                            SETTING_BASE_URL,
                        ])
                        .await?;
                    Ok(serde_json::json!({
                        "cleared": true,
                        "deleted": deleted,
                        "provider": "",
                        "model": "",
                        "base_url": "",
                        "has_api_key": false,
                        "configured": false,
                    }))
                }

                other => Err(DevTraceError::NotFound(format!("unknown method: {other}"))),
            }
        })
    }
}

/// Build the live daemon status payload, including severity counts.
async fn daemon_status_json(
    db: &Database,
    paused: &Arc<AtomicBool>,
    started_at: DateTime<Utc>,
) -> Result<serde_json::Value> {
    let incidents = db
        .list_incidents_excluding_source(Source::KernelJournal, None, None, 500)
        .await?;
    let mut critical = 0i64;
    let mut error = 0i64;
    let mut warning = 0i64;
    for inc in incidents
        .into_iter()
        .filter(|i| !devtrace_engine::is_noise_message(&i.title))
    {
        match inc.severity {
            Severity::Critical => critical += 1,
            Severity::Error => error += 1,
            Severity::Warning => warning += 1,
            _ => {}
        }
    }
    let autostart = crate::autostart::status();
    Ok(serde_json::json!({
        "online": true,
        "monitoring": !paused.load(Ordering::Relaxed),
        "autostart": autostart.enabled,
        "version": env!("CARGO_PKG_VERSION"),
        "uptime_secs": (Utc::now() - started_at).num_seconds(),
        "critical": critical,
        "error": error,
        "warning": warning,
        "capabilities": {
            "ai_log_briefing": true,
            "ai_full_logs_toggle": true,
            "ai_condensed_log_token_limit": devtrace_ai::CONDENSED_LOG_TOKEN_LIMIT,
            "ai_prompt_token_limit": devtrace_ai::PROMPT_TOKEN_LIMIT,
        },
    }))
}

/// Extract a UUID string parameter from request params.
fn parse_uuid_param(params: &serde_json::Value, key: &str) -> Result<Uuid> {
    params
        .get(key)
        .and_then(|v| v.as_str())
        .and_then(|s| Uuid::parse_str(s).ok())
        .ok_or_else(|| DevTraceError::Ipc(format!("missing or invalid '{key}' parameter")))
}

/// Find the incident linked to an event, or create one for a kernel/log event
/// so it can be investigated directly from the Kernel pane.
async fn incident_id_for_event(db: &Database, event_id: Uuid) -> Result<Uuid> {
    let event = db
        .get_event(event_id)
        .await?
        .ok_or_else(|| DevTraceError::NotFound(format!("event {event_id}")))?;
    if let Some(incident) = db.find_incident_for_event(event_id).await? {
        return Ok(incident.id);
    }
    if let Some(existing) = db
        .find_open_incident_by_fingerprint(&event.fingerprint)
        .await?
    {
        let _ = db.link_incident_event(existing.id, event.id).await;
        return Ok(existing.id);
    }
    let incident = Incident {
        id: Uuid::new_v4(),
        title: devtrace_engine::group_title(&event),
        severity: devtrace_engine::classify_severity(&event),
        status: IncidentStatus::Open,
        fingerprint: event.fingerprint.clone(),
        first_seen: event.timestamp,
        last_seen: event.timestamp,
        event_count: 1,
        application: event.application.clone(),
        service: event.service.clone(),
    };
    db.insert_incident(&incident).await?;
    db.link_incident_event(incident.id, event.id).await?;
    Ok(incident.id)
}

const SETTING_PROVIDER: &str = "ai_provider";
const SETTING_API_KEY: &str = "ai_api_key";
const SETTING_MODEL: &str = "ai_model";
const SETTING_BASE_URL: &str = "ai_base_url";

/// Load the user-configured provider from SQLite. There is deliberately no
/// environment/CLI fallback and no default provider/base URL/model.
async fn load_api_config(db: &Database) -> Result<Option<devtrace_ai::ApiConfig>> {
    let provider = match db.get_setting(SETTING_PROVIDER).await? {
        Some(p) if !p.trim().is_empty() => p.trim().to_ascii_lowercase(),
        _ => return Ok(None),
    };
    let api_key = db.get_setting(SETTING_API_KEY).await?.unwrap_or_default();
    let model = db.get_setting(SETTING_MODEL).await?.unwrap_or_default();
    let base_url = if let Some(default) = devtrace_ai::default_base_url(&provider) {
        default.to_string()
    } else {
        db.get_setting(SETTING_BASE_URL).await?.unwrap_or_default()
    };
    Ok(Some(devtrace_ai::ApiConfig {
        provider,
        api_key,
        model,
        base_url: if base_url.trim().is_empty() {
            None
        } else {
            Some(base_url)
        },
        timeout_secs: 60,
    }))
}

/// Build the frontend-safe provider status view. The API key itself is never
/// returned — only whether one is stored.
fn provider_status_json(config: &devtrace_ai::ApiConfig) -> serde_json::Value {
    let provider = config.normalized_provider();
    let model = config.effective_model();
    serde_json::json!({
        "provider": provider,
        "model": model,
        "base_url": config.base_url.clone().unwrap_or_default(),
        "has_api_key": !config.api_key.trim().is_empty(),
        "configured": config.validate_endpoint().is_ok(),
    })
}

async fn get_provider(db: &Database) -> Result<serde_json::Value> {
    match load_api_config(db).await? {
        Some(config) => Ok(provider_status_json(&config)),
        None => Ok(serde_json::json!({
            "provider": "",
            "model": "",
            "base_url": "",
            "has_api_key": false,
            "configured": false,
        })),
    }
}

fn required_param(params: &serde_json::Value, key: &str) -> Result<String> {
    params
        .get(key)
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .ok_or_else(|| DevTraceError::Ipc(format!("{key} is required")))
}

/// Hardcoded base URL for built-in providers; custom providers must supply
/// `base_url` explicitly.
fn resolve_base_url_for(provider: &str, params: &serde_json::Value) -> Result<String> {
    if let Some(default) = devtrace_ai::default_base_url(provider) {
        return Ok(default.to_string());
    }
    let base = required_param(params, "base_url")?;
    Ok(base.trim().trim_end_matches('/').to_string())
}

async fn resolve_api_key_for(
    db: &Database,
    provider: &str,
    params: &serde_json::Value,
) -> Result<String> {
    let requested = params
        .get("api_key")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or("")
        .to_string();
    if !requested.is_empty() {
        return Ok(requested);
    }
    // Reuse a saved key only for the exact same provider.
    let old_provider = db
        .get_setting(SETTING_PROVIDER)
        .await?
        .map(|s| s.trim().to_ascii_lowercase());
    if old_provider.as_deref() == Some(provider) {
        let saved = db.get_setting(SETTING_API_KEY).await?.unwrap_or_default();
        if !saved.trim().is_empty() {
            return Ok(saved);
        }
    }
    Err(DevTraceError::Ipc(format!(
        "API key is required for provider '{provider}'"
    )))
}

fn build_config_from_params(
    provider: &str,
    api_key: String,
    base_url: &str,
    model: String,
) -> Result<devtrace_ai::ApiConfig> {
    if !devtrace_ai::is_supported_provider(provider) {
        return Err(DevTraceError::Ipc("provider is required".into()));
    }
    let base_url = base_url.trim().trim_end_matches('/').to_string();
    if base_url.is_empty() {
        return Err(DevTraceError::Ipc("base URL is required".into()));
    }
    if !(base_url.starts_with("http://") || base_url.starts_with("https://")) {
        return Err(DevTraceError::Ipc(
            "base URL must start with http:// or https://".into(),
        ));
    }
    let config = devtrace_ai::ApiConfig {
        provider: provider.to_string(),
        api_key,
        model: model.trim().to_string(),
        base_url: Some(base_url),
        timeout_secs: 60,
    };
    config
        .validate_endpoint()
        .map_err(|e| DevTraceError::Ipc(e.to_string()))?;
    Ok(config)
}

async fn update_provider(db: &Database, params: &serde_json::Value) -> Result<serde_json::Value> {
    let provider = required_param(params, "provider")?.to_ascii_lowercase();
    if !devtrace_ai::is_supported_provider(&provider) {
        return Err(DevTraceError::Ipc("provider is required".into()));
    }
    let base_url = resolve_base_url_for(&provider, params)?;
    let api_key = resolve_api_key_for(db, &provider, params).await?;
    let model = params
        .get("model")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let config = build_config_from_params(&provider, api_key, &base_url, model)?;

    // Verify live by sending a small request and requiring a proper response.
    let outcome = devtrace_ai::verify_config(&config)
        .await
        .map_err(|e| DevTraceError::Ipc(format!("API verification failed: {e}")))?;

    db.set_setting(SETTING_PROVIDER, &provider).await?;
    db.set_setting(SETTING_API_KEY, &config.api_key).await?;
    db.set_setting(SETTING_MODEL, &config.model).await?;
    db.set_setting(SETTING_BASE_URL, config.base_url.as_deref().unwrap_or(""))
        .await?;

    let mut status = provider_status_json(&config);
    status["verified"] = serde_json::json!(true);
    status["resolved_model"] = serde_json::json!(outcome.resolved_model);
    status["available_models"] = serde_json::json!(outcome.models);
    Ok(status)
}

async fn list_provider_models(
    db: &Database,
    params: &serde_json::Value,
) -> Result<serde_json::Value> {
    let provider = required_param(params, "provider")?.to_ascii_lowercase();
    if !devtrace_ai::is_supported_provider(&provider) {
        return Err(DevTraceError::Ipc("provider is required".into()));
    }
    let base_url = resolve_base_url_for(&provider, params)?;
    let api_key = resolve_api_key_for(db, &provider, params).await?;
    let config = build_config_from_params(&provider, api_key, &base_url, String::new())?;
    let models = devtrace_ai::list_models(&config)
        .await
        .map_err(|e| DevTraceError::Ipc(format!("fetch models failed: {e}")))?;
    Ok(serde_json::json!({
        "provider": provider,
        "models": models,
    }))
}

/// Investigate an incident using the configured AI provider: load the
/// incident and its events, build a redacted context, and ask the provider
/// for a structured diagnosis.
async fn run_diagnosis(
    db: &Database,
    incident_id: Uuid,
    user_prompt: Option<String>,
    full_logs: bool,
) -> Result<serde_json::Value> {
    let incident = db
        .get_incident(incident_id)
        .await?
        .ok_or_else(|| DevTraceError::NotFound(format!("incident {incident_id}")))?;
    let events = db.list_events_for_incident(incident_id).await?;

    let os_metadata =
        std::fs::read_to_string(devtrace_common::constants::OS_RELEASE_PATH).unwrap_or_default();

    let request = devtrace_ai::build_request_with_options(
        &incident,
        &events,
        os_metadata,
        user_prompt,
        full_logs,
    );

    let mut config = load_api_config(db).await?.ok_or_else(|| {
        DevTraceError::Ai(
            "No AI provider configured. Open the API tab and select a provider and enter an API key."
                .into(),
        )
    })?;
    config
        .validate_endpoint()
        .map_err(|e| DevTraceError::Ai(e.to_string()))?;
    if config.effective_model().is_empty() {
        config.model = devtrace_ai::resolve_model_for_config(&config).await?;
    }
    let provider = devtrace_ai::create_provider(config)?;
    let response = devtrace_ai::investigate(provider.as_ref(), &request).await?;
    let now = Utc::now();
    let diagnosis_id = Uuid::new_v4();

    if let Err(e) = db
        .insert_diagnosis(
            diagnosis_id,
            incident_id,
            &response.probable_root_cause,
            response.confidence,
            &response.supporting_evidence,
            &response.summary,
            now,
        )
        .await
    {
        tracing::warn!("failed to persist diagnosis: {e}");
    } else {
        let verification_text = response.suggested_verification_steps.join("\n");
        let _ = db
            .insert_fix_proposal_simple(
                Uuid::new_v4(),
                diagnosis_id,
                &response.probable_root_cause,
                &response.possible_solutions,
                &response.summary,
                &verification_text,
            )
            .await;
    }

    Ok(serde_json::json!({
        "id": diagnosis_id.to_string(),
        "at": now.to_rfc3339(),
        "incident": {
            "id": incident.id.to_string(),
            "title": incident.title,
            "severity": incident.severity.to_string(),
            "status": incident.status.to_string(),
        },
        "diagnosis": {
            "root_cause": response.probable_root_cause,
            "summary": response.summary,
            "confidence": response.confidence,
            "severity": response.severity,
            "evidence": response.supporting_evidence,
            "solutions": response.possible_solutions,
            "required_info": response.required_diagnostic_info,
            "verification_steps": response.suggested_verification_steps,
            "one_line_fix": response.one_line_fix(),
        },
    }))
}
