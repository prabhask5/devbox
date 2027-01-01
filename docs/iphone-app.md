# What an iPhone app needs

The address of your DevRex and an API token, and nothing else. Everything below is under `https://dev.<domain>/api/v1`; every route with its shapes is at `/api/v1/openapi.json`, and in [openapi.json](openapi.json) here. A sign-in in front of DevRex has to leave out `/api` only (and `/demo`, if you want it).

## Connect

1. `GET /instance` needs no token. It says that this is a DevRex (`"name": "DevRex"`), its release, and whether a passcode was ever chosen (`configured`). Anything else than JSON means that something in front of DevRex covers `/api`.
2. The token is made in *Settings, API tokens*, where it is shown once beside the address, each with a button that copies it. Send it with everything: `Authorization: Bearer dr_…`. It does not run out, and is stopped in the same place. Keep it in the Keychain.
3. `GET /me` tells whether it is good: `200`, or `401` when it is not known or was stopped.

## Asleep and awake

devbox sleeps while nothing runs, and what is on it sleeps with it. `GET /power` says how it stands (`awake`, `asleep`, `waking`, `stopping`), and how far a wake or a sleep is.

- While it sleeps, the lists (`/sessions`, `/artifacts`, `/history`, `/load`, `/agents`, `/repos`) answer what they said last, with the time that was true in `X-Devbox-As-Of`, in milliseconds. Show it as old. What was never asked for is `503` with the code `asleep`.
- `POST /power/wake` wakes it. **Only for a person's own press**: an app that wakes it by itself keeps it awake for nobody. Watch `/power` for the phases.
- `sleeps` in `/power` is the moment it goes to sleep, a minute before it does. `POST /power/stay` calls that off, and says in `kept` whether it did; with `?sleeps=` it means only the sleep announced for that moment, and is safe to send late.

## Hear of changes in real time

`GET /live` stays open and answers with [server-sent events](https://html.spec.whatwg.org/multipage/server-sent-events.html):

```
event: ready
id: 1204
data: {"n":1204,"line":"6f0c…","again":true}

event: change
id: 1205
data: {"n":1205,"k":"session","v":"s-2f1","names":["sessions","sessions/s-2f1"]}

: beat
```

- `ready` comes at once, then a `change` for whatever changes. Its `names` are the paths to read again, with what is under them.
- Keep the last `n`. Connect again with `?after=<n>`, and what was missed is told first. `"again": true` in `ready` means that nothing was: the first time, and after an hour away. Then read everything you show.
- A line that begins with `:` says only that the connection lives. It comes every 20 seconds: after 45 seconds of nothing at all, take the connection for dead.
- When it ends, connect again after 1 second, then 2, 4 and so on up to 30, and at once when there is signal again or the app is opened.
- Hang up when the app has been in the background for 30 seconds.
- A stream whose token is stopped ends at once. Connecting again then answers `401`: ask for a new token.
- `PUT /live/{line}` with `{"look": "/sessions/s-2f1"}` says what is on the screen, and no notification is sent about that; an empty `look` says that nobody looks.

`URLSession.bytes(for:)` reads it line by line. Give the request a `timeoutInterval` of 45 seconds: it counts from the last byte.

## A session

- `GET /sessions` has the open ones: what each does (`run`, `need` where it asks, `sleep` until its plan's limit is over, `idle`, `fail`, `stop` where its program ended), and in `ask` what it asks. `POST /sessions/{id}/answer` answers it, with the labels chosen or own words, a list for each question.
- `GET /sessions/{id}/chat` is a WebSocket. First `{"chat": …}`, the whole conversation; then `{"item": …}` for one that is new or changed, `{"more": {"id", "text"}}` for words added to it, `{"drop": "<id>"}`, and `{"meta": …}` for the rest: the to-dos, the files, the model.
- `POST /sessions/{id}/messages` says something. Its `id` is made on the phone, so sending it again says nothing twice. Pictures go first, each with `POST /uploads`, whose answer goes into `images`.
- `GET /sessions/{id}/terminal?cols=80&rows=40` is a WebSocket too. From devbox come bytes: a first byte `1` before the whole screen, `0` before what is printed. To it go the keys as bytes, and `{"size": [cols, rows]}` as text when the size changes. `{"ended": true}` as text is its end.
- Both take the token in the same header as everything else.
- `POST /sessions` begins one: the agent, the repository, the branch, the model and its effort. Which models an agent has, with their versions and efforts, is in `GET /agents`.
- `GET /sessions/{id}/closing` says what closing would lose. Show it before `DELETE /sessions/{id}`.

## Notifications

While the app is closed it is reached through the standards dashboard it was installed from, which has Apple's key. On DevRex's server there is nothing to set up. The app asks that dashboard for an address (*iPhone apps* in [its guide](https://github.com/prabhask5/standards/blob/main/docs/iphone-app.md)), for `push_key` of `GET /instance` as the sender, and gives it to DevRex:

```
POST /push/app
{"endpoint": "https://<dashboard>/hooks/apps/push/<43 signs>", "kind": "device",
 "keys": {"p256dh": "…", "auth": "…"}, "wants": ["needs", "system", "power"]}
```

- Send it at each launch. The last one counts, whole. `keys` are the app's own, as a browser's subscription has them. `wants` are the kinds that *Settings, Notifications* has; left out, all. It belongs to the API token it came with, and goes with it.
- `DELETE /push/app` with `{"endpoint": "…"}` forgets it: that is *On this device*, switched off. `rings` in `GET /tokens` says whether an app is notified, as it does of a device in `GET /devices`.
- `POST /push/test` is *Send a test*, with the page's own answers: `200`, `409` where notifications are off or the phone is not known any more, `502` where it was not taken. `POST /push/app/test` sends the same and says what became of it: in `removed` are the addresses the dashboard did not know any more, for which the app asks for others. Both are `429` within 5 seconds of the last one.
- What comes, and when, follows the settings, as for a browser. What the app says it shows (`PUT /live/{line}`) and what was pressed in it are not sent to it.

What comes is sealed as Web Push is (`aes128gcm`, RFC 8291). The app's notification service opens it: `title` and `body`, the words a browser gets; `url`, the page it leads to; `kind`, which is `category` and `thread` too; `level`, as iOS names it, where a question of an agent's and a sleep that can still be stopped are `time-sensitive`; and `about`: a later one about the same takes its place. A tap on `/devbox?sleeps=<ms>` calls `POST /power/stay?sleeps=<ms>`.

**A session on the lock screen.** The type is `DevRexActivityAttributes`, with `{"what": "session", "about": "session:s-2f1", "url": "/sessions/s-2f1"}`. The content state, whole each time:

```json
{"state": "run", "title": "Fix the login", "text": "Running tests", "done": null, "started_at": 1798700400, "ends_at": null, "version": 1798700460000}
```

`state` is the session's, or `ended` for one that was closed. Read the times as `Int`, not as `Date`, and leave out what has no higher `version` than what is shown. An activity the app starts is registered with `"kind": "activity"` and its `about`, without `keys`; from then on DevRex sends what changes, and the end once the agent rests (`idle`, `fail`, `stop`). With `"kind": "activity_start"`, the push-to-start token's address, DevRex starts one when an agent begins to work. This alone is not sealed.

## When something goes wrong

Every failure is `{"error": {"code": "…", "message": "…"}}`: a word to act on, and a sentence that can be shown as it is. `429` and `503` come with `Retry-After`, in seconds: ask again no sooner.

| Code | Status | What to do |
|---|---|---|
| `sign-in` | 401 | the token is not known or was stopped: ask for another |
| `refused` | 401, 403, 409 | it is not to be: the message says why, and trying again changes nothing |
| `wrong` | 400 | the request is not what this route takes |
| `needs_proof` | 403 | it takes the passcode: ask for it, and send the same again with it ([below](#what-takes-the-passcode)) |
| `wrong_passcode` | 403 | not that one. The token is still good: ask again |
| `no_passcode` | 409 | there is none yet: it is chosen in DevRex first |
| `gone` | 404 | it is not there, or not any longer |
| `wait` | 429 | wait as long as `Retry-After` says. For a passcode, `wrong` says whether this one was looked at and was wrong, or was not looked at |
| `asleep` | 503 | devbox sleeps: show what you have, and offer to wake it |
| `line` | 502, 503 | devbox did not answer, or DevRex cannot look up who asks just now: try again later, as with no answer |

Nothing that changes something is kept for later: with no signal, show that it was not done and offer to try again.

## What takes the passcode

Who may come in is no token's to say by itself: a token may lie in a script. With DevRex's passcode, typed each time and sent with that very request, it can:

```json
{"name": "Watch", "proof": {"passcode": "135790"}}
```

| | |
|---|---|
| `POST tokens`, `DELETE tokens/{id}` | make or stop a token. Your own has `this` in `GET tokens` |
| `POST devices`, `DELETE devices/{id}` | a link that lets one more device in, or sign one out |
| `DELETE auth/passkeys/{id}` | remove a passkey |
| `PUT auth/passcode` | change the passcode: the new one is `passcode`, the one there is goes into `proof`. Nobody is signed out |
| `POST auth/passcode/check` | whether it is the right one: the proof alone |
| `POST auth/out` | sign out: it stops your token |
| `POST auth/out/everywhere` | sign out every browser. Tokens go on working |

- It goes into the body and nowhere else, also with `DELETE`. Never keep it, and never send such a request a second time by yourself: a second one makes a second token.
- `digits` of `GET settings` is how many digits to draw.
- Wrong ones count together with everybody's. After five, none is looked at for 30 seconds, then for twice as long each time, up to an hour. What needs no passcode goes on meanwhile.
- `proof` in `GET instance` says that this DevRex takes it. Without it, it is an older one, which refuses these to every token.

## What a token may not do

With the passcode either: sign a browser in, add a passkey, open the editor, or take a browser's notifications (`refused`). Those are done in DevRex.
