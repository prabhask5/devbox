#!/bin/sh
# Installs devbox (the command and the gateway) on a Linux server from a release,
# checksum-verified:
#   curl -fsSL https://get.prabhas.io/devbox/install.sh | sudo sh
# That is this file as it is in the repository, and installs the latest release. The copy attached
# to a release installs that release.
#   DEVBOX_VERSION       a release other than those (a tag such as v1.0.0)
#   DEVBOX_LIB_DIR       where releases go (default /usr/local/lib/devbox): each in releases/<tag>,
#                        the one in use linked as current. `devbox update` installs the next.
#   DEVBOX_INSTALL_DIR   where the devbox command is linked from (default /usr/local/bin)
#   DEVBOX_RELEASES_URL  where the releases are (default: the repository's on GitHub)
#   DEVBOX_BASE_URL      where the release's files are (default: under the releases)
set -eu

VERSION=''
REPOSITORY='prabhask5/devbox'

say() { printf '%s\n' "$*"; }
die() { printf 'install.sh: %s\n' "$*" >&2; exit 1; }

releases=${DEVBOX_RELEASES_URL:-https://github.com/$REPOSITORY/releases}
dir=${DEVBOX_INSTALL_DIR:-/usr/local/bin}
lib=${DEVBOX_LIB_DIR:-/usr/local/lib/devbox}

[ "$(uname -s)" = Linux ] || die "devbox runs on a Linux server (this is $(uname -s)). On your own computer you only need the SSH client: DevRex, your devbox's page, gives you the line to paste, in Settings, Computers."
case $(uname -m) in
  x86_64 | amd64) arch=amd64 ;;
  aarch64 | arm64) arch=arm64 ;;
  *) die "there is no build for $(uname -m): amd64 and arm64 are built." ;;
esac
command -v curl >/dev/null 2>&1 || die "curl is needed to download the release."
if command -v sha256sum >/dev/null 2>&1; then
  sum() { sha256sum "$1" | cut -d' ' -f1; }
elif command -v shasum >/dev/null 2>&1; then
  sum() { shasum -a 256 "$1" | cut -d' ' -f1; }
else
  die "sha256sum is needed to check the download."
fi

[ -d "$dir" ] && [ -w "$dir" ] || die "$dir cannot be written to: run this with sudo, or set DEVBOX_INSTALL_DIR."
mkdir -p "$lib/releases" 2>/dev/null && [ -w "$lib/releases" ] || die "$lib cannot be written to: run this with sudo, or set DEVBOX_LIB_DIR."

# With no version named, the latest release: its page is where /latest redirects to. With no
# release there yet, that is the list of releases.
version=${DEVBOX_VERSION:-$VERSION}
if [ -z "$version" ]; then
  latest=$(curl -fsSL -o /dev/null -w '%{url_effective}' "$releases/latest" 2>/dev/null) ||
    die "could not find the latest release at $releases/latest. Set DEVBOX_VERSION to a tag such as v1.0.0."
  case $latest in
    */tag/v*) version=${latest##*/} ;;
    *) die "there is no release yet. Set DEVBOX_VERSION to a tag, such as a release candidate." ;;
  esac
fi
base=${DEVBOX_BASE_URL:-$releases/download/$version}

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT INT TERM
say "Downloading devbox $version ($arch)…"
curl -fsSL "$base/SHA256SUMS" -o "$tmp/SHA256SUMS" || die "could not download $base/SHA256SUMS"
for program in devbox devbox-gateway; do
  name=$program-linux-$arch
  curl -fsSL "$base/$name" -o "$tmp/$name" || die "could not download $base/$name"
  want=$(awk -v name="$name" '$2 == name { print $1 }' "$tmp/SHA256SUMS")
  [ -n "$want" ] || die "SHA256SUMS of $version does not list $name."
  got=$(sum "$tmp/$name")
  [ "$got" = "$want" ] || die "the download does not match its checksum (expected $want, got $got). Nothing was installed."
  chmod 755 "$tmp/$name"
done

# The release in a directory of its own, next to the ones before it; then it is made current in
# one step, and the command linked to it, so a devbox that is running is never half a file.
release=$lib/releases/$version
rm -rf "$release.new"
mkdir -p "$release.new"
for program in devbox devbox-gateway; do cp "$tmp/$program-linux-$arch" "$release.new/$program"; done
# The release's checksums stay beside its programs: `devbox up` checks the devbox it sends into
# the VM against them.
cp "$tmp/SHA256SUMS" "$release.new/SHA256SUMS"
rm -rf "$release"
mv "$release.new" "$release"
ln -sfn "releases/$version" "$lib/.current.new"
mv -T "$lib/.current.new" "$lib/current" 2>/dev/null || { rm -f "$lib/.current.new"; ln -sfn "releases/$version" "$lib/current"; }
ln -sfn "$lib/current/devbox" "$dir/.devbox.new"
mv -f "$dir/.devbox.new" "$dir/devbox"
say "Installed $release ($("$dir/devbox" --version 2>/dev/null || echo "$version")); $dir/devbox runs it."
say "Next: run \`devbox up\`. It asks for what it needs and sets everything up."
