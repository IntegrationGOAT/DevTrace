//! Stable event fingerprinting.
//!
//! Fingerprints identify a recurring error across occurrences. The hash is
//! FNV-1a (64-bit), implemented locally so fingerprints never change with
//! compiler or dependency upgrades — critical because fingerprints are
//! persisted in SQLite and compared across daemon restarts.

use devtrace_common::Event;

/// FNV-1a 64-bit offset basis.
const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
/// FNV-1a 64-bit prime.
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

fn fnv1a(data: &[u8]) -> u64 {
    let mut hash = FNV_OFFSET;
    for byte in data {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    hash
}

/// Compute a stable fingerprint for an event.
///
/// The fingerprint covers the source, normalized message, application, and
/// service, so the same error from the same source always maps to the same
/// incident group — while the same text from a different service or from the
/// kernel vs. a regular journal stays distinct.
pub fn fingerprint_event(event: &Event) -> String {
    let mut data = Vec::new();
    data.extend_from_slice(event.source.to_string().as_bytes());
    data.push(b'\x1f');
    data.extend_from_slice(event.application.as_deref().unwrap_or("").as_bytes());
    data.push(b'\x1f'); // unit separator
    data.extend_from_slice(event.service.as_deref().unwrap_or("").as_bytes());
    data.push(b'\x1f');
    data.extend_from_slice(event.normalized_message.as_bytes());

    // Two seeded passes over a length-salted input widen the effective output.
    let h1 = fnv1a(&data);
    let h2 = fnv1a(format!("{h1}:{}", data.len()).as_bytes());
    format!("{h1:016x}{h2:016x}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use devtrace_common::{Priority, Source, Uuid};

    fn event(app: Option<&str>, service: Option<&str>, msg: &str) -> Event {
        Event {
            id: Uuid::new_v4(),
            source: Source::SystemJournal,
            timestamp: Utc::now(),
            priority: Priority::Error,
            application: app.map(String::from),
            service: service.map(String::from),
            pid: None,
            original_message: msg.into(),
            normalized_message: msg.into(),
            fingerprint: String::new(),
            metadata: serde_json::json!({}),
        }
    }

    #[test]
    fn fingerprint_is_deterministic() {
        let e = event(Some("sshd"), Some("sshd.service"), "auth failure");
        assert_eq!(fingerprint_event(&e), fingerprint_event(&e));
    }

    #[test]
    fn fingerprint_ignores_timestamp_and_pid() {
        let mut a = event(Some("sshd"), Some("sshd.service"), "auth failure");
        let mut b = event(Some("sshd"), Some("sshd.service"), "auth failure");
        a.timestamp = Utc::now();
        b.timestamp = chrono::TimeZone::timestamp_opt(&Utc, 1, 0).unwrap();
        a.pid = Some(1);
        b.pid = Some(99999);
        assert_eq!(fingerprint_event(&a), fingerprint_event(&b));
    }

    #[test]
    fn fingerprint_distinguishes_services() {
        let a = event(Some("a"), Some("a.service"), "failed");
        let b = event(Some("b"), Some("b.service"), "failed");
        assert_ne!(fingerprint_event(&a), fingerprint_event(&b));
    }

    #[test]
    fn fingerprint_distinguishes_kernel_from_regular_journal() {
        let mut a = event(Some("kernel"), None, "nvme timeout");
        let mut b = event(Some("kernel"), None, "nvme timeout");
        b.source = Source::KernelJournal;
        assert_ne!(fingerprint_event(&a), fingerprint_event(&b));
        a.source = Source::KernelJournal;
        assert_eq!(fingerprint_event(&a), fingerprint_event(&b));
    }

    #[test]
    fn fingerprint_distinguishes_messages() {
        let a = event(Some("sshd"), Some("sshd.service"), "auth failure");
        let b = event(Some("sshd"), Some("sshd.service"), "auth success");
        assert_ne!(fingerprint_event(&a), fingerprint_event(&b));
    }
}
