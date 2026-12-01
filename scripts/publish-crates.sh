#!/usr/bin/env bash
# Publishes to crates.io: the library crates moi embeds, in dependency order, and the command.
#   scripts/publish-crates.sh --dry-run        package and build all of them, publish nothing
#   scripts/publish-crates.sh <version>        publish the libraries; each must be at <version>
#   scripts/publish-crates.sh --cli <version>  publish devbox-cli; the workspace must be at <version>
# Publishing needs CARGO_REGISTRY_TOKEN. The libraries are published by
# the `publish-crates` stage on a `crates-v<version>` tag, the command by the `crate` stage after
# a final `v<version>` release (tests/ci.toml). The command is built against the libraries as they are on crates.io, so
# a change to them is published (a new `crates-v` tag) before the release that needs it.
set -euo pipefail
cd "$(dirname "$0")/.."
usage="usage: scripts/publish-crates.sh --dry-run | <version> | --cli <version>"

crates=(devbox-core devbox-sync devbox-context)
packages=()
for crate in "${crates[@]}"; do packages+=(-p "$crate"); done

if [[ ${1:-} == --dry-run ]]; then
  exec cargo publish "${packages[@]}" -p devbox-cli --dry-run --locked --quiet
fi

if [[ ${1:-} == --cli ]]; then
  version=${2:?$usage}
  # The command's version is the workspace's, which is the release's.
  sed -n '/^\[workspace\.package\]/,/^\[/p' Cargo.toml | grep -qx "version = \"$version\"" || {
    echo "Cargo.toml's workspace version is not $version: set it, commit, and tag again"
    exit 1
  }
  exec cargo publish -p devbox-cli --locked
fi

version=${1:?$usage}
for crate in "${crates[@]}"; do
  grep -qx "version = \"$version\"" "crates/$crate/Cargo.toml" || {
    echo "crates/$crate/Cargo.toml is not at version $version: set it, commit, and tag again"
    exit 1
  }
done
# One invocation: cargo orders the crates by their dependencies and waits for each to be
# available before the next is published.
cargo publish "${packages[@]}" --locked
