//! Noise filtering for benign shell output and prompt transcripts.
//!
//! Ensures that correctly executed shell commands (exit 0), interactive prompt
//! artifacts (e.g. `❯ cd Projects/devtrace\n\n~/Projects/devtrace\n❯`), and
//! bare directory echoes never surface as incidents.

/// Return `true` if a log message / incident title is benign shell noise or a
/// prompt transcript rather than a real error or warning.
pub fn is_noise_message(message: &str) -> bool {
    let trimmed = message.trim();
    if trimmed.is_empty() {
        return true;
    }

    let lower = trimmed.to_lowercase();

    // Never treat an explicit exit-0 success as a failure.
    if lower.contains("command failed (exit 0)")
        || lower.contains("exited with status 0")
        || lower.contains("exited with code 0")
    {
        return true;
    }

    // Ignore empty "command failed" / "command not found:" stubs with no target.
    if let Some(rest) = lower.strip_prefix("command not found:") {
        if rest.trim().is_empty() {
            return true;
        }
    }
    if let Some(idx) = lower.find("command failed (exit ") {
        if let Some(colon) = lower[idx..].find("):") {
            let cmd = lower[idx + colon + 2..].trim();
            if cmd.is_empty() {
                return true;
            }
        }
    }

    // Terminal prompt glyphs (Starship, Powerlevel10k, etc.) without a real error indicator.
    let has_prompt_glyph = trimmed.contains('❯') || trimmed.contains('➜');
    if has_prompt_glyph {
        let has_real_error = lower.contains("not found")
            || lower.contains("no such file")
            || lower.contains("permission denied")
            || lower.contains("syntax error")
            || lower.contains("traceback")
            || lower.contains("panic")
            || lower.contains("segfault")
            || lower.contains("fatal:");
        if !has_real_error {
            return true;
        }
    }

    // Multiline transcript where every non-empty line is a prompt, path echo, or benign `cd`.
    let lines: Vec<&str> = trimmed
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    if !lines.is_empty() && lines.iter().all(|line| is_benign_shell_line(line)) {
        return true;
    }

    // Single Ctrl-C / Ctrl-Z interactive cancellation from zsh wrapper.
    if lower.starts_with("command failed (exit 130):")
        || lower.starts_with("command failed (exit 148):")
    {
        return true;
    }

    // Shell wrapper reporting a plain `cd <path>` that produced no error text.
    if let Some(rest) = strip_command_failed_prefix(&lower) {
        let rest = rest.trim();
        if (rest == "cd" || rest.starts_with("cd "))
            && !rest.contains("&&")
            && !rest.contains("||")
            && !rest.contains(';')
            && !lower.contains("no such file")
            && !lower.contains("permission denied")
            && !lower.contains("not a directory")
            && !lower.contains("too many arguments")
        {
            // Keep actual failing cd unless it looks like a prompt echo.
            if has_prompt_glyph {
                return true;
            }
        }
    }

    false
}

fn strip_command_failed_prefix(lower: &str) -> Option<&str> {
    let start = lower.find("command failed (exit ")?;
    let end = lower[start..].find("):")?;
    Some(&lower[start + end + 2..])
}

fn is_benign_shell_line(line: &str) -> bool {
    let t = line.trim();
    if t.is_empty() || t == "❯" || t == "➜" || t == "$" || t == "%" || t == "#" {
        return true;
    }
    if t.starts_with('❯') || t.starts_with('➜') {
        return true;
    }
    // Bare home/absolute path echo such as "~/Projects/devtrace".
    if (t == "~" || t.starts_with("~/") || t.starts_with('/')) && !t.contains(' ') {
        return true;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_prompt_cd_transcript() {
        let msg = "❯ cd Projects/devtrace\n\n~/Projects/devtrace                                                                 \n❯ ";
        assert!(is_noise_message(msg));
    }

    #[test]
    fn filters_bare_prompt_and_path() {
        assert!(is_noise_message("❯"));
        assert!(is_noise_message("~/Projects/devtrace"));
        assert!(is_noise_message("   \n\t  "));
    }

    #[test]
    fn filters_exit_zero_and_cancellations() {
        assert!(is_noise_message("command failed (exit 0): ls -la"));
        assert!(is_noise_message("process exited with status 0"));
        assert!(is_noise_message("command failed (exit 130): sleep 10"));
        assert!(is_noise_message("command failed (exit 148): vim foo"));
        assert!(is_noise_message("command not found:   "));
    }

    #[test]
    fn keeps_real_shell_and_system_errors() {
        assert!(!is_noise_message("command not found: hi"));
        assert!(!is_noise_message(
            "command failed (exit 1): ls /nonexistent"
        ));
        assert!(!is_noise_message("cd: foo: No such file or directory"));
        assert!(!is_noise_message("[UFW BLOCK] IN=wlan0 OUT= PROTO=2"));
        assert!(!is_noise_message("segfault at 0x7f3a2b ip 0x4c2a"));
    }

    #[test]
    fn keeps_prompt_line_with_real_error_text() {
        assert!(!is_noise_message("❯ foo\nzsh: command not found: foo"));
    }
}
