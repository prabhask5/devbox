---
name: qa-cli
description: Check a command line tool, TUI, script, installer or daemon while you build it, by running it as its users will — piped and on a terminal, with wrong input, interrupted, on a clean machine in a container and on other distributions. Use for every change to a CLI, shell script, install.sh or service.
---

# Running what you build

Run the built program, not only its tests. **Never against this machine's own `/etc`, systemd, Docker, firewall or home** when the tool changes them: a throwaway home or a container, and the repository's own fixtures where it has them (`MOI_ROOT=… moi …`).

```bash
home=$(mktemp -d)
env -i HOME="$home" PATH="/usr/bin:/bin" TERM=xterm-256color ./target/debug/tool --help     # nobody's environment
docker run --rm -it --memory 512m -v "$PWD/target/debug/tool:/usr/local/bin/tool:ro" ubuntu:24.04 tool …     # nobody's machine
```

## What to try

- **The sentence in the README**, copied as it stands.
- **Wrong use:** no arguments, an unknown flag, a missing file, a directory, no permission, an empty and a huge file, spaces and a leading `-` in a name. The message says what to do next; errors go to stderr; the exit code is right (`echo $?`).
- **Piped and on a terminal:** `tool | cat`, `tool | head -1`, `tool </dev/null`, `NO_COLOR=1`, `--json | jq .`. No colour codes, spinner or question where nobody is.
- **Twice, halfway, at once:** the second run changes nothing it should not; `timeout -s INT 1 tool …` and `kill -9` leave nothing broken, and the next run goes on; two at the same time.
- **Without:** no network (`docker run --network none`), a program it calls missing, a full disk (`--tmpfs /data:size=1m`).
- **An upgrade:** the last release's configuration and state, opened by the new version.

## Looking at a terminal interface

A terminal is text you can read. `tmux` gives it a size, keys and a picture:

```bash
tmux -L qa new-session -d -x 80 -y 24 './target/debug/tool'
tmux -L qa send-keys Down Enter
tmux -L qa capture-pane -p            # what a person sees; -e keeps the colours
tmux -L qa resize-window -x 40 -y 12  # narrow: nothing overlaps or is lost
tmux -L qa kill-server
```

## Works here, works there

- **Distributions**, for anything that installs or calls system tools: `install.sh` and one real command in clean `ubuntu:24.04`, `debian:stable-slim`, `fedora:latest` and `alpine:latest` (no bash, no glibc), those that the README names. `qa run -- docker run --rm …`, so that the images need not fit here.
- **Shells:** a `#!/bin/sh` script runs in `dash`; `shellcheck` is clean.
- **macOS:** BSD `sed`, `date`, `tar` and bash 3.2 differ: `mac run …` (the `qa-mobile` skill has its rules).
- **A whole system** (systemd, a firewall, a reboot): a machine of GitHub's, `qa run --on github -- …`, which has root, systemd, Docker and KVM and is thrown away; a virtual machine on it where a reboot is part of the test.
- **arm64** is CI's.

A service: start it with `qa start`, stop it with TERM and see that it ends cleanly, then restart it and see that it goes on. `qa clean` at the end, and no container, image or temporary directory of yours left.
