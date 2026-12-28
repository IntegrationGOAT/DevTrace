//! Unix domain socket IPC with a versioned JSON protocol.
//!
//! Protocol (v1):
//!   Request:  { "version": 1, "request_id": "uuid", "method": "...", "params": {...} }
//!   Response: { "version": 1, "request_id": "uuid", "success": true,  "result": {...} }
//!   Response: { "version": 1, "request_id": "uuid", "success": false, "error": { "code": ..., "message": "..." } }
//!
//! The socket lives under /run/user/<uid>/devtrace/ and is accessible only to
//! the user that owns the daemon. The daemon is never exposed to the network.

mod client;
mod protocol;
mod server;

pub use client::IpcClient;
pub use protocol::{IpcError, IpcRequest, IpcResponse, Method};
pub use server::{IpcHandler, IpcServer};

use devtrace_common::{Result, Uuid};

/// Connect to the daemon IPC socket at `socket_path`.
pub async fn connect(socket_path: &str) -> Result<IpcClient> {
    IpcClient::connect(socket_path).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_serializes_with_version() {
        let req = IpcRequest {
            version: devtrace_common::constants::IPC_PROTOCOL_VERSION,
            request_id: Uuid::new_v4(),
            method: "daemon.status".into(),
            params: serde_json::json!({}),
        };
        let json = serde_json::to_string(&req).unwrap();
        assert!(json.contains("\"version\":1"));
        assert!(json.contains("\"method\":\"daemon.status\""));
    }
}
