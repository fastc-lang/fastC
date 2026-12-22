#!/usr/bin/env bash
# Install the official cvc5 static release for Linux x86_64 (#90), checked
# against the sha256 digest GitHub records for the release asset before it
# is unpacked. Prints the directory holding the `cvc5` binary.
#
# Usage: scripts/install_cvc5.sh DIR [VERSION]   (VERSION default 1.5.0)
# GH_TOKEN, when set, authenticates the GitHub API call (CI rate limits).
set -euo pipefail

dir="${1:?usage: scripts/install_cvc5.sh DIR [VERSION]}"
version="${2:-1.5.0}"
asset="cvc5-Linux-x86_64-static.zip"
api="https://api.github.com/repos/cvc5/cvc5/releases/tags/cvc5-${version}"

auth=()
if [ -n "${GH_TOKEN:-}" ]; then
    auth=(-H "Authorization: Bearer ${GH_TOKEN}")
fi
digest=$(curl -fsSL "${auth[@]}" -H "Accept: application/vnd.github+json" "$api" |
    python3 -I -c '
import json, sys
assets = [a for a in json.load(sys.stdin)["assets"] if a["name"] == sys.argv[1]]
print(assets[0].get("digest") or "" if assets else "")
' "$asset")
case "$digest" in
    sha256:*) ;;
    *)
        echo "install_cvc5.sh: no sha256 digest for ${asset} in cvc5-${version}" >&2
        exit 1
        ;;
esac

mkdir -p "$dir"
curl -fsSL -o "$dir/$asset" \
    "https://github.com/cvc5/cvc5/releases/download/cvc5-${version}/${asset}"
echo "${digest#sha256:}  $dir/$asset" | sha256sum -c - >&2
unzip -q -o "$dir/$asset" -d "$dir"
bin="$dir/cvc5-Linux-x86_64-static/bin"
"$bin/cvc5" --version | head -n 1 >&2
echo "$bin"
