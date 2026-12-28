//! Persistent collector cursors.
//!
//! Each collector cursor is stored as a small text file under a state
//! directory so collection can resume after a daemon restart.

use devtrace_common::{DevTraceError, Result};
use std::fs;
use std::path::{Path, PathBuf};

/// A stored cursor keyed by collector name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CursorEntry {
    pub collector: String,
    pub cursor: String,
    pub updated_at: u64,
}

/// On-disk cursor store. One file per collector: `<dir>/<collector>.cursor`.
pub struct CursorStore {
    dir: PathBuf,
}

impl CursorStore {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    /// Ensure the state directory exists.
    pub fn init(&self) -> Result<()> {
        fs::create_dir_all(&self.dir).map_err(|e| DevTraceError::Io(e))
    }

    /// Path for a given collector's cursor file.
    pub fn path_for(&self, collector: &str) -> PathBuf {
        self.dir.join(format!("{collector}.cursor"))
    }

    /// Load a cursor for a collector. Returns None if no cursor file exists.
    pub fn load(&self, collector: &str) -> Result<Option<String>> {
        let path = self.path_for(collector);
        if !path.exists() {
            return Ok(None);
        }
        let contents = fs::read_to_string(&path).map_err(|e| DevTraceError::Io(e))?;
        let cursor = contents.trim().to_string();
        Ok(if cursor.is_empty() {
            None
        } else {
            Some(cursor)
        })
    }

    /// Save a cursor for a collector.
    pub fn save(&self, collector: &str, cursor: &str) -> Result<()> {
        self.init()?;
        let path = self.path_for(collector);
        fs::write(path, cursor).map_err(|e| DevTraceError::Io(e))?;
        Ok(())
    }

    /// Remove a cursor (e.g. to force a full re-scan).
    pub fn clear(&self, collector: &str) -> Result<()> {
        let path = self.path_for(collector);
        let _ = fs::remove_file(path);
        Ok(())
    }
}

impl Default for CursorStore {
    fn default() -> Self {
        // Test/fallback default: a "devtrace-cursors" directory in the
        // system temp dir. Production callers pass the resolved XDG state
        // directory explicitly.
        Self::new(std::env::temp_dir().join("devtrace-cursors"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cursor_store_persists_and_loads() {
        let dir = test_dir("persists-and-loads");
        let store = CursorStore::new(&dir);
        store.init().unwrap();
        store.save("journal", "abc123cursor").unwrap();
        let loaded = store.load("journal").unwrap();
        assert_eq!(loaded, Some("abc123cursor".to_string()));
        assert_eq!(store.load("missing").unwrap(), None);
    }

    #[test]
    fn cursor_store_clear_removes_file() {
        let dir = test_dir("clear-removes-file");
        let store = CursorStore::new(&dir);
        store.init().unwrap();
        store.save("journal", "abc").unwrap();
        store.clear("journal").unwrap();
        assert_eq!(store.load("journal").unwrap(), None);
    }
}

/// Create a uniquely-named temporary directory for tests.
#[cfg(test)]
fn test_dir(name: &str) -> std::path::PathBuf {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "devtrace-cursor-test-{}-{}-{}",
        std::process::id(),
        n,
        name
    ))
}
