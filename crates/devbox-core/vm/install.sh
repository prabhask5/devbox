#!/usr/bin/env bash
# Provisions the devbox VM. `devbox up` pushes this directory into the VM and runs this script
# as root; running it again changes nothing that is already as it should be.
#
# Next to it: `env` (what to install, written by `devbox up`), `units/`, `code-server/`,
# `agents/`, `mac/`, `root/`, optionally `bin/` (devbox, when it comes from the host instead of a
# release), and `github-token`. `DEVBOX_ROOT` is put in
# front of the paths outside the user's home, for the tests.
set -euo pipefail
bundle=$(cd "$(dirname "$0")" && pwd)
# shellcheck source=/dev/null
. "$bundle/env"   # DEVBOX_USER CODE_PORT AGENTS RELEASE REPO [CLEANUP]
cd /   # a directory the user can be in, too

home=$(getent passwd "$DEVBOX_USER" | cut -d: -f6)
uid=$(id -u "$DEVBOX_USER")
[ -n "$home" ] || { echo "there is no user $DEVBOX_USER in this devbox" >&2; exit 1; }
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
# login shell has ~/.local/bin on its PATH, and commands over SSH, scripts and agents often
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
# One the user added stays the only one: apt refuses the same repository with two keys.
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
    echo "no swap file could be made: the devbox has its memory only"
  fi
fi

step "docker"
# A Docker that is there, from wherever, is kept.
docker=
for dir in /usr/bin /usr/local/bin /snap/bin; do
  [ ! -x "${DEVBOX_ROOT:-}$dir/docker" ] || docker=$dir/docker
done
if [ -z "$docker" ]; then
  apt-get install -y -qq docker.io docker-compose-v2 docker-buildx >/dev/null
elif [ -e "${DEVBOX_ROOT:-}/var/lib/dpkg/info/docker.io.list" ]; then
  # The distribution's Docker, as a VM from before Buildx was installed has it: the plugins that go
  # with it and are missing are added. Another Docker's plugins are its owner's.
  missing=
  "${DEVBOX_ROOT:-}$docker" compose version >/dev/null 2>&1 || missing=docker-compose-v2
  "${DEVBOX_ROOT:-}$docker" buildx version >/dev/null 2>&1 || missing="$missing docker-buildx"
  # shellcheck disable=SC2086 # one word per package
  [ -z "$missing" ] || apt-get install -y -qq $missing >/dev/null
fi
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
# The password is made once and kept, and nobody is asked for it: the gateway guards the door and
# logs in with it, and it holds off what else can reach the port.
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
# devbox's defaults are the machine's settings too, which lie under the user's own: a key the user
# set wins, and a default the user's file does not have (the ports' notice at every load) holds.
as_user mkdir -p "$home/.local/share/code-server/Machine"
[ ! -f "$bundle/code-server/settings.json" ] || give -m 644 "$bundle/code-server/settings.json" "$home/.local/share/code-server/Machine/settings.json"
systemctl enable --now "code-server@$DEVBOX_USER" >/dev/null 2>&1
systemctl restart "code-server@$DEVBOX_USER"

step "agents: ${AGENTS:-none}"
# shellcheck disable=SC2086 # a list of agents
bash "$bundle/agents.sh" "$DEVBOX_USER" $AGENTS

step "devbox $RELEASE"
releases=$home/.local/lib/devbox/releases
as_user mkdir -p "$releases/$RELEASE" "$home/.local/bin" "$home/.config/devbox" "$home/.local/state/devbox" "$home/code"
# The devbox this install brought, and only that: `devbox up` writes beside it which release it
# is and its checksum, and both are checked. A bin/devbox without them is what an earlier
# install left, and is never read (an older release's would be installed under a newer one's name).
# A release that is there is kept when it says it is that release, and downloaded again when
# it says another.
there() {
  [ -x "$releases/$RELEASE/devbox" ] || return 1
  case $RELEASE in
    v*) [ "$(as_user "$releases/$RELEASE/devbox" --version 2>/dev/null)" = "devbox ${RELEASE#v}" ] ;;
  esac
}
if [ -f "$bundle/bin/devbox.release" ]; then
  read -r brought sum <"$bundle/bin/devbox.release" || true
  if [ "$brought" != "$RELEASE" ]; then
    echo "the devbox in the bundle is $brought, and this install is of $RELEASE: nothing of it was installed" >&2
    exit 1
  fi
  if ! echo "$sum  $bundle/bin/devbox" | sha256sum --check --quiet >/dev/null 2>&1; then
    echo "the devbox in the bundle is not the file that was sent for $RELEASE (its checksum is not $sum): nothing of it was installed" >&2
    exit 1
  fi
  give -m 755 "$bundle/bin/devbox" "$releases/$RELEASE/"
elif ! there; then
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
# A Mac of GitHub's, for the iOS Simulator.
give -m 755 "$bundle/mac/mac" "$home/.local/bin/mac"
pin mac
# What an earlier devbox had for the user's own Mac.
rm -rf "$home/.local/lib/devbox/mac-bridge" "$home/.ssh/devbox_mac" "$home/.ssh/devbox_mac.pub" "$home/.local/state/devbox/mac"

step "agents"
# The machine instructions (from this VM's memory and disk), `qa` and the skills that use it,
# devbox's session hooks, the PATH of the user's services, and what every repository ignores:
# devbox writes them itself, with or without dotfiles (devbox_core::agents). The dotfiles run it
# again after they are applied, and every sync of them does.
as_user mkdir -p "$home/.claude" "$home/.codex" "$home/.config/opencode"
as_user "$home/.local/bin/devbox" agents || echo "the agents' files could not all be written: devbox sync tries again"
pin qa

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
# Ubuntu's sudo is sudo-rs, which knows some of the settings only. One that it does not know makes
# it ignore the whole line and complain at every sudo of anybody: each is tried first.
gives=
for setting in '!use_pty' '!pam_session' '!pam_setcred'; do
  # (A name with a dot is read by visudo when it is told to, and never by sudo.)
  echo "Defaults!/usr/local/sbin/devbox-root $setting" >"$sudoers.try"
  if ! command -v visudo >/dev/null 2>&1 || visudo -cqf "$sudoers.try" >/dev/null 2>&1; then
    gives=${gives:+$gives, }$setting
  fi
done
rm -f "$sudoers.try"
cat >"$sudoers" <<SUDO
# A session's programs are entered through it: sudo gives way to them, with no terminal and no
# login of its own in between.
Defaults!/usr/local/sbin/devbox-root ${gives:-!use_pty}
$DEVBOX_USER ALL=(root) NOPASSWD: $set_clock, /usr/local/sbin/devbox-root
SUDO
chmod 440 "$sudoers"

step "upgrades"
# devbox maintain is what upgrades the VM, just before it sleeps; the system's own timers would
# upgrade under running work. Those that were on are written down, for whoever wants them on again.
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
# The VM has no screen: a login prompt on its first console only fails and restarts, a failed
# unit that `doctor` finds. Incus's console is the serial one, which stays. Masking stops it but
# keeps its failed state, which `doctor` would still find: that is cleared too.
systemctl mask --now getty@tty1.service >/dev/null 2>&1 || true
systemctl reset-failed getty@tty1.service >/dev/null 2>&1 || true

if [ -f "$bundle/github-token" ]; then
  step "GitHub"
  as_user gh auth login --with-token <"$bundle/github-token"
  as_user gh auth setup-git
  rm -f "$bundle/github-token"
  # A VM without an SSH key of its own reaches git@github.com: addresses with gh's sign-in.
  if ! ls "$home"/.ssh/id_* >/dev/null 2>&1; then
    for address in git@github.com: ssh://git@github.com/; do
      as_user git config --global --get-all url.https://github.com/.insteadOf | grep -xF "$address" >/dev/null ||
        as_user git config --global --add url.https://github.com/.insteadOf "$address"
    done
  fi
  # Commits need an author. The user's own (their dotfiles', say) wins; else GitHub's, with the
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
# user's personal server, which keeps their sessions and starts at boot.
command -v rex >/dev/null || curl -fsSL https://pkgs.superlogical.com/rex/install.sh | sh >/dev/null
as_user rex server install >/dev/null

as_user systemctl --user enable --now devbox-context.timer >/dev/null 2>&1
# Sessions that leave nothing behind: the sweeper, the Docker socket of each terminal, and the
# repositories synced every hour the VM is awake (a VM kept awake by sessions would otherwise sync
# only when it wakes).
as_user systemctl --user enable --now devbox-clean.timer devbox-sync.timer devbox-docker-proxy.service >/dev/null 2>&1 || true
as_user systemctl --user restart devbox-docker-proxy.service >/dev/null 2>&1 || true
if [ "${CLEANUP:-on}" = off ]; then
  as_user sh -c 'printf "off\n" > "$1"' sh "$home/.config/devbox/cleanup"
else
  as_user rm -f "$home/.config/devbox/cleanup"
fi
# What devbox 1 kept here and nothing uses: its alerts, its actions for Rex's own apps, and Claude
# Code's Remote Control, which it turned on for every session.
if [ -e "$home/.config/systemd/user/devbox-alerts.service" ]; then
  as_user systemctl --user disable --now devbox-alerts.service >/dev/null 2>&1 || true
  rm -f "$home/.config/systemd/user/devbox-alerts.service" "$home/.config/devbox/ntfy.toml" "$home/.config/rex/devbox.lua"
  as_user systemctl --user daemon-reload
  if [ -f "$home/.config/rex/init.lua" ]; then
    as_user sed -i '/^require("devbox")$/d' "$home/.config/rex/init.lua"
  fi
  as_user sh -c 'jq "del(.remoteControlAtStartup)" "$1" > "$1.new" && mv -f "$1.new" "$1"' sh "$home/.claude/settings.json" 2>/dev/null || true
fi
# devbox and the agents in ~/.local/bin are found from every shell too (`pin`, above).
for name in devbox claude codex opencode; do
  pin "$name"
done
# A new interactive shell that would start in the home folder starts in ~/code, where the editor
# opens: DevRex's and the editor's terminals. A command run over SSH, and a shell opened elsewhere, are
# left where they are.
start='case $- in *i*) [ "$PWD" = "$HOME" ] && [ -d "$HOME/code" ] && cd "$HOME/code" ;; esac # devbox: start in ~/code'
grep -qF '# devbox: start in ~/code' "$home/.bashrc" 2>/dev/null \
  || as_user sh -c 'printf "%s\n" "$1" >> "$2"' sh "$start" "$home/.bashrc"
# Each Rex terminal is a session: its record, its own directory for scratch and temporary files,
# and its own Docker socket (devbox session env prints nothing outside a Rex terminal).
session='case $- in *i*) [ -x "$HOME/.local/bin/devbox" ] && eval "$("$HOME/.local/bin/devbox" session env 2>/dev/null)" ;; esac # devbox: session'
grep -qF '# devbox: session' "$home/.bashrc" 2>/dev/null \
  || as_user sh -c 'printf "%s\n" "$1" >> "$2"' sh "$session" "$home/.bashrc"
# The developer context once now, so that agents have it before the timer first fires.
as_user systemctl --user start devbox-context.service >/dev/null 2>&1 || true
echo "done"
