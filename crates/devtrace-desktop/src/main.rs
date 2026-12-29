//! Launcher for the DevTrace native GTK3 desktop application.
//!
//! The UI itself lives in `main.py` next to this source (and is shipped as
//! `/usr/share/devtrace/devtrace-desktop.py` inside the AppImage). This small
//! binary locates that script and runs it with the system Python + GTK3.

use std::path::PathBuf;
use std::process::Command;

fn find_desktop_script() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("../share/devtrace/devtrace-desktop.py"));
            candidates.push(dir.join("share/devtrace/devtrace-desktop.py"));
        }
    }
    candidates.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src/main.py"));
    candidates.push(PathBuf::from("/usr/share/devtrace/devtrace-desktop.py"));
    if let Ok(appdir) = std::env::var("APPDIR") {
        candidates.push(PathBuf::from(appdir).join("usr/share/devtrace/devtrace-desktop.py"));
    }
    candidates.into_iter().find(|p| p.exists())
}

fn main() {
    let script = match find_desktop_script() {
        Some(path) => path,
        None => {
            eprintln!("DevTrace desktop UI script (devtrace-desktop.py) was not found.");
            std::process::exit(1);
        }
    };
    let status = Command::new("python3")
        .arg(&script)
        .status()
        .unwrap_or_else(|e| {
            eprintln!("Failed to launch python3 for DevTrace desktop UI: {e}");
            std::process::exit(1);
        });
    std::process::exit(status.code().unwrap_or(1));
}
