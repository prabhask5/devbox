import type { Act, Backend, TerminalLine, TerminalSink } from "../backend.ts";
import { EMPTY, Store } from "../store.ts";
import type { State } from "../store.ts";
import type { Chat, Doc, Ended, Load, MemoryPart, Session, Settings } from "../types.ts";

// Invented work: a devbox with a few sessions, for looking at. Nothing here reaches a devbox.

const S = 1000;
const M = 60 * S;
const H = 60 * M;
const GIB = 1024 ** 3;

/** The demo's clock starts here every time, so that it always says the same. */
const START = new Date(2026, 11, 24, 23, 10, 0).getTime();
let began = performance.now();
export const now = (): number => START + performance.now() - began;

const wave = (seed: number): number[] =>
  Array.from({ length: 30 }, (_, i) =>
    Math.round(
      14 + 76 * Math.abs(Math.sin(i * seed * 0.37 + seed) * Math.cos(i * 0.21 + seed * 2)),
    ),
  );

export const sessions = (): Session[] => [
  {
    id: "list",
    agent: "cc",
    title: "Session list",
    place: "devbox",
    state: "run",
    status: "Running tests",
    started: START - 12 * M - 5 * S,
    activity: wave(3),
    docs: [],
    preview: [
      [["$", "dim"], [" qa web --route /sessions"]],
      [["dev stack up in 2.1 s", "dim"]],
      [["▸", "ok"], [" scrolling 500 rows…"]],
    ],
  },
  {
    id: "gateway",
    agent: "cx",
    title: "Gateway passkeys",
    place: "devbox",
    state: "run",
    status: "Writing code",
    started: START - 25 * M - 5 * S,
    activity: wave(8),
    docs: [],
    preview: [
      [["edit", "dim"], [" gateway/auth/passkey.go"]],
      [["+ func (s *Store) Verify(", "ok"]],
      [["+     ctx, credID []byte,", "ok"]],
    ],
  },
  {
    id: "passkey",
    agent: "cc",
    title: "Passkey sign-in",
    place: "devbox",
    state: "need",
    status: "Waiting on you",
    started: START - H - 5 * S,
    activity: wave(4),
    docs: ["passkey"],
    preview: [
      [["plan", "dim"], [" cookie, then code-server"]],
      [["? How long should the", "ask"]],
      [["  sign-in cookie last", "ask"]],
    ],
    ask: {
      id: "q1",
      text: "How long should the sign-in cookie last?",
      options: ["30 days", "Until it closes"],
      at: START - 2 * M - 5 * S,
    },
  },
  {
    id: "init",
    agent: "cx",
    title: "moi init tests",
    place: "moi",
    state: "need",
    status: "Waiting on you",
    started: START - 2 * H - 5 * S,
    activity: wave(6),
    docs: [],
    preview: [
      [["$", "dim"], [" cargo test init"]],
      [
        ["14 passed", "ok"],
        [", 1 ignored", "dim"],
      ],
      [["? real btrfs pool or fake", "ask"]],
    ],
    ask: {
      id: "q2",
      text: "A real btrfs pool in the test, or the fake one?",
      options: ["Fake pool", "Real pool"],
      at: START - 12 * M - 5 * S,
    },
  },
  {
    id: "logs",
    agent: "tm",
    title: "logs",
    place: "devbox",
    note: "tail -f",
    state: "run",
    status: "Streaming",
    started: START - 96 * M - 5 * S,
    activity: wave(5),
    docs: [],
    preview: [
      [["00:41:07", "dim"], [" GET /planner 200"]],
      [["00:41:09", "dim"], [" build "], ["done", "ok"], [" 0.4 s"]],
      [["00:41:12", "dim"], [" GET /api/day 200"]],
    ],
  },
  {
    id: "offline",
    agent: "cc",
    title: "stellar offline cache",
    place: "stellar",
    state: "sleep",
    status: "Resumes 14:00",
    started: START - 3 * H,
    activity: wave(2),
    docs: [],
    preview: [
      [["usage limit reached", "dim"]],
      [["saved at step 4 of 6", "dim"]],
      [["resumes at 14:00", "dim"]],
    ],
  },
  {
    id: "lint",
    agent: "oc",
    title: "feed lint fix",
    place: "feed",
    state: "fail",
    status: "Exited with an error",
    started: START - 40 * M,
    activity: wave(7),
    docs: [],
    preview: [
      [["$", "dim"], [" pnpm lint"]],
      [["✕ 3 problems (3 errors)", "bad"]],
      [["exit code 2", "bad"]],
    ],
    ask: {
      id: "q3",
      text: "Stopped: eslint exited with code 2",
      options: [],
      at: START - 25 * M - 5 * S,
      stopped: true,
    },
  },
  {
    id: "code",
    agent: "tm",
    title: "~/code",
    place: "devbox",
    note: "zsh",
    state: "idle",
    status: "Idle",
    started: START - 5 * H,
    activity: wave(1),
    docs: [],
    preview: [
      [["~/code", "ok"], [" git status"]],
      [["On branch main, clean", "dim"]],
      [["~/code", "ok"], [" ▌"]],
    ],
  },
];

const part = (name: string, gib: number, kind: MemoryPart["kind"]): MemoryPart => ({
  name,
  bytes: gib * GIB,
  kind,
});
const line = (): number[] =>
  Array.from(
    { length: 48 },
    (_, i) => (2.5 + Math.sin(i / 6) * 0.35 + Math.sin(i * 1.7) * 0.07 + i * 0.016) * GIB,
  );

export const load = (): Load => ({
  memory: {
    total: 5 * GIB,
    parts: [
      part("Session list", 1.1, "session"),
      part("Gateway passkeys", 0.74, "session"),
      part("moi init tests", 0.52, "session"),
      part("~/code", 0.06, "session"),
      part("The system", 0.98, "system"),
    ],
  },
  cpus: 3,
  cpu: 0.41,
  disk: { used: 31 * GIB, total: 60 * GIB },
  history: line(),
  keeping: [
    {
      id: "k1",
      name: "feed lint fix's dev stack",
      why: "Its session closed 2 h ago",
      leftover: true,
      bytes: 1.1 * GIB,
    },
    {
      id: "k2",
      name: "npm run dev in ~/code",
      why: "Running for 40 min",
      leftover: false,
      bytes: 0,
    },
  ],
  sleepsAfter: 5 * M,
  room: 2,
});

const at = (daysAgo: number, h: number): number =>
  new Date(2026, 11, 24 - daysAgo, h, 0, 0).getTime();
const history = (): Ended[] => [
  {
    id: "h1",
    agent: "cc",
    title: "Boot screen",
    summary: "Full-screen power-up with the mascot, five wake phases and real timings.",
    ended: at(0, 20),
    took: 72 * M,
    files: 14,
    tokens: 212_000,
  },
  {
    id: "h2",
    agent: "cx",
    title: "Dashboard page",
    summary: "Needs-you cards you can answer in place, and the reactor ring.",
    ended: at(0, 18),
    took: 48 * M,
    files: 9,
    tokens: 140_000,
  },
  {
    id: "h3",
    agent: "cc",
    title: "Why does moi up hang on Fedora?",
    summary: "firewalld blocked the bridge. The fix opens it and says so in doctor.",
    ended: at(2, 15),
    took: 22 * M,
    files: 2,
    tokens: 61_000,
  },
  {
    id: "h4",
    agent: "oc",
    title: "Ghostty theme tweaks",
    summary: "You closed it: the colours were wrong in the light theme.",
    ended: at(3, 11),
    took: 9 * M,
    files: 1,
    tokens: 18_000,
  },
];

const settings = (): Settings => ({
  notify: { needs: "now", system: "now" },
  quiet: { on: true, from: "22:00", to: "07:00" },
  agents: [
    { kind: "cc", signedIn: true, plan: "Max plan" },
    { kind: "cx", signedIn: true, plan: "ChatGPT Pro" },
    { kind: "oc", signedIn: false },
  ],
  devices: [{ id: "d1", name: "MacBook Pro", how: "Passkey", here: true, seen: START }],
  repos: ["devbox", "dotfiles", "feed", "moi", "stellar"].map((name) => ({
    name,
    state: "Synced 12 min ago",
  })),
  keys: ["esc", "tab", "ctrl", "↑", "↓", "|", "~", "/"],
  look: "system",
});

export const SAID =
  "It holds 120 fps with nothing dropped, on the website and at phone size. Pushing the branch now.";
export const chat = (): Chat => ({
  items: [
    {
      id: "c1",
      k: "you",
      text: "Make the Sessions list scroll at 120 fps with 500 sessions in it. Keep the card heights stable.",
    },
    {
      id: "c2",
      k: "say",
      text: "I'll draw only the rows in view plus a few either side. Every card is 92 px tall, so scrolling never has to measure anything.",
    },
    {
      id: "c3",
      k: "tools",
      tools: [
        { id: "t1", name: "Read", arg: "sessions/List.tsx", ms: 100 },
        {
          id: "t2",
          name: "Edit",
          arg: "sessions/List.tsx",
          ms: 400,
          diff: [
            ["-", "return sessions.map(s => <Card s={s} />)"],
            ["+", "const rows = useVirtualRows(sessions.length, 92)"],
            ["+", "return rows.map(i => <Card s={sessions[i]} />)"],
          ],
        },
        { id: "t3", name: "Run", arg: "qa web --route /sessions", ms: 4100 },
      ],
    },
    { id: "c4", k: "say", text: SAID },
  ],
  todos: [
    { text: "Measure with 500 sessions", state: "done" },
    { text: "Fixed heights, virtual rows", state: "done" },
    { text: "Check website and phone", state: "now" },
    { text: "Push the branch", state: "next" },
  ],
  files: [
    { path: "sessions/List.tsx", added: 38, removed: 12, fresh: false },
    { path: "sessions/useVirtualRows.ts", added: 40, removed: 0, fresh: true },
    { path: "tests/sessions.spec.ts", added: 21, removed: 0, fresh: false },
  ],
  model: "Opus",
  effort: "High effort",
});

const G = "\u001b[32m";
const D = "\u001b[90m";
const X = "\u001b[0m";
const AGENT_SCREEN = [
  `${G}~/code/devrex${X} qa web --route /sessions`,
  `${D}dev stack up in 2.1 s${X}`,
  "",
  "scrolled 500 rows in 4.1 s",
  `frame p50 ${G}4.2 ms${X}  p95 ${G}6.8 ms${X}  dropped ${G}0${X}`,
  `${G}✓ passed${X}`,
  "",
  `${G}~/code/devrex${X} git push -u origin session-list`,
  `${D}3 commits, branch session-list${X}`,
  "",
  `${G}~/code/devrex${X} `,
];
const SHELL_SCREEN = [
  `${G}~/code${X} ls`,
  "devbox  devrex  dotfiles  feed  moi  stellar",
  "",
  `${G}~/code${X} cd moi && cargo test --quiet`,
  "running 412 tests",
  `${D}........................................${X}`,
  `${G}test result: ok.${X} 412 passed; 0 failed`,
  "",
  `${G}~/code/moi${X} docker ps --format "{{.Names}}"`,
  "stellar-dev",
  "stellar-db",
  "feed-dev",
  "",
  `${G}~/code/moi${X} `,
];

const LOG_SCREEN = [
  `${G}~/code/stellar${X} tail -f dev.log`,
  `${D}00:40:58${X} dev server on :5173`,
  `${D}00:41:02${X} GET / 200`,
  `${D}00:41:07${X} GET /planner 200`,
  `${D}00:41:08${X} src/Day.tsx changed`,
  `${D}00:41:09${X} build ${G}done${X} 0.4 s`,
  `${D}00:41:12${X} GET /api/day 200`,
  "",
];
const SCREENS: Record<string, string[]> = { code: SHELL_SCREEN, logs: LOG_SCREEN };

const awake = (): State => ({
  ...EMPTY,
  seen: START,
  power: { state: "awake", since: START - 134 * M - 5 * S },
  sessions: sessions(),
  load: load(),
  history: history(),
  settings: settings(),
  docs: { list: [], bin: [] },
  chats: { list: chat() },
});

type Part = "sessions" | "load" | "docs" | "history" | "settings";

export class World implements Backend {
  readonly demo = true;
  readonly store = new Store();
  /** What the next acts are refused with, to show a refusal. */
  refuse: string | undefined;
  /** Called with each act, so that a moment can play what comes of it. */
  onAct: ((a: Act) => void) | undefined;

  constructor() {
    this.reset();
  }

  reset(change: Partial<State> = {}): void {
    began = performance.now();
    this.refuse = undefined;
    this.onAct = undefined;
    this.store.reset({ ...awake(), ...change });
  }

  /** Forgets a part, so that its page shows its shape until `give`. */
  hide(...parts: Part[]): void {
    const { sessions, load, docs, history, settings, ...rest } = this.store.state;
    const all = { sessions, load, docs, history, settings };
    this.store.reset(
      Object.fromEntries(
        Object.entries({ ...rest, ...all }).filter(
          ([k, v]) => v !== undefined && !parts.some((p) => p === k),
        ),
      ) as unknown as State,
    );
  }

  set(change: Partial<State>): void {
    this.store.set(change);
  }

  session(id: string, change: Partial<Session> | "gone"): void {
    const list = this.store.state.sessions ?? [];
    this.set({
      sessions:
        change === "gone"
          ? list.filter((s) => s.id !== id)
          : list.map((s) => (s.id === id ? { ...s, ...change } : s)),
    });
  }

  answered(id: string, status = "Writing code"): void {
    const list = this.store.state.sessions ?? [];
    this.set({
      sessions: list.map((s) => {
        if (s.id !== id) return s;
        const next: Session = { ...s, state: "run", status };
        delete next.ask;
        return next;
      }),
    });
  }

  load(change: Partial<Load>): void {
    const had = this.store.state.load;
    if (had !== undefined) this.set({ load: { ...had, ...change } });
  }

  chatSet(id: string, f: (c: Chat) => Chat): void {
    const had = this.store.state.chats[id] ?? chat();
    this.set({ chats: { ...this.store.state.chats, [id]: f(had) } });
  }

  need(): void {
    /* everything is there, or a moment hides it */
  }
  signedIn(): boolean {
    return true;
  }

  act(a: Act): Promise<{ id?: string }> {
    this.onAct?.(a);
    if (this.refuse !== undefined) return Promise.reject(new Error(this.refuse));
    switch (a.do) {
      case "answer":
        setTimeout(() => {
          this.answered(a.session);
        }, 320);
        break;
      case "send":
        this.chatSet(a.session, (c) => ({
          ...c,
          items: [...c.items, { id: a.id, k: "you", text: a.text }],
        }));
        this.session(a.session, { state: "run", status: "Thinking" });
        break;
      case "interrupt":
        this.session(a.session, { state: "idle", status: "Stopped by you" });
        break;
      case "start": {
        const id = `new${String(Math.round(performance.now()))}`;
        const s: Session = {
          id,
          agent: a.agent as Session["agent"],
          title: a.text === "" ? "~/code" : a.text.slice(0, 40),
          place: a.repo,
          state: "run",
          status: "Starting",
          started: now(),
          activity: wave(9),
          docs: [],
          preview: [
            [
              ["starting in ~/code/", "dim"],
              [a.repo, "dim"],
            ],
            [["▸", "ok"], [" reading the repo…"]],
            [[" "]],
          ],
        };
        setTimeout(() => {
          this.set({
            sessions: [s, ...(this.store.state.sessions ?? [])],
            chats: {
              ...this.store.state.chats,
              [id]: {
                ...chat(),
                items: [{ id: "m", k: "you", text: a.text }],
                todos: [],
                files: [],
              },
            },
          });
        }, 500);
        return Promise.resolve({ id });
      }
      case "stop":
        return new Promise((done) => {
          setTimeout(() => {
            const l = this.store.state.load;
            if (l !== undefined)
              this.load({
                keeping: l.keeping.filter((k) => k.id !== a.keeper),
                memory: { ...l.memory, parts: l.memory.parts.filter((p) => p.kind !== "leftover") },
              });
            done({});
          }, 1100);
        });
      case "sleep":
        this.set({ power: { state: "asleep", since: now() } });
        break;
      case "wake":
        void this.wake();
        break;
      default:
        break;
    }
    return Promise.resolve({});
  }

  /** A wake as the real one goes: five phases, and the repositories three at a time in the last. */
  async wake(speed = 1): Promise<void> {
    const plan = [
      { name: "devbox", commits: 2, a: 0.08, b: 0.4 },
      { name: "devrex", commits: 4, a: 0.12, b: 0.64 },
      { name: "dotfiles", commits: 0, a: 0.16, b: 0.32 },
      { name: "feed", commits: 1, a: 0.32, b: 0.72 },
      { name: "moi", commits: 3, a: 0.4, b: 0.93 },
      { name: "stellar", commits: 0, a: 0.64, b: 0.86 },
    ];
    const took = [3200, 6000, 4100, 2800, 5500];
    const start = now();
    const put = (phase: number, p: number): void => {
      this.set({
        power: {
          state: "waking",
          since: start,
          wake: {
            began: start,
            phase,
            part: p,
            took: took.slice(0, phase),
            usual: 22_000,
            repos: plan.map((r) => {
              const v =
                phase < 4 ? 0 : phase > 4 ? 1 : Math.min(1, Math.max(0, (p - r.a) / (r.b - r.a)));
              return {
                name: r.name,
                commits: r.commits,
                part: v,
                state: v >= 1 ? "ok" : v > 0 ? "get" : "wait",
              };
            }),
          },
        },
      });
    };
    const mine = (this.waking = {});
    for (let phase = 0; phase < 5; phase++) {
      const ms = (phase === 4 ? 2600 : 1040) / speed;
      const t0 = performance.now();
      for (;;) {
        const p = Math.min(1, (performance.now() - t0) / ms);
        put(phase, p);
        if (p >= 1) break;
        await new Promise((r) => setTimeout(r, 40));
        if (this.waking !== mine) return;
      }
    }
    put(5, 0);
    this.set({ power: { state: "awake", since: now() } });
  }
  private waking: object = {};

  chat(): () => void {
    return () => undefined;
  }

  terminal(session: string, sink: TerminalSink): TerminalLine {
    const lines = SCREENS[session] ?? AGENT_SCREEN;
    const stops: ReturnType<typeof setTimeout>[] = [];
    lines.forEach((l, i) =>
      stops.push(
        setTimeout(
          () => {
            sink.data(l + (i < lines.length - 1 ? "\r\n" : ""));
          },
          200 + i * 110,
        ),
      ),
    );
    this.sinks.add(sink);
    return {
      write: (d) => {
        sink.data(
          d === "\r"
            ? `\r\n${G}~/code/devrex${X} `
            : d === "\u007f"
              ? "\b \b"
              : d.startsWith("\u001b")
                ? ""
                : d,
        );
      },
      resize: () => undefined,
      close: () => {
        for (const s of stops) clearTimeout(s);
        this.sinks.delete(sink);
      },
    };
  }
  readonly sinks = new Set<TerminalSink>();

  doc(_id: string, got: (d: Doc | "gone") => void): () => void {
    got("gone");
    return () => undefined;
  }
  docAt(): Promise<Doc> {
    return Promise.reject(new Error("no such version"));
  }
  searchHistory(words: string): Promise<string[]> {
    const w = words.toLowerCase();
    return Promise.resolve(
      history()
        .filter((h) => `${h.title} ${h.summary}`.toLowerCase().includes(w))
        .map((h) => h.id),
    );
  }
}
