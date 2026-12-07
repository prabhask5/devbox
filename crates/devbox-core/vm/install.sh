#!/usr/bin/env bash
# Provisions the devbox VM. `devbox up` pushes this directory into the VM and runs this script
# as root; running it again changes nothing that is already as it should be.
#
# Next to it: `env` (what to install, written by `devbox up`), `units/`, `code-server/`,
# `agents/`, `rex/`, `root/`, optionally `bin/` (devbox, when it comes from the host instead of a
# release), `github-token` and `ntfy.toml`. `DEVBOX_ROOT` is put in
# front of the one path outside the user's home, for the tests.
set -euo pipefail
bundle=$(cd "$(dirname "$0")" && pwd)
# shellcheck source=/dev/null
. "$bundle/env"   # DEVBOX_USER CODE_PORT AGENTS RELEASE REPO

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
step() { echo "== $*"; }

step "packages"
export DEBIAN_FRONTEND=noninteractive
apt-get update -qq
apt-get install -y -qq git gh curl wget unzip jq ripgrep fd-find tmux htop build-essential pkg-config libssl-dev ca-certificates sudo >/dev/null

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
      command -v npm >/dev/null || apt-get install -y -qq nodejs npm >/dev/null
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
# The commands in ~/.local/bin are found from every shell: only a login shell puts that directory
# on PATH, and `ssh devbox '<command>'`, scripts and agents often run without one. Each is linked
# into /usr/local/bin, unless something that is not one of these links has that name there.
bin=${DEVBOX_ROOT:-}/usr/local/bin
mkdir -p "$bin"
for name in devbox claude codex opencode; do
  [ -e "$home/.local/bin/$name" ] || continue
  if [ -L "$bin/$name" ] || [ ! -e "$bin/$name" ]; then
    case $(readlink "$bin/$name" 2>/dev/null || true) in
      "" | "$home"/*) ln -sfn "$home/.local/bin/$name" "$bin/$name" ;;
    esac
  fi
done
# The developer context once now, so that agents have it before the timer first fires.
as_user systemctl --user start devbox-context.service >/dev/null 2>&1 || true
echo "done"
