#!/bin/sh
# Checks a download as a new user would meet it: unpacked into an empty folder, the demo household
# made with `dhan demo`, the server started from that folder, its health, the web app and the CLI.
#
# Usage: tools/release/smoke.sh <dhanboard-PLATFORM.tar.gz or .zip> [port]
set -eu
[ -f "${1:-}" ] || { echo "Usage: $0 <dhanboard-PLATFORM.tar.gz or .zip> [port]" >&2; exit 2; }
archive="$(CDPATH='' cd -- "$(dirname -- "$1")" && pwd)/$(basename -- "$1")"
port="${2:-8765}"
exe=""
case "$(basename "$archive")" in
dhanboard-macos-*.tar.gz) expected=".env.example
LICENSE
START-HERE.txt
Start Dhanboard.command
dhan
dhanboard-server
login_agent.sh" ;;
dhanboard-linux-*.tar.gz) expected=".env.example
LICENSE
START-HERE.txt
dhan
dhanboard-server
login_agent.sh
start-dhanboard.sh" ;;
dhanboard-windows-*.zip) exe=".exe"; expected=".env.example
LICENSE
START-HERE.txt
Start Dhanboard.cmd
dhan.exe
dhanboard-server.exe
login_task.ps1" ;;
*) echo "Not a Dhanboard download: $archive" >&2; exit 2 ;;
esac

work="$(mktemp -d)"
server=""
finish() {
  if [ -n "$server" ]; then kill "$server" 2>/dev/null || true; wait "$server" 2>/dev/null || true; fi
  rm -rf "$work"
}
trap finish EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

cd "$work"
case "$archive" in
*.zip)
  python=""
  # The first Python that runs: on Windows, python3 can be a stand-in that only opens the Store.
  for candidate in python3 python; do
    if "$candidate" -c "" > /dev/null 2>&1; then python="$candidate"; break; fi
  done
  [ -n "$python" ] || { echo "Python is needed for a .zip" >&2; exit 1; }
  "$python" -I -c 'import sys, zipfile; zipfile.ZipFile(sys.argv[1]).extractall(".")' "$archive" ;;
*) tar -xzf "$archive" ;;
esac
if [ "$(ls -A)" != dhanboard ]; then
  echo "The archive must hold one folder, dhanboard; it holds: $(ls -A | tr '\n' ' ')" >&2
  exit 1
fi
cd dhanboard
found="$(ls -A | LC_ALL=C sort)"
if [ "$found" != "$(printf '%s\n' "$expected" | LC_ALL=C sort)" ]; then
  echo "Unexpected files in the archive:" >&2
  printf '%s\n' "$found" >&2
  exit 1
fi
# A .zip keeps no Unix modes; Windows needs none (this is for trying a Windows zip elsewhere).
[ -z "$exe" ] || chmod u+x "dhanboard-server$exe" "dhan$exe"
for program in "dhanboard-server$exe" "dhan$exe"; do
  [ -x "$program" ] || { echo "$program is not executable" >&2; exit 1; }
done
[ ! -e login_agent.sh ] || [ -x login_agent.sh ] || { echo "login_agent.sh is not executable" >&2; exit 1; }
file "dhanboard-server$exe" "dhan$exe" 2>/dev/null || true

# Another server on the port would answer for this one.
if curl -s -o /dev/null "http://127.0.0.1:$port/"; then
  echo "Port $port is already in use; give another: $0 <archive> <port>" >&2
  exit 1
fi
# Only what this check sets: no token, no mailbox, the scratch database in this folder.
"./dhan$exe" demo demo.db
env DHANBOARD_DB=demo.db PORT="$port" API_TOKEN= INBOX_SYNC_ENABLED=0 ITR_ARCHIVE_DIR= \
  "./dhanboard-server$exe" > server.log 2>&1 &
server=$!
# As a person would type it: localhost, which may resolve to ::1 first.
base="http://localhost:$port"
ready=""
for _ in $(seq 1 60); do
  if ! kill -0 "$server" 2>/dev/null; then break; fi
  if curl -fsS "$base/health" > /dev/null 2>&1; then ready=1; break; fi
  sleep 1
done
if [ -z "$ready" ] || ! kill -0 "$server" 2>/dev/null; then
  echo "The server did not answer /health. Its log:" >&2
  cat server.log >&2
  exit 1
fi
curl -fsS "$base/" | grep -q '<div id="root">' || { echo "/ does not serve the web app" >&2; exit 1; }
assets="$(DHANBOARD_API="$base" "./dhan$exe" list assets)"
[ -n "$assets" ] || { echo "dhan list assets printed nothing for the demo household" >&2; exit 1; }
if [ -e login_agent.sh ]; then
  sh login_agent.sh where | grep -qxF "Server: $(pwd)/dhanboard-server" \
    || { echo "login_agent.sh does not find the server beside it" >&2; exit 1; }
fi
# On Windows itself, the task script finds the server beside it too.
if [ -e login_task.ps1 ] && command -v powershell.exe > /dev/null 2>&1; then
  powershell.exe -NoProfile -NonInteractive -ExecutionPolicy Bypass -File login_task.ps1 where \
    | tr -d '\r' | grep -q '^Server: .*\\dhanboard-server\.exe$' \
    || { echo "login_task.ps1 does not find the server beside it" >&2; exit 1; }
fi
# With no setting, the data goes in the system's usual folder and not here. (On Windows,
# follow-guide-windows.ps1 checks this.)
if [ -z "$exe" ]; then
  kill "$server"
  wait "$server" 2>/dev/null || true
  home="$(pwd)/home"
  mkdir "$home"
  for starter in "Start Dhanboard.command" start-dhanboard.sh; do
    [ ! -e "$starter" ] || [ -x "$starter" ] || { echo "$starter is not executable" >&2; exit 1; }
  done
  env -u DHANBOARD_DB -u DATABASE_URL -u XDG_DATA_HOME HOME="$home" PORT="$port" API_TOKEN= INBOX_SYNC_ENABLED=0 \
    ./dhanboard-server > server.log 2>&1 &
  server=$!
  for _ in $(seq 1 60); do
    curl -fsS "$base/health" > /dev/null 2>&1 && break
    sleep 1
  done
  [ ! -e dhanboard.db ] || { echo "The database was made in the download's folder" >&2; exit 1; }
  # The switch on the Imports page, on a Mac: in this check's own home folder, never yours.
  if [ "$(uname)" = Darwin ]; then
    at_login="$base/api/start-at-login"
    agent="$home/Library/LaunchAgents/local.dhanboard.server.plist"
    curl -fsS "$at_login" | grep -q '"available":true,"on":false' || { echo "Start at login is not offered" >&2; exit 1; }
    curl -fsS -X PUT -H 'content-type: application/json' -d '{"on":true}' "$at_login" | grep -q '"on":true' \
      || { echo "Start at login was not turned on" >&2; exit 1; }
    plutil -lint "$agent" > /dev/null || { echo "The login agent's file is not valid" >&2; exit 1; }
    curl -fsS -X PUT -H 'content-type: application/json' -d '{"on":false}' "$at_login" | grep -q '"on":false' \
      || { echo "Start at login was not turned off" >&2; exit 1; }
    [ ! -e "$agent" ] || { echo "The login agent's file is still there" >&2; exit 1; }
  fi
  [ -n "$(find "$home" -name dhanboard.db)" ] || { echo "No database in the usual folder:" >&2; cat server.log >&2; exit 1; }
fi
echo "OK: $(basename "$archive") unpacks, makes the demo, serves /health and the app, and the CLI reads it."
