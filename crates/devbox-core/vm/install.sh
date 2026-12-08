#!/usr/bin/env bash
# Provisions the devbox VM. `devbox up` pushes this directory into the VM and runs this script
# as root; running it again changes nothing that is already as it should be.
#
# Next to it: `env` (what to install, written by `devbox up`), `units/`, `code-server/`,
# `agents/`, `mac/`, `rex/`, `root/`, optionally `bin/` (devbox, when it comes from the host instead of a
# release), `github-token` and `ntfy.toml`. `DEVBOX_ROOT` is put in
# front of the paths outside the user's home, for the tests.
set -euo pipefail
bundle=$(cd "$(dirname "$0")" && pwd)
# shellcheck source=/dev/null
. "$bundle/env"   # DEVBOX_USER CODE_PORT AGENTS RELEASE REPO
cd /   # a directory the user can be in, too

home=$(getent passwd "$DEVBOX_USER" | cut -d: -f6)
uid=$(id -u "$DEVBOX_USER")
[ -n "$home" ] || { echo "there is no user $DEVBOX_USER in this VM" >&2; exit 1; }
as_user() {
  sudo -u "$DEVBOX_USER" -H env "XDG_RUNTIME_DIR=/run/user/$uid" "PATH=$home/.local/bin:/usr/local/bin:/usr/bin:/bin" "$@"
}
# The bundle is root's alone (it holds secrets), so the user cannot read it: its files are
# read by root and written by the user. give -m <mode> <file...> <target file or directory>
give() {
  local mode=$2 target file dest; shift 2
  target=${@: -1}
  for file in "${@:1:$#-1}"; do
    dest=$target
    [ ! -d "$target" ] || dest=${target%/}/$(basename "$file")
    # Written next to its place, the user's alone until it has its mode, then moved there: a
    # program that is running can be replaced, and nothing ever sees half a file.
    as_user sh -c 'umask 077 && cat >"$1.new"' sh "$dest" <"$file"
    chmod "$mode" "$dest.new"
    as_user mv -f "$dest.new" "$dest"
  done
}
# Links a command of ~/.local/bin into /usr/local/bin, so that it is found from every shell: only a
# login shell has ~/.local/bin on its PATH, and `ssh devbox '<command>'`, scripts and agents often
# run without one. A name the system has, or somebody else put there, is left alone.
pin() { # pin <name>
  local link=${DEVBOX_ROOT:-}/usr/local/bin/$1
  [ -x "$home/.local/bin/$1" ] && [ ! -e "${DEVBOX_ROOT:-}/usr/bin/$1" ] || return 0
  if [ -L "$link" ]; then
    case $(readlink "$link") in "$home"/*) ;; *) return 0 ;; esac
  elif [ -e "$link" ]; then
    return 0
  fi
  mkdir -p "${link%/*}"
  ln -sfn "$home/.local/bin/$1" "$link"
}
step() { echo "== $*"; }

step "packages"
export DEBIAN_FRONTEND=noninteractive
# gh from GitHub's own repository, which `apt-get upgrade` (devbox maintain) keeps current: the
# distribution's is years behind GitHub's API. Without it, the distribution's does.
keyring=/etc/apt/keyrings/githubcli-archive-keyring.gpg
gh_list=${DEVBOX_ROOT:-}/etc/apt/sources.list.d/github-cli.list
# One the owner added stays the only one: apt refuses the same repository with two keys.
if ! grep -rqsF cli.github.com "${DEVBOX_ROOT:-}/etc/apt/sources.list" "${DEVBOX_ROOT:-}/etc/apt/sources.list.d"; then
  mkdir -p "${DEVBOX_ROOT:-}/etc/apt/keyrings" "${DEVBOX_ROOT:-}/etc/apt/sources.list.d"
  if curl -fsSL https://cli.github.com/packages/githubcli-archive-keyring.gpg -o "${DEVBOX_ROOT:-}$keyring"; then
    chmod 644 "${DEVBOX_ROOT:-}$keyring"
    echo "deb [arch=$(dpkg --print-architecture) signed-by=$keyring] https://cli.github.com/packages stable main" >"$gh_list"
  else
    rm -f "${DEVBOX_ROOT:-}$keyring"
    echo "GitHub's package repository cannot be reached: gh comes from the distribution"
  fi
fi
apt-get update -qq
# shellcheck disable=SC2046 # a list of package names
apt-get install -y -qq $(sed 's/#.*//' "$bundle/packages.txt") >/dev/null
# Debian renames these two; people and agents type the names their authors gave them.
as_user mkdir -p "$home/.local/bin"
for pair in fd:fdfind bat:batcat; do
  [ -e "$home/.local/bin/${pair%:*}" ] || as_user ln -sfn "/usr/bin/${pair#*:}" "$home/.local/bin/${pair%:*}"
  pin "${pair%:*}"
done
# Node for the agents that come from npm and for the browsers' libraries. One that is there is kept.
command -v npm >/dev/null || apt-get install -y -qq nodejs npm >/dev/null

step "swap"
# Room for a test run that needs more memory than the VM has: without it the kernel ends a program,
# and an agent may be the one. Swap that is there, of any kind, is kept; a disk without room for it, or
# a file system that cannot hold a swap file, goes without.
swap=${DEVBOX_ROOT:-}/swapfile
if [ -z "$(swapon --show --noheadings)" ] && [ ! -e "$swap" ]; then
  free=$(df --output=avail -k "${DEVBOX_ROOT:-/}" | tail -n 1)
  if [ "$free" -gt $((12 * 1024 * 1024)) ] && fallocate -l 4G "$swap" && chmod 600 "$swap" && mkswap "$swap" >/dev/null && swapon "$swap"; then
    echo '/swapfile none swap sw 0 0' >>"${DEVBOX_ROOT:-}/etc/fstab"
    # Only when memory is short, not to make room for more cache.
    mkdir -p "${DEVBOX_ROOT:-}/etc/sysctl.d"
    echo 'vm.swappiness = 10' >"${DEVBOX_ROOT:-}/etc/sysctl.d/60-devbox.conf"
    sysctl -q -w vm.swappiness=10 || true
  else
    rm -f "$swap"
    echo "no swap file could be made: the VM has its memory only"
  fi
fi

step "docker"
# A Docker that is there, from wherever, is kept.
docker=
for dir in /usr/bin /usr/local/bin /snap/bin; do
  [ ! -x "${DEVBOX_ROOT:-}$dir/docker" ] || docker=$dir/docker
done
[ -n "$docker" ] || apt-get install -y -qq docker.io docker-compose-v2 docker-buildx >/dev/null
getent group docker >/dev/null || groupadd --system docker
# Without sudo for every command. Terminals that are open get it when the VM next boots.
usermod -aG docker "$DEVBOX_USER"
# The same for an Android emulator, where the host lets the VM use its CPU for virtual machines.
! getent group kvm >/dev/null || usermod -aG kvm "$DEVBOX_USER"

step "browsers for agents"
# Eyes: playwright-cli opens a page, works it and takes pictures of it, in Chromium or WebKit. It
# and its browsers belong together, so they have a directory of their own, where `devbox maintain`
# (npm update) does not move one without the other. The libraries from the system also serve each
# repository's own `playwright install`, which then needs no root. Not worth stopping for:
# `devbox doctor` says when it is missing.
browser=$home/.local/lib/devbox/browser
browsers() {
  npx --yes playwright@latest install-deps chromium webkit firefox >/dev/null &&
    as_user mkdir -p "$browser" &&
    as_user npm install --silent --no-fund --no-audit --prefix "$browser" @playwright/cli@latest axe-core@latest >/dev/null &&
    as_user "$browser/node_modules/.bin/playwright-cli" install-browser chromium >/dev/null &&
    as_user "$browser/node_modules/.bin/playwright-cli" install-browser webkit >/dev/null &&
    as_user "$browser/node_modules/.bin/playwright-cli" install --skills=claude --global >/dev/null &&
    as_user "$browser/node_modules/.bin/playwright-cli" install --skills=agents --global >/dev/null
}
if browsers; then
  # Left to itself it looks for Google Chrome, which is not here.
  as_user tee "$home/.local/bin/playwright-cli" >/dev/null <<'CLI'
#!/bin/sh
PLAYWRIGHT_MCP_BROWSER=${PLAYWRIGHT_MCP_BROWSER:-chromium}
export PLAYWRIGHT_MCP_BROWSER
exec "$HOME/.local/lib/devbox/browser/node_modules/.bin/playwright-cli" "$@"
CLI
  chmod 755 "$home/.local/bin/playwright-cli"
  pin playwright-cli
else
  echo "the browsers could not be installed"
fi

step "code-server"
command -v code-server >/dev/null || curl -fsSL https://code-server.dev/install.sh | sh >/dev/null
as_user mkdir -p "$home/.config/code-server" "$home/.local/share/code-server/User"
config=$home/.config/code-server/config.yaml
# The password is made once and kept: the gateway is what guards the door, this is the lock behind it.
password=$(sed -n 's/^password: //p' "$config" 2>/dev/null || true)
[ -n "$password" ] || password=$(head -c 24 /dev/urandom | base64 | tr -d '/+=')
as_user tee "$config" >/dev/null <<CONFIG
bind-addr: 0.0.0.0:$CODE_PORT
auth: password
password: $password
cert: false
CONFIG
chmod 600 "$config"
for file in settings.json keybindings.json; do
  target=$home/.local/share/code-server/User/$file
  [ -e "$target" ] || [ ! -f "$bundle/code-server/$file" ] || give -m 644 "$bundle/code-server/$file" "$target"
done
systemctl enable --now "code-server@$DEVBOX_USER" >/dev/null 2>&1
systemctl restart "code-server@$DEVBOX_USER"

step "agents: ${AGENTS:-none}"
for agent in $AGENTS; do
  case $agent in
    claude)
      as_user sh -c 'command -v claude >/dev/null' || as_user bash -c 'curl -fsSL https://claude.ai/install.sh | bash' >/dev/null ;;
    codex | opencode)
      package=@openai/codex; [ "$agent" = opencode ] && package=opencode-ai
      as_user sh -c "command -v $agent >/dev/null" || as_user npm install --global --silent --prefix "$home/.local" "$package" ;;
    *) echo "unknown agent: $agent" >&2; exit 1 ;;
  esac
done

step "devbox $RELEASE"
releases=$home/.local/lib/devbox/releases
as_user mkdir -p "$releases/$RELEASE" "$home/.local/bin" "$home/.config/devbox" "$home/.local/state/devbox" "$home/code"
if [ -d "$bundle/bin" ]; then
  give -m 755 "$bundle/bin/devbox" "$releases/$RELEASE/"
elif [ ! -x "$releases/$RELEASE/devbox" ]; then
  arch=$(dpkg --print-architecture)
  url=https://github.com/$REPO/releases/download/$RELEASE/devbox-vm-linux-$arch.tar.gz
  tmp=$(mktemp -d)
  curl -fsSL "$url" -o "$tmp/vm.tar.gz"
  curl -fsSL "$url.sha256" -o "$tmp/vm.tar.gz.sha256"
  (cd "$tmp" && echo "$(cut -d' ' -f1 vm.tar.gz.sha256)  vm.tar.gz" | sha256sum --check --quiet)
  # Root downloaded it into a directory of its own; the user unpacks what root hands over.
  as_user tar -xzf - -C "$releases/$RELEASE" devbox <"$tmp/vm.tar.gz"
  rm -rf "$tmp"
fi
as_user ln -sfn "releases/$RELEASE" "$home/.local/lib/devbox/current"
as_user ln -sf "$home/.local/lib/devbox/current/devbox" "$home/.local/bin/devbox"

step "mac"
# A Mac the owner connects, for the iOS Simulator: the command here, and the program for the Mac.
give -m 755 "$bundle/mac/mac" "$home/.local/bin/mac"
pin mac
give -m 644 "$bundle/mac/bridge" "$home/.local/lib/devbox/mac-bridge"

step "agent instructions"
give -m 644 "$bundle/agents/AGENTS.md" "$home/.config/devbox/AGENTS.md"
as_user mkdir -p "$home/.claude" "$home/.codex" "$home/.config/opencode"
[ -e "$home/.claude/CLAUDE.md" ] || as_user sh -c "printf '@~/.config/devbox/AGENTS.md\n' > '$home/.claude/CLAUDE.md'"
for link in "$home/.codex/AGENTS.md" "$home/.config/opencode/AGENTS.md"; do
  [ -e "$link" ] || as_user ln -s "$home/.config/devbox/AGENTS.md" "$link"
done

step "clock"
# After a restore the VM's clock is behind; devbox sets it, and may do exactly that as root:
# one program that takes a time in seconds and nothing else. (sudo allows a program, not a
# pattern of arguments: newer versions refuse wildcards there.)
set_clock=/usr/local/sbin/devbox-set-clock
mkdir -p "${DEVBOX_ROOT:-}/usr/local/sbin"
cat >"${DEVBOX_ROOT:-}$set_clock" <<'CLOCK'
#!/bin/sh
# Sets the clock to the given Unix time, for devbox after the VM is restored.
case "${1:-}" in '' | *[!0-9]*) echo "usage: devbox-set-clock <unix seconds>" >&2; exit 2 ;; esac
date -s "@$1" >/dev/null || exit 1
systemctl restart systemd-timesyncd 2>/dev/null || true
CLOCK
chmod 755 "${DEVBOX_ROOT:-}$set_clock"
# devbox maintain's upgrades, through one program that does a few fixed things.
install -m 755 "$bundle/root/devbox-root" "${DEVBOX_ROOT:-}/usr/local/sbin/devbox-root"
sudoers=${DEVBOX_ROOT:-}/etc/sudoers.d/devbox
rm -f "$sudoers"
cat >"$sudoers" <<SUDO
$DEVBOX_USER ALL=(root) NOPASSWD: $set_clock, /usr/local/sbin/devbox-root
SUDO
chmod 440 "$sudoers"

step "upgrades"
# devbox maintain is what upgrades the VM, just before it sleeps; the system's own timers would
# upgrade under running work. Those that were on are written down, for devbox down.
state=${DEVBOX_ROOT:-}/var/lib/devbox
mkdir -p "$state"
if [ ! -e "$state/apt-timers" ]; then
  : >"$state/apt-timers.new"
  for timer in apt-daily.timer apt-daily-upgrade.timer; do
    ! systemctl is-enabled --quiet "$timer" 2>/dev/null || echo "$timer" >>"$state/apt-timers.new"
  done
  mv "$state/apt-timers.new" "$state/apt-timers"
fi
systemctl disable --now apt-daily.timer apt-daily-upgrade.timer >/dev/null 2>&1 || true

if [ -f "$bundle/github-token" ]; then
  step "GitHub"
  as_user gh auth login --with-token <"$bundle/github-token"
  as_user gh auth setup-git
  rm -f "$bundle/github-token"
  # A VM without an SSH key of its own reaches git@github.com: addresses with gh's sign-in.
  if ! ls "$home"/.ssh/id_* >/dev/null 2>&1; then
    for address in git@github.com: ssh://git@github.com/; do
      as_user git config --global --get-all url.https://github.com/.insteadOf | grep -qxF "$address" ||
        as_user git config --global --add url.https://github.com/.insteadOf "$address"
    done
  fi
  # Commits need an author. The owner's own (their dotfiles', say) wins; else GitHub's, with the
  # address GitHub gives for this, which is nobody's mailbox.
  if ! as_user git config user.email >/dev/null; then
    email=$(as_user gh api user --jq '"\(.id)+\(.login)@users.noreply.github.com"' || true)
    name=$(as_user gh api user --jq '.name // .login' || true)
    if [ -n "$email" ] && [ -n "$name" ]; then
      as_user git config --global user.email "$email"
      as_user git config user.name >/dev/null || as_user git config --global user.name "$name"
    fi
  fi
fi

step "devbox v1"
# What devbox v1 ran in this VM goes, kept in ~/.local/state/devbox/v1 for whoever wants it back:
# the hub and its update timer are stopped; its tmux server is only kept from starting again, so
# agents still running in it are not ended; the hooks that called the hub come out of the
# agents' settings, which keep everything else; and its opencode plugin is moved away.
v1=$home/.local/state/devbox/v1
user_units=$home/.config/systemd/user
for unit in devbox-hub.service devbox-update.timer devbox-update.service devbox-tmux.service; do
  [ -f "$user_units/$unit" ] || continue
  as_user mkdir -p "$v1"
  if [ "$unit" = devbox-tmux.service ]; then
    as_user systemctl --user disable "$unit" >/dev/null 2>&1 || true
  else
    as_user systemctl --user disable --now "$unit" >/dev/null 2>&1 || true
  fi
  as_user mv -f "$user_units/$unit" "$v1/$unit"
  echo "v1: $unit is off, kept in $v1"
done
# Each event's entries lose the hub's hooks; an entry left with none, and an event left with
# none, go too.
without_hub='if (.hooks | type) == "object" then .hooks |= (with_entries(.value |= (map(if (.hooks | type) == "array" then .hooks |= map(select((.command // "") | contains("devbox-hub event") | not)) else . end) | map(select((.hooks | type) != "array" or (.hooks | length) > 0)))) | with_entries(select(.value | length > 0))) | if .hooks == {} then del(.hooks) else . end else . end'
for settings in .claude/settings.json .codex/hooks.json; do
  file=$home/$settings
  grep -q 'devbox-hub event' "$file" 2>/dev/null || continue
  as_user mkdir -p "$v1"
  backup=$v1/$(printf '%s' "${settings#.}" | tr / -)
  [ -e "$backup" ] || as_user cp "$file" "$backup"
  as_user sh -c 'jq "$1" "$2" > "$2.new" && mv -f "$2.new" "$2"' sh "$without_hub" "$file"
  echo "v1: the hub's hooks are out of ~/$settings (it was kept as $backup)"
done
plugin=$home/.config/opencode/plugins/devbox.js
if grep -q 'devbox-hub' "$plugin" 2>/dev/null; then
  as_user mkdir -p "$v1"
  as_user mv -f "$plugin" "$v1/opencode-devbox.js"
  echo "v1: the hub's opencode plugin is kept in $v1"
fi

step "services"
loginctl enable-linger "$DEVBOX_USER"
for _ in 1 2 3 4 5 6 7 8 9 10; do
  as_user systemctl --user show-environment >/dev/null 2>&1 && break
  sleep 1
done
as_user mkdir -p "$home/.config/systemd/user"
give -m 644 "$bundle"/units/* "$home/.config/systemd/user/"
as_user systemctl --user daemon-reload

step "rex"
# Rex from its own package repository, so `apt-get upgrade` (devbox maintain) updates it; then the
# owner's personal server, which keeps their sessions and starts at boot.
command -v rex >/dev/null || curl -fsSL https://pkgs.superlogical.com/rex/install.sh | sh >/dev/null
as_user rex server install >/dev/null
as_user mkdir -p "$home/.config/rex"
give -m 644 "$bundle/rex/devbox.lua" "$home/.config/rex/devbox.lua"
grep -qxF 'require("devbox")' "$home/.config/rex/init.lua" 2>/dev/null ||
  as_user sh -c "printf '%s\n' 'require(\"devbox\")' >> '$home/.config/rex/init.lua'"
as_user rex config reload >/dev/null 2>&1 || true

as_user systemctl --user enable --now devbox-context.timer >/dev/null 2>&1
if [ -f "$bundle/ntfy.toml" ]; then
  give -m 600 "$bundle/ntfy.toml" "$home/.config/devbox/ntfy.toml"
  rm -f "$bundle/ntfy.toml"
fi
as_user systemctl --user enable devbox-alerts.service >/dev/null 2>&1
as_user systemctl --user restart devbox-alerts.service >/dev/null 2>&1 || true
# devbox and the agents in ~/.local/bin are found from every shell too (`pin`, above).
for name in devbox claude codex opencode; do
  pin "$name"
done
# Every Claude Code session connects to Remote Control, so the Claude app and claude.ai/code reach
# it with nothing to start first. A choice of the owner's in the file (true or false) is kept, and so
# is a file that is not JSON.
claude_settings=$home/.claude/settings.json
as_user mkdir -p "$home/.claude"
[ -s "$claude_settings" ] || as_user sh -c 'printf "{}\n" > "$1"' sh "$claude_settings"
if jq -e 'type == "object" and (has("remoteControlAtStartup") | not)' "$claude_settings" >/dev/null 2>&1; then
  as_user sh -c 'jq ".remoteControlAtStartup = true" "$1" > "$1.new" && mv -f "$1.new" "$1"' sh "$claude_settings"
fi
# A new interactive shell that would start in the home folder starts in ~/code, where the editor
# opens: Rex's terminals and `ssh devbox`. A command run over SSH, and a shell opened elsewhere, are
# left where they are.
start='case $- in *i*) [ "$PWD" = "$HOME" ] && [ -d "$HOME/code" ] && cd "$HOME/code" ;; esac # devbox: start in ~/code'
grep -qF '# devbox: start in ~/code' "$home/.bashrc" 2>/dev/null \
  || as_user sh -c 'printf "%s\n" "$1" >> "$2"' sh "$start" "$home/.bashrc"
# The developer context once now, so that agents have it before the timer first fires.
as_user systemctl --user start devbox-context.service >/dev/null 2>&1 || true
echo "done"
