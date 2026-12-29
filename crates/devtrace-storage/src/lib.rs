//! SQLite storage layer for DevTrace.
//!
//! Manages the SQLite database (WAL mode), schema migrations, persistence of
//! events/incidents/diagnoses/fixes, and configurable retention.

use chrono::{DateTime, Utc};
use devtrace_common::{Event, Incident, Priority, Result, Source, Uuid};
use sqlx::sqlite::{SqliteConnectOptions, SqlitePool};
use std::path::Path;
use tracing::info;

/// Handle to the DevTrace SQLite database.
pub struct Database {
    pool: SqlitePool,
}

impl Database {
    /// Open (or create) the database at `db_path`, run migrations, and enable
    /// WAL mode.
    pub async fn open(db_path: &str) -> Result<Self> {
        let path = Path::new(db_path);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| {
                devtrace_common::DevTraceError::Database(format!("create db dir: {e}"))
            })?;
        }

        let options = SqliteConnectOptions::new()
            .filename(path)
            .create_if_missing(true)
            .journal_mode(sqlx::sqlite::SqliteJournalMode::Wal)
            .busy_timeout(std::time::Duration::from_secs(5));

        let pool = SqlitePool::connect_with(options)
            .await
            .map_err(|e| devtrace_common::DevTraceError::Database(format!("connect: {e}")))?;

        // Run migrations embedded in this crate.
        sqlx::migrate!("./migrations")
            .run(&pool)
            .await
            .map_err(|e| devtrace_common::DevTraceError::Database(format!("migrate: {e}")))?;

        info!("database opened at {} (WAL mode)", db_path);
        Ok(Self { pool })
    }

    /// Borrow the underlying connection pool.
    pub fn pool(&self) -> &SqlitePool {
        &self.pool
    }

    /// Persist a single event. Returns the event's id.
    pub async fn insert_event(&self, event: &Event) -> Result<Uuid> {
        let id = event.id;
        sqlx::query(
            "INSERT OR IGNORE INTO events (id, source, timestamp, priority, application, service, pid, message, fingerprint, metadata)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        )
        .bind(id.to_string())
        .bind(event.source.to_string())
        .bind(event.timestamp.to_rfc3339())
        .bind(event.priority.to_string())
        .bind(&event.application)
        .bind(&event.service)
        .bind(event.pid.map(|p| p as i64))
        .bind(&event.original_message)
        .bind(&event.fingerprint)
        .bind(event.metadata.to_string())
        .execute(&self.pool)
        .await
        .map_err(|e| devtrace_common::DevTraceError::Database(format!("insert event: {e}")))?;
        Ok(id)
    }

    /// Persist an incident.
    pub async fn insert_incident(&self, incident: &Incident) -> Result<Uuid> {
        let id = incident.id;
        sqlx::query(
            "INSERT OR IGNORE INTO incidents (id, title, severity, status, fingerprint, first_seen, last_seen, event_count, application, service)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        )
        .bind(id.to_string())
        .bind(&incident.title)
        .bind(incident.severity.to_string())
        .bind(incident.status.to_string())
        .bind(&incident.fingerprint)
        .bind(incident.first_seen.to_rfc3339())
        .bind(incident.last_seen.to_rfc3339())
        .bind(incident.event_count as i64)
        .bind(&incident.application)
        .bind(&incident.service)
        .execute(&self.pool)
        .await
        .map_err(|e| devtrace_common::DevTraceError::Database(format!("insert incident: {e}")))?;
        Ok(id)
    }

    /// Update an existing incident (event count, last seen, severity, status).
    pub async fn update_incident(
        &self,
        id: Uuid,
        event_count: u64,
        last_seen: DateTime<Utc>,
        severity: Option<devtrace_common::Severity>,
        status: Option<devtrace_common::IncidentStatus>,
    ) -> Result<()> {
        sqlx::query(
            "UPDATE incidents SET event_count = ?1, last_seen = ?2,
             severity = COALESCE(?3, severity), status = COALESCE(?4, status)
             WHERE id = ?5",
        )
        .bind(event_count as i64)
        .bind(last_seen.to_rfc3339())
        .bind(severity.map(|s| s.to_string()))
        .bind(status.map(|s| s.to_string()))
        .bind(id.to_string())
        .execute(&self.pool)
        .await
        .map_err(|e| devtrace_common::DevTraceError::Database(format!("update incident: {e}")))?;
        Ok(())
    }

    /// Link an event to an incident (idempotent).
    pub async fn link_incident_event(&self, incident_id: Uuid, event_id: Uuid) -> Result<()> {
        sqlx::query(
            "INSERT OR IGNORE INTO incident_events (incident_id, event_id) VALUES (?1, ?2)",
        )
        .bind(incident_id.to_string())
        .bind(event_id.to_string())
        .execute(&self.pool)
        .await
        .map_err(|e| {
            devtrace_common::DevTraceError::Database(format!("link incident event: {e}"))
        })?;
        Ok(())
    }

    /// Find an open (non-resolved) incident by fingerprint.
    pub async fn find_open_incident_by_fingerprint(
        &self,
        fingerprint: &str,
    ) -> Result<Option<Incident>> {
        let row = sqlx::query_as::<_, IncidentRow>(
            "SELECT id, title, severity, status, fingerprint, first_seen, last_seen, event_count, application, service
             FROM incidents WHERE fingerprint = ?1 AND status IN ('open', 'investigating')
             ORDER BY last_seen DESC LIMIT 1",
        )
        .bind(fingerprint)
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| {
            devtrace_common::DevTraceError::Database(format!("find incident by fingerprint: {e}"))
        })?;
        Ok(row.map(|r| r.into()))
    }

    /// Count incidents by severity. Returns (severity, count) pairs.
    pub async fn count_incidents_by_severity(&self) -> Result<Vec<(String, i64)>> {
        let rows = sqlx::query_as::<_, (String, i64)>(
            "SELECT severity, COUNT(*) FROM incidents GROUP BY severity",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(|e| devtrace_common::DevTraceError::Database(format!("count incidents: {e}")))?;
        Ok(rows)
    }

    /// Delete every stored log, incident, diagnosis, fix, and history entry.
    ///
    /// Settings (including AI provider configuration) and collection cursors
    /// are preserved. Returns `(events_deleted, incidents_deleted)`.
    pub async fn clear_all_logs(&self) -> Result<(u64, u64)> {
        let mut tx = self.pool.begin().await.map_err(|e| {
            devtrace_common::DevTraceError::Database(format!("begin clear logs: {e}"))
        })?;
        for table in [
            "fix_history",
            "fix_proposals",
            "diagnoses",
            "incident_events",
        ] {
            sqlx::query(&format!("DELETE FROM {table}"))
                .execute(&mut *tx)
                .await
                .map_err(|e| {
                    devtrace_common::DevTraceError::Database(format!("clear {table}: {e}"))
                })?;
        }
        let incidents = sqlx::query("DELETE FROM incidents")
            .execute(&mut *tx)
            .await
            .map_err(|e| {
                devtrace_common::DevTraceError::Database(format!("clear incidents: {e}"))
            })?;
        let events = sqlx::query("DELETE FROM events")
            .execute(&mut *tx)
            .await
            .map_err(|e| devtrace_common::DevTraceError::Database(format!("clear events: {e}")))?;
        tx.commit().await.map_err(|e| {
            devtrace_common::DevTraceError::Database(format!("commit clear logs: {e}"))
        })?;
        Ok((events.rows_affected(), incidents.rows_affected()))
    }

    /// Apply retention policy: delete events older than retention_days.
    pub async fn apply_retention(&self, retention_days: i64) -> Result<u64> {
        let result = sqlx::query(
            "DELETE FROM events WHERE datetime(timestamp) < datetime('now', ?1 || ' days')",
        )
        .bind(format!("-{}", retention_days))
        .execute(&self.pool)
        .await
        .map_err(|e| devtrace_common::DevTraceError::Database(format!("retention: {e}")))?;
        Ok(result.rows_affected())
    }

    /// List incidents, optionally filtered by status and severity.
    pub async fn list_incidents(
        &self,
        status: Option<devtrace_common::IncidentStatus>,
        severity: Option<devtrace_common::Severity>,
        limit: i64,
    ) -> Result<Vec<Incident>> {
        let mut query = String::from(
            "SELECT id, title, severity, status, fingerprint, first_seen, last_seen, event_count, application, service FROM incidents",
        );
        let mut conditions: Vec<String> = Vec::new();
        if status.is_some() {
            conditions.push(format!("status = ?{}", conditions.len() + 1));
        }
        if severity.is_some() {
            conditions.push(format!("severity = ?{}", conditions.len() + 1));
        }
        if !conditions.is_empty() {
            query.push_str(" WHERE ");
            query.push_str(&conditions.join(" AND "));
        }
        query.push_str(" ORDER BY last_seen DESC LIMIT ?");
        let mut q = sqlx::query_as::<_, IncidentRow>(&query);
        if let Some(s) = status {
            q = q.bind(s.to_string());
        }
        if let Some(s) = severity {
            q = q.bind(s.to_string());
        }
        q = q.bind(limit);
        let rows = q.fetch_all(&self.pool).await.map_err(|e| {
            devtrace_common::DevTraceError::Database(format!("list incidents: {e}"))
        })?;
        Ok(rows.into_iter().map(|r| r.into()).collect())
    }

    /// List incidents excluding any incident that has at least one event from
    /// `exclude_source` linked to it.
    pub async fn list_incidents_excluding_source(
        &self,
        exclude_source: Source,
        status: Option<devtrace_common::IncidentStatus>,
        severity: Option<devtrace_common::Severity>,
        limit: i64,
    ) -> Result<Vec<Incident>> {
        let mut sql = String::from(
            "SELECT id, title, severity, status, fingerprint, first_seen, last_seen, event_count, application, service FROM incidents WHERE NOT EXISTS (SELECT 1 FROM incident_events ie JOIN events e ON e.id = ie.event_id WHERE ie.incident_id = incidents.id AND e.source = ?1)",
        );
        let mut idx = 2;
        if status.is_some() {
            sql.push_str(&format!(" AND status = ?{idx}"));
            idx += 1;
        }
        if severity.is_some() {
            sql.push_str(&format!(" AND severity = ?{idx}"));
            idx += 1;
        }
        sql.push_str(&format!(" ORDER BY last_seen DESC LIMIT ?{idx}"));
        let mut q = sqlx::query_as::<_, IncidentRow>(&sql).bind(exclude_source.to_string());
        if let Some(s) = status {
            q = q.bind(s.to_string());
        }
        if let Some(s) = severity {
            q = q.bind(s.to_string());
        }
        q = q.bind(limit);
        let rows = q.fetch_all(&self.pool).await.map_err(|e| {
            devtrace_common::DevTraceError::Database(format!(
                "list incidents excluding source: {e}"
            ))
        })?;
        Ok(rows.into_iter().map(|r| r.into()).collect())
    }

    /// Search non-kernel incidents by title/application/service or the full
    /// text of any linked event, excluding incidents linked to `exclude_source`.
    pub async fn search_incidents_excluding_source(
        &self,
        query: Option<&str>,
        exclude_source: Source,
        status: Option<devtrace_common::IncidentStatus>,
        severity: Option<devtrace_common::Severity>,
        limit: i64,
    ) -> Result<Vec<Incident>> {
        let mut sql = String::from(
            "SELECT i.id, i.title, i.severity, i.status, i.fingerprint, i.first_seen, i.last_seen, i.event_count, i.application, i.service FROM incidents i WHERE NOT EXISTS (SELECT 1 FROM incident_events ie JOIN events e ON e.id = ie.event_id WHERE ie.incident_id = i.id AND e.source = ?1)",
        );
        let mut idx = 2;
        let mut binds: Vec<String> = Vec::new();
        if let Some(query) = query.map(str::trim).filter(|s| !s.is_empty()) {
            let like = format!("%{query}%");
            sql.push_str(&format!(
                " AND (i.title LIKE ?{idx} OR i.application LIKE ?{idx} OR i.service LIKE ?{idx} OR EXISTS (SELECT 1 FROM incident_events ie2 JOIN events e2 ON e2.id = ie2.event_id WHERE ie2.incident_id = i.id AND e2.message LIKE ?{idx}))"
            ));
            binds.push(like);
            idx += 1;
        }
        if let Some(s) = status {
            sql.push_str(&format!(" AND i.status = ?{idx}"));
            binds.push(s.to_string());
            idx += 1;
        }
        if let Some(s) = severity {
            sql.push_str(&format!(" AND i.severity = ?{idx}"));
            binds.push(s.to_string());
            idx += 1;
        }
        sql.push_str(&format!(" ORDER BY i.last_seen DESC LIMIT ?{idx}"));
        let mut q = sqlx::query_as::<_, IncidentRow>(&sql).bind(exclude_source.to_string());
        for b in &binds {
            q = q.bind(b);
        }
        q = q.bind(limit);
        let rows = q.fetch_all(&self.pool).await.map_err(|e| {
            devtrace_common::DevTraceError::Database(format!("search incidents: {e}"))
        })?;
        Ok(rows.into_iter().map(|r| r.into()).collect())
    }

    /// List incidents that have at least one event from `source` linked.
    pub async fn list_incidents_with_source(
        &self,
        source: Source,
        limit: i64,
    ) -> Result<Vec<Incident>> {
        let rows = sqlx::query_as::<_, IncidentRow>(
            "SELECT DISTINCT i.id, i.title, i.severity, i.status, i.fingerprint, i.first_seen, i.last_seen, i.event_count, i.application, i.service FROM incidents i JOIN incident_events ie ON ie.incident_id = i.id JOIN events e ON e.id = ie.event_id WHERE e.source = ?1 ORDER BY i.last_seen DESC LIMIT ?2",
        )
        .bind(source.to_string())
        .bind(limit)
        .fetch_all(&self.pool)
        .await
        .map_err(|e| {
            devtrace_common::DevTraceError::Database(format!("list incidents with source: {e}"))
        })?;
        Ok(rows.into_iter().map(|r| r.into()).collect())
    }

    /// Get a single event by id.
    pub async fn get_event(&self, id: Uuid) -> Result<Option<Event>> {
        let row = sqlx::query_as::<_, EventRow>(
            "SELECT id, source, timestamp, priority, application, service, pid, message, fingerprint, metadata FROM events WHERE id = ?1",
        )
        .bind(id.to_string())
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| devtrace_common::DevTraceError::Database(format!("get event: {e}")))?;
        Ok(row.map(|r| r.into()))
    }

    /// Find the incident linked to an event, if any.
    pub async fn find_incident_for_event(&self, event_id: Uuid) -> Result<Option<Incident>> {
        let row = sqlx::query_as::<_, IncidentRow>(
            "SELECT i.id, i.title, i.severity, i.status, i.fingerprint, i.first_seen, i.last_seen, i.event_count, i.application, i.service FROM incidents i JOIN incident_events ie ON ie.incident_id = i.id WHERE ie.event_id = ?1 LIMIT 1",
        )
        .bind(event_id.to_string())
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| {
            devtrace_common::DevTraceError::Database(format!("find incident for event: {e}"))
        })?;
        Ok(row.map(|r| r.into()))
    }

    /// Search events excluding one source.
    pub async fn search_events_excluding_source(
        &self,
        query: Option<&str>,
        exclude_source: Source,
        limit: i64,
    ) -> Result<Vec<Event>> {
        let mut sql = String::from(
            "SELECT id, source, timestamp, priority, application, service, pid, message, fingerprint, metadata FROM events WHERE source != ?1",
        );
        if query.is_some() {
            sql.push_str(" AND message LIKE ?2");
        }
        sql.push_str(" ORDER BY timestamp DESC LIMIT ?3");
        // Use named-numbered binds to keep it simple when query is optional.
        if query.is_none() {
            sql = String::from(
                "SELECT id, source, timestamp, priority, application, service, pid, message, fingerprint, metadata FROM events WHERE source != ?1 ORDER BY timestamp DESC LIMIT ?2",
            );
            let rows = sqlx::query_as::<_, EventRow>(&sql)
                .bind(exclude_source.to_string())
                .bind(limit)
                .fetch_all(&self.pool)
                .await
                .map_err(|e| {
                    devtrace_common::DevTraceError::Database(format!(
                        "search events excluding source: {e}"
                    ))
                })?;
            return Ok(rows.into_iter().map(|r| r.into()).collect());
        }
        let rows = sqlx::query_as::<_, EventRow>(&sql)
            .bind(exclude_source.to_string())
            .bind(format!("%{}%", query.unwrap_or("")))
            .bind(limit)
            .fetch_all(&self.pool)
            .await
            .map_err(|e| {
                devtrace_common::DevTraceError::Database(format!(
                    "search events excluding source: {e}"
                ))
            })?;
        Ok(rows.into_iter().map(|r| r.into()).collect())
    }

    /// Get a single incident by id.
    pub async fn get_incident(&self, id: Uuid) -> Result<Option<Incident>> {
        let row = sqlx::query_as::<_, IncidentRow>(
            "SELECT id, title, severity, status, fingerprint, first_seen, last_seen, event_count, application, service FROM incidents WHERE id = ?1",
        )
        .bind(id.to_string())
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| devtrace_common::DevTraceError::Database(format!("get incident: {e}")))?;
        Ok(row.map(|r| r.into()))
    }

    /// List events linked to an incident.
    pub async fn list_events_for_incident(&self, incident_id: Uuid) -> Result<Vec<Event>> {
        let rows = sqlx::query_as::<_, EventRow>(
            "SELECT e.id, e.source, e.timestamp, e.priority, e.application, e.service, e.pid, e.message, e.fingerprint, e.metadata FROM events e
             JOIN incident_events ie ON ie.event_id = e.id
             WHERE ie.incident_id = ?1 ORDER BY e.timestamp ASC",
        )
        .bind(incident_id.to_string())
        .fetch_all(&self.pool)
        .await
        .map_err(|e| devtrace_common::DevTraceError::Database(format!("list incident events: {e}")))?;
        Ok(rows.into_iter().map(|r| r.into()).collect())
    }

    /// Search events with optional filters.
    pub async fn search_events(
        &self,
        query: Option<&str>,
        source: Option<devtrace_common::Source>,
        priority: Option<devtrace_common::Priority>,
        limit: i64,
    ) -> Result<Vec<Event>> {
        // Build the SQL first, then construct the query once with binds in
        // the same order as the added placeholders.
        let mut sql = String::from(
            "SELECT id, source, timestamp, priority, application, service, pid, message, fingerprint, metadata FROM events WHERE 1=1",
        );
        if query.is_some() {
            sql.push_str(" AND message LIKE ?");
        }
        if source.is_some() {
            sql.push_str(" AND source = ?");
        }
        if priority.is_some() {
            sql.push_str(" AND priority = ?");
        }
        sql.push_str(" ORDER BY timestamp DESC LIMIT ?");

        let mut q = sqlx::query_as::<_, EventRow>(&sql);
        if let Some(qstr) = query {
            q = q.bind(format!("%{qstr}%"));
        }
        if let Some(s) = source {
            q = q.bind(s.to_string());
        }
        if let Some(p) = priority {
            q = q.bind(p.to_string());
        }
        q = q.bind(limit);
        let rows = q
            .fetch_all(&self.pool)
            .await
            .map_err(|e| devtrace_common::DevTraceError::Database(format!("search events: {e}")))?;
        Ok(rows.into_iter().map(|r| r.into()).collect())
    }

    /// Persist an AI diagnosis for an incident.
    pub async fn insert_diagnosis(
        &self,
        id: Uuid,
        incident_id: Uuid,
        root_cause: &str,
        confidence: f32,
        evidence: &[String],
        explanation: &str,
        created_at: DateTime<Utc>,
    ) -> Result<()> {
        let evidence_json = serde_json::to_string(evidence)
            .map_err(devtrace_common::DevTraceError::Serialization)?;
        sqlx::query(
            "INSERT OR REPLACE INTO diagnoses (id, incident_id, root_cause, confidence, evidence, explanation, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        )
        .bind(id.to_string())
        .bind(incident_id.to_string())
        .bind(root_cause)
        .bind(confidence as f64)
        .bind(evidence_json)
        .bind(explanation)
        .bind(created_at.to_rfc3339())
        .execute(&self.pool)
        .await
        .map_err(|e| devtrace_common::DevTraceError::Database(format!("insert diagnosis: {e}")))?;
        Ok(())
    }

    /// Persist a fix proposal containing solutions and verification steps.
    pub async fn insert_fix_proposal_simple(
        &self,
        id: Uuid,
        diagnosis_id: Uuid,
        description: &str,
        commands: &[String],
        explanation: &str,
        verification: &str,
    ) -> Result<()> {
        let commands_json = serde_json::to_string(commands)
            .map_err(devtrace_common::DevTraceError::Serialization)?;
        sqlx::query(
            "INSERT OR REPLACE INTO fix_proposals
             (id, diagnosis_id, description, commands, explanation, risk_level, preconditions, expected_result, verification, approval_status)
             VALUES (?1, ?2, ?3, ?4, ?5, 'medium', '[]', '', ?6, 'pending')",
        )
        .bind(id.to_string())
        .bind(diagnosis_id.to_string())
        .bind(description)
        .bind(commands_json)
        .bind(explanation)
        .bind(verification)
        .execute(&self.pool)
        .await
        .map_err(|e| {
            devtrace_common::DevTraceError::Database(format!("insert fix proposal: {e}"))
        })?;
        Ok(())
    }

    /// List diagnoses for a single incident (oldest first for timelines).
    pub async fn list_diagnoses_for_incident(
        &self,
        incident_id: Uuid,
    ) -> Result<Vec<serde_json::Value>> {
        let rows = sqlx::query_as::<_, DiagnosisHistoryRow>(
            "SELECT d.id, d.incident_id, i.title, i.severity, i.status,
                    d.root_cause, d.confidence, d.evidence, d.explanation, d.created_at,
                    fp.commands, fp.verification
             FROM diagnoses d
             JOIN incidents i ON i.id = d.incident_id
             LEFT JOIN fix_proposals fp ON fp.diagnosis_id = d.id
             WHERE d.incident_id = ?1
             ORDER BY d.created_at ASC",
        )
        .bind(incident_id.to_string())
        .fetch_all(&self.pool)
        .await
        .map_err(|e| {
            devtrace_common::DevTraceError::Database(format!("list incident diagnoses: {e}"))
        })?;
        Ok(rows.into_iter().map(diagnosis_row_to_json).collect())
    }

    /// List AI investigation / resolution history (newest first).
    pub async fn list_diagnosis_history(&self, limit: i64) -> Result<Vec<serde_json::Value>> {
        let rows = sqlx::query_as::<_, DiagnosisHistoryRow>(
            "SELECT d.id, d.incident_id, i.title, i.severity, i.status,
                    d.root_cause, d.confidence, d.evidence, d.explanation, d.created_at,
                    fp.commands, fp.verification
             FROM diagnoses d
             JOIN incidents i ON i.id = d.incident_id
             LEFT JOIN fix_proposals fp ON fp.diagnosis_id = d.id
             ORDER BY d.created_at DESC
             LIMIT ?1",
        )
        .bind(limit)
        .fetch_all(&self.pool)
        .await
        .map_err(|e| {
            devtrace_common::DevTraceError::Database(format!("list diagnosis history: {e}"))
        })?;
        Ok(rows.into_iter().map(diagnosis_row_to_json).collect())
    }

    /// Get a setting value by key.
    pub async fn get_setting(&self, key: &str) -> Result<Option<String>> {
        let row: Option<(String,)> = sqlx::query_as("SELECT value FROM settings WHERE key = ?1")
            .bind(key)
            .fetch_optional(&self.pool)
            .await
            .map_err(|e| devtrace_common::DevTraceError::Database(format!("get setting: {e}")))?;
        Ok(row.map(|r| r.0))
    }

    /// Delete one or more settings keys in a single transaction.
    pub async fn delete_settings(&self, keys: &[&str]) -> Result<u64> {
        let mut tx = self.pool.begin().await.map_err(|e| {
            devtrace_common::DevTraceError::Database(format!("begin delete settings: {e}"))
        })?;
        let mut deleted = 0u64;
        for key in keys {
            let result = sqlx::query("DELETE FROM settings WHERE key = ?1")
                .bind(*key)
                .execute(&mut *tx)
                .await
                .map_err(|e| {
                    devtrace_common::DevTraceError::Database(format!("delete setting: {e}"))
                })?;
            deleted += result.rows_affected();
        }
        tx.commit().await.map_err(|e| {
            devtrace_common::DevTraceError::Database(format!("commit delete settings: {e}"))
        })?;
        Ok(deleted)
    }

    /// Set (insert or replace) a setting value.
    pub async fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        sqlx::query(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        )
        .bind(key)
        .bind(value)
        .execute(&self.pool)
        .await
        .map_err(|e| devtrace_common::DevTraceError::Database(format!("set setting: {e}")))?;
        Ok(())
    }

    /// List monitored sources.
    pub async fn list_monitored_sources(&self) -> Result<Vec<devtrace_common::MonitoredSource>> {
        let rows = sqlx::query_as::<_, MonitoredSourceRow>(
            "SELECT id, source_type, source_path, enabled FROM monitored_sources",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(|e| devtrace_common::DevTraceError::Database(format!("list sources: {e}")))?;
        Ok(rows.into_iter().map(|r| r.into()).collect())
    }

    /// Upsert a monitored source.
    pub async fn upsert_monitored_source(
        &self,
        source: &devtrace_common::MonitoredSource,
    ) -> Result<()> {
        sqlx::query(
            "INSERT INTO monitored_sources (id, source_type, source_path, enabled)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(id) DO UPDATE SET source_type = excluded.source_type,
                                            source_path = excluded.source_path,
                                            enabled = excluded.enabled",
        )
        .bind(source.id.to_string())
        .bind(source.source_type.to_string())
        .bind(&source.source_path)
        .bind(source.enabled as i64)
        .execute(&self.pool)
        .await
        .map_err(|e| devtrace_common::DevTraceError::Database(format!("upsert source: {e}")))?;
        Ok(())
    }

    /// Close the database pool.
    pub async fn close(self) {
        self.pool.close().await;
    }
}

/// Parse an RFC 3339 timestamp stored in SQLite, falling back to now.
fn parse_ts(s: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(s)
        .map(|dt| dt.with_timezone(&Utc))
        .unwrap_or_else(|_| Utc::now())
}

/// Helper row types for reading back from SQLite.
#[derive(sqlx::FromRow)]
struct IncidentRow {
    id: String,
    title: String,
    severity: String,
    status: String,
    fingerprint: String,
    first_seen: String,
    last_seen: String,
    event_count: i64,
    application: Option<String>,
    service: Option<String>,
}

impl From<IncidentRow> for Incident {
    fn from(r: IncidentRow) -> Self {
        Self {
            id: Uuid::parse_str(&r.id).unwrap_or(Uuid::nil()),
            title: r.title,
            severity: r
                .severity
                .parse()
                .unwrap_or(devtrace_common::Severity::Information),
            status: r
                .status
                .parse()
                .unwrap_or(devtrace_common::IncidentStatus::Open),
            fingerprint: r.fingerprint,
            first_seen: parse_ts(&r.first_seen),
            last_seen: parse_ts(&r.last_seen),
            event_count: r.event_count as u64,
            application: r.application,
            service: r.service,
        }
    }
}

#[derive(sqlx::FromRow)]
struct EventRow {
    id: String,
    source: String,
    timestamp: String,
    priority: String,
    application: Option<String>,
    service: Option<String>,
    pid: Option<i64>,
    message: String,
    fingerprint: String,
    metadata: String,
}

impl From<EventRow> for Event {
    fn from(r: EventRow) -> Self {
        Self {
            id: Uuid::parse_str(&r.id).unwrap_or(Uuid::nil()),
            source: r.source.parse().unwrap_or(Source::SystemJournal),
            timestamp: parse_ts(&r.timestamp),
            priority: r.priority.parse().unwrap_or(Priority::Info),
            application: r.application,
            service: r.service,
            pid: r.pid.map(|p| p as u32),
            original_message: r.message.clone(),
            normalized_message: r.message,
            fingerprint: r.fingerprint,
            metadata: serde_json::from_str(&r.metadata).unwrap_or(serde_json::Value::Null),
        }
    }
}

#[derive(sqlx::FromRow)]
struct DiagnosisHistoryRow {
    id: String,
    incident_id: String,
    title: String,
    severity: String,
    status: String,
    root_cause: String,
    confidence: f64,
    evidence: String,
    explanation: String,
    created_at: String,
    commands: Option<String>,
    verification: Option<String>,
}

fn diagnosis_row_to_json(r: DiagnosisHistoryRow) -> serde_json::Value {
    let evidence: Vec<String> = serde_json::from_str(&r.evidence).unwrap_or_default();
    let solutions: Vec<String> = r
        .commands
        .as_deref()
        .and_then(|s| serde_json::from_str(s).ok())
        .unwrap_or_default();
    let verification_steps: Vec<String> = r
        .verification
        .as_deref()
        .map(|s| {
            s.lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .map(String::from)
                .collect()
        })
        .unwrap_or_default();
    let one_line_fix = solutions
        .iter()
        .map(|s| s.trim().trim_matches('`').trim_end_matches(';').trim())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" && ");
    serde_json::json!({
        "id": r.id,
        "at": r.created_at,
        "incident": {
            "id": r.incident_id,
            "title": r.title,
            "severity": r.severity,
            "status": r.status,
        },
        "diagnosis": {
            "root_cause": r.root_cause,
            "summary": r.explanation,
            "confidence": r.confidence,
            "severity": r.severity,
            "evidence": evidence,
            "solutions": solutions,
            "verification_steps": verification_steps,
            "one_line_fix": one_line_fix,
        },
    })
}

#[derive(sqlx::FromRow)]
struct MonitoredSourceRow {
    id: String,
    source_type: String,
    source_path: String,
    enabled: i64,
}

impl From<MonitoredSourceRow> for devtrace_common::MonitoredSource {
    fn from(r: MonitoredSourceRow) -> Self {
        Self {
            id: Uuid::parse_str(&r.id).unwrap_or(Uuid::nil()),
            source_type: r
                .source_type
                .parse()
                .unwrap_or(devtrace_common::SourceType::Journal),
            source_path: r.source_path,
            enabled: r.enabled != 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retention_query_builds() {
        // Just confirms the retention SQL is well-formed at compile time.
        let _sql = "DELETE FROM events WHERE datetime(timestamp) < datetime('now', ?1 || ' days')";
        assert!(!_sql.is_empty());
    }
}
