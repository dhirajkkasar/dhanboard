#!/bin/sh
# Starts Dhanboard's server when you log in to your Mac, so its schedule runs: prices and a
# snapshot daily, the statement check monthly from the 20th, and the Google Drive backup.
#
# In a download, this file sits beside dhanboard-server: the server runs in that folder, and its
# settings and database are the .env and dhanboard.db there.
# In the repository, build the server first:
#   cargo build --release -p dhanboard-server
# and the server runs in the repository's folder, with its .env (README.md lists the settings).
#
# Usage: login_agent.sh install | remove | stop | start | where
set -eu
LABEL=local.dhanboard.server
PLIST="$HOME/Library/LaunchAgents/$LABEL.plist"
HERE="$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)"
if [ -x "$HERE/dhanboard-server" ]; then
  DIR="$HERE"
  SERVER="$HERE/dhanboard-server"
else
  DIR="$(CDPATH='' cd -- "$HERE/.." && pwd)"
  SERVER="$DIR/target/release/dhanboard-server"
fi
LOG="$HOME/Library/Logs/dhanboard.log"

case "${1:-}" in
install)
  if [ "$(uname)" != Darwin ]; then
    echo "This sets up a macOS login agent; on Linux use a systemd user service or Docker." >&2
    exit 1
  fi
  if [ ! -x "$SERVER" ]; then
    echo "No server found beside this file or in target/release." >&2
    echo "Build it first: cargo build --release -p dhanboard-server" >&2
    exit 1
  fi
  case "$DIR$HOME" in
  *'&'* | *'<'* | *'>'*)
    echo "The folder's path has & < or > in it, which the agent's file cannot hold." >&2
    exit 1 ;;
  esac
  case "$DIR/" in
  "$HOME/Downloads/"* | "$HOME/Desktop/"* | "$HOME/Documents/"*)
    # macOS keeps programs started at login out of these folders unless they are given access.
    echo "Warning: $DIR is in Downloads, Desktop or Documents, where macOS may not let the" >&2
    echo "server start at login. If $LOG says \"Operation not permitted\", run" >&2
    echo "\"$0 remove\", move the folder (for example to ~/dhanboard) and install again." >&2 ;;
  esac
  mkdir -p "$HOME/Library/LaunchAgents" "$HOME/Library/Logs"
  # The schedule and the EPF months on. These win over .env.
  umask 077
  cat > "$PLIST" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>$LABEL</string>
  <key>WorkingDirectory</key><string>$DIR</string>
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
  launchctl bootout "gui/$(id -u)/$LABEL" && echo "Stopped until the next login, or until: $0 start" ;;
start)
  launchctl bootstrap "gui/$(id -u)" "$PLIST" && echo "Started." ;;
where)  # the server and folder that install would use
  printf 'Label: %s\nServer: %s\nFolder: %s\n' "$LABEL" "$SERVER" "$DIR" ;;
*)
  echo "Usage: $0 install | remove | stop | start | where" >&2
  exit 2 ;;
esac
