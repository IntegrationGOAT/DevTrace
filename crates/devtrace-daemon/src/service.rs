//! Daemon service lifecycle and collector coordination.
//!
//! Owns the full pipeline: collectors (background threads) feed event batches
//! over a channel; the daemon normalizes/fingerprints them (engine), persists
//! them (storage), groups them into incidents, and serves everything over the
//! IPC socket for the desktop/web UI. AI investigations are served through the
//! same IPC socket and always redact sensitive data before calling Groq.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use devtrace_collector::{
    spawn_collector, Collector, DisabledCollector, JournalCollector, PacmanLogCollector,
};
use devtrace_common::{Config, DevTraceError, Event, Incident, Result, Severity};
use devtrace_engine::Engine;
use devtrace_ipc::IpcServer;
use devtrace_storage::Database;
use tokio::sync::mpsc;
use tracing::{error, info, warn};

use crate::ipc_handler::DaemonIpcHandler;

/// The DevTrace daemon.
pub struct Daemon {
    config: Config,
    database: Arc<Database>,
    engine: Engine,
    collectors: Vec<Box<dyn Collector>>,
}

impl Daemon {
    /// Create a new daemon, loading config and initializing storage.
    pub async fn new() -> Result<Self> {
        let config = Config::load(None)
            .map_err(|e| DevTraceError::Config(format!("load config: {e}")))?;

        // Resolve the database path: config value if set, otherwise the XDG
        // data home directory.
        let db_path = if config.storage.db_path.is_empty() {
            xdg_data_home().join("devtrace/devtrace.db")
        } else {
            std::path::PathBuf::from(&config.storage.db_path)
        };
        let db_path = db_path
            .to_str()
            .ok_or_else(|| DevTraceError::Config("database path is not valid UTF-8".into()))?
            .to_string();

        let database = Arc::new(
            Database::open(&db_path)
                .await
                .map_err(|e| DevTraceError::Database(format!("open storage: {e}")))?,
        );

        let engine = Engine::default();

        // Persistent cursors live in the XDG state directory.
        let state_dir = xdg_state_home().join("devtrace");
        let _ = std::fs::create_dir_all(&state_dir);

        let mut collectors: Vec<Box<dyn Collector>> = Vec::new();

        if config.monitoring.enabled {
            if config.monitoring.journal_system {
                match JournalCollector::new_system(&state_dir) {
                    Ok(c) => collectors.push(Box::new(c)),
                    Err(e) => warn!("system journal collector unavailable: {e}"),
                }
            }
            if config.monitoring.journal_user {
                match JournalCollector::new_user(&state_dir) {
                    Ok(c) => collectors.push(Box::new(c)),
                    Err(e) => warn!("user journal collector unavailable: {e}"),
                }
            }
            if config.monitoring.journal_kernel {
                match JournalCollector::new_kernel(&state_dir) {
                    Ok(c) => collectors.push(Box::new(c)),
                    Err(e) => warn!("kernel journal collector unavailable: {e}"),
                }
            }
            if config.monitoring.pacman_log {
                match PacmanLogCollector::new(&state_dir) {
                    Ok(c) => collectors.push(Box::new(c)),
                    Err(e) => warn!("pacman log collector unavailable: {e}"),
                }
            }
        }

        if collectors.is_empty() {
            warn!("no collectors enabled; running with a disabled collector");
            collectors.push(Box::new(DisabledCollector::new("disabled")));
        }

        info!(
            "daemon initialized with {} collector(s), db at {}",
            collectors.len(),
            db_path
        );
        Ok(Self {
            config,
            database,
            engine,
            collectors,
        })
    }

    /// Run the daemon until a shutdown signal is received.
    pub async fn run(mut self) -> Result<()> {
        info!("devtrace daemon running (press Ctrl-C to stop)");

        // 1. Start the IPC server so the UI can connect immediately.
        let socket_path = ipc_socket_path()?;
        let handler = DaemonIpcHandler::new(self.database.clone(), self.config.monitoring.enabled);
        let ipc = IpcServer::bind(&socket_path, handler).await?;
        tokio::spawn(async move {
            if let Err(e) = ipc.run().await {
                error!("ipc server stopped: {e}");
            }
        });

        // 2. Start the collectors on background threads. Each collector
        //    blocks efficiently (sd_journal_wait / file polling) and forwards
        //    batches of new events over the channel.
        let (tx, mut rx) = mpsc::channel::<Vec<Event>>(256);
        let paused = Arc::new(AtomicBool::new(false));
        let poll_interval = Duration::from_secs(2);

        let collectors = std::mem::take(&mut self.collectors);
        for collector in collectors {
            spawn_collector(collector, tx.clone(), paused.clone(), poll_interval);
        }
        drop(tx); // the daemon itself never sends; collectors own the senders

        // 3. Main loop: process batches as they arrive, persist events, and
        //    group meaningful ones (warning severity and up) into incidents.
        let mut total_events: u64 = 0;
        let mut total_incidents: u64 = 0;
        loop {
            tokio::select! {
                batch = rx.recv() => {
                    match batch {
                        Some(events) => {
                            let processed = self.engine.process_batch(events);
                            if processed.is_empty() {
                                continue;
                            }

                            for event in &processed {
                                if let Err(e) = self.database.insert_event(event).await {
                                    warn!("failed to store event: {e}");
                                }
                            }

                            // Only genuine warning-or-worse events become incidents;
                            // informational events and benign shell prompt/exit-0
                            // artifacts remain out of the incidents list.
                            let notable: Vec<Event> = processed
                                .iter()
                                .filter(|e| {
                                    self.engine.severity(e).rank() >= Severity::Warning.rank()
                                        && !devtrace_engine::is_noise_message(&e.original_message)
                                })
                                .cloned()
                                .collect();

                            let incidents = self.engine.group(&notable);
                            for incident in &incidents {
                                if let Err(e) =
                                    upsert_incident(&self.database, incident, &notable).await
                                {
                                    warn!("failed to store incident: {e}");
                                }
                            }

                            total_events += processed.len() as u64;
                            total_incidents += incidents.len() as u64;
                            if !processed.is_empty() {
                                info!(
                                    "stored {} event(s) ({} total), {} new incident group(s) ({} total)",
                                    processed.len(), total_events, incidents.len(), total_incidents
                                );
                            }
                        }
                        None => {
                            info!("all collectors stopped");
                            break;
                        }
                    }
                }
                _ = tokio::signal::ctrl_c() => {
                    info!("received shutdown signal");
                    break;
                }
            }
        }

        // Best-effort retention pass on shutdown.
        let retention = self.config.storage.retention_days;
        if let Err(e) = self.database.apply_retention(retention).await {
            warn!("retention pass failed: {e}");
        }

        let _ = std::fs::remove_file(&socket_path);
        info!("devtrace daemon stopped");
        Ok(())
    }
}

/// Create a new incident or update an existing open one with the same
/// fingerprint (a recurring error), linking all matching events.
async fn upsert_incident(db: &Database, incident: &Incident, events: &[Event]) -> Result<()> {
    let matching: Vec<&Event> = events
        .iter()
        .filter(|e| e.fingerprint == incident.fingerprint)
        .collect();

    if let Some(existing) = db
        .find_open_incident_by_fingerprint(&incident.fingerprint)
        .await?
    {
        db.update_incident(
            existing.id,
            existing.event_count + incident.event_count,
            incident.last_seen,
            Some(incident.severity),
            None,
        )
        .await?;
        for event in &matching {
            let _ = db.link_incident_event(existing.id, event.id).await;
        }
    } else {
        db.insert_incident(incident).await?;
        for event in &matching {
            let _ = db.link_incident_event(incident.id, event.id).await;
        }
    }
    Ok(())
}

/// IPC socket path: `$XDG_RUNTIME_DIR/devtrace.sock` (typically
/// `/run/user/<uid>/devtrace.sock`).
fn ipc_socket_path() -> Result<String> {
    let runtime_dir = std::env::var("XDG_RUNTIME_DIR")
        .map_err(|_| DevTraceError::Ipc("XDG_RUNTIME_DIR is not set".into()))?;
    Ok(format!("{runtime_dir}/devtrace.sock"))
}

/// XDG-style data home (`$XDG_DATA_HOME` or `~/.local/share`).
fn xdg_data_home() -> std::path::PathBuf {
    if let Ok(v) = std::env::var("XDG_DATA_HOME") {
        if !v.is_empty() {
            return std::path::PathBuf::from(v);
        }
    }
    home_dir().join(".local/share")
}

/// XDG-style state home (`$XDG_STATE_HOME` or `~/.local/state`).
fn xdg_state_home() -> std::path::PathBuf {
    if let Ok(v) = std::env::var("XDG_STATE_HOME") {
        if !v.is_empty() {
            return std::path::PathBuf::from(v);
        }
    }
    home_dir().join(".local/state")
}

fn home_dir() -> std::path::PathBuf {
    std::env::var("HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| std::path::PathBuf::from("."))
}