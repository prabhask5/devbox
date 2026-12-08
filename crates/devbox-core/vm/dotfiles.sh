#!/usr/bin/env bash
# Applies the owner's dotfiles to the devbox VM, after `install.sh`. `devbox up` clones the
# repository, reads its `devbox.toml`, writes what it says into `dotfiles.env` next to this
# script, and runs it as root. Paths in `dotfiles.env` are relative to the dotfiles' root.
set -euo pipefail
bundle=$(cd "$(dirname "$0")" && pwd)
# shellcheck source=/dev/null
. "$bundle/env"            # DEVBOX_USER
# shellcheck source=/dev/null
. "$bundle/dotfiles.env"   # PACKAGES INSTALL BASHRC GITCONFIG SETTINGS KEYBINDINGS EXTENSIONS INSTRUCTIONS SKILLS CONTEXT_DIR REX_ACTIONS

home=$(getent passwd "$DEVBOX_USER" | cut -d: -f6)
uid=$(id -u "$DEVBOX_USER")
dotfiles=$home/dotfiles
as_user() {
  sudo -u "$DEVBOX_USER" -H env "XDG_RUNTIME_DIR=/run/user/$uid" "PATH=$home/.local/bin:/usr/local/bin:/usr/bin:/bin" "$@"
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
# Keeps a file of the owner's that the dotfiles take the place of. The first one kept is the
# original, so it is never written over.
keep() { # keep <file>
  local kept=$home/.local/state/devbox/before-dotfiles/${1#"$home"/}
  [ -f "$1" ] && [ ! -L "$1" ] && [ ! -e "$kept" ] || return 0
  as_user mkdir -p "$(dirname "$kept")"
  as_user cp -p "$1" "$kept"
  echo "   $1 was there: kept as $kept"
}
# Links a file of the dotfiles to where a program reads it, so an edit in either place is the same file.
link() { # link <path in dotfiles> <target>
  [ -n "$1" ] && [ -e "$dotfiles/$1" ] || return 0
  as_user mkdir -p "$(dirname "$2")"
  keep "$2"
  as_user ln -sfn "$dotfiles/$1" "$2"
}

if [ -n "${PACKAGES:-}" ]; then
  echo "== packages: $PACKAGES"
  export DEBIAN_FRONTEND=noninteractive
  # shellcheck disable=SC2086 # a list of package names
  apt-get install -y -qq $PACKAGES >/dev/null
fi

echo "== shell, git, editor, agents"
if [ -n "${BASHRC:-}" ] && ! grep -qF "dotfiles/$BASHRC" "$home/.bashrc" 2>/dev/null; then
  as_user sh -c "printf '%s\n' '[ -f ~/dotfiles/$BASHRC ] && . ~/dotfiles/$BASHRC' >> '$home/.bashrc'"
fi
if [ -n "${GITCONFIG:-}" ]; then
  as_user git config --global --get-all include.path | grep -qxF "$dotfiles/$GITCONFIG" ||
    as_user git config --global --add include.path "$dotfiles/$GITCONFIG"
fi
link "${SETTINGS:-}" "$home/.local/share/code-server/User/settings.json"
link "${KEYBINDINGS:-}" "$home/.local/share/code-server/User/keybindings.json"
if [ -n "${EXTENSIONS:-}" ] && [ -f "$dotfiles/$EXTENSIONS" ]; then
  while read -r extension; do
    case $extension in '' | \#*) continue ;; esac
    as_user code-server --install-extension "$extension" >/dev/null 2>&1 || echo "   $extension is not on Open VSX; skipped"
  done <"$dotfiles/$EXTENSIONS"
fi
if [ -n "${INSTRUCTIONS:-}" ] && [ -f "$dotfiles/$INSTRUCTIONS" ]; then
  # The owner's instructions take the place of devbox's defaults for every agent.
  link "$INSTRUCTIONS" "$home/.codex/AGENTS.md"
  link "$INSTRUCTIONS" "$home/.config/opencode/AGENTS.md"
  # What devbox wrote there itself is nothing to keep, and a link is replaced, not written through.
  claude=$home/.claude/CLAUDE.md
  as_user mkdir -p "$home/.claude"
  if [ -L "$claude" ]; then
    as_user rm "$claude"
  elif ! grep -qsE '^@~/(dotfiles/|\.config/devbox/AGENTS\.md$)' "$claude"; then
    keep "$claude"
  fi
  as_user sh -c "printf '%s\n' '@~/dotfiles/$INSTRUCTIONS' '@~/dotfiles/${CONTEXT_DIR:-context}/summary.md' > '$home/.claude/CLAUDE.md'"
fi

if [ -n "${SKILLS:-}" ]; then
  # `devbox sync` does the same in the VM when the dotfiles change (devbox_core::dotfiles).
  for dir in "$home/.claude/skills" "$home/.codex/skills"; do
    as_user mkdir -p "$dir"
    for skill in "$dotfiles/$SKILLS"/*/; do
      link=$dir/$(basename "$skill")
      [ ! -d "$skill" ] || [ -e "$link" ] || [ -L "$link" ] || as_user ln -s "${skill%/}" "$link"
    done
  done
fi

if [ -n "${REX_ACTIONS:-}" ] && [ -f "$dotfiles/$REX_ACTIONS" ]; then
  # Your own Lua for Rex, loaded after devbox's actions.
  link "$REX_ACTIONS" "$home/.config/rex/dotfiles.lua"
  grep -qxF 'require("dotfiles")' "$home/.config/rex/init.lua" 2>/dev/null ||
    as_user sh -c "printf '%s\n' 'require(\"dotfiles\")' >> '$home/.config/rex/init.lua'"
  as_user rex config reload >/dev/null 2>&1 || true
fi

if [ -n "${INSTALL:-}" ] && [ -f "$dotfiles/$INSTALL" ]; then
  echo "== $INSTALL"
  (cd "$dotfiles" && as_user bash "$dotfiles/$INSTALL")
fi
# The commands the owner's setup put into ~/.local/bin, all of them, without naming any.
for command in "$home"/.local/bin/*; do
  pin "${command##*/}"
done
echo "done"
