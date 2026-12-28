//! Shared constants for DevTrace.
//!
//! Runtime paths are never hardcoded: they are resolved from XDG base
//! directories at daemon start (see `paths::Paths::resolve`).

/// Default log retention period in days (30 days).
pub const DEFAULT_RETENTION_DAYS: i64 = 30;

/// Maximum number of events to keep per source before retention pruning.
pub const DEFAULT_MAX_EVENTS_PER_SOURCE: i64 = 100_000;

/// IPC protocol version.
pub const IPC_PROTOCOL_VERSION: u32 = 1;

/// Maximum IPC request body size in bytes (1 MiB).
pub const MAX_IPC_REQUEST_SIZE: usize = 1_048_576;

/// Path to the pacman transaction log.
pub const PACMAN_LOG_PATH: &str = "/var/log/pacman.log";

/// os-release file path.
pub const OS_RELEASE_PATH: &str = "/etc/os-release";

/// Arch release marker file path.
pub const ARCH_RELEASE_PATH: &str = "/etc/arch-release";
