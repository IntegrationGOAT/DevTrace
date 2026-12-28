//! Tauri command handlers exposed to the React frontend.
//!
//! All commands forward calls to the DevTrace daemon over the Unix domain
//! socket IPC. No data is fabricated — if the daemon is not reachable,
//! commands return an honest error.

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tauri::State;

mod ipc_client;
use ipc_client::DaemonIpcClient;

/// Shared daemon IPC client, managed by Tauri state.
pub struct DaemonState {
    pub client: Arc<DaemonIpcClient>,
}

impl Default for DaemonState {
    fn default() -> Self {
        Self {
            client: Arc::new(DaemonIpcClient::new()),
        }
    }
}

/// Response for daemon_status command.
#[derive(Debug, Serialize, Deserialize)]
pub struct DaemonStatus {
    pub connected: bool,
    pub version: String,
}

/// Response for incidents_list command.
#[derive(Debug, Serialize, Deserialize)]
pub struct IncidentListItem {
    pub id: String,
    pub title: String,
    pub severity: String,
    pub status: String,
    pub event_count: u64,
    pub application: Option<String>,
    pub service: Option<String>,
    pub first_seen: String,
    pub last_seen: String,
}

/// Response for incidents_get command.
#[derive(Debug, Serialize, Deserialize)]
pub struct IncidentDetailResponse {
    pub incident: IncidentListItem,
    pub events: Vec<serde_json::Value>,
}

/// Response for events_search command.
#[derive(Debug, Serialize, Deserialize)]
pub struct EventItem {
    pub id: String,
    pub source: String,
    pub timestamp: String,
    pub priority: String,
    pub application: Option<String>,
    pub service: Option<String>,
    pub pid: Option<u32>,
    pub original_message: String,
    pub normalized_message: String,
    pub fingerprint: String,
}

/// Response for diagnosis_start command.
#[derive(Debug, Serialize, Deserialize)]
pub struct DiagnosisResponse {
    pub root_cause: String,
    pub summary: String,
    pub confidence: f64,
    pub severity: String,
    pub evidence: Vec<String>,
    pub solutions: Vec<String>,
    pub required_info: Vec<String>,
    pub verification_steps: Vec<String>,
}

/// Response for settings_get command.
#[derive(Debug, Serialize, Deserialize)]
pub struct SettingsResponse {
    pub monitoring_enabled: bool,
    pub retention_days: i64,
}

#[tauri::command]
async fn daemon_status(state: State<'_, DaemonState>) -> Result<DaemonStatus, String> {
    let resp = state.client.daemon_status().await?;
    Ok(resp)
}

#[tauri::command]
async fn incidents_list(state: State<'_, DaemonState>) -> Result<Vec<IncidentListItem>, String> {
    state.client.incidents_list().await
}

#[tauri::command]
async fn incidents_get(
    state: State<'_, DaemonState>,
    id: String,
) -> Result<IncidentDetailResponse, String> {
    state.client.incidents_get(&id).await
}

#[tauri::command]
async fn events_search(
    state: State<'_, DaemonState>,
    query: Option<String>,
    limit: Option<i64>,
) -> Result<Vec<EventItem>, String> {
    state
        .client
        .events_search(query.as_deref(), limit.unwrap_or(200))
        .await
}

#[tauri::command]
async fn diagnosis_start(
    state: State<'_, DaemonState>,
    incident_id: String,
) -> Result<DiagnosisResponse, String> {
    state.client.diagnosis_start(&incident_id).await
}

#[tauri::command]
async fn settings_get(state: State<'_, DaemonState>) -> Result<SettingsResponse, String> {
    state.client.settings_get().await
}

#[tauri::command]
async fn settings_update(
    state: State<'_, DaemonState>,
    monitoring_enabled: Option<bool>,
    retention_days: Option<i64>,
) -> Result<SettingsResponse, String> {
    let _ = state;
    let _ = monitoring_enabled;
    let _ = retention_days;
    // TODO: persist settings via daemon IPC when settings.update is wired.
    Err("settings update not yet implemented".into())
}