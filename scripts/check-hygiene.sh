#!/usr/bin/env bash
# Repo hygiene: nothing in the repository but what belongs to a public, finished project — no debug output,
# no scaffolding, no provisional wording in the docs, no stray files, no personal data.
#   scripts/check-hygiene.sh
# HYGIENE_DENYLIST: personal identifiers, one per line or comma-separated, that must not appear outside LICENSE,
# repository URLs and the address the installer is served from (get.<domain>/devbox/install.sh).
# The list is a CI secret, so that it is never committed; a run that does not have it (a pull
# request from a fork, a contributor's machine) says so and checks everything else.
# HYGIENE_DENYLIST_REQUIRED=1 (release tags) makes its absence a failure.
set -euo pipefail
cd "$(dirname "$0")/.."
[[ $# -eq 0 ]] || { echo "usage: scripts/check-hygiene.sh"; exit 2; }
fail=0
problem() { echo "✗ $*"; fail=1; }
files=$(git ls-files)
# these describe the rules, or (devbox-context and its fixtures) find and list such markers in the owner's repositories
self='^(scripts/check-hygiene\.sh|tests/go/scripts/hygiene_test\.go|crates/devbox-context/src/(gather|render)\.rs|tests/fixtures/context/.*)$'
src=$(echo "$files" | grep -E '\.(go|rs|ts|tsx|js|mjs|sh|py|toml|yml|yaml)$' | grep -vE "$self" || true)

# 1. debug and placeholder code
hits=$(echo "$src" | grep -E '\.rs$' | xargs -r grep -nE '\b(dbg!|todo!|unimplemented!)\(' || true)
[[ -n $hits ]] && problem "Rust debug/placeholder macros:"$'\n'"$hits"
hits=$(echo "$src" | grep -E '\.(ts|tsx)$' | grep -v '^tests/' | xargs -r grep -nE '\b(console\.log|debugger)\b' || true)
[[ -n $hits ]] && problem "TS debug statements:"$'\n'"$hits"
hits=$(echo "$src" | grep -E '\.go$' | grep -v '^tests/' | xargs -r grep -nE '\bfmt\.Print(ln|f)?\(.*(DEBUG|XXX)' || true)
[[ -n $hits ]] && problem "Go debug prints:"$'\n'"$hits"

# 2. stray files and committed build outputs
hits=$(echo "$files" | grep -vE '^tests/fixtures/' | grep -E '(\.orig|\.rej|\.bak|\.swp|~|\.tmp|\.log|\.DS_Store|Thumbs\.db)$|(^|/)(scratch|tmp|spike|notes-wip)/' || true)
[[ -n $hits ]] && problem "stray files:"$'\n'"$hits"
hits=$(echo "$files" | grep -E '(^|/)(node_modules|dist|target|coverage|test-results|playwright-report)/|^bin/' || true)
[[ -n $hits ]] && problem "committed build output:"$'\n'"$hits"

# 3. large files (fixtures minimal, binaries never) and stray executables
while IFS= read -r f; do
  [[ -f $f ]] || continue
  s=$(wc -c <"$f")
  (( s > 1048576 )) && problem "file over 1 MB: $f ($((s/1024)) KB)"
done <<<"$files"
hits=$(git ls-files -s | awk '$1 == "100755" {print $4}' | grep -vE '^(scripts|\.githooks)/' || true)
[[ -n $hits ]] && problem "executable files outside scripts/, .githooks/:"$'\n'"$hits"

# 4. skipped tests must say why
tests=$(echo "$files" | grep -E '^tests/' | grep -vE "$self" || true)
hits=$(echo "$tests" | grep -E '\.rs$' | xargs -r grep -nE '#\[ignore\]' || true)
[[ -n $hits ]] && problem "#[ignore] without a reason — use #[ignore = \"why\"]:"$'\n'"$hits"
hits=$(echo "$tests" | grep -E '\.go$' | xargs -r grep -nE 't\.Skip\(\)' || true)
[[ -n $hits ]] && problem "t.Skip() without a reason:"$'\n'"$hits"
hits=$(echo "$tests" | grep -E '\.(ts|tsx)$' | xargs -r grep -nE '\.(skip|only)\(' || true)
[[ -n $hits ]] && problem "skipped or focused TS tests (.skip/.only):"$'\n'"$hits"

# 5. GitHub Actions are pinned by commit SHA, except the shared CI pipeline (<owner>/standards),
#    which the managed ci.yml follows at main by design
hits=$(echo "$files" | grep -E '^\.github/.*\.ya?ml$' | xargs -r grep -nE '^\s*(- )?uses:' | grep -vE 'uses: +(\./|[^ ]+@[0-9a-f]{40}( |$)|[^ /]+/standards/\.github/workflows/pipeline\.yml@main( |$))' || true)
[[ -n $hits ]] && problem "GitHub Actions not pinned by commit SHA:"$'\n'"$hits"

# 6. scaffolding, provisional wording, personal data, and nothing at the top level that does not belong there
all=$(echo "$files" | grep -vE '\.(png|jpg|jpeg|gif|ico|woff2?|lock)$' | grep -vE "$self" || true)
hits=$(echo "$all" | xargs -r grep -nE 'not implemented yet|\b(TODO|FIXME|XXX|HACK)\b' 2>/dev/null || true)
[[ -n $hits ]] && problem "scaffolding or TODOs:"$'\n'"$hits"
docs=$(echo "$files" | grep -E '^(README\.md|CONTRIBUTING\.md|SECURITY\.md|CLAUDE\.md|docs/.*\.md|.*/README\.md)$' | grep -vE "$self" || true)
hits=$(echo "$docs" | xargs -r grep -nE '\bM[0-9]{1,2}\b|decided in|\(planned\)|\bspike\b|open question|\bTBD\b' 2>/dev/null || true)
[[ -n $hits ]] && problem "provisional wording in docs:"$'\n'"$hits"
hits=$(echo "$docs" | xargs -r grep -nE '^\s*- \[ \]' 2>/dev/null || true)
[[ -n $hits ]] && problem "unchecked boxes in docs:"$'\n'"$hits"
if [[ -n ${HYGIENE_DENYLIST:-} ]]; then
  while IFS= read -r term; do
    term=$(echo "$term" | xargs); [[ -z $term ]] && continue
    hits=$(echo "$all" | grep -vE '^LICENSE$' | xargs -r grep -niF -- "$term" 2>/dev/null | grep -viE "(github\.com|ghcr\.io)/[^ ]*$term|$term[A-Za-z0-9_-]*/(devbox|dotfiles|moi|standards)|get\.[^ /]*$term[^ /]*/(devbox|moi)/install\.sh" || true)
    [[ -n $hits ]] && problem "personal identifier found (term from HYGIENE_DENYLIST):"$'\n'"$(echo "$hits" | cut -d: -f1,2)"
  done < <(echo "$HYGIENE_DENYLIST" | tr ',' '\n')
elif [[ ${HYGIENE_DENYLIST_REQUIRED:-} == 1 ]]; then
  problem "HYGIENE_DENYLIST is not set, and this run needs it (the CI secret)"
else
  echo "HYGIENE_DENYLIST is not set: personal identifiers are not looked for in this run"
fi
# 7. nobody is sent to a file: what devbox prints and its guides name a command or a flag, never
#    a config file to change by hand (ARCHITECTURE.md § Setup, Questions)
said=$(echo "$files" | grep -E '^(crates/.*\.rs|internal/.*\.go|cmd/.*\.go|install\.sh|README\.md|docs/.*\.md)$' | grep -vE "$self|_test\.go$" || true)
to_a_file='\b(edit|change|set|fix|correct|adjust)\b[^.,;:]{0,40} in (the |your )?(file\b|`?/etc/devbox|`?(devbox|gateway|secrets|ntfy)\.toml)|(edit|fix|correct) (the|your|that|this) (file|config)\b|edit (one|it|them) by hand'
hits=$(echo "$said" | xargs -r grep -nEi "$to_a_file" 2>/dev/null | grep -vE ':[0-9]+:\s*(//|#)' || true)
[[ -n $hits ]] && problem "wording that sends a person to a file (name the command or flag that sets it):"$'\n'"$hits"

# 8. development words: the code and the docs describe what is there and why, for any reader, never
#    how it was found (which test round, which finding, which pull request, who said so and where
#    it was seen). One line is let through by `hygiene: allow (<the reason>)` on it.
words=$(echo "$files" | grep -vE '\.(png|jpg|jpeg|gif|ico|woff2?|lock)$|(^|/)pnpm-lock\.yaml$|^go\.sum$' | grep -vE "$self" || true)
dev_words() { # <what it is> <pattern (PCRE)> [<files>]
  local hits
  hits=$(echo "${3:-$words}" | xargs -r grep -nP -- "$2" 2>/dev/null | grep -vE 'hygiene: allow \([^)]+\)' || true)
  [[ -n $hits ]] && problem "development words ($1): say what it does and why, not how it was found:"$'\n'"$hits"
  return 0
}
dev_words "a test round" '\bQA (pass|round|run|finding)|\bof QA\b|(?i)\b(pass|sweep|round) [0-9]+\b'
dev_words "a finding's code" '[(\[]([^()\[\]]*[ ,;:])?([1-9][0-9]?[A-Z]{1,2}(?<![0-9][KMGT]B)|([A-Z])\3)([ ,;:][^()\[\]]*)?[)\]]|\b[1-9][A-Z]{1,2} of\b'
# the same code standing alone before a colon or a comma, or in a list of them ("6K: …", "5AQ and 5AR")
dev_words "a finding's code" '(?<![\w.#/-])[1-9][0-9]?[A-Z]{1,2}(?![\w-])(?<![0-9][KMGT]B)(?=[:,;]| of\b| and [1-9])'
dev_words "who said it" "(?i)\bthe (owner|user)(.s (decision|word|call)| (said|asked|decided|reported))\b|\breported by the (owner|user)\b"
dev_words "where it was seen" "(?i)\b(seen|measured|checked|recorded|found) (on|in|at) (a real|the (owner|user).s)\b|\bon the owner.s (vm|host|server|machine|mac|phone)\b"
dev_words "the owner: \"you\" in a guide, \"the user\" elsewhere" '\b[Tt]he owner\b(?!( key)? of\b| and the repository)'
# a pull request's number, where a # and digits are not a colour
dev_words "a pull request's number" '(?i)\b(pr|pull request) #?[0-9]+\b|(?<![\w&#/])#[0-9]{2,4}\b(?![0-9a-fA-F;])' "$(echo "$words" | grep -vE '\.(css|html|svg|tsx?)$' || true)"

allowed='^(README\.md|CLAUDE\.md|ARCHITECTURE\.md|LICENSE|CONTRIBUTING\.md|SECURITY\.md|cmd|internal|crates|web|docs|tests|scripts|\.github|go\.mod|go\.sum|Cargo\.toml|Cargo\.lock|rust-toolchain\.toml|rustfmt\.toml|clippy\.toml|deny\.toml|\.golangci\.yml|budgets\.toml|\.gitignore|\.gitattributes|\.editorconfig|\.node-version|\.githooks|install\.sh)$'
hits=$(echo "$files" | cut -d/ -f1 | sort -u | grep -vE "$allowed" || true)
[[ -n $hits ]] && problem "unexpected top-level paths:"$'\n'"$hits"

((fail)) && exit 1
echo "ok"
