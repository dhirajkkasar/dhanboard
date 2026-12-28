#!/bin/sh
# Packs one download: dhanboard-PLATFORM.tar.gz holding a folder `dhanboard` with both programs,
# LICENSE, .env.example, START-HERE.txt and, for macOS, login_agent.sh.
# Run from the repository after `cargo build --release --locked --target TARGET`.
#
# Usage: tools/release/pack.sh <target triple> <platform, e.g. macos-arm64> <output folder>
set -eu
[ $# -eq 3 ] || { echo "Usage: $0 <target> <platform> <output folder>" >&2; exit 2; }
target="$1"
platform="$2"
out="$3"
repo="$(CDPATH='' cd -- "$(dirname -- "$0")/../.." && pwd)"
built="$repo/target/$target/release"
case "$platform" in
macos-*) system=macos ;;
linux-*) system=linux ;;
*) echo "Unknown platform: $platform" >&2; exit 2 ;;
esac

stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
folder="$stage/dhanboard"
mkdir "$folder"
for program in dhanboard-server dhan; do
  [ -x "$built/$program" ] || { echo "Not built: $built/$program" >&2; exit 1; }
  cp "$built/$program" "$folder/"
  chmod 755 "$folder/$program"
done
cp "$repo/LICENSE" "$repo/.env.example" "$folder/"
cp "$repo/tools/release/START-HERE-$system.txt" "$folder/START-HERE.txt"
chmod 644 "$folder/LICENSE" "$folder/.env.example" "$folder/START-HERE.txt"
if [ "$system" = macos ]; then
  cp "$repo/tools/login_agent.sh" "$folder/"
  chmod 755 "$folder/login_agent.sh"
fi

mkdir -p "$out"
archive="$(CDPATH='' cd -- "$out" && pwd)/dhanboard-$platform.tar.gz"
# No ._ files or extended attributes from macOS in the archive.
COPYFILE_DISABLE=1 tar -czf "$archive" -C "$stage" dhanboard
echo "$archive"
