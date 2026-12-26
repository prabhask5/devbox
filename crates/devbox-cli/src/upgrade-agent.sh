#!/usr/bin/env bash
# One agent installed with npm, upgraded without ever leaving it missing (`devbox maintain`):
# the new version is installed into a staging prefix of its own, must run there and answer DevRex, and only then
# takes the old one's place, by renaming; if it does not run in its place, the old one is put
# back. npm's own `install --global` removes the old version first, and an install that stops
# partway leaves no agent at all and a `.<name>-XXXXXXXX` staging directory behind.
#   upgrade-agent.sh <prefix> <package> <program> <allowed scripts or ""> <staging>
# Prints one line: `latest <version>`, `upgraded <from> <to>`, or `kept <from> <to> <why>`.
set -u
prefix=$1 package=$2 program=$3 allow=$4 staging=$5
modules=$prefix/lib/node_modules
leftovers() { [ ! -d "$modules" ] || find "$modules" -mindepth 1 -maxdepth 2 -type d -name '.?*-????????' -prune -exec rm -rf {} + 2>/dev/null; }
version() { sed -n 's/^ *"version" *: *"\([^"]*\)".*/\1/p' "$1/package.json" 2>/dev/null | head -n 1; }
kept() { leftovers; rm -rf "$staging" "$prefix/.upgrade-error"; echo "kept ${installed:-none} $latest $*"; exit 0; }

leftovers
installed=$(version "$modules/$package")
latest=$(npm view "$package" version 2>"$prefix/.upgrade-error" | tail -n 1)
if [ -z "$latest" ]; then
  latest="?"
  kept "npm: $(tail -n 1 "$prefix/.upgrade-error" 2>/dev/null)"
fi
rm -f "$prefix/.upgrade-error"
[ "$latest" != "$installed" ] || { echo "latest $installed"; exit 0; }

rm -rf "$staging"
mkdir -p "$staging"
set -- install --global --silent --no-fund --no-audit --prefix "$staging"
[ -z "$allow" ] || set -- "$@" "--allow-scripts=$allow"
if ! npm "$@" "$package@$latest" >"$staging.log" 2>&1; then
  why=$(grep -v '^ *$' "$staging.log" | tail -n 1); rm -f "$staging.log"
  kept "npm: $why"
fi
rm -f "$staging.log"
"$staging/bin/$program" --version >/dev/null 2>&1 || kept "the new one does not run"
# DevRex follows each agent through what it answers, so a version that answers otherwise waits.
devrexd=$HOME/.local/lib/devbox/devrexd/devrexd
[ ! -x "$devrexd" ] || why=$("$devrexd" check "$program" "$staging/bin/$program" 2>&1) || kept "DevRex cannot use the new one yet: $(printf '%s\n' "$why" | tail -n 1)"

# The switch: the old one aside, the new one in its place, the link to its program as npm made
# it (relative, so the same in both prefixes).
old=$staging.old
rm -rf "$old"
mkdir -p "$old" "$(dirname "$modules/$package")" "$prefix/bin"
link=$(readlink "$prefix/bin/$program" 2>/dev/null)
[ ! -e "$modules/$package" ] || mv "$modules/$package" "$old/package"
mv "$staging/lib/node_modules/$package" "$modules/$package"
ln -sfn "$(readlink "$staging/bin/$program")" "$prefix/bin/$program"
if "$prefix/bin/$program" --version >/dev/null 2>&1; then
  rm -rf "$old" "$staging"
  leftovers
  echo "upgraded ${installed:-none} $latest"
  exit 0
fi
rm -rf "${modules:?}/$package"
[ ! -e "$old/package" ] || mv "$old/package" "$modules/$package"
[ -z "$link" ] || ln -sfn "$link" "$prefix/bin/$program"
rm -rf "$old"
kept "the new one does not run in its place"
