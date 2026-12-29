//! Login/boot autostart management for DevTrace.
//!
//! Controls the per-user XDG autostart entry (`~/.config/autostart/devtrace.desktop`)
//! and, when a systemd user unit is installed, the `default.target.wants` symlink
//! that enables the service. Enabling/disabling never stops the currently
//! running daemon; it only affects future logins.

use std::fs;
use std::path::{Path, PathBuf};

use devtrace_common::{DevTraceError, Result};

const DESKTOP_FILE_NAME: &str = "devtrace.desktop";
const SERVICE_UNIT_NAME: &str = "devtrace-daemon.service";

/// Current autostart state derived from the user's config directory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AutostartStatus {
    pub enabled: bool,
    pub desktop_enabled: bool,
    pub systemd_enabled: bool,
}

impl AutostartStatus {
    pub fn to_json(self) -> serde_json::Value {
        serde_json::json!({
            "enabled": self.enabled,
            "desktop_enabled": self.desktop_enabled,
            "systemd_enabled": self.systemd_enabled,
        })
    }
}

/// Read the current autostart state.
pub fn status() -> AutostartStatus {
    status_in(&config_home())
}

/// Enable or disable automatic startup at login.
pub fn set_enabled(enabled: bool) -> Result<AutostartStatus> {
    set_enabled_in(&config_home(), enabled)
}

fn config_home() -> PathBuf {
    if let Ok(v) = std::env::var("XDG_CONFIG_HOME") {
        if !v.trim().is_empty() {
            return PathBuf::from(v);
        }
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
    PathBuf::from(home).join(".config")
}

fn desktop_path(config_home: &Path) -> PathBuf {
    config_home.join("autostart").join(DESKTOP_FILE_NAME)
}

fn service_unit_path(config_home: &Path) -> PathBuf {
    config_home
        .join("systemd")
        .join("user")
        .join(SERVICE_UNIT_NAME)
}

fn wants_link_path(config_home: &Path) -> PathBuf {
    config_home
        .join("systemd")
        .join("user")
        .join("default.target.wants")
        .join(SERVICE_UNIT_NAME)
}

fn status_in(config_home: &Path) -> AutostartStatus {
    let desktop = desktop_path(config_home);
    let desktop_enabled = desktop.is_file() && desktop_entry_enabled(&desktop);
    let wants = wants_link_path(config_home);
    let systemd_enabled = fs::metadata(&wants).map(|m| m.is_file()).unwrap_or(false);
    AutostartStatus {
        enabled: desktop_enabled || systemd_enabled,
        desktop_enabled,
        systemd_enabled,
    }
}

fn set_enabled_in(config_home: &Path, enabled: bool) -> Result<AutostartStatus> {
    let wants = wants_link_path(config_home);
    let unit = service_unit_path(config_home);
    if enabled {
        if unit.is_file() {
            if let Some(parent) = wants.parent() {
                fs::create_dir_all(parent)?;
            }
            if fs::symlink_metadata(&wants).is_ok() {
                if fs::symlink_metadata(&wants)?.is_dir() {
                    return Err(DevTraceError::Io(std::io::Error::new(
                        std::io::ErrorKind::AlreadyExists,
                        format!("{} is a directory", wants.display()),
                    )));
                }
                fs::remove_file(&wants)?;
            }
            #[cfg(unix)]
            std::os::unix::fs::symlink(&unit, &wants)?;
        }
    } else if fs::symlink_metadata(&wants).is_ok() {
        if fs::symlink_metadata(&wants)?.is_dir() {
            return Err(DevTraceError::Io(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!("{} is a directory", wants.display()),
            )));
        }
        fs::remove_file(&wants)?;
    }

    let desktop = desktop_path(config_home);
    if enabled {
        let content = if desktop.is_file() {
            let existing = fs::read_to_string(&desktop)?;
            update_desktop_entry(&existing, true)
        } else {
            new_desktop_entry(&default_desktop_exec())
        };
        if let Some(parent) = desktop.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&desktop, content)?;
    } else if desktop.is_file() {
        let existing = fs::read_to_string(&desktop)?;
        fs::write(&desktop, update_desktop_entry(&existing, false))?;
    }

    Ok(status_in(config_home))
}

fn desktop_entry_enabled(path: &Path) -> bool {
    let Ok(content) = fs::read_to_string(path) else {
        return false;
    };
    let mut hidden = None;
    let mut autostart_enabled = None;
    for line in content.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let value = value.trim().to_ascii_lowercase();
        if key.eq_ignore_ascii_case("Hidden") {
            hidden = Some(value == "true" || value == "1");
        } else if key.eq_ignore_ascii_case("X-GNOME-Autostart-enabled") {
            autostart_enabled = Some(!(value == "false" || value == "0"));
        }
    }
    if hidden == Some(true) {
        return false;
    }
    if autostart_enabled == Some(false) {
        return false;
    }
    true
}

fn update_desktop_entry(existing: &str, enabled: bool) -> String {
    let hidden_value = if enabled { "false" } else { "true" };
    let gnome_value = if enabled { "true" } else { "false" };
    let mut saw_hidden = false;
    let mut saw_gnome = false;
    let mut lines: Vec<String> = existing
        .lines()
        .map(|line| {
            let trimmed = line.trim();
            if !trimmed.starts_with('#') && !trimmed.starts_with(';') {
                if let Some((key, _)) = trimmed.split_once('=') {
                    let key = key.trim();
                    if key.eq_ignore_ascii_case("Hidden") {
                        saw_hidden = true;
                        return format!("Hidden={hidden_value}");
                    }
                    if key.eq_ignore_ascii_case("X-GNOME-Autostart-enabled") {
                        saw_gnome = true;
                        return format!("X-GNOME-Autostart-enabled={gnome_value}");
                    }
                }
            }
            line.to_string()
        })
        .collect();
    if !saw_hidden {
        lines.push(format!("Hidden={hidden_value}"));
    }
    if !saw_gnome {
        lines.push(format!("X-GNOME-Autostart-enabled={gnome_value}"));
    }
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

fn new_desktop_entry(exec: &str) -> String {
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=DevTrace\n\
         GenericName=Linux Diagnostics\n\
         Comment=Monitors system events, detects errors, groups incidents, and investigates with AI\n\
         Exec={}\n\
         Hidden=false\n\
         NoDisplay=false\n\
         X-GNOME-Autostart-enabled=true\n\
         Icon=devtrace\n\
         Categories=System;Monitor;Utility;\n",
        desktop_exec_quote(exec)
    )
}

fn desktop_exec_quote(value: &str) -> String {
    let escaped = value
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('`', "\\`")
        .replace('$', "\\$");
    format!("\"{escaped}\"")
}

fn default_desktop_exec() -> String {
    if let Ok(appimage) = std::env::var("APPIMAGE") {
        let appimage = appimage.trim();
        if !appimage.is_empty() {
            return appimage.to_string();
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            for name in ["devtrace-desktop", "devtrace-desktop.py"] {
                let candidate = dir.join(name);
                if candidate.is_file() {
                    return candidate.to_string_lossy().to_string();
                }
            }
        }
        return exe.to_string_lossy().to_string();
    }
    "devtrace-daemon".to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn temp_config_home(name: &str) -> PathBuf {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "devtrace-autostart-test-{}-{name}-{n}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn enable_and_disable_creates_and_hides_desktop_entry() {
        let home = temp_config_home("desktop");
        assert!(!status_in(&home).enabled);

        let status = set_enabled_in(&home, true).unwrap();
        assert!(status.enabled && status.desktop_enabled);
        let desktop = desktop_path(&home);
        let content = fs::read_to_string(&desktop).unwrap();
        assert!(content.contains("Hidden=false"));
        assert!(content.contains("X-GNOME-Autostart-enabled=true"));
        assert!(content.contains("Exec="));

        let status = set_enabled_in(&home, false).unwrap();
        assert!(!status.enabled && !status.desktop_enabled);
        let content = fs::read_to_string(&desktop).unwrap();
        assert!(content.contains("Hidden=true"));
        assert!(content.contains("X-GNOME-Autostart-enabled=false"));

        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn toggles_systemd_wants_symlink_when_unit_exists() {
        let home = temp_config_home("systemd");
        let unit = service_unit_path(&home);
        fs::create_dir_all(unit.parent().unwrap()).unwrap();
        fs::write(&unit, "[Unit]\n").unwrap();

        let status = set_enabled_in(&home, true).unwrap();
        assert!(status.enabled && status.systemd_enabled);
        let wants = wants_link_path(&home);
        assert!(fs::symlink_metadata(&wants).is_ok());
        assert_eq!(fs::read_link(&wants).unwrap(), unit);

        let status = set_enabled_in(&home, false).unwrap();
        assert!(!status.enabled && !status.systemd_enabled);
        assert!(fs::symlink_metadata(&wants).is_err());

        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn existing_desktop_entry_is_preserved_when_toggled() {
        let home = temp_config_home("preserve");
        let desktop = desktop_path(&home);
        fs::create_dir_all(desktop.parent().unwrap()).unwrap();
        fs::write(
            &desktop,
            "[Desktop Entry]\nType=Application\nName=My DevTrace\nExec=/opt/Custom App.AppImage\nHidden=true\nX-GNOME-Autostart-enabled=false\n",
        )
        .unwrap();
        assert!(!status_in(&home).desktop_enabled);

        let status = set_enabled_in(&home, true).unwrap();
        assert!(status.desktop_enabled);
        let content = fs::read_to_string(&desktop).unwrap();
        assert!(content.contains("Exec=/opt/Custom App.AppImage"));
        assert!(content.contains("Name=My DevTrace"));
        assert!(content.contains("Hidden=false"));
        assert!(content.contains("X-GNOME-Autostart-enabled=true"));

        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn desktop_entry_with_autostart_disabled_is_off() {
        let home = temp_config_home("gnome");
        let desktop = desktop_path(&home);
        fs::create_dir_all(desktop.parent().unwrap()).unwrap();
        fs::write(
            &desktop,
            "[Desktop Entry]\nType=Application\nExec=foo\nX-GNOME-Autostart-enabled=false\n",
        )
        .unwrap();
        assert!(!status_in(&home).enabled);
        let _ = fs::remove_dir_all(&home);
    }
}
