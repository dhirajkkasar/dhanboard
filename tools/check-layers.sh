#!/usr/bin/env bash
# Fails when a workspace crate depends on a workspace crate it is not allowed
# to use. Inner layers never know about outer ones; only the two programs may
# wire concrete storage and adapters into the services. dhan-testkit may only
# be a dev-dependency. Works with the bash 3.2 that ships with macOS.
set -euo pipefail

command -v jq >/dev/null || { echo "error: jq is required (brew install jq)"; exit 2; }

allowed() {
  case "$1" in
    dhan-domain)      echo "dhan-pytext" ;;
    dhan-pytext)      echo "" ;;
    dhan-rules)       echo "dhan-domain dhan-pytext" ;;
    dhan-engine)      echo "dhan-domain dhan-pytext dhan-rules" ;;
    dhan-itr)         echo "dhan-domain dhan-pytext dhan-rules dhan-engine" ;;
    dhan-ports)       echo "dhan-domain dhan-pytext" ;;
    dhan-pdf)         echo "" ;;
    dhan-importers)   echo "dhan-domain dhan-pytext dhan-rules dhan-pdf" ;;
    dhan-store)       echo "dhan-domain dhan-pytext dhan-ports" ;;
    dhan-services)    echo "dhan-domain dhan-pytext dhan-rules dhan-engine dhan-itr dhan-ports dhan-importers" ;;
    dhan-adapters)    echo "dhan-domain dhan-pytext dhan-ports dhan-pdf" ;;
    dhan-api)         echo "dhan-domain dhan-pytext dhan-ports dhan-services" ;;
    dhan-testkit|dhanboard-server)
      echo "dhan-domain dhan-pytext dhan-rules dhan-engine dhan-itr dhan-ports dhan-pdf dhan-importers dhan-store dhan-services dhan-adapters dhan-api" ;;
    dhan)             echo "dhan-domain dhan-pytext dhan-ports dhan-api dhan-store" ;;
    *) return 1 ;;
  esac
}

meta=$(cargo metadata --format-version 1 --no-deps)
# Workspace members only; a crates.io crate whose name starts with "dhan" is not ours.
members=$(jq -r '.packages[].name' <<<"$meta")
edges=$(jq -r '
  [.packages[].name] as $ws
  | .packages[] | .name as $p
  | .dependencies[] | select(.name as $d | $ws | index($d))
  | [$p, .name, (.kind // "normal")] | @tsv' <<<"$meta")

status=0
for pkg in $members; do
  allowed "$pkg" >/dev/null || { echo "error: $pkg is not listed in tools/check-layers.sh"; status=1; }
done

while IFS=$'\t' read -r pkg dep kind; do
  [ -z "$pkg" ] && continue
  if [ "$dep" = dhan-testkit ] && [ "$kind" != dev ]; then
    echo "error: $pkg uses dhan-testkit outside [dev-dependencies]"; status=1; continue
  fi
  [ "$kind" = dev ] && continue
  deps=$(allowed "$pkg") || continue
  case " $deps " in
    *" $dep "*) ;;
    *) echo "error: $pkg may not depend on $dep"; status=1 ;;
  esac
done <<<"$edges"

[ $status -eq 0 ] && echo "layers ok"
exit $status
