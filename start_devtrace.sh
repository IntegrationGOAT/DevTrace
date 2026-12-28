#!/bin/bash
# DevTrace — build, start daemon + UI, open the dashboard.
#
# Usage:
#   ./start_devtrace.sh            # build if needed, start, open browser
#   GROQ_API_KEY=... ./start_devtrace.sh
#
# The Groq API key can also be stored once in ~/.config/devtrace/env
# so you don't have to export it every time.

set -euo pipefail

PROJECT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
DAEMON_BIN="$PROJECT_DIR/target/release/devtrace-daemon"
UI_DIR="$PROJECT_DIR/ui"
LOG_DAEMON="/tmp/devtrace-daemon.log"
LOG_UI="/tmp/devtrace-ui.log"

# ---------------------------------------------------------------- env setup

# Load persisted env (GROQ_API_KEY etc.) if present.
ENV_FILE="$HOME/.config/devtrace/env"
if [ -f "$ENV_FILE" ]; then
    set -a; source "$ENV_FILE"; set +a
fi

# ------------------------------------------------------- shell integration

echo "==> Installing shell error tracking…"
mkdir -p "$HOME/.config/devtrace"
cp "$PROJECT_DIR/packaging/shell/devtrace-shell-integration.zsh" \
   "$HOME/.config/devtrace/shell-integration.zsh"

# Idempotently add source line to .zshrc if missing.
if ! grep -q "shell-integration.zsh" "$HOME/.zshrc" 2>/dev/null; then
    printf '\n# DevTrace: track shell errors (command failures) in the system journal\n[ -f "$HOME/.config/devtrace/shell-integration.zsh" ] && source "$HOME/.config/devtrace/shell-integration.zsh"\n' >> "$HOME/.zshrc"
    echo "    added to ~/.zshrc (new zsh sessions will log command failures)"
else
    echo "    already in ~/.zshrc"
fi

if [ -z "${GROQ_API_KEY:-}" ]; then
    echo "NOTE: GROQ_API_KEY is not set."
    echo "  AI investigations will report 'key not configured' until you set it."
    echo "  To persist it:  echo 'GROQ_API_KEY=your-key' > ~/.config/devtrace/env"
fi

# ------------------------------------------------------- stop old instances

echo "==> Stopping any previous instances…"
pkill -x devtrace-daemon 2>/dev/null || true
pkill -f "node $UI_DIR/index.js" 2>/dev/null || true
sleep 1

# -------------------------------------------------------------------- build

echo "==> Building devtrace-daemon (release)…"
cd "$PROJECT_DIR"
cargo build --release -p devtrace-daemon

# ------------------------------------------------------------------- start

echo "==> Starting daemon…"
nohup "$DAEMON_BIN" > "$LOG_DAEMON" 2>&1 &
DAEMON_PID=$!
sleep 2

if ! kill -0 "$DAEMON_PID" 2>/dev/null; then
    echo "ERROR: daemon failed to start. Log:"
    cat "$LOG_DAEMON"
    exit 1
fi
echo "    daemon PID $DAEMON_PID (log: $LOG_DAEMON)"

echo "==> Starting UI server…"
if [ ! -d "$UI_DIR/node_modules" ]; then
    (cd "$UI_DIR" && npm install --silent)
fi
cd "$UI_DIR"
nohup node index.js > "$LOG_UI" 2>&1 &
UI_PID=$!
sleep 1

if ! kill -0 "$UI_PID" 2>/dev/null; then
    echo "ERROR: UI server failed to start. Log:"
    cat "$LOG_UI"
    exit 1
fi
echo "    UI PID $UI_PID (log: $LOG_UI)"

# ----------------------------------------------------------------- connect

echo "==> Verifying…"
sleep 1
if curl -sf http://localhost:3000/api/status | grep -q '"online":true'; then
    echo "    daemon connected ✓"
else
    echo "    WARNING: daemon not reachable yet — check $LOG_DAEMON"
fi

echo "==> Opening DevTrace UI…"
(xdg-open http://localhost:3000 >/dev/null 2>&1 || firefox http://localhost:3000 >/dev/null 2>&1 || true) &

cat << BANNER

============================================================
 DevTrace is running
   UI:        http://localhost:3000
   Daemon log: $LOG_DAEMON
   UI log:     $LOG_UI
 Stop:        pkill -x devtrace-daemon; pkill -f "node $UI_DIR/index.js"
============================================================
BANNER