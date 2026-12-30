#!/bin/sh
# Starts Dhanboard's server when you log in, so its schedule runs: prices and a snapshot daily,
# the statement check monthly from the 20th, and the backup. On macOS it is a login agent; on
# Linux a systemd user service. (On Windows, login_task.ps1 does the same.)
#
# In a download, this file sits beside dhanboard-server: the server runs in that folder, with
# the .env there. Its database is found as at any other start (README.md, "Where your data is").
# In the repository, build the server first:
#   cargo build --release -p dhanboard-server
# and the server runs in the repository's folder, with its .env (README.md lists the settings).
#
# Usage: login_agent.sh install | remove | stop | start | where
# The Imports page uses these, which leave the running server alone:
#        login_agent.sh enable | disable | status
set -eu
HERE="$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)"
if [ -x "$HERE/dhanboard-server" ]; then
  DIR="$HERE"
  SERVER="$HERE/dhanboard-server"
else
  DIR="$(CDPATH='' cd -- "$HERE/.." && pwd)"
  SERVER="$DIR/target/release/dhanboard-server"
fi

need_server() {
  if [ ! -x "$SERVER" ]; then
    echo "No server found beside this file or in target/release." >&2
    echo "Build it first: cargo build --release -p dhanboard-server" >&2
    exit 1
  fi
}

if [ "$(uname)" = Darwin ]; then
  LABEL=local.dhanboard.server
  PLIST="$HOME/Library/LaunchAgents/$LABEL.plist"
  LOG="$HOME/Library/Logs/dhanboard.log"

  # macOS keeps programs started at login out of these folders unless they are given access.
  protected() {
    case "$DIR/" in
    "$HOME/Downloads/"* | "$HOME/Desktop/"* | "$HOME/Documents/"*) return 0 ;;
    esac
    return 1
  }

  # The agent's file, which macOS reads at each login.
  write_plist() {
    case "$DIR$HOME" in
    *'&'* | *'<'* | *'>'*)
      echo "The folder's path has & < or > in it, which the agent's file cannot hold." >&2
      exit 1 ;;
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
  }

  case "${1:-}" in
  install)
    need_server
    if protected; then
      echo "Warning: $DIR is in Downloads, Desktop or Documents, where macOS may not let the" >&2
      echo "server start at login. If $LOG says \"Operation not permitted\", run" >&2
      echo "\"$0 remove\", move the folder (for example to ~/dhanboard) and install again." >&2
    fi
    write_plist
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
  enable) # from the next login; what runs now goes on
    need_server
    write_plist ;;
  disable)
    rm -f "$PLIST" ;;
  status) # on, off or other (another folder's server); then "protected" for such a folder
    if [ ! -f "$PLIST" ]; then echo off
    elif grep -qF "<string>$SERVER</string>" "$PLIST"; then echo on
    else echo other; fi
    if protected; then echo protected; fi ;;
  where)  # the server and folder that install would use
    printf 'Label: %s\nServer: %s\nFolder: %s\n' "$LABEL" "$SERVER" "$DIR" ;;
  *)
    echo "Usage: $0 install | remove | stop | start | enable | disable | status | where" >&2
    exit 2 ;;
  esac
  exit 0
fi

# Linux: a systemd user service, started when you log in and stopped when you log out. It runs
# in your own session, so it reaches your desktop keyring and shows notifications.
LABEL=dhanboard.service
UNITS="${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user"
UNIT="$UNITS/$LABEL"

# The service file as install writes it.
unit() {
  case "$DIR" in
  *'%'* | *'$'* | *'"'* | *'\'* | *'
'*)
    echo "The folder's path has % \$ \" \\ or a line break in it, which the service file cannot hold." >&2
    echo "Move the folder (for example to ~/dhanboard) and try again." >&2
    exit 1 ;;
  esac
  cat <<UNIT
[Unit]
Description=Dhanboard server
Documentation=https://github.com/dhirajkkasar/dhanboard

[Service]
WorkingDirectory=$DIR
ExecStart="$SERVER"
# The schedule and the EPF months on. These win over .env.
Environment=INBOX_SYNC_ENABLED=1
Environment=EPF_AUTOFILL_ON_STARTUP=1
Restart=on-failure
RestartSec=10

[Install]
WantedBy=default.target
UNIT
}

systemd_user() {
  if ! systemctl --user show-environment > /dev/null 2>&1; then
    echo "systemd's user services are not available in this session; start the server by hand," >&2
    echo "or sign in to the desktop and try again." >&2
    exit 1
  fi
}

write_unit() {
  file="$(unit)"
  mkdir -p "$UNITS"
  umask 077
  printf '%s\n' "$file" > "$UNIT"
  systemctl --user daemon-reload
}

case "${1:-}" in
unit)   # what install would write
  unit ;;
install)
  need_server
  systemd_user
  write_unit
  systemctl --user enable --now "$LABEL"
  echo "Installed. The server runs now and at each login. Log: journalctl --user -u $LABEL" ;;
remove)
  systemd_user
  systemctl --user disable --now "$LABEL" 2>/dev/null || true
  rm -f "$UNIT"
  systemctl --user daemon-reload
  echo "Removed." ;;
stop)   # before running a development server on the same port
  systemd_user
  systemctl --user stop "$LABEL" && echo "Stopped until the next login, or until: $0 start" ;;
start)
  systemd_user
  systemctl --user start "$LABEL" && echo "Started." ;;
enable) # from the next login; what runs now goes on
  need_server
  systemd_user
  write_unit
  systemctl --user --quiet enable "$LABEL" ;;
disable)
  systemd_user
  systemctl --user --quiet disable "$LABEL" 2>/dev/null || true
  rm -f "$UNIT"
  systemctl --user daemon-reload ;;
status) # on, off or other (another folder's server); unavailable without systemd's user services
  if ! systemctl --user show-environment > /dev/null 2>&1; then echo unavailable
  elif ! systemctl --user --quiet is-enabled "$LABEL" 2>/dev/null; then echo off
  elif grep -qxF "ExecStart=\"$SERVER\"" "$UNIT" 2>/dev/null; then echo on
  else echo other; fi ;;
where)  # the server and folder that install would use
  printf 'Label: %s\nServer: %s\nFolder: %s\n' "$LABEL" "$SERVER" "$DIR" ;;
*)
  echo "Usage: $0 install | remove | stop | start | enable | disable | status | where" >&2
  exit 2 ;;
esac
