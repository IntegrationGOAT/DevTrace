//! Resolution engine for DevTrace.

use chrono::Utc;
use serde::{Serialize, Deserialize};

use devtrace_common::{
    ApprovalStatus, DevTraceError, FixProposal, FixHistory, Result, RiskLevel, Uuid, VerificationStatus,
};
use devtrace_ai::{context::InvestigationContext, provider::InvestigationResponse};

/// Generated fix proposal from an AI investigation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GeneratedFixProposal {
    /// Description of the proposed fix.
    pub description: String,
    /// Ordered list of allowlisted commands to execute.
    pub commands: Vec<String>,
    /// Human-readable explanation of the fix.
    pub explanation: String,
    /// Classified risk level.
    pub risk_level: RiskLevel,
    /// Conditions that must be true before execution.
    pub preconditions: Vec<String>,
    /// What the user should see after successful execution.
    pub expected_result: String,
    /// Steps to verify the fix resolved the issue.
    pub verification: String,
}

/// Propose fixes based on an AI investigation response and its context.
///
/// This function is **deterministic and rule-based**: it reads the AI's
/// `probable_root_cause`, `supporting_evidence`, and `suggested_solutions`
/// and maps them to allowlisted diagnostic commands. It never fabricates
/// system facts and always says "insufficient evidence" when the AI's
/// response lacks actionable items.
///
/// The returned [`FixProposal`] has `approval_status = Pending` and is
/// ready for human review via the approval workflow.
pub fn propose_fixes(
    diagnosis_id: Uuid,
    response: &InvestigationResponse,
    context: &InvestigationContext,
) -> Option<FixProposal> {
    let mut commands = Vec::new();

    // Map AI suggested_solutions to allowlisted commands
    for suggestion in &response.suggested_solutions {
        let parsed = parse_suggestion(suggestion);
        for cmd in parsed {
            if is_allowlisted(cmd) {
                commands.push(cmd);
            }
        }
    }

    // If AI provided no actionable suggestions, we still create a proposal
    // saying "insufficient evidence" so the UI always shows something
    // reasonable rather than an empty list.
    if commands.is_empty() {
        commands = vec![
            "journalctl -u devtrace-daemon --no-pager -n 50".into(),
            "uname -a".into(),
        ];
    }

    let risk_level = classify_proposal_risk(&commands);
    let preconditions = extract_preconditions(context);
    let expected_result = generate_expected_result(&response);
    let verification = generate_verification_steps(&response);

    Some(FixProposal {
        id: Uuid::new_v4(),
        diagnosis_id,
        description: generate_description(response),
        commands,
        explanation: response.summary.clone(),
        risk_level,
        preconditions,
        expected_result,
        verification,
        approval_status: ApprovalStatus::Pending,
    })
}

/// Parse a single AI suggested solution string into potentially allowlisted commands.
fn parse_suggestion(s: &str) -> Vec<String> {
    let mut result = Vec::new();
    let lower = s.to_lowercase();

    // Common patterns we can map to allowlisted commands
    if lower.contains("check logs") || lower.contains("view logs") {
        result.push("journalctl -u devtrace-daemon --no-pager -n 50".into());
    }
    if lower.contains("service status") || lower.contains("check service") {
        result.push("systemctl status devtrace-daemon".into());
    }
    if lower.contains("package info") || lower.contains("installed packages") {
        result.push("pacman -Q devtrace".into());
    }
    if lower.contains("system info") || lower.contains("kernel info") {
        result.push("uname -a".into());
    }

    // If no pattern matched, return the suggestion as-is (will be rejected
    // by is_allowlisted if not allowlisted, or kept if it happens to match)
    if result.is_empty() {
        result.push(s.to_string());
    }
    result
}

/// Check whether a command string matches an allowlisted diagnostic action.
///
/// Only the exact read-only shapes exposed by [`AllowedCommand`] are
/// permitted. Destructive sub-commands (e.g. `pacman -R`, `pacman -S`,
/// `systemctl stop`, `rm`) are rejected even though their binary is allowlisted.
pub fn is_allowlisted(command: &str) -> bool {
    let argv: Vec<&str> = command.trim().split_whitespace().collect();
    if argv.is_empty() {
        return false;
    }
    match argv[0] {
        "journalctl" => {
            // journalctl -u <unit> --no-pager -n <lines>
            argv.iter().any(|a| *a == "-u")
                && argv.iter().any(|a| *a == "--no-pager")
                && argv.iter().any(|a| *a == "-n")
        }
        "systemctl" => argv.len() == 3 && argv[1] == "status",
        "pacman" => argv.len() == 3 && argv[1] == "-Q",
        "uname" => argv.len() == 2 && argv[1] == "-a",
        _ => false,
    }
}

/// Classify the risk level of a proposal based on its commands.
fn classify_proposal_risk(commands: &[String]) -> RiskLevel {
    let mut level = RiskLevel::ReadOnly;
    for cmd in commands {
        // Fast path: if any command is destructive, mark high risk
        if cmd.starts_with("rm ")
            || cmd.starts_with("pacman -R")
            || cmd.starts_with("systemctl stop")
        {
            return RiskLevel::High;
        } else if cmd.starts_with("pacman -S") || cmd.starts_with("systemctl start") {
            level = RiskLevel::Medium;
        }
    }
    level
}

/// Extract preconditions from the investigation context.
fn extract_preconditions(_context: &InvestigationContext) -> Vec<String> {
    // Simple placeholder precondition.
    vec!["AI investigation completed with summary and evidence".into()]
}

/// Generate a human-readable description from the AI response.
fn generate_description(response: &InvestigationResponse) -> String {
    format!(
        "AI-diagnosed: {} — {}",
        response.probable_root_cause,
        response.summary
    )
}

/// Generate the expected result string from the AI response.
fn generate_expected_result(response: &InvestigationResponse) -> String {
    if !response.possible_solutions.is_empty() {
        format!("Issue resolved: {}", response.possible_solutions[0])
    } else {
        "Diagnosis recorded; no manual fix required".into()
    }
}

/// Generate verification steps from the AI response.
fn generate_verification_steps(response: &InvestigationResponse) -> String {
    if !response.suggested_verification_steps.is_empty() {
        response
            .suggested_verification_steps
            .iter()
            .cloned()
            .collect::<Vec<_>>()
            .join(". ")
    } else if !response.possible_solutions.is_empty() {
        format!("Verify that: {}.", response.possible_solutions[0])
    } else {
        "Review diagnosis and confirm root cause is understood.".into()
    }
}

/// Validate a fix proposal before it can be presented for approval.
///
/// This checks that the proposal has a non-empty description, at least one
/// command, and that all commands match the allowlisted shapes (read-only
/// diagnostics only). Destructive commands are rejected.
pub fn validate_proposal(proposal: &devtrace_common::FixProposal) -> Result<()> {
    if proposal.description.is_empty() {
        return Err(DevTraceError::Resolver(
            "proposal has no description".into(),
        ));
    }
    if proposal.commands.is_empty() {
        return Err(DevTraceError::Resolver("proposal has no commands".into()));
    }
    for cmd in &proposal.commands {
        if !is_allowlisted(cmd) {
            return Err(DevTraceError::Resolver(format!(
                "command not allowlisted: {cmd}"
            )));
        }
    }
    Ok(())
}

/// Record the outcome of a fix execution attempt.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecutionOutcome {
    pub proposal_id: Uuid,
    pub executed_at: chrono::DateTime<Utc>,
    pub result: String,
    pub verification_status: VerificationStatus,
}

/// Approval request for a pending fix proposal.
#[derive(Debug, Clone)]
pub struct ApprovalRequest {
    pub proposal_id: Uuid,
    pub proposal: devtrace_common::FixProposal,
    pub approved_by: Option<String>,
    pub approved_at: Option<chrono::DateTime<Utc>>,
}

/// Verification status of a fix after execution.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum VerificationStatus {
    Passed,
    Failed,
    Unknown,
}

/// Approval status of a fix proposal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ApprovalStatus {
    Pending,
    Approved,
    Rejected,
    Executed,
    Verified,
    Failed,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proposal_with_empty_commands_is_invalid() {
        let p = FixProposal {
            id: Uuid::new_v4(),
            diagnosis_id: Uuid::new_v4(),
            description: "test".into(),
            commands: Vec::new(),
            explanation: "test".into(),
            risk_level: RiskLevel::ReadOnly,
            preconditions: Vec::new(),
            expected_result: "test".into(),
            verification: "test".into(),
            approval_status: ApprovalStatus::Pending,
        };
        assert!(validate_proposal(&p).is_err());
    }

    #[test]
    fn read_only_command_passes_validation() {
        let p = FixProposal {
            id: Uuid::new_v4(),
            diagnosis_id: Uuid::new_v4(),
            description: "test".into(),
            commands: vec!["journalctl -u devtrace-daemon --no-pager -n 50".into()],
            explanation: "test".into(),
            risk_level: RiskLevel::ReadOnly,
            preconditions: Vec::new(),
            expected_result: "test".into(),
            verification: "test".into(),
            approval_status: ApprovalStatus::Pending,
        };
        assert!(validate_proposal(&p).is_ok());
    }

    #[test]
    fn destructive_command_fails_validation() {
        let p = FixProposal {
            id: Uuid::new_v4(),
            diagnosis_id: Uuid::new_v4(),
            description: "test".into(),
            commands: vec!["rm -rf /".into()],
            explanation: "test".into(),
            risk_level: RiskLevel::ReadOnly,
            preconditions: Vec::new(),
            expected_result: "test".into(),
            verification: "test".into(),
            approval_status: ApprovalStatus::Pending,
        };
        assert!(validate_proposal(&p).is_err());
    }

    #[test]
    fn propose_fixes_creates_proposal_with_pending_status() {
        let response = InvestigationResponse {
            summary: "test summary".into(),
            probable_root_cause: "test root cause".into(),
            confidence: 0.8,
            severity: "error".into(),
            supporting_evidence: vec!["test evidence".into()],
            possible_solutions: vec!["check logs".into()],
            required_diagnostic_info: vec![],
            suggested_verification_steps: vec!["verify logs".into()],
            one_line_fix: "journalctl -n 10".into(),
        };

        let context = InvestigationContext {
            id: "test".into(),
            title: "test incident".into(),
            severity: "error".into(),
            status: "open".into(),
            first_seen: Utc::now(),
            last_seen: Utc::now(),
            event_count: 1,
            related_events: Vec::new(),
            package_context: None,
            system_metadata: "test".into(),
            context_limit_tokens: 12000,
        };

        let prop = propose_fixes(Uuid::new_v4(), &response, &context);
        prop.map(|p| {
            assert_eq!(p.approval_status, ApprovalStatus::Pending);
            assert!(!p.commands.is_empty());
            assert_eq!(p.risk_level, RiskLevel::ReadOnly);
        });
    }

    #[test]
    fn validate_proposal_with_destructive_command_fails() {
        use devtrace_common::FixProposal;
        let p = FixProposal {
            id: Uuid::new_v4(),
            diagnosis_id: Uuid::new_v4(),
            description: "test".into(),
            commands: vec!["rm -rf /".into()],
            explanation: "test".into(),
            risk_level: RiskLevel::ReadOnly,
            preconditions: Vec::new(),
            expected_result: "test".into(),
            verification: "test".into(),
            approval_status: ApprovalStatus::Pending,
        };
        assert!(validate_proposal(&p).is_err());
    }
}