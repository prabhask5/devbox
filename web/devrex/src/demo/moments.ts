import type { Ui } from "../context.ts";
import type { World } from "./world.ts";
import { SAID, chat, load, now, sessions } from "./world.ts";

export interface Stagehand {
  world: World;
  ui: () => Ui;
  wait: (ms: number) => Promise<void>;
  /** Goes to a page at once, without a transition. */
  put: (path: string) => void;
  /** Presses something, as a finger or a mouse would. */
  tap: (selector: string, text?: string) => void;
  type: (selector: string, text: string) => Promise<void>;
}

export interface Moment {
  id: string;
  group: string;
  title: string;
  kind: "Loading" | "Live" | "State" | "Transition" | "Set piece" | "Screen";
  note: string;
  only?: "website" | "phone";
  play: (s: Stagehand) => Promise<void>;
}

const GIB = 1024 ** 3;
const MIN = 60_000;
const m = (
  group: string,
  id: string,
  kind: Moment["kind"],
  title: string,
  note: string,
  play: Moment["play"],
  only?: Moment["only"],
): Moment => ({ id, group, kind, title, note, play, ...(only === undefined ? {} : { only }) });

export const MOMENTS: Moment[] = [
  m(
    "Dashboard",
    "dash-load",
    "Loading",
    "Loads",
    "The page's own shape, then its parts one after another",
    async ({ world, put, wait }) => {
      world.hide("sessions", "load");
      put("/");
      await wait(2200);
      world.set({ sessions: sessions(), load: load() });
      await wait(2600);
    },
  ),
  m(
    "Dashboard",
    "dash-needs",
    "State",
    "Something needs you",
    "The new question takes the top, the one before it folds to a row",
    async ({ world, put, wait }) => {
      put("/");
      await wait(900);
      world.set({
        sessions: [
          {
            id: "notify",
            agent: "cc",
            title: "Notification settings page",
            place: "devbox",
            state: "need",
            status: "Waiting on you",
            started: now() - 5 * MIN,
            activity: [],
            docs: [],
            preview: [],
            ask: {
              id: "q4",
              text: "Should quiet hours be on by default?",
              options: ["On", "Off"],
              at: now(),
            },
          },
          ...sessions(),
        ],
      });
      await wait(3600);
    },
  ),
  m(
    "Dashboard",
    "dash-resolve",
    "Transition",
    "You answer",
    "The card slides away and the next one unfolds",
    async ({ put, wait, tap }) => {
      put("/");
      await wait(1000);
      tap(".need.lead .btn.p");
      await wait(2800);
    },
  ),
  m(
    "Dashboard",
    "dash-live",
    "Live",
    "devbox, live",
    "A new reading every two seconds",
    async ({ world, put, wait }) => {
      put("/");
      for (const [d, cpu] of [
        [0.35, 0.58],
        [-0.25, 0.37],
        [0.5, 0.72],
        [0, 0.41],
      ] as const) {
        await wait(1700);
        const l = load();
        world.load({
          cpu,
          memory: {
            ...l.memory,
            parts: l.memory.parts.map((p, i) =>
              i < 2 ? { ...p, bytes: p.bytes + (d / 2) * GIB } : p,
            ),
          },
        });
      }
      await wait(1200);
    },
  ),
  m(
    "Dashboard",
    "dash-empty",
    "State",
    "Nothing needs you",
    "The last card clears, and DevRex takes the page",
    async ({ world, put, wait }) => {
      world.set({ sessions: sessions().filter((s) => s.ask === undefined || s.id === "lint") });
      put("/");
      await wait(900);
      world.set({ sessions: sessions().filter((s) => s.ask === undefined) });
      await wait(4600);
    },
  ),
  m(
    "Sessions",
    "ses-load",
    "Loading",
    "Loads",
    "A shape for each session, then the previews",
    async ({ world, put, wait }) => {
      world.hide("sessions");
      put("/sessions");
      await wait(2200);
      world.set({ sessions: sessions() });
      await wait(2200);
    },
  ),
  m(
    "Sessions",
    "ses-filter",
    "Transition",
    "Filter",
    "What stays glides, the rest goes",
    async ({ put, wait, tap }) => {
      put("/sessions");
      for (const f of ["Running", "Needs you", "Terminals", "All"]) {
        await wait(1300);
        tap(".fl button", f);
      }
      await wait(1300);
    },
  ),
  m(
    "Sessions",
    "ses-new",
    "State",
    "A session starts",
    "It condenses in while the others make room",
    async ({ world, put, wait }) => {
      put("/sessions");
      await wait(900);
      const s = {
        id: "notes",
        agent: "oc",
        title: "Notifications page",
        place: "devbox",
        state: "run",
        status: "Starting",
        started: now(),
        activity: [],
        docs: [],
        preview: [
          [["opencode 1.4 in ~/code/devrex", "dim"]],
          [["▸", "ok"], [" reading the repo…"]],
          [[" "]],
        ],
      } as const;
      world.set({
        sessions: [
          {
            ...s,
            activity: [],
            docs: [],
            preview: [
              [["opencode 1.4 in ~/code/devrex", "dim"]],
              [["▸", "ok"], [" reading the repo…"]],
              [[" "]],
            ],
          },
          ...sessions(),
        ],
      });
      await wait(1700);
      world.session("notes", { status: "Writing code" });
      await wait(1600);
    },
  ),
  m(
    "Sessions",
    "ses-open",
    "Transition",
    "Opening a session",
    "The card grows into the page; on the phone the session pushes in",
    async ({ put, wait, tap }) => {
      put("/sessions");
      await wait(1000);
      tap('[data-key="list"]');
      await wait(2600);
    },
  ),
  m(
    "Sessions",
    "ses-many",
    "Screen",
    "Five hundred sessions",
    "Only the ones near the screen are drawn",
    async ({ world, put, wait }) => {
      world.set({
        sessions: Array.from({ length: 63 }, () => sessions())
          .flat()
          .slice(0, 500)
          .map((s, i) => ({ ...s, id: `s${String(i)}`, title: `Session ${String(i + 1)}` })),
      });
      put("/sessions");
      await wait(4000);
    },
  ),
  m(
    "Sessions",
    "limit",
    "State",
    "Usage limit",
    "An agent at its limit pauses, and says when it goes on",
    async ({ world, put, wait }) => {
      put("/sessions");
      await wait(800);
      world.session("offline", { resumes: new Date(2026, 11, 25, 14, 0).getTime() });
      await wait(3200);
    },
  ),
  m(
    "A session",
    "one-load",
    "Loading",
    "Loads",
    "The transcript's shape first",
    async ({ world, put, wait }) => {
      world.set({ chats: {} });
      put("/sessions/list");
      await wait(2200);
      world.chatSet("list", (c) => c);
      await wait(1800);
    },
  ),
  m(
    "A session",
    "one-stream",
    "Live",
    "An answer streams in",
    "A tool ends and opens its diff, then the words arrive",
    async ({ world, put, wait }) => {
      const cut = (ms?: number) => (c: Parameters<Parameters<World["chatSet"]>[1]>[0]) => ({
        ...c,
        items: c.items
          .filter((i) => i.id !== "c4")
          .map((i) =>
            i.k === "tools"
              ? {
                  ...i,
                  tools: i.tools.slice(1, 2).map((t) => {
                    const next = { ...t };
                    if (ms === undefined) delete next.ms;
                    else next.ms = ms;
                    return next;
                  }),
                }
              : i,
          ),
      });
      world.set({ chats: { list: cut()(chat()) } });
      put("/sessions/list");
      await wait(1100);
      world.set({ chats: { list: cut(400)(chat()) } });
      await wait(900);
      const words = SAID.split(/(?<=\s)/);
      for (let i = 3; i <= words.length + 2; i += 3) {
        const text = words.slice(0, i).join("");
        world.set({
          chats: {
            list: {
              ...cut(400)(chat()),
              items: [
                ...cut(400)(chat()).items,
                { id: "c5", k: "say", text, streaming: i < words.length },
              ],
            },
          },
        });
        await wait(210);
      }
      await wait(1800);
    },
  ),
  m(
    "A session",
    "one-switch",
    "Set piece",
    "Chat ↔ terminal",
    "The chat tilts away, the terminal wipes in behind a line of light",
    async ({ put, wait, tap }) => {
      put("/sessions/list");
      await wait(1000);
      tap(".tog button", "Terminal");
      await wait(3400);
      tap(".tog button", "Chat");
      await wait(1800);
    },
  ),
  m(
    "A session",
    "one-ask",
    "State",
    "The agent asks you",
    "The question comes at the end of the chat, answers first",
    async ({ world, put, wait }) => {
      put("/sessions/list");
      await wait(1000);
      world.chatSet("list", (c) => ({
        ...c,
        items: [
          ...c.items,
          {
            id: "a1",
            k: "ask",
            ask: {
              id: "a1",
              text: "Keep the old list behind a setting, or remove it?",
              options: ["Remove it", "Keep a setting"],
              at: now(),
            },
          },
        ],
      }));
      world.session("list", { state: "need", status: "Waiting on you" });
      await wait(3200);
    },
  ),
  m(
    "A session",
    "one-gone",
    "State",
    "It is over",
    "A link to a session that has ended",
    async ({ put, wait }) => {
      put("/sessions/gone");
      await wait(3000);
    },
  ),
  m(
    "A terminal",
    "term-open",
    "Transition",
    "Opens and types",
    "Lines print as they arrive; the phone has a row of keys",
    async ({ put, wait }) => {
      put("/sessions/code");
      await wait(3800);
    },
  ),
  m(
    "New session",
    "new-sheet",
    "Transition",
    "The new-session sheet",
    "Pick an agent, say what you want, Start",
    async ({ put, wait, tap, type, ui }) => {
      put("/");
      await wait(700);
      ui().begin();
      await wait(800);
      tap(".kinds button", "opencode");
      await wait(400);
      await type(".nw textarea", "Add a notifications page to Settings");
      await wait(700);
      tap(".nw .btn.p");
      await wait(2600);
    },
  ),
  m(
    "⌘K",
    "pal-open",
    "Transition",
    "Open, type, jump",
    "Results close up as you type; Enter jumps",
    async ({ put, wait, type, ui, tap }) => {
      put("/");
      await wait(700);
      ui().find();
      await wait(1100);
      await type(".pal input", "pass");
      await wait(900);
      tap(".hit");
      await wait(1900);
    },
    "website",
  ),
  m(
    "Artifacts",
    "art-empty",
    "State",
    "No docs yet",
    "DevRex stands watch, and the page says how a doc gets made",
    async ({ put, wait }) => {
      put("/artifacts");
      await wait(4000);
    },
  ),
  m(
    "History",
    "hist-load",
    "Loading",
    "Loads",
    "Card shapes, then the summaries, newest first",
    async ({ world, put, wait }) => {
      world.hide("history");
      put("/history");
      await wait(2200);
      world.reset();
      await wait(1900);
    },
  ),
  m(
    "History",
    "hist-search",
    "Transition",
    "Search",
    "What stops matching goes, the rest closes up",
    async ({ put, wait, type }) => {
      put("/history");
      await wait(900);
      await type(".search input", "boot");
      await wait(1500);
      await type(".search input", "");
      await wait(1400);
    },
  ),
  m(
    "Settings",
    "set-toggle",
    "State",
    "Change and save",
    "No Save button: a short note says it is kept",
    async ({ put, wait, tap }) => {
      put("/settings");
      await wait(1000);
      tap(".sw");
      await wait(2600);
      tap(".srow .fl button", "Batched");
      await wait(2000);
    },
  ),
  m(
    "devbox",
    "box-load",
    "Loading",
    "Loads",
    "The line draws, the bar fills",
    async ({ world, put, wait }) => {
      world.hide("load");
      put("/devbox");
      await wait(2200);
      world.set({ load: load() });
      await wait(2200);
    },
  ),
  m(
    "devbox",
    "box-live",
    "Live",
    "Memory, live",
    "A new reading each second",
    async ({ world, put, wait }) => {
      put("/devbox");
      for (let k = 0; k < 6; k++) {
        await wait(1000);
        const l = world.store.state.load ?? load();
        const d = Math.sin(k * 1.9) * 0.12 * GIB;
        const parts = l.memory.parts.map((p, i) => (i === 0 ? { ...p, bytes: p.bytes + d } : p));
        world.load({
          memory: { ...l.memory, parts },
          history: [...l.history.slice(1), parts.reduce((a, p) => a + p.bytes, 0)],
        });
      }
    },
  ),
  m(
    "devbox",
    "box-stop",
    "Transition",
    "Stop a leftover",
    "The memory it held comes back",
    async ({ world, put, wait, tap }) => {
      const l = load();
      const parts = [
        ...l.memory.parts,
        { name: "feed lint fix's dev stack", bytes: 1.1 * GIB, kind: "leftover" as const },
      ];
      world.load({ memory: { ...l.memory, parts }, history: l.history.map((v) => v + 1.25 * GIB) });
      put("/devbox");
      await wait(1000);
      tap(".ka .btn.w");
      await wait(1200);
      for (let k = 1; k <= 12; k++) {
        const h = world.store.state.load?.history ?? [];
        world.load({ history: [...h.slice(1), (3.4 + 1.1 * Math.exp(-k * 0.8)) * GIB] });
        await wait(130);
      }
      await wait(1400);
    },
  ),
  m(
    "devbox",
    "box-full",
    "State",
    "Nearly full",
    "It warns before one more agent, and still lets you",
    async ({ world, put, wait }) => {
      put("/devbox");
      await wait(900);
      const l = load();
      world.load({
        room: 0,
        memory: {
          ...l.memory,
          parts: [
            ...l.memory.parts.slice(0, 4),
            { name: "feed lint fix", bytes: 1.3 * GIB, kind: "leftover" },
            ...l.memory.parts.slice(4),
          ],
        },
      });
      await wait(3400);
    },
  ),
  m(
    "Getting around",
    "nav-page",
    "Transition",
    "Changing page",
    "The old page falls back, the new one condenses in",
    async ({ put, wait, ui }) => {
      put("/");
      for (const p of ["/sessions", "/history", "/settings", "/"]) {
        await wait(1500);
        ui().go(p);
      }
      await wait(1500);
    },
  ),
  m(
    "Getting around",
    "nav-push",
    "Transition",
    "Push and back",
    "A session pushes in over the dimmed list",
    async ({ put, wait, tap }) => {
      put("/sessions");
      await wait(1000);
      tap('[data-key="list"]');
      await wait(2000);
      tap(".bk");
      await wait(1500);
    },
    "phone",
  ),
  m(
    "Waking",
    "standby",
    "Screen",
    "Powered down",
    "Only your press wakes it",
    async ({ world, put, wait }) => {
      put("/");
      world.set({ power: { state: "asleep", since: now() - 38 * MIN } });
      await wait(4000);
    },
  ),
  m(
    "Waking",
    "asleep-phone",
    "State",
    "While devbox sleeps",
    "Home and Sessions as they last stood, without their colour",
    async ({ world, put, wait, ui }) => {
      put("/");
      await wait(900);
      world.set({ power: { state: "asleep", since: now() - 38 * MIN } });
      await wait(2300);
      ui().go("/sessions");
      await wait(2300);
      world.set({ power: { state: "awake", since: now() } });
      await wait(1900);
    },
    "phone",
  ),
  m(
    "Waking",
    "boot",
    "Set piece",
    "Powering up",
    "The ring, the fins and the repos follow the real wake",
    async ({ world, put, wait }) => {
      put("/");
      await world.wake();
      await wait(3800);
    },
  ),
  m(
    "Waking",
    "boot-fail",
    "State",
    "It did not wake",
    "What went wrong, and a way to try again",
    async ({ world, put, wait }) => {
      put("/");
      world.set({
        power: {
          state: "waking",
          since: now(),
          wake: {
            began: now(),
            phase: 1,
            part: 0.4,
            took: [3200],
            usual: 22_000,
            repos: [],
            error: "The saved memory could not be restored, and a clean start failed too.",
          },
        },
      });
      await wait(4600);
    },
  ),
  m(
    "Waking",
    "mismatch",
    "State",
    "Rex version mismatch",
    "It stops rather than guess",
    async ({ world, put, wait }) => {
      put("/");
      world.set({ power: { state: "awake", since: now(), mismatch: { speaks: 33, tested: 31 } } });
      await wait(4600);
    },
  ),
  m(
    "The line",
    "offline",
    "State",
    "Offline",
    "The page loses its colour, and says how old it is",
    async ({ world, put, wait }) => {
      put("/");
      await wait(1000);
      world.set({ line: "offline", seen: now() - 2 * MIN });
      await wait(2800);
      world.set({ line: "live" });
      await wait(1300);
    },
  ),
  m(
    "The line",
    "line-drop",
    "Live",
    "The line drops",
    "A small pill, only after two seconds",
    async ({ world, put, wait }) => {
      put("/sessions");
      await wait(1200);
      world.set({ line: "trying" });
      await wait(2300);
      world.set({ line: "live" });
      world.session("gateway", { status: "Running tests" });
      await wait(1900);
    },
  ),
  m(
    "The line",
    "line-reset",
    "Loading",
    "Away for too long",
    "Everything is read once more",
    async ({ world, put, wait }) => {
      put("/sessions");
      await wait(900);
      world.set({ line: "reading" });
      await wait(1700);
      world.set({ line: "live" });
      await wait(1900);
    },
  ),
  m(
    "The line",
    "refused",
    "State",
    "A tap that is refused",
    "It shows at once, and goes back with the reason",
    async ({ world, put, wait, tap }) => {
      put("/settings");
      await wait(900);
      world.refuse = "no";
      tap(".sw");
      await wait(2600);
    },
  ),
];
