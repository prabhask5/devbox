#!/usr/bin/env bash
# The tag of the next automatic release (ARCHITECTURE.md § Automatic updates), printed; nothing when there is none:
#   scripts/next-release.sh [<commit>]        (default HEAD)
# Releases are v2.<n>.0. Once v2.0.0 is out (tagged by hand, CLAUDE.md §7), every commit on main
# that changes shipped code since the newest of them is the next, with the next number. Why there
# is none goes to stderr.
set -euo pipefail
cd "$(dirname "$0")/.."

commit=${1:-HEAD}
# What is built into a release. Tests, docs and CI are not.
shipped=(cmd internal crates web/gateway-ui install.sh go.mod go.sum Cargo.toml Cargo.lock)

last=$(git tag --list 'v2.*' --merged "$commit" | grep -E '^v2\.[0-9]+\.0$' | sort -t. -k2,2n | tail -n 1 || true)
if [[ -z $last ]]; then
  echo "no v2.<n>.0 release before $commit: the first, v2.0.0, is tagged by hand" >&2
  exit 0
fi
if git diff --quiet "$last" "$commit" -- "${shipped[@]}"; then
  echo "nothing that ships changed since $last" >&2
  exit 0
fi
n=${last#v2.}
echo "v2.$((${n%.0} + 1)).0"
