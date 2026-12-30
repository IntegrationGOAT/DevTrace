//! AI provider abstraction.

use devtrace_common::Result;
use serde::{Deserialize, Serialize};

/// Structured investigation request sent to the AI provider.
#[derive(Debug, Clone, Serialize)]
pub struct InvestigationRequest {
    pub incident_summary: String,
    pub related_events: Vec<String>,
    pub package_context: Option<String>,
    pub system_metadata: String,
    pub context_limit: usize,
    /// Optional user-supplied instructions/focus for the investigation.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user_prompt: Option<String>,
}

/// Structured investigation response from the AI provider.
#[derive(Debug, Clone, Deserialize)]
pub struct InvestigationResponse {
    pub summary: String,
    pub probable_root_cause: String,
    pub confidence: f32,
    pub severity: String,
    pub supporting_evidence: Vec<String>,
    pub possible_solutions: Vec<String>,
    pub required_diagnostic_info: Vec<String>,
    pub suggested_verification_steps: Vec<String>,
    #[serde(default)]
    pub one_line_fix: String,
}

/// Commands considered safe/recognizable shell executables for filtering
/// prose out of AI-provided fixes.
const KNOWN_COMMANDS: &[&str] = &[
    "sudo",
    "su",
    "systemctl",
    "journalctl",
    "service",
    "apt",
    "apt-get",
    "aptitude",
    "dnf",
    "yum",
    "rpm",
    "pacman",
    "yay",
    "paru",
    "zypper",
    "apk",
    "snap",
    "flatpak",
    "modprobe",
    "rmmod",
    "insmod",
    "lsmod",
    "depmod",
    "update-initramfs",
    "mkinitcpio",
    "dracut",
    "update-grub",
    "grub-mkconfig",
    "grub2-mkconfig",
    "ip",
    "nmcli",
    "iw",
    "iwconfig",
    "ifconfig",
    "ifup",
    "ifdown",
    "netplan",
    "resolvectl",
    "systemd-resolve",
    "dmesg",
    "journalctl",
    "grep",
    "egrep",
    "fgrep",
    "cat",
    "less",
    "more",
    "tail",
    "head",
    "echo",
    "printf",
    "mkdir",
    "rmdir",
    "rm",
    "cp",
    "mv",
    "ln",
    "touch",
    "chmod",
    "chown",
    "sed",
    "awk",
    "tee",
    "xargs",
    "find",
    "sort",
    "uniq",
    "wc",
    "diff",
    "tar",
    "gzip",
    "gunzip",
    "unzip",
    "curl",
    "wget",
    "ssh",
    "scp",
    "rsync",
    "kill",
    "pkill",
    "killall",
    "ps",
    "top",
    "htop",
    "free",
    "df",
    "du",
    "lsblk",
    "blkid",
    "mount",
    "umount",
    "fsck",
    "smartctl",
    "fdisk",
    "parted",
    "mkfs",
    "dd",
    "sync",
    "lspci",
    "lsusb",
    "ls",
    "cd",
    "pwd",
    "export",
    "source",
    "env",
    "printenv",
    "which",
    "command",
    "type",
    "id",
    "who",
    "w",
    "whoami",
    "useradd",
    "usermod",
    "userdel",
    "groupadd",
    "passwd",
    "chpasswd",
    "crontab",
    "systemd-analyze",
    "systemd-run",
    "timedatectl",
    "hwclock",
    "hostnamectl",
    "loginctl",
    "reboot",
    "poweroff",
    "shutdown",
    "halt",
    "xrandr",
    "pactl",
    "pw-cli",
    "wpctl",
    "pulseaudio",
    "pipewire",
    "docker",
    "podman",
    "virsh",
    "qemu-system-x86_64",
    "nvidia-smi",
    "tlp",
    "rfkill",
    "bluetoothctl",
    "ufw",
    "iptables",
    "ip6tables",
    "nft",
    "firewall-cmd",
    "ss",
    "netstat",
    "lsof",
    "strace",
    "ltrace",
    "gdb",
    "python3",
    "python",
    "perl",
    "bash",
    "sh",
    "zsh",
    "make",
    "gcc",
    "clang",
    "cargo",
    "pip",
    "pip3",
    "npm",
    "node",
    "git",
    "openssl",
    "sha256sum",
    "md5sum",
    "stat",
    "file",
    "readlink",
    "realpath",
    "dirname",
    "basename",
    "date",
    "sleep",
    "true",
    "false",
    "test",
    "exec",
];

/// Strip markdown/bullets/backticks and flatten a candidate fix into one line.
///
/// Multiline AI answers often mix shell commands with prose explanations. Only
/// executable-looking command lines are kept; prose and markdown commentary is
/// discarded so the result can be pasted directly into a terminal.
pub fn clean_shell_command(raw: &str) -> Option<String> {
    let mut text = raw.trim().to_string();
    if text.is_empty() {
        return None;
    }
    // If prose wraps a command in inline backticks, prefer that command.
    if let Some(start) = text.find('`') {
        if let Some(rel_end) = text[start + 1..].find('`') {
            let inner = text[start + 1..start + 1 + rel_end].trim();
            if looks_like_shell_command(inner) {
                return clean_shell_command(inner);
            }
        }
    }

    let mut kept_lines: Vec<String> = Vec::new();
    for raw_line in text.lines() {
        let mut line = raw_line.trim().to_string();
        if line.is_empty() || line.starts_with("```") {
            continue;
        }
        // Strip prompt/bullet/numbering prefixes from individual lines.
        loop {
            let before = line.clone();
            line = line.trim().to_string();
            if let Some(rest) = line.strip_prefix("$ ").or_else(|| line.strip_prefix("$")) {
                line = rest.trim().to_string();
            }
            for prefix in ["- ", "* ", "• ", "> "] {
                if let Some(rest) = line.strip_prefix(prefix) {
                    line = rest.trim().to_string();
                }
            }
            let digits: String = line.chars().take_while(|c| c.is_ascii_digit()).collect();
            if !digits.is_empty() {
                let rest = &line[digits.len()..];
                if let Some(r) = rest.strip_prefix(". ").or_else(|| rest.strip_prefix(") ")) {
                    line = r.trim().to_string();
                }
            }
            if line == before {
                break;
            }
        }
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let continuation = line.starts_with("&&")
            || line.starts_with("||")
            || line.starts_with('|')
            || line.starts_with(';')
            || kept_lines
                .last()
                .map(|prev: &String| prev.trim_end().ends_with('\\'))
                .unwrap_or(false);
        if continuation || looks_like_shell_command(&line) {
            kept_lines.push(line);
        }
    }
    if kept_lines.is_empty() {
        return None;
    }
    text = kept_lines.join(" ; ");
    text = text
        .trim_matches('`')
        .trim()
        .trim_end_matches(';')
        .trim()
        .to_string();

    // Collapse runs of spaces/tabs outside simple cases; preserve quoted text.
    let mut out = String::with_capacity(text.len());
    let mut in_single = false;
    let mut in_double = false;
    let mut prev_space = false;
    for ch in text.chars() {
        match ch {
            '\'' if !in_double => {
                in_single = !in_single;
                out.push(ch);
                prev_space = false;
            }
            '"' if !in_single => {
                in_double = !in_double;
                out.push(ch);
                prev_space = false;
            }
            c if (c == ' ' || c == '\t' || c == '\n' || c == '\r') && !in_single && !in_double => {
                if !prev_space {
                    out.push(' ');
                    prev_space = true;
                }
            }
            c => {
                out.push(c);
                prev_space = false;
            }
        }
    }
    let out = out.trim().trim_end_matches(';').trim().to_string();
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

/// Heuristic check that a string starts with an executable command rather than
/// English prose.
pub fn looks_like_shell_command(raw: &str) -> bool {
    let text = raw.trim();
    if text.is_empty() || text.contains('\n') {
        // Multi-line scripts are flattened by clean_shell_command before check.
        if text.trim().is_empty() {
            return false;
        }
    }
    let first = text.split_whitespace().next().unwrap_or("");
    if first.is_empty() {
        return false;
    }
    if first.starts_with('/') || first.starts_with("./") || first.starts_with("~/") {
        return true;
    }
    if KNOWN_COMMANDS.iter().any(|c| *c == first) {
        return true;
    }
    // Env assignment prefix (e.g. FOO=bar command) or shell builtins with
    // punctuation/operators.
    if first.contains('=') && !first.starts_with('=') {
        return true;
    }
    if matches!(first, "if" | "for" | "while" | "until" | "case") {
        return true;
    }
    let lower = first.to_ascii_lowercase();
    // Reject obvious prose/openers.
    let prose = [
        "run", "check", "verify", "ensure", "use", "you", "this", "the", "open", "try", "first",
        "then", "next", "please", "restart", "install", "remove", "edit", "look", "inspect",
        "consider", "make", "see", "review", "note", "warning", "step",
    ];
    if prose.contains(&lower.as_str()) && !text.contains('=') {
        return false;
    }
    // Otherwise accept a single bare token only if it has shell-ish punctuation.
    text.contains('/')
        || text.contains('=')
        || text.contains('|')
        || text.contains('>')
        || text.contains('<')
}

impl InvestigationResponse {
    /// Return a paste-ready one-line bash fix containing only executable shell
    /// commands (never prose). Falls back to joined command solutions.
    pub fn one_line_fix(&self) -> String {
        if let Some(direct) = clean_shell_command(&self.one_line_fix) {
            if looks_like_shell_command(&direct) {
                return direct;
            }
        }
        let mut commands: Vec<String> = Vec::new();
        for solution in &self.possible_solutions {
            if let Some(cmd) = clean_shell_command(solution) {
                if looks_like_shell_command(&cmd) && !commands.iter().any(|c| c == &cmd) {
                    commands.push(cmd);
                }
            }
        }
        commands.join(" && ")
    }
}

/// An AI provider.
#[async_trait::async_trait]
pub trait AiProvider: Send + Sync {
    /// Name of the provider.
    fn name(&self) -> &str;
    /// Whether the provider is configured and reachable.
    async fn is_configured(&self) -> bool;
    /// Run an investigation and return a raw structured response.
    async fn investigate(&self, request: &InvestigationRequest) -> Result<InvestigationResponse>;
    /// Validate a provider response before it is stored as a diagnosis.
    fn validate_response(&self, response: &InvestigationResponse) -> Result<InvestigationResponse>;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn response(solutions: Vec<&str>, fix: &str) -> InvestigationResponse {
        InvestigationResponse {
            summary: String::new(),
            probable_root_cause: String::new(),
            confidence: 0.5,
            severity: "warning".into(),
            supporting_evidence: Vec::new(),
            possible_solutions: solutions.into_iter().map(str::to_string).collect(),
            required_diagnostic_info: Vec::new(),
            suggested_verification_steps: Vec::new(),
            one_line_fix: fix.into(),
        }
    }

    #[test]
    fn one_line_fix_uses_only_shell_commands() {
        let r = response(
            vec![
                "Check the service status",
                "`sudo systemctl restart nginx`",
                "then reload config",
                "journalctl -u nginx -n 20 --no-pager",
            ],
            "You should restart the service",
        );
        let fix = r.one_line_fix();
        assert_eq!(
            fix,
            "sudo systemctl restart nginx && journalctl -u nginx -n 20 --no-pager"
        );
        assert!(!fix.to_lowercase().contains("you should"));
    }

    #[test]
    fn one_line_fix_excludes_prose_from_multiline_commands() {
        let r = response(
            vec![
                "Restart the service",
                "sudo systemctl restart nginx",
                "then verify",
                "systemctl status nginx",
            ],
            "Restart the service\nsudo systemctl restart nginx\nthen verify\nsystemctl status nginx",
        );
        assert_eq!(
            r.one_line_fix(),
            "sudo systemctl restart nginx ; systemctl status nginx"
        );
    }

    #[test]
    fn one_line_fix_drops_prose_lines_around_direct_command() {
        let r = response(
            vec!["systemctl status nginx"],
            "sudo systemctl restart nginx\nThis restarts the service",
        );
        assert_eq!(r.one_line_fix(), "sudo systemctl restart nginx");
    }

    #[test]
    fn one_line_fix_prefers_valid_direct_command() {
        let r = response(
            vec!["sudo apt-get install -y smartmontools"],
            "sudo smartctl -a /dev/sda",
        );
        assert_eq!(r.one_line_fix(), "sudo smartctl -a /dev/sda");
    }
}
