#!/bin/bash
# DevTrace — build and start the daemon + native GTK desktop app.
#
# No web server and no browser are used. AI provider credentials are configured
# inside the app's API tab; if no provider is configured, an error is shown only
# when you start an investigation.

set -euo pipefail

PROJECT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
DAEMON_BIN="$PROJECT_DIR/target/release/devtrace-daemon"
DESKTOP_APP="$PROJECT_DIR/crates/devtrace-desktop/src/main.py"
LOG_DAEMON="/tmp/devtrace-daemon.log"

# ------------------------------------------------------- shell integration

echo "==> Installing shell error tracking…"
mkdir -p "$HOME/.config/devtrace"
cp "$PROJECT_DIR/packaging/shell/devtrace-shell-integration.zsh" \
   "$HOME/.config/devtrace/shell-integration.zsh"

if ! grep -q "shell-integration.zsh" "$HOME/.zshrc" 2>/dev/null; then
    printf '\n# DevTrace: track shell errors (command failures) in the system journal\n[ -f "$HOME/.config/devtrace/shell-integration.zsh" ] && source "$HOME/.config/devtrace/shell-integration.zsh"\n' >> "$HOME/.zshrc"
    echo "    added to ~/.zshrc (new zsh sessions will log command failures)"
else
    echo "    already in ~/.zshrc"
fi

# ------------------------------------------------------- stop old instances

echo "==> Stopping any previous daemon…"
pkill -x devtrace-daemon 2>/dev/null || true
sleep 1

# -------------------------------------------------------------------- build

echo "==> Building devtrace-daemon (release)…"
cd "$PROJECT_DIR"
cargo build --release -p devtrace-daemon

# ------------------------------------------------------------------- start

export XDG_RUNTIME_DIR="${XDG_RUNTIME_DIR:-/run/user/$(id -u)}"
mkdir -p "$XDG_RUNTIME_DIR"

echo "==> Starting daemon…"
nohup "$DAEMON_BIN" > "$LOG_DAEMON" 2>&1 &
DAEMON_PID=$!

for _ in $(seq 1 40); do
    if [ -S "$XDG_RUNTIME_DIR/devtrace.sock" ]; then
        break
    fi
    if ! kill -0 "$DAEMON_PID" 2>/dev/null; then
        echo "ERROR: daemon failed to start. Log:"
        cat "$LOG_DAEMON"
        exit 1
    fi
    sleep 0.25
done

if [ ! -S "$XDG_RUNTIME_DIR/devtrace.sock" ]; then
    echo "ERROR: daemon IPC socket did not appear. Log:"
    cat "$LOG_DAEMON"
    exit 1
fi
echo "    daemon PID $DAEMON_PID (log: $LOG_DAEMON)"

cleanup() {
    kill "$DAEMON_PID" 2>/dev/null || true
}
trap cleanup EXIT INT TERM

echo "==> Launching native GTK desktop app…"
python3 "$DESKTOP_APP"

echo "DevTrace stopped."
