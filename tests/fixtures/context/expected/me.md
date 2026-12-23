# How I work

_Facts gathered automatically from my devbox. Times are UTC._

## Environment

- Devbox: Ubuntu 26.04 LTS, 4 vCPU, 8 GiB RAM; repositories in `~/code`; config in `~/dotfiles`
- Tools: git: git version <installed>; node: v24.1.0; pnpm: 12.23.0; rustc: rustc 1.100.0 (0ef1bc386 2026-08-04); gh: gh version 2.80.0 (2026-07-01)
- Git identity: Dev <dev@example.com>; pull.rebase true; default branch main; push.autoSetupRemote true

## Languages across my repositories (tracked files)

- Markdown: 6
- Rust: 4
- TypeScript: 3
- Svelte: 1

## Git habits (last 90 days)

- 6 commits on 6 active days across 2 repositories; average change 6 lines/commit
- Conventional-commit prefixes: 67% of commits
- Recent commit messages (style reference):
  - site: wip navigation, deploy with <redacted-key>
  - site: fix(nav): close the menu on route change
  - engine: feat: price levels
  - site: feat: landing page
  - engine: An order book (#4)
  - engine: refactor: split the matcher into a crate

## Coding agents

- Prompts in the last 90 days: claude 5, codex 2
- Repositories I use agents on most: site (4), engine (2)

## Editor

- code-server; theme GitHub Dark, JetBrains Mono 13px, tab size 2, format on save on (default formatter esbenp.prettier-vscode), autosave onFocusChange
- Extensions: esbenp.prettier-vscode, rust-lang.rust-analyzer, svelte.svelte-vscode
