# Lets this computer reach devbox: `ssh devbox`, and on a Mac its Simulator for your agents.
# Settings, Your Mac in DevRex shows the line that runs this. It works once, for ten minutes.
# It writes ~/.ssh/devbox_ed25519 (a key of its own), ~/.ssh/known_hosts_devbox, and an entry
# at the top of ~/.ssh/config between two lines that name devbox. Run again, it replaces them.
set -eu
umask 077
at='@AT@'
page='@PAGE@'

no() {
  printf '%s\n' "$@" >&2
  exit 1
}
ask() { # ask <question>: yes only for a yes at a terminal
  if [ -n "${DEVBOX_ANSWER:-}" ]; then answer=$DEVBOX_ANSWER; else
    printf '%s [y/N] ' "$1" >&2
    read -r answer </dev/tty || answer=
  fi
  case $answer in y | Y | yes | Yes) return 0 ;; *) return 1 ;; esac
}

for tool in curl ssh ssh-keygen; do
  command -v "$tool" >/dev/null || no "This needs $tool, which is not on this computer."
done

mac=no agents=no about=
if [ "$(uname -s)" = Darwin ]; then
  name=$(scutil --get ComputerName 2>/dev/null || hostname -s)
  xcode=$(xcodebuild -version 2>/dev/null | sed -n '1p' || true)
  about="macOS $(sw_vers -productVersion)${xcode:+, $xcode}"
  mac=yes
  if ask 'May your agents use this Mac, to build and try iPhone apps in its Simulator? They get a shell as you, and can do what you can.'; then agents=yes; fi
else
  name=$(hostname 2>/dev/null || uname -n)
fi

mkdir -p ~/.ssh
touch ~/.ssh/config
id=~/.ssh/devbox_ed25519
[ -f "$id" ] || ssh-keygen -q -t ed25519 -N '' -C "$(id -un)@${name%%.*}" -f "$id"
key=$(cut -d' ' -f1,2 "$id.pub")

said=$(curl -sS -w '\n%{http_code}' --data-urlencode "key=$key" --data-urlencode "name=$name" \
  --data-urlencode "mac=$mac" --data-urlencode "agents=$agents" --data-urlencode "about=$about" "$at") ||
  no "devbox could not be reached at ${at%%/api/*}. Nothing was changed on this computer but the new key."
code=$(printf '%s\n' "$said" | tail -n 1)
said=$(printf '%s\n' "$said" | sed '$d')
if [ "$code" != 200 ]; then
  case $said in
    '' | *'<'*) no "Something else answered in devbox's place (HTTP $code): a sign-in in front of ${at%%/api/*} has to let /api through." ;;
    *) no "$said" ;;
  esac
fi
of() { printf '%s\n' "$said" | sed -n "s/^$1 //p"; }
user=$(of user) host=$(of host) hostkey=$(of key)
[ -n "$user" ] && [ -n "$host" ] && [ -n "$hostkey" ] || no 'devbox answered with something this cannot read.'

printf '%s\n' "$host $hostkey" >~/.ssh/known_hosts_devbox.new
mv ~/.ssh/known_hosts_devbox.new ~/.ssh/known_hosts_devbox

begin='# >>> devbox' end='# <<< devbox'
[ -e ~/.ssh/config.before-devbox ] || [ ! -s ~/.ssh/config ] || cp -p ~/.ssh/config ~/.ssh/config.before-devbox
cp -p ~/.ssh/config ~/.ssh/config.devbox-was
{
  cat <<ENTRY
$begin
Host devbox
  HostName $host
  User $user
  IdentityFile ~/.ssh/devbox_ed25519
  IdentitiesOnly yes
  UserKnownHostsFile ~/.ssh/known_hosts_devbox
  StrictHostKeyChecking yes
  ConnectTimeout 15
  ServerAliveInterval 15
  ServerAliveCountMax 3
  SendEnv COLORTERM
Match all
$end
ENTRY
  sed "/^$begin/,/^$end/d" ~/.ssh/config.devbox-was
} >~/.ssh/config.devbox-new
cat ~/.ssh/config.devbox-new >~/.ssh/config # as it is: it may be a link into someone's dotfiles
rm ~/.ssh/config.devbox-new
if ! why=$(ssh -G devbox 2>&1 >/dev/null </dev/null); then
  cat ~/.ssh/config.devbox-was >~/.ssh/config
  rm ~/.ssh/config.devbox-was
  no 'ssh does not read ~/.ssh/config with the entry of devbox in it, so the file is as it was. It said:' "$why" \
    'Mend the line it names, and get a new line from Settings, Your Mac: this one was used.'
fi
rm ~/.ssh/config.devbox-was

@LOGIN@
try=0
until devbox_login devbox; do
  try=$((try + 1))
  [ "$try" -lt 5 ] || no 'ssh devbox does not log in yet. It said:' "$said" "The entry in ~/.ssh/config is there: try ssh devbox again in a minute."
  sleep 2
done
echo "This computer can use it now: ssh devbox"

[ "$agents" = yes ] || exit 0
if [ -n "$devbox_asleep" ]; then
  echo "devbox sleeps. Wake it at $page, and this goes on by itself." >&2
  while [ -n "$devbox_asleep" ]; do
    sleep 3
    devbox_login devbox || true
  done
fi
bridge=$(mktemp)
ssh -o BatchMode=yes devbox mac bridge >"$bridge" </dev/null
DEVBOX_MAC_YES=1 bash "$bridge" install
rm -f "$bridge"
echo 'Your agents can use this Mac now, whenever it and devbox are both awake.'
