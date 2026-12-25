# DevRex

`web/devrex`, `internal/site`, `internal/gateway/dev.go`. DevRex is devbox's own app: its sessions, terminals and docs in a browser, on a computer and on a phone. The gateway serves it at an address of its own.

- **Its address** is in `dev.json` in `/etc/devbox` (`{"v":1,"host":"dev.example.com"}`), looked at every 2 s like the rest of the configuration. Without the file the gateway serves the editor alone. *A file of its own and not a key of `gateway.toml`, so that the release before reads its configuration as this one leaves it.* No request at this address wakes the VM or counts as activity; `/__devbox/*` answers there as everywhere, and `/api/*` is kept for the API.
- **The app is embedded** (`internal/site/app.gen`, built by `pnpm -C web run build:app` and committed, as the boot screen is). One page answers at every path and finds out by itself what to show. Files have names of their own content's hash and are kept by browsers for good; the page is asked for again each time. A file of another release is a 404 and never the page, which a browser would run as a script. The page's policy lets it load only its own files and talk only to its own address.
- **One app, two layouts** (`App.tsx`): up to 760 px it is the phone's, with a bar at the bottom and pages that push over each other; wider, it has a sidebar. A page is a component that gets both from one place (`useUi().phone`).
- **State** (`store.ts`): what the app knows, by parts. A part that was never read is absent, and its page shows its own shape until it is there. Components follow one part each, so a new reading of the memory draws the ring and nothing else.
- **`Backend`** (`backend.ts`) is all the app knows of where its data comes from and where its acts go. Every act shows its result at once; one that is refused is put back and said.
- **Motion** (`motion.ts`): what changes in a list glides (`useFlip` compares the places before and after, and leaves the moving to the browser), what comes condenses in, what goes slides away while it is still drawn (`usePresence`). Transforms, opacity and filters only, so that nothing is laid out again on each frame. A long list draws the cards near the screen only. With reduced motion everything is in its place at once.
- **The machine** (`mech/`): DevRex, the mascot, is one SVG rig. A clip is a pure function of its time to a pose, so any frame can be drawn by itself; between two equal poses nothing is touched, which is most of the time. While the VM wakes, the clip follows the real wake and nothing else.
- **The terminal** (`pages/terminal.tsx`) is xterm.js. On the website the graphics card draws it, where there is one; the phone's few cells are drawn by the browser.

## Demo mode

`/demo` is the app itself with a backend of invented work in the page (`demo/world.ts`), open to anyone. It is a way to see every screen, state and transition, and what the browser tests go through.

- **On and off**: opening `/demo` turns it on in that browser until *Exit* in the bar at the top, or for a day. While it is on, every other page opens as its twin under `/demo`.
- **Show…** lists everything DevRex can look like (`demo/moments.ts`). A moment sets the invented world, goes to a page and presses what a person would press: it plays the app, never a copy of it. The arrows go from one to the next, *Slow* plays at a quarter of the speed, and `#<name>` in the address opens one.
- **A new screen, state or transition gets a moment** in the same change. `tests/e2e/demo.spec.ts` plays all of them to their end in Chromium and in WebKit at a phone's size, and fails on any error in the console and on a page wider than its screen.
