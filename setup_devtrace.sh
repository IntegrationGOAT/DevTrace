#!/bin/bash
# DevTrace Setup and Startup Script.
# Builds and installs the daemon as a systemd user service. No AI credentials
# are requested here — configure the provider, API key, and base URL in the
# app's API tab (they are verified with a live request before saving).

set -euo pipefail

PROJECT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
STATE_DIR="${DEVTRACE_STATE_DIR:-$HOME/.local/state/devtrace}"
DAEMON_BIN="$PROJECT_DIR/target/release/devtrace-daemon"

echo "=== DevTrace Installation Script ==="
echo ""

echo "Creating state directory..."
mkdir -p "$STATE_DIR"
echo "State dir: $STATE_DIR"

echo "Building DevTrace daemon (release mode)..."
cd "$PROJECT_DIR"
cargo build --release -p devtrace-daemon

echo "Setting up systemd user service..."
mkdir -p "$HOME/.config/systemd/user"
cat > "$HOME/.config/systemd/user/devtrace-daemon.service" <<SVCEOF
[Unit]
Description=DevTrace Linux Diagnostics Daemon
After=network.target

[Service]
Type=simple
ExecStart=$DAEMON_BIN
Restart=on-failure
RestartSec=5
Environment=DEVTRACE_STATE_DIR=$STATE_DIR
WorkingDirectory=$PROJECT_DIR

[Install]
WantedBy=default.target
SVCEOF

echo "Starting DevTrace daemon..."
systemctl --user daemon-reload
systemctl --user enable devtrace-daemon.service
systemctl --user restart devtrace-daemon.service

echo "Checking status..."
sleep 2
systemctl --user --no-pager status devtrace-daemon.service || true

echo ""
echo "=== DevTrace Installation Complete ==="
echo ""
echo "The daemon is now running in the background."
echo "Start the native desktop app with:"
echo "  python3 $PROJECT_DIR/crates/devtrace-desktop/src/main.py"
echo ""
echo "Configure your AI provider in the app's API tab (no credentials are needed"
echo "until you start an investigation)."
echo "To view logs: journalctl --user -u devtrace-daemon.service"
echo "To stop: systemctl --user stop devtrace-daemon.service"
