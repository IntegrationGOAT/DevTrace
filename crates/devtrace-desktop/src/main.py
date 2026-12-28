#!/usr/bin/env python3
"""DevTrace desktop application (GTK3).

Native desktop app connecting to devtrace-daemon over a Unix domain socket IPC.
Styled to match the original DevTrace localhost web UI (#12121f / #1e1e2f /
#bb86fc dark palette, sidebar navigation, color-coded incident boxes, inline
and detail timelines, search in every view, and working AI investigation).
"""

import json
import os
import re
import socket
import struct
import sys
import threading
import uuid as uuid_mod
from datetime import datetime, timezone

import gi

gi.require_version("Gtk", "3.0")
gi.require_version("Gdk", "3.0")
gi.require_version("Gio", "2.0")
gi.require_version("Pango", "1.0")
from gi.repository import Gdk, Gio, GLib, Gtk, Pango

PROTOCOL_VERSION = 1

# Exact palette from ui/index.html (the original localhost UI)
COLORS = {
    "bg": "#12121f",
    "surface": "#1e1e2f",
    "surface_alt": "#181828",
    "text": "#e6e6ef",
    "muted": "#858599",
    "primary": "#bb86fc",
    "green": "#a3e635",
    "red": "#cf6679",
    "amber": "#eab308",
    "purple": "#7e57c2",
    "slate": "#64748b",
}

SEV_COLORS = {
    "critical": "#cf6679",
    "emergency": "#cf6679",
    "alert": "#cf6679",
    "error": "#eab308",
    "warning": "#7e57c2",
    "notice": "#7e57c2",
    "information": "#bb86fc",
    "info": "#bb86fc",
    "debug": "#64748b",
}


# ---------------------------------------------------------------------------
# IPC client
# ---------------------------------------------------------------------------


def socket_path():
    xdg = os.environ.get("XDG_RUNTIME_DIR")
    if xdg:
        return os.path.join(xdg, "devtrace.sock")
    uid = os.getuid() if hasattr(os, "getuid") else 1000
    return f"/run/user/{uid}/devtrace.sock"


def ipc_call(method, params=None, timeout=60):
    """Send a framed v1 IPC request to devtrace-daemon and unwrap result."""
    stream = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    stream.settimeout(timeout)
    try:
        stream.connect(socket_path())
    except OSError as exc:
        stream.close()
        return None, f"daemon not reachable ({exc})"

    payload = json.dumps({
        "version": PROTOCOL_VERSION,
        "request_id": str(uuid_mod.uuid4()),
        "method": method,
        "params": params if params is not None else {},
    }).encode("utf-8")

    try:
        stream.sendall(struct.pack("<I", len(payload)) + payload)

        len_buf = b""
        while len(len_buf) < 4:
            chunk = stream.recv(4 - len(len_buf))
            if not chunk:
                return None, "connection closed by daemon"
            len_buf += chunk
        frame_len = struct.unpack("<I", len_buf)[0]

        body = b""
        while len(body) < frame_len:
            chunk = stream.recv(min(65536, frame_len - len(body)))
            if not chunk:
                return None, "connection closed by daemon"
            body += chunk
    except OSError as exc:
        return None, str(exc)
    finally:
        stream.close()

    try:
        response = json.loads(body.decode("utf-8"))
    except ValueError as exc:
        return None, f"invalid daemon response: {exc}"

    if not response.get("success", False):
        err = response.get("error") or {}
        return None, err.get("message") or "unknown daemon error"

    return response.get("result"), None


# ---------------------------------------------------------------------------
# Noise filtering (mirrors crates/devtrace-engine/src/filter.rs)
# ---------------------------------------------------------------------------


def is_noise_message(message):
    if not message:
        return True
    trimmed = str(message).strip()
    if not trimmed:
        return True
    lower = trimmed.lower()

    if (
        "command failed (exit 0)" in lower
        or "exited with status 0" in lower
        or "exited with code 0" in lower
    ):
        return True

    if lower.startswith("command not found:"):
        if not lower[len("command not found:"):].strip():
            return True

    idx = lower.find("command failed (exit ")
    if idx != -1:
        colon = lower.find("):", idx)
        if colon != -1 and not lower[colon + 2:].strip():
            return True

    has_prompt = "❯" in trimmed or "➜" in trimmed
    if has_prompt:
        real_err = any(
            tok in lower
            for tok in (
                "not found",
                "no such file",
                "permission denied",
                "syntax error",
                "traceback",
                "panic",
                "segfault",
                "fatal:",
            )
        )
        if not real_err:
            return True

    lines = [ln.strip() for ln in trimmed.splitlines() if ln.strip()]
    if lines and all(_is_benign_shell_line(ln) for ln in lines):
        return True

    if lower.startswith("command failed (exit 130):") or lower.startswith(
        "command failed (exit 148):"
    ):
        return True

    return False


def _is_benign_shell_line(line):
    t = line.strip()
    if not t or t in ("❯", "➜", "$", "%", "#"):
        return True
    if t.startswith("❯") or t.startswith("➜"):
        return True
    if (t == "~" or t.startswith("~/") or t.startswith("/")) and " " not in t:
        return True
    return False


# ---------------------------------------------------------------------------
# Formatting helpers
# ---------------------------------------------------------------------------


def normalize_severity(sev):
    s = str(sev or "information").lower()
    if s in ("emergency", "alert", "critical"):
        return "critical"
    if s in ("error", "err"):
        return "error"
    if s in ("warning", "warn", "notice"):
        return "warning"
    if s == "debug":
        return "debug"
    return "information"


def parse_timestamp(ts):
    if not ts:
        return None
    try:
        s = str(ts).replace("Z", "+00:00")
        dt = datetime.fromisoformat(s)
        if dt.tzinfo is None:
            dt = dt.replace(tzinfo=timezone.utc)
        return dt.astimezone()
    except ValueError:
        return None


def format_time(ts):
    dt = parse_timestamp(ts)
    if not dt:
        return str(ts or "—")
    return dt.strftime("%Y-%m-%d %H:%M:%S")


def format_short_time(ts):
    dt = parse_timestamp(ts)
    if not dt:
        return str(ts or "—")
    return dt.strftime("%b %d, %H:%M:%S")


def format_duration(first_ts, last_ts):
    t1 = parse_timestamp(first_ts)
    t2 = parse_timestamp(last_ts)
    if not t1 or not t2:
        return ""
    secs = max(0, int((t2 - t1).total_seconds()))
    if secs == 0:
        return "instant"
    if secs < 60:
        return f"{secs}s"
    mins, rem = divmod(secs, 60)
    if mins < 60:
        return f"{mins}m {rem}s" if rem else f"{mins}m"
    hours, rem_m = divmod(mins, 60)
    if hours < 24:
        return f"{hours}h {rem_m}m" if rem_m else f"{hours}h"
    days, rem_h = divmod(hours, 24)
    return f"{days}d {rem_h}h" if rem_h else f"{days}d"


def format_delta(base_dt, event_dt):
    if not base_dt or not event_dt:
        return ""
    secs = int((event_dt - base_dt).total_seconds())
    if secs <= 0:
        return "+0s"
    if secs < 60:
        return f"+{secs}s"
    mins, rem = divmod(secs, 60)
    if mins < 60:
        return f"+{mins}m {rem}s"
    hours, rem_m = divmod(mins, 60)
    return f"+{hours}h {rem_m}m"


def escape_markup(text):
    return GLib.markup_escape_text(str(text if text is not None else ""))


def set_pointer_cursor(widget):
    def _on_realize(w):
        win = w.get_window()
        if win is not None:
            cursor = Gdk.Cursor.new_from_name(w.get_display(), "pointer")
            if cursor is not None:
                win.set_cursor(cursor)

    widget.connect("realize", _on_realize)


# ---------------------------------------------------------------------------
# Strictly valid GTK3 CSS matching ui/index.html
# ---------------------------------------------------------------------------

CSS = b"""
* {
    font-family: 'Noto Sans', 'Open Sans', 'Cantarell', 'DejaVu Sans', sans-serif;
    font-size: 13px;
    color: #e6e6ef;
}

window,
.app-root,
.main-scroll,
.main-area,
.main-stack {
    background-color: #12121f;
}

headerbar {
    background-color: #1a1a2b;
    background-image: none;
    border-bottom: 1px solid rgba(255, 255, 255, 0.09);
    box-shadow: none;
    min-height: 40px;
}

headerbar .title {
    color: #e6e6ef;
    font-weight: 700;
    font-size: 13px;
}

headerbar .subtitle {
    color: rgba(255, 255, 255, 0.50);
    font-size: 11px;
}

/* Sidebar */
.sidebar {
    background-color: #1e1e2f;
    border-right: 1px solid rgba(255, 255, 255, 0.09);
    padding: 24px 16px;
}

.brand {
    font-size: 22px;
    font-weight: 700;
    color: #bb86fc;
}

.brand-sub {
    font-size: 10px;
    font-weight: 600;
    color: rgba(255, 255, 255, 0.45);
    letter-spacing: 1px;
    margin-bottom: 18px;
}

.nav-btn {
    background-color: transparent;
    background-image: none;
    color: #e6e6ef;
    border: 1px solid transparent;
    border-radius: 8px;
    padding: 10px 14px;
    margin-top: 4px;
    font-size: 13px;
    font-weight: 500;
    box-shadow: none;
}

.nav-btn:hover {
    background-color: rgba(187, 134, 252, 0.10);
    border-color: rgba(187, 134, 252, 0.25);
}

.nav-btn.active {
    background-color: rgba(187, 134, 252, 0.16);
    border-color: #bb86fc;
    color: #ffffff;
    font-weight: 600;
}

.nav-btn label {
    color: inherit;
}

.sidebar-footer {
    font-size: 11px;
    color: rgba(255, 255, 255, 0.40);
    padding-top: 12px;
    border-top: 1px solid rgba(255, 255, 255, 0.07);
}

/* Headings */
.page-title {
    font-size: 23px;
    font-weight: 700;
    color: #e6e6ef;
}

.page-subtitle {
    font-size: 12px;
    color: rgba(255, 255, 255, 0.48);
    margin-bottom: 14px;
}

.section-heading {
    font-size: 15px;
    font-weight: 600;
    color: #e6e6ef;
}

.block-label {
    font-size: 10px;
    font-weight: 700;
    color: rgba(255, 255, 255, 0.50);
    letter-spacing: 1px;
}

.muted-text {
    font-size: 12px;
    color: rgba(255, 255, 255, 0.50);
}

.meta-text {
    font-size: 11px;
    color: rgba(255, 255, 255, 0.55);
}

.body-text {
    font-size: 13px;
    color: #e6e6ef;
}

.mono-text {
    font-family: 'JetBrainsMono Nerd Font', 'JetBrains Mono', 'DejaVu Sans Mono', monospace;
    font-size: 12px;
    color: #e6e6ef;
}

/* Status pill */
.statusbar {
    background-color: #1e1e2f;
    border: 1px solid rgba(255, 255, 255, 0.10);
    border-radius: 999px;
    padding: 7px 14px;
}

.statusbar.online {
    border-color: rgba(163, 230, 53, 0.45);
    background-color: rgba(163, 230, 53, 0.08);
}

.statusbar.offline {
    border-color: rgba(207, 102, 121, 0.45);
    background-color: rgba(207, 102, 121, 0.08);
}

.dot-online {
    color: #a3e635;
    font-size: 11px;
}

.dot-offline {
    color: #cf6679;
    font-size: 11px;
}

/* Panels */
.panel {
    background-color: #1e1e2f;
    border: 1px solid rgba(255, 255, 255, 0.09);
    border-radius: 12px;
    padding: 18px 20px;
}

.log-panel {
    background-color: #1e1e2f;
    border: 1px solid rgba(255, 255, 255, 0.09);
    border-radius: 12px;
    padding: 8px;
}

.empty-box {
    background-color: rgba(30, 30, 47, 0.55);
    border: 1px dashed rgba(255, 255, 255, 0.16);
    border-radius: 10px;
    padding: 28px 18px;
    color: rgba(255, 255, 255, 0.50);
    font-size: 13px;
}

.error-note {
    background-color: rgba(207, 102, 121, 0.14);
    border: 1px solid rgba(207, 102, 121, 0.48);
    border-radius: 8px;
    padding: 12px 16px;
    color: #f4bcc6;
    font-size: 12px;
}

/* Stat cards */
.stat-card {
    background-color: #1e1e2f;
    border: 1px solid rgba(255, 255, 255, 0.09);
    border-radius: 10px;
    padding: 16px 18px;
}

.stat-card.critical {
    border-left: 4px solid #cf6679;
    background-color: rgba(207, 102, 121, 0.08);
    border-color: rgba(207, 102, 121, 0.30);
    border-left-color: #cf6679;
}

.stat-card.error {
    border-left: 4px solid #eab308;
    background-color: rgba(234, 179, 8, 0.07);
    border-color: rgba(234, 179, 8, 0.28);
    border-left-color: #eab308;
}

.stat-card.warning {
    border-left: 4px solid #7e57c2;
    background-color: rgba(126, 87, 194, 0.09);
    border-color: rgba(126, 87, 194, 0.32);
    border-left-color: #7e57c2;
}

.stat-card.info {
    border-left: 4px solid #bb86fc;
    background-color: rgba(187, 134, 252, 0.08);
    border-color: rgba(187, 134, 252, 0.30);
    border-left-color: #bb86fc;
}

.stat-label {
    font-size: 10px;
    font-weight: 700;
    color: rgba(255, 255, 255, 0.50);
    letter-spacing: 1px;
}

.stat-value {
    font-size: 26px;
    font-weight: 700;
    color: #e6e6ef;
}

.stat-value.on {
    color: #a3e635;
}

.stat-value.off {
    color: #cf6679;
}

/* Buttons */
.btn-primary {
    background-color: #bb86fc;
    background-image: none;
    color: #16121f;
    border: 1px solid #bb86fc;
    border-radius: 8px;
    padding: 8px 18px;
    font-weight: 700;
    font-size: 13px;
    box-shadow: none;
}

.btn-primary:hover {
    background-color: #caa0ff;
    border-color: #caa0ff;
}

.btn-primary:disabled {
    opacity: 0.45;
}

.btn-primary label {
    color: #16121f;
    font-weight: 700;
}

.btn-ghost {
    background-color: #1e1e2f;
    background-image: none;
    color: #e6e6ef;
    border: 1px solid rgba(255, 255, 255, 0.14);
    border-radius: 8px;
    padding: 7px 14px;
    font-size: 12px;
    font-weight: 600;
    box-shadow: none;
}

.btn-ghost:hover {
    background-color: rgba(187, 134, 252, 0.14);
    border-color: #bb86fc;
    color: #bb86fc;
}

.btn-ghost label {
    color: inherit;
}

.btn-small {
    background-color: rgba(255, 255, 255, 0.06);
    background-image: none;
    color: #e6e6ef;
    border: 1px solid rgba(255, 255, 255, 0.14);
    border-radius: 6px;
    padding: 4px 10px;
    font-size: 11px;
    font-weight: 600;
    box-shadow: none;
    min-height: 24px;
}

.btn-small:hover {
    background-color: rgba(187, 134, 252, 0.18);
    border-color: #bb86fc;
}

.btn-small label {
    color: inherit;
}

.refresh-btn {
    background-color: #1e1e2f;
    background-image: none;
    color: #e6e6ef;
    border: 1px solid rgba(255, 255, 255, 0.14);
    border-radius: 6px;
    padding: 4px 10px;
    min-width: 30px;
    min-height: 28px;
    font-size: 13px;
    font-weight: 700;
    box-shadow: none;
}

.refresh-btn:hover {
    background-color: rgba(187, 134, 252, 0.14);
    border-color: #bb86fc;
    color: #bb86fc;
}

.copy-btn {
    background-color: #bb86fc;
    background-image: none;
    color: #16121f;
    border: none;
    border-radius: 6px;
    padding: 4px 12px;
    font-size: 11px;
    font-weight: 700;
    box-shadow: none;
}

.copy-btn:hover {
    background-color: #caa0ff;
}

.copy-btn.copied {
    background-color: #a3e635;
}

.copy-btn label {
    color: #16121f;
    font-weight: 700;
}

/* Inputs and ComboBoxes */
entry {
    background-color: #181828;
    background-image: none;
    color: #e6e6ef;
    border: 1px solid rgba(255, 255, 255, 0.14);
    border-radius: 8px;
    padding: 7px 12px;
    font-size: 13px;
    caret-color: #bb86fc;
    box-shadow: none;
}

entry:focus {
    border-color: #bb86fc;
}

combobox button.combo {
    background-color: #181828;
    background-image: none;
    color: #e6e6ef;
    border: 1px solid rgba(255, 255, 255, 0.14);
    border-radius: 8px;
    padding: 6px 10px;
    box-shadow: none;
}

combobox button.combo:hover {
    border-color: #bb86fc;
}

combobox cellview {
    color: #e6e6ef;
}

menu,
.popup {
    background-color: #1e1e2f;
    border: 1px solid rgba(255, 255, 255, 0.14);
}

menuitem {
    color: #e6e6ef;
    padding: 6px 10px;
}

menuitem:hover {
    background-color: rgba(187, 134, 252, 0.22);
}

/* Color-coded incident boxes */
.incident-card {
    background-color: #1e1e2f;
    border: 1px solid rgba(255, 255, 255, 0.12);
    border-left-width: 5px;
    border-left-style: solid;
    border-radius: 10px;
    padding: 14px 16px;
}

.incident-card.critical {
    background-color: rgba(207, 102, 121, 0.13);
    border-color: rgba(207, 102, 121, 0.45);
    border-left-color: #cf6679;
}

.incident-card.error {
    background-color: rgba(234, 179, 8, 0.10);
    border-color: rgba(234, 179, 8, 0.42);
    border-left-color: #eab308;
}

.incident-card.warning {
    background-color: rgba(126, 87, 194, 0.13);
    border-color: rgba(126, 87, 194, 0.48);
    border-left-color: #7e57c2;
}

.incident-card.information {
    background-color: rgba(187, 134, 252, 0.10);
    border-color: rgba(187, 134, 252, 0.40);
    border-left-color: #bb86fc;
}

.incident-card.debug {
    background-color: rgba(100, 116, 139, 0.12);
    border-color: rgba(100, 116, 139, 0.40);
    border-left-color: #64748b;
}

.incident-card.selected {
    border-color: #bb86fc;
    border-width: 2px;
    border-left-width: 6px;
}

.incident-card.compact {
    padding: 10px 12px;
}

.incident-title {
    font-size: 13px;
    font-weight: 600;
    color: #f0f0f8;
}

.timeline-pill {
    background-color: rgba(18, 18, 31, 0.65);
    border: 1px solid rgba(255, 255, 255, 0.08);
    border-radius: 6px;
    padding: 5px 10px;
}

/* Timeline view */
.timeline-panel {
    background-color: rgba(18, 18, 31, 0.72);
    border: 1px solid rgba(255, 255, 255, 0.09);
    border-radius: 8px;
    padding: 12px 14px;
    margin-top: 8px;
}

.timeline-rail {
    background-color: rgba(255, 255, 255, 0.14);
    min-width: 2px;
}

.timeline-rail.critical { background-color: #cf6679; }
.timeline-rail.error { background-color: #eab308; }
.timeline-rail.warning { background-color: #7e57c2; }
.timeline-rail.information { background-color: #bb86fc; }
.timeline-rail.ai { background-color: #a3e635; }

.timeline-dot {
    font-size: 11px;
    font-weight: 700;
}

.timeline-dot.critical { color: #cf6679; }
.timeline-dot.error { color: #eab308; }
.timeline-dot.warning { color: #7e57c2; }
.timeline-dot.information { color: #bb86fc; }
.timeline-dot.ai { color: #a3e635; }

.timeline-entry {
    background-color: rgba(30, 30, 47, 0.65);
    border: 1px solid rgba(255, 255, 255, 0.06);
    border-radius: 6px;
    padding: 7px 10px;
}

.timeline-entry.ai {
    background-color: rgba(163, 230, 53, 0.08);
    border-color: rgba(163, 230, 53, 0.30);
}

/* Severity & status badges */
.badge {
    border-radius: 4px;
    padding: 2px 8px;
    font-size: 10px;
    font-weight: 700;
}

.badge.critical {
    background-color: #cf6679;
    color: #ffffff;
}

.badge.error {
    background-color: #eab308;
    color: #16121f;
}

.badge.warning {
    background-color: #7e57c2;
    color: #ffffff;
}

.badge.information {
    background-color: #bb86fc;
    color: #16121f;
}

.badge.debug {
    background-color: #475569;
    color: #f1f5f9;
}

.badge.ai {
    background-color: #a3e635;
    color: #16121f;
}

.badge.status {
    background-color: rgba(255, 255, 255, 0.08);
    color: rgba(255, 255, 255, 0.80);
    border: 1px solid rgba(255, 255, 255, 0.14);
}

/* Confidence bar */
progressbar trough {
    background-color: #12121f;
    border-radius: 4px;
    min-height: 8px;
    border: none;
}

progressbar progress {
    background-color: #a3e635;
    background-image: none;
    border-radius: 4px;
    min-height: 8px;
    border: none;
}

/* One-line fix box */
.oneline-fix {
    background-color: rgba(187, 134, 252, 0.09);
    border: 1px solid rgba(187, 134, 252, 0.36);
    border-radius: 10px;
    padding: 14px 16px;
}

.oneline-title {
    font-size: 10px;
    font-weight: 700;
    color: #bb86fc;
    letter-spacing: 1px;
}

.fix-code {
    font-family: 'JetBrainsMono Nerd Font', 'JetBrains Mono', 'DejaVu Sans Mono', monospace;
    font-size: 12px;
    color: #e6e6ef;
}

/* Logs */
.log-row {
    padding: 6px 10px;
    border-bottom: 1px solid rgba(255, 255, 255, 0.05);
}

.log-time {
    font-family: 'JetBrainsMono Nerd Font', 'JetBrains Mono', 'DejaVu Sans Mono', monospace;
    font-size: 11px;
    color: rgba(255, 255, 255, 0.45);
}

.log-sev {
    font-family: 'JetBrainsMono Nerd Font', 'JetBrains Mono', 'DejaVu Sans Mono', monospace;
    font-size: 11px;
    font-weight: 700;
}

.log-sev.critical { color: #cf6679; }
.log-sev.error { color: #eab308; }
.log-sev.warning { color: #b39ddb; }
.log-sev.information { color: #bb86fc; }
.log-sev.debug { color: #94a3b8; }

.log-msg {
    font-family: 'JetBrainsMono Nerd Font', 'JetBrains Mono', 'DejaVu Sans Mono', monospace;
    font-size: 12px;
    color: #e6e6ef;
}

/* Resolution history cards */
.history-card {
    background-color: #1e1e2f;
    border: 1px solid rgba(255, 255, 255, 0.12);
    border-left-width: 5px;
    border-left-style: solid;
    border-radius: 10px;
    padding: 14px 16px;
}

.history-card.critical { border-left-color: #cf6679; background-color: rgba(207, 102, 121, 0.09); border-color: rgba(207, 102, 121, 0.35); border-left-color: #cf6679; }
.history-card.error { border-left-color: #eab308; background-color: rgba(234, 179, 8, 0.07); border-color: rgba(234, 179, 8, 0.32); border-left-color: #eab308; }
.history-card.warning { border-left-color: #7e57c2; background-color: rgba(126, 87, 194, 0.09); border-color: rgba(126, 87, 194, 0.36); border-left-color: #7e57c2; }
.history-card.information { border-left-color: #bb86fc; background-color: rgba(187, 134, 252, 0.07); border-color: rgba(187, 134, 252, 0.32); border-left-color: #bb86fc; }
.history-card.debug { border-left-color: #64748b; }

/* Scrollbars */
scrollbar {
    background-color: transparent;
}

scrollbar slider {
    background-color: rgba(255, 255, 255, 0.16);
    border-radius: 999px;
    min-width: 6px;
    min-height: 6px;
}

scrollbar slider:hover {
    background-color: rgba(187, 134, 252, 0.55);
}

/* TextView */
textview,
textview text {
    background-color: #181828;
    color: #e6e6ef;
    font-family: 'JetBrainsMono Nerd Font', 'JetBrains Mono', 'DejaVu Sans Mono', monospace;
    font-size: 12px;
}
"""


def load_css():
    settings = Gtk.Settings.get_default()
    if settings is not None:
        settings.set_property("gtk-application-prefer-dark-theme", True)

    provider = Gtk.CssProvider()
    errors = []

    def _on_error(_provider, section, error):
        errors.append(
            f"line {section.get_start_line() + 1}: {error.message}"
        )

    provider.connect("parsing-error", _on_error)
    provider.load_from_data(CSS)

    screen = Gdk.Screen.get_default()
    if screen is not None:
        Gtk.StyleContext.add_provider_for_screen(
            screen, provider, Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION
        )
    return errors


# ---------------------------------------------------------------------------
# Main Window
# ---------------------------------------------------------------------------


class DevTraceWindow(Gtk.ApplicationWindow):
    NAV_ITEMS = [
        ("overview", "Overview"),
        ("incidents", "Incidents"),
        ("logs", "Log Explorer"),
        ("ai", "AI Investigation"),
        ("history", "Resolution History"),
    ]

    def __init__(self, app):
        super().__init__(application=app, title="DevTrace — Linux Diagnostics")
        self.set_default_size(1280, 820)
        self.set_position(Gtk.WindowPosition.CENTER)

        # State
        self.incidents = []
        self.selected_incident_id = None
        self.session_history = []
        self.server_history = []
        self.history_items = []
        self.incident_details_cache = {}
        self.expanded_timelines = set()
        self.nav_buttons = {}
        self.current_section = "overview"
        self.one_line_fix_text = ""
        self._combo_updating = False
        self._logs_loaded = False
        self._investigating = False

        # Dark titlebar matching localhost UI
        header = Gtk.HeaderBar()
        header.set_title("DevTrace")
        header.set_subtitle("Linux Diagnostics")
        header.set_show_close_button(True)
        self.set_titlebar(header)

        # Root layout: Sidebar + Main Area (matches ui/index.html)
        root = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=0)
        root.get_style_context().add_class("app-root")
        self.add(root)

        sidebar = self._build_sidebar()
        root.pack_start(sidebar, False, False, 0)

        self.stack = Gtk.Stack()
        self.stack.set_transition_type(Gtk.StackTransitionType.CROSSFADE)
        self.stack.set_transition_duration(120)
        self.stack.get_style_context().add_class("main-stack")

        self.stack.add_named(self._wrap_scroll(self._build_overview_page()), "overview")
        self.stack.add_named(self._wrap_scroll(self._build_incidents_page()), "incidents")
        self.stack.add_named(self._wrap_scroll(self._build_logs_page()), "logs")
        self.stack.add_named(self._wrap_scroll(self._build_ai_page()), "ai")
        self.stack.add_named(self._wrap_scroll(self._build_history_page()), "history")

        root.pack_start(self.stack, True, True, 0)

        self.show_all()
        self._switch_section("overview")

        # Initial load + periodic overview refresh (every 10s, like app.js)
        GLib.timeout_add(80, self._initial_load)
        GLib.timeout_add_seconds(10, self._periodic_refresh)

    def _wrap_scroll(self, child):
        scroll = Gtk.ScrolledWindow()
        scroll.set_policy(Gtk.PolicyType.NEVER, Gtk.PolicyType.AUTOMATIC)
        scroll.get_style_context().add_class("main-scroll")
        child.get_style_context().add_class("main-area")
        scroll.add(child)
        return scroll

    # ------------------------------------------------------------------
    # Sidebar
    # ------------------------------------------------------------------

    def _build_sidebar(self):
        side = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=2)
        side.set_size_request(230, -1)
        side.get_style_context().add_class("sidebar")

        brand = Gtk.Label(label="DevTrace")
        brand.set_halign(Gtk.Align.START)
        brand.get_style_context().add_class("brand")
        side.pack_start(brand, False, False, 0)

        sub = Gtk.Label(label="LINUX DIAGNOSTICS")
        sub.set_halign(Gtk.Align.START)
        sub.get_style_context().add_class("brand-sub")
        side.pack_start(sub, False, False, 0)

        for key, label in self.NAV_ITEMS:
            btn = Gtk.Button()
            btn.set_relief(Gtk.ReliefStyle.NONE)
            btn.get_style_context().add_class("nav-btn")
            lbl = Gtk.Label(label=label)
            lbl.set_halign(Gtk.Align.START)
            lbl.set_xalign(0.0)
            btn.add(lbl)
            btn.connect("clicked", lambda _b, k=key: self._switch_section(k))
            set_pointer_cursor(btn)
            side.pack_start(btn, False, False, 0)
            self.nav_buttons[key] = btn

        spacer = Gtk.Box()
        side.pack_start(spacer, True, True, 0)

        footer = Gtk.Label(label="Native GTK3 · IPC v1")
        footer.set_halign(Gtk.Align.START)
        footer.get_style_context().add_class("sidebar-footer")
        side.pack_end(footer, False, False, 0)

        return side

    def _switch_section(self, key):
        self.current_section = key
        for k, btn in self.nav_buttons.items():
            ctx = btn.get_style_context()
            if k == key:
                ctx.add_class("active")
            else:
                ctx.remove_class("active")
        self.stack.set_visible_child_name(key)

        if key == "logs" and not self._logs_loaded:
            self._logs_loaded = True
            self.load_logs()
        elif key == "ai":
            self._refresh_ai_picker()
            self._render_ai_selected()
        elif key == "history":
            self.load_history()

    # ------------------------------------------------------------------
    # Shared UI helpers
    # ------------------------------------------------------------------

    def _make_page_header(self, title_text, subtitle_text, on_refresh=None, refresh_tip="Refresh"):
        wrap = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=4)

        row = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=10)
        title = Gtk.Label(label=title_text)
        title.set_halign(Gtk.Align.START)
        title.get_style_context().add_class("page-title")
        row.pack_start(title, False, False, 0)

        if on_refresh is not None:
            btn = Gtk.Button(label="↻")
            btn.set_tooltip_text(refresh_tip)
            btn.get_style_context().add_class("refresh-btn")
            btn.connect("clicked", lambda _b: on_refresh())
            set_pointer_cursor(btn)
            row.pack_start(btn, False, False, 0)

        wrap.pack_start(row, False, False, 0)

        sub = Gtk.Label(label=subtitle_text)
        sub.set_halign(Gtk.Align.START)
        sub.set_line_wrap(True)
        sub.set_xalign(0.0)
        sub.get_style_context().add_class("page-subtitle")
        wrap.pack_start(sub, False, False, 0)
        return wrap

    def _make_page_container(self):
        box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=14)
        box.set_margin_top(26)
        box.set_margin_bottom(28)
        box.set_margin_start(30)
        box.set_margin_end(30)
        return box

    def _make_badge(self, text, css_class):
        lbl = Gtk.Label(label=str(text).upper())
        lbl.set_valign(Gtk.Align.CENTER)
        ctx = lbl.get_style_context()
        ctx.add_class("badge")
        ctx.add_class(css_class)
        return lbl

    def _make_empty(self, text):
        lbl = Gtk.Label(label=text)
        lbl.set_line_wrap(True)
        lbl.set_justify(Gtk.Justification.CENTER)
        lbl.get_style_context().add_class("empty-box")
        lbl.show_all()
        return lbl

    def _make_error_note(self, text):
        lbl = Gtk.Label(label=text)
        lbl.set_halign(Gtk.Align.FILL)
        lbl.set_xalign(0.0)
        lbl.set_line_wrap(True)
        lbl.get_style_context().add_class("error-note")
        lbl.show_all()
        return lbl

    def _clear_box(self, container):
        for child in container.get_children():
            container.remove(child)

    def _make_search_bar(self, placeholder, on_search, on_clear=None, extra_widget=None):
        bar = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)
        entry = Gtk.Entry()
        entry.set_placeholder_text(placeholder)
        entry.set_hexpand(True)
        entry.connect("activate", lambda _e: on_search())
        bar.pack_start(entry, True, True, 0)

        if extra_widget is not None:
            bar.pack_start(extra_widget, False, False, 0)

        search_btn = Gtk.Button(label="Search")
        search_btn.get_style_context().add_class("btn-primary")
        search_btn.connect("clicked", lambda _b: on_search())
        set_pointer_cursor(search_btn)
        bar.pack_start(search_btn, False, False, 0)

        if on_clear is not None:
            clear_btn = Gtk.Button(label="Clear")
            clear_btn.get_style_context().add_class("btn-ghost")
            clear_btn.connect("clicked", lambda _b: on_clear())
            set_pointer_cursor(clear_btn)
            bar.pack_start(clear_btn, False, False, 0)

        return bar, entry

    # ------------------------------------------------------------------
    # Overview page
    # ------------------------------------------------------------------

    def _build_overview_page(self):
        page = self._make_page_container()
        page.pack_start(
            self._make_page_header(
                "Overview",
                "Daemon and monitoring status, served live from devtrace-daemon.",
                on_refresh=lambda: (self.refresh_overview(), self.load_incidents()),
                refresh_tip="Refresh overview",
            ),
            False,
            False,
            0,
        )

        # Statusbar pill
        status_row = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=0)
        self.statusbar = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)
        self.statusbar.get_style_context().add_class("statusbar")
        self.status_dot = Gtk.Label(label="●")
        self.status_dot.get_style_context().add_class("dot-offline")
        self.status_text = Gtk.Label(label="Checking daemon…")
        self.status_text.get_style_context().add_class("meta-text")
        self.statusbar.pack_start(self.status_dot, False, False, 0)
        self.statusbar.pack_start(self.status_text, False, False, 0)
        status_row.pack_start(self.statusbar, False, False, 0)
        page.pack_start(status_row, False, False, 0)

        # 4 stat cards (Critical / Errors / Warnings / Monitoring)
        stats = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=12)
        stats.set_homogeneous(True)
        self.stat_values = {}
        for key, label, cls in [
            ("critical", "CRITICAL", "critical"),
            ("error", "ERRORS", "error"),
            ("warning", "WARNINGS", "warning"),
            ("monitoring", "MONITORING", "info"),
        ]:
            card = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=6)
            card.get_style_context().add_class("stat-card")
            card.get_style_context().add_class(cls)

            lbl = Gtk.Label(label=label)
            lbl.set_halign(Gtk.Align.START)
            lbl.get_style_context().add_class("stat-label")

            val = Gtk.Label(label="—")
            val.set_halign(Gtk.Align.START)
            val.get_style_context().add_class("stat-value")

            card.pack_start(lbl, False, False, 0)
            card.pack_start(val, False, False, 0)
            stats.pack_start(card, True, True, 0)
            self.stat_values[key] = val
        page.pack_start(stats, False, False, 0)

        # Environment panel
        env_panel = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=10)
        env_panel.get_style_context().add_class("panel")
        env_hdr = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)
        env_title = Gtk.Label(label="Environment")
        env_title.set_halign(Gtk.Align.START)
        env_title.get_style_context().add_class("section-heading")
        env_refresh = Gtk.Button(label="↻")
        env_refresh.set_tooltip_text("Refresh environment")
        env_refresh.get_style_context().add_class("refresh-btn")
        env_refresh.connect("clicked", lambda _b: self.refresh_overview())
        set_pointer_cursor(env_refresh)
        env_hdr.pack_start(env_title, True, True, 0)
        env_hdr.pack_end(env_refresh, False, False, 0)
        env_panel.pack_start(env_hdr, False, False, 0)

        self.env_label = Gtk.Label(label="Loading…")
        self.env_label.set_halign(Gtk.Align.START)
        self.env_label.set_xalign(0.0)
        self.env_label.set_line_wrap(True)
        self.env_label.get_style_context().add_class("muted-text")
        env_panel.pack_start(self.env_label, False, False, 0)
        page.pack_start(env_panel, False, False, 0)

        # Recent incidents panel (color-coded)
        recent_panel = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=10)
        recent_panel.get_style_context().add_class("panel")
        rec_hdr = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)
        rec_title = Gtk.Label(label="Recent Incidents")
        rec_title.set_halign(Gtk.Align.START)
        rec_title.get_style_context().add_class("section-heading")
        view_all = Gtk.Button(label="View all →")
        view_all.get_style_context().add_class("btn-small")
        view_all.connect("clicked", lambda _b: self._switch_section("incidents"))
        set_pointer_cursor(view_all)
        rec_hdr.pack_start(rec_title, True, True, 0)
        rec_hdr.pack_end(view_all, False, False, 0)
        recent_panel.pack_start(rec_hdr, False, False, 0)

        self.recent_box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8)
        recent_panel.pack_start(self.recent_box, False, False, 0)
        page.pack_start(recent_panel, False, False, 0)

        return page

    # ------------------------------------------------------------------
    # Incidents page (color-coded boxes + search button + timelines)
    # ------------------------------------------------------------------

    def _build_incidents_page(self):
        page = self._make_page_container()
        page.pack_start(
            self._make_page_header(
                "Incidents",
                "Errors and warnings grouped by fingerprint. Color-coded by severity. Click Investigate or expand Timeline on any incident.",
                on_refresh=self.load_incidents,
                refresh_tip="Refresh incidents",
            ),
            False,
            False,
            0,
        )

        self.inc_severity_combo = Gtk.ComboBoxText()
        for val, text in [
            ("all", "All severities"),
            ("critical", "Critical"),
            ("error", "Error"),
            ("warning", "Warning"),
            ("information", "Information"),
        ]:
            self.inc_severity_combo.append(val, text)
        self.inc_severity_combo.set_active(0)
        self.inc_severity_combo.connect("changed", lambda _c: self.render_incidents())

        search_bar, self.inc_search = self._make_search_bar(
            "Search title, application, service…",
            on_search=self.render_incidents,
            on_clear=self._clear_incident_search,
            extra_widget=self.inc_severity_combo,
        )
        self.inc_search.connect("changed", lambda _e: self.render_incidents())
        page.pack_start(search_bar, False, False, 0)

        # Summary count line
        self.inc_count_label = Gtk.Label(label="")
        self.inc_count_label.set_halign(Gtk.Align.START)
        self.inc_count_label.get_style_context().add_class("meta-text")
        page.pack_start(self.inc_count_label, False, False, 0)

        self.incident_list_box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=10)
        page.pack_start(self.incident_list_box, False, False, 0)
        return page

    def _clear_incident_search(self):
        self.inc_search.set_text("")
        self.inc_severity_combo.set_active(0)
        self.render_incidents()

    # ------------------------------------------------------------------
    # Log Explorer page
    # ------------------------------------------------------------------

    def _build_logs_page(self):
        page = self._make_page_container()
        page.pack_start(
            self._make_page_header(
                "Log Explorer",
                "Search collected system events directly from devtrace-daemon's database.",
                on_refresh=self.load_logs,
                refresh_tip="Refresh logs",
            ),
            False,
            False,
            0,
        )

        search_bar, self.log_search = self._make_search_bar(
            "Search log messages…",
            on_search=self.load_logs,
            on_clear=lambda: (self.log_search.set_text(""), self.load_logs()),
        )
        page.pack_start(search_bar, False, False, 0)

        self.log_count_label = Gtk.Label(label="")
        self.log_count_label.set_halign(Gtk.Align.START)
        self.log_count_label.get_style_context().add_class("meta-text")
        page.pack_start(self.log_count_label, False, False, 0)

        panel = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=0)
        panel.get_style_context().add_class("log-panel")
        self.log_list_box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=0)
        panel.pack_start(self.log_list_box, False, False, 0)
        page.pack_start(panel, False, False, 0)
        return page

    # ------------------------------------------------------------------
    # AI Investigation page (search + working selection + timeline + fix)
    # ------------------------------------------------------------------

    def _build_ai_page(self):
        page = self._make_page_container()
        page.pack_start(
            self._make_page_header(
                "AI Investigation",
                "Pick any incident below and send redacted context to Groq. API keys, tokens, and emails never leave your machine.",
            ),
            False,
            False,
            0,
        )

        self.ai_error_box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=0)
        page.pack_start(self.ai_error_box, False, False, 0)

        # Problem selector panel with Search button + ComboBox + clickable list
        picker_panel = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=10)
        picker_panel.get_style_context().add_class("panel")

        picker_hdr = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)
        picker_title = Gtk.Label(label="Choose an incident to investigate")
        picker_title.set_halign(Gtk.Align.START)
        picker_title.get_style_context().add_class("section-heading")
        picker_hdr.pack_start(picker_title, True, True, 0)
        picker_panel.pack_start(picker_hdr, False, False, 0)

        search_bar, self.ai_search = self._make_search_bar(
            "Search incidents to investigate…",
            on_search=self._refresh_ai_picker,
            on_clear=lambda: (self.ai_search.set_text(""), self._refresh_ai_picker()),
        )
        self.ai_search.connect("changed", lambda _e: self._refresh_ai_picker())
        picker_panel.pack_start(search_bar, False, False, 0)

        combo_row = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=10)
        combo_lbl = Gtk.Label(label="Dropdown:")
        combo_lbl.get_style_context().add_class("meta-text")
        self.ai_combo = Gtk.ComboBoxText()
        self.ai_combo.set_hexpand(True)
        self.ai_combo.connect("changed", self._on_ai_combo_changed)
        combo_row.pack_start(combo_lbl, False, False, 0)
        combo_row.pack_start(self.ai_combo, True, True, 0)
        picker_panel.pack_start(combo_row, False, False, 0)

        picker_scroll = Gtk.ScrolledWindow()
        picker_scroll.set_policy(Gtk.PolicyType.NEVER, Gtk.PolicyType.AUTOMATIC)
        picker_scroll.set_size_request(-1, 210)
        self.ai_picker_list = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=6)
        picker_scroll.add(self.ai_picker_list)
        picker_panel.pack_start(picker_scroll, False, False, 0)

        page.pack_start(picker_panel, False, False, 0)

        # Selected incident + timeline + Start AI Investigation button
        sel_panel = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=12)
        sel_panel.get_style_context().add_class("panel")
        sel_title = Gtk.Label(label="Selected incident")
        sel_title.set_halign(Gtk.Align.START)
        sel_title.get_style_context().add_class("section-heading")
        sel_panel.pack_start(sel_title, False, False, 0)

        self.ai_selected_box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8)
        sel_panel.pack_start(self.ai_selected_box, False, False, 0)

        btn_row = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=10)
        self.ai_run_btn = Gtk.Button(label="Start AI Investigation")
        self.ai_run_btn.get_style_context().add_class("btn-primary")
        self.ai_run_btn.set_sensitive(False)
        self.ai_run_btn.connect("clicked", lambda _b: self.start_investigation())
        set_pointer_cursor(self.ai_run_btn)
        btn_row.pack_start(self.ai_run_btn, False, False, 0)

        self.ai_status_label = Gtk.Label(label="")
        self.ai_status_label.get_style_context().add_class("meta-text")
        btn_row.pack_start(self.ai_status_label, False, False, 0)
        sel_panel.pack_start(btn_row, False, False, 0)

        page.pack_start(sel_panel, False, False, 0)

        # Diagnosis result panel
        self.ai_result_panel = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=12)
        self.ai_result_panel.get_style_context().add_class("panel")
        self.ai_result_panel.set_no_show_all(True)
        self.ai_result_panel.hide()

        diag_title = Gtk.Label(label="Diagnosis")
        diag_title.set_halign(Gtk.Align.START)
        diag_title.get_style_context().add_class("section-heading")
        self.ai_result_panel.pack_start(diag_title, False, False, 0)

        self.ai_result_body = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=14)
        self.ai_result_panel.pack_start(self.ai_result_body, False, False, 0)
        page.pack_start(self.ai_result_panel, False, False, 0)

        return page

    # ------------------------------------------------------------------
    # Resolution History page (with Search button)
    # ------------------------------------------------------------------

    def _build_history_page(self):
        page = self._make_page_container()
        page.pack_start(
            self._make_page_header(
                "Resolution History",
                "Previous AI diagnoses, root causes, and suggested fixes.",
                on_refresh=self.load_history,
                refresh_tip="Refresh history",
            ),
            False,
            False,
            0,
        )

        search_bar, self.history_search = self._make_search_bar(
            "Search incident title, root cause, solution, severity…",
            on_search=self.render_history,
            on_clear=lambda: (self.history_search.set_text(""), self.render_history()),
        )
        self.history_search.connect("changed", lambda _e: self.render_history())
        page.pack_start(search_bar, False, False, 0)

        self.history_count_label = Gtk.Label(label="")
        self.history_count_label.set_halign(Gtk.Align.START)
        self.history_count_label.get_style_context().add_class("meta-text")
        page.pack_start(self.history_count_label, False, False, 0)

        self.history_list_box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=10)
        page.pack_start(self.history_list_box, False, False, 0)
        return page

    # ------------------------------------------------------------------
    # Data loading
    # ------------------------------------------------------------------

    def _initial_load(self):
        self.refresh_overview()
        self.load_incidents()
        self._render_ai_selected()
        return False

    def _periodic_refresh(self):
        if self.current_section == "overview":
            self.refresh_overview()
        return True

    def _set_daemon_status_ui(self, online, monitoring=False, version="", uptime_secs=0, err=None):
        ctx = self.statusbar.get_style_context()
        dctx = self.status_dot.get_style_context()
        if online:
            ctx.add_class("online")
            ctx.remove_class("offline")
            dctx.add_class("dot-online")
            dctx.remove_class("dot-offline")
            mins = max(0, round((uptime_secs or 0) / 60))
            self.status_text.set_text(f"Connected · v{version or '0.1.0'} · up {mins} min")
            mval = self.stat_values["monitoring"]
            mval.set_text("On" if monitoring else "Off")
            mval.get_style_context().add_class("on" if monitoring else "off")
            mval.get_style_context().remove_class("off" if monitoring else "on")
        else:
            ctx.remove_class("online")
            ctx.add_class("offline")
            dctx.remove_class("dot-online")
            dctx.add_class("dot-offline")
            msg = err or "Daemon offline — start devtrace-daemon"
            self.status_text.set_text(msg)
            mval = self.stat_values["monitoring"]
            mval.set_text("Off")
            mval.get_style_context().add_class("off")
            mval.get_style_context().remove_class("on")

    def refresh_overview(self):
        status, err = ipc_call("daemon.status", None, timeout=4)
        if err or not isinstance(status, dict):
            self._set_daemon_status_ui(False, err=err)
            self.env_label.set_text(
                "Daemon is not currently reachable on the IPC socket."
            )
            return

        online = bool(status.get("online", True))
        monitoring = bool(status.get("monitoring", False))
        self._set_daemon_status_ui(
            online,
            monitoring=monitoring,
            version=status.get("version", ""),
            uptime_secs=status.get("uptime_secs", 0),
        )

        # Update counts from live incident list (filtered for noise)
        incs, inc_err = ipc_call("incidents.list", None, timeout=4)
        if not inc_err and isinstance(incs, list):
            clean = [i for i in incs if not is_noise_message(i.get("title", ""))]
            self.incidents = clean
            counts = {"critical": 0, "error": 0, "warning": 0}
            for inc in clean:
                sev = normalize_severity(inc.get("severity"))
                if sev in counts:
                    counts[sev] += 1
            self.stat_values["critical"].set_text(str(counts["critical"]))
            self.stat_values["error"].set_text(str(counts["error"]))
            self.stat_values["warning"].set_text(str(counts["warning"]))
            self.env_label.set_text(
                f"Daemon v{status.get('version', '0.1.0')}  ·  "
                f"Monitoring {'enabled' if monitoring else 'disabled'}  ·  "
                f"{len(clean)} incident group(s) tracked"
            )
            self._render_recent_incidents(clean[:5])
        else:
            self.stat_values["critical"].set_text(str(status.get("critical", 0)))
            self.stat_values["error"].set_text(str(status.get("error", 0)))
            self.stat_values["warning"].set_text(str(status.get("warning", 0)))
            self.env_label.set_text(
                f"Daemon v{status.get('version', '0.1.0')}  ·  "
                f"Monitoring {'enabled' if monitoring else 'disabled'}"
            )

    def _render_recent_incidents(self, items):
        self._clear_box(self.recent_box)
        if not items:
            self.recent_box.pack_start(
                self._make_empty("No incidents detected yet. Warnings and errors will appear here automatically."),
                False,
                False,
                0,
            )
            return
        for inc in items:
            self.recent_box.pack_start(
                self._make_incident_card(inc, compact=True, allow_timeline=False),
                False,
                False,
                0,
            )
        self.recent_box.show_all()

    def load_incidents(self):
        result, err = ipc_call("incidents.list", None, timeout=6)
        if err:
            self._clear_box(self.incident_list_box)
            self.incident_list_box.pack_start(self._make_error_note(err), False, False, 0)
            self.inc_count_label.set_text("Failed to load incidents")
            return
        raw = result if isinstance(result, list) else (result or {}).get("incidents", [])
        self.incidents = [i for i in raw if not is_noise_message(i.get("title", ""))]
        self.render_incidents()
        self._render_recent_incidents(self.incidents[:5])
        self._refresh_ai_picker()

    def render_incidents(self):
        self._clear_box(self.incident_list_box)
        query = self.inc_search.get_text().strip().lower()
        sev_filter = self.inc_severity_combo.get_active_id() or "all"

        filtered = []
        for inc in self.incidents:
            sev = normalize_severity(inc.get("severity"))
            if sev_filter != "all" and sev != sev_filter:
                continue
            if query:
                hay = " ".join([
                    str(inc.get("title") or ""),
                    str(inc.get("application") or ""),
                    str(inc.get("service") or ""),
                    str(inc.get("severity") or ""),
                    str(inc.get("status") or ""),
                ]).lower()
                if query not in hay:
                    continue
            filtered.append(inc)

        self.inc_count_label.set_text(
            f"Showing {len(filtered)} of {len(self.incidents)} incident(s)"
        )

        if not filtered:
            self.incident_list_box.pack_start(
                self._make_empty(
                    "No incidents match your filter. Only genuine warnings and errors are shown."
                ),
                False,
                False,
                0,
            )
            return

        for inc in filtered:
            card = self._make_incident_card(inc, compact=False, allow_timeline=True)
            self.incident_list_box.pack_start(card, False, False, 0)
        self.incident_list_box.show_all()

    # ------------------------------------------------------------------
    # Color-coded incident card + expandable vertical timeline
    # ------------------------------------------------------------------

    def _make_incident_card(self, inc, compact=False, allow_timeline=True, on_click=None):
        inc_id = inc.get("id", "")
        sev = normalize_severity(inc.get("severity"))
        status = str(inc.get("status") or "open").lower()
        title_str = str(inc.get("title") or "Unknown incident")
        first_seen = inc.get("first_seen", "")
        last_seen = inc.get("last_seen", "")
        duration = format_duration(first_seen, last_seen)
        count = inc.get("event_count", 0)
        origin = inc.get("service") or inc.get("application") or (inc.get("fingerprint") or "")[:12]

        event_box = Gtk.EventBox()
        event_box.add_events(Gdk.EventMask.BUTTON_PRESS_MASK)
        set_pointer_cursor(event_box)

        card = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8)
        ctx = card.get_style_context()
        ctx.add_class("incident-card")
        ctx.add_class(sev)
        if compact:
            ctx.add_class("compact")
        if self.selected_incident_id and inc_id == self.selected_incident_id:
            ctx.add_class("selected")

        # Top row: title + severity/status badges
        top = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)
        title_lbl = Gtk.Label(label=title_str)
        title_lbl.set_halign(Gtk.Align.START)
        title_lbl.set_xalign(0.0)
        title_lbl.set_line_wrap(True)
        title_lbl.set_line_wrap_mode(Pango.WrapMode.WORD_CHAR)
        title_lbl.get_style_context().add_class("incident-title")
        top.pack_start(title_lbl, True, True, 0)

        top.pack_end(self._make_badge(sev, sev), False, False, 0)
        if not compact:
            top.pack_end(self._make_badge(status, "status"), False, False, 0)
        card.pack_start(top, False, False, 0)

        # Compact timeline summary strip (First seen -> Last seen | duration | count | source)
        tl_strip = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=10)
        tl_strip.get_style_context().add_class("timeline-pill")
        dot = Gtk.Label(label="●")
        dot.get_style_context().add_class("timeline-dot")
        dot.get_style_context().add_class(sev)
        tl_strip.pack_start(dot, False, False, 0)

        tl_text = (
            f"First: {format_short_time(first_seen)}   →   "
            f"Last: {format_short_time(last_seen)}"
        )
        if duration:
            tl_text += f"  ({duration})"
        tl_lbl = Gtk.Label(label=tl_text)
        tl_lbl.set_halign(Gtk.Align.START)
        tl_lbl.set_xalign(0.0)
        tl_lbl.set_ellipsize(Pango.EllipsizeMode.END)
        tl_lbl.get_style_context().add_class("meta-text")
        tl_strip.pack_start(tl_lbl, True, True, 0)

        meta_right = Gtk.Label(label=f"{count} event(s) · {origin}")
        meta_right.get_style_context().add_class("meta-text")
        tl_strip.pack_end(meta_right, False, False, 0)
        card.pack_start(tl_strip, False, False, 0)

        # Action row for full incident cards
        timeline_container = None
        if allow_timeline:
            actions = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)
            tl_expanded = inc_id in self.expanded_timelines

            tl_btn = Gtk.Button(label="Hide Timeline" if tl_expanded else "Timeline")
            tl_btn.get_style_context().add_class("btn-small")
            set_pointer_cursor(tl_btn)

            inv_btn = Gtk.Button(label="Investigate with AI →")
            inv_btn.get_style_context().add_class("btn-small")
            inv_btn.connect("clicked", lambda _b, i=inc_id: self.select_incident(i, switch_tab=True))
            set_pointer_cursor(inv_btn)

            actions.pack_start(tl_btn, False, False, 0)
            actions.pack_start(inv_btn, False, False, 0)
            card.pack_start(actions, False, False, 0)

            timeline_container = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=0)
            timeline_container.set_no_show_all(True)
            card.pack_start(timeline_container, False, False, 0)

            def _toggle_timeline(_btn):
                if inc_id in self.expanded_timelines:
                    self.expanded_timelines.discard(inc_id)
                    tl_btn.set_label("Timeline")
                    timeline_container.hide()
                else:
                    self.expanded_timelines.add(inc_id)
                    tl_btn.set_label("Hide Timeline")
                    self._populate_timeline_async(inc, timeline_container)
                    timeline_container.show()

            tl_btn.connect("clicked", _toggle_timeline)
            if tl_expanded:
                self._populate_timeline_async(inc, timeline_container)
                timeline_container.show()

        event_box.add(card)
        if on_click is not None:
            event_box.connect("button-press-event", lambda _w, _e: (on_click(inc_id), True)[1])
        else:
            event_box.connect(
                "button-press-event",
                lambda _w, _e, i=inc_id: (self.select_incident(i, switch_tab=True), True)[1],
            )
        return event_box

    def _populate_timeline_async(self, inc, container):
        inc_id = inc.get("id", "")
        self._clear_box(container)

        if inc_id in self.incident_details_cache:
            self._render_timeline_widget(inc, self.incident_details_cache[inc_id], container)
            return

        loading = Gtk.Label(label="Loading incident timeline…")
        loading.set_halign(Gtk.Align.START)
        loading.get_style_context().add_class("meta-text")
        container.pack_start(loading, False, False, 0)
        container.show_all()

        def _worker():
            detail, err = ipc_call("incidents.get", {"id": inc_id}, timeout=6)
            GLib.idle_add(_finish, detail, err)

        def _finish(detail, err):
            if not container.get_parent():
                return False
            self._clear_box(container)
            if not err and isinstance(detail, dict):
                self.incident_details_cache[inc_id] = detail
                self._render_timeline_widget(inc, detail, container)
            else:
                # Fallback to incident bounds if IPC failed
                self._render_timeline_widget(inc, {"events": [], "diagnoses": []}, container)
            container.show_all()
            return False

        threading.Thread(target=_worker, daemon=True).start()

    def _render_timeline_widget(self, inc, detail, container):
        sev = normalize_severity(inc.get("severity"))
        events = [
            ev
            for ev in (detail.get("events") or [])
            if not is_noise_message(ev.get("original_message") or ev.get("message") or "")
        ]
        diagnoses = detail.get("diagnoses") or []

        panel = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8)
        panel.get_style_context().add_class("timeline-panel")

        hdr = Gtk.Label(
            label=f"INCIDENT TIMELINE  ·  {len(events)} recorded event(s)"
            + (f"  ·  {len(diagnoses)} diagnosis(es)" if diagnoses else "")
        )
        hdr.set_halign(Gtk.Align.START)
        hdr.get_style_context().add_class("block-label")
        panel.pack_start(hdr, False, False, 0)

        # Build unified chronological entries
        entries = []
        first_dt = parse_timestamp(inc.get("first_seen"))
        last_dt = parse_timestamp(inc.get("last_seen"))

        entries.append((
            first_dt or datetime.min.replace(tzinfo=timezone.utc),
            "milestone",
            sev,
            inc.get("first_seen"),
            "FIRST SEEN",
            f"Incident opened ({inc.get('service') or inc.get('application') or 'system'})",
            False,
        ))

        for ev in events:
            ts = ev.get("timestamp")
            ev_dt = parse_timestamp(ts) or first_dt or datetime.min.replace(tzinfo=timezone.utc)
            ev_sev = normalize_severity(ev.get("priority"))
            origin_parts = [
                p
                for p in [
                    ev.get("source"),
                    ev.get("application"),
                    ev.get("service"),
                    f"pid {ev.get('pid')}" if ev.get("pid") else None,
                ]
                if p
            ]
            msg = ev.get("original_message") or ev.get("normalized_message") or ""
            label_text = " · ".join(origin_parts) if origin_parts else "event"
            entries.append((ev_dt, "event", ev_sev, ts, label_text, msg, False))

        for d in diagnoses:
            ts = d.get("at")
            d_dt = parse_timestamp(ts) or last_dt or datetime.min.replace(tzinfo=timezone.utc)
            diag = d.get("diagnosis") or {}
            conf = round(float(diag.get("confidence") or 0) * 100)
            entries.append((
                d_dt,
                "ai",
                "ai",
                ts,
                f"AI DIAGNOSIS · {conf}% confidence",
                diag.get("root_cause") or "Investigated with Groq",
                True,
            ))

        if inc.get("last_seen") and inc.get("last_seen") != inc.get("first_seen"):
            entries.append((
                last_dt or datetime.max.replace(tzinfo=timezone.utc),
                "milestone",
                sev,
                inc.get("last_seen"),
                "LAST SEEN",
                f"Latest occurrence (total {inc.get('event_count', 0)} event(s))",
                False,
            ))

        entries.sort(key=lambda item: item[0])
        base_dt = entries[0][0] if entries else first_dt

        # Show up to 25 entries in chronological order
        display_entries = entries[:25]
        for idx, (ev_dt, _kind, e_sev, ts, subtitle, body, is_ai) in enumerate(display_entries):
            row = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=10)

            rail_col = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=2)
            dot = Gtk.Label(label="◆" if is_ai else "●")
            dot.get_style_context().add_class("timeline-dot")
            dot.get_style_context().add_class(e_sev)
            rail_col.pack_start(dot, False, False, 0)
            if idx < len(display_entries) - 1:
                rail = Gtk.Box()
                rail.get_style_context().add_class("timeline-rail")
                rail.get_style_context().add_class(e_sev)
                rail_col.pack_start(rail, True, True, 0)
            row.pack_start(rail_col, False, False, 0)

            content = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=3)
            content.get_style_context().add_class("timeline-entry")
            if is_ai:
                content.get_style_context().add_class("ai")

            meta_row = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)
            ts_lbl = Gtk.Label(label=f"{format_time(ts)}  ({format_delta(base_dt, ev_dt)})")
            ts_lbl.get_style_context().add_class("log-time")
            meta_row.pack_start(ts_lbl, False, False, 0)

            sub_lbl = Gtk.Label(label=subtitle)
            sub_lbl.get_style_context().add_class("badge")
            sub_lbl.get_style_context().add_class(e_sev if is_ai else "status")
            meta_row.pack_start(sub_lbl, False, False, 0)
            content.pack_start(meta_row, False, False, 0)

            msg_lbl = Gtk.Label(label=body)
            msg_lbl.set_halign(Gtk.Align.START)
            msg_lbl.set_xalign(0.0)
            msg_lbl.set_line_wrap(True)
            msg_lbl.set_line_wrap_mode(Pango.WrapMode.WORD_CHAR)
            msg_lbl.get_style_context().add_class("mono-text" if not is_ai else "body-text")
            content.pack_start(msg_lbl, False, False, 0)

            row.pack_start(content, True, True, 0)
            panel.pack_start(row, False, False, 0)

        if len(entries) > 25:
            more = Gtk.Label(label=f"… and {len(entries) - 25} more event(s)")
            more.set_halign(Gtk.Align.START)
            more.get_style_context().add_class("meta-text")
            panel.pack_start(more, False, False, 0)

        container.pack_start(panel, False, False, 0)
        container.show_all()

    # ------------------------------------------------------------------
    # Log Explorer loading
    # ------------------------------------------------------------------

    def load_logs(self):
        query = self.log_search.get_text().strip()
        params = {"query": query, "limit": 200} if query else {"limit": 200}
        result, err = ipc_call("events.search", params, timeout=6)
        self._clear_box(self.log_list_box)

        if err:
            self.log_list_box.pack_start(self._make_error_note(err), False, False, 0)
            self.log_count_label.set_text("Failed to load logs")
            return

        raw = result if isinstance(result, list) else (result or {}).get("events", [])
        events = [
            ev
            for ev in raw
            if not is_noise_message(ev.get("original_message") or ev.get("message") or "")
        ]
        self.log_count_label.set_text(f"{len(events)} event(s)")

        if not events:
            self.log_list_box.pack_start(
                self._make_empty("No matching events collected yet."), False, False, 0
            )
            return

        for ev in events:
            row = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=12)
            row.get_style_context().add_class("log-row")

            ts = Gtk.Label(label=format_short_time(ev.get("timestamp")))
            ts.set_size_request(116, -1)
            ts.set_xalign(0.0)
            ts.get_style_context().add_class("log-time")
            row.pack_start(ts, False, False, 0)

            sev = normalize_severity(ev.get("priority"))
            sev_lbl = Gtk.Label(label=str(ev.get("priority") or "info").upper())
            sev_lbl.set_size_request(82, -1)
            sev_lbl.set_xalign(0.0)
            sev_lbl.get_style_context().add_class("log-sev")
            sev_lbl.get_style_context().add_class(sev)
            row.pack_start(sev_lbl, False, False, 0)

            msg = Gtk.Label(
                label=str(ev.get("original_message") or ev.get("normalized_message") or "")
            )
            msg.set_halign(Gtk.Align.START)
            msg.set_xalign(0.0)
            msg.set_line_wrap(True)
            msg.set_line_wrap_mode(Pango.WrapMode.WORD_CHAR)
            msg.get_style_context().add_class("log-msg")
            row.pack_start(msg, True, True, 0)

            self.log_list_box.pack_start(row, False, False, 0)

        self.log_list_box.show_all()

    # ------------------------------------------------------------------
    # AI Investigation selection & workflow
    # ------------------------------------------------------------------

    def _filtered_ai_incidents(self):
        query = self.ai_search.get_text().strip().lower() if hasattr(self, "ai_search") else ""
        if not query:
            return list(self.incidents)
        out = []
        for inc in self.incidents:
            hay = " ".join([
                str(inc.get("title") or ""),
                str(inc.get("application") or ""),
                str(inc.get("service") or ""),
                str(inc.get("severity") or ""),
            ]).lower()
            if query in hay:
                out.append(inc)
        return out

    def _refresh_ai_picker(self):
        if not hasattr(self, "ai_combo"):
            return
        filtered = self._filtered_ai_incidents()

        self._combo_updating = True
        self.ai_combo.remove_all()
        self.ai_combo.append("", "Select an incident…")
        active_id = ""
        for inc in filtered:
            iid = str(inc.get("id") or "")
            sev = normalize_severity(inc.get("severity")).upper()
            title = str(inc.get("title") or "Unknown")
            short_title = title if len(title) <= 85 else title[:82] + "…"
            self.ai_combo.append(iid, f"[{sev}] {short_title}")
            if self.selected_incident_id and iid == self.selected_incident_id:
                active_id = iid
        self.ai_combo.set_active_id(active_id if active_id else "")
        self._combo_updating = False

        # Rebuild clickable color-coded picker cards
        self._clear_box(self.ai_picker_list)
        if not filtered:
            self.ai_picker_list.pack_start(
                self._make_empty("No incidents match your search."), False, False, 0
            )
            return
        for inc in filtered:
            card = self._make_incident_card(
                inc,
                compact=True,
                allow_timeline=False,
                on_click=lambda i: self.select_incident(i, switch_tab=False),
            )
            self.ai_picker_list.pack_start(card, False, False, 0)
        self.ai_picker_list.show_all()

    def _on_ai_combo_changed(self, combo):
        if self._combo_updating:
            return
        iid = combo.get_active_id()
        if not iid:
            return
        self.select_incident(iid, switch_tab=False)

    def select_incident(self, incident_id, switch_tab=False):
        if not incident_id:
            return
        self.selected_incident_id = str(incident_id)
        if switch_tab:
            self._switch_section("ai")
        else:
            self._refresh_ai_picker()
            self._render_ai_selected()
        if self.current_section == "incidents":
            self.render_incidents()

    def _find_incident(self, incident_id):
        for inc in self.incidents:
            if str(inc.get("id")) == str(incident_id):
                return inc
        return None

    def _render_ai_selected(self):
        self._clear_box(self.ai_selected_box)
        inc = self._find_incident(self.selected_incident_id) if self.selected_incident_id else None
        if not inc:
            self.ai_selected_box.pack_start(
                self._make_empty("Select an incident from the search list above, the dropdown, or the Incidents tab."),
                False,
                False,
                0,
            )
            self.ai_run_btn.set_sensitive(False)
            return

        sev = normalize_severity(inc.get("severity"))
        card = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8)
        card.get_style_context().add_class("incident-card")
        card.get_style_context().add_class(sev)

        top = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)
        title = Gtk.Label(label=str(inc.get("title") or "Unknown"))
        title.set_halign(Gtk.Align.START)
        title.set_xalign(0.0)
        title.set_line_wrap(True)
        title.get_style_context().add_class("incident-title")
        top.pack_start(title, True, True, 0)
        top.pack_end(self._make_badge(sev, sev), False, False, 0)
        card.pack_start(top, False, False, 0)

        meta = Gtk.Label(
            label=f"{inc.get('event_count', 0)} event(s)  ·  "
            f"First seen {format_time(inc.get('first_seen'))}  ·  "
            f"Last seen {format_time(inc.get('last_seen'))}"
        )
        meta.set_halign(Gtk.Align.START)
        meta.set_xalign(0.0)
        meta.set_line_wrap(True)
        meta.get_style_context().add_class("meta-text")
        card.pack_start(meta, False, False, 0)

        self.ai_selected_box.pack_start(card, False, False, 0)

        # Inline timeline for the selected incident
        tl_wrap = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=0)
        self.ai_selected_box.pack_start(tl_wrap, False, False, 0)
        self._populate_timeline_async(inc, tl_wrap)

        self.ai_selected_box.show_all()
        self.ai_run_btn.set_sensitive(not self._investigating)

    def start_investigation(self):
        if self._investigating or not self.selected_incident_id:
            return

        inc_id = self.selected_incident_id
        inc = self._find_incident(inc_id)
        self._clear_box(self.ai_error_box)
        self.ai_result_panel.hide()
        self._investigating = True
        self.ai_run_btn.set_sensitive(False)
        self.ai_run_btn.set_label("Investigating with Groq…")
        self.ai_status_label.set_text("Redacting context locally and querying AI…")

        def _worker():
            res, err = ipc_call("diagnosis.start", {"incident_id": inc_id}, timeout=90)
            GLib.idle_add(_done, res, err)

        def _done(res, err):
            self._investigating = False
            self.ai_run_btn.set_label("Start AI Investigation")
            self.ai_run_btn.set_sensitive(bool(self.selected_incident_id))
            self.ai_status_label.set_text("")

            if err:
                self.ai_error_box.pack_start(self._make_error_note(err), False, False, 0)
                return False

            if not isinstance(res, dict):
                self.ai_error_box.pack_start(
                    self._make_error_note("Unexpected response from daemon."), False, False, 0
                )
                return False

            # Record in session history and invalidate cached timeline for this incident
            entry = {
                "id": res.get("id") or str(uuid_mod.uuid4()),
                "at": res.get("at") or datetime.now(timezone.utc).isoformat(),
                "incident": res.get("incident") or {
                    "id": inc_id,
                    "title": inc.get("title") if inc else "Unknown",
                    "severity": inc.get("severity") if inc else "information",
                    "status": inc.get("status") if inc else "open",
                },
                "diagnosis": res.get("diagnosis") or {},
            }
            self.session_history.insert(0, entry)
            self.incident_details_cache.pop(inc_id, None)
            self._render_diagnosis(entry["diagnosis"])
            self._render_ai_selected()
            return False

        threading.Thread(target=_worker, daemon=True).start()

    def _render_diagnosis(self, d):
        self._clear_box(self.ai_result_body)

        def add_text_block(heading, text):
            blk = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=5)
            h = Gtk.Label(label=heading.upper())
            h.set_halign(Gtk.Align.START)
            h.get_style_context().add_class("block-label")
            blk.pack_start(h, False, False, 0)
            p = Gtk.Label(label=str(text or "—"))
            p.set_halign(Gtk.Align.START)
            p.set_xalign(0.0)
            p.set_line_wrap(True)
            p.set_selectable(True)
            p.get_style_context().add_class("body-text")
            blk.pack_start(p, False, False, 0)
            self.ai_result_body.pack_start(blk, False, False, 0)

        def add_list_block(heading, items):
            blk = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=5)
            h = Gtk.Label(label=heading.upper())
            h.set_halign(Gtk.Align.START)
            h.get_style_context().add_class("block-label")
            blk.pack_start(h, False, False, 0)
            if items:
                for item in items:
                    lbl = Gtk.Label(label=f"•  {item}")
                    lbl.set_halign(Gtk.Align.START)
                    lbl.set_xalign(0.0)
                    lbl.set_line_wrap(True)
                    lbl.set_selectable(True)
                    lbl.get_style_context().add_class("body-text")
                    blk.pack_start(lbl, False, False, 0)
            else:
                empty = Gtk.Label(label="— none provided —")
                empty.set_halign(Gtk.Align.START)
                empty.get_style_context().add_class("muted-text")
                blk.pack_start(empty, False, False, 0)
            self.ai_result_body.pack_start(blk, False, False, 0)

        add_text_block("Root cause", d.get("root_cause"))
        add_text_block("Summary", d.get("summary"))

        # Confidence bar
        conf_raw = float(d.get("confidence") or 0.0)
        if conf_raw <= 1.0:
            conf_pct = max(0, min(100, round(conf_raw * 100)))
        else:
            conf_pct = max(0, min(100, round(conf_raw)))
        cblk = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=6)
        ch = Gtk.Label(label=f"CONFIDENCE  ·  {conf_pct}%")
        ch.set_halign(Gtk.Align.START)
        ch.get_style_context().add_class("block-label")
        bar = Gtk.ProgressBar()
        bar.set_fraction(conf_pct / 100.0)
        cblk.pack_start(ch, False, False, 0)
        cblk.pack_start(bar, False, False, 0)
        self.ai_result_body.pack_start(cblk, False, False, 0)

        add_list_block("Evidence", d.get("evidence") or [])
        solutions = d.get("solutions") or []
        add_list_block("Suggested solutions", solutions)
        add_list_block("How to verify", d.get("verification_steps") or [])

        # One-line fix box with Copy button
        one_line = " ; ".join(str(s) for s in solutions if str(s).strip())
        self.one_line_fix_text = one_line

        fix_box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8)
        fix_box.get_style_context().add_class("oneline-fix")
        fhdr = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)
        ftitle = Gtk.Label(label="ONE-LINE FIX")
        ftitle.set_halign(Gtk.Align.START)
        ftitle.get_style_context().add_class("oneline-title")
        copy_btn = Gtk.Button(label="Copy")
        copy_btn.get_style_context().add_class("copy-btn")
        copy_btn.connect("clicked", lambda b: self._copy_text(self.one_line_fix_text, b))
        set_pointer_cursor(copy_btn)
        fhdr.pack_start(ftitle, True, True, 0)
        fhdr.pack_end(copy_btn, False, False, 0)
        fix_box.pack_start(fhdr, False, False, 0)

        fix_lbl = Gtk.Label(label=one_line or "—")
        fix_lbl.set_halign(Gtk.Align.START)
        fix_lbl.set_xalign(0.0)
        fix_lbl.set_line_wrap(True)
        fix_lbl.set_line_wrap_mode(Pango.WrapMode.WORD_CHAR)
        fix_lbl.set_selectable(True)
        fix_lbl.get_style_context().add_class("fix-code")
        fix_box.pack_start(fix_lbl, False, False, 0)

        self.ai_result_body.pack_start(fix_box, False, False, 0)
        self.ai_result_panel.set_no_show_all(False)
        self.ai_result_panel.show_all()

    def _copy_text(self, text, btn):
        if not text:
            return
        clipboard = Gtk.Clipboard.get(Gdk.SELECTION_CLIPBOARD)
        clipboard.set_text(text, -1)
        clipboard.store()
        btn.set_label("Copied!")
        btn.get_style_context().add_class("copied")

        def _restore():
            btn.set_label("Copy")
            btn.get_style_context().remove_class("copied")
            return False

        GLib.timeout_add(1400, _restore)

    # ------------------------------------------------------------------
    # Resolution History loading & search
    # ------------------------------------------------------------------

    def load_history(self):
        result, err = ipc_call("history.list", {"limit": 100}, timeout=6)
        if not err and isinstance(result, list):
            self.server_history = result
        else:
            self.server_history = []

        # Merge persisted history with any in-session entries (dedup by id)
        seen = set()
        merged = []
        for item in self.session_history + self.server_history:
            key = str(item.get("id") or (item.get("at"), (item.get("incident") or {}).get("id")))
            if key in seen:
                continue
            seen.add(key)
            merged.append(item)
        self.history_items = merged
        self.render_history()

    def render_history(self):
        self._clear_box(self.history_list_box)
        query = self.history_search.get_text().strip().lower() if hasattr(self, "history_search") else ""

        filtered = []
        for h in self.history_items:
            inc = h.get("incident") or {}
            diag = h.get("diagnosis") or {}
            if query:
                hay = " ".join([
                    str(inc.get("title") or ""),
                    str(inc.get("severity") or ""),
                    str(diag.get("root_cause") or ""),
                    str(diag.get("summary") or ""),
                    " ".join(str(s) for s in (diag.get("solutions") or [])),
                    str(h.get("at") or ""),
                ]).lower()
                if query not in hay:
                    continue
            filtered.append(h)

        self.history_count_label.set_text(
            f"Showing {len(filtered)} of {len(self.history_items)} investigation(s)"
        )

        if not filtered:
            self.history_list_box.pack_start(
                self._make_empty(
                    "No investigations match your search."
                    if self.history_items
                    else "No AI investigations yet. Investigate an incident to build your resolution history."
                ),
                False,
                False,
                0,
            )
            return

        for h in filtered:
            inc = h.get("incident") or {}
            diag = h.get("diagnosis") or {}
            sev = normalize_severity(inc.get("severity") or diag.get("severity"))
            conf_raw = float(diag.get("confidence") or 0.0)
            conf_pct = round(conf_raw * 100) if conf_raw <= 1.0 else round(conf_raw)

            card = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8)
            card.get_style_context().add_class("history-card")
            card.get_style_context().add_class(sev)

            top = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)
            title = Gtk.Label(label=str(inc.get("title") or "Unknown incident"))
            title.set_halign(Gtk.Align.START)
            title.set_xalign(0.0)
            title.set_line_wrap(True)
            title.get_style_context().add_class("incident-title")
            top.pack_start(title, True, True, 0)
            top.pack_end(self._make_badge(sev, sev), False, False, 0)
            top.pack_end(self._make_badge(f"{conf_pct}%", "ai"), False, False, 0)
            card.pack_start(top, False, False, 0)

            ts_lbl = Gtk.Label(label=f"Investigated {format_time(h.get('at'))}")
            ts_lbl.set_halign(Gtk.Align.START)
            ts_lbl.get_style_context().add_class("meta-text")
            card.pack_start(ts_lbl, False, False, 0)

            rc = Gtk.Label(label=f"Root cause: {diag.get('root_cause') or '—'}")
            rc.set_halign(Gtk.Align.START)
            rc.set_xalign(0.0)
            rc.set_line_wrap(True)
            rc.set_selectable(True)
            rc.get_style_context().add_class("body-text")
            card.pack_start(rc, False, False, 0)

            solutions = diag.get("solutions") or []
            if solutions:
                fix = " ; ".join(str(s) for s in solutions if str(s).strip())
                fix_row = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)
                fix_row.get_style_context().add_class("timeline-pill")
                fix_lbl = Gtk.Label(label=fix)
                fix_lbl.set_halign(Gtk.Align.START)
                fix_lbl.set_xalign(0.0)
                fix_lbl.set_line_wrap(True)
                fix_lbl.set_line_wrap_mode(Pango.WrapMode.WORD_CHAR)
                fix_lbl.set_selectable(True)
                fix_lbl.get_style_context().add_class("fix-code")
                copy_btn = Gtk.Button(label="Copy")
                copy_btn.get_style_context().add_class("copy-btn")
                copy_btn.connect("clicked", lambda b, t=fix: self._copy_text(t, b))
                set_pointer_cursor(copy_btn)
                fix_row.pack_start(fix_lbl, True, True, 0)
                fix_row.pack_end(copy_btn, False, False, 0)
                card.pack_start(fix_row, False, False, 0)

            inc_id = inc.get("id")
            if inc_id:
                act_row = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)
                open_btn = Gtk.Button(label="Open in Investigation →")
                open_btn.get_style_context().add_class("btn-small")
                open_btn.connect("clicked", lambda _b, i=inc_id: self.select_incident(i, switch_tab=True))
                set_pointer_cursor(open_btn)
                act_row.pack_start(open_btn, False, False, 0)
                card.pack_start(act_row, False, False, 0)

            self.history_list_box.pack_start(card, False, False, 0)

        self.history_list_box.show_all()


class DevTraceApp(Gtk.Application):
    def __init__(self):
        # NON_UNIQUE prevents an older background instance on D-Bus from
        # hijacking launch and silently exiting with no new window.
        super().__init__(
            application_id="io.devtrace.desktop",
            flags=Gio.ApplicationFlags.NON_UNIQUE,
        )
        self.window = None

    def do_startup(self):
        Gtk.Application.do_startup(self)
        css_errors = load_css()
        if css_errors:
            sys.stderr.write("DevTrace CSS warnings:\n" + "\n".join(css_errors) + "\n")

    def do_activate(self):
        if self.window is None:
            self.window = DevTraceWindow(self)
        self.window.present()


def main():
    app = DevTraceApp()
    raise SystemExit(app.run(sys.argv))


if __name__ == "__main__":
    main()
