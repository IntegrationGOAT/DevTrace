//! IPC client for the desktop frontend.

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;

use crate::protocol::{IpcRequest, IpcResponse, PROTOCOL_VERSION};
use devtrace_common::{DevTraceError, Result};

/// Client connection to the DevTrace daemon over a Unix domain socket.
pub struct IpcClient {
    stream: UnixStream,
}

impl IpcClient {
    /// Connect to the daemon socket at `socket_path`.
    pub async fn connect(socket_path: &str) -> Result<Self> {
        let stream = UnixStream::connect(socket_path)
            .await
            .map_err(|e| DevTraceError::Io(e))?;
        Ok(Self { stream })
    }

    /// Send a request and wait for the response.
    pub async fn request(
        &mut self,
        method: &str,
        params: serde_json::Value,
    ) -> Result<serde_json::Value> {
        let request_id = devtrace_common::Uuid::new_v4();
        let request = IpcRequest {
            version: PROTOCOL_VERSION,
            request_id,
            method: method.to_string(),
            params,
        };

        let payload = serde_json::to_vec(&request).map_err(|e| DevTraceError::Serialization(e))?;
        let len = (payload.len() as u32).to_le_bytes();

        self.stream
            .write_all(&len)
            .await
            .map_err(|e| DevTraceError::Io(e))?;
        self.stream
            .write_all(&payload)
            .await
            .map_err(|e| DevTraceError::Io(e))?;

        let mut len_buf = [0u8; 4];
        self.stream
            .read_exact(&mut len_buf)
            .await
            .map_err(|e| DevTraceError::Io(e))?;
        let frame_len = u32::from_le_bytes(len_buf) as usize;

        const MAX_RESPONSE_SIZE: usize = 16 * 1024 * 1024;
        if frame_len > MAX_RESPONSE_SIZE {
            return Err(DevTraceError::Ipc("response too large".into()));
        }

        let mut buf = vec![0u8; frame_len];
        self.stream
            .read_exact(&mut buf)
            .await
            .map_err(|e| DevTraceError::Io(e))?;

        let response: IpcResponse =
            serde_json::from_slice(&buf).map_err(|e| DevTraceError::Serialization(e))?;

        if response.request_id != request_id {
            return Err(DevTraceError::Ipc("request id mismatch".into()));
        }
        if !response.success {
            return Err(DevTraceError::Ipc(
                response
                    .error
                    .map(|e| e.message)
                    .unwrap_or_else(|| "unknown error".into()),
            ));
        }
        Ok(response.result.unwrap_or(serde_json::Value::Null))
    }

    /// Close the connection.
    pub async fn close(mut self) -> Result<()> {
        self.stream
            .shutdown()
            .await
            .map_err(|e| DevTraceError::Io(e))?;
        Ok(())
    }
}
