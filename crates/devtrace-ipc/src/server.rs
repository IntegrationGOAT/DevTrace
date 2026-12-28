//! IPC server: Unix domain socket listener with peer-credential checks.
//!
//! One client connection may issue any number of requests; each request is a
//! length-prefixed JSON frame (4-byte little-endian length + payload) and is
//! answered with a single response frame.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use libc;
use nix::sys::socket::sockopt::PeerCredentials;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixListener;

use crate::protocol::{codes, IpcRequest, IpcResponse, PROTOCOL_VERSION};
use devtrace_common::{DevTraceError, Result, Uuid as CommonUuid};

/// Maximum request body size (1 MiB).
const MAX_REQUEST_SIZE: usize = devtrace_common::constants::MAX_IPC_REQUEST_SIZE;

/// Handler trait for IPC methods.
///
/// Implemented by the daemon (backed by storage) and by test doubles.
pub trait IpcHandler: Send + Sync {
    /// Handle an IPC request, returning the response `result` value.
    fn handle(
        &self,
        request: &IpcRequest,
    ) -> Pin<Box<dyn Future<Output = Result<serde_json::Value>> + Send>>;
}

/// The IPC server. The handler is type-erased via `Arc` so `IpcServer` is not
/// generic and can be shared across connection tasks.
pub struct IpcServer {
    listener: UnixListener,
    socket_path: String,
    handler: Arc<dyn IpcHandler>,
}

impl IpcServer {
    pub async fn bind(socket_path: &str, handler: impl IpcHandler + 'static) -> Result<Self> {
        use std::os::unix::fs::PermissionsExt;
        let path = std::path::Path::new(socket_path);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(DevTraceError::Io)?;
        }
        // Remove stale socket file from a previous run.
        let _ = std::fs::remove_file(path);

        let listener = UnixListener::bind(path).map_err(DevTraceError::Io)?;

        // Restrict socket permissions to owner only (0o600).
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));

        tracing::info!("ipc server listening on {}", socket_path);
        Ok(Self {
            listener,
            socket_path: socket_path.to_string(),
            handler: Arc::new(handler),
        })
    }

    pub fn socket_path(&self) -> &str {
        &self.socket_path
    }

    /// Accept connections and handle requests until shutdown.
    pub async fn run(self) -> Result<()> {
        loop {
            let (stream, _peer_addr) = self
                .listener
                .accept()
                .await
                .map_err(DevTraceError::Io)?;
            let handler = self.handler.clone();
            tokio::spawn(async move {
                if let Err(e) = Self::handle_connection(stream, handler).await {
                    tracing::warn!("ipc connection error: {e}");
                }
            });
        }
    }

    async fn handle_connection(
        mut stream: tokio::net::UnixStream,
        handler: Arc<dyn IpcHandler>,
    ) -> Result<()> {
        // Peer credential check via SO_PEERCRED: only the owner (same uid)
        // may connect to the daemon socket.
        let creds = nix::sys::socket::getsockopt(&stream, PeerCredentials)
            .map_err(|e| DevTraceError::PermissionDenied(format!("peer cred: {e}")))?;
        let my_uid = unsafe { libc::getuid() };
        if creds.uid() != my_uid {
            return Err(DevTraceError::PermissionDenied(format!(
                "peer uid {} != owner uid {}",
                creds.uid(),
                my_uid
            )));
        }
        tracing::debug!("ipc peer connected uid={}", creds.uid());

        let mut len_buf = [0u8; 4];
        loop {
            if stream.read_exact(&mut len_buf).await.is_err() {
                break; // client closed the connection
            }
            let frame_len = u32::from_le_bytes(len_buf) as usize;
            if frame_len > MAX_REQUEST_SIZE {
                let _ = Self::send_frame(
                    &mut stream,
                    &IpcResponse::err(
                        CommonUuid::nil(),
                        codes::INVALID_REQUEST,
                        "request too large",
                    ),
                )
                .await;
                break;
            }
            let mut buf = vec![0u8; frame_len];
            if stream.read_exact(&mut buf).await.is_err() {
                break;
            }
            let request: IpcRequest = match serde_json::from_slice(&buf) {
                Ok(r) => r,
                Err(e) => {
                    let _ = Self::send_frame(
                        &mut stream,
                        &IpcResponse::err(
                            CommonUuid::nil(),
                            codes::INVALID_REQUEST,
                            format!("invalid json: {e}"),
                        ),
                    )
                    .await;
                    continue;
                }
            };

            if request.version != PROTOCOL_VERSION {
                let _ = Self::send_frame(
                    &mut stream,
                    &IpcResponse::err(
                        request.request_id,
                        codes::INVALID_REQUEST,
                        "unsupported protocol version",
                    ),
                )
                .await;
                continue;
            }

            let result = handler.handle(&request).await;
            let response = match result {
                Ok(value) => IpcResponse::ok(request.request_id, value),
                Err(e) => {
                    IpcResponse::err(request.request_id, codes::INTERNAL_ERROR, e.to_string())
                }
            };
            if Self::send_frame(&mut stream, &response).await.is_err() {
                break;
            }
        }
        Ok(())
    }

    async fn send_frame(stream: &mut tokio::net::UnixStream, response: &IpcResponse) -> Result<()> {
        let payload = serde_json::to_vec(response).map_err(DevTraceError::Serialization)?;
        let len = (payload.len() as u32).to_le_bytes();
        stream.write_all(&len).await.map_err(DevTraceError::Io)?;
        stream.write_all(&payload).await.map_err(DevTraceError::Io)?;
        Ok(())
    }
}