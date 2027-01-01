# What moves in DevRex

Everything is drawn from the time alone, stops while it is not seen, and stands still with Reduce Motion.

## Him

`Rex(state, cam:, u:, at:, presses:, floor:, turns:, feels:, onNext:)`. Give it a frame; it is clear around him. Keep the same view while `state` changes: he goes over into the next one from wherever he is, and a new view is a new mascot.

| State | When |
|---|---|
| `.watch` | Nothing needs anybody |
| `.work` | Agents are at work |
| `.alert` | Something asks. Amber |
| `.confirm` | Answered. Goes on to `.watch` |
| `.no` | Refused, a wrong passcode. Coral. Goes on to `.keys` |
| `.off` | devbox sleeps: his chin is down, his eyes are two closed lines, he breathes |
| `.boot` with `u` | It wakes: (phase + part) / 5 |
| `.ready` | It is there. Goes on to `.watch` |
| `.down` with `u` | It goes to sleep: he sits, drowsy, his eyes half open to the end. Goes on to `.off` |
| `.fault` | It did not wake, an agent stopped. Coral |
| `.keys` with `at`, `presses` | The keypad: he looks at the key that was pressed |
| `.scan` | Face ID looks |
| `.walk`, `.way` | A wait of more than 4 seconds |
| `.land` | Somebody tapped him |
| `.done` | Everything is answered |

The empty pages, with `cam: .scene`: `.bays` no session, `.nut` nothing runs, `.pads` no agent, `.prompt` no terminal, `.clock` nothing by itself, `.lamps` nobody is waiting, `.drawer` no artifact, `.search` nothing found, `.press` an artifact is written, `.belt` no changes, `.plug` no connection, `.signal` no signal, `.moon` asleep, `.key` the lock and the passcode, `.ticket` tokens, `.devices` devices, `.camera` no screens, `.sweep` the bin or History is empty, `.handshake` Connect, `.lost` nothing is there.

Cameras: `.perch` over the first card of Home and the keypad (`floor: false`), `.ring` in the ring of a wake, `.hurt` with a fault, `.island` and `.bust` small, `.scene` for the empty pages, `.hero` alone.

`RexPicture.image(.watch, cam: .bust, size:, scale:, night:)` is a still picture of him for a widget, the island or the Lock Screen. Ask for it with `await` in the app and keep it in the shared folder: a widget has no time for the model.

## The opening

`Opening(begins:end:)` lies over the page. `begins` at 1.98 s: bring the page from scale 1.16 to 1 in 0.62 s. `end`: take it away.

`.door(isOpen)` on a page: it comes through the shape of his eye (unlocked, Ready, connected).

## To hear and to feel

`Feel.play(.tap, .latch)`. `Feel.ready()` once, while the opening runs (it does that itself). `Feel.sounds` and `Feel.haptics` are the two switches of Settings. What goes with what is in the board's table of movements.

## How it is made

`Maths`, `Pose`, `Acts` (each state as a function of its time), `Habits` (how long, what follows, what is felt), `Shapes`, `Tree`, `RexBody`, `Props` (the things of his scenes), `Life` (his weight, his tail, the change from state to state), `Air` (light and camera) and `FilmPath` are plain Swift without a framework of Apple's: they can be compiled and looked at on any computer. `Rex.metal` draws what they say, `RexStage` holds what all pictures share, `RexCanvas` is one picture of him. He is about 34,000 triangles in two calls, and nothing new is made while he moves but what Metal itself asks for.

A new state: its name in `RexState`, its function in `Acts`, a line in `Habits`.
