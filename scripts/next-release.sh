#!/usr/bin/env bash
# The tag of the next automatic release (ARCHITECTURE.md § Automatic updates), printed; nothing when there is none:
#   scripts/next-release.sh [<commit>]        (default HEAD)
# Releases are v<major>.<minor>.<patch>, and the major is the workspace's in Cargo.toml. Once
# v<major>.0.0 is out (tagged by hand, CLAUDE.md §7), every commit on main that changes shipped
# code since the newest release of that major is the next minor, v<major>.<minor + 1>.0. Why
# there is none goes to stderr.
set -euo pipefail
cd "$(dirname "$0")/.."

commit=${1:-HEAD}
# What is built into a release. Tests, docs and CI are not.
shipped=(cmd internal crates web/gateway-ui install.sh go.mod go.sum Cargo.toml Cargo.lock)

major=$(git show "$commit:Cargo.toml" | sed -n '/^\[workspace\.package\]/,/^\[/s/^version = "\([0-9][0-9]*\)\..*/\1/p')
[[ -n $major ]] || { echo "Cargo.toml at $commit has no workspace version" >&2; exit 1; }

# Numbers, not text: v1.10.0 comes after v1.9.0. Pre-releases (v1.0.0-rc.1) are not releases.
last=$(git tag --list "v$major.*" --merged "$commit" | grep -E "^v$major\.[0-9]+\.[0-9]+$" | sort -t. -k2,2n -k3,3n | tail -n 1 || true)
if [[ -z $last ]]; then
  echo "no v$major release before $commit: the first, v$major.0.0, is tagged by hand" >&2
  exit 0
fi
if git diff --quiet "$last" "$commit" -- "${shipped[@]}"; then
  echo "nothing that ships changed since $last" >&2
  exit 0
fi
minor=${last#"v$major."}
echo "v$major.$((${minor%%.*} + 1)).0"
