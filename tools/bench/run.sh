#!/bin/sh
# Times the Python app and Dhanboard on copies of the same made-up demo database.
# Usage: tools/bench/run.sh /path/to/financial-tracker   (a checkout at 3732ab2 with backend/.venv)
# Prints the totals and writes every step to target/bench-results.json. Uses ports 18001 and 18002.
set -eu
PY_REPO="$(cd "$1" && pwd)"
HERE="$(cd "$(dirname "$0")" && pwd)"
REPO="$(cd "$HERE/../.." && pwd)"
WORK="$(mktemp -d)"
PY_PID=''
RS_PID=''
trap 'kill "$PY_PID" "$RS_PID" 2>/dev/null || true; rm -rf "$WORK"' EXIT

(cd "$REPO" && cargo build --release --locked -q -p dhanboard-server -p dhan)
cp "$REPO/tools/parity/reference/store/demo.sqlite" "$WORK/python.db"
"$REPO/target/release/dhan" demo "$WORK/dhanboard.db" > /dev/null

(cd "$PY_REPO/backend" && DATABASE_URL="sqlite:///$WORK/python.db" INBOX_SYNC_ENABLED=0 \
  EPF_AUTOFILL_ON_STARTUP=0 API_TOKEN='' PYTHONPATH="$HERE:." \
  exec .venv/bin/python -m py_server 18001 > "$WORK/python.log" 2>&1) &
PY_PID=$!
(cd "$WORK" && DHANBOARD_DB="$WORK/dhanboard.db" PORT=18002 RUST_LOG=warn \
  exec "$REPO/target/release/dhanboard-server" > "$WORK/dhanboard.log" 2>&1) &
RS_PID=$!
for port in 18001 18002; do
  until curl -sf "http://127.0.0.1:$port/health" > /dev/null; do sleep 0.2; done
done
python3 -I "$HERE/compare.py" http://127.0.0.1:18001 http://127.0.0.1:18002 \
  "$REPO/target/bench-results.json"
