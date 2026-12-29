//! IPC protocol types.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use devtrace_common::constants::IPC_PROTOCOL_VERSION;

/// The IPC protocol version spoken by this release.
pub const PROTOCOL_VERSION: u32 = IPC_PROTOCOL_VERSION;

/// All supported daemon methods.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Method {
    SystemInfo,
    DaemonStatus,
    IncidentsList,
    IncidentsGet,
    KernelList,
    EventsSearch,
    LogsClear,
    MonitoringSet,
    AutostartSet,
    DiagnosisStart,
    DiagnosisGet,
    SettingsGet,
    SettingsUpdate,
    ProviderGet,
    ProviderUpdate,
    ProviderModels,
    ProviderClear,
}

impl Method {
    pub fn as_str(&self) -> &'static str {
        match self {
            Method::SystemInfo => "system.info",
            Method::DaemonStatus => "daemon.status",
            Method::IncidentsList => "incidents.list",
            Method::IncidentsGet => "incidents.get",
            Method::KernelList => "kernel.list",
            Method::EventsSearch => "events.search",
            Method::LogsClear => "logs.clear",
            Method::MonitoringSet => "monitoring.set",
            Method::AutostartSet => "autostart.set",
            Method::DiagnosisStart => "diagnosis.start",
            Method::DiagnosisGet => "diagnosis.get",
            Method::SettingsGet => "settings.get",
            Method::SettingsUpdate => "settings.update",
            Method::ProviderGet => "provider.get",
            Method::ProviderUpdate => "provider.update",
            Method::ProviderModels => "provider.models",
            Method::ProviderClear => "provider.clear",
        }
    }
}

/// An incoming IPC request.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IpcRequest {
    pub version: u32,
    pub request_id: Uuid,
    pub method: String,
    pub params: serde_json::Value,
}

/// An outgoing IPC response.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IpcResponse {
    pub version: u32,
    pub request_id: Uuid,
    pub success: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<IpcError>,
}

impl IpcResponse {
    pub fn ok(request_id: Uuid, result: serde_json::Value) -> Self {
        Self {
            version: PROTOCOL_VERSION,
            request_id,
            success: true,
            result: Some(result),
            error: None,
        }
    }

    pub fn err(request_id: Uuid, code: i32, message: impl Into<String>) -> Self {
        Self {
            version: PROTOCOL_VERSION,
            request_id,
            success: false,
            result: None,
            error: Some(IpcError {
                code,
                message: message.into(),
            }),
        }
    }
}

/// An IPC error returned to the client.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IpcError {
    pub code: i32,
    pub message: String,
}

/// Error codes used by the daemon.
pub mod codes {
    pub const INVALID_REQUEST: i32 = 400;
    pub const METHOD_NOT_FOUND: i32 = 404;
    pub const INTERNAL_ERROR: i32 = 500;
    pub const DAEMON_UNAVAILABLE: i32 = 503;
}
