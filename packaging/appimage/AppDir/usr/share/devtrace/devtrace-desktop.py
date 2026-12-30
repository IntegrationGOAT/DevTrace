#!/usr/bin/env python3
"""DevTrace desktop application (GTK3).

Native desktop app connecting to devtrace-daemon over a Unix domain socket IPC.
Uses the DevTrace dark palette (#12121f / #1e1e2f / #bb86fc), sidebar
navigation, clickable overview cards, expandable incident details, a dedicated
Kernel Errors pane, searchable logs, and verified multi-provider AI setup.
"""

import glob
import json
import math
import os
import platform
import re
import shutil
import socket
import struct
import subprocess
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

# DevTrace dark palette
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
    "blue": "#38bdf8",
}

TERMINAL_PROCESSES = {
    "foot", "footclient", "kitty", "alacritty", "wezterm", "wezterm-gui",
    "konsole", "gnome-terminal-server", "gnome-terminal", "kgx",
    "gnome-console", "xterm", "uxterm", "tilix", "terminator", "ghostty",
    "hyper", "xfce4-terminal", "mate-terminal", "lxterminal", "qterminal",
    "sakura", "st", "urxvt", "rxvt", "termite", "contour", "rio", "warp",
    "waveterm", "tabby",
}

TERMINAL_DISPLAY_NAMES = {
    "gnome-terminal-server": "gnome-terminal",
    "wezterm-gui": "wezterm",
}

TERMINAL_IGNORED = {
    "python", "python3", "devtrace-desktop", "devtrace-desktop.py",
    "devtrace", "sh", "bash", "zsh", "fish", "dash", "node", "opencode-pty",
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

# Provider id -> display label.
PROVIDER_LABELS = {
    "groq": "Groq",
    "openai": "OpenAI",
    "anthropic": "Anthropic (Claude)",
    "gemini": "Google Gemini",
    "openrouter": "OpenRouter",
    "together": "Together AI",
    "deepseek": "DeepSeek",
    "mistral": "Mistral AI",
    "xai": "xAI (Grok)",
    "perplexity": "Perplexity",
    "fireworks": "Fireworks AI",
    "cerebras": "Cerebras",
    "ollama": "Ollama (local)",
    "lmstudio": "LM Studio (local)",
    "custom": "Custom / Other (Inference API)",
}

# Hardcoded official API base URLs for built-in providers. Custom/unknown
# provider ids must enter their own base URL.
PROVIDER_BASE_URLS = {
    "groq": "https://api.groq.com/openai/v1",
    "openai": "https://api.openai.com/v1",
    "anthropic": "https://api.anthropic.com/v1",
    "gemini": "https://generativelanguage.googleapis.com/v1beta",
    "openrouter": "https://openrouter.ai/api/v1",
    "together": "https://api.together.xyz/v1",
    "deepseek": "https://api.deepseek.com/v1",
    "mistral": "https://api.mistral.ai/v1",
    "xai": "https://api.x.ai/v1",
    "perplexity": "https://api.perplexity.ai",
    "fireworks": "https://api.fireworks.ai/inference/v1",
    "cerebras": "https://api.cerebras.ai/v1",
    "ollama": "http://localhost:11434/v1",
    "lmstudio": "http://localhost:1234/v1",
}


_SHELL_COMMANDS = {
    "sudo", "su", "systemctl", "journalctl", "service", "apt", "apt-get", "dnf", "yum",
    "rpm", "pacman", "yay", "paru", "zypper", "apk", "snap", "flatpak", "modprobe",
    "rmmod", "insmod", "lsmod", "depmod", "update-initramfs", "mkinitcpio", "dracut",
    "update-grub", "grub-mkconfig", "grub2-mkconfig", "ip", "nmcli", "iw", "iwconfig",
    "ifconfig", "ifup", "ifdown", "netplan", "resolvectl", "systemd-resolve", "dmesg",
    "grep", "egrep", "fgrep", "cat", "less", "more", "tail", "head", "echo", "printf",
    "mkdir", "rmdir", "rm", "cp", "mv", "ln", "touch", "chmod", "chown", "sed", "awk",
    "tee", "xargs", "find", "sort", "uniq", "wc", "diff", "tar", "gzip", "gunzip",
    "unzip", "curl", "wget", "ssh", "scp", "rsync", "kill", "pkill", "killall", "ps",
    "top", "htop", "free", "df", "du", "lsblk", "blkid", "mount", "umount", "fsck",
    "smartctl", "fdisk", "parted", "mkfs", "dd", "sync", "lspci", "lsusb", "ls", "cd",
    "pwd", "export", "source", "env", "printenv", "which", "command", "type", "id", "w",
    "who", "whoami", "useradd", "usermod", "userdel", "groupadd", "passwd", "chpasswd",
    "crontab", "systemd-analyze", "systemd-run", "timedatectl", "hwclock", "hostnamectl",
    "loginctl", "reboot", "poweroff", "shutdown", "halt", "xrandr", "pactl", "pw-cli",
    "wpctl", "pulseaudio", "pipewire", "docker", "podman", "virsh", "nvidia-smi", "tlp",
    "rfkill", "bluetoothctl", "ufw", "iptables", "ip6tables", "nft", "firewall-cmd",
    "ss", "netstat", "lsof", "strace", "ltrace", "gdb", "python3", "python", "perl",
    "bash", "sh", "zsh", "make", "gcc", "clang", "cargo", "pip", "pip3", "npm", "node",
    "git", "openssl", "stat", "file", "readlink", "realpath", "dirname", "basename",
    "date", "sleep", "true", "false", "test", "exec",
    "if", "for", "while", "until", "case",
}


def _clean_command(raw):
    text = str(raw or "").strip()
    if not text:
        return ""
    # Prefer a command wrapped in inline backticks when prose surrounds it.
    m = re.search(r"`([^`]+)`", text)
    if m and _looks_like_command(m.group(1)):
        text = m.group(1)
    lines = []
    prev_continued = False
    for raw_line in text.splitlines():
        line = raw_line.strip()
        if not line or line.startswith("```"):
            continue
        line = re.sub(r"^(?:[-*•>]\s+|\d+[.)]\s+|\$\s+)+", "", line).strip()
        if not line or line.startswith("#"):
            continue
        continuation = prev_continued or line.startswith(("&&", "||", "|", ";"))
        if continuation or _looks_like_command(line):
            lines.append(line)
            prev_continued = line.endswith("\\")
    if not lines:
        return ""
    text = " ; ".join(lines)
    text = text.strip("`").strip().rstrip(";").strip()
    text = re.sub(r"\s+", " ", text)
    return text


def _looks_like_command(cmd):
    text = str(cmd or "").strip()
    if not text:
        return False
    first = text.split()[0]
    if first.startswith(("/", "./", "~/")) or "=" in first:
        return True
    return first in _SHELL_COMMANDS


def build_one_line_fix(diagnosis):
    """Return paste-ready one-line bash commands for a diagnosis (never prose)."""
    if not isinstance(diagnosis, dict):
        return ""
    direct = _clean_command(diagnosis.get("one_line_fix"))
    if direct and _looks_like_command(direct):
        return direct
    parts = []
    for item in diagnosis.get("solutions") or []:
        cmd = _clean_command(item)
        if cmd and _looks_like_command(cmd) and cmd not in parts:
            parts.append(cmd)
    return " && ".join(parts)


# ---------------------------------------------------------------------------
# System information (native collector, fastfetch-compatible formatting)
# ---------------------------------------------------------------------------


def _read_text(path, default=""):
    try:
        with open(path, "r", encoding="utf-8", errors="replace") as handle:
            return handle.read()
    except OSError:
        return default


def _run_capture(argv, timeout=2.0):
    try:
        proc = subprocess.run(
            argv,
            stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL,
            text=True,
            timeout=timeout,
        )
    except (OSError, subprocess.SubprocessError):
        return ""
    return proc.stdout.strip() if proc.returncode == 0 else ""


def _parse_os_release():
    values = {}
    for line in _read_text("/etc/os-release").splitlines():
        key, sep, value = line.partition("=")
        if not sep:
            continue
        value = value.strip()
        if len(value) >= 2 and value[0] == value[-1] and value[0] in "\"'":
            value = value[1:-1]
        values[key.strip()] = value
    return values


def _is_arch_based(os_rel):
    tokens = []
    for key in ("ID", "ID_LIKE"):
        value = str(os_rel.get(key) or "").lower()
        tokens.extend(value.split())
    return "arch" in tokens


def _first_server_in_mirrorlist(path):
    for line in _read_text(path).splitlines():
        stripped = line.strip()
        if not stripped or stripped.startswith("#"):
            continue
        match = re.match(r"Server\s*=\s*(\S+)", stripped)
        if match:
            return match.group(1)
    return ""


def _current_arch_mirror(os_rel=None):
    os_rel = os_rel if os_rel is not None else _parse_os_release()
    if not _is_arch_based(os_rel):
        return "NIL"
    mirror = _first_server_in_mirrorlist("/etc/pacman.d/mirrorlist")
    if mirror:
        return mirror
    # Follow active Include directives in pacman.conf in order.
    for line in _read_text("/etc/pacman.conf").splitlines():
        stripped = line.strip()
        if not stripped or stripped.startswith("#"):
            continue
        match = re.match(r"Include\s*=\s*(\S+)", stripped)
        if match:
            path = match.group(1)
            if not os.path.isabs(path):
                path = os.path.join("/etc", path)
            mirror = _first_server_in_mirrorlist(path)
            if mirror:
                return mirror
            continue
        match = re.match(r"Server\s*=\s*(\S+)", stripped)
        if match:
            return match.group(1)
    for path in (
        "/etc/pacman.d/cachyos-mirrorlist",
        "/etc/pacman.d/cachyos-v3-mirrorlist",
    ):
        mirror = _first_server_in_mirrorlist(path)
        if mirror:
            return mirror
    return "NIL"


def _num(value, default=0):
    try:
        return float(value)
    except (TypeError, ValueError):
        return default


def _device_type_label():
    raw = _read_text("/sys/class/dmi/id/chassis_type").strip()
    try:
        chassis = int(raw)
    except ValueError:
        chassis = None
    if chassis in {8, 9, 10, 14}:
        return "Laptop"
    if chassis in {30, 31, 32}:
        return "Tablet"
    if chassis in {3, 4, 5, 6, 7, 13, 15, 16, 35, 36}:
        return "Desktop"
    if chassis in {17, 23}:
        return "Server"
    return "Device"


def _device_name_text():
    name = _read_text("/sys/class/dmi/id/product_name").strip() or platform.node()
    version = (
        _read_text("/sys/class/dmi/id/product_version").strip()
        or _read_text("/sys/class/dmi/id/product_family").strip()
    )
    if name and version and version != name:
        return f"{name} ({version})"
    return name or "—"


def collect_overview_system_info():
    """Lightweight system summary for the Overview tab."""
    os_rel = _parse_os_release()
    os_name = (
        os_rel.get("PRETTY_NAME")
        or os_rel.get("NAME")
        or platform.system()
        or "Linux"
    )
    arch = platform.machine()
    return {
        "os": f"{os_name} {arch}".strip(),
        "device_label": _device_type_label(),
        "device": _device_name_text(),
        "kernel": f"{platform.system() or 'Linux'} {platform.release()}".strip(),
    }


def _detect_parent_terminal():
    pid = os.getpid()
    for _ in range(16):
        status = _read_text(f"/proc/{pid}/status")
        match = re.search(r"^PPid:\s+(\d+)", status, re.M)
        if not match:
            break
        ppid = int(match.group(1))
        if ppid <= 1:
            break
        comm = _read_text(f"/proc/{ppid}/comm").strip()
        if comm in TERMINAL_PROCESSES:
            return comm
        pid = ppid
    return ""


def _terminal_version(name):
    out = _run_capture([name, "--version"], timeout=1.5)
    first = out.splitlines()[0] if out else ""
    match = re.search(r"(\d+(?:\.\d+)+)", first)
    return match.group(1) if match else ""


def _native_terminal_text():
    name = _detect_parent_terminal()
    if not name:
        prog = os.environ.get("TERM_PROGRAM", "").strip()
        return prog
    display = TERMINAL_DISPLAY_NAMES.get(name, name)
    version = _terminal_version(name)
    return f"{display} {version}".strip()


def _native_shell_text():
    shell_path = os.environ.get("SHELL", "").strip()
    name = os.path.basename(shell_path) or "sh"
    out = _run_capture([shell_path or name, "--version"], timeout=1.5)
    first = out.splitlines()[0] if out else ""
    match = re.search(r"(\d+(?:\.\d+)+)", first)
    version = match.group(1) if match else ""
    return f"{name} {version}".strip()


def _format_uptime_ms(uptime_ms):
    if uptime_ms is None:
        return "—"
    total_minutes = max(0, int(_num(uptime_ms) // 60000))
    days, rem = divmod(total_minutes, 1440)
    hours, mins = divmod(rem, 60)
    parts = []
    if days:
        parts.append(f"{days} day" + ("" if days == 1 else "s"))
    if hours:
        parts.append(f"{hours} hour" + ("" if hours == 1 else "s"))
    if mins or not parts:
        parts.append(f"{mins} min" + ("" if mins == 1 else "s"))
    return ", ".join(parts)


def _fmt_bytes(value, digits=2):
    n = _num(value)
    units = ["B", "KiB", "MiB", "GiB", "TiB", "PiB"]
    idx = 0
    while abs(n) >= 1024 and idx < len(units) - 1:
        n /= 1024.0
        idx += 1
    if idx == 0:
        return f"{int(round(n))} {units[idx]}"
    return f"{n:.{digits}f} {units[idx]}"


def _fmt_disk_pair(used, total):
    total = _num(total)
    used = _num(used)
    if total <= 0:
        return "—"
    units = ["B", "KiB", "MiB", "GiB", "TiB", "PiB"]
    idx = 0
    scale = 1.0
    while total / scale >= 1024 and idx < len(units) - 1:
        scale *= 1024.0
        idx += 1
    pct = int(round((used / total) * 100)) if total else 0
    return (
        f"{used / scale:.2f} {units[idx]} / "
        f"{total / scale:.2f} {units[idx]} ({pct}%)"
    )


def _format_packages(result):
    if isinstance(result, dict):
        parts = []
        for key, value in result.items():
            if key == "all":
                continue
            try:
                count = int(value)
            except (TypeError, ValueError):
                continue
            if count > 0:
                parts.append(f"{count} ({key})")
        return ", ".join(parts)
    if isinstance(result, str):
        return result.strip()
    return ""


def _join_result_values(result, keys):
    if isinstance(result, str):
        return result.strip()
    if not isinstance(result, dict):
        return ""
    seen = []
    for key in keys:
        value = result.get(key)
        if isinstance(value, str):
            text = value.strip()
            if text and text not in seen:
                seen.append(text)
    return ", ".join(seen)


def _format_cpu(cpu):
    if not isinstance(cpu, dict):
        return ""
    name = str(cpu.get("cpu") or "").strip()
    if not name:
        return ""
    suffix = ""
    core_types = cpu.get("coreTypes")
    if isinstance(core_types, list):
        ordered = sorted(
            [
                item
                for item in core_types
                if isinstance(item, dict) and item.get("count")
            ],
            key=lambda item: _num(item.get("freq")),
            reverse=True,
        )
        if len(ordered) > 1:
            counts = [str(int(_num(item.get("count")))) for item in ordered]
            suffix = f" ({'+'.join(counts)})"
    text = f"{name}{suffix}"
    freq_obj = cpu.get("frequency")
    if isinstance(freq_obj, dict):
        freq = freq_obj.get("max") or freq_obj.get("base")
        if freq:
            hz = _num(freq)
            if hz >= 1000:
                text += f" @ {hz / 1000:.2f} GHz"
            elif hz > 0:
                text += f" @ {hz:.0f} MHz"
    return text


def _format_gpus(result):
    if isinstance(result, dict):
        items = [result]
    elif isinstance(result, list):
        items = [item for item in result if isinstance(item, dict)]
    else:
        return ""
    parts = []
    for gpu in items:
        vendor = str(gpu.get("vendor") or "").strip()
        name = str(gpu.get("name") or "").strip()
        if vendor and name and vendor.lower() not in name.lower():
            label = f"{vendor} {name}"
        else:
            label = name or vendor
        if not label:
            continue
        freq = gpu.get("frequency")
        if freq:
            mhz = _num(freq)
            if mhz >= 1000:
                label += f" @ {mhz / 1000:.2f} GHz"
            elif mhz > 0:
                label += f" @ {mhz:.0f} MHz"
        gpu_type = str(gpu.get("type") or "").strip()
        if gpu_type:
            label += f" [{gpu_type}]"
        parts.append(label)
    return " | ".join(parts)


def _format_display_piece(width, height, refresh, phys_w, phys_h, dtype):
    try:
        w = int(width)
        h = int(height)
    except (TypeError, ValueError):
        return ""
    if w <= 0 or h <= 0:
        return ""
    text = f"{w}x{h}"
    pw = _num(phys_w)
    ph = _num(phys_h)
    if pw > 0 and ph > 0:
        diag = math.sqrt(pw * pw + ph * ph) / 25.4
        if diag > 0:
            text += f' in {int(round(diag))}"'
    rr = _num(refresh)
    if rr > 0:
        text += f", {int(round(rr))} Hz"
    if dtype:
        type_text = str(dtype)
        type_text = {
            "Builtin": "Built-in",
            "BuiltIn": "Built-in",
            "Internal": "Built-in",
        }.get(type_text, type_text)
        text += f" [{type_text}]"
    return text


def _parse_fastfetch_json():
    fastfetch = shutil.which("fastfetch")
    if not fastfetch:
        return None
    # Ignore the user's fastfetch config: only machine facts are needed, and
    # custom/partial JSONC configs must never break the OS Information tab.
    out = _run_capture([fastfetch, "--config", "none", "--json"], timeout=5.0)
    if not out:
        return None
    try:
        data = json.loads(out)
    except ValueError:
        return None
    if not isinstance(data, list):
        return None
    by_type = {}
    for item in data:
        if isinstance(item, dict) and "result" in item and item.get("type"):
            by_type[item["type"]] = item["result"]
    return by_type


def _native_uptime_ms():
    raw = _read_text("/proc/uptime").strip().split()
    if not raw:
        return None
    try:
        return float(raw[0]) * 1000
    except ValueError:
        return None


def _native_packages_text():
    parts = []
    pacman_dir = "/var/lib/pacman/local"
    if os.path.isdir(pacman_dir):
        try:
            count = sum(
                1
                for entry in os.listdir(pacman_dir)
                if entry != "ALPM_DB_VERSION" and not entry.startswith(".")
            )
        except OSError:
            count = 0
        if count:
            parts.append(f"{count} (pacman)")
    if shutil.which("dpkg-query"):
        out = _run_capture(["dpkg-query", "-W", "-f=${Status}\n"], timeout=3.0)
        count = sum(1 for line in out.splitlines() if "install ok installed" in line)
        if count:
            parts.append(f"{count} (dpkg)")
    if shutil.which("rpm"):
        out = _run_capture(["rpm", "-qa"], timeout=3.0)
        count = sum(1 for line in out.splitlines() if line.strip())
        if count:
            parts.append(f"{count} (rpm)")
    return ", ".join(parts)


def _gsettings_get(schema, key):
    if not shutil.which("gsettings"):
        return ""
    out = _run_capture(["gsettings", "get", schema, key], timeout=1.5)
    return out.strip().strip("'\"")


def _gtk3_setting(key):
    path = os.path.expanduser("~/.config/gtk-3.0/settings.ini")
    for line in _read_text(path).splitlines():
        name, sep, value = line.partition("=")
        if sep and name.strip() == key:
            return value.strip()
    return ""


def _native_font_text():
    raw = _gtk3_setting("gtk-font-name")
    if not raw:
        raw = _gsettings_get("org.gnome.desktop.interface", "font-name")
    if not raw:
        return ""
    match = re.match(r"^(.*?)\s+(\d+(?:\.\d+)?)$", raw)
    if match:
        return f"{match.group(1)} ({match.group(2)}pt)"
    return raw


def _native_wm_text():
    desktop = os.environ.get("XDG_CURRENT_DESKTOP", "").strip()
    proto = os.environ.get("XDG_SESSION_TYPE", "").strip()
    proto_text = {"wayland": "Wayland", "x11": "X11"}.get(proto.lower(), proto.title())
    if shutil.which("hyprctl") and (
        "hyprland" in desktop.lower() or os.environ.get("HYPRLAND_INSTANCE_SIGNATURE")
    ):
        out = _run_capture(["hyprctl", "version"], timeout=2.0)
        first = out.splitlines()[0] if out else ""
        match = re.match(r"Hyprland\s+(\S+)", first)
        name = f"Hyprland {match.group(1)}" if match else "Hyprland"
    else:
        name = desktop.split(":")[0] if desktop else ""
    if not name:
        return ""
    if proto_text:
        return f"{name} ({proto_text})"
    return name


def _native_cpu_text():
    model = ""
    for line in _read_text("/proc/cpuinfo").splitlines():
        if line.lower().startswith("model name"):
            model = line.split(":", 1)[1].strip()
            break
    if not model:
        return ""
    max_khz = 0
    for path in glob.glob("/sys/devices/system/cpu/cpu*/cpufreq/cpuinfo_max_freq"):
        try:
            max_khz = max(max_khz, int(_read_text(path).strip() or 0))
        except ValueError:
            pass
    if max_khz:
        mhz = max_khz / 1000.0
        if mhz >= 1000:
            return f"{model} @ {mhz / 1000:.2f} GHz"
        return f"{model} @ {mhz:.0f} MHz"
    return model


def _native_gpu_text():
    if not shutil.which("lspci"):
        return ""
    out = _run_capture(["lspci"], timeout=2.0)
    parts = []
    for line in out.splitlines():
        lower = line.lower()
        if (
            "vga compatible controller" in lower
            or "3d controller" in lower
            or "display controller" in lower
        ):
            desc = line.split("controller:", 1)[-1].strip()
            if desc:
                parts.append(desc)
    return " | ".join(parts)


def _meminfo():
    values = {}
    for line in _read_text("/proc/meminfo").splitlines():
        key, _, rest = line.partition(":")
        fields = rest.strip().split()
        if fields:
            try:
                values[key.strip()] = int(fields[0]) * 1024
            except ValueError:
                pass
    return values


def _native_memory_text():
    mem = _meminfo()
    total = mem.get("MemTotal", 0)
    available = mem.get("MemAvailable", mem.get("MemFree", 0))
    if total <= 0:
        return ""
    used = max(0, total - available)
    pct = int(round(used / total * 100))
    return f"{_fmt_bytes(used)} / {_fmt_bytes(total)} ({pct}%)"


def _native_swap_text():
    mem = _meminfo()
    total = mem.get("SwapTotal", 0)
    free = mem.get("SwapFree", 0)
    if total <= 0:
        return "—"
    used = max(0, total - free)
    pct = int(round(used / total * 100))
    return f"{_fmt_bytes(used)} / {_fmt_bytes(total)} ({pct}%)"


def _native_disk_text():
    try:
        stat = os.statvfs("/")
    except OSError:
        return ""
    total = stat.f_blocks * stat.f_frsize
    free = stat.f_bavail * stat.f_frsize
    used = max(0, total - free)
    if total <= 0:
        return ""
    fs = ""
    for line in _read_text("/proc/mounts").splitlines():
        fields = line.split()
        if len(fields) >= 3 and fields[1] == "/":
            fs = fields[2]
            break
    text = _fmt_disk_pair(used, total)
    return f"{text} - {fs}" if fs else text


def _native_battery_text():
    parts = []
    for path in sorted(glob.glob("/sys/class/power_supply/BAT*")):
        cap = _read_text(os.path.join(path, "capacity")).strip()
        if not cap:
            continue
        try:
            cap_text = f"{int(round(float(cap)))}%"
        except ValueError:
            cap_text = cap
        status = _read_text(os.path.join(path, "status")).strip()
        if status:
            cap_text += f" [{status}]"
        parts.append(cap_text)
    return " | ".join(parts) if parts else "—"


def _native_ip_text():
    if shutil.which("ip"):
        out = _run_capture(
            ["ip", "-j", "-4", "addr", "show", "scope", "global"], timeout=1.5
        )
        if out:
            try:
                data = json.loads(out)
                for iface in data if isinstance(data, list) else []:
                    for addr in iface.get("addr_info") or []:
                        local = addr.get("local")
                        prefix = addr.get("prefixlen")
                        if local:
                            return f"{local}/{prefix}" if prefix is not None else local
            except ValueError:
                pass
        out = _run_capture(
            ["ip", "-4", "-o", "addr", "show", "scope", "global"], timeout=1.5
        )
        match = re.search(r"inet\s+(\d+\.\d+\.\d+\.\d+/\d+)", out)
        if match:
            return match.group(1)
    return "—"


def _looks_like_ip(token):
    token = str(token or "").strip("[]() ,;")
    if "%" in token:
        token = token.split("%", 1)[0]
    for family in (socket.AF_INET, socket.AF_INET6):
        try:
            socket.inet_pton(family, token)
            return True
        except OSError:
            pass
    return False


def _active_network_interface():
    if shutil.which("ip"):
        out = _run_capture(["ip", "-j", "route", "show", "default"], timeout=1.5)
        if out:
            try:
                routes = json.loads(out)
                for route in routes if isinstance(routes, list) else []:
                    if isinstance(route, dict) and route.get("dev"):
                        return str(route["dev"])
            except ValueError:
                pass
        out = _run_capture(["ip", "route", "show", "default"], timeout=1.5)
        match = re.search(r"\bdev\s+(\S+)", out)
        if match:
            return match.group(1)
    for line in _read_text("/proc/net/route").splitlines()[1:]:
        fields = line.split()
        if len(fields) >= 2 and fields[1] == "00000000":
            return fields[0]
    try:
        for name in sorted(os.listdir("/sys/class/net")):
            if name != "lo":
                return name
    except OSError:
        pass
    return ""


def _native_ipv6_text():
    addresses = []
    if shutil.which("ip"):
        out = _run_capture(
            ["ip", "-j", "-6", "addr", "show", "scope", "global"], timeout=1.5
        )
        if out:
            try:
                data = json.loads(out)
                for iface in data if isinstance(data, list) else []:
                    if iface.get("ifname") == "lo":
                        continue
                    for addr in iface.get("addr_info") or []:
                        local = addr.get("local")
                        if not local or local == "::1":
                            continue
                        prefix = addr.get("prefixlen")
                        text = (
                            f"{local}/{prefix}" if prefix is not None else str(local)
                        )
                        if text not in addresses:
                            addresses.append(text)
            except ValueError:
                pass
        if not addresses:
            out = _run_capture(
                ["ip", "-6", "-o", "addr", "show", "scope", "global"], timeout=1.5
            )
            for match in re.finditer(r"inet6\s+([0-9a-fA-F:]+/\d+)", out):
                value = match.group(1)
                if value != "::1/128" and value not in addresses:
                    addresses.append(value)
    return ", ".join(addresses) if addresses else "—"


def _native_gateway_text():
    gateways = []
    if shutil.which("ip"):
        for args in (
            ["ip", "-j", "route", "show", "default"],
            ["ip", "-j", "-6", "route", "show", "default"],
        ):
            out = _run_capture(args, timeout=1.5)
            if not out:
                continue
            try:
                routes = json.loads(out)
            except ValueError:
                continue
            for route in routes if isinstance(routes, list) else []:
                if not isinstance(route, dict):
                    continue
                gateway = route.get("gateway")
                if gateway and str(gateway) not in gateways:
                    gateways.append(str(gateway))
    if not gateways:
        for line in _read_text("/proc/net/route").splitlines()[1:]:
            fields = line.split()
            if len(fields) >= 3 and fields[1] == "00000000":
                try:
                    gateway = socket.inet_ntoa(
                        struct.pack("<L", int(fields[2], 16))
                    )
                except (OSError, ValueError, struct.error):
                    continue
                if gateway != "0.0.0.0" and gateway not in gateways:
                    gateways.append(gateway)
    return ", ".join(gateways) if gateways else "—"


def _native_dns_text():
    servers = []

    def _add(value):
        token = str(value or "").strip("[]() ,;")
        if "%" in token:
            token = token.split("%", 1)[0]
        if _looks_like_ip(token) and token not in servers:
            servers.append(token)

    if shutil.which("resolvectl"):
        out = _run_capture(["resolvectl", "dns"], timeout=1.5)
        for line in out.splitlines():
            for token in line.replace(":", " ").split():
                if _looks_like_ip(token):
                    _add(token)
    if not servers:
        for line in _read_text("/etc/resolv.conf").splitlines():
            stripped = line.strip()
            if not stripped or stripped.startswith("#"):
                continue
            fields = stripped.split()
            if len(fields) >= 2 and fields[0] == "nameserver":
                _add(fields[1])
    return ", ".join(servers) if servers else "—"


def _native_mac_text(iface=None):
    iface = iface or _active_network_interface()
    if not iface:
        return "—"
    mac = _read_text(f"/sys/class/net/{iface}/address").strip()
    if not mac or mac == "00:00:00:00:00:00":
        return "—"
    return mac


def _is_wireless_interface(iface):
    if not iface:
        return False
    base = f"/sys/class/net/{iface}"
    if os.path.isdir(os.path.join(base, "wireless")):
        return True
    if os.path.isdir(os.path.join(base, "phy80211")):
        return True
    for line in _read_text("/proc/net/wireless").splitlines():
        if line.strip().startswith(f"{iface}:"):
            return True
    return False


def _wireless_interface():
    active = _active_network_interface()
    if active and _is_wireless_interface(active):
        return active
    try:
        for name in sorted(os.listdir("/sys/class/net")):
            if name != "lo" and _is_wireless_interface(name):
                return name
    except OSError:
        pass
    return ""


def _parse_bitrate_mbps(text):
    match = re.search(r"([\d.]+)\s*(K|M|G)?Bit/s", text)
    if not match:
        return 0.0
    value = _num(match.group(1))
    unit = match.group(2) or ""
    if unit == "K":
        value /= 1000.0
    elif unit == "G":
        value *= 1000.0
    return value


def _iw_link_info(iface):
    info = {
        "ssid": "",
        "freq": 0.0,
        "signal_dbm": None,
        "rx_mbps": 0.0,
        "tx_mbps": 0.0,
    }
    if not iface or not shutil.which("iw"):
        return info
    out = _run_capture(["iw", "dev", iface, "link"], timeout=1.5)
    for line in out.splitlines():
        stripped = line.strip()
        if stripped.startswith("SSID:"):
            info["ssid"] = stripped.split(":", 1)[1].strip()
        elif stripped.startswith("freq:"):
            try:
                info["freq"] = float(stripped.split(":", 1)[1].split()[0])
            except (IndexError, ValueError):
                pass
        elif stripped.startswith("signal:"):
            match = re.search(r"(-?\d+(?:\.\d+)?)\s*dBm", stripped)
            if match:
                try:
                    info["signal_dbm"] = float(match.group(1))
                except ValueError:
                    pass
        elif stripped.startswith("rx bitrate:"):
            info["rx_mbps"] = _parse_bitrate_mbps(stripped)
        elif stripped.startswith("tx bitrate:"):
            info["tx_mbps"] = _parse_bitrate_mbps(stripped)
    return info


def _band_label(freq):
    if freq <= 0:
        return ""
    if freq < 3000:
        return "2.4 GHz"
    if freq < 5925:
        return "5 GHz"
    return "6 GHz"


def _signal_quality(dbm):
    if dbm is None:
        return None
    quality = int(round(2 * (dbm + 100)))
    return max(0, min(100, quality))


def _native_wifi_text(iface=None):
    iface = iface or _wireless_interface()
    if not iface:
        return "—"
    info = _iw_link_info(iface)
    ssid = info.get("ssid") or ""
    freq = info.get("freq") or 0.0
    signal_dbm = info.get("signal_dbm")
    if not ssid and shutil.which("nmcli"):
        out = _run_capture(
            ["nmcli", "-t", "-f", "IN-USE,SSID,SIGNAL,FREQ,RATE", "dev", "wifi"],
            timeout=1.5,
        )
        for line in out.splitlines():
            if not line.startswith("*:"):
                continue
            fields = re.split(r"(?<!\\):", line)
            if len(fields) < 5:
                continue
            ssid = fields[1].replace("\\:", ":")
            try:
                signal = float(fields[2])
                signal_dbm = (signal / 2.0) - 100.0
            except ValueError:
                pass
            match = re.search(r"([\d.]+)", fields[3])
            if match:
                mhz = _num(match.group(1))
                freq = mhz if mhz > 0 else freq
            break
    if not ssid:
        return "Not connected"
    parts = [ssid]
    band = _band_label(freq)
    if band:
        parts.append(band)
    quality = _signal_quality(signal_dbm)
    if quality is not None:
        parts.append(f"{quality}% ({int(round(signal_dbm))} dBm)")
    return " · ".join(parts)


def _format_link_speed(mbps):
    if mbps <= 0:
        return "—"
    if mbps >= 1000:
        value = mbps / 1000.0
        return f"{value:.2f}".rstrip("0").rstrip(".") + " Gbps"
    return f"{mbps:.1f}".rstrip("0").rstrip(".") + " Mbps"


def _native_link_text(iface=None):
    iface = iface or _active_network_interface()
    if not iface:
        return "—"
    if _is_wireless_interface(iface):
        info = _iw_link_info(iface)
        mbps = info.get("rx_mbps") or info.get("tx_mbps") or 0.0
        if mbps > 0:
            return _format_link_speed(mbps)
    speed_raw = _read_text(f"/sys/class/net/{iface}/speed").strip()
    try:
        speed = float(speed_raw)
    except ValueError:
        speed = 0.0
    if speed > 0:
        return _format_link_speed(speed)
    if shutil.which("ethtool"):
        out = _run_capture(["ethtool", iface], timeout=1.5)
        match = re.search(r"Speed:\s*(\d+)\s*Mb/s", out)
        if match:
            return _format_link_speed(float(match.group(1)))
    return "—"


def _native_display_text():
    desktop = os.environ.get("XDG_CURRENT_DESKTOP", "").lower()
    if shutil.which("hyprctl") and (
        "hyprland" in desktop or os.environ.get("HYPRLAND_INSTANCE_SIGNATURE")
    ):
        out = _run_capture(["hyprctl", "monitors", "-j"], timeout=2.0)
        if out:
            try:
                monitors = json.loads(out)
            except ValueError:
                monitors = []
            parts = []
            for monitor in monitors if isinstance(monitors, list) else []:
                if not isinstance(monitor, dict) or monitor.get("disabled"):
                    continue
                name = str(monitor.get("name") or "")
                dtype = (
                    "Builtin"
                    if name.startswith(("eDP", "DSI", "LVDS"))
                    else "External"
                )
                piece = _format_display_piece(
                    monitor.get("width"),
                    monitor.get("height"),
                    monitor.get("refreshRate"),
                    monitor.get("physicalWidth"),
                    monitor.get("physicalHeight"),
                    dtype,
                )
                if piece:
                    parts.append(piece)
            if parts:
                return " | ".join(parts)
    return "—"


def _native_locale_text():
    for key in ("LC_ALL", "LC_MESSAGES", "LANG"):
        value = os.environ.get(key, "").strip()
        if value:
            return value.split(".", 1)[0].split("@", 1)[0] or value
    return "—"


def collect_system_info():
    """Collect system details, classified like fastfetch sections."""
    os_rel = _parse_os_release()
    by_type = _parse_fastfetch_json() or {}

    # SYSTEM
    system = []
    os_obj = by_type.get("OS") if isinstance(by_type.get("OS"), dict) else {}
    kernel_obj = by_type.get("Kernel") if isinstance(by_type.get("Kernel"), dict) else {}
    os_name = (
        os_obj.get("prettyName")
        or os_obj.get("name")
        or os_rel.get("PRETTY_NAME")
        or os_rel.get("NAME")
        or platform.system()
        or "Linux"
    )
    arch = kernel_obj.get("architecture") or platform.machine()
    system.append(("OS", f"{os_name} {arch}".strip()))

    host_obj = by_type.get("Host") if isinstance(by_type.get("Host"), dict) else {}
    host_name = str(host_obj.get("name") or "").strip()
    host_version = str(
        host_obj.get("version") or host_obj.get("family") or ""
    ).strip()
    if not host_name:
        host_name = (
            _read_text("/sys/class/dmi/id/product_name").strip()
            or platform.node()
        )
    if not host_version:
        host_version = (
            _read_text("/sys/class/dmi/id/product_version").strip()
            or _read_text("/sys/class/dmi/id/product_family").strip()
        )
    device_label = _device_type_label()
    device_value = host_name or "—"
    if host_name and host_version and host_version != host_name:
        device_value = f"{host_name} ({host_version})"
    system.append((device_label, device_value))

    kernel_name = kernel_obj.get("name") or platform.system() or "Linux"
    kernel_release = kernel_obj.get("release") or platform.release()
    system.append(("Kernel", f"{kernel_name} {kernel_release}".strip()))

    uptime_obj = by_type.get("Uptime")
    if isinstance(uptime_obj, dict) and uptime_obj.get("uptime") is not None:
        uptime_ms = _num(uptime_obj.get("uptime"))
    else:
        uptime_ms = _native_uptime_ms()
    system.append(("Uptime", _format_uptime_ms(uptime_ms)))

    packages_text = _format_packages(by_type.get("Packages"))
    if not packages_text:
        packages_text = _native_packages_text()
    system.append(("Packages", packages_text or "—"))

    # DESKTOP
    desktop = []
    wm_obj = by_type.get("WM")
    wm_text = ""
    if isinstance(wm_obj, dict):
        wm_name = str(wm_obj.get("prettyName") or wm_obj.get("processName") or "").strip()
        wm_version = str(wm_obj.get("version") or "").strip()
        wm_proto = str(wm_obj.get("protocolName") or "").strip()
        wm_text = " ".join(part for part in (wm_name, wm_version) if part)
        if wm_proto and wm_text:
            wm_text += f" ({wm_proto})"
    if not wm_text:
        wm_text = _native_wm_text()
    desktop.append(("WM", wm_text or "—"))

    theme_text = _join_result_values(by_type.get("Theme"), ("theme2", "theme1"))
    if not theme_text:
        theme_text = (
            _gsettings_get("org.gnome.desktop.interface", "gtk-theme")
            or _gtk3_setting("gtk-theme-name")
        )
    desktop.append(("Theme", theme_text or "—"))

    icons_text = _join_result_values(by_type.get("Icons"), ("icons2", "icons1"))
    if not icons_text:
        icons_text = (
            _gsettings_get("org.gnome.desktop.interface", "icon-theme")
            or _gtk3_setting("gtk-icon-theme-name")
        )
    desktop.append(("Icons", icons_text or "—"))

    font_obj = by_type.get("Font")
    font_text = ""
    if isinstance(font_obj, dict):
        font_text = str(font_obj.get("display") or "").strip()
        if not font_text:
            fonts = font_obj.get("fonts") or []
            if isinstance(fonts, list):
                seen = []
                for item in fonts:
                    if isinstance(item, str) and item.strip() and item.strip() not in seen:
                        seen.append(item.strip())
                font_text = ", ".join(seen)
    elif isinstance(font_obj, str):
        font_text = font_obj.strip()
    if not font_text:
        font_text = _native_font_text()
    desktop.append(("Font", font_text or "—"))

    terminal_text = _native_terminal_text()
    if not terminal_text:
        term_obj = by_type.get("Terminal")
        if isinstance(term_obj, dict):
            term_name = str(
                term_obj.get("prettyName") or term_obj.get("processName") or ""
            ).strip()
            term_version = str(term_obj.get("version") or "").strip()
            if term_name and term_name not in TERMINAL_IGNORED:
                terminal_text = f"{term_name} {term_version}".strip()
    desktop.append(("Terminal", terminal_text or "—"))

    shell_text = ""
    shell_obj = by_type.get("Shell")
    if isinstance(shell_obj, dict):
        shell_name = str(
            shell_obj.get("prettyName") or shell_obj.get("exeName") or ""
        ).strip()
        shell_version = str(shell_obj.get("version") or "").strip()
        # When launched from the GTK app, fastfetch may report the Python
        # parent as the shell; fall back to $SHELL in that case.
        if shell_name and shell_name not in TERMINAL_IGNORED:
            shell_text = f"{shell_name} {shell_version}".strip()
    if not shell_text:
        shell_text = _native_shell_text()
    desktop.append(("Shell", shell_text or "—"))

    locale_obj = by_type.get("Locale")
    if isinstance(locale_obj, str):
        locale_text = locale_obj.strip()
    else:
        locale_text = _native_locale_text()
    desktop.append(("Locale", locale_text or "—"))

    # HARDWARE
    hardware = []
    cpu_text = _format_cpu(by_type.get("CPU"))
    if not cpu_text:
        cpu_text = _native_cpu_text()
    hardware.append(("CPU", cpu_text or "—"))

    gpu_text = _format_gpus(by_type.get("GPU"))
    if not gpu_text:
        gpu_text = _native_gpu_text()
    hardware.append(("GPU", gpu_text or "—"))

    mem_obj = by_type.get("Memory")
    mem_text = ""
    if isinstance(mem_obj, dict):
        total = _num(mem_obj.get("total"))
        used = _num(mem_obj.get("used"))
        if total > 0:
            pct = int(round(used / total * 100))
            mem_text = f"{_fmt_bytes(used)} / {_fmt_bytes(total)} ({pct}%)"
    if not mem_text:
        mem_text = _native_memory_text()
    hardware.append(("RAM", mem_text or "—"))

    swap_obj = by_type.get("Swap")
    swap_text = ""
    if isinstance(swap_obj, list) and swap_obj:
        swap_used = sum(
            _num(item.get("used"))
            for item in swap_obj
            if isinstance(item, dict)
        )
        swap_total = sum(
            _num(item.get("total"))
            for item in swap_obj
            if isinstance(item, dict)
        )
        if swap_total > 0:
            pct = int(round(swap_used / swap_total * 100))
            swap_text = (
                f"{_fmt_bytes(swap_used)} / {_fmt_bytes(swap_total)} ({pct}%)"
            )
    if not swap_text:
        swap_text = _native_swap_text()
    hardware.append(("Swap", swap_text or "—"))

    disk_obj = by_type.get("Disk")
    disk_text = ""
    if isinstance(disk_obj, list) and disk_obj:
        disks = [item for item in disk_obj if isinstance(item, dict)]
        root_disk = next(
            (item for item in disks if item.get("mountpoint") == "/"),
            disks[0] if disks else None,
        )
        if root_disk:
            byte_info = root_disk.get("bytes") or {}
            total = _num(byte_info.get("total"))
            free = _num(byte_info.get("free"))
            used = max(0, total - free)
            fs = str(root_disk.get("filesystem") or "").strip()
            if total > 0:
                disk_text = _fmt_disk_pair(used, total)
                if fs:
                    disk_text += f" - {fs}"
    if not disk_text:
        disk_text = _native_disk_text()
    hardware.append(("Disk", disk_text or "—"))

    battery_obj = by_type.get("Battery")
    battery_text = ""
    if isinstance(battery_obj, list) and battery_obj:
        parts = []
        for item in battery_obj:
            if not isinstance(item, dict) or item.get("capacity") is None:
                continue
            try:
                cap_text = f"{int(round(float(item.get('capacity'))))}%"
            except (TypeError, ValueError):
                cap_text = str(item.get("capacity"))
            status = item.get("status")
            if isinstance(status, list):
                status_text = ", ".join(str(s) for s in status if s)
            elif status:
                status_text = str(status)
            else:
                status_text = ""
            if status_text:
                cap_text += f" [{status_text}]"
            parts.append(cap_text)
        battery_text = " | ".join(parts)
    if not battery_text:
        battery_text = _native_battery_text()
    hardware.append(("Battery", battery_text or "—"))

    display_obj = by_type.get("Display")
    display_text = ""
    if isinstance(display_obj, list) and display_obj:
        parts = []
        for item in display_obj:
            if not isinstance(item, dict):
                continue
            output = item.get("output") if isinstance(item.get("output"), dict) else {}
            physical = item.get("physical") if isinstance(item.get("physical"), dict) else {}
            piece = _format_display_piece(
                output.get("width"),
                output.get("height"),
                output.get("refreshRate"),
                physical.get("width"),
                physical.get("height"),
                item.get("type"),
            )
            if piece:
                parts.append(piece)
        display_text = " | ".join(parts)
    if not display_text:
        display_text = _native_display_text()
    hardware.append(("Display", display_text or "—"))

    # NETWORK
    network = []
    ip_obj = by_type.get("LocalIp")
    ip_text = ""
    if isinstance(ip_obj, str):
        ip_text = ip_obj.strip()
    elif isinstance(ip_obj, list) and ip_obj:
        entries = [item for item in ip_obj if isinstance(item, dict)]
        chosen = None
        for entry in entries:
            default_route = entry.get("defaultRoute") or {}
            if (
                isinstance(default_route, dict)
                and default_route.get("ipv4")
                and entry.get("ipv4")
            ):
                chosen = entry
                break
        if chosen is None:
            chosen = next((entry for entry in entries if entry.get("ipv4")), None)
        if chosen is None and entries:
            chosen = entries[0]
        if chosen:
            ip_text = str(chosen.get("ipv4") or chosen.get("ipv6") or "").strip()
        if not ip_text:
            parts = []
            for entry in entries:
                addr = entry.get("ipv4") or entry.get("ipv6")
                if addr:
                    parts.append(str(addr))
            ip_text = ", ".join(parts)
    if not ip_text:
        ip_text = _native_ip_text()
    network.append(("IP", ip_text or "—"))
    network.append(("IPv6", _native_ipv6_text()))
    network.append(("Gateway", _native_gateway_text()))
    network.append(("DNS", _native_dns_text()))
    network.append(("MAC", _native_mac_text()))
    network.append(("Wi-Fi", _native_wifi_text()))
    network.append(("Link", _native_link_text()))
    network.append(("Mirrors", _current_arch_mirror(os_rel)))

    sections = [
        ("SYSTEM", "system", system),
        ("DESKTOP", "desktop", desktop),
        ("HARDWARE", "hardware", hardware),
        ("NETWORK", "network", network),
    ]
    return {
        "os": system[0][1],
        "device_label": device_label,
        "device": device_value,
        "kernel": system[2][1],
        "sections": sections,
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
# Log briefing (mirrors crates/devtrace-ai/src/brief.rs)
# ---------------------------------------------------------------------------

BIG_LOG_CHARS = 1200
BIG_LOG_LINES = 25
BRIEF_LINE_CHARS = 140
MIN_BRIEF_LINES = 5
MAX_BRIEF_LINES = 7

_RELEVANT_LOG_KEYWORDS = (
    "error", "fail", "fatal", "panic", "exception", "traceback", "critical",
    "warn", "denied", "refused", "timeout", "timed out", "unable", "cannot",
    "can't", "segfault", "segmentation", "oom", "out of memory", "killed",
    "not found", "no such", "corrupt", "broken", "invalid", "unavailable",
    "unresolved", "dependency", "caused by", "errno", "exit code", "exited",
    "crash", "abort", "assert", "overflow", "permission", "authentication",
    "disconnect", "reset by peer", "busy", "unsupported", "missing", "syntax",
    "unhandled", "backtrace", "fault", "i/o error", "read-only",
)

_ANSI_ESCAPE_RE = re.compile(r"\x1b\[[0-?]*[ -/]*[@-~]")
_SEPARATOR_RE = re.compile(r"^[\s\-=_*#~+|.]+$")


def is_big_log(message):
    """Return True when a log message is large enough to be shortened."""
    text = str(message or "")
    if len(text) > BIG_LOG_CHARS:
        return True
    return text.count("\n") + 1 > BIG_LOG_LINES


def _looks_like_relevant_log_line(line):
    lower = str(line or "").lower()
    return any(keyword in lower for keyword in _RELEVANT_LOG_KEYWORDS)


def _strip_log_ansi(text):
    cleaned = _ANSI_ESCAPE_RE.sub("", str(text or ""))
    cleaned = cleaned.replace("\r", "\n").replace("\t", " ")
    return "".join(
        ch for ch in cleaned
        if ch == "\n" or (ord(ch) >= 32 and ord(ch) != 127)
    )


def _truncate_chars(text, max_chars):
    text = str(text or "")
    if max_chars <= 0:
        return ""
    if len(text) <= max_chars:
        return text
    if max_chars <= 1:
        return "…"
    return text[: max_chars - 1] + "…"


def _keyword_position(line):
    lower = str(line or "").lower()
    best = None
    for keyword in _RELEVANT_LOG_KEYWORDS:
        idx = lower.find(keyword)
        if idx != -1 and (best is None or idx < best):
            best = idx
    return best


def _smart_log_line(line, max_chars=BRIEF_LINE_CHARS):
    line = str(line or "")
    if len(line) <= max_chars:
        return line
    max_chars = max(max_chars, 32)
    chars = list(line)
    pos = _keyword_position(line)
    if pos is not None:
        if pos < max(0, max_chars - 16):
            return _truncate_chars(line, max_chars)
        budget = max(0, max_chars - 2)
        start = max(0, pos - budget // 3)
        end = min(len(chars), start + budget)
        out = ("…" if start > 0 else "") + "".join(chars[start:end])
        if end < len(chars):
            out += "…"
        return out
    marker = " … "
    available = max(0, max_chars - len(marker))
    head = available // 2
    tail = available - head
    return "".join(chars[:head]) + marker + "".join(chars[len(chars) - tail:])


def _spread_indices(indices, count):
    if len(indices) <= count:
        return list(indices)
    if count <= 1:
        return list(indices[:1])
    out = []
    last = len(indices) - 1
    for slot in range(count):
        pos = slot * last // (count - 1)
        idx = indices[pos]
        if not out or out[-1] != idx:
            out.append(idx)
    return out


def _choose_log_indices(lines):
    """Pick 5–7 line indices, prioritising relevant lines and nearby context."""
    line_count = len(lines)
    relevant = []
    seen_relevant = set()
    for idx, line in enumerate(lines):
        if _looks_like_relevant_log_line(line):
            key = line.lower()
            if key not in seen_relevant:
                seen_relevant.add(key)
                relevant.append(idx)

    if not relevant:
        return _spread_indices(list(range(line_count)), MIN_BRIEF_LINES)

    chosen = _spread_indices(relevant, MAX_BRIEF_LINES)
    if len(chosen) >= MIN_BRIEF_LINES:
        return chosen

    anchors = list(chosen)
    seen_text = {lines[idx].lower() for idx in chosen}
    candidates = []
    for idx in range(line_count):
        if idx in chosen:
            continue
        dist = min(abs(anchor - idx) for anchor in anchors)
        candidates.append((dist, idx))
    candidates.sort()

    for _dist, idx in candidates:
        if len(chosen) >= MIN_BRIEF_LINES:
            break
        key = lines[idx].lower()
        if key not in seen_text:
            seen_text.add(key)
            chosen.append(idx)
    for _dist, idx in candidates:
        if len(chosen) >= MIN_BRIEF_LINES:
            break
        if idx not in chosen:
            chosen.append(idx)
    return sorted(chosen)


def _chunk_big_log_line(line):
    if len(line) <= BRIEF_LINE_CHARS:
        return [line]
    target = MIN_BRIEF_LINES * BRIEF_LINE_CHARS
    pos = _keyword_position(line)
    if pos is not None:
        desired = max(0, pos - target // 2)
        max_start = max(0, len(line) - target)
        start = min(desired, max_start)
    else:
        start = 0
    end = min(len(line), start + target)
    chunks = []
    cursor = start
    while cursor < end and len(chunks) < MAX_BRIEF_LINES:
        chunk_end = min(end, cursor + BRIEF_LINE_CHARS)
        chunk = line[cursor:chunk_end]
        if cursor == start and start > 0:
            chunk = "…" + chunk
        if chunk_end == end and end < len(line):
            chunk = chunk + "…"
        chunk = _truncate_chars(chunk, BRIEF_LINE_CHARS)
        if chunk.strip():
            chunks.append(chunk)
        cursor = chunk_end
    if not chunks:
        chunks.append(_truncate_chars(line, BRIEF_LINE_CHARS))
    return chunks


def brief_log_message(message):
    """Condense a big log to a 5–7 line relevant excerpt; small logs unchanged."""
    text = str(message or "")
    if not is_big_log(text):
        return text

    cleaned = _strip_log_ansi(text)
    total_chars = len(text)
    raw_lines = cleaned.split("\n")
    lines = [
        line.strip() for line in raw_lines
        if line.strip() and not _SEPARATOR_RE.match(line.strip())
    ]
    total_lines = max(1, len(lines))

    if len(lines) < MIN_BRIEF_LINES:
        kept = _chunk_big_log_line(" ".join(lines))
    else:
        kept = [
            _smart_log_line(lines[idx], BRIEF_LINE_CHARS)
            for idx in _choose_log_indices(lines)
        ]

    note = (
        f" [condensed log: {len(kept)} of {total_lines} lines kept, "
        f"{total_chars} chars total]"
    )
    if not kept:
        return f"[condensed log: 0 of {total_lines} lines kept]"
    body = "\n".join(kept)
    return f"{body}{note}"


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


def _model_completion_match(completion, key, it, _user_data=None):
    """Case-insensitive substring match for the API model search field."""
    store = completion.get_model()
    try:
        value = store.get_value(it, 0) or ""
    except TypeError:
        return False
    return str(key).lower() in str(value).lower()


def set_pointer_cursor(widget):
    def _on_realize(w):
        win = w.get_window()
        if win is not None:
            cursor = Gdk.Cursor.new_from_name(w.get_display(), "pointer")
            if cursor is not None:
                win.set_cursor(cursor)

    widget.connect("realize", _on_realize)


# ---------------------------------------------------------------------------
# Strictly valid GTK3 CSS for the DevTrace dark theme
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

headerbar button.sidebar-toggle {
    background-image: none;
    background-color: rgba(255, 255, 255, 0.05);
    color: #e6e6ef;
    border: 1px solid rgba(255, 255, 255, 0.12);
    border-radius: 7px;
    box-shadow: none;
    padding: 4px 10px;
    margin-right: 4px;
    font-size: 12px;
}

headerbar button.sidebar-toggle:hover {
    background-color: rgba(187, 134, 252, 0.16);
    border-color: rgba(187, 134, 252, 0.45);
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

.success-note {
    background-color: rgba(163, 230, 53, 0.10);
    border: 1px solid rgba(163, 230, 53, 0.40);
    border-radius: 8px;
    padding: 12px 16px;
    color: #a3e635;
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

.stat-card.kernel {
    border-left: 4px solid #f97316;
    background-color: rgba(249, 115, 22, 0.08);
    border-color: rgba(249, 115, 22, 0.30);
    border-left-color: #f97316;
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

/* AI prompt input - mirrors the entry field look (rounding, border, focus) */
.prompt-frame {
    background-color: #181828;
    border: 1px solid rgba(255, 255, 255, 0.14);
    border-radius: 8px;
}

.prompt-frame.focused {
    border-color: #bb86fc;
}

textview.prompt-input,
textview.prompt-input text {
    background-color: transparent;
    background-image: none;
    color: #e6e6ef;
    font-family: 'Noto Sans', 'Open Sans', 'Cantarell', 'DejaVu Sans', sans-serif;
    font-size: 13px;
    caret-color: #bb86fc;
}

/* System / OS information */
.osinfo-panel {
    border-left-width: 4px;
    border-left-style: solid;
}

.osinfo-panel.system {
    border-left-color: #bb86fc;
    background-color: rgba(187, 134, 252, 0.05);
}

.osinfo-panel.desktop {
    border-left-color: #a3e635;
    background-color: rgba(163, 230, 53, 0.05);
}

.osinfo-panel.hardware {
    border-left-color: #eab308;
    background-color: rgba(234, 179, 8, 0.05);
}

.osinfo-panel.network {
    border-left-color: #38bdf8;
    background-color: rgba(56, 189, 248, 0.05);
}

.osinfo-heading {
    font-size: 11px;
    font-weight: 700;
    letter-spacing: 1.2px;
}

.osinfo-heading.system { color: #bb86fc; }
.osinfo-heading.desktop { color: #a3e635; }
.osinfo-heading.hardware { color: #eab308; }
.osinfo-heading.network { color: #38bdf8; }

.osinfo-label {
    font-size: 12px;
    font-weight: 600;
}

.osinfo-label.system { color: #bb86fc; }
.osinfo-label.desktop { color: #a3e635; }
.osinfo-label.hardware { color: #eab308; }
.osinfo-label.network { color: #38bdf8; }

.osinfo-arrow {
    color: rgba(255, 255, 255, 0.35);
    font-size: 12px;
}

.osinfo-value {
    color: #e6e6ef;
    font-size: 13px;
}

separator.osinfo-sep {
    background-color: rgba(255, 255, 255, 0.08);
    min-height: 1px;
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
        ("osinfo", "OS Information"),
        ("incidents", "Incidents"),
        ("kernel", "Kernel"),
        ("logs", "Log Explorer"),
        ("ai", "AI Investigation"),
        ("api", "API"),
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
        self.expanded_incidents = set()
        self.expanded_kernel_events = set()
        self.shortened_incident_logs = set()
        self.expanded_timeline_logs = set()
        self.shortened_kernel_logs = set()
        self.logs_shorten_big = False
        self.sidebar_collapsed = False
        self._log_events = []
        self.ai_full_log_keys = set()
        self.incident_search_matches = None
        self.incident_results = []
        self.kernel_events = []
        self.selected_kernel_event = None
        self.overview_detail_kind = None
        self.api_available_models = []
        self._last_effective_provider = ""
        self.monitoring_enabled = False
        self.autostart_enabled = False
        self.nav_buttons = {}
        self.current_section = "overview"
        self.one_line_fix_text = ""
        self._logs_loaded = False
        self._investigating = False
        self._provider_key_saved = False
        self._provider_saved_provider = ""
        self._api_combo_updating = False
        self._api_models_updating = False
        self._api_fetching = False
        self._api_generation = 0
        self._osinfo_refreshing = False
        self._osinfo_signature = None
        self.osinfo_value_labels = {}

        # Dark titlebar
        header = Gtk.HeaderBar()
        header.set_title("DevTrace")
        header.set_subtitle("Linux Diagnostics")
        header.set_show_close_button(True)

        self.sidebar_toggle_btn = Gtk.Button(label="☰  Hide sidebar")
        self.sidebar_toggle_btn.set_tooltip_text("Collapse the navigation sidebar")
        self.sidebar_toggle_btn.get_style_context().add_class("sidebar-toggle")
        self.sidebar_toggle_btn.connect("clicked", lambda _b: self._toggle_sidebar())
        set_pointer_cursor(self.sidebar_toggle_btn)
        header.pack_start(self.sidebar_toggle_btn)
        self.set_titlebar(header)

        # Root layout: Sidebar + Main Area
        root = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=0)
        root.get_style_context().add_class("app-root")
        self.add(root)

        self.sidebar = self._build_sidebar()
        root.pack_start(self.sidebar, False, False, 0)

        self.stack = Gtk.Stack()
        self.stack.set_transition_type(Gtk.StackTransitionType.CROSSFADE)
        self.stack.set_transition_duration(120)
        self.stack.get_style_context().add_class("main-stack")

        self.stack.add_named(self._wrap_scroll(self._build_overview_page()), "overview")
        self.stack.add_named(self._wrap_scroll(self._build_osinfo_page()), "osinfo")
        self.stack.add_named(self._wrap_scroll(self._build_incidents_page()), "incidents")
        self.stack.add_named(self._wrap_scroll(self._build_kernel_page()), "kernel")
        self.stack.add_named(self._wrap_scroll(self._build_logs_page()), "logs")
        self.stack.add_named(self._wrap_scroll(self._build_ai_page()), "ai")
        self.stack.add_named(self._wrap_scroll(self._build_api_page()), "api")
        self.stack.add_named(self._wrap_scroll(self._build_history_page()), "history")

        root.pack_start(self.stack, True, True, 0)

        self.show_all()
        self._switch_section("overview")

        # Initial load + periodic overview (10s) and OS info (3s) refresh
        GLib.timeout_add(80, self._initial_load)
        GLib.timeout_add_seconds(10, self._periodic_refresh)
        GLib.timeout_add_seconds(3, self._periodic_osinfo_refresh)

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

    def _toggle_sidebar(self):
        self.sidebar_collapsed = not self.sidebar_collapsed
        if self.sidebar_collapsed:
            self.sidebar.hide()
            self.sidebar_toggle_btn.set_label("☰  Show sidebar")
            self.sidebar_toggle_btn.set_tooltip_text("Expand the navigation sidebar")
        else:
            self.sidebar.show_all()
            self.sidebar_toggle_btn.set_label("☰  Hide sidebar")
            self.sidebar_toggle_btn.set_tooltip_text("Collapse the navigation sidebar")

    def _switch_section(self, key):
        self.current_section = key
        for k, btn in self.nav_buttons.items():
            ctx = btn.get_style_context()
            if k == key:
                ctx.add_class("active")
            else:
                ctx.remove_class("active")
        self.stack.set_visible_child_name(key)

        if key == "logs":
            if not self._logs_loaded:
                self._logs_loaded = True
            self.load_logs()
        elif key == "kernel":
            self.load_kernel_events()
        elif key == "ai":
            self._refresh_ai_picker()
            self._render_ai_selected()
        elif key == "api":
            self.load_provider_config()
        elif key == "history":
            self.load_history()
        elif key == "osinfo":
            self.refresh_osinfo()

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

    def _make_info_rows_grid(self, rows, css_class, store=None):
        grid = Gtk.Grid(column_spacing=8, row_spacing=8)
        grid.set_hexpand(True)
        for idx, (label, value) in enumerate(rows):
            name = Gtk.Label(label=str(label))
            name.set_halign(Gtk.Align.END)
            name.set_valign(Gtk.Align.START)
            name_ctx = name.get_style_context()
            name_ctx.add_class("osinfo-label")
            name_ctx.add_class(css_class)

            arrow = Gtk.Label(label="➜")
            arrow.set_valign(Gtk.Align.START)
            arrow.get_style_context().add_class("osinfo-arrow")

            val_text = "—" if value in (None, "") else str(value)
            val = Gtk.Label(label=val_text)
            val.set_halign(Gtk.Align.START)
            val.set_xalign(0.0)
            val.set_hexpand(True)
            val.set_line_wrap(True)
            val.set_line_wrap_mode(Pango.WrapMode.WORD_CHAR)
            val.set_selectable(True)
            val.get_style_context().add_class("osinfo-value")
            if store is not None:
                store[(css_class, str(label))] = val

            grid.attach(name, 0, idx, 1, 1)
            grid.attach(arrow, 1, idx, 1, 1)
            grid.attach(val, 2, idx, 1, 1)
        return grid

    def _make_osinfo_panel(self, title, rows, css_class):
        panel = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=12)
        panel.set_hexpand(True)
        ctx = panel.get_style_context()
        ctx.add_class("panel")
        ctx.add_class("osinfo-panel")
        ctx.add_class(css_class)

        heading = Gtk.Label(label=title)
        heading.set_halign(Gtk.Align.START)
        heading_ctx = heading.get_style_context()
        heading_ctx.add_class("osinfo-heading")
        heading_ctx.add_class(css_class)
        panel.pack_start(heading, False, False, 0)

        sep = Gtk.Separator(orientation=Gtk.Orientation.HORIZONTAL)
        sep.get_style_context().add_class("osinfo-sep")
        panel.pack_start(sep, False, False, 0)

        panel.pack_start(
            self._make_info_rows_grid(
                rows, css_class, store=self.osinfo_value_labels
            ),
            True,
            True,
            0,
        )
        return panel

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

        # Monitoring toggle + central clear-all-logs action
        controls = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=10)
        self.monitoring_toggle_btn = Gtk.Button(label="Pause monitoring")
        self.monitoring_toggle_btn.set_tooltip_text(
            "Pause or resume log collection without stopping the daemon"
        )
        self.monitoring_toggle_btn.get_style_context().add_class("btn-ghost")
        self.monitoring_toggle_btn.connect("clicked", lambda _b: self.toggle_monitoring())
        set_pointer_cursor(self.monitoring_toggle_btn)
        controls.pack_start(self.monitoring_toggle_btn, False, False, 0)

        self.overview_clear_btn = Gtk.Button(label="Clear all logs")
        self.overview_clear_btn.set_tooltip_text(
            "Delete every stored log, kernel event, incident, diagnosis, and history entry"
        )
        self.overview_clear_btn.get_style_context().add_class("btn-ghost")
        self.overview_clear_btn.connect("clicked", lambda _b: self.clear_all_logs())
        set_pointer_cursor(self.overview_clear_btn)
        controls.pack_start(self.overview_clear_btn, False, False, 0)

        self.autostart_btn = Gtk.Button(label="Autostart: Off")
        self.autostart_btn.set_tooltip_text(
            "Enable or disable automatic DevTrace startup at login"
        )
        self.autostart_btn.get_style_context().add_class("btn-ghost")
        self.autostart_btn.connect("clicked", lambda _b: self.toggle_autostart())
        set_pointer_cursor(self.autostart_btn)
        controls.pack_start(self.autostart_btn, False, False, 0)

        self.overview_action_label = Gtk.Label(label="")
        self.overview_action_label.set_halign(Gtk.Align.START)
        self.overview_action_label.set_xalign(0.0)
        self.overview_action_label.get_style_context().add_class("meta-text")
        controls.pack_start(self.overview_action_label, True, True, 0)
        page.pack_start(controls, False, False, 0)

        # 5 clickable stat cards (Critical / Errors / Warnings / Monitoring / Kernel)
        stats = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=12)
        stats.set_homogeneous(True)
        self.stat_values = {}
        self.stat_cards = {}
        stats_spec = [
            ("critical", "CRITICAL", "critical", "Open Incidents filtered to critical"),
            ("error", "ERRORS", "error", "Open Incidents filtered to errors"),
            ("warning", "WARNINGS", "warning", "Open Incidents filtered to warnings"),
            ("kernel", "KERNEL", "kernel", "Open the Kernel Errors pane"),
            ("monitoring", "MONITORING", "info", "Open Log Explorer"),
        ]
        for key, label, cls, tip in stats_spec:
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

            click = Gtk.EventBox()
            click.add_events(Gdk.EventMask.BUTTON_PRESS_MASK)
            click.set_tooltip_text(tip)
            set_pointer_cursor(click)
            click.add(card)
            click.connect(
                "button-press-event",
                lambda _w, _e, k=key: (self._on_stat_card_clicked(k), True)[1],
            )

            stats.pack_start(click, True, True, 0)
            self.stat_values[key] = val
            self.stat_cards[key] = click
        page.pack_start(stats, False, False, 0)

        # System summary panel (OS / device / kernel)
        system_panel = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=12)
        system_panel.get_style_context().add_class("panel")
        system_panel.get_style_context().add_class("osinfo-panel")
        system_panel.get_style_context().add_class("system")
        sys_hdr = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)
        sys_title = Gtk.Label(label="SYSTEM")
        sys_title.set_halign(Gtk.Align.START)
        sys_ctx = sys_title.get_style_context()
        sys_ctx.add_class("osinfo-heading")
        sys_ctx.add_class("system")
        sys_view = Gtk.Button(label="OS Information →")
        sys_view.get_style_context().add_class("btn-small")
        sys_view.connect("clicked", lambda _b: self._switch_section("osinfo"))
        set_pointer_cursor(sys_view)
        sys_hdr.pack_start(sys_title, True, True, 0)
        sys_hdr.pack_end(sys_view, False, False, 0)
        system_panel.pack_start(sys_hdr, False, False, 0)
        self.overview_system_box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8)
        system_panel.pack_start(self.overview_system_box, False, False, 0)
        page.pack_start(system_panel, False, False, 0)
        self._render_overview_system_info(collect_overview_system_info())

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

    def _render_overview_system_info(self, info):
        self._clear_box(self.overview_system_box)
        rows = [
            ("OS", info.get("os")),
            (info.get("device_label") or "Device", info.get("device")),
            ("Kernel", info.get("kernel")),
        ]
        self.overview_system_box.pack_start(
            self._make_info_rows_grid(rows, "system"), True, True, 0
        )
        self.overview_system_box.show_all()

    # ------------------------------------------------------------------
    # OS Information page
    # ------------------------------------------------------------------

    def _build_osinfo_page(self):
        page = self._make_page_container()
        page.pack_start(
            self._make_page_header(
                "OS Information",
                "System, desktop, hardware, and network details for this machine.",
                on_refresh=self.refresh_osinfo,
                refresh_tip="Refresh OS information",
            ),
            False,
            False,
            0,
        )
        self.osinfo_source_label = Gtk.Label(label="")
        self.osinfo_source_label.set_halign(Gtk.Align.START)
        self.osinfo_source_label.get_style_context().add_class("meta-text")
        page.pack_start(self.osinfo_source_label, False, False, 0)

        self.osinfo_grid = Gtk.Grid(
            column_homogeneous=True, column_spacing=14, row_spacing=14
        )
        self.osinfo_grid.set_hexpand(True)
        page.pack_start(self.osinfo_grid, False, False, 0)
        self.refresh_osinfo()
        return page

    def refresh_osinfo(self):
        if self._osinfo_refreshing:
            return
        self._osinfo_refreshing = True

        def _worker():
            info = None
            try:
                info = collect_system_info()
            except Exception:
                info = None
            GLib.idle_add(_done, info)

        def _done(info):
            self._osinfo_refreshing = False
            if info is not None:
                self._apply_osinfo(info)
            return False

        threading.Thread(target=_worker, daemon=True).start()

    def _apply_osinfo(self, info):
        sections = info.get("sections") or []
        signature = [
            (title, css_class, tuple(str(label) for label, _ in rows))
            for title, css_class, rows in sections
        ]
        if signature != self._osinfo_signature:
            self._clear_box(self.osinfo_grid)
            self.osinfo_value_labels = {}
            positions = {
                "system": (0, 0),
                "desktop": (1, 0),
                "hardware": (0, 1),
                "network": (1, 1),
            }
            for idx, (title, css_class, rows) in enumerate(sections):
                col, row = positions.get(css_class, (idx % 2, idx // 2))
                panel = self._make_osinfo_panel(title, rows, css_class)
                self.osinfo_grid.attach(panel, col, row, 1, 1)
            self.osinfo_grid.show_all()
            self._osinfo_signature = signature
        else:
            for _title, css_class, rows in sections:
                for label, value in rows:
                    widget = self.osinfo_value_labels.get((css_class, str(label)))
                    if widget is not None:
                        widget.set_text(
                            "—" if value in (None, "") else str(value)
                        )
        source = "fastfetch" if shutil.which("fastfetch") else "local system files"
        self.osinfo_source_label.set_text(f"Collected locally from {source}.")

    def toggle_monitoring(self):
        target = not bool(self.monitoring_enabled)
        self.monitoring_toggle_btn.set_sensitive(False)
        status, err = ipc_call("monitoring.set", {"enabled": target}, timeout=6)
        if err or not isinstance(status, dict):
            self.monitoring_toggle_btn.set_sensitive(True)
            self.overview_action_label.set_text(
                f"Failed to update monitoring: {err or 'unknown error'}"
            )
            return
        monitoring = bool(status.get("monitoring", target))
        self._set_daemon_status_ui(
            True,
            monitoring=monitoring,
            autostart=status.get("autostart"),
            version=status.get("version", ""),
            uptime_secs=status.get("uptime_secs", 0),
        )
        self.overview_action_label.set_text(
            "Monitoring resumed." if monitoring else "Monitoring paused."
        )
        self.refresh_overview()

    def toggle_autostart(self):
        target = not bool(self.autostart_enabled)
        self.autostart_btn.set_sensitive(False)
        result, err = ipc_call("autostart.set", {"enabled": target}, timeout=8)
        if err or not isinstance(result, dict):
            self.autostart_btn.set_sensitive(True)
            self.overview_action_label.set_text(
                f"Failed to update autostart: {err or 'unknown error'}"
            )
            return
        enabled = bool(result.get("enabled", target))
        self._set_autostart_ui(enabled)
        self.autostart_btn.set_sensitive(True)
        self.overview_action_label.set_text(
            "Autostart enabled." if enabled else "Autostart disabled."
        )
        self.refresh_overview()

    def clear_all_logs(self):
        self.overview_clear_btn.set_sensitive(False)
        result, err = ipc_call("logs.clear", {}, timeout=15)
        self.overview_clear_btn.set_sensitive(True)
        if err or not isinstance(result, dict):
            self.overview_action_label.set_text(
                f"Failed to clear logs: {err or 'unknown error'}"
            )
            return

        # Reset all in-memory UI state and views; storage has been cleared.
        self.expanded_incidents.clear()
        self.expanded_kernel_events.clear()
        self.shortened_incident_logs.clear()
        self.expanded_timeline_logs.clear()
        self.shortened_kernel_logs.clear()
        self.logs_shorten_big = False
        self._log_events = []
        self.ai_full_log_keys.clear()
        self.incident_details_cache.clear()
        self.incidents = []
        self.incident_results = []
        self.incident_search_matches = None
        self.selected_incident_id = None
        self.one_line_fix_text = ""
        self.kernel_events = []
        self.selected_kernel_event = None
        self.session_history = []
        self.server_history = []
        self.history_items = []

        for entry_name in (
            "inc_search",
            "log_search",
            "kernel_search",
            "ai_search",
            "history_search",
        ):
            entry = getattr(self, entry_name, None)
            if entry is not None:
                entry.set_text("")
        if hasattr(self, "inc_severity_combo"):
            self.inc_severity_combo.set_active_id("all")
        self._set_ai_prompt("")

        for box_name in (
            "recent_box",
            "incident_list_box",
            "log_list_box",
            "kernel_list_box",
            "ai_picker_list",
            "ai_selected_box",
            "ai_result_body",
            "history_list_box",
        ):
            box = getattr(self, box_name, None)
            if box is not None:
                self._clear_box(box)
        if hasattr(self, "ai_result_panel"):
            self.ai_result_panel.hide()
        if hasattr(self, "ai_status_label"):
            self.ai_status_label.set_text("")
        if hasattr(self, "ai_error_box"):
            self._clear_box(self.ai_error_box)
        for key in ("critical", "error", "warning", "kernel"):
            self.stat_values[key].set_text("0")
        self.inc_count_label.set_text("Showing 0 of 0 incident(s)")
        self.log_count_label.set_text("0 event(s)")
        self.kernel_count_label.set_text("0 kernel event(s)")
        self.history_count_label.set_text("Showing 0 of 0 investigation(s)")

        cleared_events = int(result.get("events", 0) or 0)
        cleared_incidents = int(result.get("incidents", 0) or 0)
        self.overview_action_label.set_text(
            f"Cleared {cleared_events} event(s) and {cleared_incidents} incident(s)."
        )
        self.refresh_overview()
        self._refresh_ai_picker()
        self._render_ai_selected()

    def _on_stat_card_clicked(self, key):
        if key in ("critical", "error", "warning"):
            self._open_incident_severity(key)
        elif key == "kernel":
            self._switch_section("kernel")
            self.load_kernel_events()
        elif key == "monitoring":
            self._switch_section("logs")
            self.load_logs()
        else:
            self.refresh_overview()

    def _open_incident_severity(self, severity):
        self.inc_search.set_text("")
        self._clear_box(self.incident_list_box)
        self.inc_severity_combo.set_active_id(severity)
        self._switch_section("incidents")
        self.load_incidents()

    # ------------------------------------------------------------------
    # Incidents page (clickable expandable cards + backend search)
    # ------------------------------------------------------------------

    def _build_incidents_page(self):
        page = self._make_page_container()
        page.pack_start(
            self._make_page_header(
                "Incidents",
                "Errors and warnings grouped by fingerprint (kernel entries are shown only in the Kernel pane). Click any incident to expand its complete error.",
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
            "Search incidents, applications, services, and error text…",
            on_search=self.search_incidents,
            on_clear=self._clear_incident_search,
            extra_widget=self.inc_severity_combo,
        )
        page.pack_start(search_bar, False, False, 0)

        self.inc_count_label = Gtk.Label(label="")
        self.inc_count_label.set_halign(Gtk.Align.START)
        self.inc_count_label.get_style_context().add_class("meta-text")
        page.pack_start(self.inc_count_label, False, False, 0)

        self.incident_list_box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=10)
        page.pack_start(self.incident_list_box, False, False, 0)
        return page

    def search_incidents(self):
        query = self.inc_search.get_text().strip()
        self._clear_box(self.incident_list_box)
        self.incident_list_box.pack_start(
            self._make_empty("Searching incidents…"), False, False, 0
        )
        self.incident_list_box.show_all()
        self.load_incidents(query=query or None)

    def _clear_incident_search(self):
        # Reset search, severity filter, previous results, and error notes.
        self.inc_search.set_text("")
        self.inc_severity_combo.set_active_id("all")
        self._clear_box(self.incident_list_box)
        self.inc_count_label.set_text("")
        self.incident_results = []
        self.load_incidents()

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
            on_clear=self._clear_log_search,
        )
        page.pack_start(search_bar, False, False, 0)

        meta_row = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=10)
        self.log_count_label = Gtk.Label(label="")
        self.log_count_label.set_halign(Gtk.Align.START)
        self.log_count_label.get_style_context().add_class("meta-text")
        meta_row.pack_start(self.log_count_label, True, True, 0)
        self.log_shorten_btn = Gtk.Button(label="Show relevant only")
        self.log_shorten_btn.get_style_context().add_class("btn-small")
        self.log_shorten_btn.set_tooltip_text(
            "Toggle big logs between their full details and a shortened view "
            "containing only relevant lines"
        )
        self.log_shorten_btn.set_no_show_all(True)
        self.log_shorten_btn.connect("clicked", lambda _b: self._toggle_logs_shorten())
        set_pointer_cursor(self.log_shorten_btn)
        meta_row.pack_end(self.log_shorten_btn, False, False, 0)
        page.pack_start(meta_row, False, False, 0)

        panel = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=0)
        panel.get_style_context().add_class("log-panel")
        self.log_list_box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=0)
        panel.pack_start(self.log_list_box, False, False, 0)
        page.pack_start(panel, False, False, 0)
        return page

    def _clear_log_search(self):
        self.log_search.set_text("")
        self._clear_box(self.log_list_box)
        self.log_count_label.set_text("")
        self.load_logs()

    # ------------------------------------------------------------------
    # Kernel Errors pane (kernel events only; investigations start here)
    # ------------------------------------------------------------------

    def _build_kernel_page(self):
        page = self._make_page_container()
        page.pack_start(
            self._make_page_header(
                "Kernel Errors",
                "Kernel journal errors and informational messages only. Kernel entries are excluded from Incidents, Recent Incidents, Log Explorer, and AI incident search. Click an error to expand details, or use Investigate with AI to open it in the AI Investigation tab.",
                on_refresh=self.load_kernel_events,
                refresh_tip="Refresh kernel events",
            ),
            False,
            False,
            0,
        )

        search_bar, self.kernel_search = self._make_search_bar(
            "Search kernel messages…",
            on_search=self.search_kernel_events,
            on_clear=self._clear_kernel_search,
        )
        page.pack_start(search_bar, False, False, 0)

        self.kernel_count_label = Gtk.Label(label="")
        self.kernel_count_label.set_halign(Gtk.Align.START)
        self.kernel_count_label.get_style_context().add_class("meta-text")
        page.pack_start(self.kernel_count_label, False, False, 0)

        self.kernel_list_box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=10)
        page.pack_start(self.kernel_list_box, False, False, 0)
        return page

    def search_kernel_events(self):
        query = self.kernel_search.get_text().strip()
        self.load_kernel_events(query=query or None)

    def _clear_kernel_search(self):
        self.kernel_search.set_text("")
        self._clear_box(self.kernel_list_box)
        self.kernel_count_label.set_text("")
        self.load_kernel_events()

    def load_kernel_events(self, query=None):
        if not hasattr(self, "kernel_list_box"):
            return
        if query is None:
            query = self.kernel_search.get_text().strip()
        params = {"limit": 400}
        if query:
            params["query"] = query
        result, err = ipc_call("kernel.list", params, timeout=8)
        self._clear_box(self.kernel_list_box)
        if err:
            self.kernel_count_label.set_text("Failed to load kernel events")
            self.kernel_list_box.pack_start(self._make_error_note(err), False, False, 0)
            self.kernel_list_box.show_all()
            return
        raw = result if isinstance(result, list) else (result or {}).get("events", [])
        # Defense in depth: only Source::KernelJournal entries belong here.
        events = [
            ev for ev in raw
            if str(ev.get("source") or "").lower().startswith("kernel")
            and not is_noise_message(ev.get("original_message") or ev.get("message") or "")
        ]
        self.kernel_events = events
        self.render_kernel_events(events)
        if isinstance(self.stat_values.get("kernel"), Gtk.Label):
            self.stat_values["kernel"].set_text(str(len(events)))

    def _toggle_kernel_short_log(self, ev, container):
        ev_id = str(ev.get("id") or "")
        if not ev_id:
            return
        if ev_id in self.shortened_kernel_logs:
            self.shortened_kernel_logs.discard(ev_id)
        else:
            self.shortened_kernel_logs.add(ev_id)
        self._populate_kernel_details(ev, container)
        container.show_all()

    def _populate_kernel_details(self, ev, container):
        self._clear_box(container)
        panel = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=6)
        panel.get_style_context().add_class("timeline-panel")
        ev_id = str(ev.get("id") or "")

        full_msg = str(
            ev.get("original_message")
            or ev.get("normalized_message")
            or "No message available."
        )
        big_msg = is_big_log(full_msg)
        shortened = bool(ev_id) and ev_id in self.shortened_kernel_logs

        heading_row = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)
        heading = Gtk.Label(label="COMPLETE KERNEL ERROR")
        heading.set_halign(Gtk.Align.START)
        heading.get_style_context().add_class("block-label")
        heading_row.pack_start(heading, True, True, 0)
        if big_msg and ev_id:
            toggle_btn = Gtk.Button(
                label="Show full log" if shortened else "Show relevant only"
            )
            toggle_btn.get_style_context().add_class("btn-small")
            toggle_btn.set_tooltip_text(
                "Toggle between the full detailed log and a shortened view "
                "with only relevant lines"
            )
            toggle_btn.connect(
                "clicked",
                lambda _b, event=ev: (
                    self._toggle_kernel_short_log(event, container), None
                )[1],
            )
            set_pointer_cursor(toggle_btn)
            heading_row.pack_end(toggle_btn, False, False, 0)
        panel.pack_start(heading_row, False, False, 0)

        if shortened:
            note = Gtk.Label(
                label="Shortened view: this big log is condensed to a 5–7 line relevant excerpt."
            )
            note.set_halign(Gtk.Align.START)
            note.set_xalign(0.0)
            note.set_line_wrap(True)
            note.get_style_context().add_class("meta-text")
            panel.pack_start(note, False, False, 0)

        display_msg = (
            brief_log_message(full_msg) if shortened and big_msg else full_msg
        )
        msg_lbl = Gtk.Label(label=display_msg)
        msg_lbl.set_halign(Gtk.Align.START)
        msg_lbl.set_xalign(0.0)
        msg_lbl.set_line_wrap(True)
        msg_lbl.set_line_wrap_mode(Pango.WrapMode.WORD_CHAR)
        msg_lbl.set_selectable(True)
        msg_lbl.get_style_context().add_class("mono-text")
        panel.pack_start(msg_lbl, False, False, 0)

        normalized = str(ev.get("normalized_message") or "").strip()
        metadata = ev.get("metadata")
        details = [
            ("Source", str(ev.get("source") or "—")),
            ("Priority", str(ev.get("priority") or "—")),
            ("Timestamp", str(ev.get("timestamp") or "—")),
            (
                "Application / service",
                str(ev.get("application") or ev.get("service") or "kernel"),
            ),
            ("Fingerprint", str(ev.get("fingerprint") or "—")),
        ]
        if normalized and normalized != full_msg:
            details.insert(1, ("Normalized message", normalized))
        if metadata:
            if isinstance(metadata, (dict, list)):
                try:
                    meta_text = json.dumps(metadata, sort_keys=True)
                except Exception:
                    meta_text = str(metadata)
            else:
                meta_text = str(metadata)
            if meta_text and meta_text != "{}":
                details.append(("Metadata", meta_text))

        if shortened:
            details = [
                (
                    key,
                    brief_log_message(value)
                    if key in ("Normalized message", "Metadata") and is_big_log(value)
                    else value,
                )
                for key, value in details
            ]

        grid = Gtk.Grid(column_spacing=10, row_spacing=4)
        for row, (key, value) in enumerate(details):
            k_lbl = Gtk.Label(label=f"{key}:")
            k_lbl.set_halign(Gtk.Align.START)
            k_lbl.set_valign(Gtk.Align.START)
            k_lbl.get_style_context().add_class("meta-text")
            v_lbl = Gtk.Label(label=value)
            v_lbl.set_halign(Gtk.Align.START)
            v_lbl.set_xalign(0.0)
            v_lbl.set_line_wrap(True)
            v_lbl.set_line_wrap_mode(Pango.WrapMode.WORD_CHAR)
            v_lbl.set_selectable(True)
            v_lbl.get_style_context().add_class("body-text")
            grid.attach(k_lbl, 0, row, 1, 1)
            grid.attach(v_lbl, 1, row, 1, 1)
        panel.pack_start(grid, False, False, 0)
        container.pack_start(panel, False, False, 0)

    def render_kernel_events(self, events=None):
        if events is None:
            events = self.kernel_events
        self._clear_box(self.kernel_list_box)
        query = self.kernel_search.get_text().strip().lower()
        filtered = []
        for ev in events:
            if query:
                hay = " ".join([
                    str(ev.get("original_message") or ""),
                    str(ev.get("normalized_message") or ""),
                    str(ev.get("application") or ""),
                    str(ev.get("service") or ""),
                    str(ev.get("priority") or ""),
                ]).lower()
                if query not in hay:
                    continue
            filtered.append(ev)
        self.kernel_count_label.set_text(f"{len(filtered)} kernel event(s)")
        if not filtered:
            self.kernel_list_box.pack_start(
                self._make_empty("No kernel errors or kernel messages match your search."),
                False, False, 0,
            )
            self.kernel_list_box.show_all()
            return

        for ev in filtered:
            eid = str(ev.get("id") or "")
            sev = normalize_severity(ev.get("priority"))
            card = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8)
            card.get_style_context().add_class("incident-card")
            card.get_style_context().add_class("compact")
            card.get_style_context().add_class(sev)

            expanded = bool(eid) and eid in self.expanded_kernel_events

            header = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8)
            top = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)
            ts = Gtk.Label(label=format_time(ev.get("timestamp")))
            ts.get_style_context().add_class("log-time")
            top.pack_start(ts, False, False, 0)
            top.pack_end(self._make_badge(sev, sev), False, False, 0)
            header.pack_start(top, False, False, 0)

            raw_msg = str(
                ev.get("original_message")
                or ev.get("normalized_message")
                or ""
            )
            msg = Gtk.Label(label=raw_msg)
            msg.set_halign(Gtk.Align.START)
            msg.set_xalign(0.0)
            msg.set_line_wrap(True)
            msg.set_line_wrap_mode(Pango.WrapMode.WORD_CHAR)
            msg.set_selectable(True)
            msg.get_style_context().add_class("mono-text")
            header.pack_start(msg, False, False, 0)

            hint_lbl = Gtk.Label(
                label="Click error to collapse complete error" if expanded
                else "Click error to expand complete error"
            )
            hint_lbl.set_halign(Gtk.Align.START)
            hint_lbl.set_xalign(0.0)
            hint_lbl.get_style_context().add_class("meta-text")
            header.pack_start(hint_lbl, False, False, 0)

            click_area = Gtk.EventBox()
            click_area.add_events(Gdk.EventMask.BUTTON_PRESS_MASK)
            set_pointer_cursor(click_area)
            click_area.add(header)
            card.pack_start(click_area, False, False, 0)

            details_container = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=0)
            details_container.hide()
            card.pack_start(details_container, False, False, 0)

            actions = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)
            inv_btn = Gtk.Button(label="Investigate with AI →")
            inv_btn.get_style_context().add_class("btn-small")
            inv_btn.connect(
                "clicked",
                lambda _b, event_id=eid: self.select_kernel_event(event_id, switch_tab=True),
            )
            set_pointer_cursor(inv_btn)
            actions.pack_start(inv_btn, False, False, 0)
            card.pack_start(actions, False, False, 0)

            if expanded:
                self._populate_kernel_details(ev, details_container)
                details_container.show_all()

            def _toggle(_w, _e, event_id=eid, ev_ref=ev, box=details_container, hint=hint_lbl):
                if event_id and event_id in self.expanded_kernel_events:
                    self.expanded_kernel_events.discard(event_id)
                    self._clear_box(box)
                    box.hide()
                    hint.set_text("Click error to expand complete error")
                else:
                    if event_id:
                        self.expanded_kernel_events.add(event_id)
                    self._populate_kernel_details(ev_ref, box)
                    box.show_all()
                    hint.set_text("Click error to collapse complete error")
                return True

            click_area.connect("button-press-event", _toggle)
            self.kernel_list_box.pack_start(card, False, False, 0)
        self.kernel_list_box.show_all()

    def start_kernel_investigation(self, event_id):
        """Compatibility alias: redirect kernel events to the AI Investigation tab."""
        self.select_kernel_event(event_id, switch_tab=True)

    # ------------------------------------------------------------------
    # AI Investigation page (search + working selection + timeline + fix)
    # ------------------------------------------------------------------

    def _build_ai_page(self):
        page = self._make_page_container()
        page.pack_start(
            self._make_page_header(
                "AI Investigation",
                "Search for a problem (or open one from the Incidents or Kernel tab), write your prompt, and send redacted context to your configured AI provider. Condensed mode (default) sends big logs as 5–7 line relevant excerpts and keeps the incident, metadata, and logs within 7,000 tokens plus 1,000 tokens for your prompt. Use the per-incident toggle to send full logs with no token limit. API keys, tokens, and emails never leave your machine.",
            ),
            False,
            False,
            0,
        )

        self.ai_error_box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=0)
        page.pack_start(self.ai_error_box, False, False, 0)

        # Compact problem finder: search bar only. Matching incidents are
        # listed only while searching; there is no dropdown and no
        # always-visible recent-problems list.
        picker_panel = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=10)
        picker_panel.get_style_context().add_class("panel")

        picker_hdr = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)
        picker_title = Gtk.Label(label="Find a problem to investigate")
        picker_title.set_halign(Gtk.Align.START)
        picker_title.get_style_context().add_class("section-heading")
        picker_hdr.pack_start(picker_title, True, True, 0)
        picker_panel.pack_start(picker_hdr, False, False, 0)

        search_bar, self.ai_search = self._make_search_bar(
            "Search incidents to investigate…",
            on_search=self._refresh_ai_picker,
            on_clear=self._clear_ai_search,
        )
        self.ai_search.connect("changed", lambda _e: self._refresh_ai_picker())
        picker_panel.pack_start(search_bar, False, False, 0)

        self.ai_results_scroll = Gtk.ScrolledWindow()
        self.ai_results_scroll.set_policy(Gtk.PolicyType.NEVER, Gtk.PolicyType.AUTOMATIC)
        self.ai_results_scroll.set_size_request(-1, 200)
        self.ai_results_scroll.set_no_show_all(True)
        self.ai_results_scroll.hide()
        self.ai_picker_list = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=6)
        self.ai_results_scroll.add(self.ai_picker_list)
        picker_panel.pack_start(self.ai_results_scroll, False, False, 0)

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

        prompt_lbl = Gtk.Label(label="Your prompt for the AI")
        prompt_lbl.set_halign(Gtk.Align.START)
        prompt_lbl.set_xalign(0.0)
        prompt_lbl.get_style_context().add_class("block-label")
        sel_panel.pack_start(prompt_lbl, False, False, 0)

        self.ai_prompt_hint = Gtk.Label(
            label="Describe what you want the AI to investigate or focus on "
            "(for example: why did this happen and what should I fix first?)."
        )
        self.ai_prompt_hint.set_halign(Gtk.Align.START)
        self.ai_prompt_hint.set_xalign(0.0)
        self.ai_prompt_hint.set_line_wrap(True)
        self.ai_prompt_hint.get_style_context().add_class("meta-text")
        sel_panel.pack_start(self.ai_prompt_hint, False, False, 0)

        prompt_scroll = Gtk.ScrolledWindow()
        prompt_scroll.set_policy(Gtk.PolicyType.AUTOMATIC, Gtk.PolicyType.AUTOMATIC)
        prompt_scroll.set_size_request(-1, 96)
        prompt_scroll.set_shadow_type(Gtk.ShadowType.NONE)
        prompt_scroll.get_style_context().add_class("prompt-frame")
        self.ai_prompt_frame = prompt_scroll
        self.ai_prompt_view = Gtk.TextView()
        self.ai_prompt_view.set_wrap_mode(Gtk.WrapMode.WORD_CHAR)
        self.ai_prompt_view.set_accepts_tab(False)
        self.ai_prompt_view.set_left_margin(12)
        self.ai_prompt_view.set_right_margin(12)
        self.ai_prompt_view.set_top_margin(9)
        self.ai_prompt_view.set_bottom_margin(9)
        self.ai_prompt_view.get_style_context().add_class("prompt-input")

        def _prompt_focus_in(_w, _e):
            self.ai_prompt_frame.get_style_context().add_class("focused")
            return False

        def _prompt_focus_out(_w, _e):
            self.ai_prompt_frame.get_style_context().remove_class("focused")
            return False

        self.ai_prompt_view.connect("focus-in-event", _prompt_focus_in)
        self.ai_prompt_view.connect("focus-out-event", _prompt_focus_out)
        prompt_scroll.add(self.ai_prompt_view)
        sel_panel.pack_start(prompt_scroll, False, False, 0)

        btn_row = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=10)
        self.ai_run_btn = Gtk.Button(label="Investigate with AI")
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
    # API provider configuration page (no defaults; live verification)
    # ------------------------------------------------------------------

    def _build_api_page(self):
        page = self._make_page_container()
        page.pack_start(
            self._make_page_header(
                "API",
                "Configure your AI provider. Built-in providers use hardcoded official base URLs; custom providers require one. Model is optional: fetch the provider's models, type to search and select one, or leave blank to auto-select at request time. Configurations are verified with a live request before saving.",
            ),
            False,
            False,
            0,
        )

        self.api_error_box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=0)
        page.pack_start(self.api_error_box, False, False, 0)
        self.api_success_box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=0)
        page.pack_start(self.api_success_box, False, False, 0)

        panel = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=12)
        panel.get_style_context().add_class("panel")
        heading = Gtk.Label(label="AI provider")
        heading.set_halign(Gtk.Align.START)
        heading.get_style_context().add_class("section-heading")
        panel.pack_start(heading, False, False, 0)

        def add_field(label_text, widget, hint_widget=None):
            box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=5)
            lbl = Gtk.Label(label=label_text.upper())
            lbl.set_halign(Gtk.Align.START)
            lbl.get_style_context().add_class("block-label")
            box.pack_start(lbl, False, False, 0)
            widget.set_halign(Gtk.Align.FILL)
            box.pack_start(widget, False, False, 0)
            if hint_widget is not None:
                hint_widget.set_halign(Gtk.Align.START)
                hint_widget.set_xalign(0.0)
                hint_widget.set_line_wrap(True)
                hint_widget.get_style_context().add_class("meta-text")
                box.pack_start(hint_widget, False, False, 0)
            panel.pack_start(box, False, False, 0)
            return box

        self.api_provider_combo = Gtk.ComboBoxText()
        self.api_provider_combo.append("", "Select a provider…")
        for pid, label in PROVIDER_LABELS.items():
            self.api_provider_combo.append(pid, label)
        self.api_provider_combo.set_active(0)
        self.api_provider_combo.connect("changed", self._on_api_provider_changed)
        self.api_provider_hint = Gtk.Label(label="")
        add_field("Provider (required)", self.api_provider_combo, self.api_provider_hint)

        self.api_custom_provider_entry = Gtk.Entry()
        self.api_custom_provider_entry.set_placeholder_text("Required provider ID, e.g. my-provider")
        self.api_custom_provider_entry.connect(
            "changed", self._on_api_custom_provider_changed
        )
        self.api_custom_provider_hint = Gtk.Label(label="")
        self.api_custom_field_box = add_field(
            "Custom provider ID",
            self.api_custom_provider_entry,
            self.api_custom_provider_hint,
        )
        # The custom provider ID field only exists for the Custom selection.
        self.api_custom_field_box.set_no_show_all(True)
        self.api_custom_field_box.hide()

        self.api_key_entry = Gtk.Entry()
        self.api_key_entry.set_visibility(False)
        self.api_key_entry.set_placeholder_text("Required — enter API key")
        self.api_key_entry.set_input_purpose(Gtk.InputPurpose.PASSWORD)
        self.api_key_hint = Gtk.Label(label="")
        add_field("API key (required)", self.api_key_entry, self.api_key_hint)

        model_row = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)
        self.api_model_entry = Gtk.Entry()
        self.api_model_entry.set_hexpand(True)
        self.api_model_entry.set_placeholder_text(
            "Type to search fetched models — leave blank to auto-select at request time"
        )
        self.api_model_store = Gtk.ListStore(str)
        self.api_model_completion = Gtk.EntryCompletion()
        self.api_model_completion.set_model(self.api_model_store)
        self.api_model_completion.set_text_column(0)
        self.api_model_completion.set_minimum_key_length(0)
        self.api_model_completion.set_inline_completion(True)
        self.api_model_completion.set_inline_selection(True)
        self.api_model_completion.set_popup_single_match(True)
        self.api_model_completion.set_match_func(_model_completion_match, None)
        self.api_model_entry.set_completion(self.api_model_completion)
        model_row.pack_start(self.api_model_entry, True, True, 0)
        self.api_fetch_btn = Gtk.Button(label="Fetch models")
        self.api_fetch_btn.get_style_context().add_class("btn-ghost")
        self.api_fetch_btn.connect("clicked", lambda _b: self.fetch_provider_models())
        set_pointer_cursor(self.api_fetch_btn)
        model_row.pack_start(self.api_fetch_btn, False, False, 0)
        self.api_models_hint = Gtk.Label(label="")
        add_field("Model", model_row, self.api_models_hint)

        self.api_base_entry = Gtk.Entry()
        self.api_base_entry.set_placeholder_text(
            "Hardcoded for built-in providers; required for custom providers"
        )
        self.api_base_hint = Gtk.Label(label="")
        add_field("Base URL", self.api_base_entry, self.api_base_hint)

        btn_row = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=10)
        self.api_save_btn = Gtk.Button(label="Verify & save configuration")
        self.api_save_btn.get_style_context().add_class("btn-primary")
        self.api_save_btn.connect("clicked", lambda _b: self.save_provider_config())
        set_pointer_cursor(self.api_save_btn)
        btn_row.pack_start(self.api_save_btn, False, False, 0)

        self.api_clear_btn = Gtk.Button(label="Clear all saved API settings")
        self.api_clear_btn.set_tooltip_text(
            "Delete the saved provider, API key, model, and base URL from the daemon"
        )
        self.api_clear_btn.get_style_context().add_class("btn-ghost")
        self.api_clear_btn.connect("clicked", lambda _b: self.clear_provider_config())
        set_pointer_cursor(self.api_clear_btn)
        btn_row.pack_start(self.api_clear_btn, False, False, 0)

        self.api_status_label = Gtk.Label(label="")
        self.api_status_label.get_style_context().add_class("meta-text")
        btn_row.pack_start(self.api_status_label, False, False, 0)
        panel.pack_start(btn_row, False, False, 0)

        page.pack_start(panel, False, False, 0)
        self._render_api_hints("")
        return page

    def _effective_provider_id(self):
        custom = self.api_custom_provider_entry.get_text().strip().lower()
        if custom:
            return custom
        return (self.api_provider_combo.get_active_id() or "").strip().lower()

    def _render_api_hints(self, provider_id):
        if not hasattr(self, "api_key_entry"):
            return
        provider_id = (provider_id or "").strip().lower()
        label = PROVIDER_LABELS.get(provider_id, provider_id or "selected provider")
        key_saved = (
            self._provider_key_saved
            and bool(provider_id)
            and provider_id == self._provider_saved_provider
        )
        self.api_provider_hint.set_text(
            "Choose a provider, or use Custom and enter any provider ID below. "
            "Anthropic and Gemini use their native APIs; all others use the standard Inference API."
        )
        self.api_custom_provider_entry.set_placeholder_text(
            "Enter any provider ID, e.g. my-provider"
        )
        self.api_custom_provider_hint.set_text(
            "Any provider ID is accepted. This field is only used for Custom / Other providers."
        )
        if key_saved:
            self.api_key_entry.set_placeholder_text("Saved — leave blank to keep the existing key")
            self.api_key_hint.set_text(
                f"An API key for {label} is saved locally. Enter a new key to replace it."
            )
        else:
            self.api_key_entry.set_placeholder_text("Required — enter API key")
            self.api_key_hint.set_text(
                "Required for every provider. Stored locally in the daemon and never shown again."
            )
        if provider_id == "anthropic":
            endpoint_note = "The /messages endpoint is appended automatically."
        elif provider_id == "gemini":
            endpoint_note = "The :generateContent endpoint is appended automatically."
        else:
            endpoint_note = "The /chat/completions endpoint is appended automatically."
        mapped_base = PROVIDER_BASE_URLS.get(provider_id)
        if mapped_base:
            self.api_base_entry.set_placeholder_text(mapped_base)
            self.api_base_hint.set_text(
                f"Hardcoded base URL for {label}: {mapped_base}. {endpoint_note}"
            )
        else:
            self.api_base_entry.set_placeholder_text(
                "Required for custom providers — e.g. https://api.example.com/v1"
            )
            self.api_base_hint.set_text(
                f"Required for custom providers; no default is applied. Full API base URL (http:// or https://). {endpoint_note}"
            )
        if not self._api_models_updating:
            self.api_models_hint.set_text(
                "Fetch models to load the provider's usable models, then type to search "
                "and pick one — leave blank to auto-select at request time."
            )

    def _populate_api_models(self, models, selected_model="", show_hint=True):
        if not hasattr(self, "api_model_entry"):
            return
        clean = []
        for item in models or []:
            model = str(item).strip()
            if model and model not in clean:
                clean.append(model)
        selected = str(selected_model or "").strip()
        if selected and selected not in clean:
            clean.append(selected)
        self.api_available_models = clean
        self._api_models_updating = True
        self.api_model_store.clear()
        for model in clean:
            self.api_model_store.append([model])
        self.api_model_entry.set_text(selected)
        self._api_models_updating = False
        if show_hint:
            if clean:
                self.api_models_hint.set_text(
                    f"{len(clean)} usable model(s) available from this provider. "
                    "Type in the Model field to search and select one, or leave blank "
                    "for request-time selection."
                )
            else:
                self.api_models_hint.set_text(
                    "No models fetched yet. Click Fetch models after entering provider and API key."
                )

    def _set_api_base_for_provider(self, provider_id, value=None):
        provider_id = (provider_id or "").strip().lower()
        mapped = PROVIDER_BASE_URLS.get(provider_id)
        if mapped:
            self.api_base_entry.set_text(mapped)
            self.api_base_entry.set_editable(False)
        else:
            if value is not None:
                self.api_base_entry.set_text(str(value))
            self.api_base_entry.set_editable(True)

    def _on_api_custom_provider_changed(self, _entry):
        if self._api_combo_updating:
            return
        provider_id = self._effective_provider_id()
        previous = self._last_effective_provider
        mapped = PROVIDER_BASE_URLS.get(provider_id)
        if provider_id != previous:
            self._populate_api_models([], show_hint=True)
        if mapped:
            self._set_api_base_for_provider(provider_id)
        elif previous in PROVIDER_BASE_URLS or not provider_id:
            self._set_api_base_for_provider(provider_id, "")
        else:
            self._set_api_base_for_provider(provider_id, None)
        self._last_effective_provider = provider_id
        self._render_api_hints(provider_id)

    def _apply_provider_config(self, cfg):
        provider_id = str(cfg.get("provider") or "").strip().lower()
        self._api_combo_updating = True
        self.api_custom_provider_entry.set_text("")
        if not provider_id:
            self.api_provider_combo.set_active(0)
        elif provider_id in PROVIDER_LABELS and provider_id != "custom":
            self.api_provider_combo.set_active_id(provider_id)
        else:
            self.api_provider_combo.set_active_id("custom")
            if provider_id != "custom":
                self.api_custom_provider_entry.set_text(provider_id)
        self._api_combo_updating = False
        if provider_id and (provider_id == "custom" or provider_id not in PROVIDER_LABELS):
            self.api_custom_field_box.show()
        else:
            self.api_custom_field_box.hide()
        self._set_api_base_for_provider(
            provider_id, str(cfg.get("base_url") or "")
        )
        self._last_effective_provider = provider_id
        self._provider_key_saved = bool(cfg.get("has_api_key"))
        self._provider_saved_provider = provider_id
        self.api_key_entry.set_text("")
        self._populate_api_models(
            cfg.get("available_models") or [],
            selected_model=str(cfg.get("model") or ""),
            show_hint=True,
        )
        self._render_api_hints(provider_id)

    def _on_api_provider_changed(self, combo):
        if self._api_combo_updating:
            return
        provider_id = (combo.get_active_id() or "").strip().lower()
        if provider_id and provider_id != "custom":
            self._api_combo_updating = True
            self.api_custom_provider_entry.set_text("")
            self._api_combo_updating = False
        # The custom provider ID field only appears for the Custom selection.
        if provider_id == "custom":
            self.api_custom_field_box.show()
        else:
            self.api_custom_field_box.hide()
        # Clear the previous provider's model selection and apply the
        # hardcoded base URL (or clear it for custom providers).
        self._populate_api_models([], show_hint=True)
        self._set_api_base_for_provider(provider_id, "")
        self._last_effective_provider = provider_id
        self._render_api_hints(provider_id)

    def _reset_api_form(self):
        self._api_combo_updating = True
        self.api_provider_combo.set_active(0)
        self.api_custom_provider_entry.set_text("")
        self._api_combo_updating = False
        self.api_custom_field_box.hide()
        self.api_key_entry.set_text("")
        self.api_base_entry.set_editable(True)
        self.api_base_entry.set_text("")
        self._provider_key_saved = False
        self._provider_saved_provider = ""
        self._last_effective_provider = ""
        self._api_fetching = False
        self._populate_api_models([], selected_model="", show_hint=False)
        self._render_api_hints("")

    def clear_provider_config(self):
        if not hasattr(self, "api_provider_combo"):
            return
        self._clear_api_messages()
        self._api_generation += 1
        generation = self._api_generation
        self._api_fetching = False
        self.api_fetch_btn.set_sensitive(True)
        self.api_fetch_btn.set_label("Fetch models")
        self.api_save_btn.set_sensitive(True)
        self.api_save_btn.set_label("Verify & save configuration")
        self.api_clear_btn.set_sensitive(False)
        self.api_clear_btn.set_label("Clearing…")
        self.api_status_label.set_text("Clearing saved API settings…")

        def _worker():
            res, err = ipc_call("provider.clear", {}, timeout=10)
            GLib.idle_add(_done, res, err)

        def _done(res, err):
            if generation != self._api_generation:
                return False
            self.api_clear_btn.set_sensitive(True)
            self.api_clear_btn.set_label("Clear all saved API settings")
            self.api_status_label.set_text("")
            self._clear_api_messages()
            if err or not isinstance(res, dict):
                self._show_api_error(err or "Failed to clear saved API settings")
                return False
            self._reset_api_form()
            self._show_api_success(
                "Cleared all saved API settings: provider, API key, model, and base URL."
            )
            return False

        threading.Thread(target=_worker, daemon=True).start()

    def _clear_api_messages(self):
        self._clear_box(self.api_error_box)
        self._clear_box(self.api_success_box)
        self.api_error_box.show_all()
        self.api_success_box.show_all()

    def _show_api_error(self, text):
        self.api_error_box.pack_start(self._make_error_note(text), False, False, 0)
        self.api_error_box.show_all()

    def _show_api_success(self, text):
        success = Gtk.Label(label=text)
        success.set_halign(Gtk.Align.START)
        success.set_xalign(0.0)
        success.set_line_wrap(True)
        success.get_style_context().add_class("success-note")
        self.api_success_box.pack_start(success, False, False, 0)
        self.api_success_box.show_all()

    def load_provider_config(self):
        if not hasattr(self, "api_provider_combo"):
            return
        cfg, err = ipc_call("provider.get", None, timeout=6)
        self._clear_api_messages()
        if err or not isinstance(cfg, dict):
            self._show_api_error(err or "Failed to load provider configuration")
            return
        self._apply_provider_config(cfg)
        if (
            cfg.get("configured")
            and cfg.get("has_api_key")
            and not cfg.get("available_models")
        ):
            self.fetch_provider_models()

    def fetch_provider_models(self):
        if self._api_fetching:
            return
        self._clear_api_messages()
        provider = self._effective_provider_id()
        base_url = self.api_base_entry.get_text().strip()
        api_key = self.api_key_entry.get_text().strip()
        if not provider:
            self._show_api_error("Provider is required.")
            return
        if not base_url:
            self._show_api_error("Base URL is required.")
            return
        if not (base_url.startswith("http://") or base_url.startswith("https://")):
            self._show_api_error("Base URL must start with http:// or https://.")
            return
        if not api_key and not (
            self._provider_key_saved and provider == self._provider_saved_provider
        ):
            self._show_api_error(f"API key is required for provider '{provider}'.")
            return

        self._api_fetching = True
        self._api_generation += 1
        generation = self._api_generation
        self.api_fetch_btn.set_sensitive(False)
        self.api_fetch_btn.set_label("Fetching…")
        self.api_status_label.set_text("Fetching available models from provider…")
        body = {"provider": provider, "api_key": api_key, "base_url": base_url}

        def _worker():
            res, err = ipc_call("provider.models", body, timeout=60)
            GLib.idle_add(_done, res, err)

        def _done(res, err):
            if generation != self._api_generation:
                return False
            self._api_fetching = False
            self.api_fetch_btn.set_sensitive(True)
            self.api_fetch_btn.set_label("Fetch models")
            self.api_status_label.set_text("")
            self._clear_api_messages()
            if err or not isinstance(res, dict):
                self._show_api_error(err or "Failed to fetch provider models")
                return False
            models = res.get("models") or []
            selected = self.api_model_entry.get_text().strip()
            self._populate_api_models(
                models, selected_model=selected, show_hint=False
            )
            label = PROVIDER_LABELS.get(provider, provider)
            if models:
                self._show_api_success(
                    f"Found {len(models)} usable model(s) for {label}. "
                    "Type in the Model field to search and select one, or leave blank "
                    "for request-time selection."
                )
                self.api_models_hint.set_text(
                    f"{len(models)} usable model(s) returned by {label}."
                )
            else:
                self._show_api_error(
                    f"{label} returned no usable chat models. Check the provider, key, and base URL."
                )
            return False

        threading.Thread(target=_worker, daemon=True).start()

    def save_provider_config(self):
        if not hasattr(self, "api_provider_combo"):
            return
        self._clear_api_messages()
        provider = self._effective_provider_id()
        base_url = self.api_base_entry.get_text().strip()
        api_key = self.api_key_entry.get_text().strip()
        model = self.api_model_entry.get_text().strip()
        if not provider:
            self._show_api_error("Provider is required.")
            return
        if provider in PROVIDER_BASE_URLS:
            base_url = PROVIDER_BASE_URLS[provider]
        if not base_url:
            self._show_api_error("Base URL is required.")
            return
        if not (base_url.startswith("http://") or base_url.startswith("https://")):
            self._show_api_error("Base URL must start with http:// or https://.")
            return
        if not api_key and not (
            self._provider_key_saved and provider == self._provider_saved_provider
        ):
            self._show_api_error(f"API key is required for provider '{provider}'.")
            return

        body = {
            "provider": provider,
            "api_key": api_key,
            "model": model,
            "base_url": base_url,
        }
        self.api_save_btn.set_sensitive(False)
        self._api_generation += 1
        generation = self._api_generation
        self.api_save_btn.set_label("Verifying…")
        self.api_status_label.set_text("Sending live verification request to provider…")

        def _worker():
            cfg, err = ipc_call("provider.update", body, timeout=90)
            GLib.idle_add(_done, cfg, err)

        def _done(cfg, err):
            if generation != self._api_generation:
                return False
            self.api_save_btn.set_sensitive(True)
            self.api_save_btn.set_label("Verify & save configuration")
            self.api_status_label.set_text("")
            self._clear_api_messages()
            if err or not isinstance(cfg, dict):
                self._show_api_error(err or "Failed to verify and save provider configuration")
                return False
            models = cfg.get("available_models") or list(self.api_available_models)
            cfg = dict(cfg)
            cfg["available_models"] = models
            self._apply_provider_config(cfg)
            label = PROVIDER_LABELS.get(provider, provider)
            resolved = cfg.get("resolved_model") or cfg.get("model") or "auto-selected"
            msg = f"Verified and saved: {label} · model {resolved}"
            if models:
                msg += f" · {len(models)} usable model(s) available"
            self._show_api_success(msg)
            return False

        threading.Thread(target=_worker, daemon=True).start()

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

    def _periodic_osinfo_refresh(self):
        if self.current_section == "osinfo" and self.get_visible():
            self.refresh_osinfo()
        return True

    def _set_autostart_ui(self, enabled):
        self.autostart_enabled = bool(enabled)
        self.autostart_btn.set_label(
            "Autostart: On" if self.autostart_enabled else "Autostart: Off"
        )
        self.autostart_btn.set_tooltip_text(
            "Autostart is on — click to disable startup at login"
            if self.autostart_enabled
            else "Autostart is off — click to enable startup at login"
        )

    def _set_daemon_status_ui(
        self,
        online,
        monitoring=False,
        autostart=None,
        version="",
        uptime_secs=0,
        err=None,
    ):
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
            self.monitoring_enabled = bool(monitoring)
            self.monitoring_toggle_btn.set_label(
                "Pause monitoring" if monitoring else "Resume monitoring"
            )
            self.monitoring_toggle_btn.set_sensitive(True)
            if autostart is not None:
                self._set_autostart_ui(autostart)
            self.autostart_btn.set_sensitive(True)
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
            self.monitoring_toggle_btn.set_sensitive(False)
            self.autostart_btn.set_sensitive(False)

    def refresh_overview(self):
        self._render_overview_system_info(collect_overview_system_info())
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
            autostart=status.get("autostart"),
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
            kernel_events, kernel_err = ipc_call("kernel.list", {"limit": 500}, timeout=4)
            if not kernel_err and isinstance(kernel_events, list):
                kernel_clean = [
                    e for e in kernel_events
                    if not is_noise_message(e.get("original_message") or e.get("message") or "")
                ]
                self.stat_values["kernel"].set_text(str(len(kernel_clean)))
            else:
                self.stat_values["kernel"].set_text("—")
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
            self.stat_values["kernel"].set_text("—")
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
            self.recent_box.show_all()
            return
        for inc in items:
            self.recent_box.pack_start(
                self._make_incident_card(inc, compact=True, allow_timeline=False),
                False,
                False,
                0,
            )
        self.recent_box.show_all()

    def load_incidents(self, query=None):
        params = {"limit": 200}
        if query:
            params["query"] = query
        result, err = ipc_call("incidents.list", params, timeout=8)
        self._clear_box(self.incident_list_box)
        if err:
            self.incident_list_box.pack_start(self._make_error_note(err), False, False, 0)
            self.incident_list_box.show_all()
            self.inc_count_label.set_text("Failed to load incidents")
            return
        raw = result if isinstance(result, list) else (result or {}).get("incidents", [])
        clean = [i for i in raw if not is_noise_message(i.get("title", ""))]
        if query:
            self.incident_results = clean
        else:
            self.incidents = clean
            self.incident_results = clean
            self._render_recent_incidents(clean[:5])
            self._refresh_ai_picker()
        self.render_incidents()

    def render_incidents(self):
        self._clear_box(self.incident_list_box)
        query = self.inc_search.get_text().strip()
        sev_filter = self.inc_severity_combo.get_active_id() or "all"

        filtered = []
        for inc in self.incident_results:
            sev = normalize_severity(inc.get("severity"))
            if sev_filter != "all" and sev != sev_filter:
                continue
            filtered.append(inc)

        suffix = f" matching “{query}”" if query else ""
        self.inc_count_label.set_text(
            f"Showing {len(filtered)} of {len(self.incident_results)} incident(s){suffix}"
        )

        if not filtered:
            self.incident_list_box.pack_start(
                self._make_empty(
                    "No incidents match your search. Only genuine non-kernel warnings and errors are shown."
                    if query
                    else "No incidents match your filter. Only genuine non-kernel warnings and errors are shown."
                ),
                False,
                False,
                0,
            )
            self.incident_list_box.show_all()
            return

        for inc in filtered:
            card = self._make_incident_card(inc, compact=False, allow_timeline=True)
            self.incident_list_box.pack_start(card, False, False, 0)
        self.incident_list_box.show_all()

    # ------------------------------------------------------------------
    # Color-coded incident card (click to expand complete error)
    # ------------------------------------------------------------------

    def _make_incident_card(self, inc, compact=False, allow_timeline=True, on_click=None):
        inc_id = str(inc.get("id", ""))
        sev = normalize_severity(inc.get("severity"))
        status = str(inc.get("status") or "open").lower()
        title_str = str(inc.get("title") or "Unknown incident")
        first_seen = inc.get("first_seen", "")
        last_seen = inc.get("last_seen", "")
        duration = format_duration(first_seen, last_seen)
        count = inc.get("event_count", 0)
        origin = inc.get("service") or inc.get("application") or (inc.get("fingerprint") or "")[:12]

        card = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8)
        ctx = card.get_style_context()
        ctx.add_class("incident-card")
        ctx.add_class(sev)
        if compact:
            ctx.add_class("compact")
        if self.selected_incident_id and inc_id == self.selected_incident_id:
            ctx.add_class("selected")

        # Header content shared by compact and expandable cards.
        header = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8)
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
        header.pack_start(top, False, False, 0)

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
        header.pack_start(tl_strip, False, False, 0)

        if compact:
            card.pack_start(header, False, False, 0)
            click_area = Gtk.EventBox()
            click_area.add_events(Gdk.EventMask.BUTTON_PRESS_MASK)
            set_pointer_cursor(click_area)
            click_area.add(card)
            if on_click is not None:
                click_area.connect(
                    "button-press-event",
                    lambda _w, _e, i=inc_id: (on_click(i), True)[1],
                )
            else:
                click_area.connect(
                    "button-press-event",
                    lambda _w, _e, i=inc_id: (self.select_incident(i, switch_tab=True), True)[1],
                )
            return click_area

        expanded = inc_id in self.expanded_incidents
        hint_lbl = Gtk.Label(
            label="Click to collapse complete error" if expanded
            else "Click incident to expand complete error"
        )
        hint_lbl.set_halign(Gtk.Align.START)
        hint_lbl.set_xalign(0.0)
        hint_lbl.get_style_context().add_class("meta-text")
        header.pack_start(hint_lbl, False, False, 0)

        click_area = Gtk.EventBox()
        click_area.add_events(Gdk.EventMask.BUTTON_PRESS_MASK)
        set_pointer_cursor(click_area)
        click_area.add(header)
        card.pack_start(click_area, False, False, 0)

        details_container = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=0)
        details_container.hide()
        card.pack_start(details_container, False, False, 0)

        actions = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)
        inv_btn = Gtk.Button(label="Investigate with AI →")
        inv_btn.get_style_context().add_class("btn-small")
        inv_btn.connect("clicked", lambda _b, i=inc_id: self.select_incident(i, switch_tab=True))
        set_pointer_cursor(inv_btn)
        actions.pack_start(inv_btn, False, False, 0)
        card.pack_start(actions, False, False, 0)

        if expanded:
            self._populate_incident_details_async(inc, details_container)
            details_container.show_all()

        def _toggle(_w, _e):
            if inc_id in self.expanded_incidents:
                self.expanded_incidents.discard(inc_id)
                self._clear_box(details_container)
                details_container.hide()
                hint_lbl.set_text("Click incident to expand complete error")
            else:
                self.expanded_incidents.add(inc_id)
                hint_lbl.set_text("Click to collapse complete error")
                self._populate_incident_details_async(inc, details_container)
                details_container.show_all()
            return True

        click_area.connect("button-press-event", _toggle)
        return card

    def _populate_incident_details_async(self, inc, container):
        inc_id = str(inc.get("id", ""))
        self._clear_box(container)

        if inc_id in self.incident_details_cache:
            self._render_incident_full_details(inc, self.incident_details_cache[inc_id], container)
            return

        loading = Gtk.Label(label="Loading complete error details…")
        loading.set_halign(Gtk.Align.START)
        loading.get_style_context().add_class("meta-text")
        container.pack_start(loading, False, False, 0)
        container.show_all()

        def _worker():
            detail, err = ipc_call("incidents.get", {"id": inc_id}, timeout=6)
            GLib.idle_add(_finish, detail, err)

        def _finish(detail, err):
            if not container.get_parent() or inc_id not in self.expanded_incidents:
                self._clear_box(container)
                return False
            self._clear_box(container)
            if not err and isinstance(detail, dict):
                self.incident_details_cache[inc_id] = detail
                self._render_incident_full_details(inc, detail, container)
            else:
                self._render_incident_full_details(
                    inc, {"events": [], "diagnoses": []}, container
                )
            container.show_all()
            return False

        threading.Thread(target=_worker, daemon=True).start()

    def _toggle_incident_short_logs(self, inc, detail, container):
        inc_id = str(inc.get("id") or "")
        if not inc_id:
            return
        if inc_id in self.shortened_incident_logs:
            self.shortened_incident_logs.discard(inc_id)
        else:
            self.shortened_incident_logs.add(inc_id)
        self._clear_box(container)
        self._render_incident_full_details(inc, detail, container)
        container.show_all()

    def _render_incident_full_details(self, inc, detail, container):
        inc_id = str(inc.get("id") or "")
        events = [
            ev
            for ev in (detail.get("events") or [])
            if not is_noise_message(ev.get("original_message") or ev.get("message") or "")
        ]
        diagnoses = detail.get("diagnoses") or []
        shortened = bool(inc_id) and inc_id in self.shortened_incident_logs
        has_big_log = any(
            is_big_log(
                ev.get("original_message")
                or ev.get("normalized_message")
                or ev.get("message")
                or ""
            )
            for ev in events
        )

        panel = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8)
        panel.get_style_context().add_class("timeline-panel")

        header_row = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)
        hdr = Gtk.Label(
            label=f"COMPLETE ERROR DETAILS  ·  {len(events)} event(s)"
            + (f"  ·  {len(diagnoses)} diagnosis(es)" if diagnoses else "")
        )
        hdr.set_halign(Gtk.Align.START)
        hdr.get_style_context().add_class("block-label")
        header_row.pack_start(hdr, True, True, 0)
        if has_big_log and inc_id:
            toggle_btn = Gtk.Button(
                label="Show full logs" if shortened else "Show relevant only"
            )
            toggle_btn.get_style_context().add_class("btn-small")
            toggle_btn.set_tooltip_text(
                "Toggle big logs between the full details and a shortened "
                "view containing only relevant lines"
            )
            toggle_btn.connect(
                "clicked",
                lambda _b, incident=inc, info=detail, box=container: (
                    self._toggle_incident_short_logs(incident, info, box), None
                )[1],
            )
            set_pointer_cursor(toggle_btn)
            header_row.pack_end(toggle_btn, False, False, 0)
        panel.pack_start(header_row, False, False, 0)

        if shortened and has_big_log:
            note = Gtk.Label(
                label="Shortened view: big logs show a 5–7 line relevant excerpt; small logs are unchanged."
            )
            note.set_halign(Gtk.Align.START)
            note.set_xalign(0.0)
            note.set_line_wrap(True)
            note.get_style_context().add_class("meta-text")
            panel.pack_start(note, False, False, 0)

        if not events:
            empty = Gtk.Label(label="No event payloads returned for this incident.")
            empty.set_halign(Gtk.Align.START)
            empty.get_style_context().add_class("meta-text")
            panel.pack_start(empty, False, False, 0)

        for ev in events:
            row = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=4)
            row.get_style_context().add_class("timeline-entry")

            ev_sev = normalize_severity(ev.get("priority"))
            meta = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)
            ts_lbl = Gtk.Label(label=format_time(ev.get("timestamp")))
            ts_lbl.get_style_context().add_class("log-time")
            meta.pack_start(ts_lbl, False, False, 0)
            meta.pack_start(self._make_badge(ev_sev, ev_sev), False, False, 0)
            origin_bits = [
                str(x) for x in [
                    ev.get("source"),
                    ev.get("application"),
                    ev.get("service"),
                    f"pid {ev.get('pid')}" if ev.get("pid") else None,
                ] if x
            ]
            if origin_bits:
                origin_lbl = Gtk.Label(label=" · ".join(origin_bits))
                origin_lbl.get_style_context().add_class("meta-text")
                meta.pack_start(origin_lbl, False, False, 0)
            row.pack_start(meta, False, False, 0)

            full_message = str(
                ev.get("original_message")
                or ev.get("normalized_message")
                or ev.get("message")
                or ""
            )
            display_message = (
                brief_log_message(full_message)
                if shortened and is_big_log(full_message)
                else full_message
            )
            msg = Gtk.Label(label=display_message)
            msg.set_halign(Gtk.Align.START)
            msg.set_xalign(0.0)
            msg.set_line_wrap(True)
            msg.set_line_wrap_mode(Pango.WrapMode.WORD_CHAR)
            msg.set_selectable(True)
            msg.get_style_context().add_class("mono-text")
            row.pack_start(msg, False, False, 0)
            panel.pack_start(row, False, False, 0)

        for d in diagnoses:
            diag = d.get("diagnosis") or {}
            row = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=4)
            row.get_style_context().add_class("timeline-entry")
            row.get_style_context().add_class("ai")
            h = Gtk.Label(label="AI DIAGNOSIS")
            h.set_halign(Gtk.Align.START)
            h.get_style_context().add_class("block-label")
            row.pack_start(h, False, False, 0)
            rc = Gtk.Label(label=str(diag.get("root_cause") or "—"))
            rc.set_halign(Gtk.Align.START)
            rc.set_xalign(0.0)
            rc.set_line_wrap(True)
            rc.set_selectable(True)
            rc.get_style_context().add_class("body-text")
            row.pack_start(rc, False, False, 0)
            panel.pack_start(row, False, False, 0)

        container.pack_start(panel, False, False, 0)
        container.show_all()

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
                self._clear_box(container)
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

    def _toggle_timeline_short_logs(self, inc, detail, container):
        inc_id = str(inc.get("id") or "")
        if not inc_id:
            return
        if inc_id in self.expanded_timeline_logs:
            self.expanded_timeline_logs.discard(inc_id)
        else:
            self.expanded_timeline_logs.add(inc_id)
        self._clear_box(container)
        self._render_timeline_widget(inc, detail, container)
        container.show_all()

    def _render_timeline_widget(self, inc, detail, container):
        sev = normalize_severity(inc.get("severity"))
        inc_id = str(inc.get("id") or "")
        events = [
            ev
            for ev in (detail.get("events") or [])
            if not is_noise_message(ev.get("original_message") or ev.get("message") or "")
        ]
        diagnoses = detail.get("diagnoses") or []
        has_big_log = any(
            is_big_log(
                ev.get("original_message")
                or ev.get("normalized_message")
                or ev.get("message")
                or ""
            )
            for ev in events
        )
        # In the AI Investigation timeline, big logs show relevant lines by
        # default; users can expand to the complete log with the toggle.
        expanded = bool(inc_id) and inc_id in self.expanded_timeline_logs
        shortened = has_big_log and not expanded

        panel = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8)
        panel.get_style_context().add_class("timeline-panel")

        header_row = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)
        hdr = Gtk.Label(
            label=f"INCIDENT TIMELINE  ·  {len(events)} recorded event(s)"
            + (f"  ·  {len(diagnoses)} diagnosis(es)" if diagnoses else "")
        )
        hdr.set_halign(Gtk.Align.START)
        hdr.get_style_context().add_class("block-label")
        header_row.pack_start(hdr, True, True, 0)
        if has_big_log and inc_id:
            toggle_btn = Gtk.Button(
                label="Show full logs" if shortened else "Show relevant only"
            )
            toggle_btn.get_style_context().add_class("btn-small")
            toggle_btn.set_tooltip_text(
                "Toggle big logs between the full details and a shortened "
                "view containing only relevant lines"
            )
            toggle_btn.connect(
                "clicked",
                lambda _b, incident=inc, info=detail, box=container: (
                    self._toggle_timeline_short_logs(incident, info, box), None
                )[1],
            )
            set_pointer_cursor(toggle_btn)
            header_row.pack_end(toggle_btn, False, False, 0)
        panel.pack_start(header_row, False, False, 0)

        if shortened and has_big_log:
            note = Gtk.Label(
                label="Relevant logs shown by default for big logs; small logs are unchanged. Click Show full logs to expand."
            )
            note.set_halign(Gtk.Align.START)
            note.set_xalign(0.0)
            note.set_line_wrap(True)
            note.get_style_context().add_class("meta-text")
            panel.pack_start(note, False, False, 0)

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
                diag.get("root_cause") or "Investigated with AI",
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
            if _kind == "event" and shortened and is_big_log(body):
                body = brief_log_message(body)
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

    def _update_log_shorten_button(self, has_big_log):
        if has_big_log:
            self.log_shorten_btn.set_no_show_all(False)
            self.log_shorten_btn.set_label(
                "Show full logs" if self.logs_shorten_big else "Show relevant only"
            )
            self.log_shorten_btn.show_all()
        else:
            self.logs_shorten_big = False
            self.log_shorten_btn.hide()

    def _toggle_logs_shorten(self):
        self.logs_shorten_big = not self.logs_shorten_big
        has_big_log = any(
            is_big_log(
                ev.get("original_message")
                or ev.get("normalized_message")
                or ev.get("message")
                or ""
            )
            for ev in self._log_events
        )
        self._update_log_shorten_button(has_big_log)
        self._render_log_rows()

    def _render_log_rows(self):
        events = self._log_events
        self._clear_box(self.log_list_box)
        suffix = " · relevant only for big logs" if self.logs_shorten_big else ""
        self.log_count_label.set_text(f"{len(events)} event(s){suffix}")

        if not events:
            self.log_list_box.pack_start(
                self._make_empty("No matching events collected yet."), False, False, 0
            )
            self.log_list_box.show_all()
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

            full_message = str(
                ev.get("original_message") or ev.get("normalized_message") or ""
            )
            display_message = (
                brief_log_message(full_message)
                if self.logs_shorten_big and is_big_log(full_message)
                else full_message
            )
            msg = Gtk.Label(label=display_message)
            msg.set_halign(Gtk.Align.START)
            msg.set_xalign(0.0)
            msg.set_line_wrap(True)
            msg.set_line_wrap_mode(Pango.WrapMode.WORD_CHAR)
            msg.get_style_context().add_class("log-msg")
            row.pack_start(msg, True, True, 0)

            self.log_list_box.pack_start(row, False, False, 0)

        self.log_list_box.show_all()

    def load_logs(self):
        query = self.log_search.get_text().strip()
        params = {"query": query, "limit": 200} if query else {"limit": 200}
        result, err = ipc_call("events.search", params, timeout=6)
        self._clear_box(self.log_list_box)

        if err:
            self._log_events = []
            self._update_log_shorten_button(False)
            self.log_list_box.pack_start(self._make_error_note(err), False, False, 0)
            self.log_list_box.show_all()
            self.log_count_label.set_text("Failed to load logs")
            return

        raw = result if isinstance(result, list) else (result or {}).get("events", [])
        events = [
            ev
            for ev in raw
            if not is_noise_message(ev.get("original_message") or ev.get("message") or "")
        ]
        self._log_events = events
        has_big_log = any(
            is_big_log(
                ev.get("original_message")
                or ev.get("normalized_message")
                or ev.get("message")
                or ""
            )
            for ev in events
        )
        if not has_big_log:
            self.logs_shorten_big = False
        self._update_log_shorten_button(has_big_log)
        self._render_log_rows()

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
        if not hasattr(self, "ai_search"):
            return
        query = self.ai_search.get_text().strip()

        # Compact picker: matching incidents are shown only while searching.
        self._clear_box(self.ai_picker_list)
        if not query:
            self.ai_results_scroll.hide()
            return

        filtered = self._filtered_ai_incidents()
        if not filtered:
            self.ai_picker_list.pack_start(
                self._make_empty("No incidents match your search."), False, False, 0
            )
        else:
            for inc in filtered:
                card = self._make_incident_card(
                    inc,
                    compact=True,
                    allow_timeline=False,
                    on_click=lambda i: self.select_incident(i, switch_tab=False),
                )
                self.ai_picker_list.pack_start(card, False, False, 0)
        self.ai_picker_list.show_all()
        self.ai_results_scroll.show()

    def _get_ai_prompt(self):
        if not hasattr(self, "ai_prompt_view"):
            return ""
        buf = self.ai_prompt_view.get_buffer()
        start, end = buf.get_bounds()
        return buf.get_text(start, end, False).strip()

    def _set_ai_prompt(self, text):
        if hasattr(self, "ai_prompt_view"):
            self.ai_prompt_view.get_buffer().set_text(str(text or ""))

    def _clear_ai_search(self):
        self.ai_search.set_text("")
        self.selected_incident_id = None
        self.selected_kernel_event = None
        self.one_line_fix_text = ""
        self._set_ai_prompt("")
        self._clear_box(self.ai_error_box)
        self._clear_box(self.ai_result_body)
        self.ai_result_panel.hide()
        self.ai_run_btn.set_label("Investigate with AI")
        if hasattr(self, "ai_status_label"):
            self.ai_status_label.set_text("")
        self._refresh_ai_picker()
        self._render_ai_selected()

    def select_incident(self, incident_id, switch_tab=False):
        if not incident_id:
            return
        self.selected_kernel_event = None
        self.selected_incident_id = str(incident_id)
        if switch_tab:
            self._switch_section("ai")
        else:
            self._refresh_ai_picker()
            self._render_ai_selected()
        if self.current_section == "incidents":
            self.render_incidents()
        if switch_tab and hasattr(self, "ai_prompt_view"):
            self.ai_prompt_view.grab_focus()

    def select_kernel_event(self, event_id, switch_tab=False):
        if not event_id:
            return
        eid = str(event_id)
        ev = None
        for item in self.kernel_events:
            if str(item.get("id") or "") == eid:
                ev = item
                break
        if ev is None:
            result, err = ipc_call("kernel.list", {"limit": 500}, timeout=4)
            if not err and isinstance(result, list):
                for item in result:
                    if str(item.get("id") or "") == eid:
                        ev = item
                        break
        self.selected_incident_id = None
        self.selected_kernel_event = ev if isinstance(ev, dict) else {"id": eid}
        if switch_tab:
            self._switch_section("ai")
        else:
            self._refresh_ai_picker()
            self._render_ai_selected()
        if switch_tab and hasattr(self, "ai_prompt_view"):
            self.ai_prompt_view.grab_focus()

    def _find_incident(self, incident_id):
        for inc in self.incidents:
            if str(inc.get("id")) == str(incident_id):
                return inc
        return None

    def _ai_log_mode_key(self):
        if self.selected_incident_id:
            return f"incident:{self.selected_incident_id}"
        if self.selected_kernel_event:
            event_id = str(self.selected_kernel_event.get("id") or "")
            if event_id:
                return f"kernel:{event_id}"
        return None

    def _ai_send_full_logs(self):
        key = self._ai_log_mode_key()
        return bool(key and key in self.ai_full_log_keys)

    def _toggle_ai_log_mode(self):
        key = self._ai_log_mode_key()
        if not key:
            return
        if key in self.ai_full_log_keys:
            self.ai_full_log_keys.discard(key)
        else:
            self.ai_full_log_keys.add(key)
        self._render_ai_selected()

    def _make_ai_log_mode_row(self):
        key = self._ai_log_mode_key()
        if not key:
            return None
        send_full = key in self.ai_full_log_keys
        row = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)

        mode_lbl = Gtk.Label(
            label=(
                "Logs to AI: Full logs"
                if send_full
                else "Logs to AI: Condensed logs (default)"
            )
        )
        mode_lbl.set_halign(Gtk.Align.START)
        mode_lbl.set_xalign(0.0)
        mode_lbl.set_line_wrap(True)
        mode_lbl.get_style_context().add_class("meta-text")
        row.pack_start(mode_lbl, True, True, 0)

        toggle_btn = Gtk.Button(
            label="Send condensed logs" if send_full else "Send full logs"
        )
        toggle_btn.get_style_context().add_class("btn-small")
        toggle_btn.set_tooltip_text(
            "Toggle whether the next AI investigation for this item sends "
            "condensed 5–7 line logs or the complete full logs"
        )
        toggle_btn.set_sensitive(not self._investigating)
        toggle_btn.connect("clicked", lambda _b: self._toggle_ai_log_mode())
        set_pointer_cursor(toggle_btn)
        row.pack_end(toggle_btn, False, False, 0)
        return row

    def _render_ai_selected(self):
        self._clear_box(self.ai_selected_box)

        if self.selected_kernel_event:
            ev = self.selected_kernel_event
            sev = normalize_severity(ev.get("priority"))
            card = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8)
            card.get_style_context().add_class("incident-card")
            card.get_style_context().add_class(sev)

            top = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)
            title = Gtk.Label(
                label=str(
                    ev.get("original_message")
                    or ev.get("normalized_message")
                    or "Kernel event"
                )
            )
            title.set_halign(Gtk.Align.START)
            title.set_xalign(0.0)
            title.set_line_wrap(True)
            title.set_line_wrap_mode(Pango.WrapMode.WORD_CHAR)
            title.set_selectable(True)
            title.get_style_context().add_class("mono-text")
            top.pack_start(title, True, True, 0)
            top.pack_end(self._make_badge(sev, sev), False, False, 0)
            card.pack_start(top, False, False, 0)

            meta = Gtk.Label(
                label=f"Kernel event  ·  {format_time(ev.get('timestamp'))}  ·  "
                f"{ev.get('source') or 'KernelJournal'}"
            )
            meta.set_halign(Gtk.Align.START)
            meta.set_xalign(0.0)
            meta.set_line_wrap(True)
            meta.get_style_context().add_class("meta-text")
            card.pack_start(meta, False, False, 0)

            log_mode_row = self._make_ai_log_mode_row()
            if log_mode_row is not None:
                card.pack_start(log_mode_row, False, False, 0)

            self.ai_selected_box.pack_start(card, False, False, 0)
            self.ai_selected_box.show_all()
            self.ai_run_btn.set_sensitive(not self._investigating)
            return

        inc = self._find_incident(self.selected_incident_id) if self.selected_incident_id else None
        if not inc:
            self.ai_selected_box.pack_start(
                self._make_empty(
                    "Select an incident from the search list above, the dropdown, "
                    "the Incidents tab, or investigate a kernel error from the Kernel tab."
                ),
                False,
                False,
                0,
            )
            self.ai_selected_box.show_all()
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

        log_mode_row = self._make_ai_log_mode_row()
        if log_mode_row is not None:
            card.pack_start(log_mode_row, False, False, 0)

        self.ai_selected_box.pack_start(card, False, False, 0)

        # Inline timeline for the selected incident
        tl_wrap = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=0)
        self.ai_selected_box.pack_start(tl_wrap, False, False, 0)
        self._populate_timeline_async(inc, tl_wrap)

        self.ai_selected_box.show_all()
        self.ai_run_btn.set_sensitive(not self._investigating)

    def start_investigation(self):
        if self._investigating:
            return
        if self.selected_incident_id:
            inc_id = self.selected_incident_id
            target_params = {"incident_id": inc_id}
            inc = self._find_incident(inc_id)
        elif self.selected_kernel_event:
            inc_id = None
            inc = None
            event_id = str(self.selected_kernel_event.get("id") or "")
            if not event_id:
                return
            target_params = {"event_id": event_id}
        else:
            return

        prompt = self._get_ai_prompt()
        if prompt:
            target_params["prompt"] = prompt
        target_params["full_logs"] = self._ai_send_full_logs()

        self._clear_box(self.ai_error_box)
        self.ai_result_panel.hide()
        self._investigating = True
        self.ai_run_btn.set_sensitive(False)
        self.ai_run_btn.set_label("Investigating…")
        self.ai_status_label.set_text("Redacting context locally and querying AI…")

        def _worker():
            res, err = ipc_call("diagnosis.start", target_params, timeout=90)
            GLib.idle_add(_done, res, err)

        def _done(res, err):
            self._investigating = False
            self.ai_run_btn.set_label("Investigate with AI")
            self.ai_run_btn.set_sensitive(
                bool(self.selected_incident_id or self.selected_kernel_event)
            )
            self.ai_status_label.set_text("")

            if err:
                self.ai_error_box.pack_start(self._make_error_note(err), False, False, 0)
                self.ai_error_box.show_all()
                return False

            if not isinstance(res, dict):
                self.ai_error_box.pack_start(
                    self._make_error_note("Unexpected response from daemon."), False, False, 0
                )
                self.ai_error_box.show_all()
                return False

            # Record in session history and invalidate cached timeline for this incident
            entry = {
                "id": res.get("id") or str(uuid_mod.uuid4()),
                "at": res.get("at") or datetime.now(timezone.utc).isoformat(),
                "incident": res.get("incident") or {
                    "id": inc_id or (self.selected_kernel_event or {}).get("id", ""),
                    "title": inc.get("title") if inc else "Kernel event",
                    "severity": inc.get("severity") if inc else "error",
                    "status": inc.get("status") if inc else "open",
                },
                "diagnosis": res.get("diagnosis") or {},
            }
            self.session_history.insert(0, entry)
            if inc_id:
                self.incident_details_cache.pop(inc_id, None)
            self._render_diagnosis(entry["diagnosis"])
            self._render_ai_selected()
            return False

        threading.Thread(target=_worker, daemon=True).start()

    def _render_diagnosis(self, d, target=None):
        target = target if target is not None else self.ai_result_body
        self._clear_box(target)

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
            target.pack_start(blk, False, False, 0)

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
            target.pack_start(blk, False, False, 0)

        add_text_block("Root cause", d.get("root_cause"))
        add_text_block("Summary", d.get("summary"))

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
        target.pack_start(cblk, False, False, 0)

        add_list_block("Evidence", d.get("evidence") or [])
        solutions = d.get("solutions") or []
        add_list_block("Suggested solutions", solutions)
        add_list_block("How to verify", d.get("verification_steps") or [])

        one_line = build_one_line_fix(d)
        self.one_line_fix_text = one_line

        fix_box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8)
        fix_box.get_style_context().add_class("oneline-fix")
        fhdr = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)
        ftitle = Gtk.Label(label="ONE-LINE FIX (paste-ready bash)")
        ftitle.set_halign(Gtk.Align.START)
        ftitle.get_style_context().add_class("oneline-title")
        copy_btn = Gtk.Button(label="Copy")
        copy_btn.get_style_context().add_class("copy-btn")
        copy_btn.connect("clicked", lambda b: self._copy_text(one_line, b))
        set_pointer_cursor(copy_btn)
        fhdr.pack_start(ftitle, True, True, 0)
        fhdr.pack_end(copy_btn, False, False, 0)
        fix_box.pack_start(fhdr, False, False, 0)

        fix_lbl = Gtk.Label(
            label=one_line or "No executable shell command was returned by the provider."
        )
        fix_lbl.set_halign(Gtk.Align.START)
        fix_lbl.set_xalign(0.0)
        fix_lbl.set_line_wrap(True)
        fix_lbl.set_line_wrap_mode(Pango.WrapMode.WORD_CHAR)
        fix_lbl.set_selectable(True)
        fix_lbl.get_style_context().add_class("fix-code")
        fix_box.pack_start(fix_lbl, False, False, 0)

        target.pack_start(fix_box, False, False, 0)
        if target is self.ai_result_body:
            self.ai_result_panel.set_no_show_all(False)
            self.ai_result_panel.show_all()
        else:
            target.show_all()

    def _render_diagnosis_into(self, d, target):
        self._render_diagnosis(d, target)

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

            fix = build_one_line_fix(diag)
            if fix:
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
