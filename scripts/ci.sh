#!/usr/bin/env bash
# Everything CI runs, locally.
#   scripts/ci.sh              every stage, in order
#   scripts/ci.sh go rust      only the named stages
# The stages are the jobs of .github/workflows/ci.yml, which calls this script, so a local run and CI are the same.
set -euo pipefail
cd "$(dirname "$0")/.."
source scripts/lib.sh
export GOFLAGS=-mod=readonly

# Tools that are not toolchain components run at these versions (see scripts/lib.sh for how).
GOLANGCI_LINT=github.com/golangci/golangci-lint/v2/cmd/golangci-lint@v2.15.0
STATICCHECK=honnef.co/go/tools/cmd/staticcheck@v0.8.2
DEADCODE=golang.org/x/tools/cmd/deadcode@v0.53.0
GOVULNCHECK=golang.org/x/vuln/cmd/govulncheck@v1.10.0
CARGO_DENY=0.22.1
CARGO_MACHETE=0.10.1

web_install() { pnpm -C web install --frozen-lockfile; }

# Every check of `static` runs, and the ones that failed are named at the end: stopping at the
# first meant one finding a push, and an agent fixing them one run at a time.
check() {
  local name=$1; shift
  step "$name"
  "$@" || failed+=("$name")
}
gofmt_clean() { local u; u=$(gofmt -l .); [[ -z $u ]] || { echo "$u"; return 1; }; }
boot_current() { web_install && scripts/build-boot.sh --check; }
# -test: the fakes of internal/sys and a few constructors exist for the tests, which count as their users.
# Code that neither a program nor a test reaches fails.
no_dead_code() { local d; d=$(go run "$DEADCODE" -test -filter 'devbox/(cmd|internal)/' ./...); [[ -z $d ]] || { echo "$d"; return 1; }; }

static() {
  local failed=()
  check "tests live in tests/"   scripts/check-tests-location.sh
  check "no secrets in the repo" scripts/check-secrets.sh
  check "repo hygiene"           scripts/check-hygiene.sh
  check "nothing personal"       python3 scripts/check-personal.py
  check "docs links"             python3 scripts/check-links.py
  check "boot screen is current" boot_current
  check "gofmt"                  gofmt_clean
  check "go vet"                 go vet ./...
  check "go mod tidy"            go mod tidy -diff
  check "golangci-lint"          go run "$GOLANGCI_LINT" run
  check "staticcheck"            go run "$STATICCHECK" ./...
  check "deadcode"               no_dead_code

  check "rustfmt"                cargo fmt --all --check
  check "clippy"                 cargo clippy --workspace --all-targets --locked -- -D warnings
  # licenses, bans and sources: the advisories are `advisories`'s
  check "cargo deny"             cargo_tool deny "$CARGO_DENY" check bans licenses sources
  check "cargo machete"          cargo_tool machete "$CARGO_MACHETE"

  check "prettier"               pnpm -C web run format:check
  check "eslint"                 pnpm -C web run lint
  check "tsc"                    pnpm -C web run typecheck
  check "knip"                   pnpm -C web run knip
  if [[ ${#failed[@]} -gt 0 ]]; then
    printf '\n\033[1;31mstatic: %d check(s) failed:\033[0m\n' "${#failed[@]}"; printf '  - %s\n' "${failed[@]}"
    return 1
  fi
}

# What the advisory databases say of the dependencies (Go's, RustSec's, npm's). They change without a
# commit: govulncheck and RustSec turned nine pull requests red in a month that changed nothing of
# theirs. So these run nightly, and on a pull request that changes the dependencies, whose fault a
# new advisory then is (tests/ci.toml).
advisories() {
  local failed=()
  check "govulncheck"   go run "$GOVULNCHECK" ./...
  check "cargo deny (advisories)" cargo_tool deny "$CARGO_DENY" check advisories
  check "pnpm audit"    pnpm -C web audit --prod --audit-level high
  if [[ ${#failed[@]} -gt 0 ]]; then
    printf '\n\033[1;31madvisories: %s\033[0m\n' "${failed[*]}"
    return 1
  fi
}

# Two packages at a time: several of them build and run the real programs, and the ones that
# measure time (wakes, idle) fail when the machine has nothing left for them.
go_() { step "go test"; go test -race -p 2 ./...; }

# --no-fail-fast: every test binary runs, so every failure is reported at once
rust() { step "cargo test"; cargo test --workspace --locked --no-fail-fast; }

# What moi needs of the library crates it embeds: they build with moi's
# toolchain, work through moi's host, bring nothing moi's policy refuses, and can be published.
compat() {
  local consumer=tests/compat/moi-consumer msrv
  msrv=$(sed -n 's/^rust-version = "\(.*\)"/\1/p' "$consumer/Cargo.toml")
  step "the library crates name moi's Rust ($msrv)"
  for crate in devbox-core devbox-sync devbox-context; do
    grep -qx "rust-version = \"$msrv\"" "crates/$crate/Cargo.toml" || { echo "crates/$crate/Cargo.toml: rust-version is not $msrv"; return 1; }
  done
  rustup toolchain install "$msrv" --profile minimal --no-self-update >/dev/null
  step "the library crates build with Rust $msrv"
  CARGO_TARGET_DIR=target/msrv cargo "+$msrv" check --locked -p devbox-core -p devbox-sync -p devbox-context
  step "moi's commands through moi's host, with Rust $msrv"
  CARGO_TARGET_DIR=$PWD/target/msrv cargo "+$msrv" test --locked --manifest-path "$consumer/Cargo.toml"
  step "no async runtime, HTTP crate or TLS stack; moi's majors"
  python3 scripts/check-compat-deps.py
  step "cargo deny (moi's policy, next to moi's dependencies)"
  cargo_tool deny "$CARGO_DENY" --log-level error --manifest-path "$consumer/Cargo.toml" --config tests/compat/moi-deny.toml check licenses bans sources
  # moi takes the crates from crates.io: they must package and build from the package alone.
  step "cargo publish (dry run)"; scripts/publish-crates.sh --dry-run
}

web() {
  step "web install"; web_install
  step "vitest";      pnpm -C web run test
  step "web build";   pnpm -C web run build
}

e2e() {
  step "web install"; web_install
  step "e2e";         scripts/e2e.sh
}

# Static release binaries in bin/. DEVBOX_RUST_TARGET (a linux musl triple, set per runner in CI) builds one
# architecture; without it the Go binaries are cross-compiled for both and `devbox` is built for this machine.
build() {
  local archs="amd64 arm64" target=${DEVBOX_RUST_TARGET:-} arch cmd
  case $target in
    "") ;;
    x86_64-*) archs=amd64 ;;
    aarch64-*) archs=arm64 ;;
    *) echo "unsupported DEVBOX_RUST_TARGET: $target"; return 1 ;;
  esac
  mkdir -p bin
  for arch in $archs; do
    for cmd in devbox-gateway; do
      step "go build $cmd linux/$arch"
      CGO_ENABLED=0 GOOS=linux GOARCH=$arch go build -trimpath -ldflags "-s -w -X main.version=${DEVBOX_VERSION:-$(git rev-parse --short HEAD)}" \
        -o "bin/$cmd-linux-$arch" "./cmd/$cmd"
    done
  done
  if [[ -n $target ]]; then
    step "cargo build devbox $target"
    rustup target add "$target"
    cargo build --release --locked -p devbox-cli --target "$target"
    cp "target/$target/release/devbox" "bin/devbox-linux-$archs"
  else
    step "cargo build devbox"
    cargo build --release --locked -p devbox-cli
    cp target/release/devbox bin/devbox
  fi
}

budgets() {
  rm -f target/budgets/measured.toml
  step "measure the gateway"
  go build -trimpath -ldflags "-s -w" -o target/budgets/devbox-gateway ./cmd/devbox-gateway
  go run ./tests/perf/gateway -gateway target/budgets/devbox-gateway
  step "measure SSH through the gateway"
  go run ./tests/perf/ssh
  step "measure the repo sync"
  cargo build --release --locked -p devbox-cli
  go run ./tests/perf/sync -devbox target/release/devbox
  step "measure the developer context"
  go run ./tests/perf/context -devbox target/release/devbox
  step "measure the devbox command"
  go run ./tests/perf/cli -devbox target/release/devbox
  # Process start-up and scheduling differ too much elsewhere for the numbers to mean the same.
  step "budgets"; BUDGETS_REPORT_ONLY=$([[ $(uname -s) == Linux ]] || echo 1) scripts/budgets.sh
}

# The gateway against the real OpenSSH server and the real Rex, in containers (tests/container).
# What devbox gives every agent in the VM: qa, and the skills with their scripts.
agents() {
  step "shellcheck";  shellcheck crates/devbox-core/vm/agents/skills/qa-mobile/scripts/android.sh tests/agents/live/*.sh
  step "qa and the skills"; python3 -m unittest discover -s tests/agents -v
}

container() {
  step "the gateway in front of real sshd and Rex"
  DEVBOX_CONTAINER_TESTS=1 go test -count=1 -v ./tests/container
}

stages=("$@")
[[ ${#stages[@]} -gt 0 ]] || stages=(static advisories go rust compat web e2e agents container build budgets)
for stage in "${stages[@]}"; do
  case $stage in
    static|advisories|rust|compat|web|e2e|agents|container|build|budgets) "$stage" ;;
    go) go_ ;;
    *) echo "unknown stage: $stage (static advisories go rust compat web e2e agents container build budgets)"; exit 2 ;;
  esac
done
printf '\n\033[1;32mall green\033[0m\n'
