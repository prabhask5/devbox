# site

Marketing site and blog

- GitHub: https://github.com/dev/site (private) · live: https://site.example.com
- Local: `~/code/site` · last activity 2026-09-20
- Languages (files): TypeScript 3, Markdown 2, Rust 1, Svelte 1
- Topics: svelte, static-site

> The marketing site: a landing page and a blog, statically built.

## Work on it

- Check it: `standards check` before a push, `standards wait` after it
- Start it: `pnpm dev`
- Look at it with the skill: `qa-web`

CI on `main`: passed.

## Open pull requests

- #12 Blog index (draft, CI failed, updated 2026-09-18)

## Open issues

- #9 Images are not lazy-loaded [bug, performance]
- #7 Rotate the deploy key, token: <redacted>

## What I decided or corrected here (latest first)

- 2026-09-14 No, never paginate the blog: one long page

## Stack

- **Node/JS** (pnpm): svelte, @sveltejs/kit, vite, vitest, typescript
- Scripts: `build` (vite build), `dev` (vite dev), `test` (vitest run)
- Dependencies: @sveltejs/kit, svelte
- CI: GitHub Actions (ci.yml)
- Agent instructions in the repository: CLAUDE.md

## Layout

```
.github/  (1 files: workflows/)
src/  (4 files: index.ts, lib.rs, nav.ts, routes/)
tests/  (1 files: rules.test.ts)
CLAUDE.md
README.md
package.json
pnpm-lock.yaml
```

## Current state

- Branch `main` tracking `origin/main` (1 ahead, 0 behind)
- Also checked out in `~/code/site-blog`: Branch `blog` (no upstream), clean
- Working tree: 1 changed file(s): `src/draft.ts`
- Stashes: 1 (latest: On main: an experiment set aside)

## Recent commits

- 2026-09-20 wip navigation, deploy with <redacted-key>
- 2026-09-19 (Robin) docs: how to build
- 2026-09-18 fix(nav): close the menu on route change
- 2026-09-10 feat: landing page
- 2026-01-01 first

You made 3 commit(s) here in the last 30 days (+22/-0 lines).

## TODO / FIXME (2)

- `src/index.ts:2 // TODO: debounce the resize handler`
- `src/index.ts:3 // FIXME: remove the test login, password=<redacted>`
