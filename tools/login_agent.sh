#!/bin/sh
# Starts Dhanboard's server when you log in to your Mac, so its schedule runs: prices and a
# snapshot daily, the statement check monthly from the 20th, and the Google Drive backup.
# As the Python app's scripts/login_agent.sh, for the server built with
#   cargo build --release -p dhanboard-server
# The settings come from .env in this repository (README.md lists them).
#
# Usage: tools/login_agent.sh install | remove | stop | start
set -eu
LABEL=local.dhanboard.server
PLIST="$HOME/Library/LaunchAgents/$LABEL.plist"
REPO="$(cd "$(dirname "$0")/.." && pwd)"
SERVER="$REPO/target/release/dhanboard-server"
LOG="$HOME/Library/Logs/dhanboard.log"

case "${1:-}" in
install)
  if [ "$(uname)" != Darwin ]; then
    echo "This sets up a macOS login agent; on Linux use a systemd user service or Docker." >&2
    exit 1
  fi
  if [ ! -x "$SERVER" ]; then
    echo "Build the server first: cargo build --release -p dhanboard-server" >&2
    exit 1
  fi
  case "$REPO$HOME" in
  *'&'* | *'<'* | *'>'*)
    echo "The folder's path has & < or > in it, which the agent's file cannot hold." >&2
    exit 1 ;;
  esac
  mkdir -p "$HOME/Library/LaunchAgents" "$HOME/Library/Logs"
  # As the Python agent: the schedule and the EPF months on. These win over .env.
  umask 077
  cat > "$PLIST" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>$LABEL</string>
  <key>WorkingDirectory</key><string>$REPO</string>
  <key>ProgramArguments</key>
  <array><string>$SERVER</string></array>
  <key>EnvironmentVariables</key>
  <dict>
    <key>INBOX_SYNC_ENABLED</key><string>1</string>
    <key>EPF_AUTOFILL_ON_STARTUP</key><string>1</string>
  </dict>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><true/>
  <key>StandardOutPath</key><string>$LOG</string>
  <key>StandardErrorPath</key><string>$LOG</string>
</dict>
</plist>
PLIST
  chmod 600 "$PLIST"
  launchctl bootstrap "gui/$(id -u)" "$PLIST"
  echo "Installed. The server runs now and at each login. Log: ~/Library/Logs/dhanboard.log" ;;
remove)
  launchctl bootout "gui/$(id -u)/$LABEL" 2>/dev/null || true
  rm -f "$PLIST"
  echo "Removed." ;;
stop)   # before running a development server on the same port
  launchctl bootout "gui/$(id -u)/$LABEL" && echo "Stopped until the next login, or until: tools/login_agent.sh start" ;;
start)
  launchctl bootstrap "gui/$(id -u)" "$PLIST" && echo "Started." ;;
*)
  echo "Usage: $0 install | remove | stop | start" >&2
  exit 2 ;;
esac
