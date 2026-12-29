//! DevTrace daemon service.
//!
//! Coordinates collectors, storage, the processing engine, IPC, and the AI
//! investigation backend. Handles graceful shutdown and collector health.

mod autostart;
mod ipc_handler;
mod service;

pub use service::Daemon;

use devtrace_common::Result;

/// Build and run the daemon.
pub async fn run() -> Result<()> {
    let daemon = Daemon::new().await?;
    daemon.run().await
}
