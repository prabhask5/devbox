# The iPhone app

`ios/`, built, tested, signed and installed by standards ([its guide](https://github.com/prabhask5/standards/blob/main/docs/iphone.md)): no Xcode project, signing or key is in this repository. It shows and does what DevRex does in a phone's browser, over one connection to its address with one API token ([iphone-app.md](../iphone-app.md)), and works with any address where a DevRex answers.

| Folder | What |
|---|---|
| `ios/Core` | Everything without a screen, built and tested on Linux too: the shapes (`Model`, `Reading`), the one store (`DevRex`), what is read and when (`Topic`), what every button does (`Deed`), Connect (`Door`), a chat's and a terminal's lines (`ChatLine`, `Line`), Markdown (`Written`), the words (`Say`), what widgets show (`Glance`), what goes on (`Going`) |
| `ios/App/Frame` | What pages are made of and what floats over them: places, the bar, sheets, messages, the island, the lock, Connect, every button with its question, notifications |
| `ios/App/Screens` | The pages |
| `ios/App/Motion`, `Opening` | The mascot, the opening, sounds and haptics |
| `ios/Shared`, `Widgets`, `Notifications` | Colours and letters, widgets, controls, the Live Activity, and the service that opens a sealed notification |
| `ios/App/Demo` | The steps: every screen on an invented devbox. None of it is in the app that is installed |

**One store, one line.** `DevRex` (in `Core`) holds `GET /live` open while the app is in front, reads again what a change names, and gives each list its own property, so a page is drawn again only for its own part. The last answers are kept in the app's own folder, in no backup, and are what the app opens with. A stopped token (`401`) deletes them with everything else of that server.

**Nothing wakes devbox but a finger.** Opening the app, a page, a widget that is due and a timer only read. `POST /power/wake` is sent by *Power up* alone.

**Nothing is shown as done before the server says so.** A button waits with his eyes in it from 120 ms on, and takes no second press. What is shown at once (a switch, a tick, a pin, a message) goes back where it was when it was not done. No answer is neither: the app says so, reads the list again and sends nothing twice, but for a message, which the server knows by its id.

**The web app's passcode is typed each time**, goes with one request in its body, and is never kept or repeated. While that request is on its way its sheet cannot be closed, since calling it off would change nothing any more. The lock of the app is another thing: a passcode of the phone's own, kept as a slow salted hash in its Keychain, with Face ID before it. Whoever forgot it can start over from the lock after a wrong one: everything DevRex keeps on the phone is deleted, and it is connected anew with a token, so nothing behind the lock is ever shown by it. When it closes, the keyboard goes and the pages under it take no touch and no key: a terminal would otherwise go on taking what is typed. The island stays shut over it, and a link waits behind it.

**One number drives a wake.** Ring, fins, body and list of *Powering up* follow `(phase + part) / 5`, and those of a sleep `(phase + part) / 3`.

**Notifications come sealed** (§ DevRex, *An iPhone app that is closed*), and the notification service opens them on the phone. For a question it asks DevRex for the first two answers and puts them under it. What can't be opened names the app and says nothing else. A Live Activity can't be sealed, since iOS draws it; the app starts it with the words DevRex would send, and begins and ends none while it does not know how things stand.

**SwiftTerm draws the terminal**: an emulator is large, and that one is used by many, has the MIT license and reaches no network itself. What fingers do in it is the app's own (`TerminalScreen`).

`ios/App/Demo/World.swift` and `Contents.swift` are made of the tests' invented devbox (`ios/Tests/Core`).
