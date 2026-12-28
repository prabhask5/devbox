#!/usr/bin/env bash
# The Mac bridge (crates/devbox-core/vm/mac) for real, both ends on this machine: an SSH server that
# plays the devbox, the bridge that connects to it, and `mac` as an agent runs it in the VM. On
# Linux it stops where Xcode would be needed; on macOS (the `mac` stage) it goes on to a simulator,
# whose screenshots are left in $MAC_SHOTS.
set -euo pipefail
repo=$(cd "$(dirname "$0")/../.." && pwd)
# In the home, as the real one: sshd refuses keys below a directory others can write to.
work=$(mktemp -d "$HOME/devbox-mac-test.XXXXXX"); work=$(cd "$work" && pwd -P)
pids=()
finish() { code=$?; for pid in "${pids[@]:-}"; do [ -z "$pid" ] || kill "$pid" 2>/dev/null || true; done
  [ $code = 0 ] || tail -n 30 "$work"/*.log "$work"/mac/*.log 2>/dev/null; rm -rf "$work"; exit $code; }
trap finish EXIT
fail() { echo "FAILED: $*" >&2; exit 1; }
eventually() { local _; for _ in $(seq 100); do "$@" >/dev/null 2>&1 && return; sleep 0.2; done; fail "never: $*"; }
sshd=$(PATH=$PATH:/usr/sbin command -v sshd)

# The devbox: a home with what install.sh puts there, behind sshd.
vm=$work/vm; mkdir -p "$vm/.local/bin" "$vm/.local/lib/devbox"
cp "$repo/crates/devbox-core/vm/mac/mac" "$vm/.local/bin/mac"; chmod 755 "$vm/.local/bin/mac"
cp "$repo/crates/devbox-core/vm/mac/bridge" "$vm/.local/lib/devbox/mac-bridge"
export DEVBOX_MAC_PORT=2299
ssh-keygen -q -t ed25519 -N '' -f "$work/vm_host"; ssh-keygen -q -t ed25519 -N '' -f "$work/owner"
cp "$work/owner.pub" "$work/owners"; chmod 600 "$work/owners"
vmport=$((10000 + RANDOM % 9000))
printf '#!/bin/sh\nexport HOME=%s; cd "$HOME"; PATH=$HOME/.local/bin:$PATH; exec sh -c "$SSH_ORIGINAL_COMMAND"\n' "$vm" >"$work/enter"; chmod 755 "$work/enter"
printf '%s\n' "Port $vmport" "ListenAddress 127.0.0.1" "HostKey $work/vm_host" "PidFile none" "AuthorizedKeysFile $work/owners" "UsePAM no" "StrictModes no" "ForceCommand $work/enter" >"$work/vm_sshd"
"$sshd" -D -e -f "$work/vm_sshd" 2>"$work/vm_sshd.log" & pids+=($!)
# The user's `ssh devbox`, which the bridge uses by name, and a health page that says "asleep".
mkdir "$work/bin"
printf '#!/bin/sh\nexec /usr/bin/ssh -F %s "$@"\n' "$work/ssh_config" >"$work/bin/ssh"; chmod 755 "$work/bin/ssh"
printf 'Host devbox\n  HostName 127.0.0.1\n  Port %s\n  IdentityFile %s\n  IdentitiesOnly yes\n  StrictHostKeyChecking no\n  UserKnownHostsFile /dev/null\n  LogLevel ERROR\n' "$vmport" "$work/owner" >"$work/ssh_config"
echo '{"vm":"stopped"}' >"$work/health"
eventually "$work/bin/ssh" devbox true
# The VM is Linux: where this is a Mac, its half gets the GNU tools it has there.
mkdir "$work/linux"
if [ "$(uname)" = Darwin ]; then
  ln -s "$(command -v gtar)" "$work/linux/tar"
  command -v sha256sum >/dev/null || { printf '#!/bin/sh\nexec shasum -a 256 "$@"\n' >"$work/linux/sha256sum"; chmod 755 "$work/linux/sha256sum"; }
fi
in_vm() { env HOME="$vm" PATH="$work/linux:$PATH" "$vm/.local/bin/mac" "$@"; }

# Nobody connected yet: said so, with how.
out=$(in_vm status 2>&1) && fail "status without a Mac"; grep -q 'bash <(ssh devbox mac bridge)' <<<"$out" || fail "$out"

"$work/bin/ssh" devbox mac bridge >"$work/bridge"
bridge() { exec env PATH="$work/bin:$PATH" DEVBOX_MAC_DIR="$work/mac" DEVBOX_MAC_YES=1 DEVBOX_MAC_PAUSE=1 DEVBOX_HEALTH="file://$work/health" bash "$work/bridge" "$@"; }
# In the background it waits for a devbox that is awake, and does not wake it.
mkdir -p "$work/mac"; chmod 700 "$work/mac"
bridge serve 2>"$work/bridge.log" & first=$!; pids+=("$first")
sleep 4; in_vm status >/dev/null 2>&1 && fail "it connected to a devbox that sleeps"
echo '{"vm":"running"}' >"$work/health"
eventually in_vm status
in_vm status

# Only the VM's key is let in, on this machine only, and it can forward nothing.
port=$(sed -n 's/^Port //p' "$work/mac/sshd_config")
ssh -F /dev/null -i "$work/owner" -o IdentitiesOnly=yes -o BatchMode=yes -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -p "$port" 127.0.0.1 true 2>/dev/null && fail "another key was let in"
grep -qx 'ListenAddress 127.0.0.1' "$work/mac/sshd_config" || fail "it listens elsewhere"

# Help is asked for with the flag, after any command too; the word is no command.
for asked in "--help" "sim --help"; do
  # shellcheck disable=SC2086 # two words
  [[ "$(in_vm $asked)" = "usage: mac"* ]] || fail "mac $asked"
done
in_vm help >/dev/null 2>"$work/help" && fail "help was taken as a command"
grep -q 'mac --help' "$work/help" || fail "help does not name the flag"

# A repository goes over as it is: uncommitted work too, ignored files and deleted ones not.
app=$vm/app; mkdir -p "$app/sub dir"; cd "$app"; git init -q; echo 'secret.env' >.gitignore; echo one >"sub dir/a file"; echo gone >old; git add -A
git -c user.name=t -c user.email=t@example.com commit -qm x; echo FAKE >secret.env; echo new >untracked
[ "$(cd "sub dir" && in_vm run cat 'a file')" = one ] || fail "run in a subdirectory"
[ "$(in_vm run sh -c 'cat untracked; ls secret.env 2>/dev/null; echo built >product; echo "$1"' x "it's \$HOME")" = "new
it's \$HOME" ] || fail "untracked, ignored, quoting"
rm old; echo two >"sub dir/a file"
[ "$(in_vm run sh -c 'cat "sub dir/a file" product; ls old 2>/dev/null; true')" = "two
built" ] || fail "a change and a deletion go over, and what was built stays"
in_vm run sh -c 'exit 7' && fail "exit code"; [ $? = 7 ] || [ "$(in_vm run sh -c 'exit 7'; echo $?)" = 7 ] || fail "exit code"
in_vm get product "$work/back" && [ "$(cat "$work/back/product")" = built ] || fail "get"

# In a session of DevRex's, whose localhost is its own, the way there is devrexd's.
printf '#!/bin/sh\n[ "$1" = mac ] || exit 9\necho asked >>%s\nexec %s 127.0.0.1 2299\n' "$work/asked" "$(command -v nc)" >"$work/devrexd"; chmod 755 "$work/devrexd"
session() { DEVREX_SESSION=FAKE-session DEVREXD="$work/devrexd" DEVBOX_MAC_PORT=1 in_vm "$@"; }
[ "$(session run cat "sub dir/a file")" = two ] && [ -s "$work/asked" ] || fail "a session does not reach the Mac through devrexd"
# And without the user's Mac, one of GitHub's, which standards has.
printf '#!/bin/sh\nwhile [ "$1" != -- ]; do shift; done; shift; echo "github: $*" | head -1\n' >"$work/linux/standards"; chmod 755 "$work/linux/standards"
git remote add origin git@github.com:dev/app.git
mv "$vm/.local/state/devbox/mac/user" "$work/user"
grep -q "one of GitHub's" <<<"$(session status)" || fail "status names no Mac of GitHub's"
[ "$(session run xcodebuild -version)" = "github: xcodebuild -version" ] || fail "a Mac of GitHub's"
# There, one is waited for with devbox's own word; when that is the user's Mac after all, it goes there.
printf '#!/bin/sh\necho "$*" >>%s\nexit "$(cat %s)"\n' "$work/waits" "$work/ends" >"$work/linux/devbox"; chmod 755 "$work/linux/devbox"
echo 0 >"$work/ends"
[ "$(session run xcodebuild -version)" = "github: xcodebuild -version" ] && [ "$(cat "$work/waits")" = "machine start --on mac -- mac run xcodebuild -version" ] || fail "it does not wait for a Mac: $(cat "$work/waits")"
echo 3 >"$work/ends"; code=0; session run true || code=$?; [ "$code" = 3 ] || fail "a Mac that is not to be: $code"
session status >/dev/null || fail "its status waits for a Mac"
rm "$work/linux/devbox"
# AXe that is not ready yet is asked again; what it says otherwise is said once.
mkdir "$work/fake"
printf '#!/bin/sh\necho "    devbox (ABCD-0) (Booted)"\n' >"$work/fake/xcrun"
cat >"$work/fake/axe" <<END
#!/bin/sh
echo x >>"$work/tries"
[ "\$1" != swipe ] || { echo "Error: no such place" >&2; exit 1; }
case \$(wc -l <"$work/tries" | tr -d ' ') in
  1) echo "Error: Simulator Accessibility preparation deadline expired after framework loading" >&2; exit 1 ;;
  2) echo "Error: Timed out creating the simulator remote automation session" >&2; exit 1 ;;
esac
echo ready
END
printf '#!/bin/sh\necho "$*" >>%s\nwhile [ "$1" != -- ]; do shift; done; shift; PATH=%s:$PATH exec "$@" 2>&1\n' "$work/hired" "$work/fake" >"$work/linux/standards"; chmod 755 "$work/fake"/*
[ "$(session ui)" = ready ] && [ "$(wc -l <"$work/tries")" -eq 3 ] || fail "AXe that is not ready yet"
: >"$work/tries"; session swipe 1 2 3 4 >"$work/said" && fail "a failed swipe was not said"
[ "$(cat "$work/said")" = "Error: no such place" ] || fail "$(cat "$work/said")"
[ "$(wc -l <"$work/tries")" -eq 1 ] || fail "a failure of its own is not tried again"
grep '^machine run' "$work/hired" | grep -qv '^machine run --mac --no-files -- ' && fail "the checkout was sent again to look at a screen"
mv "$work/user" "$vm/.local/state/devbox/mac/user"; rm "$work/linux/standards"
for wrong in "tap" "tap 1" "swipe 1 2 3" "swipe a b c d" "record" "record x.mp4 soon" "type"; do
  # shellcheck disable=SC2086 # words
  code=0; in_vm $wrong >/dev/null 2>&1 || code=$?
  [ "$wrong" = "tap 1" ] || [ $code = 2 ] || fail "mac $wrong: exit $code"
done

# A connection that breaks comes back while the devbox is awake.
pkill -f "$work/mac/host_key" 2>/dev/null || true
pkill -f "127.0.0.1:2299:127.0.0.1:$port" || fail "no connection to break"
sleep 2; eventually in_vm status

if [ "$(uname)" = Darwin ]; then
  shots=${MAC_SHOTS:-$work/shots}; mkdir -p "$shots"
  in_vm sim; in_vm look "$shots/home.png"
  in_vm run xcrun simctl ui devbox appearance dark
  # (A simulator that has just started says so a moment before it can open an address.)
  eventually in_vm run xcrun simctl openurl devbox https://example.com; sleep 15
  in_vm look "$shots/safari-dark.png"
  # What is on its screen, and a finger on it.
  if command -v axe >/dev/null || brew install --quiet cameroncooke/axe/axe; then
    # A Mac of GitHub's draws an app's first screen in its own time.
    shows() {
      local _
      for _ in $(seq 20); do in_vm ui >"$work/ui" && grep -q "\"$1\"" "$work/ui" && return; sleep 3; done
      head -c 3000 "$work/ui"; fail "ui does not show $1"
    }
    in_vm run xcrun simctl launch devbox com.apple.Preferences
    shows General; in_vm tap General; shows About
    in_vm swipe 200 600 200 200
    in_vm record "$shots/settings.mp4" 3; [ "$(wc -c <"$shots/settings.mp4")" -gt 10000 ] || fail "the recording shows nothing"
  fi
  for shot in "$shots"/*.png; do [ "$(head -c 4 "$shot" | tail -c 3)" = PNG ] && [ "$(wc -c <"$shot")" -gt 50000 ] || fail "$shot shows nothing"; done
fi
in_vm clean
[ -z "$(ls "$work/mac/work")" ] || fail "clean left the copy"
[ "$(uname)" != Darwin ] || ! xcrun simctl list devices | grep '^ *devbox (' >/dev/null || fail "clean left the simulator"

# When it stops, the way in is gone.
kill "$first"; wait "$first" 2>/dev/null || true
sleep 1; in_vm status >/dev/null 2>&1 && fail "still connected"
pgrep -f "$work/mac/sshd_config" >/dev/null && fail "its SSH server is still there"
echo ok
