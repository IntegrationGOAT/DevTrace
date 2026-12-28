//! DevTrace daemon entry point.
//!
//! Starts the IPC server (Unix domain socket) and waits for shutdown.
//! The desktop GUI connects via the Unix socket IPC.

use devtrace_common::Result;
use devtrace_ipc::IpcServer;

mod ipc_handler;
mod service;

use crate::ipc_handler::DaemonIpcHandler;
use crate::service::Daemon;

fn main() {
    // Initialize logging.
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::new(
                std::env::var("DEVTRACE_LOG").unwrap_or_else(|_| "devtrace=info".into()),
            ),
        )
        .init();

    // Build and run the daemon (which also starts the IPC server internally).
    let rt = tokio::runtime::Runtime::new().expect("failed to create tokio runtime");
    rt.block_on(async {
        if let Err(e) = devtrace_daemon::run().await {
            tracing::error!("devtrace daemon failed: {e}");
            std::process::exit(1);
        }
    });
}