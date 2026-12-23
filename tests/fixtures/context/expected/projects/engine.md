# engine

An order book | matching engine

- GitHub: https://github.com/dev/engine
- Local: `~/code/engine` · last activity 2026-09-16
- Languages (files): Rust 3, Markdown 1

## Work on it

- Check it: `make test`

## What I decided or corrected here (latest first)

- 2026-09-16 Benchmark the matcher, and don't change its public types

## Stack

- **Rust** (workspace): serde, thiserror
- Makefile targets: test, bench
- Containers: Dockerfile

## Layout

```
crates/  (2 files: matcher/)
src/  (1 files: lib.rs)
Cargo.toml
Dockerfile
Makefile
README.md
```

## Current state

- Branch `main` tracking `origin/main` (in sync)
- Working tree: clean
- Local branches: `feature/levels` 2026-09-15, `main` 2026-09-08

## Recent commits

- 2026-09-08 An order book (#4)
- 2026-08-30 refactor: split the matcher into a crate
- 2026-01-01 first

You made 3 commit(s) here in the last 30 days (+16/-0 lines).
