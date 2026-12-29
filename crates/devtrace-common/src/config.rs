//! Shared configuration structures for DevTrace.

use serde::{Deserialize, Serialize};

use crate::constants::DEFAULT_RETENTION_DAYS;

/// Top-level application configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Config {
    pub daemon: DaemonConfig,
    pub storage: StorageConfig,
    pub ai: AiConfig,
    pub ipc: IpcConfig,
    pub monitoring: MonitoringConfig,
    pub resolver: ResolverConfig,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            daemon: DaemonConfig::default(),
            storage: StorageConfig::default(),
            ai: AiConfig::default(),
            ipc: IpcConfig::default(),
            monitoring: MonitoringConfig::default(),
            resolver: ResolverConfig::default(),
        }
    }
}

/// Daemon lifecycle configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DaemonConfig {
    pub auto_start: bool,
    pub health_check_interval_secs: u64,
}

impl Default for DaemonConfig {
    fn default() -> Self {
        Self {
            auto_start: true,
            health_check_interval_secs: 30,
        }
    }
}

/// Storage configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StorageConfig {
    pub db_path: String,
    pub retention_days: i64,
    pub max_events_per_source: i64,
    pub wal_mode: bool,
}

impl Default for StorageConfig {
    fn default() -> Self {
        Self {
            // Empty means "use the XDG default" (see paths::Paths::resolve).
            db_path: String::new(),
            retention_days: DEFAULT_RETENTION_DAYS,
            max_events_per_source: 100_000,
            wal_mode: true,
        }
    }
}

/// AI integration configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiConfig {
    pub provider: String,
    pub enabled: bool,
    pub context_limit_tokens: usize,
    pub redaction_enabled: bool,
}

impl Default for AiConfig {
    fn default() -> Self {
        Self {
            provider: String::new(),
            enabled: false,
            context_limit_tokens: 12000,
            redaction_enabled: true,
        }
    }
}

/// IPC configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IpcConfig {
    pub socket_path: String,
}

impl Default for IpcConfig {
    fn default() -> Self {
        Self {
            // Empty means "use $XDG_RUNTIME_DIR/devtrace.sock".
            socket_path: String::new(),
        }
    }
}

/// Monitoring configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MonitoringConfig {
    pub enabled: bool,
    pub journal_system: bool,
    pub journal_user: bool,
    pub journal_kernel: bool,
    pub pacman_log: bool,
}

impl Default for MonitoringConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            journal_system: true,
            journal_user: true,
            journal_kernel: true,
            pacman_log: true,
        }
    }
}

/// Resolution engine configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResolverConfig {
    pub allow_read_only: bool,
    pub require_confirmation: bool,
    pub max_execution_timeout_secs: u64,
}

impl Default for ResolverConfig {
    fn default() -> Self {
        Self {
            allow_read_only: true,
            require_confirmation: true,
            max_execution_timeout_secs: 30,
        }
    }
}

impl Config {
    /// Default config file location: `$XDG_CONFIG_HOME/devtrace/devtrace.toml`.
    pub fn default_path() -> std::path::PathBuf {
        let config_home = match std::env::var("XDG_CONFIG_HOME") {
            Ok(v) if !v.is_empty() && v.starts_with('/') => std::path::PathBuf::from(v),
            _ => std::path::PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| ".".into()))
                .join(".config"),
        };
        config_home.join("devtrace/devtrace.toml")
    }

    /// Load configuration from a TOML file, falling back to defaults if the
    /// file does not exist.
    pub fn load(path: Option<&std::path::Path>) -> crate::Result<Self> {
        let default_path = Self::default_path();
        let path = path.unwrap_or(&default_path);
        if !path.exists() {
            tracing::warn!(
                "config file not found at {}, using defaults",
                path.display()
            );
            return Ok(Self::default());
        }
        let contents = std::fs::read_to_string(path)
            .map_err(|e| crate::DevTraceError::Config(format!("read config: {e}")))?;
        let config: Self = toml::from_str(&contents)
            .map_err(|e| crate::DevTraceError::Config(format!("parse config: {e}")))?;
        config.validate()?;
        Ok(config)
    }

    /// Save configuration to a TOML file.
    pub fn save(&self, path: &std::path::Path) -> crate::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| crate::DevTraceError::Config(format!("create config dir: {e}")))?;
        }
        let contents = toml::to_string_pretty(self)
            .map_err(|e| crate::DevTraceError::Config(format!("serialize config: {e}")))?;
        std::fs::write(path, contents)
            .map_err(|e| crate::DevTraceError::Config(format!("write config: {e}")))?;
        Ok(())
    }

    /// Validate configuration values.
    pub fn validate(&self) -> crate::Result<()> {
        if self.storage.retention_days < 1 {
            return Err(crate::DevTraceError::Config(
                "storage.retention_days must be at least 1".into(),
            ));
        }
        if self.daemon.health_check_interval_secs == 0 {
            return Err(crate::DevTraceError::Config(
                "daemon.health_check_interval_secs must be at least 1".into(),
            ));
        }
        if self.resolver.max_execution_timeout_secs == 0 {
            return Err(crate::DevTraceError::Config(
                "resolver.max_execution_timeout_secs must be at least 1".into(),
            ));
        }
        if self.ai.context_limit_tokens < 1000 {
            return Err(crate::DevTraceError::Config(
                "ai.context_limit_tokens must be at least 1000".into(),
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_roundtrip() {
        let cfg = Config::default();
        let toml = toml::to_string(&cfg).unwrap();
        let parsed: Config = toml::from_str(&toml).unwrap();
        assert_eq!(cfg, parsed);
        assert!(cfg.storage.wal_mode);
        assert_eq!(cfg.storage.retention_days, DEFAULT_RETENTION_DAYS);
    }
}
