//! Pacman transaction log collector.
//!
//! Parses `/var/log/pacman.log` to detect installations, removals, upgrades,
//! and transaction failures. Tracks a byte-offset cursor so only new lines are
//! read on each collection pass.

use chrono::{DateTime, Utc};
use std::fs;
use std::io::{BufRead, BufReader, Seek, SeekFrom};

use devtrace_common::{constants, Event, Priority, Result, Source, Uuid};

/// Collector for the pacman transaction log.
pub struct PacmanLogCollector {
    path: String,
    cursor_offset: u64,
    cursor_store: crate::cursor::CursorStore,
}

impl PacmanLogCollector {
    /// Open the pacman log collector. `cursor_dir` persists the byte offset
    /// across restarts.
    pub fn new(cursor_dir: impl Into<std::path::PathBuf>) -> Result<Self> {
        let cursor_store = crate::cursor::CursorStore::new(cursor_dir);
        let offset = cursor_store
            .load("pacman-log")?
            .and_then(|o| o.parse::<u64>().ok())
            .unwrap_or(0);
        Ok(Self {
            path: constants::PACMAN_LOG_PATH.to_string(),
            cursor_offset: offset,
            cursor_store,
        })
    }

    fn parse_line(&self, line: &str) -> Option<Event> {
        // Format: [2024-01-15T10:30:00+0100] [PACMAN] running 'pacman -S foo'
        //         [2024-01-15T10:30:01+0100] [ALPM] upgraded foo (1.0-1 -> 2.0-1)
        let ts_end = line.find(']')?;
        let ts_str = line.get(1..ts_end)?;
        let timestamp = DateTime::parse_from_rfc3339(ts_str)
            .ok()
            .map(|dt| dt.with_timezone(&Utc))
            .unwrap_or_else(|| Utc::now());

        let rest = line.get(ts_end + 2..)?.trim();
        let mut parts = rest.splitn(2, ']');
        let tag_part = parts.next()?;
        let tag = tag_part.trim_start_matches('[').trim();
        let message = parts.next()?.trim();

        let (application, normalized, severity) = match tag {
            "ALPM" => {
                let (op, detail) = match parse_alpm(message) {
                    Some((o, d)) => (o, d),
                    None => return None,
                };
                let app = Some(detail.clone());
                let sev = if op.contains("failed") || op.contains("error") {
                    Priority::Error
                } else {
                    Priority::Info
                };
                (app, format!("pacman: {message}"), sev)
            }
            "PACMAN" => {
                let failed = message.to_lowercase().contains("failed")
                    || message.to_lowercase().contains("error");
                let sev = if failed {
                    Priority::Error
                } else {
                    Priority::Info
                };
                (None, format!("pacman: {message}"), sev)
            }
            _ => (None, format!("pacman [{tag}] {message}"), Priority::Info),
        };

        Some(Event {
            id: Uuid::new_v4(),
            source: Source::PacmanLog,
            timestamp,
            priority: severity,
            application,
            service: None,
            pid: None,
            original_message: message.to_string(),
            normalized_message: normalized,
            fingerprint: String::new(),
            metadata: serde_json::json!({ "tag": tag, "detail": message }),
        })
    }
}

fn parse_alpm(message: &str) -> Option<(String, String)> {
    // "upgraded foo (1.0-1 -> 2.0-1)"
    // "installed bar (3.0-1)"
    // "removed baz (4.0-1)"
    let message = message.trim();
    let space = message.find(' ')?;
    let op = message.get(..space)?.to_string();
    let rest = message.get(space + 1..)?;
    let name_end = rest.find(' ').unwrap_or(rest.len());
    let name = rest.get(..name_end)?.trim().to_string();
    Some((op, name))
}

impl crate::Collector for PacmanLogCollector {
    fn name(&self) -> &str {
        "pacman-log"
    }

    fn health(&self) -> bool {
        std::path::Path::new(&self.path).exists()
    }

    fn collect(&mut self) -> Result<Vec<Event>> {
        if !self.health() {
            return Ok(Vec::new());
        }

        let file = fs::File::open(&self.path).map_err(|e| {
            devtrace_common::DevTraceError::Collector(format!("open pacman.log: {e}"))
        })?;
        let mut reader = BufReader::new(file);
        reader
            .seek(SeekFrom::Start(self.cursor_offset))
            .map_err(|e| {
                devtrace_common::DevTraceError::Collector(format!("seek pacman.log: {e}"))
            })?;

        let mut events: Vec<Event> = Vec::new();
        let mut line = String::new();
        loop {
            line.clear();
            let n = reader.read_line(&mut line).map_err(|e| {
                devtrace_common::DevTraceError::Collector(format!("read pacman.log: {e}"))
            })?;
            if n == 0 {
                break;
            }
            let line = line.trim_end_matches(&['\n', '\r'][..]);
            if line.is_empty() {
                continue;
            }
            if let Some(event) = self.parse_line(line) {
                events.push(event);
            }
        }

        self.cursor_offset = reader.stream_position().map_err(|e| {
            devtrace_common::DevTraceError::Collector(format!("tell pacman.log: {e}"))
        })?;

        Ok(events)
    }

    fn save_cursor(&self) -> Result<()> {
        self.cursor_store
            .save("pacman-log", &self.cursor_offset.to_string())?;
        Ok(())
    }
}

impl Default for PacmanLogCollector {
    fn default() -> Self {
        PacmanLogCollector {
            path: constants::PACMAN_LOG_PATH.to_string(),
            cursor_offset: 0,
            cursor_store: crate::cursor::CursorStore::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn collector() -> PacmanLogCollector {
        PacmanLogCollector {
            path: "/var/log/pacman.log".to_string(),
            cursor_offset: 0,
            cursor_store: crate::cursor::CursorStore::new("/tmp/devtrace-pacman-test"),
        }
    }

    #[test]
    fn parses_alpm_upgrade() {
        let c = collector();
        let line = r#"[2024-01-15T10:30:01+0100] [ALPM] upgraded foo (1.0-1 -> 2.0-1)"#;
        let e = c.parse_line(line).expect("should parse upgrade");
        assert_eq!(e.application.as_deref(), Some("foo"));
        assert!(e.normalized_message.contains("upgraded"));
        assert_eq!(e.source, Source::PacmanLog);
        assert_eq!(e.priority, Priority::Info);
    }

    #[test]
    fn parses_alpm_install() {
        let c = collector();
        let line = r#"[2024-01-15T10:30:01+0100] [ALPM] installed bar (3.0-1)"#;
        let e = c.parse_line(line).expect("should parse install");
        assert_eq!(e.application.as_deref(), Some("bar"));
    }

    #[test]
    fn parses_pacman_failure_as_error() {
        let c = collector();
        let line = r#"[2024-01-15T10:30:05+0100] [PACMAN] failed to commit transaction (invalid or corrupted package)"#;
        let e = c.parse_line(line).expect("should parse failure");
        assert_eq!(e.priority, Priority::Error);
        assert!(e.original_message.contains("failed"));
    }

    #[test]
    fn ignores_unknown_tag_gracefully() {
        let c = collector();
        let line = r#"[2024-01-15T10:30:01+0100] [HOOK] running something"#;
        let e = c.parse_line(line).expect("should parse");
        assert_eq!(e.priority, Priority::Info);
    }
}
