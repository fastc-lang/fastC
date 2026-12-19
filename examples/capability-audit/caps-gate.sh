#!/bin/sh
# caps-gate.sh BASELINE CURRENT
#
# Compares two caps.json files (from `fastc compile --caps-output`) and
# exits 1 if CURRENT gives any function a capability that BASELINE did
# not. Needs jq. Used in documentation/docs/language/capability-audit.md.
set -eu

gained=$(jq -r -n --slurpfile base "$1" --slurpfile now "$2" '
  ($base[0].functions | map({(.name): .caps}) | add) as $old
  | $now[0].functions[]
  | (.caps - ($old[.name] // [])) as $gained
  | select($gained != [])
  | "  \(.name): +\($gained | join(", +"))"')

if [ -n "$gained" ]; then
  echo "capability surface widened:"
  echo "$gained"
  exit 1
fi
echo "capability surface unchanged or narrower"
