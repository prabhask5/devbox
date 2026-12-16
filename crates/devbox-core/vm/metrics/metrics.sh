#!/bin/sh
# devbox's metrics agent in the VM: Beszel's agent as devbox-metrics.service. Run as root through
# Incus by `devbox up`, `down`, `status` and `doctor` on the host, which give it as `sh -c`'s
# script, so it is not kept in the VM.
#
#   on <key type> <key> <version> <sha256 amd64> <sha256 arm64> <unit>
#       the user, the key, the unit and the agent's pinned version; then started and asked.
#       Exit 3 when something else has the port (nothing is changed), 4 when the agent could not
#       be downloaded (`devbox maintain` tries again), 5 when it is installed and does not answer.
#   free <unit or -> <pid> <timer or ->
#       what else has the port, which the owner said yes to stopping: the unit and its timer
#       stopped and disabled (their files stay), or the process, which no unit started, ended.
#   off     removes all of it.
#   state   says how it is.
#
# What it prints on standard output is `name=value` lines. `DEVBOX_ROOT` is put in front of the
# paths, for the tests.
set -eu
root=${DEVBOX_ROOT:-}
unit=$root/etc/systemd/system/devbox-metrics.service
env=$root/etc/devbox/metrics.env
lib=$root/usr/local/lib/devbox-metrics
state=$root/var/lib/devbox-metrics
service=devbox-metrics.service
user=devbox-metrics
port=45876

# Who listens on the port: "<pid> <program>", or nothing.
listener() {
  ss -Hltnp "sport = :$port" 2>/dev/null |
    sed -n 's/.*users:(("\([^"]*\)",pid=\([0-9]*\).*/\2 \1/p' | head -n 1
}
# The systemd unit a process belongs to, from its cgroup.
unit_of() {
  sed -n 's|.*/\([^/]*\.service\).*|\1|p' "$root/proc/$1/cgroup" 2>/dev/null | head -n 1
}
# The timer that starts unit $1 or one named after it (beszel-agent-update.timer for
# beszel-agent.service, which updates it), or "-".
timer_of() {
  base=${1%.service}
  systemctl list-timers --all --no-legend --plain 2>/dev/null | awk -v unit="$1" -v base="$base" '
    { timer = $(NF-1); starts = $NF
      if (starts == unit || index(starts, base "-") == 1 || index(starts, base ".") == 1) { print timer; exit } }' |
    grep . || echo -
}
# Something on the port that is not devbox's agent: "<unit or -> <program> <pid> <timer or ->".
stranger() {
  found=$(listener)
  [ -n "$found" ] || return 0
  by=$(unit_of "${found%% *}")
  [ "$by" = "$service" ] && return 0
  timer=-
  [ -z "$by" ] || timer=$(timer_of "$by")
  echo "${by:--} ${found#* } ${found%% *} $timer"
}
# The first line the agent says to whoever connects: `SSH-2.0-beszel_<version>`.
banner() {
  # shellcheck disable=SC2016 # bash's own script, with its own $1
  timeout 5 bash -c 'exec 3<>"/dev/tcp/127.0.0.1/$1" && IFS= read -r -t 4 line <&3 && printf "%s" "$line"' bash "$port" 2>/dev/null | tr -d '\r'
}
installed() {
  [ -x "$lib/current/beszel-agent" ] && basename "$(readlink "$lib/current")"
}
# Whether version $1 is older than $2.
older() {
  [ "$1" != "$2" ] && [ "$(printf '%s\n%s\n' "$1" "$2" | sort -V | head -n 1)" = "$1" ]
}

case "${1:-}" in
  on)
    [ $# -eq 7 ] || { echo "metrics: on takes a key, a version, two checksums and the unit" >&2; exit 2; }
    kind=$2 key=$3 version=$4 unit_text=$7
    # Nothing but a checked key gets into the unit's environment.
    [ "$kind" = ssh-ed25519 ] || { echo "metrics: not an ed25519 key" >&2; exit 2; }
    case $key in '' | *[!A-Za-z0-9+/=]*) echo "metrics: not a key" >&2; exit 2 ;; esac
    case $(dpkg --print-architecture) in
      amd64) arch=amd64 sum=$5 ;;
      arm64) arch=arm64 sum=$6 ;;
      *) echo "metrics: Beszel's agent is pinned for amd64 and arm64 only" >&2; exit 2 ;;
    esac
    taken=$(stranger)
    if [ -n "$taken" ]; then
      echo "taken=$taken"
      exit 3
    fi
    # In the groups that show the dashboard containers and services. Docker's group is as good
    # as root in the VM, as it is for the owner's user.
    getent group docker >/dev/null || groupadd --system docker
    id -u "$user" >/dev/null 2>&1 ||
      useradd --system --user-group --no-create-home --home-dir /nonexistent --shell /usr/sbin/nologin "$user"
    usermod -aG docker,systemd-journal "$user"
    # Root's files: the agent's user cannot change what it runs or whom it lets in.
    mkdir -p "$root/etc/devbox" "${unit%/*}"
    printf 'KEY="%s %s"\n' "$kind" "$key" >"$env.new"
    chmod 644 "$env.new"
    mv -f "$env.new" "$env"
    printf '%s\n' "$unit_text" >"$unit.new"
    chmod 644 "$unit.new"
    mv -f "$unit.new" "$unit"
    systemctl daemon-reload
    systemctl enable "$service" >/dev/null 2>&1
    # The pinned version, unless that or a newer one is there (a later `devbox maintain` of a
    # newer devbox may have brought one).
    have=$(installed || true)
    if [ -z "$have" ] || older "$have" "$version"; then
      "$root/usr/local/sbin/devbox-root" metrics-install "$version" "$arch" "$sum" || true
    fi
    have=$(installed || true)
    if [ -z "$have" ]; then
      echo "version="
      exit 4
    fi
    echo "version=$have"
    systemctl restart "$service"
    for _ in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15; do
      said=$(banner || true)
      case $said in SSH-2.0-beszel_*) echo "banner=$said"; exit 0 ;; esac
      sleep 2
    done
    echo "banner=$said"
    exit 5
    ;;
  off)
    if [ -e "$unit" ]; then
      systemctl disable --now "$service" >/dev/null 2>&1 || true
      rm -f "$unit"
      systemctl daemon-reload
    fi
    rm -f "$env"
    rmdir "$root/etc/devbox" 2>/dev/null || true
    rm -rf "$lib" "$state"
    rm -f "$root"/var/cache/devbox/beszel-agent_*
    ! id -u "$user" >/dev/null 2>&1 || userdel "$user"
    echo "removed=yes"
    ;;
  state)
    if [ -e "$unit" ]; then
      echo "unit=yes"
      echo "active=$(systemctl is-active "$service" 2>/dev/null || true)"
      echo "version=$(installed || true)"
      echo "banner=$(banner || true)"
    else
      echo "unit=no"
    fi
    echo "taken=$(stranger)"
    ;;
  free)
    [ $# -eq 4 ] || { echo "metrics: free takes a unit, a pid and a timer" >&2; exit 2; }
    if [ "$2" = - ]; then
      kill "$3"
    else
      systemctl disable --now "$2"
    fi
    [ "$4" = - ] || systemctl disable --now "$4"
    echo "freed=yes"
    ;;
  *)
    echo "usage: metrics on <key type> <key> <version> <sha256 amd64> <sha256 arm64> <unit> | free <unit> <pid> <timer> | off | state" >&2
    exit 2
    ;;
esac
