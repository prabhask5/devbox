#!/usr/bin/env bash
# The boot screen is built from web/gateway-ui and committed as internal/gateway/boot.gen.html,
# which the gateway embeds. Never edit that file by hand.
#   scripts/build-boot.sh           rebuild it
#   scripts/build-boot.sh --check   fail when the committed file (the index, so staged changes
#                                   count) is not what the sources build
set -euo pipefail
cd "$(dirname "$0")/.."
out=internal/gateway/boot.gen.html
pnpm -C web --filter @devbox/gateway-ui run build
cp web/gateway-ui/dist/index.html "$out"
if [[ ${1:-} == --check ]]; then
  stale=$(git diff --name-only -- "$out")
  [[ -z $stale ]] || { echo "$out is stale: run scripts/build-boot.sh and commit the result"; exit 1; }
  echo "ok"
fi
