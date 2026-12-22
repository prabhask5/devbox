#!/usr/bin/env bash
# Puts back each agent named after the user that does not run: `install.sh` runs it, and so does
# `devbox up` when only agents are missing. An agent that runs is left as it is.
#   agents.sh <user> <agent>...
# npm holds back packages' install scripts unless they are allowed by name: each agent gets
# exactly the ones it needs (OpenCode's postinstall), and no other.
set -euo pipefail
user=$1; shift
home=$(getent passwd "$user" | cut -d: -f6)
uid=$(id -u "$user")
[ -n "$home" ] || { echo "there is no user $user in this devbox" >&2; exit 1; }
as_user() {
  sudo -u "$user" -H env "XDG_RUNTIME_DIR=/run/user/$uid" "PATH=$home/.local/bin:/usr/local/bin:/usr/bin:/bin" "$@"
}
runs() { as_user timeout 20 sh -c "$1 --version" >/dev/null 2>&1; }

# What npm leaves when an install stops partway (`@openai/.codex-TQiprg2w`): never a package.
modules=$home/.local/lib/node_modules
[ ! -d "$modules" ] || find "$modules" -mindepth 1 -maxdepth 2 -type d -name '.?*-????????' -prune -exec rm -rf {} +

for agent; do
  runs "$agent" && continue
  case $agent in
    claude) as_user bash -c 'curl -fsSL https://claude.ai/install.sh | bash' >/dev/null ;;
    codex) as_user npm install --global --silent --no-fund --no-audit --prefix "$home/.local" @openai/codex ;;
    opencode) as_user npm install --global --silent --no-fund --no-audit --prefix "$home/.local" --allow-scripts=opencode-ai opencode-ai ;;
    *) echo "unknown agent: $agent" >&2; exit 1 ;;
  esac
  runs "$agent" || { echo "$agent was installed, but \`$agent --version\` does not run" >&2; exit 1; }
done
