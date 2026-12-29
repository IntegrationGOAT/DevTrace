//! Integration tests: SQLite persistence with real database files.
//!
//! Uses temporary databases; exercises migrations, event/incident CRUD,
//! search, retention, settings, and persistence across a simulated daemon
//! restart (close + reopen).

use chrono::{Duration, Utc};
use devtrace_common::{Event, Incident, IncidentStatus, Priority, Severity, Source, Uuid};
use devtrace_storage::Database;

fn temp_db_path(name: &str) -> String {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    std::env::temp_dir()
        .join(format!(
            "devtrace-storage-test-{}-{name}-{n}.db",
            std::process::id()
        ))
        .to_string_lossy()
        .to_string()
}

fn make_event(priority: Priority, message: &str, source: Source) -> Event {
    Event {
        id: Uuid::new_v4(),
        source,
        timestamp: Utc::now(),
        priority,
        application: Some("testapp".into()),
        service: Some("testapp.service".into()),
        pid: Some(42),
        original_message: message.into(),
        normalized_message: message.into(),
        fingerprint: format!("fp-{message}"),
        metadata: serde_json::json!({"test": true}),
    }
}

fn make_incident(title: &str, severity: Severity, fingerprint: &str) -> Incident {
    Incident {
        id: Uuid::new_v4(),
        title: title.into(),
        severity,
        status: IncidentStatus::Open,
        fingerprint: fingerprint.into(),
        first_seen: Utc::now(),
        last_seen: Utc::now(),
        event_count: 1,
        application: Some("testapp".into()),
        service: Some("testapp.service".into()),
    }
}

#[tokio::test]
async fn migrations_run_and_tables_exist() {
    let db = Database::open(&temp_db_path("migrations"))
        .await
        .expect("open db");
    // Writing a setting proves the settings table exists after migration.
    db.set_setting("k", "v").await.unwrap();
    assert_eq!(db.get_setting("k").await.unwrap().as_deref(), Some("v"));
    db.close().await;
}

#[tokio::test]
async fn events_insert_and_search() {
    let db = Database::open(&temp_db_path("events")).await.unwrap();
    let e1 = make_event(
        Priority::Error,
        "disk failure imminent",
        Source::SystemJournal,
    );
    let e2 = make_event(Priority::Warning, "temperature high", Source::KernelJournal);
    let e3 = make_event(Priority::Info, "started normally", Source::SystemJournal);

    db.insert_event(&e1).await.unwrap();
    db.insert_event(&e2).await.unwrap();
    db.insert_event(&e3).await.unwrap();

    // Search by message fragment.
    let found = db
        .search_events(Some("failure"), None, None, 50)
        .await
        .unwrap();
    assert_eq!(found.len(), 1);
    assert!(found[0].original_message.contains("failure"));

    // Filter by source.
    let kernel = db
        .search_events(None, Some(Source::KernelJournal), None, 50)
        .await
        .unwrap();
    assert_eq!(kernel.len(), 1);

    // Filter by priority.
    let errors = db
        .search_events(None, None, Some(Priority::Error), 50)
        .await
        .unwrap();
    assert_eq!(errors.len(), 1);

    // No filter returns all.
    let all = db.search_events(None, None, None, 50).await.unwrap();
    assert_eq!(all.len(), 3);
    db.close().await;
}

#[tokio::test]
async fn incident_update_and_event_links() {
    let db = Database::open(&temp_db_path("incidents")).await.unwrap();

    // First event with a fingerprint creates a new incident.
    let e1 = make_event(Priority::Error, "unit crashed", Source::SystemJournal);
    db.insert_event(&e1).await.unwrap();
    let inc = make_incident("testapp crashed", Severity::Error, "fp-unit crashed");
    db.insert_incident(&inc).await.unwrap();
    db.link_incident_event(inc.id, e1.id).await.unwrap();

    // Second event with the same fingerprint is linked to the same incident.
    let e2 = make_event(Priority::Error, "unit crashed", Source::SystemJournal);
    db.insert_event(&e2).await.unwrap();
    db.link_incident_event(inc.id, e2.id).await.unwrap();
    db.update_incident(inc.id, 2, Utc::now(), None, None)
        .await
        .unwrap();

    // The incident now has two linked events and count 2.
    let loaded = db.get_incident(inc.id).await.unwrap().unwrap();
    assert_eq!(loaded.event_count, 2);
    let events = db.list_events_for_incident(inc.id).await.unwrap();
    assert_eq!(events.len(), 2);

    // Escalate severity and resolve status.
    db.update_incident(
        inc.id,
        2,
        Utc::now(),
        Some(Severity::Critical),
        Some(IncidentStatus::Resolved),
    )
    .await
    .unwrap();
    let loaded = db.get_incident(inc.id).await.unwrap().unwrap();
    assert_eq!(loaded.severity, Severity::Critical);
    assert_eq!(loaded.status, IncidentStatus::Resolved);

    // Resolved incidents are no longer returned by the open-fingerprint lookup.
    assert!(db
        .find_open_incident_by_fingerprint("fp-unit crashed")
        .await
        .unwrap()
        .is_none());
    db.close().await;
}

#[tokio::test]
async fn incident_persists_across_reopen() {
    // Open, write, close, reopen, and verify the data survived — the real
    // "daemon restart" persistence test.
    let path = temp_db_path("reopen");
    let incident_id = {
        let db = Database::open(&path).await.unwrap();
        let e = make_event(Priority::Critical, "kernel oops", Source::KernelJournal);
        db.insert_event(&e).await.unwrap();
        let inc = make_incident("kernel oops loop", Severity::Critical, "fp-kernel oops");
        let id = inc.id;
        db.insert_incident(&inc).await.unwrap();
        db.link_incident_event(id, e.id).await.unwrap();
        db.close().await;
        id
    };
    let db2 = Database::open(&path).await.unwrap();
    let loaded = db2.get_incident(incident_id).await.unwrap();
    assert!(loaded.is_some(), "incident must survive a reopen");
    assert_eq!(loaded.unwrap().title, "kernel oops loop");
    let events = db2.list_events_for_incident(incident_id).await.unwrap();
    assert_eq!(events.len(), 1);
    db2.close().await;
}

#[tokio::test]
async fn find_open_incident_by_fingerprint_works() {
    let db = Database::open(&temp_db_path("fingerprint")).await.unwrap();
    let inc = make_incident("search me", Severity::Error, "fp-unique");
    db.insert_incident(&inc).await.unwrap();
    let found = db
        .find_open_incident_by_fingerprint("fp-unique")
        .await
        .unwrap();
    assert!(found.is_some());
    assert_eq!(found.unwrap().id, inc.id);
    assert!(db
        .find_open_incident_by_fingerprint("fp-missing")
        .await
        .unwrap()
        .is_none());
    db.close().await;
}

#[tokio::test]
async fn retention_deletes_old_events_only() {
    let db = Database::open(&temp_db_path("retention")).await.unwrap();
    let mut old = make_event(Priority::Info, "ancient event", Source::SystemJournal);
    old.timestamp = Utc::now() - Duration::days(60);
    let fresh = make_event(Priority::Info, "recent event", Source::SystemJournal);

    db.insert_event(&old).await.unwrap();
    db.insert_event(&fresh).await.unwrap();

    let deleted = db.apply_retention(30).await.unwrap();
    assert!(deleted >= 1, "old events should be pruned");
    let remaining = db.search_events(None, None, None, 100).await.unwrap();
    assert_eq!(remaining.len(), 1);
    assert!(remaining[0].original_message.contains("recent"));
    db.close().await;
}

#[tokio::test]
async fn settings_upsert_replaces_value() {
    let db = Database::open(&temp_db_path("settings")).await.unwrap();
    db.set_setting("retention_days", "30").await.unwrap();
    db.set_setting("retention_days", "14").await.unwrap();
    assert_eq!(
        db.get_setting("retention_days").await.unwrap().as_deref(),
        Some("14")
    );
    db.close().await;
}

#[tokio::test]
async fn corrupted_database_recovery_fails_cleanly() {
    // A file that is not a database should produce a clean Database error,
    // not a panic.
    let path = std::env::temp_dir().join(format!("devtrace-garbage-{}.txt", std::process::id()));
    std::fs::write(&path, b"this is not a sqlite database at all").unwrap();
    let result = Database::open(path.to_string_lossy().as_ref()).await;
    assert!(result.is_err(), "opening a non-database file must fail");
    let _ = std::fs::remove_file(&path);
}

#[tokio::test]
async fn kernel_source_is_isolated_from_incident_and_event_searches() {
    let db = Database::open(&temp_db_path("kernel-isolation"))
        .await
        .unwrap();

    let normal_event = make_event(
        Priority::Error,
        "normal service failed",
        Source::SystemJournal,
    );
    let kernel_event = make_event(
        Priority::Error,
        "kernel nvme timeout",
        Source::KernelJournal,
    );
    db.insert_event(&normal_event).await.unwrap();
    db.insert_event(&kernel_event).await.unwrap();

    let normal_inc = make_incident("normal service failed", Severity::Error, "fp-normal");
    let kernel_inc = make_incident("kernel nvme timeout", Severity::Error, "fp-kernel");
    db.insert_incident(&normal_inc).await.unwrap();
    db.insert_incident(&kernel_inc).await.unwrap();
    db.link_incident_event(normal_inc.id, normal_event.id)
        .await
        .unwrap();
    db.link_incident_event(kernel_inc.id, kernel_event.id)
        .await
        .unwrap();

    let listed = db
        .list_incidents_excluding_source(Source::KernelJournal, None, None, 50)
        .await
        .unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, normal_inc.id);

    let searched = db
        .search_incidents_excluding_source(None, Source::KernelJournal, None, None, 50)
        .await
        .unwrap();
    assert_eq!(searched.len(), 1);
    assert_eq!(searched[0].id, normal_inc.id);

    let kernel_incs = db
        .list_incidents_with_source(Source::KernelJournal, 50)
        .await
        .unwrap();
    assert_eq!(kernel_incs.len(), 1);
    assert_eq!(kernel_incs[0].id, kernel_inc.id);

    let events = db
        .search_events_excluding_source(None, Source::KernelJournal, 50)
        .await
        .unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].original_message, "normal service failed");

    let kernel_events = db
        .search_events(None, Some(Source::KernelJournal), None, 50)
        .await
        .unwrap();
    assert_eq!(kernel_events.len(), 1);
    assert_eq!(kernel_events[0].original_message, "kernel nvme timeout");
    db.close().await;
}

#[tokio::test]
async fn clear_all_logs_removes_logs_and_history_but_preserves_settings() {
    let db = Database::open(&temp_db_path("clear-logs")).await.unwrap();
    db.set_setting("ai_provider", "openai").await.unwrap();

    let event = make_event(Priority::Error, "disk failed", Source::SystemJournal);
    db.insert_event(&event).await.unwrap();
    let incident = make_incident("disk failed", Severity::Error, "fp-disk-failed");
    db.insert_incident(&incident).await.unwrap();
    db.link_incident_event(incident.id, event.id).await.unwrap();
    db.insert_diagnosis(
        Uuid::new_v4(),
        incident.id,
        "disk controller error",
        0.9,
        &["io error".into()],
        "disk failed",
        Utc::now(),
    )
    .await
    .unwrap();

    let (events, incidents) = db.clear_all_logs().await.unwrap();
    assert_eq!(events, 1);
    assert_eq!(incidents, 1);
    assert!(db
        .search_events(None, None, None, 50)
        .await
        .unwrap()
        .is_empty());
    assert!(db.list_incidents(None, None, 50).await.unwrap().is_empty());
    assert!(db.list_diagnosis_history(50).await.unwrap().is_empty());
    assert_eq!(
        db.get_setting("ai_provider").await.unwrap().as_deref(),
        Some("openai")
    );
    db.close().await;
}

#[tokio::test]
async fn delete_settings_removes_only_requested_keys() {
    let db = Database::open(&temp_db_path("delete-settings"))
        .await
        .unwrap();
    db.set_setting("ai_provider", "openai").await.unwrap();
    db.set_setting("ai_api_key", "secret").await.unwrap();
    db.set_setting("ai_model", "m").await.unwrap();
    db.set_setting("ai_base_url", "https://api.openai.com/v1")
        .await
        .unwrap();
    db.set_setting("retention_days", "30").await.unwrap();

    let deleted = db
        .delete_settings(&["ai_provider", "ai_api_key", "ai_model", "ai_base_url"])
        .await
        .unwrap();
    assert_eq!(deleted, 4);
    assert!(db.get_setting("ai_provider").await.unwrap().is_none());
    assert!(db.get_setting("ai_api_key").await.unwrap().is_none());
    assert!(db.get_setting("ai_model").await.unwrap().is_none());
    assert!(db.get_setting("ai_base_url").await.unwrap().is_none());
    assert_eq!(
        db.get_setting("retention_days").await.unwrap().as_deref(),
        Some("30")
    );
    db.close().await;
}
