# Web

A pnpm workspace with the two things devbox shows in a browser. Both are TypeScript and Preact, built by Vite, with no other UI framework, no web fonts and no request to any other origin.

| Package      | What                                                                                                               | Built into                                                              |
| ------------ | ------------------------------------------------------------------------------------------------------------------ | ----------------------------------------------------------------------- |
| `gateway-ui` | the boot screen the gateway shows while the VM is not ready: sign-in, wake progress with an ETA, repo sync, errors | one HTML file with everything inlined, `internal/gateway/boot.gen.html` |
| `hub-app`    | the agents app: an installable PWA with sessions, live terminals, notifications, settings                          | `internal/hub/webapp/`                                                  |
| `shared`     | types generated from `contracts/`, the design tokens, the wake progress math both use                              |                                                                         |

The builds are **committed** and embedded into the Go binaries, so building or testing the gateway and the hub needs no Node. After changing anything here, run `scripts/gen.sh`; CI fails when the committed builds are stale.

```bash
pnpm -C web install
pnpm -C web test          # the Vitest suites in tests/web
pnpm -C web typecheck && pnpm -C web lint && pnpm -C web format:check
scripts/gen.sh            # rebuild what the Go binaries embed
scripts/e2e.sh            # the browser scenarios and the visual comparison (tests/README.md)
```

## The look is fixed

Every screen is compared with a baseline screenshot in `tests/e2e/visual/` on each pull request ([tests/README.md](../tests/README.md)). A change that keeps the look (accessibility, speed, a state that has no screen yet) is welcome as it is; a change to the look carries the new baselines and says so.

What the design is, for when you add to it: dark only; one accent colour; system fonts; inset-grouped lists, bottom sheets and a blurred tab bar, as on iOS; 44 px touch targets and 16 px inputs; safe-area insets through `env()`; an inline SVG line-icon set, no icon font. It works at 320 px wide, respects `prefers-reduced-motion`, and announces status changes through an `aria-live` region.

### Tokens

`shared/tokens.json` is the single source; both apps get it as CSS variables. `tests/web/tokens.test.ts` holds the values.

| Token                    | Value                                                                  | Use                                               |
| ------------------------ | ---------------------------------------------------------------------- | ------------------------------------------------- |
| `bg` / `bg2`             | `#0b0d10` / `#101318`                                                  | page / sheets and inputs                          |
| `card` / `card2`         | `#14181e` / `#1a1f27`                                                  | lists and cards / pressed, menus                  |
| `line` / `line2`         | `#242a33` / `#2e3540`                                                  | hairlines / control borders                       |
| `text` / `dim` / `faint` | `#e7e9ec` / `#9198a3` / `#5d6570`                                      | primary / secondary / tertiary text               |
| `accent` / `accent-ink`  | `#7cc4ff` / `#06111c`                                                  | buttons, tabs, links, progress / text on accent   |
| `ok` / `warn` / `bad`    | `#5fd38d` / `#f2c14e` / `#ff6b6b`                                      | idle and success / working / needs you and errors |
| `violet`                 | `#b69cff`                                                              | the Assistant tab only                            |
| agent colours            | claude `#e8916b`, codex `#8fd3c7`, opencode `#f2c14e`, shell `#9198a3` | agent badges                                      |

Radii: cards 16, buttons and inputs 12, chips 99, badges 10, sheets 22. The font stack leaves out `system-ui`, because Linux browsers map it to a different font than `sans-serif` and the baselines would differ.

## Things that are easy to get wrong

- **The boot screen gets its first state from the server**, as JSON in `<script id="devbox-boot">`, and everything after that from `/__devbox/events`. Elapsed times use the server's clock (`serverNow`), not the browser's.
- **Its layout does not jump.** The button row, the repo row and the footer are always in the layout, empty or not.
- **The app's terminal is tmux's.** The hub sends the screen as tmux has it, with ANSI styling; the app renders it with its own small renderer (`hub-app/src/ansi.ts`) and measures one character to tell the hub how many columns and rows fit.
- **A background request must never wake the VM.** When the devbox sleeps, the app's requests get the gateway's 503 and the app shows "asleep"; only the Wake button calls `/__devbox/wake`.
- **The service worker's cache is named after a hash of the build**, written into `sw.js` by the build. It never caches `/api/*` or `/__devbox/*`. A new hub deploy means a new hash, a new worker, and "Updated — tap to reload".
- **iOS**: notifications work only from the Home Screen app, permission can only be asked from a tap, every push must show a notification, and notifications cannot have buttons.
- **Size is budgeted** (`budgets.toml`): 15 KB gzip for the boot screen, 60 KB of JavaScript and 10 KB of CSS for the app, and a first render within a second on a mid-range phone.
