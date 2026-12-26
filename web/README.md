# Web

A pnpm workspace with the one thing devbox shows in a browser: `devrex`, DevRex, the app at `dev.<domain>` and the page the editor's address shows while there is no editor to show. It is TypeScript and Preact, built by Vite, with no other UI framework and no request to any other origin.

The build is **committed** as `internal/site/app.gen/` and embedded into the gateway, so building or testing the gateway needs no Node. After changing anything here, rebuild it (below); CI fails when the committed build is stale.

The shapes of the API are typed by hand in `devrex/src/types.ts`, to match `internal/devapi`: a change to one is a change to both.

```bash
pnpm -C web install
pnpm -C web test             # the Vitest suites in tests/web
pnpm -C web typecheck && pnpm -C web lint && pnpm -C web format:check
pnpm -C web run build:app    # rebuilds the committed app
pnpm -C web e2e              # the browser scenarios (tests/README.md)
```

How it is made is in [ARCHITECTURE.md § DevRex](../docs/architecture/devrex.md). What to know before a change:

- **A new screen, state or transition gets its moment in the demo** (`devrex/src/demo/`) in the same change: `/demo` is how a person sees all of DevRex, and what the browser tests play.
- **Two themes, one set of names**: colours, sizes and times are the variables of `devrex/src/styles/`, by night and by day. Nothing sets a colour of its own.
- **Only transforms, opacity and filters move.** Whatever makes the browser lay out the page on each frame is a bug, and so is what moves while nothing happens.
- **With reduced motion everything is in its place at once.**
- **Nothing the page does by itself wakes the devbox.** Only a press does.
- **Size is budgeted** (`budgets.toml`).
