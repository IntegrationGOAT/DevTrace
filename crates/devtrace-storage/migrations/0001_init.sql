-- DevTrace initial schema.
-- Migration 0001: core tables for events, incidents, diagnoses, fixes.

PRAGMA foreign_keys = ON;

-- Events collected from journals, pacman logs, and app logs.
CREATE TABLE IF NOT EXISTS events (
    id            TEXT PRIMARY KEY,
    source        TEXT NOT NULL,
    timestamp     TEXT NOT NULL,
    priority      TEXT NOT NULL,
    application   TEXT,
    service       TEXT,
    pid           INTEGER,
    message       TEXT NOT NULL,
    fingerprint   TEXT NOT NULL,
    metadata      TEXT NOT NULL DEFAULT '{}'
);

CREATE INDEX IF NOT EXISTS idx_events_timestamp ON events(timestamp);
CREATE INDEX IF NOT EXISTS idx_events_fingerprint ON events(fingerprint);
CREATE INDEX IF NOT EXISTS idx_events_source ON events(source);
CREATE INDEX IF NOT EXISTS idx_events_application ON events(application);
CREATE INDEX IF NOT EXISTS idx_events_service ON events(service);

-- Grouped incidents derived from related events.
CREATE TABLE IF NOT EXISTS incidents (
    id            TEXT PRIMARY KEY,
    title         TEXT NOT NULL,
    severity      TEXT NOT NULL,
    status        TEXT NOT NULL DEFAULT 'open',
    fingerprint   TEXT NOT NULL,
    first_seen    TEXT NOT NULL,
    last_seen     TEXT NOT NULL,
    event_count   INTEGER NOT NULL DEFAULT 0,
    application   TEXT,
    service       TEXT
);

CREATE INDEX IF NOT EXISTS idx_incidents_status ON incidents(status);
CREATE INDEX IF NOT EXISTS idx_incidents_severity ON incidents(severity);
CREATE INDEX IF NOT EXISTS idx_incidents_fingerprint ON incidents(fingerprint);
CREATE INDEX IF NOT EXISTS idx_incidents_first_seen ON incidents(first_seen);
CREATE INDEX IF NOT EXISTS idx_incidents_last_seen ON incidents(last_seen);

-- Many-to-many link between incidents and events.
CREATE TABLE IF NOT EXISTS incident_events (
    incident_id   TEXT NOT NULL,
    event_id      TEXT NOT NULL,
    PRIMARY KEY (incident_id, event_id),
    FOREIGN KEY (incident_id) REFERENCES incidents(id) ON DELETE CASCADE,
    FOREIGN KEY (event_id) REFERENCES events(id) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_incident_events_event ON incident_events(event_id);

-- AI-generated (or rule-based) diagnoses for incidents.
CREATE TABLE IF NOT EXISTS diagnoses (
    id            TEXT PRIMARY KEY,
    incident_id   TEXT NOT NULL,
    root_cause    TEXT NOT NULL,
    confidence    REAL NOT NULL,
    evidence      TEXT NOT NULL DEFAULT '[]',
    explanation   TEXT NOT NULL,
    created_at    TEXT NOT NULL,
    FOREIGN KEY (incident_id) REFERENCES incidents(id) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_diagnoses_incident ON diagnoses(incident_id);
CREATE INDEX IF NOT EXISTS idx_diagnoses_created_at ON diagnoses(created_at);

-- Proposed fixes for a diagnosis.
CREATE TABLE IF NOT EXISTS fix_proposals (
    id              TEXT PRIMARY KEY,
    diagnosis_id    TEXT NOT NULL,
    description     TEXT NOT NULL,
    commands        TEXT NOT NULL DEFAULT '[]',
    explanation     TEXT NOT NULL,
    risk_level      TEXT NOT NULL,
    preconditions   TEXT NOT NULL DEFAULT '[]',
    expected_result TEXT NOT NULL,
    verification    TEXT NOT NULL,
    approval_status TEXT NOT NULL DEFAULT 'pending',
    FOREIGN KEY (diagnosis_id) REFERENCES diagnoses(id) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_fix_proposals_diagnosis ON fix_proposals(diagnosis_id);
CREATE INDEX IF NOT EXISTS idx_fix_proposals_status ON fix_proposals(approval_status);

-- History of executed fix proposals.
CREATE TABLE IF NOT EXISTS fix_history (
    id                TEXT PRIMARY KEY,
    proposal_id       TEXT NOT NULL,
    executed_at       TEXT,
    result            TEXT,
    verification_status TEXT NOT NULL DEFAULT 'unknown',
    FOREIGN KEY (proposal_id) REFERENCES fix_proposals(id) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_fix_history_proposal ON fix_history(proposal_id);
CREATE INDEX IF NOT EXISTS idx_fix_history_executed_at ON fix_history(executed_at);

-- Monitored data sources.
CREATE TABLE IF NOT EXISTS monitored_sources (
    id          TEXT PRIMARY KEY,
    source_type TEXT NOT NULL,
    source_path TEXT NOT NULL,
    enabled     INTEGER NOT NULL DEFAULT 1
);

CREATE INDEX IF NOT EXISTS idx_monitored_sources_enabled ON monitored_sources(enabled);

-- Key/value settings.
CREATE TABLE IF NOT EXISTS settings (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
