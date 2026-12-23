---
name: dev-stack
description: Run the application you are changing for real on this small machine — its backend in Docker (Postgres, Supabase, Redis, stand-ins for outside services), seeded data and a dev server — and leave nothing running afterwards. Use while developing, before testing a feature in the browser, an app or an API, to reproduce a bug, or when a repository has no local stack yet.
---

# A lean local environment

The real application, as close to production as matters for the change, on a backend that can be thrown away. Never a production or shared database, never real credentials.

**The machine is small** (its memory and disk are in devbox's machine instructions, agents included in them), and forgotten servers are what fills it. So start everything that stays running with `qa`, which refuses when there is no room, knows when a thing is ready, and stops it with all its children on `qa clean`, or by itself after two hours.

## Start only what the change needs

```bash
qa status                                                          # what runs already, what is free
qa start stack --stop 'pnpm stack:down' --needs 900 -- pnpm stack:up
pnpm dev:seed
qa start web --url http://localhost:3000 --needs 700 -- pnpm dev
```

- Find the commands in `docs/development.md`, `dev/README.md`, `package.json` and the compose files. Keys for local use are in the repository (`dev/**/dev.env`).
- A change to a component needs the dev server, not the database. A change to a query needs the database, not a browser. `docker compose up -d --wait db` starts one service.
- One heavy thing at a time: end the dev server before a production build, the browser before an emulator.
- No room? Stop what you no longer need. What another repository started is somebody else's work: leave it, and say that it is in the way.
- In a second worktree: `export COMPOSE_PROJECT_NAME=<repo>-<branch>`, so two copies never share a volume, and other ports.

## When a repository has no stack

Add a small one, in `dev/`, as part of the change: a `docker-compose.yml` with only what the app talks to; pinned, small images (`-alpine` where there is one); a `healthcheck` and a `mem_limit` for each service; Postgres with `shared_buffers=64MB`; `tmpfs` for data nobody keeps; ports on `127.0.0.1`; invented credentials in `dev/dev.env`. A seed that is the same every time and refuses any host but localhost. Scripts `stack:up` (`docker compose … up -d --wait`), `stack:down` (`… down -v`), `dev:seed`, and a section in `docs/development.md`.

An outside service becomes a small server in `dev/` that answers from redacted examples and can be told to fail, hang and rate-limit.

## Works here, works there

What differs between this machine and production is what breaks later. Use the production's versions of the runtime and the database. Before the last push of a change to the build, the configuration, the Dockerfile or the start-up, run what is shipped, not the dev server: the production build, or the image (`docker build`, then `docker run --rm` with an empty volume). The time zone, the locale, an empty cache and a first start without data are free to try: `TZ=Pacific/Auckland`.

## Leave nothing

`qa clean` when you are done, also when the work failed or you stop to ask: it ends everything this repository started, the browsers too, and deletes `.playwright-cli/` and what is in `.qa/`, but what was tried (`qa tried`) and the review. Then remove what you built that nobody needs (a second `node_modules`, `target/` in a copy), and check with `qa status` that the memory is back. What Docker made for this terminal (containers, networks, volumes, images it built) devbox removes once the terminal is closed and nothing of it runs; images you pulled are kept under a size limit. Only what you made: no `docker system prune`.
