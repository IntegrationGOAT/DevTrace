//! build.rs for devtrace-collector.
//!
//! Links against libsystemd so the journal collector can use the native
//! sd_journal API (sd-journal.h).

fn main() {
    pkg_config::probe_library("libsystemd")
        .expect("libsystemd development headers are required to build the journal collector");
    println!("cargo:rustc-link-lib=systemd");
}
