#!/bin/sh
# Rex for the user's account on the host, for the host shell (`devbox up --host-shell`): run as root
# by devbox as `sh -c <this> sh on|off <user>`.
#   on   installs Rex from its own apt repository when it is not there, exactly as the VM gets it
#        (so `apt-get upgrade` keeps it current), then starts the user's Rex server, which keeps
#        their sessions and starts with the host.
#   off  stops the user's Rex server and its start with the host. The package stays.
set -eu
verb=$1
user=$2
uid=$(id -u "$user")
home=$(getent passwd "$user" | cut -d: -f6)
as_user() {
  runuser -u "$user" -- env "HOME=$home" "XDG_RUNTIME_DIR=/run/user/$uid" "PATH=/usr/local/bin:/usr/bin:/bin" "$@"
}
case $verb in
  on)
    command -v rex >/dev/null || curl -fsSL https://pkgs.superlogical.com/rex/install.sh | sh >/dev/null
    # The user's own systemd, which runs their Rex server, also while they are not logged in.
    loginctl enable-linger "$user"
    for _ in 1 2 3 4 5 6 7 8 9 10; do
      as_user systemctl --user show-environment >/dev/null 2>&1 && break
      sleep 1
    done
    as_user rex server install >/dev/null
    ;;
  off)
    command -v rex >/dev/null || exit 0
    as_user rex server uninstall >/dev/null 2>&1 || true
    as_user rex server stop >/dev/null 2>&1 || true
    ;;
  *)
    echo "usage: on|off <user>" >&2
    exit 2
    ;;
esac
