// The journeys through DevRex. Each is one story, told in the order somebody would live it, and what
// is done in it stays done. Together they show every page, state, message and movement there is:
// whoever adds one adds it to the story it belongs to (tests/e2e/journeys.spec.ts says what no
// journey shows). A journey has four to eight parts, and each sentence has to fit into two lines of
// the bar. After a change, its length is measured again (tests/e2e/lengths.ts).
import { plays } from "../opening.ts";
import type { PowerNote } from "../types.ts";
import { keepAsApp, newVersion } from "../ui/notices.ts";
import { unsay } from "../ui/slip.tsx";
import { clock } from "../text.ts";
import { notes, plan } from "./artifacts.ts";
import { CHANGES, NONE } from "./chats.ts";
import { find, having, its } from "./hand.ts";
import type { Does, Find, Journey } from "./hand.ts";
import { pasted } from "./shots.ts";
import {
  Going,
  MIN,
  appears,
  asking,
  breathes,
  failed,
  fixes,
  planned,
  scene,
  works,
  writes,
} from "./story.ts";
import { history as archive, load, now, sessions, settings } from "./world.ts";
import type { World } from "./world.ts";

const narrow = matchMedia(
  "(max-width: 899px), (max-width: 999px) and (max-height: 500px) and (pointer: coarse)",
).matches;
const does = (f: (w: World) => unknown): Does => ({ then: f });
const see = (what: Find): Does => ({ see: what });
const tap = (what: Find, among?: string): Does =>
  among === undefined ? { tap: what } : { tap: what, among };

/** One of the places of the bar, or of the sidebar. */
const place = (path: string): Does =>
  narrow ? tap(`.tab[data-p="${path}"]`) : tap(`.nav[href="${path}"]`);
const back: Does = tap(narrow ? ".view:not(.push-out) .detailh .bk" : ".hd .bk");
/** Out of a session or an artifact, to its list. */
const leave = (path: string): Does => (narrow ? back : place(path));
const HOME = place("/");
const SESSIONS = place("/sessions");
const ARTIFACTS = place("/artifacts");
const HISTORY = place("/history");
const SETTINGS = place("/settings");
const filter = (name: string): Does => tap(name, ".fl");
/** A row of Settings, by its name. */
const row = (name: string): Does => tap(() => find(new RegExp(`^${name}`), ".list9"));
const inRow = (name: string, button: string): Does => tap(its(".srow", name, button));
const session = (name: string): Does => tap(having(narrow ? "button.row" : "button.sc", name));
const FAB = tap(narrow ? ".fab" : having("button.btn", "New session"));
const shut: Does = does(() => {
  dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" }));
});
const visit = (to: string): Does =>
  does((w) => {
    w.anew(to);
  });
const go = (to: string): Does =>
  does((w) => {
    w.ui()?.go(to, "push");
  });
/** On a phone the artifact is one of three views. */
const view = (name: "Chat" | "Terminal" | "Artifact"): Does => tap(name, ".tog");
const shows = (block: string): void => {
  document
    .querySelector(`.artifact [data-b="${block}"]`)
    ?.scrollIntoView({ block: "center", behavior: "smooth" });
};
/** To the top as a thumb brings it there, by the journey's own clock. */
const up = async (what: string): Promise<void> => {
  const e = document.querySelector(what);
  if (e === null) return;
  const from = e.scrollTop;
  const began = performance.now();
  for (let p = 0; p < 1; await new Promise((go) => requestAnimationFrame(go))) {
    p = Math.min(1, (performance.now() - began) / 600);
    e.scrollTop = from * (1 - p) ** 3;
  }
};
const block = (id: string, more = ""): string => `.artifact [data-b="${id}"] ${more}`.trim();
/** Opens an element of an artifact to write in it. */
const edit = (id: string): Does[] =>
  narrow ? [tap(block(id)), tap("Edit", block(id, ".tapbar"))] : [tap(block(id))];
const comment = (id: string, text: string): Does[] => [
  see(block(id)),
  ...(narrow
    ? [tap(block(id)), tap("Comment", block(id, ".tapbar"))]
    : [does(() => document.querySelector(block(id))?.classList.add("hov")), tap(block(id, ".cb"))]),
  { type: block(id, ".cm textarea"), text },
  tap(block(id, ".cm .btn.p")),
];
const blurs = (id: string): Does =>
  does(() => {
    document.querySelector<HTMLElement>(block(id, "textarea"))?.blur();
  });
const enter = (selector: string): Does =>
  does(() => {
    document
      .querySelector(selector)
      ?.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
  });

export const journeys = (): Journey[] => {
  const going = new Going();
  const until = (): boolean => going.on === 0;
  const run = (f: (w: World) => Promise<void>): Does =>
    does((w) => {
      going.run(() => f(w));
    });
  return [
    {
      id: "start",
      name: "The first evening",
      says: "A passcode, an agent, and its first session.",
      first: (w) => {
        w.fresh({ seen: 0, power: { state: "unknown", since: 0 } });
      },
      steps: [
        {
          part: "The opening",
          says: "The eye of its icon goes on, and one goes in. A tap skips it.",
          do: does(() => {
            void plays();
          }),
          until: () => document.querySelector(".opening9") === null,
        },
        {
          says: "Before its server answers the first time, DevRex is on his way to work.",
          do: [
            { wait: 2600 },
            does((w) => {
              w.set({
                seen: now(),
                power: { state: "awake", since: now(), after: 5 * MIN },
                gate: { is: "setup" },
              });
            }),
          ],
        },
        {
          part: "A passcode",
          says: "Nobody has chosen a passcode yet. The server prints a link for that.",
          do: [
            tap(/devbox passcode/),
            { wait: 700 },
            does((w) => {
              w.set({ gate: { is: "first" } });
            }),
          ],
        },
        {
          says: "Six digits, or more. The last one sends it: there is no button.",
          do: [tap("Longer"), { pad: "4826153" }],
        },
        { says: "Once more, to be sure. A finger slips at the end.", do: { pad: "4826154" } },
        {
          says: "Two different ones: the dots shake, and it begins again.",
          do: [{ pad: "4826153" }, { pad: "4826153" }],
        },
        {
          part: "A passkey",
          says: "A passkey is offered once. It is never needed.",
          do: tap("Add a passkey"),
        },
        {
          part: "The phone",
          says: narrow
            ? "It asks whether it may knock when an agent needs you."
            : "A code that signs your iPhone in, for its camera.",
          do: tap(narrow ? "Allow notifications" : "Later"),
        },
        {
          part: "Nothing there yet",
          says: "Home, before anything ran. An empty page says what will be on it.",
          do: SESSIONS,
        },
        { says: "Every bay is free. The other lists wait as well.", do: filter("Running") },
        { says: "He has a nut to play with.", do: filter("Needs you") },
        { says: "A board of lamps.", do: filter("Agents") },
        { says: "Three pads, for three agents.", do: filter("Terminals") },
        { says: "A prompt that nobody typed at.", do: filter("Scheduled") },
        { says: "And a clock with nothing to ring for.", do: ARTIFACTS },
        { says: "No artifact has been printed.", do: HISTORY },
        {
          says: "And the archive is empty.",
          do: [
            { wait: 600 },
            does((w) => {
              w.settings({ passkeys: [] });
            }),
            SETTINGS,
            row("Passcode"),
            { wait: 1100 },
            back,
            row("API tokens"),
            { wait: 1100 },
            back,
            row("Connections"),
            { wait: 1100 },
            back,
          ],
        },
        {
          says: "No key, no token, no plug. The first repository comes by itself.",
          do: [
            does((w) => {
              w.settings({ repos: [] });
            }),
            row("Repositories"),
            { wait: 1500 },
            does((w) => {
              w.settings({ repos: settings().repos });
            }),
            { wait: 700 },
            back,
            row("Agents"),
          ],
        },
        {
          part: "An agent signs in",
          says: "No agent is signed in. It signs in on devbox, and its questions come here.",
          do: inRow("Claude Code", "Sign in"),
        },
        { says: "First, how you pay for it.", do: [{ wait: 900 }, tap(/^A subscription/)] },
        {
          says: "Its page opens in the browser, and gives a code to bring back.",
          do: [
            { wait: 1000 },
            { type: "Paste the code here", text: "FAKE-code-from-the-page" },
            tap("Go on"),
          ],
        },
        {
          says: "Signed in. A handshake, and its models are there.",
          do: { wait: 2600 },
        },
        {
          part: "The first session",
          says: "Now something to do. The button that starts it is always there.",
          do: [back, SESSIONS, FAB],
        },
        {
          says: "What it should do, in which repository, with which model.",
          do: { type: ".nw .prompt", text: "Make the Sessions list scroll at 120 fps." },
        },
        { says: "It gets a copy of the repository of its own.", do: tap("Start") },
        { says: "It is in its bay, and at work.", do: session("Make the Sessions list") },
        {
          says: "What it reads, writes and runs shows as it happens.",
          do: run((w) => works(w, w.store.state.sessions?.[0]?.id ?? "")),
          until,
        },
        { says: "Done. That was the first evening." },
      ],
    },
    {
      id: "morning",
      name: "What needs you",
      says: "Answer three agents from the first page, and look at devbox.",
      first: (w) => {
        w.hide("sessions", "load");
      },
      steps: [
        {
          part: "The first page",
          says: "A page has the shape of what is coming. If that takes long, he fetches it.",
          do: [
            { wait: 1500 },
            does((w) => {
              w.set({ sessions: sessions(), load: load() });
            }),
          ],
        },
        {
          says: "Three things need you. The newest is open, with its answers.",
          do: { wait: 900 },
        },
        {
          part: "An answer",
          says: "One press answers it, and the next one takes its place.",
          do: tap("30 days"),
        },
        {
          says: "Somebody else asks meanwhile: it comes in on top.",
          do: does((w) => {
            w.put(asking());
          }),
        },
        { says: "Answered where it stands.", do: tap("At once") },
        {
          part: "In its own words",
          says: "Another needs more than a button. Reply opens its session.",
          do: tap(its("article", "moi init tests", "Reply")),
        },
        {
          says: "The question is in the chat, with what led to it.",
          do: [{ wait: 600 }, tap("Fake pool")],
        },
        { says: "And back.", do: leave("/sessions") },
        {
          part: "All clear",
          says: "One stopped with an error. It is closed, and nothing is left.",
          do: [
            HOME,
            { wait: 700 },
            does((w) => {
              w.session("lint", "gone");
            }),
          ],
        },
        {
          says: "Nothing needs you. He puts out the lamps.",
          do: [
            { wait: 1800 },
            does((w) => {
              w.set({ sessions: [] });
            }),
          ],
        },
        {
          says: "And with no agent at work at all, he has the hall for himself.",
          do: [
            { wait: 1800 },
            does((w) => {
              w.set({
                sessions: sessions().filter((s) => s.ask === undefined || s.id === "init"),
                load: load(true),
              });
            }),
          ],
        },
        {
          part: "devbox itself",
          says: "Below: what devbox uses, as rings around him.",
          do: [see(".rx"), tap(".rx")],
        },
        {
          says: "Its memory over ten minutes, and what takes it.",
          do: run((w) => breathes(w, 8)),
          until,
        },
        {
          part: "What keeps it awake",
          says: "What still runs keeps it awake. A closed terminal left containers behind.",
          do: [see(".ka"), inRow9("The feed app's containers", "Stop")],
        },
        {
          says: "That cannot be taken back, so it asks first.",
          do: [{ wait: 600 }, tap("Stop it")],
        },
        {
          says: "This one may stay as long as it likes.",
          do: [{ wait: 1300 }, inRow9("npm run dev", "Keep")],
        },
        {
          part: "Full",
          says: "When there is no room for another agent, it says so.",
          do: [
            does((w) => {
              const l = load(true);
              const agent = {
                id: "k3",
                name: "Session list",
                why: "Claude Code is working",
                leftover: false,
                bytes: 0,
                agent: true,
              };
              w.load({ ...l, room: 0, keeping: [agent, ...l.keeping] });
              return up(".pg[data-scroll]");
            }),
            { wait: 1300 },
            ...(narrow ? [] : [HOME, { wait: 1200 }, go("/devbox"), { wait: 500 }]),
            tap("Open anyway"),
            { wait: 1500 },
            shut,
            { wait: 500 },
            see(".ka"),
            tap("Stop everything except agents"),
          ],
        },
        {
          says: "All of it at once, except agents.",
          do: [
            { wait: 600 },
            tap("Stop them"),
            { wait: 1200 },
            tap(its(".ka .row", "Session list", "Stop")),
            { wait: 900 },
            tap("Stay"),
          ],
        },
        {
          says: "And there is room again. The floor is swept.",
          do: [
            { wait: 700 },
            does((w) => {
              const { after: _, ...power } = w.store.state.power;
              w.load({ keeping: [], room: 1 });
              w.store.set({ power });
            }),
            see(".ka"),
            { wait: 1800 },
            does((w) => w.ui()?.begin()),
            { wait: 1300 },
            shut,
          ],
        },
      ],
    },
    {
      id: "session",
      name: "One session, from start to end",
      says: "Its questions, its helpers, its trouble, and its close.",
      to: "/sessions",
      first: (w) => {
        w.hide("sessions");
      },
      steps: [
        {
          part: "The list",
          says: "Every session, with a signal beside each that works.",
          do: [
            { wait: 700 },
            does((w) => {
              w.set({ sessions: sessions() });
            }),
          ],
        },
        {
          says: "By what they do. The one chosen slides under your finger.",
          do: [filter("Running"), { wait: 900 }, filter("Needs you"), { wait: 900 }, filter("All")],
        },
        {
          part: "A new one",
          says: "A new session. Codex this time.",
          do: [FAB, tap("Codex")],
        },
        {
          says: "Each agent has its own models, with their versions.",
          do: [tap(/^Model:/), { wait: 1100 }, tap(/^GPT-5.5For everything/)],
        },
        {
          says: "And how hard it thinks is a choice of its own.",
          do: [tap(/^Effort:/), { wait: 900 }, tap("High", ".dial")],
        },
        {
          says: "It may plan first, go on with a branch, or start later.",
          do: [tap("Plan", ".nw"), { choose: "Branch", to: "passkeys" }, tap("opencode")],
        },
        {
          says: "opencode isn't signed in yet, and says so. Back to Claude Code.",
          do: [
            { wait: 900 },
            tap("Claude Code"),
            { type: ".nw .prompt", text: "Build the Saved page of the reader." },
            { wait: 500 },
            tap("Start"),
          ],
        },
        {
          part: "It asks",
          says: "It has a question with more than one answer.",
          do: [
            does((w) => {
              scene(w, "choices");
            }),
            go("/sessions/saved"),
            { wait: 1200 },
            tap(".opt:nth-child(1)"),
            tap(".opt:nth-child(2)"),
          ],
        },
        {
          says: "One card after the other. The last one sends them.",
          do: [tap(".ask .ft .btn"), { wait: 1100 }, tap(".opt:nth-child(1)"), { wait: 1000 }],
        },
        {
          part: "Something to say",
          says: "Pictures, files, artifacts and commands go into a message.",
          do: [
            does((w) => {
              scene(w, "retry", { state: "idle", status: "Finished" });
            }),
            tap("Add", ".comp"),
            { wait: 900 },
            tap("Add", ".comp"),
            does((w) => {
              w.holds = true;
              const files = new DataTransfer();
              for (const n of [0, 1]) {
                const picture = pasted(n);
                const drawn = decodeURIComponent(picture.slice(picture.indexOf(",") + 1));
                files.items.add(
                  new File([drawn], `shot${String(n)}.svg`, { type: "image/svg+xml" }),
                );
              }
              document.querySelector(".comp")?.dispatchEvent(
                new ClipboardEvent("paste", {
                  clipboardData: files,
                  bubbles: true,
                  cancelable: true,
                }),
              );
            }),
            tap("Send"),
            does((w) => {
              w.holds = false;
            }),
            { type: ".comp textarea", text: "Make it look like these, in @List" },
            { wait: 1100 },
          ],
        },
        {
          says: "Two pictures, a file by its name; and a command begins with a slash.",
          do: [
            { type: ".comp textarea", text: "/qa-" },
            { wait: 1100 },
            { type: ".comp textarea", text: "" },
            tap("Take it out", ".atts"),
          ],
        },
        {
          says: "It may answer with a plan. Another model takes over in the middle.",
          do: [
            tap("Plan", ".comp"),
            tap(/^Model:/, ".comp"),
            { wait: 800 },
            tap(/^Sonnet 5.6/),
            tap(/^Effort:/, ".comp"),
            { wait: 700 },
            tap("High", ".dial"),
            { type: ".comp textarea", text: "How would you add sharing?" },
            tap("Send"),
          ],
        },
        {
          part: "Its helpers",
          says: "It sends three helpers, and each has a line of its own.",
          do: [
            { wait: 700 },
            does((w) => {
              scene(w, "subs");
            }),
            { wait: 1600 },
            tap(".sub:nth-of-type(3)"),
          ],
        },
        { says: "What one of them does, read along.", do: [{ wait: 1800 }, tap(".subbar button")] },
        {
          says: "While you read further up nothing moves. It says that there is more.",
          do: [
            does((w) => {
              scene(w, "machine");
              const said = [
                "The list is there, and the first picture of it.",
                "Its rows are as high as the reader's own, so that nothing jumps while they load.",
                "Saving works from the article and from the list. Both show it at once.",
                "Without a line the page has what was saved, and says how old it is.",
                "I moved the button that takes one out again: it was under the thumb.",
              ];
              w.chatSet("saved", (c) => ({
                ...c,
                items: [
                  ...c.items,
                  ...[...said, ...said, ...(narrow ? [] : said)].map((text, i) => ({
                    id: `o${String(i)}`,
                    k: "say" as const,
                    text,
                  })),
                ],
              }));
            }),
            { wait: 500 },
            does(() => up(".msgs")),
            { wait: 900 },
            does((w) => {
              w.chatSet("saved", (c) => ({
                ...c,
                items: [
                  ...c.items,
                  { id: "m1", k: "say", text: "The page works at phone size now." },
                  { id: "m2", k: "say", text: "Next I look at it on a computer." },
                ],
              }));
            }),
            { wait: 1400 },
            tap("Show"),
          ],
        },
        {
          part: "A machine of GitHub's",
          says: "Heavy work runs on a machine of GitHub's. Here none is free.",
          do: [
            does((w) => {
              scene(w, "wait");
            }),
            { wait: 1700 },
            does((w) => {
              const ask = NONE(now());
              w.session("saved", { state: "need", status: "Waiting on you", ask });
              w.chatSet("saved", (c) => ({
                ...c,
                items: [...c.items, { id: "s3", k: "ask", ask }],
              }));
            }),
          ],
        },
        {
          says: "After ten minutes it asks. It may go on waiting.",
          do: [
            { wait: 900 },
            tap(/^Keep waiting/),
            { wait: 600 },
            does((w) => {
              w.chatSet("saved", (c) =>
                c.machine === undefined
                  ? c
                  : {
                      ...c,
                      machine: { ...c.machine, here: true },
                      items: c.items.map((i) =>
                        i.k === "tools"
                          ? { ...i, tools: i.tools.map((t) => ({ ...t, ms: t.ms ?? 660_000 })) }
                          : i,
                      ),
                    },
              );
            }),
            { wait: 1200 },
            tap("Session details"),
            { wait: 1100 },
            tap(/^Run on devbox/, ".goes"),
          ],
        },
        {
          part: "It fails, and goes on",
          says: "Stop ends what it does now, and leaves the rest.",
          do: [
            does((w) => {
              scene(w, "subs");
            }),
            { wait: 800 },
            tap("Stop", ".comp"),
            does((w) => {
              scene(w, "stop");
            }),
            { wait: 1200 },
          ],
        },
        {
          says: "Its program ended by itself: that is said, with its last words.",
          do: [
            does((w) => {
              scene(w, "dead");
            }),
            { wait: 1100 },
            tap("Its last output"),
            { wait: 1200 },
            tap("Resume"),
          ],
        },
        {
          part: "The end",
          says: "Three dots: its to-dos, files, screens, machine, and the way out.",
          do: [
            does((w) => {
              scene(w, "shots");
            }),
            tap("Session details"),
            { wait: 1300 },
            tap(/^To-dos/, ".goes"),
          ],
        },
        {
          says: "What it has done, and what is next.",
          do: [
            { wait: 1200 },
            shut,
            { wait: 500 },
            tap("Session details"),
            tap(/^Run it on a schedule/),
            { wait: 1100 },
            shut,
            does((w) => {
              w.closing = { commits: 0, files: 0 };
            }),
            { wait: 500 },
            tap("Session details"),
            tap(/^Close session/),
          ],
        },
        {
          says: "Closing says what goes with it. Here everything is on GitHub.",
          do: [
            { wait: 1800 },
            shut,
            does((w) => {
              w.force("sessions/saved/closing", { bad: { code: "gone", text: "" } });
            }),
            { wait: 500 },
            tap("Session details"),
            tap(/^Close session/),
          ],
        },
        {
          says: "When it cannot say, nothing is closed. And this would be lost:",
          do: [
            { wait: 1600 },
            shut,
            does((w) => {
              w.unforce("sessions/saved/closing");
              w.closing = { commits: 2, files: 3 };
            }),
            { wait: 500 },
            tap("Session details"),
            tap(/^Close session/),
            { wait: 1900 },
            tap(/^Close and lose/),
          ],
        },
        { says: "Closed, and back in the list." },
      ],
    },
    {
      id: "terminal",
      name: "A terminal",
      says: "A shell on devbox that stays open.",
      to: "/sessions",
      steps: [
        {
          part: "Open",
          says: "A terminal is a session like the others.",
          do: [filter("Terminals"), { wait: 500 }, session("~/code")],
        },
        { says: "The whole width of the screen, down to its edge.", do: { wait: 1900 } },
        {
          part: "Its keys",
          says: narrow
            ? "The keys a phone's keyboard does not have. They are yours to choose."
            : "What scrolled by can be searched.",
          do: narrow
            ? [
                tap("ctrl", ".keys"),
                { wait: 500 },
                tap("ctrl", ".keys"),
                tap("↑", ".keys"),
                tap("tab", ".keys"),
              ]
            : [
                tap("Search scrollback"),
                { type: "Search scrollback", text: "test" },
                { wait: 900 },
                tap("Search scrollback", ".hd"),
              ],
        },
        {
          says: "One finger scrolls, two make the letters larger, one that stays selects.",
          on: "phone",
          do: [{ press: ".xt .xterm-screen" }, { wait: 800 }],
        },
        {
          part: "The line drops",
          says: "Out of reach for a moment: it fades, and is drawn anew.",
          do: [
            does((w) => {
              for (const s of w.sinks) s.line(false);
            }),
            { wait: 1600 },
            does((w) => {
              for (const s of w.sinks) s.line(true);
            }),
          ],
        },
        {
          part: "An agent's own",
          says: "Every agent has one too, behind its chat.",
          do: [
            leave("/sessions"),
            filter("All"),
            session("Session list"),
            { wait: 700 },
            view("Terminal"),
            { wait: 1900 },
            view("Chat"),
          ],
        },
        {
          part: "The end",
          says: "The shell was left with exit: that is said.",
          do: [
            { wait: 600 },
            leave("/sessions"),
            session("logs"),
            { wait: 1700 },
            does((w) => {
              for (const s of w.sinks) s.ended();
            }),
            { wait: 900 },
          ],
        },
      ],
    },
    {
      id: "plan",
      name: "A plan, written together",
      says: "An agent writes, you comment, it changes. Both at once.",
      first: (w) => {
        planned(w, "asked", { title: "Passkey sign-in plan" }, { artifacts: [] });
      },
      to: "/sessions/passkey",
      steps: [
        {
          part: "It writes",
          says: "You asked for a plan. It is written where you can see it.",
          do: [
            { wait: 700 },
            run((w) => writes(w, shows)),
            { wait: 1000 },
            ...(narrow ? [view("Artifact")] : []),
          ],
          until,
        },
        {
          part: "Comments",
          says: "Touch an element, and say what you think of it.",
          do: comment("b3", "Say what happens without Access."),
        },
        { says: "One for the drawing.", do: comment("b5", "The passcode goes in here too.") },
        {
          says: "They wait until all of them are sent together.",
          do: [...comment("b9", "How long does it stay locked?"), { wait: 700 }],
        },
        {
          part: "It changes",
          says: "Sent. It goes through them one by one, and answers each.",
          do: [
            does((w) => {
              w.artifact("passkey", { comments_: notes("draft") });
            }),
            tap("[data-send]"),
            run((w) => fixes(w, shows)),
          ],
          until,
        },
        {
          says: "An answer folds in. You can say more, or open it again.",
          do: [
            see(block("b9")),
            tap(block("b9", ".fold button")),
            { wait: 700 },
            { type: block("b9", ".reply8"), text: "Say that in Sign-in rules too." },
            enter(block("b9", ".reply8")),
            { wait: 900 },
          ],
        },
        {
          part: "Both at once",
          says: "You write in one place while it writes in another.",
          do: [
            does((w) => {
              planned(w, "changing", { writing: "cc" });
            }),
            { wait: 500 },
            see(block("b8")),
            ...edit("b8"),
            { type: block("b8", "textarea"), text: "- [ ] Add a passkey, with a name" },
            does((w) => {
              const next = plan({ access: true, pin: true, rest: true }).find((b) => b.id === "b9");
              if (next !== undefined) w.block("passkey", "b9", () => next);
            }),
            { wait: 900 },
            blurs("b8"),
            does((w) => {
              w.artifact("passkey", { kept: ["b8"] });
            }),
            { wait: 1200 },
          ],
        },
        {
          part: "Versions",
          says: "Every version is kept. Drag through them, and take one back.",
          do: [
            does((w) => {
              planned(w, "done");
              w.act({ do: "artifact-version", artifact: "passkey", version: 1 }).catch(
                () => undefined,
              );
              w.act({ do: "artifact-version", artifact: "passkey", version: 3 }).catch(
                () => undefined,
              );
            }),
            { wait: 500 },
            tap("Versions"),
            { wait: 900 },
            { drag: ".dver .kn", by: [-190, 0] },
            { wait: 900 },
            tap(".dver .btn.p"),
          ],
        },
        {
          says: "As plain markdown, to take along.",
          do: [
            { wait: 800 },
            tap("Markdown"),
            { wait: 1400 },
            tap("Markdown"),
            ...(narrow ? [{ wait: 400 }, view("Chat"), { wait: 900 }, view("Artifact")] : []),
          ],
        },
        {
          part: "More than one",
          says: "It wrote three. The one it touched lights up.",
          do: [
            does((w) => {
              planned(w, "builds", {}, { artifacts: ["passkey", "rules"] });
            }),
            { wait: 600 },
            does((w) => {
              w.session("passkey", {
                artifacts: ["passkey", "reader", "rules"],
                artifact: "reader",
              });
            }),
            { wait: 1200 },
            tap(".dchip.lit"),
            { wait: 1000 },
            tap(".dall"),
            { wait: 900 },
            tap('.dgrid [data-key="passkey"]'),
          ],
        },
        {
          says: "Beside it: its to-dos and files. The line between them moves.",
          on: "computer",
          do: [
            { drag: ".dvd", by: [-150, 0] },
            { drag: ".dvd", by: [110, 0] },
            filter("To-dos"),
            { wait: 900 },
            filter("Files"),
            { wait: 900 },
            filter("Artifacts"),
          ],
        },
        {
          part: "Gone",
          says: "Somebody deletes it meanwhile. It can be had back here.",
          do: [
            { wait: 500 },
            does((w) => {
              w.artifact("passkey", { deleted: now() });
            }),
            { wait: 1500 },
            tap(".dgone .btn"),
          ],
        },
      ],
    },
    {
      id: "artifacts",
      name: "The library",
      says: "Find, pin, write and delete artifacts.",
      to: "/artifacts",
      first: (w) => {
        w.hide("artifacts");
      },
      steps: [
        {
          part: "All of them",
          says: "Whatever was written, by an agent or by you.",
          do: [
            { wait: 900 },
            does((w) => {
              w.artifact("passkey", {});
            }),
          ],
        },
        {
          says: "A new one of an agent's comes in on top.",
          do: [
            does((w) => {
              appears(w, "notif", "Notifications plan");
            }),
            { wait: 1000 },
          ],
        },
        {
          part: "Find one",
          says: "By its repository, or by a word in it.",
          do: [
            filter("moi"),
            { wait: 900 },
            filter("All"),
            { type: "Search artifacts", text: "plan" },
            { wait: 900 },
          ],
        },
        {
          says: "Nothing has this word.",
          do: [
            { type: "Search artifacts", text: "xylophone" },
            { wait: 1200 },
            { type: "Search artifacts", text: "" },
          ],
        },
        {
          says: "The last one of a repository goes, and its shelf is bare.",
          do: [
            filter("feed"),
            { wait: 700 },
            does((w) => {
              for (const d of w.store.state.artifacts?.list ?? [])
                if (d.repo === "feed") w.artifact(d.id, { deleted: now() });
            }),
            { wait: 1300 },
            does((w) => {
              for (const d of w.store.state.artifacts?.bin ?? [])
                if (d.repo === "feed") w.artifact(d.id, { deleted: undefined } as object);
            }),
            { wait: 500 },
            filter("All"),
          ],
        },
        {
          part: "Pin and delete",
          says: "Its sign pins it, and it goes up to the others.",
          do: [
            does((w) => {
              w.artifact("rules", { pinned: false });
            }),
            { wait: 600 },
            tap("Pin Sign-in rules"),
            { wait: 1100 },
          ],
        },
        {
          says: "Deleted at once, because it can be taken back.",
          do: narrow
            ? [
                tap('[data-key="fonts"] .cover8'),
                { wait: 700 },
                tap("More"),
                { wait: 500 },
                tap("Delete", ".menu"),
                { wait: 900 },
                tap("Undo"),
              ]
            : [tap('[data-key="fonts"] .del8'), { wait: 500 }, tap("Undo")],
        },
        {
          says: "What stays deleted is kept for 30 days.",
          do: [
            { wait: 600 },
            does((w) => {
              w.artifact("fonts", { deleted: now() });
            }),
            see(".delf"),
            tap(".delf"),
            { wait: 1200 },
          ],
        },
        {
          part: "Read one",
          says: "It grows out of its card.",
          do: [
            does(() => {
              document.querySelector(".pg[data-scroll]")?.scrollTo({ top: 0 });
            }),
            tap(".dcard"),
            { wait: 1200 },
            tap("More"),
            { wait: 900 },
            tap(/^Copy/, ".menu"),
          ],
        },
        {
          says: "Comments made here go to a session you choose.",
          do: [
            does((w) => {
              w.artifact("passkey", { comments_: notes("draft", 1) });
            }),
            { wait: 600 },
            tap("[data-send]"),
            { wait: 1100 },
            tap(".who button"),
            { wait: 600 },
            does((w) => {
              w.artifact("passkey", { reading: true });
            }),
            { wait: 1500 },
            does((w) => {
              w.artifact("passkey", { reading: false });
            }),
          ],
        },
        {
          part: "Write one",
          says: "A new one is a name and a line to write in. Markdown becomes what it means.",
          do: [
            { wait: 700 },
            does((w) => {
              void w.act({ do: "artifact-new" }).then(({ id }) => {
                w.ui()?.go(`/artifacts/${id ?? ""}`, "none");
              });
            }),
            { wait: 500 },
            tap(block("n2")),
            { type: block("n2", "textarea"), text: "## Backups, explained" },
            blurs("n2"),
          ],
        },
        {
          part: "No line to GitHub",
          says: "They are kept on GitHub too. While it is away, the page counts what waits.",
          do: [
            go("/artifacts"),
            does((w) => {
              const d = w.store.state.artifacts;
              if (d !== undefined) w.set({ artifacts: { ...d, waiting: 2 } });
            }),
            { wait: 1800 },
            does((w) => {
              const { artifacts: d } = w.store.state;
              if (d !== undefined) w.set({ artifacts: { list: d.list, bin: d.bin } });
            }),
          ],
        },
        {
          says: "A link to one that nobody has written yet offers to start it.",
          do: [
            { wait: 1200 },
            go("/artifacts/~Release%20checklist"),
            { wait: 1500 },
            tap("Start it"),
          ],
        },
        {
          says: "And one to an artifact that is gone says where to look.",
          do: [{ wait: 900 }, visit("/artifacts/gone"), { wait: 1600 }, tap("See all artifacts")],
        },
      ],
    },
    {
      id: "screens",
      name: "What changed",
      says: "Its pictures, before and after, and every line.",
      to: "/sessions/saved",
      first: (w) => {
        scene(w, "shots");
      },
      steps: [
        {
          part: "Pictures",
          says: "It took a picture of every screen it changed.",
          do: [{ wait: 800 }, tap(".msgs .strip")],
        },
        {
          says: "By size, and by day and night.",
          do: [
            { wait: 800 },
            does((w) => {
              w.shots = w.shots.filter((x) => !(x.night && x.phone));
              w.tell("sessions");
            }),
            filter("Phone"),
            { wait: 700 },
            filter("Night"),
            { wait: 1100 },
            filter("Day"),
            { wait: 500 },
            filter("All"),
            ...(narrow ? [] : [{ wait: 400 }, tap("Take them again")]),
          ],
        },
        {
          part: "Before and after",
          says: "One line between before and after, to pull across.",
          do: [
            tap(".shg figure:nth-child(2) .pic"),
            { wait: 800 },
            { drag: ".ba .hd2", by: [-110, 0] },
            { drag: ".ba .hd2", by: [190, 0] },
          ],
        },
        {
          part: "A note on it",
          says: "Touch a place in it, and write what is wrong there.",
          do: [
            ...(narrow ? [] : [filter("After"), { wait: 400 }]),
            tap(".ba"),
            { type: "Comment", text: "This gap is too large." },
            { wait: 400 },
            tap(".cmt .btn.p"),
            { wait: 600 },
            tap(/^Send to/),
          ],
        },
        {
          part: "The files",
          says: "And what it wrote, line by line.",
          do: [go("/sessions/saved/changes"), { wait: 900 }, tap(".filec .srow"), { wait: 900 }],
        },
        {
          says: "Whether it is on GitHub stands beside it.",
          do: [
            { wait: 500 },
            go("/sessions/saved/changes"),
            does((w) => {
              w.force("sessions/saved/changes", { v: { files: CHANGES, pushed: true } });
            }),
            { wait: 1300 },
          ],
        },
        {
          says: "A session that has changed nothing yet.",
          do: [
            does((w) => {
              w.force("sessions/saved/changes", { v: { files: [], pushed: false } });
            }),
            { wait: 1500 },
          ],
        },
        {
          says: "And a picture that is not kept any more.",
          do: [go("/sessions/saved/screens/gone"), { wait: 1500 }],
        },
      ],
    },
    {
      id: "later",
      name: "While you are away",
      says: "Schedules, sleep, and the wake in the morning.",
      to: "/scheduled",
      first: (w) => {
        w.set({
          sessions: sessions().map((s) =>
            s.state === "run" ? { ...s, state: "idle" as const, status: "Finished" } : s,
          ),
        });
      },
      steps: [
        {
          part: "A schedule",
          says: "What starts by itself, with its next time and a switch.",
          do: [{ wait: 600 }, tap(having(".row .plain", "Morning check"))],
        },
        {
          says: "What it does, how often, when, and with which model.",
          do: [
            filter("Weekly"),
            { wait: 700 },
            { choose: "On", to: "Friday" },
            { wait: 500 },
            tap("Save"),
          ],
        },
        { says: "Off for a while, with its switch.", do: tap("Update dependencies in feed is on") },
        {
          part: "It gets tired",
          says: "Nothing runs any more. A minute before it sleeps, devbox says so.",
          do: [
            does((w) => {
              w.set({ power: { ...w.store.state.power, sleeps: now() + 60_000 } });
            }),
            { wait: 3200 },
            tap(".zwarn .btn"),
            does(() =>
              document.body.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true })),
            ),
          ],
        },
        {
          says: "Your phone is told too. Tap that, and it stays awake.",
          do: [
            { wait: 1200 },
            does((w) => {
              const sleeps = now() + 60_000;
              const { power } = w.store.state;
              w.set({ power: { ...power, sleeps } });
              w.rings({
                title: "devbox is going to sleep",
                body: `Idle for 5 minutes. It sleeps at ${clock(sleeps)}. Tap to keep it awake.`,
                path: `/devbox?sleeps=${String(sleeps)}`,
              });
            }),
            { wait: 3000 },
            does(() => {
              document.querySelector<HTMLElement>(".rings")?.click();
            }),
            { wait: 1600 },
          ],
        },
        {
          part: "To sleep",
          says: "Or you put it to sleep yourself.",
          do: [{ wait: 600 }, go("/devbox"), { wait: 500 }, tap("Put to sleep")],
        },
        {
          says: "Everything is frozen with its memory, and goes on after the wake.",
          do: [
            { wait: 700 },
            does((w) => {
              w.holds = true;
            }),
            tap("Put it to sleep"),
          ],
        },
        {
          says: "He lies down, light by light. It can wake again right after.",
          do: [
            { wait: 300 },
            tap("Wake it right after"),
            { wait: 1500 },
            does((w) => {
              w.holds = false;
              const { power } = w.store.state;
              if (power.down !== undefined)
                w.set({ power: { ...power, down: { ...power.down, again: false } } });
            }),
          ],
          until: (w) => w.store.state.power.state === "asleep",
        },
        {
          part: "Asleep",
          says: narrow
            ? "What was last known stays, without its colours."
            : "The hall is dark. Only your press wakes it.",
          do: narrow
            ? [
                ARTIFACTS,
                { wait: 900 },
                SESSIONS,
                { wait: 900 },
                does((w) => w.ui()?.begin()),
                { wait: 1300 },
                shut,
              ]
            : [
                { wait: 1500 },
                does((w) => {
                  w.set({ power: { state: "asleep", since: 0 } });
                }),
                { wait: 900 },
              ],
        },
        {
          part: "It does not wake",
          says: "Once in a while a wake goes wrong. It says why, and nothing is lost.",
          do: [
            does((w) => {
              w.set({ power: { state: "waking", since: now(), wake: failed() } });
            }),
            { wait: 1400 },
            tap("What happened"),
            { wait: 1400 },
          ],
        },
        {
          part: "The wake",
          says: "Again. Each phase has its clock, and he comes up with it.",
          do: tap("Try again"),
          until: (w) => w.store.state.power.state === "awake",
        },
        { says: "Every repository is current, and all is where it was.", do: { wait: 2400 } },
        {
          says: "When something else wakes it, a notification says what.",
          do: [
            does((w) => {
              w.rings({
                title: "devbox is awake",
                body: "Woken by the schedule “Morning check” in 9 s.",
                path: "/devbox",
              });
            }),
            { wait: 3200 },
            does((w) => {
              w.rings(undefined);
            }),
            { wait: 400 },
          ],
        },
        {
          part: "Limits",
          says: "An agent's plan has a limit: it says when it goes on.",
          do: [
            go("/sessions"),
            does((w) => {
              w.session("offline", { resumes: new Date(2026, 11, 25, 14, 0).getTime() });
            }),
            { wait: 1600 },
            does((w) => {
              w.set({ power: { ...w.store.state.power, mismatch: { speaks: 33, tested: 31 } } });
            }),
          ],
        },
        { says: "And if Rex changed under it, it stops rather than guess." },
      ],
    },
    {
      id: "keys",
      name: "Your keys",
      says: "Passcode, passkeys, the lock, devices and tokens.",
      to: "/settings",
      steps: [
        {
          part: "The passcode",
          says: "Settings: a list, and a page behind each row.",
          do: [row("Passcode"), { wait: 500 }, row("Change it")],
        },
        {
          says: "Changing it asks for the one there is. He looks at every key.",
          do: { pad: "246810" },
        },
        { says: "Then the new one, twice.", do: [{ pad: "135791" }, { pad: "135791" }] },
        {
          part: "A passkey",
          says: "Passkeys are listed, added and removed here.",
          do: [{ wait: 500 }, tap("Add a passkey"), { wait: 1500 }, inRow("MacBook", "Remove")],
        },
        {
          says: "What cannot be undone asks first. Stay leaves it.",
          do: [{ wait: 700 }, tap("Stay")],
        },
        {
          part: "The lock",
          says: "This device can ask for the passcode after a while away.",
          do: [back, tap("Lock"), { wait: 500 }, { pad: "135791" }],
        },
        {
          says: "On, after five minutes. Now it is locked.",
          do: [
            { wait: 1500 },
            does(() => {
              dispatchEvent(new Event("lock-now"));
            }),
            { wait: 700 },
            { pad: "111111" },
          ],
        },
        {
          says: "Not that one. The right one opens it, with no signal too.",
          do: [{ wait: 500 }, { pad: "135791" }, { wait: 1400 }, tap("Lock"), { wait: 1300 }],
        },
        {
          part: "Devices",
          says: "Who is signed in, and when each was last seen.",
          do: [
            row("Devices"),
            { wait: 600 },
            inRow("Safari on iPad", "Sign out"),
            { wait: 600 },
            tap("Sign it out"),
          ],
        },
        {
          says: "One more comes in with a code, which works once.",
          do: [{ wait: 600 }, tap("Add a device"), { wait: 1500 }, tap("Done")],
        },
        {
          part: "Tokens",
          says: "A token opens it for an app or a script. It is shown once.",
          do: [
            back,
            row("API tokens"),
            { wait: 400 },
            { type: "What is the new one for?", text: "iPhone app" },
            tap("Make a token"),
            { wait: 900 },
            tap("Copy the token"),
          ],
        },
        {
          says: "Stopped, it is cut off at once.",
          do: [{ wait: 500 }, inRow("Morning script", "Stop it"), { wait: 600 }, tap("Stop it")],
        },
        {
          part: "Signed out",
          says: "Out again, on this device.",
          do: [
            { wait: 500 },
            back,
            row("Devices"),
            { wait: 400 },
            tap("Sign out everywhere"),
            { wait: 900 },
            tap("Stay"),
            { wait: 500 },
            tap("Sign out here"),
            { wait: 600 },
            tap("Sign out"),
          ],
        },
        {
          says: "The way in has no words. Somebody guesses.",
          do: [
            does((w) => {
              w.set({ link: "It was used already." });
            }),
            { wait: 1500 },
            does(() => {
              unsay("link");
            }),
            { pad: "222222" },
            { wait: 400 },
            { pad: "333333" },
          ],
        },
        {
          says: "After five wrong ones it waits, and counts down.",
          do: [{ pad: "444444" }, { pad: "555555" }, { pad: "666666" }, { wait: 2200 }],
        },
        {
          says: "A passkey opens it all the same.",
          do: [
            does((w) => {
              w.anew("/");
            }),
            { wait: 500 },
            tap("Use a passkey"),
            { wait: 1400 },
          ],
        },
      ],
    },
    {
      id: "settings",
      name: "The rest of Settings",
      says: "Night and day, agents, connections, repositories.",
      to: "/settings",
      steps: [
        {
          part: "Night and day",
          says: "By night and by day it has a skin of its own. It follows your phone.",
          do: [tap("Night"), { wait: 1800 }, tap("Night")],
        },
        {
          part: "Notifications",
          says: "What rings, and how soon: an agent, a sleep, devbox itself.",
          do: [
            row("Notifications"),
            { wait: 900 },
            tap(its(".srow", "Send a test", "Send")),
            { wait: 2200 },
            does((w) => {
              w.rings(undefined);
            }),
            { wait: 500 },
            ...(narrow
              ? [
                  { choose: "System", to: "Batched" },
                  { wait: 900 },
                  { choose: "Sleep and wake", to: "Off" },
                ]
              : [
                  tap(its(".srow", "System", "Batched")),
                  { wait: 900 },
                  tap(its(".srow", "Sleep and wake", "Off")),
                ]),
          ],
        },
        {
          says: "Or none at all here, with one switch.",
          do: [
            { wait: 500 },
            tap("Notifications on this device"),
            { wait: 1900 },
            tap("Notifications on this device"),
            { wait: 1200 },
          ],
        },
        {
          part: "Agents",
          says: "Each agent has its own model and effort.",
          do: [
            { wait: 500 },
            back,
            does((w) => {
              const had = w.store.state.settings?.agents ?? [];
              w.settings({ agents: had.map((a) => (a.kind === "cc" ? { ...a, models: [] } : a)) });
            }),
            row("Agents"),
            { wait: 1200 },
            does((w) => {
              w.settings({ agents: settings().agents });
            }),
            { wait: 500 },
            tap(having(".ag9.cc .srow", "Model")),
            { wait: 900 },
            tap(/^Sonnet 5.6/),
            { wait: 600 },
            tap("High", ".ag9.cc"),
          ],
        },
        {
          says: "Codex signs in with a code for its own page.",
          do: [inRow("Codex", "Change"), { wait: 1100 }, tap(/^A ChatGPT account/), { wait: 1600 }],
        },
        { says: "It goes on by itself once you were there.", do: [{ wait: 4300 }, { wait: 2400 }] },
        {
          says: "opencode takes the key of whoever has the models.",
          do: [
            inRow("opencode", "Sign in"),
            { wait: 1100 },
            { type: "Find one", text: "xylophone" },
            { wait: 700 },
            { type: "Find one", text: "router" },
            tap(/^OpenRouter/),
            { wait: 1000 },
            { type: "Your OpenRouter key", text: "FAKE-key" },
            tap("Go on"),
            { wait: 3400 },
          ],
        },
        {
          says: "And when it is refused, it says so.",
          do: [
            inRow("Codex", "Change"),
            { wait: 1000 },
            does((w) => {
              w.force("agents/cx/in", {
                v: { step: "failed", text: "That code ran out. Begin again." },
              });
            }),
            { wait: 1700 },
            shut,
          ],
        },
        {
          part: "Connections",
          says: "What every agent can reach beyond its repository.",
          do: [
            back,
            row("Connections"),
            { wait: 700 },
            tap("Add a connection"),
            { type: "https://mcp.example.com", text: "https://mcp.example.com" },
            { wait: 500 },
            tap("Continue"),
          ],
        },
        {
          says: "Its own page did not let DevRex in.",
          do: [
            { wait: 500 },
            does((w) => {
              w.ui()?.toast("It did not let DevRex in. Sign in again from here", { mood: "bad" });
            }),
            inRow("Linear", "Remove"),
            { wait: 600 },
            tap("Remove it"),
          ],
        },
        {
          part: "Repositories",
          says: "All of them, with a light for each. What differs comes first.",
          do: [
            back,
            row("Repositories"),
            { wait: 900 },
            { type: "Find a repository", text: "xylophone" },
            { wait: 1100 },
            { type: "Find a repository", text: "st" },
            { wait: 800 },
            { type: "Find a repository", text: "" },
            tap(/^Show \d+ more/),
          ],
        },
        {
          says: "Brought up to date at once.",
          do: [
            see(having("button", "Sync now")),
            tap("Sync now"),
            { wait: 1500 },
            tap("See"),
            { wait: 1300 },
            shut,
          ],
        },
        {
          part: "devbox, keys, about",
          says: "Its size, and when it sleeps.",
          do: [
            { wait: 400 },
            back,
            does((w) => {
              w.hide("load");
            }),
            row("devbox"),
            { wait: 900 },
            does((w) => {
              w.set({ load: load() });
            }),
            { wait: 1000 },
          ],
        },
        {
          says: "The keys under a phone's terminal: drag one, or hold it to change it.",
          do: [
            back,
            row("Terminal keys"),
            { wait: 500 },
            { press: "[data-key8='6']" },
            { wait: 700 },
            tap("$"),
          ],
        },
        { says: "And what this is.", do: [{ wait: 500 }, back, row("About"), { wait: 1800 }] },
      ],
    },
    {
      id: "trouble",
      name: "When something is wrong",
      says: "No signal, no answer, a refusal, and pages that are not there.",
      steps: [
        {
          part: "No signal",
          says: "It opens with what it knew, in gray, and says how old that is.",
          do: [
            does((w) => {
              w.set({ line: "offline", seen: now() - MIN - 2000 });
            }),
            { wait: 3200 },
          ],
        },
        {
          says: "A page that was never read here cannot be shown.",
          do: [
            does((w) => {
              w.hide("history");
            }),
            HISTORY,
            { wait: 2400 },
          ],
        },
        { says: "Back online: everything is new again.", do: [tap("Try again"), { wait: 1500 }] },
        {
          part: "No answer",
          says: "There is signal, and the server does not answer. It keeps trying.",
          do: [
            HOME,
            does((w) => {
              w.set({ line: "trying", seen: now() - 20_000 });
            }),
            { wait: 2000 },
            tap("Try now"),
            { wait: 900 },
          ],
        },
        {
          says: "A page that did not arrive says so, and tries again.",
          do: [
            does((w) => {
              w.set({ line: "live" });
              w.hide("history");
              w.set({ failed: { history: { code: "error", text: "devbox did not answer." } } });
            }),
            HISTORY,
            { wait: 2600 },
            does((w) => {
              w.set({ failed: {}, history: archive() });
            }),
            { wait: 700 },
          ],
        },
        {
          part: "A refusal",
          says: "What the server refuses is put back, with a word why.",
          do: [
            SETTINGS,
            row("Notifications"),
            does((w) => {
              w.refuse = "";
            }),
            { wait: 400 },
            narrow ? { choose: "System", to: "Batched" } : tap(its(".srow", "System", "Batched")),
            { wait: 1700 },
            does((w) => {
              w.refuse = "The server's disk is full.";
            }),
            narrow ? { choose: "System", to: "Off" } : tap(its(".srow", "System", "Off")),
            { wait: 1700 },
            does((w) => {
              w.refuse = undefined;
            }),
            tap("Try again"),
          ],
        },
        {
          part: "Somebody else",
          says: "Another device changed something: it glows where it is.",
          do: [
            { wait: 700 },
            back,
            SESSIONS,
            { wait: 600 },
            does(async (w) => {
              const { glow } = await import("../net/glow.ts");
              w.session("list", { status: "Writing code" });
              glow(["sessions/list"]);
            }),
            { wait: 1900 },
            does((w) => {
              w.rings({
                title: "Notification settings page",
                body: "Should every kind of notification ring at once?",
                path: "/sessions/notify",
              });
              w.put(asking());
              w.chatSet("notify", (c) => c);
            }),
          ],
        },
        {
          says: "It knocks on your phone, and leads there.",
          do: [
            { wait: 1500 },
            does(() => {
              document.querySelector<HTMLElement>(".rings")?.click();
            }),
            { wait: 1300 },
          ],
        },
        {
          part: "Not there",
          says: "An address that leads nowhere.",
          do: [visit("/nowhere"), { wait: 3000 }, tap("To the first page")],
        },
        {
          part: "Broken",
          says: "A page that breaks takes only itself with it.",
          do: [
            does((w) => {
              w.set({ log: {} as PowerNote[] });
              w.ui()?.go("/devbox", "push");
            }),
            { wait: 2400 },
            does((w) => {
              w.set({ log: [] });
            }),
            tap("Try again"),
          ],
        },
        {
          part: "New, and out",
          says: "A new version never loads by itself. It says that it is there.",
          do: [
            { wait: 400 },
            does((w) => {
              newVersion(() => {
                w.anew("/");
              });
            }),
            { wait: 1500 },
            tap("Reload"),
          ],
        },
        {
          says: "In Safari on an iPhone it says once how to keep it as an app.",
          do: [
            does(keepAsApp),
            { wait: 2000 },
            does(() => {
              unsay("home");
            }),
          ],
        },
        {
          says: "Signed out from another device: what was kept here is gone.",
          do: [
            does((w) => {
              w.set({ gate: { is: "removed", passcode: true, digits: 6 } });
            }),
            { wait: 2600 },
          ],
        },
      ],
    },
    {
      id: "find",
      name: "Finding things",
      says: "The search, the archive, and what comes back from it.",
      steps: [
        {
          part: "Search",
          says: "Everything by its name: ⌘K, or the slash.",
          on: "computer",
          do: [
            does((w) => w.ui()?.find()),
            { wait: 900 },
            { type: "Search or jump to", text: "pass" },
            { wait: 900 },
            enter(".pal input"),
            { wait: 900 },
          ],
        },
        {
          part: "Around",
          says: "Through the pages. The bar's eyes go ahead.",
          on: "phone",
          do: [SESSIONS, { wait: 500 }, ARTIFACTS, { wait: 500 }, SETTINGS, { wait: 500 }, HOME],
        },
        {
          part: "The archive",
          says: "Every session that ended, with what it did.",
          do: [
            does((w) => {
              const { history: h } = w.store.state;
              w.hide("history");
              if (h !== undefined)
                setTimeout(() => {
                  w.set({ history: h });
                }, 1200);
            }),
            HISTORY,
            { wait: 1500 },
          ],
        },
        {
          part: "A word in it",
          says: "Search goes through prompts and transcripts.",
          do: [
            { type: "Search prompts and transcripts", text: "firewalld" },
            { wait: 1200 },
            { type: "Search prompts and transcripts", text: "dinosaur" },
            { wait: 1500 },
            { type: "Search prompts and transcripts", text: "" },
          ],
        },
        {
          part: "Go on with it",
          says: "One that ended goes on where it stopped.",
          do: [tap(its(".hc", "Boot screen", "Resume")), { wait: 1400 }],
        },
        {
          part: "None left",
          says: "And when nothing is left of one, that is said too.",
          do: [visit("/sessions/gone"), { wait: 1500 }, tap("Open History")],
        },
      ],
    },
  ];
};

/** A button of something that keeps devbox awake. */
function inRow9(name: string, button: string): Does {
  return tap(its(".ka .row", name, button));
}
