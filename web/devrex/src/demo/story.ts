// What happens in the journeys and is nobody's press: what an agent does, and how the server is.
import type { Artifact, ChatItem, Session, Tool, Wake } from "../types.ts";
import { VERSIONS, passkey, plan } from "./artifacts.ts";
import { DIFF, SAID, planChat, saved, standing } from "./chats.ts";
import type { PlanScene, Scene } from "./chats.ts";
import { blank, load, now, savedPage, sessions } from "./world.ts";
import type { World } from "./world.ts";

const GIB = 1024 ** 3;
export const MIN = 60_000;
const wait = (ms: number): Promise<void> => new Promise((go) => setTimeout(go, ms));

/** A session that has just asked something. */
export const asking = (): Session => ({
  ...blank("cc", "Notification settings page", "devbox"),
  id: "notify",
  state: "need",
  status: "Waiting on you",
  started: now() - 5 * MIN,
  preview: [],
  ask: {
    id: "q4",
    questions: [
      {
        text: "Should every kind of notification ring at once?",
        options: [{ label: "At once" }, { label: "Batched" }],
      },
    ],
    at: now(),
  },
});

/** The reader's session in one of its scenes. */
export function scene(w: World, k: Scene, change: Partial<Session> = {}): void {
  w.chatSet("saved", saved(k, now()));
  w.put(savedPage({ ...standing[k], ...change }));
}

/** The session with the plan beside it. */
export function planned(
  w: World,
  k: PlanScene,
  artifact: Partial<Artifact> = {},
  change: Partial<Session> = {},
): void {
  w.chatSet("passkey", planChat(k));
  w.artifacts.set("passkey", passkey(artifact, now()));
  w.artifact("passkey", {});
  const { ask: _, ...had } = sessions().find((x) => x.id === "passkey") ?? blank("cc", "", "");
  const status = {
    asked: "Thinking",
    writes: "Writing an artifact",
    done: "Finished",
    sent: "Changing the artifact",
    changing: "Changing the artifact",
    changed: "Finished",
    start: "Starting",
    reads: "Reading an artifact",
    builds: "Writing code",
  }[k];
  w.put({
    ...had,
    state: status === "Finished" ? "idle" : "run",
    status,
    artifacts: ["passkey"],
    artifact: "passkey",
    ...change,
  });
}

/** What a story is told of that is still going on. */
export class Going {
  on = 0;
  run(f: () => Promise<void>): void {
    this.on++;
    void f().finally(() => {
      this.on--;
    });
  }
}

const words = SAID.split(" ");
/** An agent at work: it edits, its change unfolds, and it says so letter by letter. */
export async function works(w: World, id: string): Promise<void> {
  const first = w.store.state.chats[id]?.items.slice(0, 1) ?? [];
  const step = (n: string, ...tools: Tool[]): ChatItem => ({ id: n, k: "tools", tools });
  const put = (...items: ChatItem[]): void => {
    w.chatSet(id, (c) => ({ ...c, items: [...first, ...items] }));
  };
  const read: Tool = { id: "t1", name: "Read", arg: "sessions/List.tsx" };
  const edit: Tool = { id: "t2", name: "Edit", arg: "sessions/List.tsx" };
  const run: Tool = { id: "t3", name: "Run", arg: "qa web --route /sessions" };
  w.session(id, { status: "Reading the repo" });
  await wait(700);
  put(step("w1", read));
  await wait(700);
  put(step("w1", { ...read, ms: 100 }, edit));
  w.session(id, { status: "Writing code" });
  await wait(1300);
  const did = [
    { ...read, ms: 100 },
    { ...edit, ms: 400, diff: DIFF },
  ];
  put(step("w1", ...did, run));
  w.session(id, { status: "Running tests" });
  await wait(2200);
  const all = step("w1", ...did, { ...run, ms: 4100 });
  for (let i = 1; i <= words.length; i++) {
    put(all, {
      id: "w2",
      k: "say",
      text: `${words.slice(0, i).join(" ")} `,
      streaming: i < words.length,
    });
    await wait(70);
  }
  w.session(id, { state: "idle", status: "Finished" });
}

/** An agent writes a plan, element by element, while it is looked at. */
export async function writes(w: World, see: (block: string) => void): Promise<void> {
  const whole = plan();
  w.artifacts.set("passkey", { ...passkey({ blocks: [] }, now()), writing: "cc" });
  w.artifact("passkey", {});
  w.chatSet("passkey", planChat("writes"));
  w.session("passkey", {
    artifacts: ["passkey"],
    artifact: "passkey",
    status: "Writing an artifact",
  });
  await wait(1200);
  for (let i = 1; i <= whole.length; i++) {
    w.artifact("passkey", { blocks: whole.slice(0, i) });
    await wait(60);
    see(`b${String(i)}`);
    await wait(260);
  }
  await wait(400);
  w.artifact("passkey", ({ writing: _, ...d }) => d);
  w.chatSet("passkey", planChat("done"));
  w.session("passkey", { state: "idle", status: "Finished" });
}

/** It changes what was commented on, one after another. */
export async function fixes(w: World, see: (block: string) => void): Promise<void> {
  const { COMMENTS } = await import("./artifacts.ts");
  w.chatSet("passkey", planChat("sent"));
  w.session("passkey", { state: "run", status: "Changing the artifact" });
  await wait(900);
  w.artifact("passkey", { writing: "cc" });
  w.chatSet("passkey", planChat("changing"));
  await wait(500);
  const after = plan({ access: true, pin: true, rest: true });
  for (const [id, note] of [
    ["b3", "c1"],
    ["b5", "c2"],
    ["b9", "c3"],
  ] as const) {
    see(id);
    await wait(400);
    const next = after.find((b) => b.id === id);
    if (next !== undefined) w.block("passkey", id, () => next);
    await wait(1300);
    w.comment("passkey", note, {
      state: "done",
      answer: COMMENTS.find((c) => c.id === note)?.answer ?? "",
    });
    await wait(700);
  }
  w.artifact("passkey", ({ writing: _, ...d }) => ({ ...d, versions: VERSIONS }));
  w.chatSet("passkey", planChat("changed"));
  w.session("passkey", { state: "idle", status: "Finished" });
}

/** devbox's load goes up and down, as it does while agents work. */
export async function breathes(w: World, n: number): Promise<void> {
  const l = load();
  let at = l.history;
  for (let k = 0; k < n; k++) {
    await wait(650);
    const next = 3.4 + 0.5 * Math.sin(k * 0.9) + 0.12 * Math.sin(k * 2.3);
    at = [...at.slice(1), next * GIB];
    const more = next * GIB - l.memory.parts.slice(1).reduce((a, p) => a + p.bytes, 0);
    w.load({
      history: at,
      cpu: 0.41 + 0.3 * Math.sin(k * 1.1),
      memory: {
        ...l.memory,
        parts: l.memory.parts.map((p, i) =>
          i === 0 ? { ...p, bytes: Math.max(0.2 * GIB, more) } : p,
        ),
      },
    });
  }
}

/** A wake that ends in its second phase. */
export const failed = (): Wake => ({
  began: now() - 3200,
  phase: 1,
  part: 0.98,
  took: [1500],
  usual: 12_000,
  repos: [],
  error: "Restoring its memory failed: not enough room on the server's disk. Nothing was lost.",
  detail:
    'Error: Failed restoring checkpoint: write /var/lib/incus/…/state: no space left on device\nTried again without the saved memory: storage pool "default" is full',
});

/** An artifact another agent has just begun. */
export function appears(w: World, id: string, title: string): void {
  w.artifacts.set(id, {
    ...passkey({}, now()),
    id,
    title,
    changed: now(),
    pinned: false,
    comments: 0,
  });
  w.artifact(id, {});
}
