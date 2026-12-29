import type { Ask, Chat, ChatItem, FileDiff, Model, Session, Tool } from "../types.ts";
import { strip } from "./shots.ts";

// What the demo's agents say and do.

export const MODELS: Model[] = [
  {
    id: "claude-opus-5-6",
    name: "Opus 5.6",
    about: "Most capable, for hard work",
    efforts: ["Low", "Medium", "High", "Max"],
    effort: "High",
    default: true,
  },
  {
    id: "claude-sonnet-5-6",
    name: "Sonnet 5.6",
    about: "Quicker, for everyday work",
    efforts: ["Low", "Medium", "High"],
    effort: "Medium",
  },
  { id: "claude-haiku-5-5", name: "Haiku 5.5", about: "Quickest", efforts: [] },
];
export const CODEX: Model[] = [
  {
    id: "gpt-5.5-codex",
    name: "GPT-5.5 Codex",
    about: "Made for code",
    efforts: ["Low", "Medium", "High", "Extra high"],
    effort: "Medium",
    default: true,
  },
  {
    id: "gpt-5.5",
    name: "GPT-5.5",
    about: "For everything else",
    efforts: ["Minimal", "Low", "Medium", "High"],
    effort: "Medium",
  },
  {
    id: "gpt-5.5-mini",
    name: "GPT-5.5 mini",
    about: "Quicker",
    efforts: ["Medium", "High"],
    effort: "Medium",
  },
];
export const OPENCODE: Model[] = [
  { id: "openrouter/kimi-k3", name: "Kimi K3", about: "OpenRouter", efforts: [], default: true },
  { id: "openrouter/qwen-4-coder", name: "Qwen 4 Coder", about: "OpenRouter", efforts: [] },
  {
    id: "openrouter/glm-5",
    name: "GLM 5",
    about: "OpenRouter",
    efforts: ["Low", "High"],
    effort: "Low",
  },
];
const COMMANDS = [
  { name: "review", about: "Read the changes with fresh eyes" },
  { name: "compact", about: "Shorten what it remembers" },
  { name: "qa-web", about: "devbox: look at it in a real browser" },
  { name: "write-tests", about: "standards: tests that find bugs" },
  { name: "clear", about: "Start again in this session" },
];
const BASE = {
  model: "Opus 5.6",
  effort: "High",
  models: MODELS,
  commands: COMMANDS,
  todos: [],
  files: [],
} satisfies Partial<Chat>;

export const SAID =
  "It holds 120 fps with nothing dropped, on the website and at phone size. Pushing the branch now.";
export const DIFF: NonNullable<Tool["diff"]> = [
  ["-", "return sessions.map(s => <Card s={s} />)"],
  ["+", "const rows = useVirtualRows(sessions.length, 92)"],
  ["+", "return rows.map(i => <Card s={sessions[i]} />)"],
];
const you = (id: string, text: string): ChatItem => ({ id, k: "you", text });
const say = (id: string, text: string): ChatItem => ({ id, k: "say", text });
const tools = (id: string, ...list: Omit<Tool, "id">[]): ChatItem => ({
  id,
  k: "tools",
  tools: list.map((t, i) => ({ ...t, id: `${id}-${String(i)}` })),
});
const did = (name: string, arg: string, s: number, more: Partial<Tool> = {}): Omit<Tool, "id"> => ({
  name,
  arg,
  ms: s * 1000,
  ...more,
});
const does = (name: string, arg: string, more: Partial<Tool> = {}): Omit<Tool, "id"> => ({
  name,
  arg,
  ...more,
});

/** The session list, being made fast. */
export const list = (): Chat => ({
  ...BASE,
  items: [
    you(
      "c1",
      "Make the Sessions list scroll at 120 fps with 500 sessions in it. Keep the card heights stable.",
    ),
    say(
      "c2",
      "I'll draw only the rows in view plus a few either side. Every card is 92 px tall, so scrolling never has to measure anything.",
    ),
    tools(
      "c3",
      did("Read", "sessions/List.tsx", 0.1),
      did("Edit", "sessions/List.tsx", 0.4, { diff: DIFF }),
      did("Run", "qa web --route /sessions", 4.1),
    ),
    say("c4", SAID),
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
});

/** What the reader's agent is in the middle of. */
export type Scene = "subs" | "shots" | "machine" | "wait" | "dead" | "stop" | "choices" | "retry";
const LEAD = you("s0", "Add a Saved page to the reader, for phone and computer.");

function scene(k: Scene, now: number): ChatItem[] {
  switch (k) {
    case "subs":
      return [
        LEAD,
        say(
          "s1",
          "I'll read what is there first, then build it while two others check the change.",
        ),
        {
          id: "s2",
          k: "subs",
          subs: [
            {
              id: "u1",
              title: "Reads the current page",
              now: "14 files, no surprises",
              since: now - 130_000,
              ended: now - 60_000,
            },
            {
              id: "u2",
              title: "Reviews the change",
              now: "Found 2 things, checking the second",
              since: now - 48_000,
            },
            {
              id: "u3",
              title: "Tries it in WebKit",
              now: "Opening /settings at 390 px",
              since: now - 22_000,
            },
          ],
        },
        tools("s3", does("Edit", "reader/Saved.tsx")),
      ];
    case "shots":
      return [
        LEAD,
        tools("s1", did("Run", "pnpm build && qa web", 112, { where: "github" })),
        say(
          "s2",
          "It works in Chromium and WebKit. Here is every screen it changes, on a phone and a computer, by night and by day.",
        ),
        { id: "s3", k: "shots", count: 16, changed: 2, first: strip() },
      ];
    case "machine":
      return [
        LEAD,
        say(
          "s1",
          "The whole suite and the Android build need more room than devbox has free, so I'm running them on a GitHub machine.",
        ),
        tools(
          "s2",
          did("Run", "standards machine start", 38, { where: "github" }),
          did("Run", "docker compose up -d", 21, { where: "github" }),
          does("Run", "cargo test --workspace", { where: "github" }),
          did("Run", "xcodebuild test", 126, { where: "mac" }),
        ),
      ];
    case "wait":
      return [
        LEAD,
        say("s1", "The page is built. Now the whole suite, on a GitHub machine."),
        tools("s2", does("Run", "cargo test --workspace")),
      ];
    case "dead":
      return [
        LEAD,
        tools("s1", did("Edit", "reader/Saved.tsx", 0.4), did("Run", "pnpm typecheck", 6.2)),
        say("s2", "Types are clean. Next I'll check the empty page."),
        { id: "s3", k: "dead", agent: "cc", at: now - 4000, text: "" },
      ];
    case "stop":
      return [
        LEAD,
        tools(
          "s1",
          did("Read", "reader/Library.tsx", 0.1),
          does("Edit", "reader/Library.tsx", { stopped: true }),
        ),
        { id: "s2", k: "note", icon: "stop", text: "You stopped it after 41 s" },
      ];
    case "choices":
      return [
        LEAD,
        say("s1", "The page is built. One thing before I check it."),
        {
          id: "s2",
          k: "ask",
          ask: {
            id: "q8",
            at: now,
            questions: [
              {
                text: "Which devices should the Saved page be checked on?",
                many: true,
                options: [
                  { label: "iPhone, small and large", note: "390 and 440 px, WebKit" },
                  { label: "A computer", note: "Chromium and WebKit" },
                  { label: "A tablet", note: "not used by anyone yet" },
                ],
              },
              {
                text: "Should the page open on what was saved last?",
                options: [
                  { label: "The newest first", note: "as the library does" },
                  { label: "Where I left off" },
                ],
              },
            ],
          },
        },
      ];
    case "retry":
      return [
        LEAD,
        tools(
          "s1",
          did("Run", "pnpm e2e saved.spec.ts", 12, { failed: true }),
          did("Run", "pnpm e2e saved.spec.ts", 11, { failed: true }),
        ),
        say(
          "s2",
          "Same failure twice: the browser on devbox runs out of memory. I'll run it on a GitHub machine instead.",
        ),
        tools("s3", did("Run", "pnpm e2e saved.spec.ts", 9, { where: "github" })),
        say("s4", "It passes there."),
      ];
  }
}

/** What devbox asks when no machine came for ten minutes. */
export const NONE = (now: number): Ask => ({
  id: "q-wait",
  at: now,
  questions: [
    {
      text: "No GitHub machine is free yet. cargo test --workspace has waited 10 min.",
      options: [
        { label: "Keep waiting" },
        { label: "Run it on devbox" },
        { label: "Skip it, let CI run it" },
      ],
    },
  ],
});

export const saved = (k: Scene, now: number): Chat => ({
  ...BASE,
  items: scene(k, now),
  todos: [
    { text: "Read the current pages", state: "done" },
    { text: "Build the Saved page", state: "done" },
    { text: "Check phone and computer", state: "now" },
    { text: "Push the branch", state: "next" },
  ],
  files: [
    { path: "reader/Saved.tsx", added: 38, removed: 12, fresh: false },
    { path: "reader/store.ts", added: 9, removed: 1, fresh: false },
    { path: "tests/saved.spec.ts", added: 54, removed: 0, fresh: true },
  ],
  shots: { count: 16, changed: 2, first: strip() },
  machine:
    k === "wait"
      ? { system: "Linux", state: "waits", since: now - 10 * 60_000 + 2500, step: "s2-0" }
      : { system: "Linux", state: "up", since: now - 12 * 60_000 },
});
/** How the session stands with that. */
export const standing: Record<Scene, Pick<Session, "state" | "status">> = {
  subs: { state: "run", status: "Working" },
  shots: { state: "idle", status: "Finished" },
  machine: { state: "run", status: "Working" },
  wait: { state: "run", status: "Working" },
  dead: { state: "stop", status: "Stopped" },
  stop: { state: "need", status: "Waiting on you" },
  choices: { state: "need", status: "Waiting on you" },
  retry: { state: "run", status: "Working" },
};

export const reviewer = (): ChatItem[] => [
  {
    id: "r1",
    k: "say",
    quiet: true,
    text: "Claude Code asked: review the change in reader/Saved.tsx with fresh eyes. Report bugs, not style.",
  },
  tools("r2", did("Read", "reader/Saved.tsx", 0.1), did("Read", "reader/store.ts", 0.1)),
  say(
    "r3",
    "Two findings. Saving the same article twice adds it twice. And the empty page flashes before the first load.",
  ),
  tools("r4", does("Run", "qa web --route /saved")),
];

export const CHANGES: FileDiff[] = [
  {
    path: "reader/Saved.tsx",
    added: 38,
    removed: 12,
    lines: [
      [" ", "export function Saved() {"],
      ["-", "  const items = useArticles();"],
      ["+", "  const items = useSaved();"],
      ["+", "  if (items === undefined) return <Shape />;"],
      [" ", "  return ("],
      [" ", "    <List>"],
      ["+", "      {items.length === 0 && <Empty />}"],
      [" ", "      {items.map((a) => ("],
    ],
  },
  {
    path: "reader/store.ts",
    added: 9,
    removed: 1,
    lines: [
      ["-", "const kept = new Map();"],
      ["+", 'const kept = await open("saved");'],
      ["+", "export const save = (a: Article) => kept.set(a.id, a);"],
    ],
  },
  {
    path: "tests/saved.spec.ts",
    added: 54,
    removed: 0,
    lines: [
      ["+", 'test("saving twice keeps one", async ({ page }) => {'],
      ["+", '  await page.goto("/saved");'],
    ],
  },
];

// The conversation about the plan.
const DOC = (more: Partial<Tool>): Omit<Tool, "id"> => ({
  name: "Artifact",
  arg: "Passkey sign-in plan",
  ...more,
});
const ASKED = you("p0", "Make a plan for signing in with a passkey. Don't build anything yet.");
const HERE = "The plan is beside us. The one thing I'd look at first is the passcode rule.";
export type PlanScene =
  "asked" | "writes" | "done" | "sent" | "changing" | "changed" | "start" | "reads" | "builds";
export function planChat(k: PlanScene): Chat {
  const items = ((): ChatItem[] => {
    switch (k) {
      case "asked":
        return [ASKED];
      case "writes":
        return [
          ASKED,
          say("p1", "I'll look at how the gateway signs you in today, then write it up."),
          tools("p2", did("Read", "gateway/auth.go", 0.1), DOC({})),
        ];
      case "done":
        return [
          ASKED,
          tools(
            "p2",
            did("Read", "gateway/auth.go", 0.1),
            DOC({ said: "new", artifact: "passkey" }),
          ),
          say("p3", HERE),
        ];
      case "sent":
      case "changing":
      case "changed":
        return [
          tools("p2", DOC({ said: "new", artifact: "passkey" })),
          say("p3", HERE),
          {
            id: "p4",
            k: "comments",
            artifact: "the plan",
            fresh: k === "sent",
            texts: [
              "Show Access in front.",
              "Even if the gateway restarts?",
              "Too strict. Five tries, 15 minutes.",
            ],
          },
          ...(k === "sent"
            ? []
            : [
                tools(
                  "p5",
                  DOC(k === "changing" ? {} : { said: "3 changes", artifact: "passkey" }),
                ),
              ]),
          ...(k === "changed"
            ? [
                say(
                  "p6",
                  "All three are in. Access now sits in front in the drawing, and the passcode allows five tries.",
                ),
              ]
            : []),
        ];
      default:
        return [
          you("p0", "Read the passkey plan, then build the first step."),
          ...(k === "start"
            ? []
            : [
                tools(
                  "p1",
                  DOC(k === "reads" ? {} : { said: "read", artifact: "passkey" }),
                  ...(k === "builds" ? [does("Edit", "auth/passkey.go")] : []),
                ),
              ]),
          ...(k === "builds"
            ? [
                say(
                  "p2",
                  "I've read it. Starting with the passkeys in gateway.db, then their tests.",
                ),
              ]
            : []),
        ];
    }
  })();
  return {
    ...BASE,
    items,
    todos: [
      { text: "Read the passkey plan", state: "done" },
      { text: "Keep passkeys in gateway.db", state: "now" },
      { text: "Add a passkey from Settings", state: "next" },
      { text: "The passcode and its lock", state: "next" },
    ],
    files: [
      { path: "auth/passkey.go", added: 88, removed: 0, fresh: true },
      { path: "auth/passkey_test.go", added: 61, removed: 0, fresh: true },
      { path: "gateway/routes.go", added: 14, removed: 2, fresh: false },
    ],
  };
}

export const fresh = (text: string): Chat => ({
  ...BASE,
  items: text === "" ? [] : [you("m", text)],
});
