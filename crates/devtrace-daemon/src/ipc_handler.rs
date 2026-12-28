//! Real IPC handler for the daemon: serves incidents, events, settings, and
//! AI investigations from storage. This replaces the placeholder handler that
//! returned mock data — the UI now shows real, collected data.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use chrono::{DateTime, Utc};
use devtrace_common::{DevTraceError, Result, Severity, Uuid};
use devtrace_ipc::{IpcHandler, IpcRequest};
use devtrace_storage::Database;

/// IPC handler backed by the daemon's SQLite database.
pub struct DaemonIpcHandler {
    db: Arc<Database>,
    monitoring: bool,
    started_at: DateTime<Utc>,
}

impl DaemonIpcHandler {
    pub fn new(db: Arc<Database>, monitoring: bool) -> Self {
        Self {
            db,
            monitoring,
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
        let monitoring = self.monitoring;
        let started_at = self.started_at;

        Box::pin(async move {
            match req.method.as_str() {
                "daemon.status" => {
                    let incidents = db.list_incidents(None, None, 500).await?;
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
                    Ok(serde_json::json!({
                        "online": true,
                        "monitoring": monitoring,
                        "version": env!("CARGO_PKG_VERSION"),
                        "uptime_secs": (Utc::now() - started_at).num_seconds(),
                        "critical": critical,
                        "error": error,
                        "warning": warning,
                    }))
                }

                "incidents.list" => {
                    let incidents = db.list_incidents(None, None, 200).await?;
                    let filtered: Vec<_> = incidents
                        .into_iter()
                        .filter(|i| !devtrace_engine::is_noise_message(&i.title))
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
                    let events = db
                        .search_events(query.as_deref(), None, None, limit)
                        .await?;
                    let filtered: Vec<_> = events
                        .into_iter()
                        .filter(|e| !devtrace_engine::is_noise_message(&e.original_message))
                        .collect();
                    Ok(serde_json::to_value(filtered).map_err(DevTraceError::Serialization)?)
                }

                "diagnosis.start" => {
                    let incident_id = parse_uuid_param(&req.params, "incident_id")?;
                    run_diagnosis(&db, incident_id).await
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
                    Ok(serde_json::json!({
                        "monitoring_enabled": monitoring,
                        "retention_days": retention.parse::<i64>().unwrap_or(30),
                    }))
                }

                other => Err(DevTraceError::NotFound(format!(
                    "unknown method: {other}"
                ))),
            }
        })
    }
}

/// Extract a UUID string parameter from request params.
fn parse_uuid_param(params: &serde_json::Value, key: &str) -> Result<Uuid> {
    params
        .get(key)
        .and_then(|v| v.as_str())
        .and_then(|s| Uuid::parse_str(s).ok())
        .ok_or_else(|| DevTraceError::Ipc(format!("missing or invalid '{key}' parameter")))
}

/// Investigate an incident with Groq: load the incident and its events,
/// build a redacted context, and ask the AI for a structured diagnosis.
///
/// Returns an error (surfaced to the UI) when the API key is not configured
/// or the network is unavailable — never a fabricated diagnosis.
async fn run_diagnosis(db: &Database, incident_id: Uuid) -> Result<serde_json::Value> {
    let incident = db
        .get_incident(incident_id)
        .await?
        .ok_or_else(|| DevTraceError::NotFound(format!("incident {incident_id}")))?;
    let events = db.list_events_for_incident(incident_id).await?;

    let os_metadata = std::fs::read_to_string(devtrace_common::constants::OS_RELEASE_PATH)
        .unwrap_or_default();

    let request = devtrace_ai::build_request(&incident, &events, os_metadata);

    let config = devtrace_ai::GroqConfig::from_env().ok_or_else(|| {
        DevTraceError::Ai(
            "GROQ_API_KEY is not set. Export it and restart the daemon to enable AI investigations."
                .into(),
        )
    })?;
    let provider = devtrace_ai::GroqProvider::new(config)?;
    let response = devtrace_ai::investigate(&provider, &request).await?;
    let now = Utc::now();
    let diagnosis_id = Uuid::new_v4();

    // Persist diagnosis & proposed fixes so Resolution History and timelines
    // retain investigations across restarts.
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
        },
    }))
}