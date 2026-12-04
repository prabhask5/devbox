# Web

A pnpm workspace with the one thing devbox shows in a browser: `gateway-ui`, the boot screen the gateway shows while the VM is not ready (sign-in, wake progress with an ETA, repo sync, errors). It is TypeScript and Preact, built by Vite, with no other UI framework, no web fonts and no request to any other origin.

The build is one HTML file with everything inlined, **committed** as `internal/gateway/boot.gen.html` and embedded into the gateway, so building or testing the gateway needs no Node. After changing anything here, rebuild it (below); CI fails when the committed build is stale.

The status the page reads from the gateway is typed by hand in `gateway-ui/src/status.ts`, to match `internal/gateway`: a change to one is a change to both.

```bash
pnpm -C web install
pnpm -C web test          # the Vitest suites in tests/web
pnpm -C web typecheck && pnpm -C web lint && pnpm -C web format:check
pnpm -C web --filter @devbox/gateway-ui run build && cp web/gateway-ui/dist/index.html internal/gateway/boot.gen.html
scripts/e2e.sh            # the browser scenarios and the visual comparison (tests/README.md)
```

## The look is fixed

Every screen is compared with a baseline screenshot in `tests/e2e/visual/` on each pull request ([tests/README.md](../tests/README.md)). A change that keeps the look (accessibility, speed, a state that has no screen yet) is welcome as it is; a change to the look carries the new baselines and says so.

What the design is, for when you add to it: dark only; one accent colour; system fonts; cards and inset-grouped lists, as on iOS; 44 px touch targets and 16 px inputs; safe-area insets through `env()`; inline SVG icons, no icon font. It works at 320 px wide, respects `prefers-reduced-motion`, and announces status changes through an `aria-live` region.

### Tokens

`gateway-ui/tokens.json` is the single source; the page gets it as CSS variables. `tests/web/tokens.test.ts` holds the values.

| Token                    | Value                             | Use                                       |
| ------------------------ | --------------------------------- | ----------------------------------------- |
| `bg` / `bg2`             | `#0b0d10` / `#101318`             | page / sheets and inputs                  |
| `card` / `card2`         | `#14181e` / `#1a1f27`             | lists and cards / pressed, menus          |
| `line` / `line2`         | `#242a33` / `#2e3540`             | hairlines / control borders               |
| `text` / `dim` / `faint` | `#e7e9ec` / `#9198a3` / `#5d6570` | primary / secondary / tertiary text       |
| `accent` / `accent-ink`  | `#7cc4ff` / `#06111c`             | buttons, links, progress / text on accent |
| `ok` / `warn` / `bad`    | `#5fd38d` / `#f2c14e` / `#ff6b6b` | success / waiting / errors                |
| `progress-from` / `-to`  | `#4aa3ff` / `#7cc4ff`             | the progress bar's gradient               |

Radii: cards 16, buttons and inputs 12, chips 99. The font stack leaves out `system-ui`, because Linux browsers map it to a different font than `sans-serif` and the baselines would differ.

## Things that are easy to get wrong

- **The boot screen gets its first state from the server**, as JSON in `<script id="devbox-boot">`, and everything after that from `/__devbox/events`. Elapsed times use the server's clock (`serverNow`), not the browser's.
- **Its layout does not jump.** The button row, the repo row and the footer are always in the layout, empty or not.
- **A background request must never wake the VM.** When the devbox sleeps, a request that is not a page load gets the gateway's 503; only a page load with a valid wake cookie, the sign-in form and `/__devbox/wake` start a wake.
- **Size is budgeted** (`budgets.toml`): 15 KB gzip for the boot screen.
