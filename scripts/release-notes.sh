#!/usr/bin/env bash
# Prints the CHANGELOG.md section for one version (the release workflow uses it as the release body).
#   scripts/release-notes.sh 0.1.1
set -euo pipefail
v="${1#v}"
[ -n "$v" ] || { echo "usage: release-notes.sh <version>" >&2; exit 2; }
awk -v v="$v" '
  /^## / { if (on) exit; on = ($2 == v) ; next }
  on { print }
' "$(dirname "$0")/../CHANGELOG.md" | sed -e '1{/^$/d;}' -e '${/^$/d;}'
