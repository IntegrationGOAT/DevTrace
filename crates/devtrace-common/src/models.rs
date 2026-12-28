//! Shared data models for DevTrace.
//!
//! These models are used by the daemon, the storage layer, the IPC protocol,
//! and the desktop frontend (via JSON serialization).

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use strum::{Display, EnumString, EnumVariantNames};
use uuid::Uuid;

/// The source of an event.
#[derive(
    Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Display, EnumString, EnumVariantNames,
)]
#[strum(serialize_all = "snake_case")]
pub enum Source {
    SystemJournal,
    UserJournal,
    KernelJournal,
    PacmanLog,
    AppLog,
    ServiceFailure,
}

impl Default for Source {
    fn default() -> Self {
        Source::SystemJournal
    }
}

/// The type of a monitored source.
#[derive(
    Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Display, EnumString, EnumVariantNames,
)]
#[strum(serialize_all = "snake_case")]
pub enum SourceType {
    Journal,
    PacmanLog,
    AppLog,
}

/// Event priority (mirrors syslog/journal LOG_* levels).
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Display, EnumString,
)]
#[strum(serialize_all = "snake_case")]
pub enum Priority {
    Emergency = 0,
    Alert = 1,
    Critical = 2,
    Error = 3,
    Warning = 4,
    Notice = 5,
    Info = 6,
    Debug = 7,
}

impl Default for Priority {
    fn default() -> Self {
        Priority::Info
    }
}

impl Priority {
    /// Map a raw syslog priority integer to [`Priority`].
    pub fn from_raw(value: i64) -> Self {
        match value {
            0 => Priority::Emergency,
            1 => Priority::Alert,
            2 => Priority::Critical,
            3 => Priority::Error,
            4 => Priority::Warning,
            5 => Priority::Notice,
            7 => Priority::Debug,
            _ => Priority::Info,
        }
    }
}

/// Event severity classification (computed by the engine, not the raw priority).
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Display, EnumString,
)]
#[strum(serialize_all = "snake_case")]
pub enum Severity {
    Critical,
    Error,
    Warning,
    Information,
    Debug,
}

impl Default for Severity {
    fn default() -> Self {
        Severity::Information
    }
}

impl Severity {
    /// Numeric rank where higher means more severe (Critical = 4 … Debug = 0).
    /// Use this for comparisons; the derived enum ordering does not express
    /// severity (it follows declaration order).
    pub fn rank(&self) -> u8 {
        match self {
            Severity::Critical => 4,
            Severity::Error => 3,
            Severity::Warning => 2,
            Severity::Information => 1,
            Severity::Debug => 0,
        }
    }
}

/// Incident lifecycle status.
#[derive(
    Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Display, EnumString, EnumVariantNames,
)]
#[strum(serialize_all = "snake_case")]
pub enum IncidentStatus {
    Open,
    Investigating,
    Resolved,
    Dismissed,
}

impl Default for IncidentStatus {
    fn default() -> Self {
        IncidentStatus::Open
    }
}

/// Fix proposal risk level.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Serialize,
    Deserialize,
    Display,
    EnumString,
    EnumVariantNames,
)]
#[strum(serialize_all = "snake_case")]
pub enum RiskLevel {
    ReadOnly,
    Low,
    Medium,
    High,
}

impl Default for RiskLevel {
    fn default() -> Self {
        RiskLevel::ReadOnly
    }
}

/// Approval status of a fix proposal.
#[derive(
    Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Display, EnumString, EnumVariantNames,
)]
#[strum(serialize_all = "snake_case")]
pub enum ApprovalStatus {
    Pending,
    Approved,
    Rejected,
    Executed,
    Failed,
    Verified,
}

impl Default for ApprovalStatus {
    fn default() -> Self {
        ApprovalStatus::Pending
    }
}

/// Verification status of an executed fix.
#[derive(
    Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Display, EnumString, EnumVariantNames,
)]
#[strum(serialize_all = "snake_case")]
pub enum VerificationStatus {
    NotVerified,
    Passed,
    Failed,
    Unknown,
}

impl Default for VerificationStatus {
    fn default() -> Self {
        VerificationStatus::Unknown
    }
}

/// A normalized system event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Event {
    pub id: Uuid,
    pub source: Source,
    pub timestamp: DateTime<Utc>,
    pub priority: Priority,
    pub application: Option<String>,
    pub service: Option<String>,
    pub pid: Option<u32>,
    pub original_message: String,
    pub normalized_message: String,
    pub fingerprint: String,
    pub metadata: serde_json::Value,
}

impl Event {
    pub fn new(
        source: Source,
        timestamp: DateTime<Utc>,
        priority: Priority,
        application: Option<String>,
        service: Option<String>,
        pid: Option<u32>,
        original_message: String,
        normalized_message: String,
        fingerprint: String,
        metadata: serde_json::Value,
    ) -> Self {
        Self {
            id: Uuid::new_v4(),
            source,
            timestamp,
            priority,
            application,
            service,
            pid,
            original_message,
            normalized_message,
            fingerprint,
            metadata,
        }
    }
}

/// A grouped incident derived from related events.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Incident {
    pub id: Uuid,
    pub title: String,
    pub severity: Severity,
    pub status: IncidentStatus,
    pub fingerprint: String,
    pub first_seen: DateTime<Utc>,
    pub last_seen: DateTime<Utc>,
    pub event_count: u64,
    pub application: Option<String>,
    pub service: Option<String>,
}

/// Link between an incident and an event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IncidentEvent {
    pub incident_id: Uuid,
    pub event_id: Uuid,
}

/// A diagnosis produced for an incident (AI or rule-based).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Diagnosis {
    pub id: Uuid,
    pub incident_id: Uuid,
    pub root_cause: String,
    pub confidence: f32, // 0.0 ..= 1.0
    pub evidence: Vec<String>,
    pub explanation: String,
    pub created_at: DateTime<Utc>,
    pub event_ids: Vec<Uuid>,
}

/// A proposed fix for a diagnosis.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FixProposal {
    pub id: Uuid,
    pub diagnosis_id: Uuid,
    pub description: String,
    pub commands: Vec<String>,
    pub explanation: String,
    pub risk_level: RiskLevel,
    pub preconditions: Vec<String>,
    pub expected_result: String,
    pub verification: String,
    pub approval_status: ApprovalStatus,
}

/// Record of an executed (or attempted) fix.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FixHistory {
    pub id: Uuid,
    pub proposal_id: Uuid,
    pub executed_at: Option<DateTime<Utc>>,
    pub result: Option<String>,
    pub verification_status: VerificationStatus,
}

/// A monitored data source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MonitoredSource {
    pub id: Uuid,
    pub source_type: SourceType,
    pub source_path: String,
    pub enabled: bool,
}

/// A key/value setting.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Setting {
    pub key: String,
    pub value: String,
}

/// System environment detection summary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct SystemInfo {
    pub distro_name: Option<String>,
    pub distro_id: Option<String>,
    pub kernel_version: Option<String>,
    pub package_manager: Option<String>,
    pub aur_helpers: Vec<String>,
    pub desktop_environment: Option<String>,
    pub init_system: Option<String>,
    pub is_arch_based: bool,
}
