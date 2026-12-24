#!/usr/bin/env bash
# The sweep (the qa-web skill devbox ships) with the real browsers: it finds what is wrong with a bad page,
# in Chromium and in WebKit, and nothing on a good one.
set -euo pipefail
repo=$(cd "$(dirname "$0")/../../.." && pwd); agents=$repo/crates/devbox-core/vm/agents
# As devbox puts them in the VM: qa on the PATH, the scripts executable.
bin=$(mktemp -d); printf '#!/bin/sh\nexec python3 "%s" "$@"\n' "$agents/qa" >"$bin/qa"; chmod 755 "$bin/qa"
tmp=$(mktemp -d); export PATH="$bin:$PATH"
cd "$tmp"; trap 'cd "$tmp" && qa clean; rm -rf "$tmp" "$bin"' EXIT
mkdir modules site
npm install --silent --no-fund --no-audit --prefix modules @playwright/cli@latest axe-core@latest
export QA_MODULES=$tmp/modules/node_modules
sudo env "PATH=$PATH" "$QA_MODULES/.bin/playwright" install-deps chromium webkit >/dev/null
"$QA_MODULES/.bin/playwright-cli" install-browser chromium >/dev/null
"$QA_MODULES/.bin/playwright-cli" install-browser webkit >/dev/null
cat >site/bad.html <<'HTML'
<!doctype html><html lang=en><meta name=viewport content="width=device-width"><title>bad</title><body><main><h1>Bad</h1>
<img src=missing.png><div style="width:900px;color:#ddd;background:#eee">wide and pale</div><button></button></main><script>console.error("boom")</script>
HTML
echo '<!doctype html><html lang=en><meta name=viewport content="width=device-width"><title>good</title><body><main><h1>Good</h1></main>' >site/good.html
qa start web --url http://localhost:8931/good.html --needs 50 -- python3 -m http.server 8931 --directory site
sweep() { node "$agents/skills/qa-web/scripts/sweep.mjs" http://localhost:8931 "$@" --out "${LIVE_OUT:-$tmp/out}"; }
for engine in "" --webkit; do
  # shellcheck disable=SC2086 # no argument at all for Chromium
  sweep /good.html $engine
  # shellcheck disable=SC2086
  found=$(sweep /bad.html $engine) && { echo "nothing found on the bad page"; exit 1; }
  echo "$found"
  for fault in 'console: boom' 'image: ' 'request: 404' 'overflow: ' 'button-name' 'color-contrast'; do
    grep -qF "$fault" <<<"$found" || { echo "not found with ${engine:-chromium}: $fault"; exit 1; }
  done
done
