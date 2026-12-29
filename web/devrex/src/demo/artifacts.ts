import { source } from "../pages/artifact.tsx";
import type { Author, Block, Comment, Artifact, ArtifactInfo, Version } from "../types.ts";

// The artifacts of the demo: plans and notes about invented work.

type Raw =
  | [t: "h1" | "h2" | "p" | "li", md: string]
  | [t: "task", md: string, done?: boolean]
  | [t: "table", rows: string[][]]
  | [t: "drawing", nodes: { name: string; tone?: "g" | "l" | "a" }[]];

const blocks = (prefix: string, raw: Raw[]): Block[] =>
  raw.map((r, i): Block => {
    const id = `${prefix}${String(i + 1)}`;
    switch (r[0]) {
      case "task":
        return { id, t: "task", md: r[1], done: r[2] ?? false };
      case "table":
        return { id, t: "table", rows: r[1] };
      case "drawing":
        return {
          id,
          t: "drawing",
          nodes: r[1],
          code: `flowchart LR\n  ${r[1].map((n) => n.name).join(" --> ")}`,
        };
      default:
        return { id, t: r[0], md: r[1] };
    }
  });

/** The passkey plan, as first written and as it is after the three comments. */
export function plan(after: { access?: boolean; pin?: boolean; rest?: boolean } = {}): Block[] {
  return blocks("b", [
    ["h1", "Passkey sign-in plan"],
    ["p", "Sign in to DevRex with Face ID or Touch ID. Your passcode opens it on any device."],
    [
      "drawing",
      [
        { name: "Browser" },
        ...(after.access === true ? [{ name: "Access", tone: "a" as const }] : []),
        { name: "Gateway", tone: "g" },
        { name: "devbox", tone: "l" },
      ],
    ],
    ["h2", "Approach"],
    [
      "p",
      `The gateway keeps the passkeys, so signing in works while devbox sleeps.${after.rest === true ? " They sit on disk, so a restart loses nothing." : ""} How long it lasts is in [[Sign-in rules]].`,
    ],
    ["h2", "Steps"],
    ["task", "Keep passkeys in `gateway.db`", true],
    ["task", "Add a passkey from Settings"],
    [
      "task",
      after.pin === true
        ? "Passcode: five tries, then locked for 15 minutes"
        : "Passcode: three tries, then locked for an hour",
    ],
    ["task", "Sign-in page with the system’s own sheet"],
    ["h2", "Files touched"],
    [
      "table",
      [
        ["File", "Change"],
        ["auth/passkey.go", "new"],
        ["auth/passcode.go", "new"],
        ["web/signin.tsx", "the sheet and the keypad"],
      ],
    ],
    ["h2", "Risks"],
    ["p", "A lost phone. A second passkey, or the one-time link, gets you back in."],
  ]);
}

export const COMMENTS: {
  id: string;
  block: string;
  words?: string;
  text: string;
  answer: string;
}[] = [
  {
    id: "c1",
    block: "b3",
    text: "Show Access in front.",
    answer: "Added Access before the gateway.",
  },
  {
    id: "c2",
    block: "b5",
    words: "works while devbox sleeps",
    text: "Even if the gateway restarts?",
    answer: "Yes, and it now says why.",
  },
  {
    id: "c3",
    block: "b9",
    text: "Too strict. Five tries, 15 minutes.",
    answer: "Now five tries, 15 minutes.",
  },
];
export const notes = (state: Comment["state"], from = 0): Comment[] =>
  COMMENTS.slice(from).map(({ answer, ...c }) => ({
    ...c,
    state,
    ...(state === "done" ? { answer } : {}),
  }));

interface Seed {
  id: string;
  title: string;
  repo: string;
  by: Author;
  /** Milliseconds before now. */
  ago: number;
  pinned?: boolean;
  comments?: number;
  raw: Raw[];
}
const M = 60_000;
const H = 60 * M;
const D = 24 * H;
const SEEDS: Seed[] = [
  {
    id: "reader",
    title: "Offline reader plan",
    repo: "stellar",
    by: "cx",
    ago: H + 5000,
    pinned: true,
    raw: [
      ["h1", "Offline reader plan"],
      ["p", "Everything you saved opens on a plane. Text first, pictures when there is room."],
      [
        "drawing",
        [{ name: "Reader", tone: "g" }, { name: "Cache", tone: "l" }, { name: "stellar" }],
      ],
      ["h2", "Steps"],
      ["task", "Keep the last 200 articles", true],
      ["task", "Show what is saved, and how old it is"],
    ],
  },
  {
    id: "rules",
    title: "Sign-in rules",
    repo: "devbox",
    by: "you",
    ago: D,
    pinned: true,
    raw: [
      ["h1", "Sign-in rules"],
      [
        "table",
        [
          ["Way in", "Lasts"],
          ["Passkey", "30 days"],
          ["Passcode", "30 days"],
          ["Link", "one use"],
        ],
      ],
      ["p", "Five wrong passcodes lock it for 15 minutes. The link comes from `devbox passcode`."],
    ],
  },
  {
    id: "btrfs",
    title: "btrfs pool tests",
    repo: "moi",
    by: "cx",
    ago: D + H,
    raw: [
      ["h1", "btrfs pool tests"],
      ["p", "A fake pool for speed, a real one once a night."],
      ["h2", "Risks"],
      ["p", "Loop devices need root in CI."],
    ],
  },
  {
    id: "thought",
    title: "Thought capture, second pass",
    repo: "feed",
    by: "cc",
    ago: 2 * D,
    comments: 1,
    raw: [
      ["h1", "Thought capture, second pass"],
      ["p", "One tap to write, nothing to file."],
      ["task", "Open on the keyboard", true],
      ["task", "Send on return", true],
    ],
  },
  {
    id: "release",
    title: "moi release checklist",
    repo: "moi",
    by: "you",
    ago: 3 * D,
    raw: [
      ["h1", "moi release checklist"],
      ["task", "Backups green for a week", true],
      ["task", "Doctor passes on Fedora"],
    ],
  },
  {
    id: "fonts",
    title: "Reading fonts compared",
    repo: "feed",
    by: "oc",
    ago: 8 * D,
    raw: [
      ["h1", "Reading fonts compared"],
      [
        "table",
        [
          ["Font", "Feels"],
          ["Literata", "a book"],
          ["Inter", "an app"],
        ],
      ],
    ],
  },
];

export const markdown = (list: Block[]): string =>
  list
    .map((b, i) => {
      const before = list[i - 1];
      const item = (x: Block | undefined): boolean => x?.t === "li" || x?.t === "task";
      return `${before === undefined ? "" : item(b) && item(before) ? "\n" : "\n\n"}${source(b)}`;
    })
    .join("");

const at = (h: number, m: number): number => new Date(2026, 11, 24, h, m).getTime();
export const VERSIONS: Version[] = [
  { n: 1, by: "cc", note: "First draft", at: at(22, 4) },
  { n: 2, by: "cc", note: "Added the drawing", at: at(22, 6) },
  { n: 3, by: "cc", note: "Added the files", at: at(22, 9) },
  { n: 4, by: "you", note: "You edited Steps", at: at(22, 15) },
  { n: 5, by: "cc", note: "3 comments done", at: at(22, 24) },
];
/** How the plan was at each of its versions. */
export function version(n: number): Block[] {
  const first = plan();
  if (n === 1) return first.filter((_, i) => i < 2 || (i > 4 && i < 10));
  if (n === 2) return first.filter((_, i) => i < 3 || (i > 4 && i < 10));
  if (n === 3) return first;
  if (n === 4)
    return first.map((b) =>
      b.id === "b8" && "md" in b ? { ...b, md: `${b.md}, and name it` } : b,
    );
  return plan({ access: true, pin: true, rest: true });
}

export function passkey(o: Partial<Artifact> = {}, now = 0): Artifact {
  const list = o.blocks ?? plan();
  return {
    id: "passkey",
    title: "Passkey sign-in plan",
    repo: "devbox",
    by: "cc",
    changed: now - 2 * M - 5000,
    comments: 3,
    pinned: true,
    top: plan({ access: true, pin: true }).slice(0, 6),
    blocks: list,
    markdown: markdown(list),
    comments_: [],
    versions: VERSIONS.slice(0, 3),
    sessions: [
      { id: "passkey", title: "Passkey sign-in", agent: "cc", about: "Worked on it last" },
      { id: "gateway", title: "Gateway passkeys", agent: "cx", about: "Open, writing code" },
    ],
    ...o,
  };
}

export function artifacts(now: number): Map<string, Artifact> {
  const all = new Map<string, Artifact>([["passkey", passkey({}, now)]]);
  for (const s of SEEDS) {
    const list = blocks(`${s.id}-`, s.raw);
    all.set(s.id, {
      id: s.id,
      title: s.title,
      repo: s.repo,
      by: s.by,
      changed: now - s.ago,
      comments: s.comments ?? 0,
      pinned: s.pinned ?? false,
      top: list,
      blocks: list,
      markdown: markdown(list),
      comments_: [],
      versions: [{ n: 1, by: s.by, note: "First draft", at: now - s.ago }],
      sessions: [],
    });
  }
  return all;
}

export const info = (d: Artifact): ArtifactInfo => ({
  id: d.id,
  title: d.title,
  repo: d.repo,
  by: d.by,
  changed: d.changed,
  comments: d.comments,
  pinned: d.pinned,
  top: d.top,
  ...(d.deleted === undefined ? {} : { deleted: d.deleted }),
});
