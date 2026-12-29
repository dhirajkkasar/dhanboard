#!/bin/sh
# Packs one download: a folder `dhanboard` with both programs, LICENSE, .env.example,
# START-HERE.txt, a file to double-click that starts the app, and what starts the server at login (login_agent.sh on macOS and Linux,
# login_task.ps1 on Windows); as dhanboard-PLATFORM.tar.gz, or .zip for Windows. Run from the repository after `cargo build --release --locked --target TARGET`.
#
# Usage: tools/release/pack.sh <target triple> <platform, e.g. macos-arm64> <output folder>
set -eu
[ $# -eq 3 ] || { echo "Usage: $0 <target> <platform> <output folder>" >&2; exit 2; }
target="$1"
platform="$2"
out="$3"
repo="$(CDPATH='' cd -- "$(dirname -- "$0")/../.." && pwd)"
built="$repo/target/$target/release"
exe=""
case "$platform" in
macos-*) system=macos ;;
linux-*) system=linux ;;
windows-*) system=windows; exe=".exe" ;;
*) echo "Unknown platform: $platform" >&2; exit 2 ;;
esac

stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
folder="$stage/dhanboard"
mkdir "$folder"
for program in dhanboard-server dhan; do
  [ -x "$built/$program$exe" ] || { echo "Not built: $built/$program$exe" >&2; exit 1; }
  cp "$built/$program$exe" "$folder/"
  chmod 755 "$folder/$program$exe"
done
cp "$repo/LICENSE" "$repo/.env.example" "$folder/"
cp "$repo/tools/release/START-HERE-$system.txt" "$folder/START-HERE.txt"
chmod 644 "$folder/LICENSE" "$folder/.env.example" "$folder/START-HERE.txt"
case "$system" in
macos) start="Start Dhanboard.command" ;;
linux) start="start-dhanboard.sh" ;;
windows) start="Start Dhanboard.cmd" ;;
esac
cp "$repo/tools/release/start/$start" "$folder/"
chmod 755 "$folder/$start"
if [ "$system" = windows ]; then
  cp "$repo/tools/login_task.ps1" "$folder/"
  chmod 644 "$folder/login_task.ps1"
else
  cp "$repo/tools/login_agent.sh" "$folder/"
  chmod 755 "$folder/login_agent.sh"
fi

mkdir -p "$out"
out="$(CDPATH='' cd -- "$out" && pwd)"
if [ "$system" = windows ]; then
  # Python's zipfile, which every build machine has: Windows opens a .zip by itself.
  archive="$out/dhanboard-$platform.zip"
  python=""
  # The first Python that runs: on Windows, python3 can be a stand-in that only opens the Store.
  for candidate in python3 python; do
    if "$candidate" -c "" > /dev/null 2>&1; then python="$candidate"; break; fi
  done
  [ -n "$python" ] || { echo "Python is needed for a .zip" >&2; exit 1; }
  (cd "$stage" && "$python" -I -c '
import os, sys, zipfile
with zipfile.ZipFile(sys.argv[1], "w", zipfile.ZIP_DEFLATED) as z:
    for root, dirs, files in os.walk("dhanboard"):
        dirs.sort()
        for name in sorted(files):
            z.write(os.path.join(root, name))
' "$archive")
else
  archive="$out/dhanboard-$platform.tar.gz"
  # No ._ files or extended attributes from macOS in the archive.
  COPYFILE_DISABLE=1 tar -czf "$archive" -C "$stage" dhanboard
fi
echo "$archive"
