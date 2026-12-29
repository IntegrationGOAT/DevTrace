//! Message normalization for stable fingerprinting.
//!
//! Replaces volatile parts of a log message (PIDs, addresses, numbers,
//! quoted paths, hex dumps) with placeholders so the same recurring error
//! yields the same fingerprint even when the details differ per occurrence.

/// Normalize a raw log message into a canonical form.
///
/// Examples:
/// - `connection from 10.0.0.5 port 51234` → `connection from <ip> port <num>`
/// - `segfault at 0x7f3a2b ip 0x4c2a` → `segfault at <hex> ip <hex>`
/// - `failed (pid 999)` → `failed (pid <num>)`
pub fn normalize_message(message: &str) -> String {
    let mut out: String = String::with_capacity(message.len());
    let mut rest = message;

    while !rest.is_empty() {
        // Longest match wins: IP, UUID (before hex — a UUID's first group is a
        // hex run), hex, number.
        if let Some(len) = match_ipv4(rest) {
            out.push_str("<ip>");
            rest = &rest[len..];
        } else if let Some(len) = match_uuid(rest) {
            out.push_str("<uuid>");
            rest = &rest[len..];
        } else if let Some(len) = match_hex(rest) {
            out.push_str("<hex>");
            rest = &rest[len..];
        } else if let Some(len) = match_number(rest) {
            out.push_str("<num>");
            rest = &rest[len..];
        } else {
            // Copy one character.
            let ch_len = rest.chars().next().map(|c| c.len_utf8()).unwrap_or(0);
            if ch_len == 0 {
                break;
            }
            out.push_str(&rest[..ch_len]);
            rest = &rest[ch_len..];
        }
    }

    // Collapse runs of spaces produced by substitutions.
    while out.contains("  ") {
        out = out.replace("  ", " ");
    }
    out.trim().to_string()
}

/// Match an IPv4 address at the start of `s`; returns the consumed length.
fn match_ipv4(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut parts = 0;
    let mut i = 0;
    while parts < 4 {
        let start = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() && i - start < 3 {
            i += 1;
        }
        if i == start {
            return None;
        }
        parts += 1;
        if parts < 4 {
            if i + 1 < bytes.len() && bytes[i] == b'.' && bytes[i + 1].is_ascii_digit() {
                i += 1;
            } else {
                return None;
            }
        }
    }
    // Must not be followed by another digit or dot (avoid matching "1.2.3.4.5").
    if i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'.') {
        return None;
    }
    Some(i)
}

/// Match a hexadecimal literal (0x… or long hex runs) at the start of `s`.
fn match_hex(s: &str) -> Option<usize> {
    if let Some(stripped) = s.strip_prefix("0x") {
        let n = stripped
            .chars()
            .take_while(|c| c.is_ascii_hexdigit())
            .count();
        if n >= 2 {
            return Some(2 + n);
        }
        return None;
    }
    // Long hex runs without 0x (hashes, kernel addresses).
    let n = s.chars().take_while(|c| c.is_ascii_hexdigit()).count();
    if n >= 8 {
        Some(n)
    } else {
        None
    }
}

/// Match a UUID at the start of `s`.
fn match_uuid(s: &str) -> Option<usize> {
    // 8-4-4-4-12 hex groups.
    let groups = [8, 4, 4, 4, 12];
    let mut i = 0;
    for (idx, g) in groups.iter().enumerate() {
        let hex: String = s[i..].chars().take(*g).collect();
        if hex.len() != *g || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        i += *g;
        if idx < 4 {
            if !s[i..].starts_with('-') {
                return None;
            }
            i += 1;
        }
    }
    Some(i)
}

/// Match a decimal number at the start of `s`.
fn match_number(s: &str) -> Option<usize> {
    let n = s.chars().take_while(|c| c.is_ascii_digit()).count();
    if n > 0 {
        Some(n)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_numbers() {
        assert_eq!(normalize_message("retry 3 of 5"), "retry <num> of <num>");
    }

    #[test]
    fn normalizes_ips() {
        assert_eq!(
            normalize_message("connection from 10.0.0.5 port 51234"),
            "connection from <ip> port <num>"
        );
    }

    #[test]
    fn normalizes_hex_addresses() {
        assert_eq!(
            normalize_message("segfault at 0x7f3a2b004c2a"),
            "segfault at <hex>"
        );
    }

    #[test]
    fn normalizes_uuids() {
        let msg = "failed request 550e8400-e29b-41d4-a716-446655440000";
        assert_eq!(normalize_message(msg), "failed request <uuid>");
    }

    #[test]
    fn same_error_different_pids_normalizes_identically() {
        let a = normalize_message("worker pid 1231 died");
        let b = normalize_message("worker pid 9887 died");
        assert_eq!(a, b);
    }

    #[test]
    fn different_messages_stay_different() {
        let a = normalize_message("disk full");
        let b = normalize_message("disk not mounted");
        assert_ne!(a, b);
    }

    #[test]
    fn version_numbers_are_normalized() {
        assert_eq!(
            normalize_message("upgraded foo 1.2.3"),
            "upgraded foo <num>.<num>.<num>"
        );
    }
}
