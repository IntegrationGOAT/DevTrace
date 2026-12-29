//! systemd journal collector.
//!
//! Reads events from the systemd journal using the native `sd_journal` API
//! (FFI against `libsystemd`). Journal cursors are persisted so collection
//! resumes after a restart, and journal rotation is detected and handled.
//!
//! No `journalctl` subprocess is spawned for continuous monitoring.

use chrono::{DateTime, Utc};
use libc::{c_char, c_int, c_void, size_t};
use std::ffi::CString;
use std::ptr;

use crate::cursor::CursorStore;
use devtrace_common::{constants, Event, Priority, Result, Source, Uuid};

/// Opaque handle to an sd_journal object.
type SdJournal = c_void;

/// sd_journal_open flags (from sd-journal.h).
const SD_JOURNAL_LOCAL_ONLY: c_int = 1 << 0;
const SD_JOURNAL_RUNTIME_ONLY: c_int = 1 << 1;
const SD_JOURNAL_SYSTEM: c_int = 1 << 2;
const SD_JOURNAL_CURRENT_USER: c_int = 1 << 3;

extern "C" {
    fn sd_journal_open(ret: *mut *mut SdJournal, flags: c_int) -> c_int;
    fn sd_journal_close(j: *mut SdJournal);
    fn sd_journal_next(j: *mut SdJournal) -> c_int;
    fn sd_journal_previous(j: *mut SdJournal) -> c_int;
    fn sd_journal_wait(j: *mut SdJournal, timeout_usec: u64) -> c_int;
    fn sd_journal_get_data(
        j: *mut SdJournal,
        field: *const c_char,
        ret_data: *mut *const c_void,
        ret_size: *mut size_t,
    ) -> c_int;
    fn sd_journal_get_cursor(j: *mut SdJournal, ret: *mut *mut c_char) -> c_int;
    fn sd_journal_seek_cursor(j: *mut SdJournal, cursor: *const c_char) -> c_int;
    fn sd_journal_seek_tail(j: *mut SdJournal) -> c_int;
    fn sd_journal_seek_realtime_usec(j: *mut SdJournal, usec: u64) -> c_int;
    fn sd_journal_restart_data(j: *mut SdJournal);
}

/// Which journal to read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum JournalKind {
    System,
    User,
    Kernel,
}

/// Collector for systemd journal entries.
pub struct JournalCollector {
    name: String,
    kind: JournalKind,
    cursor: Option<String>,
    journal: *mut SdJournal,
    opened: bool,
    events_seen: u64,
    cursor_store: CursorStore,
}

/// Whether a journal entry is a kernel log line.
fn is_kernel_entry(transport: Option<&str>, identifier: Option<&str>) -> bool {
    let transport = transport.unwrap_or("").trim();
    let identifier = identifier.unwrap_or("").trim();
    transport.eq_ignore_ascii_case("kernel")
        || identifier.eq_ignore_ascii_case("kernel")
        || identifier.eq_ignore_ascii_case("kernel:")
}

impl JournalCollector {
    /// Open the system journal. `cursor_dir` is the resolved state directory
    /// used to persist journal cursors across restarts.
    pub fn new_system(cursor_dir: impl Into<std::path::PathBuf>) -> Result<Self> {
        Self::new(
            "system-journal",
            JournalKind::System,
            SD_JOURNAL_LOCAL_ONLY | SD_JOURNAL_SYSTEM,
            cursor_dir,
        )
    }

    /// Open the current user's journal.
    pub fn new_user(cursor_dir: impl Into<std::path::PathBuf>) -> Result<Self> {
        Self::new(
            "user-journal",
            JournalKind::User,
            SD_JOURNAL_CURRENT_USER,
            cursor_dir,
        )
    }

    /// Open kernel messages as reported by the journal (_TRANSPORT=kernel).
    pub fn new_kernel(cursor_dir: impl Into<std::path::PathBuf>) -> Result<Self> {
        Self::new(
            "kernel-journal",
            JournalKind::Kernel,
            SD_JOURNAL_LOCAL_ONLY | SD_JOURNAL_SYSTEM,
            cursor_dir,
        )
    }

    fn new(
        name: &str,
        kind: JournalKind,
        flags: c_int,
        cursor_dir: impl Into<std::path::PathBuf>,
    ) -> Result<Self> {
        let cursor_store = CursorStore::new(cursor_dir);
        let cursor = cursor_store
            .load(name)
            .map_err(|e| devtrace_common::DevTraceError::Collector(format!("load cursor: {e}")))?;

        let mut journal: *mut SdJournal = ptr::null_mut();
        let rc = unsafe { sd_journal_open(&mut journal, flags) };
        if rc < 0 {
            return Err(devtrace_common::DevTraceError::Collector(format!(
                "sd_journal_open({name}) failed: {rc} (missing permissions?)"
            )));
        }

        Ok(Self {
            name: name.to_string(),
            kind,
            cursor,
            journal,
            opened: true,
            events_seen: 0,
            cursor_store,
        })
    }

    /// Read a single journal field value (without the "FIELD=" prefix).
    fn read_field(&self, field: &str) -> Option<String> {
        let cfield = CString::new(field).ok()?;
        let mut data: *const c_void = ptr::null();
        let mut size: size_t = 0;
        let rc =
            unsafe { sd_journal_get_data(self.journal, cfield.as_ptr(), &mut data, &mut size) };
        if rc < 0 || data.is_null() {
            return None;
        }
        let bytes = unsafe { std::slice::from_raw_parts(data as *const u8, size) };
        let full = String::from_utf8_lossy(bytes).to_string();
        // Strip the "FIELD=" prefix if present.
        let prefix = format!("{}=", field);
        Some(full.strip_prefix(&prefix).unwrap_or(&full).to_string())
    }

    /// Read all available fields for the current entry and build an Event.
    fn read_event(&self) -> Option<Event> {
        let message = self.read_field("MESSAGE")?;
        if message.trim().is_empty() {
            return None;
        }

        let priority = self
            .read_field("PRIORITY")
            .and_then(|p| p.trim().parse::<i64>().ok())
            .map(Priority::from_raw)
            .unwrap_or(Priority::Info);

        let timestamp_usec: i64 = self
            .read_field("__REALTIME_TIMESTAMP")
            .and_then(|t| t.trim().parse::<i64>().ok())
            .unwrap_or(0);
        let timestamp = if timestamp_usec > 0 {
            DateTime::from_timestamp_millis(timestamp_usec / 1000).unwrap_or_else(|| Utc::now())
        } else {
            Utc::now()
        };

        let transport = self.read_field("_TRANSPORT");
        let identifier = self
            .read_field("SYSLOG_IDENTIFIER")
            .or_else(|| self.read_field("_COMM"));
        let kernel_entry = is_kernel_entry(transport.as_deref(), identifier.as_deref());
        let source = match self.kind {
            // The kernel collector must only emit real kernel journal entries;
            // otherwise it would relabel every system log line as kernel.
            JournalKind::Kernel if !kernel_entry => return None,
            // The system collector leaves kernel entries to the dedicated
            // kernel collector so each entry is collected exactly once with
            // the right Source tag.
            JournalKind::System if kernel_entry => return None,
            JournalKind::Kernel => Source::KernelJournal,
            JournalKind::System => Source::SystemJournal,
            JournalKind::User if kernel_entry => Source::KernelJournal,
            JournalKind::User => Source::UserJournal,
        };

        let pid = self
            .read_field("_PID")
            .and_then(|p| p.trim().parse::<u32>().ok());

        let normalized = message.clone();
        let fingerprint = String::new(); // computed by the engine

        let mut metadata = serde_json::Map::new();
        if let Some(boot) = self.read_field("_BOOT_ID") {
            metadata.insert("boot_id".to_string(), serde_json::Value::String(boot));
        }
        if let Some(tr) = transport {
            metadata.insert("transport".to_string(), serde_json::Value::String(tr));
        }

        Some(Event {
            id: Uuid::new_v4(),
            source,
            timestamp,
            priority,
            // Prefer SYSLOG_IDENTIFIER (what the log producer calls itself,
            // e.g. "zsh" from `systemd-cat -t zsh`) over _COMM, which can be
            // an implementation detail (systemd-cat forks `cat` internally).
            application: identifier,
            service: self.read_field("_SYSTEMD_UNIT"),
            pid,
            original_message: message,
            normalized_message: normalized,
            fingerprint,
            metadata: serde_json::Value::Object(metadata),
        })
    }
}

unsafe impl Send for JournalCollector {}
unsafe impl Sync for JournalCollector {}

impl Drop for JournalCollector {
    fn drop(&mut self) {
        if self.opened && !self.journal.is_null() {
            unsafe { sd_journal_close(self.journal) };
        }
    }
}

impl crate::Collector for JournalCollector {
    fn name(&self) -> &str {
        &self.name
    }

    fn health(&self) -> bool {
        self.opened && !self.journal.is_null()
    }

    fn collect(&mut self) -> Result<Vec<Event>> {
        if !self.health() {
            return Ok(Vec::new());
        }

        // Position the cursor. A rotated journal invalidates the old cursor;
        // sd_journal_seek_cursor will fail in that case, and we fall back to
        // the tail so collection keeps working.
        if let Some(ref cursor) = self.cursor {
            let ccursor = CString::new(cursor.as_str()).ok();
            if let Some(ccursor) = ccursor {
                let rc = unsafe { sd_journal_seek_cursor(self.journal, ccursor.as_ptr()) };
                if rc < 0 {
                    // Stale cursor (e.g. after rotation): fall back to "now".
                    self.cursor = None;
                    let _ = self.cursor_store.clear(&self.name);
                    let _ = unsafe { sd_journal_seek_tail(self.journal) };
                    let _ = unsafe { sd_journal_previous(self.journal) };
                }
            }
        } else {
            // First run: seek to the end, then step back ONCE so the read
            // pointer sits on the last existing entry. Its cursor becomes our
            // starting point, so collection begins at "now" and only new
            // entries are ever read. (Without the previous() step, next()
            // would return 0 forever.)
            let _ = unsafe { sd_journal_seek_tail(self.journal) };
            let _ = unsafe { sd_journal_previous(self.journal) };
        }

        unsafe { sd_journal_restart_data(self.journal) };

        let mut events: Vec<Event> = Vec::new();
        loop {
            match unsafe { sd_journal_next(self.journal) } {
                1 => {
                    if let Some(event) = self.read_event() {
                        events.push(event);
                    }
                }
                0 => break, // no more entries right now
                _ => {
                    return Err(devtrace_common::DevTraceError::Collector(
                        "sd_journal_next failed".into(),
                    ));
                }
            }
        }

        // Persist the cursor so we resume here after restart. When no entry is
        // current (e.g. an empty journal), get_cursor fails and we keep the
        // previous cursor.
        let mut cursor_buf: *mut c_char = ptr::null_mut();
        let rc = unsafe { sd_journal_get_cursor(self.journal, &mut cursor_buf) };
        if rc >= 0 && !cursor_buf.is_null() {
            let cursor = unsafe { CString::from_raw(cursor_buf) };
            let cursor_str = cursor.to_string_lossy().to_string();
            self.cursor = Some(cursor_str.clone());
            let _ = self
                .cursor_store
                .save(&self.name, &cursor_str)
                .map_err(|e| {
                    devtrace_common::DevTraceError::Collector(format!("save cursor: {e}"))
                });
        }

        self.events_seen += events.len() as u64;
        Ok(events)
    }

    fn save_cursor(&self) -> Result<()> {
        if let Some(ref cursor) = self.cursor {
            self.cursor_store.save(&self.name, cursor)?;
        }
        Ok(())
    }

    fn wait(&mut self, timeout: std::time::Duration) {
        if !self.health() {
            std::thread::sleep(timeout);
            return;
        }
        // Block in the journal API until new entries arrive or the timeout
        // elapses. This is the efficient wake-up path (no busy polling, no
        // journalctl processes).
        let timeout_usec = timeout.as_micros() as u64;
        let _ = unsafe { sd_journal_wait(self.journal, timeout_usec) };
    }
}

impl Default for JournalCollector {
    fn default() -> Self {
        // Fallback for tests; does not open a real journal.
        JournalCollector {
            name: "default".into(),
            kind: JournalKind::System,
            cursor: None,
            journal: ptr::null_mut(),
            opened: false,
            events_seen: 0,
            cursor_store: CursorStore::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Collector;

    #[test]
    fn priority_from_raw_mapping() {
        assert_eq!(Priority::from_raw(3), Priority::Error);
        assert_eq!(Priority::from_raw(4), Priority::Warning);
        assert_eq!(Priority::from_raw(6), Priority::Info);
        assert_eq!(Priority::from_raw(99), Priority::Info);
    }

    #[test]
    fn identifies_kernel_journal_entries_by_transport_or_identifier() {
        assert!(is_kernel_entry(Some("kernel"), Some("systemd")));
        assert!(is_kernel_entry(Some("journal"), Some("kernel")));
        assert!(!is_kernel_entry(Some("journal"), Some("sshd")));
        assert!(!is_kernel_entry(Some("stdout"), Some("zsh")));
    }

    #[test]
    fn default_collector_is_not_healthy() {
        let c = JournalCollector::default();
        assert!(!c.health());
    }
}
