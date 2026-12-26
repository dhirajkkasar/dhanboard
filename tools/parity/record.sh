#!/usr/bin/env bash
# Records what the Python app produces, for the Rust port to match.
#
#   tools/parity/record.sh <financial-tracker git repository or URL>
#
# Clones the given repository afresh at commit 3732ab2, so no local edits, .env
# file, database or private fixture of an existing checkout can take part.
# Runs its test suite (smoke tests excluded: they use private files) with
# tools/parity/python/record_plugin.py loaded, in a scratch environment with a
# scratch database and every scheduled job off, then records how it reads its bundled
# rules and how its tax engine and ITR core answer generated inputs (record_rules.py,
# record_tax_engine.py, record_itr_core.py, record_itr_schedules.py),
# then writes the recordings to
# tools/parity/reference/ and lists them in tools/allowed-fixtures.txt.
# Needs git and uv (https://docs.astral.sh/uv/).
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../.." && pwd)
src=${1:?usage: tools/parity/record.sh <financial-tracker repository path or URL>}
[ -d "$src" ] && src=$(cd "$src" && pwd)

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
git clone --quiet --no-local "$src" "$tmp/py" 2>/dev/null || git clone --quiet "$src" "$tmp/py"
git -C "$tmp/py" checkout --quiet 3732ab2

# Every PDF the suite opens must be one a test generated: the clone may hold none of its own.
found=$(find "$tmp/py" -path "$tmp/py/.git" -prune -o -iname '*.pdf' -print | head -5)
[ -z "$found" ] || { echo "error: commit 3732ab2 holds PDF files; refusing to record"; echo "$found"; exit 2; }

mkdir -p "$tmp/home" "$tmp/raw"
if ! (cd "$tmp/py/backend" && env -i PATH="$PATH" HOME="$tmp/home" LANG=C.UTF-8 \
      UV_CACHE_DIR="${UV_CACHE_DIR:-$HOME/.cache/uv}" SSL_CERT_FILE="${SSL_CERT_FILE:-}" \
      HTTPS_PROXY="${HTTPS_PROXY:-}" HTTP_PROXY="${HTTP_PROXY:-}" NO_PROXY="${NO_PROXY:-}" \
      DATABASE_URL="sqlite:///$tmp/scratch.db" INBOX_SYNC_ENABLED=0 EPF_AUTOFILL_ON_STARTUP=0 \
      DHAN_RECORD_DIR="$tmp/raw" PYTHONPATH="$here/python" \
      sh -c 'uv sync --frozen --all-extras --quiet && uv run --frozen pytest -q -p record_plugin -p no:cacheprovider --no-cov -m "not smoke" && uv run --frozen python -m record_rules "$DHAN_RECORD_DIR/rules.json" && uv run --frozen python -m record_tax_engine "$DHAN_RECORD_DIR/tax_engine.json" && uv run --frozen python -m record_itr_core "$DHAN_RECORD_DIR/itr_core.json" && uv run --frozen python -m record_itr_schedules "$DHAN_RECORD_DIR/itr_schedules.json" && uv run --frozen python -m record_itr_prefill "$DHAN_RECORD_DIR/itr_prefill.json" && uv run --frozen python -m record_itr_draft "$DHAN_RECORD_DIR/itr_draft.json" && uv run --frozen python -m record_itr_files "$DHAN_RECORD_DIR/itr_files.json" && uv run --frozen python -m record_itr_filed "$DHAN_RECORD_DIR/itr_files.json" "$DHAN_RECORD_DIR/itr_filed.json"' \
      >"$tmp/pytest.log" 2>&1); then
  echo "error: the Python test suite failed while recording; last lines:"
  tail -30 "$tmp/pytest.log"
  exit 1
fi

python3 -I "$here/python/finish.py" "$tmp/raw" "$repo"
