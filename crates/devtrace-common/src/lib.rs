//! Shared models, error types, and configuration for DevTrace.
//!
//! This crate is the foundation of the workspace. Every other crate depends on
//! it for the canonical event/incident/diagnosis models and the
//! [`DevTraceError`] error type.

pub mod config;
pub mod constants;
pub mod error;
pub mod models;
pub mod paths;

pub use config::Config;
pub use constants::*;
pub use error::{DevTraceError, Result};
pub use models::*;
pub use paths::Paths;
pub use uuid::Uuid;
