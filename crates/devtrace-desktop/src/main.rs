//! DevTrace desktop application (GTK3/GTK4).
//!
//! A native desktop app that connects to the devtrace-daemon over a Unix
//! domain socket IPC. No web server, no browser, no localhost — just a
//! native GTK window talking to the background daemon.

use gtk::prelude::*;
use gtk::{Application, ApplicationWindow, Box, Orientation, ScrolledWindow};
use serde_json::Value;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;

const PROTOCOL_VERSION: u32 = 1;

fn socket_path() -> String {
    std::env::var("XDG_RUNTIME_DIR")
        .map(|d| format!("{d}/devtrace.sock"))
        .unwrap_or_else(|| {
            let uid = std::fs::read_to_string("/proc/self/loginuid")
                .ok()
                .and_then(|s| s.trim().parse::<u32>().ok())
                .unwrap_or(1000);
            format!("/run/user/{uid}/devtrace.sock")
        })
}

fn ipc_call(method: &str, params: Option<&serde_json::Value>) -> Result<Value, String> {
    let mut stream = UnixStream::connect(&socket_path())
        .map_err(|e| format!("daemon not reachable ({e})"))?;

    let payload = serde_json::to_string(&serde_json::json!({
        "version": PROTOCOL_VERSION,
        "request_id": uuid::Uuid::new_v4(),
        "method": method,
        "params": params.unwrap_or(&serde_json::Value::Null),
    }))
    .map_err(|e| e.to_string())?;

    let mut header = [0u8; 4];
    let len = payload.len() as u32;
    header[0] = (len & 0xFF) as u8;
    header[1] = ((len >> 8) & 0xFF) as u8;
    header[2] = ((len >> 16) & 0xFF) as u8;
    header[3] = ((len >> 24) & 0xFF) as u8;

    stream.write_all(&header).map_err(|e| e.to_string())?;
    stream.write_all(payload.as_bytes()).map_err(|e| e.to_string())?;

    let mut len_buf = [0u8; 4];
    stream.read_exact(&mut len_buf).map_err(|e| e.to_string())?;
    let frame_len = u32::from_le_bytes(len_buf) as usize;

    let mut body = vec![0u8; frame_len];
    stream.read_exact(&mut body).map_err(|e| e.to_string())?;

    let response: serde_json::Value = serde_json::from_slice(&body).map_err(|e| e.to_string())?;

    if response.get("success").and_then(|v| v.as_bool()).unwrap_or(false) {
        Ok(response.get("result").cloned().unwrap_or(Value::Null))
    } else {
        let msg = response
            .get("error")
            .and_then(|e| e.get("message").and_then(|v| v.as_str()))
            .unwrap_or("unknown daemon error")
            .to_string();
        Err(msg)
    }
}

fn build_window(app: &Application) {
    let window = ApplicationWindow::builder()
        .application(app)
        .title("DevTrace")
        .default_width(1100)
        .default_height(700)
        .build();

    let vbox = Box::new(Orientation::Vertical, 0);
    window.set_child(Some(&vbox));

    // Header bar
    let header = gtk::HeaderBar::new();
    header.set_title(Some("DevTrace"));
    header.set_subtitle(Some("Linux Diagnostics"));
    window.set_titlebar(Some(&header));

    // Notebook for tabs
    let notebook = gtk::Notebook::new();
    vbox.append(&notebook);

    // Overview tab
    let overview_box = Box::new(Orientation::Vertical, 10);
    overview_box.set_margin_top(20);
    overview_box.set_margin_bottom(20);
    overview_box.set_margin_start(20);
    overview_box.set_margin_end(20);

    let status_label = gtk::Label::new(Some("Connecting to daemon..."));
    status_label.set_halign(gtk::Align::Start);
    overview_box.append(&status_label);

    let incidents_label = gtk::Label::new(Some("Incidents: 0"));
    incidents_label.set_halign(gtk::Align::Start);
    overview_box.append(&incidents_label);

    let refresh_btn = gtk::Button::with_label("Refresh");
    let status_label_c = status_label.clone();
    let incidents_label_c = incidents_label.clone();
    refresh_btn.connect_clicked(move |_| {
        match ipc_call("daemon.status", None) {
            Ok(v) => {
                let online = v.get("online").and_then(|x| x.as_bool()).unwrap_or(false);
                let monitoring = v.get("monitoring").and_then(|x| x.as_bool()).unwrap_or(false);
                status_label_c.set_label(&format!(
                    "Daemon: {} | Monitoring: {}",
                    if online { "Connected" } else { "Disconnected" },
                    if monitoring { "On" } else { "Off" }
                ));
            }
            Err(e) => status_label_c.set_label(&format!("Daemon: {e}")),
        }
        match ipc_call("incidents.list", None) {
            Ok(v) => {
                let count = v.as_array().map(|a| a.len()).unwrap_or(0);
                incidents_label_c.set_label(&format!("Incidents: {count}"));
            }
            Err(_) => {}
        }
    });
    overview_box.append(&refresh_btn);

    let overview_scroll = ScrolledWindow::new();
    overview_scroll.set_child(Some(&overview_box));
    overview_scroll.set_vexpand(true);
    notebook.append_page(&overview_scroll, Some(&gtk::Label::new(Some("Overview"))));

    // Incidents tab
    let incidents_box = Box::new(Orientation::Vertical, 10);
    incidents_box.set_margin_top(20);
    incidents_box.set_margin_bottom(20);
    incidents_box.set_margin_start(20);
    incidents_box.set_margin_end(20);

    let incidents_refresh = gtk::Button::with_label("Refresh");
    incidents_box.append(&incidents_refresh);

    let incidents_list = gtk::ListBox::new();
    incidents_box.append(&incidents_list);

    let incidents_scroll = ScrolledWindow::new();
    incidents_scroll.set_child(Some(&incidents_box));
    incidents_scroll.set_vexpand(true);
    notebook.append_page(
        &incidents_scroll,
        Some(&gtk::Label::new(Some("Incidents"))),
    );

    // Logs tab
    let logs_box = Box::new(Orientation::Vertical, 10);
    logs_box.set_margin_top(20);
    logs_box.set_margin_bottom(20);
    logs_box.set_margin_start(20);
    logs_box.set_margin_end(20);

    let logs_refresh = gtk::Button::with_label("Refresh");
    logs_box.append(&logs_refresh);

    let logs_view = gtk::TextView::new();
    logs_view.set_editable(false);
    logs_view.set_cursor_visible(false);
    let logs_scroll = ScrolledWindow::new();
    logs_scroll.set_child(Some(&logs_view));
    logs_scroll.set_vexpand(true);
    logs_box.append(&logs_scroll);
    notebook.append_page(
        &logs_scroll,
        Some(&gtk::Label::new(Some("Log Explorer"))),
    );

    // AI Investigations tab
    let ai_box = Box::new(Orientation::Vertical, 10);
    ai_box.set_margin_top(20);
    ai_box.set_margin_bottom(20);
    ai_box.set_margin_start(20);
    ai_box.set_margin_end(20);

    let ai_label = gtk::Label::new(Some("Select an incident to investigate."));
    ai_label.set_halign(gtk::Align::Start);
    ai_box.append(&ai_label);

    let ai_investigate = gtk::Button::with_label("Start AI Investigation");
    ai_investigate.set_sensitive(false);
    ai_box.append(&ai_investigate);

    let ai_result = gtk::TextView::new();
    ai_result.set_editable(false);
    ai_result.set_cursor_visible(false);
    let ai_result_scroll = ScrolledWindow::new();
    ai_result_scroll.set_child(Some(&ai_result));
    ai_result_scroll.set_vexpand(true);
    ai_box.append(&ai_result_scroll);

    notebook.append_page(
        &ai_box,
        Some(&gtk::Label::new(Some("AI Investigations"))),
    );

    // Resolution History tab
    let history_box = Box::new(Orientation::Vertical, 10);
    history_box.set_margin_top(20);
    history_box.set_margin_bottom(20);
    history_box.set_margin_start(20);
    history_box.set_margin_end(20);

    let history_refresh = gtk::Button::with_label("Refresh");
    history_box.append(&history_refresh);

    let history_list = gtk::ListBox::new();
    history_box.append(&history_list);

    let history_scroll = ScrolledWindow::new();
    history_scroll.set_child(Some(&history_box));
    history_scroll.set_vexpand(true);
    notebook.append_page(
        &history_scroll,
        Some(&gtk::Label::new(Some("Resolution History"))),
    );

    window.show();

    // Initial refresh
    refresh_btn.clicked();
}

fn main() {
    let app = Application::builder()
        .application_id("io.devtrace.desktop")
        .build();

    app.connect_activate(|app| {
        build_window(app);
    });

    app.run();
}