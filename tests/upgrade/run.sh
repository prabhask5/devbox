#!/usr/bin/env bash
# An update as a server has it: the latest release, set up on this machine with a real Incus, a real VM and a real Traefik,
# is updated to what this checkout builds, awake and asleep, and everything its user made is there afterwards. Then a
# release that does not come up is tried, and the server is back on the one before. It needs KVM and root, and
# leaves the machine changed: only a machine that is thrown away runs it.
#
#   tests/upgrade/run.sh [<from>] [<to>]    from and to are releases (v2.8.1); without <to> it is this checkout
set -euo pipefail
repo=$(cd "$(dirname "$0")/../.." && pwd)
from=${1:-} to=${2:-}
work=$(mktemp -d)
[ -n "${CI:-}${DEVBOX_THROWAWAY:-}" ] || { echo "this changes the machine it runs on: DEVBOX_THROWAWAY=1 where that is meant"; exit 2; }
arch=$(dpkg --print-architecture)
releases=https://github.com/prabhask5/devbox/releases
say() { printf '\n== %s\n' "$*"; }
fail() { printf '✗ %s\n' "$*"; sudo journalctl -u devbox-gateway -n 60 --no-pager || true; exit 1; }
is() { [ "$2" = "$3" ] || fail "$1: '$2', want '$3'"; echo "✓ $1"; }
has() { case $2 in *"$3"*) echo "✓ $1" ;; *) fail "$1: '$2' does not say '$3'" ;; esac; }

# The page of the latest release leads to its tag, and asks for no token.
[ -n "$from" ] || { from=$(curl -fsSLI -o /dev/null -w '%{url_effective}' "$releases/latest"); from=${from##*/}; }

# What this checkout builds, as a release has it, made while the server is set up.
next=v99.0.0 base=http://127.0.0.1:8799 built=
build() {
  local out="$work/releases/download/$next"
  mkdir -p "$out"
  (cd "$repo" && CGO_ENABLED=0 go build -trimpath -ldflags "-X main.version=${next#v}" -o "$out/devbox-gateway-linux-$arch" ./cmd/devbox-gateway)
  (cd "$repo" && sed -i "s/^version = \"[0-9.]*\"/version = \"${next#v}\"/" Cargo.toml && cargo build --release -q -p devbox-cli)
  cp "$repo/target/release/devbox" "$out/devbox-linux-$arch"
  tar -C "$repo/target/release" -czf "$out/devbox-vm-linux-$arch.tar.gz" devbox
  (cd "$out" && sha256sum ./* | sed 's# \./# #' > SHA256SUMS)
}
if [ -z "$to" ]; then build >"$work/build" 2>&1 & built=$!; fi

say "a server: Incus, and Traefik on its network"
wait="-o DPkg::Lock::Timeout=300 -o Acquire::http::Timeout=20 -o Acquire::Retries=5"
sudo apt-get $wait update -qq
sudo DEBIAN_FRONTEND=noninteractive apt-get $wait install -y -qq incus qemu-system btrfs-progs jq >/dev/null
sudo incus admin init --preseed <<'P'
storage_pools: [{name: default, driver: btrfs, config: {size: 40GiB}}]
networks: [{name: incusbr0, type: bridge, config: {ipv4.address: auto, ipv6.address: none}}]
profiles: [{name: default, devices: {root: {path: /, pool: default, type: disk}, eth0: {name: eth0, network: incusbr0, type: nic}}}]
P
# Docker's own rules drop what a bridge of Incus's forwards.
sudo iptables -I DOCKER-USER -i incusbr0 -j ACCEPT; sudo iptables -I DOCKER-USER -o incusbr0 -j ACCEPT
sudo mkdir -p /etc/traefik/dynamic
# A certificate this machine trusts, as a server has: `devbox up` looks whether the public address answers.
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:prime256v1 -nodes -days 2 -subj /CN=example.test \
  -addext 'subjectAltName=DNS:example.test,DNS:*.example.test' -keyout "$work/key.pem" -out "$work/cert.pem" 2>/dev/null
sudo cp "$work/cert.pem" /usr/local/share/ca-certificates/example-test.crt; sudo update-ca-certificates >/dev/null
sudo cp "$work/cert.pem" "$work/key.pem" /etc/traefik/; sudo chmod 644 /etc/traefik/key.pem
echo '{"tls":{"stores":{"default":{"defaultCertificate":{"certFile":"/etc/traefik/cert.pem","keyFile":"/etc/traefik/key.pem"}}}}}' |
  sudo tee /etc/traefik/dynamic/tls.yml >/dev/null
docker network create proxy >/dev/null
docker run -d --name traefik --network proxy -p 80:80 -p 443:443 -v /etc/traefik:/etc/traefik:ro traefik:v3.6 \
  --providers.file.directory=/etc/traefik/dynamic --providers.file.watch=true --entrypoints.websecure.address=:443 >/dev/null
echo '127.0.0.1 dev.example.test code.example.test' | sudo tee -a /etc/hosts >/dev/null

say "devbox $from, set up"
curl -fsSL "$releases/download/$from/install.sh" | sudo sh
up=(--yes --domain example.test --user dev --cpu 4 --memory 3GiB --disk 15GiB --no-agents "claude,codex,opencode" --traefik-file /etc/traefik/dynamic/devbox.yml --firewall none)
sudo devbox up "${up[@]}"
is "the server runs it" "$(devbox --version)" "devbox ${from#v}"

key=''
# api METHOD path [body]: DevRex's API as a browser at dev.example.test asks it
api() {
  curl -sS --max-time 60 -X "$1" "https://dev.example.test/api/v1/$2" -H 'Origin: https://dev.example.test' -H 'User-Agent: Mozilla/5.0 (Macintosh) Safari' \
    ${key:+-H "Cookie: $key"} ${3:+-H 'Content-Type: application/json' -d "$3"} -D "$work/headers"
}
cookie() { sed -n 's/^[Ss]et-[Cc]ookie: \(devbox_[a-z]*=[^;]*\).*/\1/p' "$work/headers" | tail -1 | tr -d '\r'; }
state() { api GET power | jq -r .state; }
until_is() { for _ in $(seq 1 90); do [ "$(state)" = "$1" ] && return; sleep 2; done; fail "devbox is $(state), want $1"; }

say "its user: a passcode, settings, a schedule, a session's place"
# The releases before 2.9 let in with a passkey, and know no passcode: their user chooses one after the update.
command=passcode; devbox passcode --help >/dev/null 2>&1 || command=passkey
link=$(sudo devbox "$command" 2>&1 | grep -o 'https://[^ ]*/link/[A-Za-z0-9_-]*' | head -1) || fail "no link of devbox $command"
for _ in $(seq 1 20); do api GET "auth/link/${link##*/}" | grep -q new && break; sleep 1; done
api POST "auth/link/${link##*/}" >/dev/null; key=$(cookie)
choose() { api PUT auth/passcode '{"passcode":"246810"}' >/dev/null; }
if [ "$command" = passcode ]; then
  choose
else
  challenge=$(api GET auth/passkey | jq -r .challenge)
  api PUT auth/passkey "$(cd "$repo" && go run ./tests/upgrade/passkey dev.example.test example.test "$challenge")" >/dev/null
fi
key=$(cookie)
has "somebody is in" "$(api GET me)" '"device"'
api PATCH settings '{"look":"night","notify":{"needs":"batched","system":"off"}}' >/dev/null || true
api PATCH settings '{"quiet":{"on":true,"from":"22:00","to":"07:00","zone":"America/New_York"}}' >/dev/null || true
before=$(api GET settings)
api POST schedules '{"agent":"cc","text":"Look at the nightly run","repeat":"daily","at":"03:00","on":false,"repo":"","zone":"America/New_York"}' >/dev/null
is "a schedule" "$(api GET schedules | jq length)" 1
until_is awake
sudo incus exec devbox -- sudo -u dev sh -c 'mkdir -p ~/code && echo mine > ~/code/mine; nohup sleep 86400 >/dev/null 2>&1 & echo $! > ~/sleeper'

if [ -n "$to" ]; then
  say "to $to"
  next=$to base=$releases
else
  say "to this checkout"
  wait "$built" || { cat "$work/build"; fail "this checkout does not build"; }
  (cd "$work/releases" && exec python3 -m http.server 8799 --bind 127.0.0.1 >/dev/null 2>&1) &
  for _ in $(seq 1 50); do curl -s -o /dev/null http://127.0.0.1:8799/ && break; sleep 0.2; done
fi
# inside COMMAND…: in the devbox. Incus's own agent there answers a moment after the memory is back.
inside() {
  for _ in $(seq 1 30); do sudo incus exec devbox -- true 2>/dev/null && break; sleep 1; done
  sudo incus exec devbox -- "$@"
}
# update RELEASE [WHERE]
update() { sudo env DEVBOX_RELEASES_URL="${2:-$base}" devbox update --yes --release "$1"; }
kept() {
  has "the same cookie is in" "$(api GET me)" '"device"'
  after=$(api GET settings)
  is "the look" "$(jq -r .look <<<"$after")" "$(jq -r .look <<<"$before")"
  is "when it rings" "$(jq -c '.notify|{needs,system}' <<<"$after")" "$(jq -c '.notify|{needs,system}' <<<"$before")"
  is "the schedule" "$(api GET schedules | jq -r '.[0].title')" "Look at the nightly run"
  is "the user's files" "$(inside cat /home/dev/code/mine)" mine
  inside sh -c 'kill -0 $(cat /home/dev/sleeper)' || fail "what ran in the devbox does not run any more"
  echo "✓ what ran goes on"
  has "health" "$(curl -sS https://code.example.test/__devbox/health)" ok
}

say "updated while devbox is awake"
update "$next"
is "the server runs it" "$(devbox --version)" "devbox ${next#v}"
is "and the devbox" "$(inside sudo -iu dev devbox --version)" "devbox ${next#v}"
until_is awake
kept

[ "$command" = passcode ] || choose
say "asleep, and awake again"
api POST power/sleep >/dev/null; until_is asleep
api POST power/wake >/dev/null; until_is awake
kept
is "the passcode still opens it" "$(key='' api POST auth/passcode '{"passcode":"246810"}' | jq -r '.gate // "in"')" in

say "updated while devbox sleeps: back to $from, and here again"
update "$from" "$releases"; until_is awake
api POST power/sleep >/dev/null; until_is asleep
update "$next"
# Asleep still, or woken because this release installs something in the devbox beside its own command.
echo "after the update devbox is $(state)"
[ "$(state)" = awake ] || api POST power/wake >/dev/null; until_is awake
is "the devbox has it from its wake on" "$(inside sudo -iu dev devbox --version)" "devbox ${next#v}"
kept

if [ -z "$to" ]; then
  say "a release that does not come up"
  bad=v99.0.1 out="$work/releases/download/v99.0.1"
  mkdir -p "$out"; cp "$work/releases/download/$next"/* "$out/"
  printf '#!/bin/sh\necho broken; exit 1\n' > "$out/devbox-gateway-linux-$arch"; chmod +x "$out"/*
  (cd "$out" && sha256sum devbox-* > SHA256SUMS)
  update "$bad" && fail "the broken release was kept"
  is "the server is back on the one before" "$(devbox --version)" "devbox ${next#v}"
  until_is awake
  kept
fi
say "devbox doctor"
sudo devbox doctor || true
echo "✓ the update holds"
