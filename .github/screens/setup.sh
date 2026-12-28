# A demo server whose backups go to a folder, with one backup made and one that failed.
set -eu
t="$RUNNER_TEMP/s"
cp "$t/demo.db" "$t/backed.db"
mkdir -p "$t/backups"
(DHANBOARD_DB="$t/backed.db" PORT=8012 API_TOKEN= INBOX_SYNC_ENABLED=0 BACKUP_DIR="$t/backups" target/release/dhanboard-server > "$t/backed.log" 2>&1 &)
for _ in $(seq 1 30); do curl -fsS -o /dev/null http://127.0.0.1:8012/health && break; sleep 1; done
DHANBOARD_API=http://127.0.0.1:8012 target/release/dhan backup
ls -la "$t/backups"
