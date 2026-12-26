#!/usr/bin/env bash
# DevRex's sessions with the real programs: Rex, and the newest Claude Code, Codex and OpenCode, each
# against a model that does what its message says (tests/fakes/model). What the stand-ins of the other
# tests claim of these programs is held to them here, and every ability an agent has in a session is
# used by each of them.
set -euo pipefail
repo=$(cd "$(dirname "$0")/../../.." && pwd); tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
pinned() { sed -n "s/^ARG $1=//p" "$repo/tests/container/vm/Dockerfile"; }
arch=$(dpkg --print-architecture)
curl -fsSL -o "$tmp/rex.deb" "https://dl.superlogical.com/public/pkgs/rex/apt/pool/main/r/rex/rex_$(pinned REX_VERSION)_$arch.deb"
echo "$(pinned "REX_SHA256_$arch")  $tmp/rex.deb" | sha256sum -c --quiet -
dpkg-deb -x "$tmp/rex.deb" "$tmp/rex"
npm install --silent --no-fund --no-audit --prefix "$tmp/agents" --allow-scripts=opencode-ai,@anthropic-ai/claude-code \
  @anthropic-ai/claude-code@latest @openai/codex@latest opencode-ai@latest
export PATH="$tmp/rex/usr/bin:$tmp/agents/node_modules/.bin:$PATH" DEVREX_REAL=1
for agent in claude codex opencode; do echo "$agent $("$agent" --version)"; done
cd "$repo"; go test -count=1 -timeout 40m ./tests/go/devrexd
