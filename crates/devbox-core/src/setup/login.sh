# Logs in once as "$1", on a terminal, and waits for it 20 seconds at most. It ends well when
# the login worked; also when the gateway said that the devbox sleeps, which it says only to a
# key it lets in (devbox_asleep is 1 then): a login does not wake the devbox, and one without
# a terminal would be held, without a word, for as long as it sleeps. What ssh said is in $said.
devbox_login() {
  devbox_out=$(mktemp) || return 1
  ssh -tt -o BatchMode=yes "$1" true </dev/null >"$devbox_out" 2>&1 &
  devbox_pid=$!
  devbox_n=0 devbox_asleep=
  while kill -0 "$devbox_pid" 2>/dev/null; do
    if grep -q 'Press Enter to wake it' "$devbox_out"; then devbox_asleep=1; fi
    devbox_n=$((devbox_n + 1))
    if [ -n "$devbox_asleep" ] || [ "$devbox_n" -ge 100 ]; then
      kill "$devbox_pid" 2>/dev/null || true
      break
    fi
    sleep 0.2
  done
  devbox_code=0
  wait "$devbox_pid" 2>/dev/null || devbox_code=$?
  said=$(tr -d '\r' <"$devbox_out")
  rm -f "$devbox_out"
  [ -n "$devbox_asleep" ] || [ "$devbox_code" -eq 0 ]
}
