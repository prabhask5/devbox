---
name: qa-web
description: Check a web feature while you build it, by looking at it and using it in a real browser on phone and desktop, light and dark, in Chromium and WebKit, and fix what is wrong before the pull request. Use for every change that shows on a screen, and for a UI bug you were asked to fix.
---

# Seeing what you build

You can see: take a screenshot, then read the image file. A UI change that nobody looked at is not done.

Start the app with the `dev-stack` skill. `playwright-cli` drives the browser; its own skill has every command. Put pictures in `.qa/`, which git ignores and `qa clean` deletes.

## While you work

Keep one browser open on the page you are changing and look after each step, not at the end:

```bash
playwright-cli open http://localhost:3000/settings
playwright-cli resize 390 844 && playwright-cli screenshot --filename=.qa/now.png
```

Signing in, once: `playwright-cli state-save .qa/state.json`. Before you change an existing screen, keep a picture of how it was.

## When it works: the pages of this change

```bash
qa shots /settings /settings/devices --state .qa/state.json
```

It opens each path on a phone and a computer, by day and by night, in Chromium and in WebKit, the engine of every iPhone, and prints what a machine can tell: console errors, exceptions, failed requests, broken images, overflow, serious accessibility violations. The pictures are in `.qa/chromium/shots` and `.qa/webkit/shots`, and on DevRex, where the user looks at them and comments: what they mark comes to you as a message. Name the pages the change touches, and the others that use a component you changed, and take them again after each fix. A state that needs a click or data gets an address of its own (a demo mode, a query), or a picture of its own with `playwright-cli` and `devbox show`.

An app with many pages: `node ~/.claude/skills/qa-web/scripts/sweep.mjs <address> --crawl 30 --out .qa/all` follows its links (Codex: the script is in this skill's folder).

**Read the screenshots**, the phone's first, against the repository's design documents, tokens and neighbouring screens:

- text cut off, overlapping, wrapping badly; things that should line up and do not
- dark mode: unreadable text, a light box left over, invisible icons and borders
- empty, stuck loading, `undefined`, `NaN`, a key instead of a text
- what is under a notch, the home bar or a sticky header

**Use the feature** as a person would, with `snapshot`, `click`, `fill`, `press`: the result is on the screen, and still there after a reload. Then the ways it will really be used:

- empty, very long, emoji and `<b>` input; a double click on submit; back and reload halfway
- no data, one item, hundreds
- the server failing and the network gone: `route "**/api/**" --status=500`, `network-state-set offline`. There is a message and a way on, and nothing typed is lost
- the keyboard alone: order, visible focus, Escape, and focus comes back
- widths from 320 to 1920, and `set-reduced-motion reduce`

`playwright-cli console` and `requests` after each: an error there is a fault even when the screen looks fine.

## What you find

Fix it, and look again at the same place and at others that use what you changed. Fix the cause: one token or component often explains several faults. What would have caught it becomes a test in the repository's suite.

**Not a fix:** `overflow: hidden` over content that does not fit, a swallowed error, a longer timeout, a rule switched off, a visual baseline updated for a change nobody asked for.

A fault that was there before and has nothing to do with the change goes into the pull request as a line, not into the diff.

In the pull request, show it: `gh pr create … --attach './.qa/after.png#Settings on a phone'`, with the picture from before if the screen existed. Only invented data may be in a picture. Then `qa clean`.
