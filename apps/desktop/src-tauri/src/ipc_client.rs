//! Unix domain socket IPC client for talking to the DevTrace daemon.
//!
//! Uses the same protocol v1 framing as the daemon:
//!   frame = <4-byte little-endian length> <UTF-8 JSON payload>

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;
use tokio::sync::Mutex;
use uuid::Uuid;

/// IPC socket path used by the daemon.
fn socket_path() -> String {
    std::env::var("XDG_RUNTIME_DIR")
        .map(|d| format!("{d}/devtrace.sock"))
        .unwrap_or_else(|| {
            let uid = std::fs::read_to_string("/proc/self/loginuid")
                .ok()
                .and_then(|s| s.trim().parse::<u32>().ok())
                .unwrap_or(1000);
            format!("/run/user/{uid}/devtrace.sock")
        })
}

/// A single IPC request.
#[derive(Serialize)]
struct IpcRequest {
    version: u32,
    request_id: Uuid,
    method: String,
    params: Value,
}

/// A single IPC response.
#[derive(Deserialize)]
struct IpcResponse {
    version: u32,
    request_id: Uuid,
    success: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<IpcError>,
}

/// An IPC error.
#[derive(Deserialize)]
struct IpcError {
    code: i32,
    message: String,
}

/// Protocol version spoken by this release.
const PROTOCOL_VERSION: u32 = 1;

/// A connected IPC client to the daemon.
pub struct DaemonIpcClient {
    stream: Mutex<Option<UnixStream>>,
}

impl DaemonIpcClient {
    pub fn new() -> Self {
        Self {
            stream: Mutex::new(None),
        }
    }

    /// Ensure we have a connected stream to the daemon.
    async fn ensure_connected(&self) -> Result<(), String> {
        let mut guard = self.stream.lock().await;
        if guard.is_some() {
            return Ok(());
        }
        let stream = UnixStream::connect(&socket_path())
            .await
            .map_err(|e| format!("daemon not reachable ({e}) — is devtrace-daemon running?"))?;
        *guard = Some(stream);
        Ok(())
    }

    /// Send a request and return the parsed JSON result.
    pub async fn call(&self, method: &str, params: Value) -> Result<Value, String> {
        self.ensure_connected().await?;

        let request = IpcRequest {
            version: PROTOCOL_VERSION,
            request_id: Uuid::new_v4(),
            method: method.to_string(),
            params,
        };
        let payload = serde_json::to_string(&request).map_err(|e| e.to_string())?;
        let payload_bytes = payload.as_bytes();

        let mut guard = self.stream.lock().await;
        let stream = guard.as_mut().ok_or("stream disconnected")?;

        // Write 4-byte little-endian length + payload.
        let mut header = [0u8; 4];
        let len = payload_bytes.len() as u32;
        header[0] = (len & 0xFF) as u8;
        header[1] = ((len >> 8) & 0xFF) as u8;
        header[2] = ((len >> 16) & 0xFF) as u8;
        header[3] = ((len >> 24) & 0xFF) as u8;

        stream.write_all(&header).await.map_err(|e| e.to_string())?;
        stream.write_all(payload_bytes).await.map_err(|e| e.to_string())?;

        // Read the 4-byte length prefix.
        let mut len_buf = [0u8; 4];
        stream.read_exact(&mut len_buf).await.map_err(|e| e.to_string())?;
        let frame_len = u32::from_le_bytes(len_buf) as usize;

        // Read the full response frame.
        let mut body = vec![0u8; frame_len];
        stream.read_exact(&mut body).await.map_err(|e| e.to_string())?;

        let response: IpcResponse = serde_json::from_slice(&body).map_err(|e| e.to_string())?;

        if !response.success {
            let msg = response
                .error
                .map(|e| e.message)
                .unwrap_or_else(|| "unknown daemon error".into());
            return Err(msg);
        }

        Ok(response.result.unwrap_or(Value::Null))
    }

    /// Check whether the daemon is reachable.
    pub async fn is_connected(&self) -> bool {
        match ipc_socket_exists() {
            true => true,
            false => false,
        }
    }
}

/// Check whether the daemon socket exists.
fn ipc_socket_exists() -> bool {
    std::path::Path::new(&socket_path()).exists()
}

/// Response types exposed to the frontend.

#[derive(Debug, Serialize, Deserialize)]
pub struct DaemonStatusResponse {
    pub connected: bool,
    pub version: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct IncidentSummary {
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

#[derive(Debug, Serialize, Deserialize)]
pub struct IncidentDetail {
    pub incident: IncidentSummary,
    pub events: Vec<serde_json::Value>,
}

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

#[derive(Debug, Serialize, Deserialize)]
pub struct SettingsResponse {
    pub monitoring_enabled: bool,
    pub retention_days: i64,
}

impl DaemonIpcClient {
    pub async fn daemon_status(&self) -> Result<DaemonStatusResponse, String> {
        let result = self.call("daemon.status", serde_json::json!({})).await?;
        serde_json::from_value(result).map_err(|e| e.to_string())
    }

    pub async fn incidents_list(&self) -> Result<Vec<IncidentSummary>, String> {
        let result = self.call("incidents.list", serde_json::json!({})).await?;
        serde_json::from_value(result).map_err(|e| e.to_string())
    }

    pub async fn incidents_get(&self, id: &str) -> Result<IncidentDetail, String> {
        let result = self
            .call(
                "incidents.get",
                serde_json::json!({ "id": id }),
            )
            .await?;
        serde_json::from_value(result).map_err(|e| e.to_string())
    }

    pub async fn events_search(
        &self,
        query: Option<&str>,
        limit: i64,
    ) -> Result<Vec<EventItem>, String> {
        let mut params = serde_json::Map::new();
        if let Some(q) = query {
            if !q.is_empty() {
                params.insert("query".into(), Value::String(q.into()));
            }
        }
        params.insert("limit".into(), Value::Number(limit.into()));
        let result = self
            .call("events.search", Value::Object(params))
            .await?;
        let arr = result
            .as_array()
            .cloned()
            .unwrap_or_default();
        arr.into_iter()
            .map(|v| serde_json::from_value(v).map_err(|e| e.to_string()))
            .collect()
    }

    pub async fn diagnosis_start(&self, incident_id: &str) -> Result<DiagnosisResponse, String> {
        let result = self
            .call(
                "diagnosis.start",
                serde_json::json!({ "incident_id": incident_id }),
            )
            .await?;
        serde_json::from_value(result).map_err(|e| e.to_string())
    }

    pub async fn settings_get(&self) -> Result<SettingsResponse, String> {
        let result = self.call("settings.get", serde_json::json!({})).await?;
        serde_json::from_value(result).map_err(|e| e.to_string())
    }
}