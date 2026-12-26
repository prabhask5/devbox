---
name: qa-backend
description: Check an API, database, job or integration change while you build it, against a real local Docker stack — the contract, permissions between users, bad input, repeated and concurrent calls, services failing, migrations over existing data. Use for every change behind the screen.
---

# Trying what you build behind the screen

Start only the services the change touches (`dev-stack` skill). Everything here goes to localhost; check the address before the first request.

Call it while you write it: `curl`, the app's own client, or a short script in `.qa/`. After each call look at three things: the answer, the database (`psql` with the stack's address), the logs (`docker compose logs --since 1m`, `qa logs web`).

When it works, go through what applies to the change:

| Area | Try |
|---|---|
| Contract | the good case; status and shape of each error; nothing internal in an error's text; what calls it today still works |
| Permissions | signed out, expired, **user B with user A's ids**, for every read and write; row-level security asked directly as each role, not only through the app |
| Input | missing, wrong type, empty, huge, negative, unicode, quotes, a date in another time zone |
| Twice | the same request again, and ten at once (`seq 10 \| xargs -P10 -I{} curl …`): no duplicate, no lost update |
| Failure | `docker compose pause` the database or queue in the middle of a call, then bring it back: a clear error in bounded time, nothing half-written, recovery without a restart |
| Outside services | the stand-in answers 500, 429, nonsense, or never |
| Migration | from the last release's schema with data in it, not from empty; a second time; the old version of the app on the new schema, if a deployment overlaps |
| Cost | `explain (analyze, buffers)` for new queries on a large seed; a query per row |

What breaks gets a test that fails because of it, with the real database where the fault is in the database, and then the fix. Never edit a migration that was released; add one.

Another person's data shown to the wrong one, or a secret in a log: tell the user at once, and do not describe it in public before it is fixed.

`qa clean` at the end.
