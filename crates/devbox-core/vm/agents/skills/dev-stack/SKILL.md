---
name: dev-stack
description: Run the application you are changing for real — its backend in Docker (Postgres, Supabase, Redis, stand-ins for outside services), seeded data and a dev server — and leave nothing running afterwards. Use while developing, before testing a feature in the browser, an app or an API, to reproduce a bug, or when a repository has no local stack yet.
---

# A lean local environment

The real application, as close to production as matters for the change, on a backend that can be thrown away. Never a production or shared database, never real credentials.

Start everything that stays running with `qa`. It runs it here when there is room and else on a machine of GitHub's that this session has to itself, with the page or API of its `--url` on your localhost either way (more ports: `--open 8000`); it knows when a thing is ready, and stops it with all its children on `qa clean`, or by itself after two hours. On a machine only pages and APIs reach your localhost, not a database: seeds, migrations, `psql` and tests that talk to the stack go where the stack is, `qa run --on github -- pnpm dev:seed` when `qa status` says it is there.

## Start only what the change needs

```bash
qa status                                                          # what runs already, what is free
qa start stack --stop 'pnpm stack:down' --needs 900 -- pnpm stack:up
qa run -- pnpm dev:seed
qa start web --url http://localhost:3000 --needs 700 -- pnpm dev
```

- Find the commands in `docs/development.md`, `dev/README.md`, `package.json` and the compose files. Keys for local use are in the repository (`dev/**/dev.env`).
- A change to a component needs the dev server, not the database. A change to a query needs the database, not a browser. `docker compose up -d --wait db` starts one service.
- Use the usual ports and names: in a session of DevRex's localhost and Docker's names are yours alone.
- No machine any more (it goes after ten quiet minutes)? The next `qa` command gets a new one, and waits when GitHub has none free: start the stack again, which is why its seed is the same every time.
- When it all has to run here, one heavy thing at a time: end the dev server before a production build, the browser before an emulator.

## When a repository has no stack

Add a small one, in `dev/`, as part of the change: a `docker-compose.yml` with only what the app talks to; pinned, small images (`-alpine` where there is one); a `healthcheck` and a `mem_limit` for each service; Postgres with `shared_buffers=64MB`; `tmpfs` for data nobody keeps; ports on `127.0.0.1`; invented credentials in `dev/dev.env`. A seed that is the same every time and refuses any host but localhost. Scripts `stack:up` (`docker compose … up -d --wait`), `stack:down` (`… down -v`), `dev:seed`, and a section in `docs/development.md`.

An outside service becomes a small server in `dev/` that answers from redacted examples and can be told to fail, hang and rate-limit.

## Works here, works there

What differs between this machine and production is what breaks later. Use the production's versions of the runtime and the database. Before the last push of a change to the build, the configuration, the Dockerfile or the start-up, run what is shipped, not the dev server: the production build, or the image (`qa run -- docker build …`, then `docker run --rm` with an empty volume). The time zone, the locale, an empty cache and a first start without data are free to try: `TZ=Pacific/Auckland`.

## Leave nothing

`qa clean` when you are done, also when the work failed or you stop to ask: it ends everything this repository started, the browsers too, and deletes `.playwright-cli/` and what is in `.qa/`, but what was tried (`qa tried`) and the review. Then remove what you built that nobody needs (a second `node_modules`, `target/` in a copy), and check with `qa status` that the memory is back. What Docker made for this session (containers, networks, volumes, images it built) devbox removes with it; images you pulled are kept under a size limit. Only what you made: no `docker system prune`.
