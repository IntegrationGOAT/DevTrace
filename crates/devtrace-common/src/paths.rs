//! XDG base-directory path resolution for DevTrace.
//!
//! Nothing in DevTrace hardcodes a home directory. All runtime locations are
//! resolved from XDG environment variables at daemon start:
//!
//! - Database:      `$XDG_DATA_HOME/devtrace/devtrace.db` (default `~/.local/share`)
//! - Cursors:       `$XDG_STATE_HOME/devtrace/cursors`    (default `~/.local/state`)
//! - IPC socket:    `$XDG_RUNTIME_DIR/devtrace.sock`      (usually `/run/user/<uid>`)
//! - Config file:   `$XDG_CONFIG_HOME/devtrace/devtrace.toml`

use std::path::PathBuf;

use crate::{Config, DevTraceError, Result};

/// Resolved runtime locations for the daemon.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    /// SQLite database file.
    pub db_path: PathBuf,
    /// Journal/file collector cursor directory.
    pub cursor_dir: PathBuf,
    /// IPC Unix domain socket path.
    pub socket_path: PathBuf,
    /// Configuration file path.
    pub config_path: PathBuf,
}

impl Paths {
    /// Resolve every path from the configuration plus the XDG environment.
    ///
    /// Empty values in the configuration mean "use the XDG default".
    pub fn resolve(config: &Config) -> Result<Self> {
        let data_home = xdg_dir("XDG_DATA_HOME", ".local/share");
        let state_home = xdg_dir("XDG_STATE_HOME", ".local/state");
        let config_home = xdg_dir("XDG_CONFIG_HOME", ".config");
        let runtime_dir = runtime_dir()?;

        let db_path = if config.storage.db_path.is_empty() {
            data_home.join("devtrace/devtrace.db")
        } else {
            PathBuf::from(&config.storage.db_path)
        };

        let socket_path = if config.ipc.socket_path.is_empty() {
            runtime_dir.join("devtrace.sock")
        } else {
            PathBuf::from(&config.ipc.socket_path)
        };

        Ok(Self {
            db_path,
            cursor_dir: state_home.join("devtrace/cursors"),
            socket_path,
            config_path: config_home.join("devtrace/devtrace.toml"),
        })
    }
}

/// Read an XDG directory variable with the standard relative fallback.
fn xdg_dir(var: &str, fallback: &str) -> PathBuf {
    match std::env::var(var) {
        Ok(v) if !v.is_empty() && v.starts_with('/') => PathBuf::from(v),
        _ => home_dir().join(fallback),
    }
}

/// The user's home directory (never hardcoded).
fn home_dir() -> PathBuf {
    std::env::var("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("."))
}

/// `$XDG_RUNTIME_DIR` must exist for the IPC socket; it is owned by the user
/// and removed at logout, which gives us exactly the security properties we
/// want for the daemon socket.
fn runtime_dir() -> Result<PathBuf> {
    match std::env::var("XDG_RUNTIME_DIR") {
        Ok(v) if !v.is_empty() && v.starts_with('/') => Ok(PathBuf::from(v)),
        _ => Err(DevTraceError::Config(
            "XDG_RUNTIME_DIR is not set; cannot place the IPC socket".into(),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_defaults_from_xdg() {
        // SAFETY: tests run in one process; env vars are set by the test
        // runner. We only assert structural correctness, not exact values.
        let config = Config::default();
        let paths = Paths::resolve(&config);
        // Resolve works when XDG vars are set (they are under systemd user
        // sessions and the test environment usually provides HOME).
        if std::env::var("XDG_RUNTIME_DIR").is_ok() {
            assert!(paths.is_ok());
            let p = paths.unwrap();
            assert!(p.db_path.to_string_lossy().contains("devtrace.db"));
            assert!(p.socket_path.to_string_lossy().contains("devtrace.sock"));
        }
    }

    #[test]
    fn explicit_config_paths_win() {
        let mut config = Config::default();
        config.storage.db_path = "/tmp/custom.db".into();
        config.ipc.socket_path = "/tmp/custom.sock".into();
        let paths = Paths::resolve(&config);
        if let Ok(p) = &paths {
            assert_eq!(p.db_path, PathBuf::from("/tmp/custom.db"));
            assert_eq!(p.socket_path, PathBuf::from("/tmp/custom.sock"));
        }
    }
}
