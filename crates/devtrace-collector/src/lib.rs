//! System event collectors for DevTrace.
//!
//! This crate owns collection from the systemd journal (native `sd_journal`
//! FFI — no journalctl subprocesses), the pacman transaction log, and optional
//! user-registered application log files.
//!
//! Each collector implements [`Collector`]. Collectors run on a dedicated OS
//! thread (see [`spawn_collector`]) and forward batches of events over a
//! channel to the async daemon.

mod cursor;
mod journal;
mod pacman;

pub use cursor::{CursorEntry, CursorStore};
pub use journal::JournalCollector;
pub use pacman::PacmanLogCollector;

use devtrace_common::{Event, Result};

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// A source of system events.
pub trait Collector: Send + Sync {
    /// Unique name of the collector.
    fn name(&self) -> &str;
    /// Whether the collector is currently healthy.
    fn health(&self) -> bool;
    /// Collect events newer than the stored cursor.
    fn collect(&mut self) -> Result<Vec<Event>>;
    /// Persist the collector cursor.
    fn save_cursor(&self) -> Result<()>;
    /// Block until new data may be available or the timeout elapses.
    /// Journal collectors use the native sd_journal_wait; file collectors
    /// fall back to sleeping.
    fn wait(&mut self, timeout: Duration) {
        std::thread::sleep(timeout);
    }
}

/// A stub collector used when a real backend is unavailable (e.g. missing
/// permissions). It stays healthy but produces no events.
pub struct DisabledCollector {
    name: String,
}

impl DisabledCollector {
    pub fn new(name: impl Into<String>) -> Self {
        Self { name: name.into() }
    }
}

impl Collector for DisabledCollector {
    fn name(&self) -> &str {
        &self.name
    }
    fn health(&self) -> bool {
        true
    }
    fn collect(&mut self) -> Result<Vec<Event>> {
        Ok(Vec::new())
    }
    fn save_cursor(&self) -> Result<()> {
        Ok(())
    }
}

/// Run a collector forever on its own thread, forwarding event batches over
/// `tx`. Honors `paused` between iterations. The thread exits when the
/// channel's receiver is dropped (daemon shutdown).
///
/// Transient collector errors are logged and retried after a backoff, so a
/// temporarily failing source (permissions, rotation races) never kills the
/// daemon.
pub fn spawn_collector(
    mut collector: Box<dyn Collector>,
    tx: tokio::sync::mpsc::Sender<Vec<Event>>,
    paused: Arc<AtomicBool>,
    poll_interval: Duration,
) -> std::thread::JoinHandle<()> {
    let name = collector.name().to_string();
    std::thread::Builder::new()
        .name(format!("collector-{name}"))
        .spawn(move || {
            tracing::debug!("collector {name} thread started");
            loop {
                if tx.is_closed() {
                    // Receiver dropped: daemon is shutting down.
                    break;
                }
                if paused.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_secs(1));
                    continue;
                }

                match collector.collect() {
                    Ok(events) => {
                        if !events.is_empty() {
                            if tx.blocking_send(events).is_err() {
                                // Receiver dropped: daemon is shutting down.
                                break;
                            }
                        }
                    }
                    Err(e) => {
                        tracing::warn!("collector {name} failed, retrying: {e}");
                        std::thread::sleep(Duration::from_secs(5));
                        continue;
                    }
                }

                if let Err(e) = collector.save_cursor() {
                    tracing::warn!("collector {name} cursor save failed: {e}");
                }
                collector.wait(poll_interval);
            }
            tracing::debug!("collector {name} thread stopped");
        })
        .expect("failed to spawn collector thread")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabled_collector_produces_no_events() {
        let mut c = DisabledCollector::new("test");
        assert!(c.health());
        assert_eq!(c.collect().unwrap().len(), 0);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn spawn_collector_forwards_events_and_stops_on_drop() {
        let (tx, mut rx) = tokio::sync::mpsc::channel(16);
        let paused = Arc::new(AtomicBool::new(false));

        struct OneShot {
            sent: std::sync::atomic::AtomicUsize,
        }
        impl Collector for OneShot {
            fn name(&self) -> &str {
                "oneshot"
            }
            fn health(&self) -> bool {
                true
            }
            fn collect(&mut self) -> Result<Vec<Event>> {
                if self.sent.fetch_add(1, Ordering::SeqCst) == 0 {
                    Ok(vec![make_test_event()])
                } else {
                    Ok(Vec::new())
                }
            }
            fn save_cursor(&self) -> Result<()> {
                Ok(())
            }
            fn wait(&mut self, _t: Duration) {}
        }

        let handle = spawn_collector(
            Box::new(OneShot {
                sent: std::sync::atomic::AtomicUsize::new(0),
            }),
            tx,
            paused,
            Duration::from_millis(10),
        );

        // The first batch arrives…
        let batch = rx.recv().await.expect("collector must send events");
        assert_eq!(batch.len(), 1);
        // …and dropping the receiver stops the thread.
        drop(rx);
        handle.join().expect("collector thread should exit cleanly");
    }

    fn make_test_event() -> Event {
        Event {
            id: devtrace_common::Uuid::new_v4(),
            source: devtrace_common::Source::SystemJournal,
            timestamp: chrono::Utc::now(),
            priority: devtrace_common::Priority::Info,
            application: None,
            service: None,
            pid: None,
            original_message: "hello".into(),
            normalized_message: "hello".into(),
            fingerprint: String::new(),
            metadata: serde_json::json!({}),
        }
    }
}
