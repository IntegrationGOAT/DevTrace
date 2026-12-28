#!/bin/bash
# DevTrace Setup and Startup Script
# This script builds, installs, and starts the DevTrace daemon.

set -e

echo "=== DevTrace Installation Script ==="
echo ""

# Step 1: Set Groq API key
if [ -z "$GROQ_API_KEY" ]; then
    echo "Please set GROQ_API_KEY environment variable:"
    echo "  export GROQ_API_KEY=gsk_YOUR_KEY_HERE"
    echo ""
    read -p "Enter your Groq API key (or press Enter to skip): " key
    if [ -n "$key" ]; then
        export GROQ_API_KEY="$key"
        echo "GROQ_API_KEY set."
    else
        echo "WARNING: Running without Groq API key - AI investigations will be offline-safe."
    fi
fi

# Step 2: Create state directory
echo "Creating state directory..."
export DEVTRACE_STATE_DIR="${DEVTRACE_STATE_DIR:-$HOME/.local/state/devtrace}"
mkdir -p "$DEVTRACE_STATE_DIR"
echo "State dir: $DEVTRACE_STATE_DIR"

# Step 3: Build the daemon
echo "Building DevTrace daemon (release mode)..."
cd /home/cyberphantom/Projects/devtrace
cargo build --release -p devtrace-daemon

# Step 4: Create systemd user service directory
echo "Setting up systemd user service..."
mkdir -p ~/.config/systemd/user
cat > ~/.config/systemd/user/devtrace-daemon.service << 'EOF'
[Unit]
Description=DevTrace Linux Diagnostics Daemon
After=network.target

[Service]
Type=simple
ExecStart=/home/cyberphantom/Projects/devtrace/target/release/devtrace-daemon
Restart=on-failure
RestartSec=5
Environment=DEVTRACE_STATE_DIR="$DEVTRACE_STATE_DIR"
Environment=GROQ_API_KEY="$GROQ_API_KEY"
WorkingDirectory=/home/cyberphantom/Projects/devtrace

[Install]
WantedBy=default.target
EOF

# Step 5: Enable and start the service
echo "Starting DevTrace daemon..."
systemctl --user daemon-reload
systemctl --user enable devtrace-daemon.service
systemctl --user start devtrace-daemon.service

# Step 6: Check status
echo "Checking status..."
sleep 2
systemctl --user status devtrace-daemon.service

echo ""
echo "=== DevTrace Installation Complete ==="
echo ""
echo "The daemon is now running in the background."
echo "To view logs: journalctl --user -u devtrace-daemon.service"
echo "To stop: systemctl --user stop devtrace-daemon.service"
echo ""
echo "Setup complete! The daemon monitors system events,"
echo "groups incidents, and waits for AI investigation."
