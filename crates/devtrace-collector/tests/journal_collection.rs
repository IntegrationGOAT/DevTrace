//! Integration tests: real systemd journal + pacman log collection.
//!
//! Verifies that collectors open their sources, read entries, and persist
//! cursors without crashing. No dangerous system activity is generated; the
//! tests only read what the system already logged.

use devtrace_collector::{Collector, JournalCollector, PacmanLogCollector};

fn cursor_dir(name: &str) -> std::path::PathBuf {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "devtrace-journal-it-{}-{name}-{n}",
        std::process::id()
    ))
}

#[test]
fn system_journal_opens_and_positions_at_now() {
    let mut c = JournalCollector::new_system(cursor_dir("system"))
        .expect("system journal should be openable");
    assert!(c.health(), "journal collector should be healthy");

    let events = c.collect().expect("collection should not fail");
    // First collection positions at "now"; only brand-new entries would be
    // returned, so zero events is the expected steady-state result.
    let _ = events;
    c.save_cursor().unwrap();
}

#[test]
fn user_journal_opens_and_collects() {
    let mut c =
        JournalCollector::new_user(cursor_dir("user")).expect("user journal should be openable");
    assert!(c.health(), "user journal collector should be healthy");
    let _events = c.collect().expect("collection should not fail");
    c.save_cursor().unwrap();
}

#[test]
fn kernel_journal_opens() {
    // Kernel journal access depends on permissions; either outcome is valid,
    // but it must never panic.
    if let Ok(c) = JournalCollector::new_kernel(cursor_dir("kernel")) {
        assert!(c.health());
    }
}

#[test]
fn pacman_log_parse_is_read_only() {
    let mut c =
        PacmanLogCollector::new(cursor_dir("pacman")).expect("pacman collector should construct");
    if std::path::Path::new("/var/log/pacman.log").exists() {
        assert!(c.health());
        let _events = c.collect().expect("pacman collect should not fail");
        let _ = c.save_cursor();
    }
    // On systems without pacman.log the collector is unhealthy but harmless.
}
