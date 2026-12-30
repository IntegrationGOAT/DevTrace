//! Briefing of oversized log messages before they are sent to an AI provider.
//!
//! Small logs are forwarded unchanged. Large logs are condensed to a 5–7 line
//! excerpt containing the relevant lines (errors, failures, warnings, stack
//! trace headlines, etc.), so a verbose log never reaches the model in full
//! and cannot exhaust the context window. The desktop UI mirrors this logic
//! to offer a shortened view while keeping the full original log for the user.

use std::collections::HashSet;

/// Messages above either threshold are treated as "big logs".
pub const BIG_LOG_CHARS: usize = 1200;
pub const BIG_LOG_LINES: usize = 25;

/// Condensed big logs are 5 to 7 lines long.
pub const MIN_BRIEF_LINES: usize = 5;
pub const MAX_BRIEF_LINES: usize = 7;

const BRIEF_LINE_CHARS: usize = 140;

/// Lowercase substrings that usually carry diagnostic signal.
const RELEVANT_KEYWORDS: &[&str] = &[
    "error",
    "fail",
    "fatal",
    "panic",
    "exception",
    "traceback",
    "critical",
    "warn",
    "denied",
    "refused",
    "timeout",
    "timed out",
    "unable",
    "cannot",
    "can't",
    "segfault",
    "segmentation",
    "oom",
    "out of memory",
    "killed",
    "not found",
    "no such",
    "corrupt",
    "broken",
    "invalid",
    "unavailable",
    "unresolved",
    "dependency",
    "caused by",
    "errno",
    "exit code",
    "exited",
    "crash",
    "abort",
    "assert",
    "overflow",
    "permission",
    "authentication",
    "disconnect",
    "reset by peer",
    "busy",
    "unsupported",
    "missing",
    "syntax",
    "unhandled",
    "backtrace",
    "fault",
    "i/o error",
    "read-only",
];

/// Returns true when a log message is large enough to need briefing.
pub fn is_big_log(message: &str) -> bool {
    message.chars().count() > BIG_LOG_CHARS || message.lines().count() > BIG_LOG_LINES
}

fn looks_relevant(line: &str) -> bool {
    let lower = line.to_lowercase();
    RELEVANT_KEYWORDS
        .iter()
        .any(|keyword| lower.contains(keyword))
}

fn strip_ansi(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\u{1b}' {
            if chars.peek() == Some(&'[') {
                chars.next();
                for next in chars.by_ref() {
                    if next.is_ascii_alphabetic() || next == '~' {
                        break;
                    }
                }
            }
            continue;
        }
        match ch {
            '\r' => out.push('\n'),
            '\t' => out.push(' '),
            c if c.is_control() && c != '\n' => {}
            c => out.push(c),
        }
    }
    out
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let mut out: String = text.chars().take(max_chars).collect();
    if text.chars().count() > max_chars {
        if max_chars > 1 {
            out = text.chars().take(max_chars - 1).collect();
        }
        out.push('…');
    }
    out
}

fn keyword_position(chars: &[char]) -> Option<usize> {
    let lower: Vec<char> = chars.iter().map(|c| c.to_ascii_lowercase()).collect();
    let mut best: Option<usize> = None;
    for keyword in RELEVANT_KEYWORDS {
        let needle: Vec<char> = keyword.chars().collect();
        if needle.is_empty() || needle.len() > lower.len() {
            continue;
        }
        if let Some(pos) = lower
            .windows(needle.len())
            .position(|w| w == needle.as_slice())
        {
            if best.map_or(true, |current| pos < current) {
                best = Some(pos);
            }
        }
    }
    best
}

/// Truncate a long line while trying to keep the diagnostic part visible.
fn smart_line(line: &str, max_chars: usize) -> String {
    let chars: Vec<char> = line.chars().collect();
    if chars.len() <= max_chars {
        return line.to_string();
    }
    let max_chars = max_chars.max(32);
    if let Some(pos) = keyword_position(&chars) {
        if pos < max_chars.saturating_sub(16) {
            return truncate_chars(line, max_chars);
        }
        let budget = max_chars.saturating_sub(2);
        let start = pos.saturating_sub(budget / 3);
        let end = (start + budget).min(chars.len());
        let mut out = String::new();
        if start > 0 {
            out.push('…');
        }
        out.extend(&chars[start..end]);
        if end < chars.len() {
            out.push('…');
        }
        return out;
    }
    let marker = " … ";
    let marker_chars = marker.chars().count();
    let head = (max_chars.saturating_sub(marker_chars)) / 2;
    let tail = max_chars.saturating_sub(marker_chars + head);
    let prefix: String = chars.iter().take(head).collect();
    let suffix: String = chars
        .iter()
        .skip(chars.len().saturating_sub(tail))
        .collect();
    format!("{prefix}{marker}{suffix}")
}

fn is_separator_line(line: &str) -> bool {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return true;
    }
    trimmed
        .chars()
        .all(|c| matches!(c, '-' | '=' | '_' | '*' | '#' | '~' | '+' | '|' | ' ' | '.'))
}

fn spread_indices(indices: &[usize], count: usize) -> Vec<usize> {
    if indices.len() <= count {
        return indices.to_vec();
    }
    if count <= 1 {
        return indices.first().copied().into_iter().collect();
    }
    let mut out = Vec::with_capacity(count);
    let last = indices.len() - 1;
    for slot in 0..count {
        let pos = slot * last / (count - 1);
        let idx = indices[pos];
        if out.last().copied() != Some(idx) {
            out.push(idx);
        }
    }
    out
}

/// Pick 5–7 line indices, prioritising relevant lines and filling with the
/// nearest surrounding context when fewer than five relevant lines exist.
fn choose_indices(lines: &[&str]) -> Vec<usize> {
    let line_count = lines.len();
    let mut relevant: Vec<usize> = Vec::new();
    let mut seen_relevant: HashSet<String> = HashSet::new();
    for (idx, line) in lines.iter().enumerate() {
        if looks_relevant(line) {
            let key = line.to_lowercase();
            if seen_relevant.insert(key) {
                relevant.push(idx);
            }
        }
    }

    if relevant.is_empty() {
        let all: Vec<usize> = (0..line_count).collect();
        return spread_indices(&all, MIN_BRIEF_LINES);
    }

    let mut chosen = spread_indices(&relevant, MAX_BRIEF_LINES);
    if chosen.len() >= MIN_BRIEF_LINES {
        return chosen;
    }

    let anchors = chosen.clone();
    let mut seen_text: HashSet<String> = chosen
        .iter()
        .map(|&idx| lines[idx].to_lowercase())
        .collect();
    let mut candidates: Vec<(usize, usize)> = (0..line_count)
        .filter(|idx| !chosen.contains(idx))
        .map(|idx| {
            let dist = anchors
                .iter()
                .map(|&anchor| {
                    if anchor > idx {
                        anchor - idx
                    } else {
                        idx - anchor
                    }
                })
                .min()
                .unwrap_or(usize::MAX);
            (dist, idx)
        })
        .collect();
    candidates.sort_unstable();

    // Prefer distinct context lines first, then allow repeated lines if needed.
    for &(_, idx) in &candidates {
        if chosen.len() >= MIN_BRIEF_LINES {
            break;
        }
        let key = lines[idx].to_lowercase();
        if seen_text.insert(key) {
            chosen.push(idx);
        }
    }
    for &(_, idx) in &candidates {
        if chosen.len() >= MIN_BRIEF_LINES {
            break;
        }
        if !chosen.contains(&idx) {
            chosen.push(idx);
        }
    }

    chosen.sort_unstable();
    chosen
}

/// Split a single oversized line into a 5-line excerpt around the most
/// relevant part of the line.
fn chunk_big_line(line: &str) -> Vec<String> {
    let chars: Vec<char> = line.chars().collect();
    if chars.len() <= BRIEF_LINE_CHARS {
        return vec![line.to_string()];
    }
    let target = MIN_BRIEF_LINES * BRIEF_LINE_CHARS;
    let start = if let Some(pos) = keyword_position(&chars) {
        let desired = pos.saturating_sub(target / 2);
        let max_start = chars.len().saturating_sub(target);
        desired.min(max_start)
    } else {
        0
    };
    let end = (start + target).min(chars.len());
    let mut chunks = Vec::new();
    let mut cursor = start;
    while cursor < end && chunks.len() < MAX_BRIEF_LINES {
        let chunk_end = (cursor + BRIEF_LINE_CHARS).min(end);
        let mut chunk: String = chars[cursor..chunk_end].iter().collect();
        if cursor == start && start > 0 {
            chunk.insert(0, '…');
        }
        if chunk_end == end && end < chars.len() {
            chunk.push('…');
        }
        let chunk = truncate_chars(&chunk, BRIEF_LINE_CHARS);
        if !chunk.trim().is_empty() {
            chunks.push(chunk);
        }
        cursor = chunk_end;
    }
    if chunks.is_empty() {
        chunks.push(truncate_chars(line, BRIEF_LINE_CHARS));
    }
    chunks
}

/// Condense a big log message to a 5–7 line excerpt of relevant lines.
///
/// Small messages are returned unchanged. For big messages, only the
/// condensed excerpt is returned—never the complete original log.
pub fn brief_log_message(message: &str) -> String {
    if !is_big_log(message) {
        return message.to_string();
    }

    let cleaned = strip_ansi(message);
    let total_chars = message.chars().count();
    let lines: Vec<&str> = cleaned
        .split('\n')
        .map(str::trim)
        .filter(|line| !is_separator_line(line))
        .collect();
    let total_lines = lines.len().max(1);

    let kept: Vec<String> = if lines.len() < MIN_BRIEF_LINES {
        chunk_big_line(&lines.join(" "))
    } else {
        choose_indices(&lines)
            .into_iter()
            .filter_map(|idx| lines.get(idx))
            .map(|line| smart_line(line, BRIEF_LINE_CHARS))
            .collect()
    };

    let note = format!(
        " [condensed log: {} of {} lines kept, {} chars total]",
        kept.len(),
        total_lines,
        total_chars
    );
    if kept.is_empty() {
        return format!("[condensed log: 0 of {total_lines} lines kept]");
    }
    format!("{}{}", kept.join("\n"), note)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_logs_are_unchanged() {
        let msg = "nginx: worker process exited with code 1";
        assert_eq!(brief_log_message(msg), msg);
    }

    #[test]
    fn big_logs_keep_relevant_lines_and_drop_noise() {
        let mut lines = vec!["INFO starting service".to_string()];
        for _ in 0..200 {
            lines.push("DEBUG very noisy heartbeat payload ".repeat(5));
        }
        lines.push("ERROR database connection refused: disk full".to_string());
        let big = lines.join("\n");
        let brief = brief_log_message(&big);
        let brief_lines: Vec<&str> = brief.lines().collect();
        assert!((MIN_BRIEF_LINES..=MAX_BRIEF_LINES).contains(&brief_lines.len()));
        assert!(brief.chars().count() < big.chars().count());
        assert!(brief.contains("ERROR database connection refused"));
        assert!(brief.contains("condensed log"));
        assert!(
            brief
                .lines()
                .filter(|line| line.contains("DEBUG very noisy heartbeat"))
                .count()
                <= 4
        );
        assert!(!brief.contains(&big));
    }

    #[test]
    fn giant_single_line_keeps_error_window_in_five_to_seven_lines() {
        let mut big = "INFO ".to_string();
        big.push_str(&"x".repeat(5000));
        big.push_str(" ERROR failed to mount /boot permission denied ");
        big.push_str(&"y".repeat(5000));
        let brief = brief_log_message(&big);
        let brief_lines: Vec<&str> = brief.lines().collect();
        assert!((MIN_BRIEF_LINES..=MAX_BRIEF_LINES).contains(&brief_lines.len()));
        assert!(brief.chars().count() < big.chars().count());
        assert!(brief.contains("ERROR failed to mount"));
    }

    #[test]
    fn many_relevant_lines_are_capped_at_seven_lines() {
        let big = (0..100)
            .map(|i| format!("ERROR failure number {i} on device"))
            .collect::<Vec<_>>()
            .join("\n");
        let brief = brief_log_message(&big);
        let brief_lines: Vec<&str> = brief.lines().collect();
        assert!((MIN_BRIEF_LINES..=MAX_BRIEF_LINES).contains(&brief_lines.len()));
        assert!(brief.chars().count() < big.chars().count());
    }
}
