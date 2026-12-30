# DevTrace

**Native Linux diagnostics with AI-powered investigations.**

![Version](https://img.shields.io/badge/version-v1.0.0-bb86fc)
![Rust](https://img.shields.io/badge/built%20with-Rust-dea584)
![GTK3](https://img.shields.io/badge/UI-GTK3-7e57c2)
![SQLite](https://img.shields.io/badge/storage-SQLite-003B57)
![Linux](https://img.shields.io/badge/platform-Linux-FCC624)

DevTrace is a native GTK3 desktop application plus a Rust background daemon for
Linux. It continuously watches the systemd journal (system, user, and kernel),
the pacman transaction log, and even your **failing shell commands**, filters
noise, groups related events into color-coded **incidents**, and lets you
investigate any problem with the **AI provider of your choice** — OpenAI,
Anthropic, Gemini, Groq, OpenRouter, Ollama, LM Studio, or any custom provider
speaking the standard Inference API.

There is no web UI, no localhost server, and no browser: the desktop app talks
to the daemon over a local Unix socket, and nothing is sent to any AI provider
without your explicit action — and never without local redaction of secrets.

---

## What's new in v1.0.0

- **Official v1.0.0 release** across all workspace crates, the GTK3 desktop UI,
  the `AppRun` launcher handshake (verifying `version == "1.0.0"` and daemon AI
  capabilities), and desktop metadata (`Version=1.0`, `X-AppVersion=1.0.0`).
- **Redesigned dark GTK3 interface**: purple-indigo gradient chrome across the
  headerbar, sidebar, and main canvas; borderless rounded cards, panels, and
  inputs; pill badges; soft drop shadows; hoverable log rows; and a collapsible
  sidebar (`☰ Hide sidebar`).
- **Streamlined AI Investigation prompt**: replaced the multi-line text box
  with a single-line `Gtk.Entry` matching the search fields — press **Enter** to
  send your prompt immediately.
- **Smarter AI context & log briefing**: oversized logs (>1,200 chars or >25
  lines) are condensed by default into 5–7 line diagnostic excerpts. A
  per-incident **Send full logs** toggle lets you opt into sending complete,
  uncondensed logs.
- **Dedicated OS Information tab** with color-coded System, Desktop, Hardware,
  and Network panels powered locally by `fastfetch` (with system fallbacks) and
  a quick summary card on Overview.
- **Header & footer versioning**: live `Linux Diagnostics · v1.0.0` headerbar
  subtitle and `DevTrace v1.0.0 · Native GTK3` sidebar footer.

---

## Screenshots

> Screenshots show the official **DevTrace v1.0.0** GTK3 interface with sample
> demo data across all 8 tabs.

### Overview — live daemon status, monitoring & autostart toggles, clickable stat cards, system summary

![Overview](docs/images/overview.png)

### OS Information — System, Desktop, Hardware, and Network details at a glance

![OS Information](docs/images/os-information.png)

### Incidents — color-coded groups; click any incident to expand events and AI diagnosis

![Incidents](docs/images/incidents.png)

### Kernel Errors — isolated kernel pane with expandable error cards and metadata

![Kernel Errors](docs/images/kernel-errors.png)

### Log Explorer — searchable non-kernel events stored in SQLite

![Log Explorer](docs/images/log-explorer.png)

### AI Investigation — incident timeline, condensed/full logs toggle, and prompt input

![AI Investigation](docs/images/ai-investigation.png)

### AI Investigation (Result) — Enter-to-send prompt, confidence bar, evidence, and one-line fix

![AI Investigation Result](docs/images/ai-diagnosis-result.png)

### API — any provider, hardcoded base URLs, model discovery, live verification

![API](docs/images/api.png)

### Resolution History — searchable past diagnoses with copyable fixes

![Resolution History](docs/images/resolution-history.png)

---

## Features

### Monitoring & collection
- **Systemd journal** (system, user, and kernel) read natively via `sd_journal`
  FFI — no `journalctl` subprocesses — with persistent cursors so nothing is
  missed or double-read across restarts.
- **Pacman transaction log** collection to correlate package upgrades with
  breakage.
- **Shell integration** (zsh): every `command not found` and every failing
  command (`command failed (exit N): …`) is logged to the journal and picked
  up as a first-class incident.
- **Monitoring on/off toggle** — pause or resume collection from the UI
  without stopping the daemon.
- **Autostart on/off toggle** — controls login startup via the XDG autostart
  entry (`~/.config/autostart/devtrace.desktop`) and the systemd user service
  enablement symlink. Toggling never stops a running daemon.
- **Central "Clear all logs"** — wipes every stored event, kernel entry,
  incident, diagnosis, and history entry while preserving your API settings.

### OS Information
- Dedicated tab displaying **System**, **Desktop**, **Hardware**, and **Network**
  cards collected locally on your machine.
- Overview includes a compact System card with an **OS Information →** jump
  button.

### Incidents
- Events are normalized, noise-filtered (successful exits, prompts, debug
  chatter, benign lines), fingerprinted, deduplicated, and **grouped into
  incidents** with rule-based severity classification.
- Color-coded cards: click any incident to **expand the complete error** with
  its full event timeline and latest **AI Diagnosis** preview.
- Search + severity filters, clickable Overview stat cards (Critical / Errors /
  Warnings / Kernel open the matching view), and a Recent Incidents panel.
- Kernel events are **excluded** from Incidents, Recent Incidents, Log
  Explorer, and AI incident search.

### Kernel Errors pane
- Dedicated pane for kernel journal errors and messages only.
- Kernel cards **expand on click** to show the complete kernel message plus
  metadata (source, normalized message, priority, timestamp, application /
  service, fingerprint).
- **"Investigate with AI →"** redirects to the AI Investigation tab with the
  kernel event selected — exactly like incidents — instead of running
  immediately.

### AI Investigation
- **Prompt-driven**: selecting an incident or kernel event never starts an
  investigation. Write what you want the AI to focus on in the single-line
  prompt input and press **Enter** (or click **Investigate with AI**).
- Compact search-only problem finder: results appear while you type; no
  dropdown and no permanently visible list.
- **Condensed vs. full logs**: oversized logs (>1,200 characters or >25 lines)
  are briefed into 5–7 line relevant excerpts by default. Use the per-incident
  **Send full logs** toggle when you want the complete raw log sent to the
  provider.
- Structured results: **probable root cause, summary, confidence bar,
  supporting evidence, suggested solutions, verification steps**.
- The **One-line Fix** is always a paste-ready shell command (prose is
  filtered out; only recognized executables make the cut) with a Copy button.
- Works for both normal incidents and individual kernel events.
- Everything is **redacted locally** before it leaves your machine (see
  [Privacy & security](#privacy--security)).

### API tab
- **No defaults, no credentials in CLI or startup**: configure everything in
  the app; an error appears only if you start an investigation unconfigured.
- Built-in providers use **hardcoded official base URLs** (locked in the UI);
  custom providers enter their own.
- **API keys are never displayed again** after saving — stored locally in
  SQLite, never returned to the UI.
- **Model discovery**: `Fetch models` queries the provider's `/models`
  endpoint and filters unusable models (embeddings, TTS, whisper, guard
  models, audio/video outputs).
- The Model field is **typable and searchable** with closest-match completion;
  leave it **blank** to auto-select the first available model at request time.
- Every configuration is **verified with a live request before it is saved**.
- **"Clear all saved API settings"** deletes the stored provider, API key,
  model, and base URL in one click.

### Resolution History
- Every investigation is persisted with its diagnosis and fix.
- Searchable history cards with severity colors, confidence badges, and
  paste-ready fixes with Copy buttons.
- **"Open in Investigation →"** jumps back to the AI Investigation tab with that
  incident selected.

### Privacy & security
- **Local redaction before any AI call**: bearer tokens, `api_key`/`secret`/
  `token`/`password` key–value patterns, long hex blobs, and email addresses
  are stripped from incident summaries, event text, system metadata, and your
  prompt.
- API keys are stored locally in SQLite and never echoed back to the frontend
  (`has_api_key` only), never logged, and never printed.
- The AI provider only ever receives redacted JSON over HTTPS — no telemetry,
  no analytics, no cloud anything.

---

## Architecture

```
┌───────────────────────────────────────────────────────────────────┐
│                                                                   │
│  ┌────────────┐   ┌─────────────┐   ┌──────────────────────────┐  │
│  │ collectors │──▶│   engine    │──▶│        storage         │  │
│  │ journal    │   │ normalize   │   │ SQLite (WAL) + cursors   │  │
│  │ pacman     │   │ classify    │   │ events · incidents       │  │
│  │ (threads)  │   │ dedup       │   │ diagnoses · history      │  │
│  └────────────┘   │ fingerprint │   │ settings (AI config)     │  │
│                   │ group       │   └──────────────────────────┘  │
│                   └─────────────┘                                 │
│  ┌──────────────────────────────┐   ┌──────────────────────────┐  │
│  │            ai                │   │           ipc            │  │
│  │ Inference API / Anthropic /  │   │ Unix socket, framed JSON │  │
│  │ Gemini · briefing · redaction│   │ protocol v1              │  │
│  └──────────────────────────────┘   └──────────────────────────┘  │
└───────────────────────────────┬───────────────────────────────────┘
                                │ $XDG_RUNTIME_DIR/devtrace.sock
                                │
┌───────────────────────────────▼──────────────────────────────────┐
│              devtrace-desktop (native GTK3 app)                  │
│  Overview · OS Information · Incidents · Kernel · Log Explorer   │
│  AI Investigation · API · Resolution History    (v1.0.0 UI)      │
└──────────────────────────────────────────────────────────────────┘
```

| Crate | Responsibility |
|---|---|
| `devtrace-common` | Shared types, config (`devtrace.toml`), XDG path resolution, errors |
| `devtrace-collector` | Journal + pacman collectors with persistent cursors |
| `devtrace-engine` | Normalization, rule-based severity, fingerprints, dedup, incident grouping, noise filtering, correlation |
| `devtrace-storage` | SQLite persistence: events, incidents, diagnoses, fix history, settings, retention |
| `devtrace-ai` | Provider clients (Inference API, Anthropic `/messages`, Gemini `generateContent`), log briefing, model discovery & filtering, live verification, redaction, prompt plumbing |
| `devtrace-ipc` | Unix socket server + framed JSON protocol (4-byte LE length prefix) |
| `devtrace-daemon` | Service orchestration, monitoring/autostart toggles, IPC handler, systemd user service |
| `devtrace-desktop` | GTK3 UI (Python/PyGObject) with a tiny Rust launcher binary |
| `devtrace-resolver` | Fix-proposal generation library: allowlisted commands, risk classification, preconditions |

---

## Getting started

### Quick Start (AppImage — no setup required)

Download `DevTrace-x86_64.AppImage` and **just double-click it** to launch DevTrace — no installation, compilation, or manual setup required.

If your file manager doesn't execute it on double-click, mark it as executable once and run it:

```bash
chmod +x DevTrace-x86_64.AppImage
./DevTrace-x86_64.AppImage
```

`AppRun` automatically checks that any already-running daemon matches `v1.0.0` and exposes the AI briefing capabilities before launching the UI.

### Build & run from source

If you prefer to clone the repo and set things up yourself:

#### Requirements
- Linux with systemd (journal access; kernel events need readable journal)
- Rust (stable) toolchain
- Python 3 with `PyGObject` GTK3 (`python-gobject`, `gtk3`)
- Optional: `fastfetch` for rich OS Information details

#### Clone and run

```bash
git clone https://github.com/IntegrationGOAT/DevTrace.git
cd DevTrace
./start_devtrace.sh
```

This builds the daemon, installs the zsh shell integration into
`~/.zshrc`, starts the daemon (waiting for its IPC socket), and launches the
native GTK app. No credentials are requested at startup.

To run the daemon as a **systemd user service** instead:

```bash
mkdir -p ~/.config/systemd/user
cp packaging/systemd/devtrace-daemon.service ~/.config/systemd/user/
systemctl --user daemon-reload
systemctl --user enable --now devtrace-daemon.service
```

The Overview **Autostart: On/Off** button toggles login startup (XDG autostart
entry + the systemd user service symlink) without touching the running daemon.

#### Build the AppImage

```bash
cargo build --release -p devtrace-daemon
cp target/release/devtrace-daemon packaging/appimage/AppDir/usr/bin/devtrace-daemon
LD_LIBRARY_PATH="$PWD/squashfs-root/usr/lib:${LD_LIBRARY_PATH:-}" ARCH=x86_64 \
  ./squashfs-root/usr/bin/appimagetool packaging/appimage/AppDir \
  packaging/appimage/DevTrace-x86_64.AppImage
```

Run with:

```bash
./packaging/appimage/DevTrace-x86_64.AppImage
```

---

## Configuration

DevTrace resolves everything from XDG variables — nothing is hardcoded to
your home directory:

| Purpose | Default location |
|---|---|
| Config file | `$XDG_CONFIG_HOME/devtrace/devtrace.toml` (~/.config) |
| SQLite database | `$XDG_DATA_HOME/devtrace/devtrace.db` (~/.local/share) |
| Journal cursors | `$XDG_STATE_HOME/devtrace/cursors` (~/.local/state) |
| IPC socket | `$XDG_RUNTIME_DIR/devtrace.sock` |

`~/.config/devtrace/devtrace.toml` (all values shown are defaults):

```toml
[daemon]
auto_start = true
health_check_interval_secs = 30

[storage]
db_path = ""                 # empty = XDG default
retention_days = 30
max_events_per_source = 100000
wal_mode = true

[ai]
provider = ""                 # configured in the app's API tab
enabled = false
context_limit_tokens = 12000
redaction_enabled = true

[ipc]
socket_path = ""              # empty = $XDG_RUNTIME_DIR/devtrace.sock

[monitoring]
enabled = true
journal_system = true
journal_user = true
journal_kernel = true
pacman_log = true

[resolver]
allow_read_only = true
require_confirmation = true
max_execution_timeout_secs = 30
```

### Setting up an AI provider

1. Open the **API** tab.
2. Pick a provider. Built-in providers ship with hardcoded official base URLs;
   choose **Custom / Other** to enter any Inference API provider and its
   base URL (the custom provider ID field appears only for that selection).
3. Enter your **API key**. It is stored locally and never shown again.
4. Click **Fetch models**, then type in the Model field to search and pick
   one — or leave it blank to auto-select the first available model at
   request time.
5. Click **Verify & save configuration**. A tiny live request
   ("Reply with OK.") verifies the provider, key, base URL, and model before
   anything is stored.

| Provider | Protocol | Base URL |
|---|---|---|
| OpenAI | Inference API | `https://api.openai.com/v1` |
| Anthropic (Claude) | Native `/messages` | `https://api.anthropic.com/v1` |
| Google Gemini | Native `generateContent` | `https://generativelanguage.googleapis.com/v1beta` |
| Groq | Inference API | `https://api.groq.com/openai/v1` |
| OpenRouter | Inference API | `https://openrouter.ai/api/v1` |
| Together AI | Inference API | `https://api.together.xyz/v1` |
| DeepSeek | Inference API | `https://api.deepseek.com/v1` |
| Mistral AI | Inference API | `https://api.mistral.ai/v1` |
| xAI (Grok) | Inference API | `https://api.x.ai/v1` |
| Perplexity | Inference API | `https://api.perplexity.ai` |
| Fireworks AI | Inference API | `https://api.fireworks.ai/inference/v1` |
| Cerebras | Inference API | `https://api.cerebras.ai/v1` |
| Ollama (local) | Inference API | `http://localhost:11434/v1` |
| LM Studio (local) | Inference API | `http://localhost:1234/v1` |
| Custom / Other | Inference API | you provide it |

---

## IPC protocol

The desktop app and any external tool can talk to the daemon over the Unix
socket at `$XDG_RUNTIME_DIR/devtrace.sock`. Frames are
`<u32 little-endian length><JSON>`:

```json
{"version": 1, "request_id": "<uuid>", "method": "daemon.status", "params": {}}
```

| Method | Params | Purpose |
|---|---|---|
| `daemon.status` | — | online, monitoring, autostart, version (`1.0.0`), uptime, incident counts, AI `capabilities` |
| `monitoring.set` | `enabled: bool` | pause/resume collection (never stops the daemon) |
| `autostart.set` | `enabled: bool` | toggle login autostart (desktop entry + systemd symlink) |
| `logs.clear` | — | wipe events, incidents, diagnoses, and history (keeps API settings) |
| `incidents.list` | `query?`, `limit?` | non-kernel incidents |
| `incidents.get` | `id` | incident with full events and diagnoses |
| `kernel.list` | `query?`, `limit?` | kernel journal events only |
| `events.search` | `query?`, `limit?` | non-kernel event search |
| `diagnosis.start` | `incident_id` or `event_id`, `prompt?`, `full_logs?` | run an AI investigation (condensed briefing by default; `full_logs: true` sends raw logs) |
| `history.list` | `limit?` | persisted investigation history |
| `provider.get` | — | saved provider state (never the API key itself) |
| `provider.update` | `provider`, `api_key`, `base_url`, `model` | verify live, then save |
| `provider.models` | `provider`, `api_key`, `base_url` | usable models from `/models` |
| `provider.clear` | — | delete saved provider, key, model, and base URL |
| `settings.get` | — | monitoring state, retention days |
| `system.info` | — | OS release info |

---

## Development

```bash
cargo test --workspace     # unit tests across all crates
cargo fmt --all
```

The GTK UI is a single Python script that exists in two synced copies:
`packaging/appimage/AppDir/usr/share/devtrace/devtrace-desktop.py` (canonical)
and `crates/devtrace-desktop/src/main.py` (mirror) — keep them identical.

Repository layout:

```
crates/            Rust workspace (see architecture table above)
packaging/
  appimage/        AppDir + AppImage build
  systemd/         devtrace-daemon.service user unit
  shell/           zsh shell-integration hook
docs/images/       Screenshots used by this README
squashfs-root/     appimagetool used for AppImage packaging
start_devtrace.sh  Build + run everything from source
```
