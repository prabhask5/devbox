import type { JSX } from "preact";
import type { Ui } from "../context.ts";
import { REFUSED } from "../pages/settings.tsx";
import { PowerUp } from "../pages/stages.tsx";
import type { ChatItem, Doc, Gate, Session, Tool, Wake } from "../types.ts";
import type { ClipName } from "../mech/clips.ts";
import type { Id } from "./catalog.ts";
import { SAID, DIFF, planChat, saved, standing } from "./chats.ts";
import type { PlanScene, Scene } from "./chats.ts";
import { COMMENTS, VERSIONS, notes, passkey, plan } from "./docs.ts";
import { FILES, KINDS, LENGTH, newRun, run, running } from "./github.ts";
import { Editor, Lock, Pair, Solo } from "./props.tsx";
import type { Push } from "./props.tsx";
import { blank, load, now, savedPage, sessions } from "./world.ts";
import type { World } from "./world.ts";

// How each moment is played: on the app itself, with what is pressed and what devbox says. Nothing
// here draws a page of DevRex.

export interface Stagehand {
  world: World;
  phone: boolean;
  ui: () => Ui;
  wait: (ms: number) => Promise<void>;
  /** Calls f on every frame for some time, with how far it is. */
  over: (ms: number, f: (p: number) => void) => Promise<void>;
  /** Goes to a page at once, without a transition. */
  put: (path: string) => void;
  /** Presses something, as a finger or a mouse would. */
  tap: (selector: string, text?: string) => void;
  /** Takes one of a list's values, where the list is the phone's own. */
  choose: (selector: string, value: string) => void;
  drag: (selector: string, by: { x: number; y: number }, ms: number) => Promise<void>;
  type: (selector: string, text: string, fast?: number) => Promise<void>;
  /** Scrolls so that something is seen. */
  see: (selector: string, room?: number) => void;
  /** Stands something over the app, or takes it away. */
  show: (over?: JSX.Element) => void;
}
type Play = (s: Stagehand) => Promise<void>;

const GIB = 1024 ** 3;
const MIN = 60_000;

const NOTIFY = (): Session => ({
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
        text: "Should quiet hours be on by default?",
        options: [{ label: "On" }, { label: "Off" }],
      },
    ],
    at: now(),
  },
});

/** The machine doing one thing, after another where it needs one. */
const solo =
  (clip: ClipName, title: string, about: string, ms: number, first?: ClipName): Play =>
  async ({ show, wait }) => {
    if (first !== undefined) {
      show(<Solo clip={first} title={title} about={about} />);
      await wait(900);
    }
    show(<Solo clip={clip} title={title} about={about} />);
    await wait(ms);
  };

/** The reader's session in one of its scenes. */
function scene({ world }: Stagehand, k: Scene, change: Partial<Session> = {}): void {
  world.chatSet("saved", saved(k, now()));
  world.put(savedPage({ ...standing[k], ...change }));
}
const inScene =
  (k: Scene, ms: number): Play =>
  async (s) => {
    scene(s, k);
    s.put("/sessions/saved");
    await s.wait(ms);
  };

/** The session with the plan beside it. */
function planned(
  { world, put }: Stagehand,
  k: PlanScene,
  doc: Partial<Doc> = {},
  change: Partial<Session> = {},
): void {
  world.chatSet("passkey", planChat(k));
  world.docs.set("passkey", passkey(doc, now()));
  world.doc("passkey", {});
  const { ask: _, ...had } = sessions().find((x) => x.id === "passkey") ?? blank("cc", "", "");
  const status = {
    asked: "Thinking",
    writes: "Writing a doc",
    done: "Finished",
    sent: "Changing the doc",
    changing: "Changing the doc",
    changed: "Finished",
    start: "Starting",
    reads: "Reading a doc",
    builds: "Writing code",
  }[k];
  world.put({
    ...had,
    state: status === "Finished" ? "idle" : "run",
    status,
    docs: ["passkey"],
    doc: "passkey",
    ...change,
  });
  put("/sessions/passkey");
}
/** On the phone the doc is one of three views. */
const toDoc = ({ phone, tap }: Stagehand): void => {
  if (phone) tap(".tog button", "Doc");
};
const inDoc = (s: string): string => `.doc ${s}`;

async function boot({ world, wait }: Stagehand): Promise<void> {
  void world.wake();
  await wait(9800);
}

async function live(
  s: Stagehand,
  from: number,
  to: number,
  ms: number,
  o: { early?: boolean; bad?: (t: number) => boolean } = {},
): Promise<void> {
  let last = -1;
  await s.over(ms, (p) => {
    const t = from + (to - from) * p;
    // Ten readings a second are enough: the bars move by themselves in between.
    if (p < 1 && t - last < 0.05) return;
    last = t;
    const page = running(now(), t, {
      ...(o.early === true ? { early: true } : {}),
      bad: o.bad?.(t) ?? false,
    });
    s.world.page({ ...page, repo: "feed", id: 900 });
  });
}

const sleepNow = ({ world }: Stagehand): void => {
  world.set({ power: { state: "asleep", since: now() - 38 * MIN - 5000 } });
};
const PLACES = [
  { r: "moi", n: 213 },
  { r: "stellar", n: 48 },
  { r: "devbox", n: 212 },
  { r: "feed", n: 38 },
  { r: "devbox", n: 209 },
  { r: "stellar", n: 47 },
  { r: "feed", n: 37 },
  { r: "moi", n: 208 },
  { r: "devbox", n: 207 },
  { r: "moi", n: 211 },
  { r: "moi", n: 210 },
  { r: "moi", n: 207 },
];

export const PLAYS: Record<Id, Play> = {
  // DevRex, the machine
  "mech-up": async ({ show, over, wait }) => {
    const title = "Power up";
    const about = "From standby to standing, on the real wake.";
    show(<Solo clip="off" title={title} about={about} />);
    await wait(800);
    await over(5200, (p) => {
      show(<Solo clip="boot" progress={p} title={title} about={about} />);
    });
    show(<Solo clip="ready" title={title} about={about} />);
    await wait(2900);
  },
  "mech-watch": solo("watch", "On watch", "Nothing needs you, and devbox is awake.", 9400),
  "mech-work": solo("work", "Working", "Two agents are running.", 6000),
  "mech-alert": solo("alert", "Needs you", "An agent is asking a question.", 6600),
  "mech-fault": solo("fault", "Fault", "An agent stopped with an error.", 8600),
  "mech-roar": solo("roar", "Merged", "For merges on the phone.", 4600, "watch"),
  "mech-confirm": solo("confirm", "Done", "One nod, and back on watch.", 2200, "watch"),
  "mech-down": solo(
    "down",
    "Power down",
    "The last agent stopped five minutes ago.",
    5600,
    "watch",
  ),

  // Dashboard
  "dash-load": async ({ world, put, wait }) => {
    world.hide("sessions", "load");
    put("/");
    await wait(2200);
    world.set({ sessions: sessions(), load: load() });
    await wait(2600);
  },
  "dash-needs": async ({ world, put, wait }) => {
    put("/");
    await wait(900);
    world.put(NOTIFY());
    await wait(3600);
  },
  "dash-resolve": async ({ put, wait, tap }) => {
    put("/");
    await wait(1000);
    tap(".need.lead .btn.p");
    await wait(2800);
  },
  "dash-live": async ({ world, put, wait }) => {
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
  "dash-empty": async ({ world, put, wait }) => {
    world.set({
      sessions: sessions().filter((s) => s.ask === undefined || s.id === "lint"),
      waits: [],
    });
    put("/");
    await wait(900);
    world.set({ sessions: sessions().filter((s) => s.ask === undefined) });
    await wait(4600);
  },
  "dash-gh": async ({ world, put, wait, see, tap }) => {
    put("/");
    await wait(800);
    see(".prw", 330);
    await wait(1300);
    const reader = world.pulls.find((p) => p.repo === "stellar" && p.number === 48);
    if (reader !== undefined)
      world.set({ waits: [{ k: "ready", pull: reader }, ...(world.store.state.waits ?? [])] });
    await wait(2000);
    tap(".prw:nth-child(2) .btn.p");
    await wait(6200);
  },

  // Sessions
  "ses-load": async ({ world, put, wait }) => {
    world.hide("sessions");
    put("/sessions");
    await wait(2200);
    world.set({ sessions: sessions() });
    await wait(2200);
  },
  "ses-filter": async ({ put, wait, tap }) => {
    put("/sessions");
    for (const f of ["Running", "Needs you", "Terminals", "All"]) {
      await wait(1300);
      tap(".fl button", f);
    }
    await wait(1300);
  },
  "ses-new": async ({ world, put, wait }) => {
    put("/sessions");
    await wait(900);
    world.put({
      ...blank("oc", "Notifications page", "devbox"),
      id: "notes",
      preview: [
        [["opencode 1.4 in ~/work/notes/devrex", "dim"]],
        [["▸", "ok"], [" reading the repo…"]],
        [[" "]],
      ],
    });
    await wait(1700);
    world.session("notes", { status: "Writing code" });
    await wait(1600);
  },
  "ses-open": async ({ put, wait, tap }) => {
    put("/sessions");
    await wait(1000);
    tap('[data-key="list"]');
    await wait(2600);
  },
  "ses-sched": async ({ put, wait, tap, ui, type }) => {
    put("/sessions");
    await wait(900);
    tap(".fl button", "Scheduled");
    await wait(1800);
    ui().begin({ later: true });
    await wait(700);
    await type(
      ".sheet .prompt",
      "Look at my open pull requests. Fix what is red, and tell me what needs me.",
      40,
    );
    await wait(1800);
    ui().sheet(undefined, "");
    await wait(600);
  },

  // A session
  "one-load": async ({ world, put, wait }) => {
    const { chats, ...rest } = world.store.state;
    world.store.reset({ ...rest, chats: {} });
    put("/sessions/list");
    await wait(2200);
    world.set({ chats });
    await wait(1600);
  },
  "one-stream": async ({ world, put, wait }) => {
    const c = world.store.state.chats.list;
    if (c === undefined) return;
    const head = c.items.slice(0, 2);
    const edit: Tool = { id: "e", name: "Edit", arg: "sessions/List.tsx" };
    const doing = (t: Tool): ChatItem => ({ id: "c3", k: "tools", tools: [t] });
    world.chatSet("list", { ...c, items: [...head, doing(edit)] });
    put("/sessions/list");
    await wait(1100);
    const did = doing({ ...edit, ms: 400, diff: DIFF });
    world.chatSet("list", { ...c, items: [...head, did] });
    await wait(900);
    const words = SAID.split(" ");
    for (let i = 1; i <= words.length; i++) {
      const text = `${words.slice(0, i).join(" ")} `;
      world.chatSet("list", {
        ...c,
        items: [...head, did, { id: "c4", k: "say", text, streaming: i < words.length }],
      });
      await wait(70);
    }
    await wait(1500);
  },
  "one-switch": async ({ put, wait, tap }) => {
    put("/sessions/list");
    await wait(1000);
    tap(".tog button", "Terminal");
    await wait(3200);
    tap(".tog button", "Chat");
    await wait(2100);
  },
  "one-ask": async ({ world, put, wait }) => {
    put("/sessions/list");
    await wait(1000);
    world.session("list", { state: "need", status: "Waiting on you" });
    world.chatSet("list", (c) => ({
      ...c,
      items: [
        ...c.items,
        {
          id: "c5",
          k: "ask",
          ask: {
            id: "q9",
            at: now(),
            questions: [
              {
                text: "Keep the old list behind a setting, or remove it?",
                options: [{ label: "Remove it" }, { label: "Keep a setting" }],
              },
            ],
          },
        },
      ],
    }));
    await wait(3200);
  },
  "one-compose": async (s) => {
    const { put, wait, tap, type } = s;
    scene(s, "retry", { state: "idle", status: "Finished" });
    put("/sessions/saved");
    await wait(900);
    tap(".comp .at");
    await wait(1300);
    tap(".comp .at");
    const { pasted } = await import("./shots.ts");
    const area = document.querySelector(".comp");
    const files = new DataTransfer();
    for (const n of [0, 1]) {
      const picture = pasted(n);
      const drawn = decodeURIComponent(picture.slice(picture.indexOf(",") + 1));
      files.items.add(new File([drawn], `shot${String(n)}.svg`, { type: "image/svg+xml" }));
    }
    area?.dispatchEvent(
      new ClipboardEvent("paste", { clipboardData: files, bubbles: true, cancelable: true }),
    );
    await wait(1100);
    await type(".comp textarea", "Make it look like these, in @List", 30);
    await wait(1500);
    await type(".comp textarea", "/qa-", 12);
    await wait(1500);
    await type(".comp textarea", "", 1);
    tap(".comp .chip");
    await wait(1900);
  },
  "one-plan": async (s) => {
    scene(s, "retry", { state: "idle", status: "Finished" });
    s.put("/sessions/saved");
    await s.wait(800);
    s.tap(".comp .chip:nth-of-type(3)");
    await s.wait(700);
    await s.type(".comp textarea", "How would you add sharing to saved articles?", 40);
    await s.wait(2200);
  },
  "one-stop": async (s) => {
    scene(s, "subs");
    s.put("/sessions/saved");
    await s.wait(1200);
    s.tap('.comp [aria-label="Stop"]');
    scene(s, "stop");
    await s.wait(2600);
  },
  "one-choices": async (s) => {
    scene(s, "retry");
    s.put("/sessions/saved");
    await s.wait(900);
    scene(s, "choices");
    await s.wait(1700);
    s.tap(".opt:nth-child(1)");
    await s.wait(300);
    s.tap(".opt:nth-child(2)");
    await s.wait(900);
    s.tap(".ask .ft .btn");
    await s.wait(1700);
    s.tap(".opt:nth-child(1)");
    await s.wait(1300);
  },
  "one-subs": async (s) => {
    scene(s, "subs");
    s.put("/sessions/saved");
    await s.wait(2400);
    s.tap(".sub:nth-of-type(3)");
    await s.wait(2800);
    s.tap(".subbar button");
    await s.wait(1200);
  },
  "one-shots": async (s) => {
    scene(s, "shots");
    s.put("/sessions/saved");
    await s.wait(2200);
    s.tap(".msgs .strip");
    await s.wait(2600);
    s.tap(".shg figure:nth-child(2) .pic");
    await s.wait(1500);
    const w = document.querySelector<HTMLElement>(".ba")?.offsetWidth ?? 0;
    await s.drag(".ba .hd2", { x: -0.32 * w, y: 0 }, 900);
    await s.wait(1700);
  },
  "one-machine": inScene("machine", 3600),
  "one-retry": inScene("retry", 3400),
  "one-dead": async (s) => {
    scene(s, "subs");
    s.put("/sessions/saved");
    await s.wait(900);
    scene(s, "dead");
    await s.wait(3000);
  },
  "one-files": async (s) => {
    scene(s, "shots");
    s.put("/sessions/saved");
    await s.wait(900);
    s.ui().go("/sessions/saved/changes", s.phone ? "push" : "swap");
    await s.wait(3000);
  },
  "one-close": async (s) => {
    scene(s, "shots");
    s.put("/sessions/saved");
    await s.wait(700);
    s.tap('[aria-label="Session details"]');
    await s.wait(1300);
    s.tap(".goes button", "Close session");
    await s.wait(3400);
  },

  // A doc beside its session
  "doc-make": async (s) => {
    const { world, wait } = s;
    world.chatSet("passkey", planChat("asked"));
    world.docs.set("passkey", passkey({ title: "Passkey sign-in plan" }, now()));
    planned(s, "asked", {}, { docs: [] });
    await wait(1200);
    const whole = plan();
    world.docs.set("passkey", { ...passkey({ blocks: [] }, now()), writing: "cc" });
    world.doc("passkey", {});
    world.chatSet("passkey", planChat("writes"));
    world.session("passkey", { docs: ["passkey"], doc: "passkey", status: "Writing a doc" });
    await wait(900);
    toDoc(s);
    await wait(300);
    const pause = [300, 520, 560, 200, 620, 180, 260, 240, 330, 300, 200, 380, 200, 400];
    for (let i = 1; i <= whole.length; i++) {
      world.doc("passkey", { blocks: whole.slice(0, i) });
      s.see(inDoc(`[data-b="b${String(i)}"]`), 40);
      await wait(pause[i - 1] ?? 300);
    }
    await wait(500);
    world.doc("passkey", ({ writing: _, ...d }) => d);
    world.chatSet("passkey", planChat("done"));
    world.session("passkey", { state: "idle", status: "Finished" });
    s.see(inDoc('[data-b="b1"]'), 0);
    await wait(2000);
  },
  "doc-read": readPlan,
  "doc-comment": async (s) => {
    const { wait, tap, type, see, phone } = s;
    planned(s, "done");
    await wait(600);
    toDoc(s);
    await wait(700);
    for (const { block, words, text } of COMMENTS) {
      const at = inDoc(`[data-b="${block}"]`);
      see(at, 170);
      await wait(350);
      if (words === undefined) {
        if (phone) {
          tap(at);
          await wait(500);
          tap(`${at} .tapbar button`, "Comment");
        } else {
          document.querySelector(at)?.classList.add("hov");
          await wait(500);
          tap(`${at} .cb`);
        }
      } else {
        // Selected as a finger would: the words, and then the button that comes with them.
        const tx = document.querySelector(`${at} .tx`);
        const node = [...(tx?.childNodes ?? [])].find(
          (n) => n.textContent?.includes(words) === true,
        );
        const text8 = node?.nodeType === Node.TEXT_NODE ? node : node?.firstChild;
        const from = text8?.textContent?.indexOf(words) ?? -1;
        if (text8 != null && from >= 0) {
          const r = document.createRange();
          r.setStart(text8, from);
          r.setEnd(text8, from + words.length);
          getSelection()?.removeAllRanges();
          getSelection()?.addRange(r);
        }
        await wait(300);
        tap(at);
        await wait(500);
        tap(`${at} .tapbar button`, "Comment");
      }
      await wait(420);
      await type(`${at} .cm textarea`, text, 34);
      await wait(300);
      tap(`${at} .cm .btn.p`);
      await wait(650);
    }
    await wait(1500);
  },
  "doc-fix": async (s) => {
    const { world, wait, tap, see } = s;
    planned(s, "done", { comments_: notes("draft") });
    await wait(500);
    toDoc(s);
    await wait(700);
    tap("[data-send]");
    await wait(300);
    world.chatSet("passkey", planChat("sent"));
    world.session("passkey", { state: "run", status: "Changing the doc" });
    await wait(1000);
    world.doc("passkey", { writing: "cc" });
    world.chatSet("passkey", planChat("changing"));
    await wait(600);
    const after = plan({ access: true, pin: true, rest: true });
    for (const [id, note, ms] of [
      ["b3", "c1", 1900],
      ["b5", "c2", 2300],
      ["b9", "c3", 2200],
    ] as const) {
      see(inDoc(`[data-b="${id}"]`), 60);
      await wait(300);
      const next = after.find((b) => b.id === id);
      if (next !== undefined) world.block("passkey", id, () => next);
      await wait(1300);
      world.comment("passkey", note, {
        state: "done",
        answer: COMMENTS.find((c) => c.id === note)?.answer ?? "",
      });
      await wait(ms - 1300);
    }
    world.doc("passkey", ({ writing: _, ...d }) => ({ ...d, versions: VERSIONS }));
    world.chatSet("passkey", planChat("changed"));
    world.session("passkey", { state: "idle", status: "Finished" });
    await wait(2200);
  },
  "doc-reply": async (s) => {
    planned(s, "changed", {
      blocks: plan({ access: true, pin: true, rest: true }),
      comments_: notes("done"),
    });
    await s.wait(500);
    toDoc(s);
    await s.wait(700);
    s.see(inDoc('[data-b="b9"]'), 190);
    await s.wait(700);
    s.tap(inDoc('[data-b="b9"] .fold button'));
    await s.wait(900);
    await s.type(inDoc('[data-b="b9"] .reply8'), "Say that in Sign-in rules too.", 30);
    await s.wait(300);
    document
      .querySelector(inDoc('[data-b="b9"] .reply8'))
      ?.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    await s.wait(1800);
  },
  "doc-edit": async (s) => {
    planned(s, "done");
    await s.wait(500);
    toDoc(s);
    await s.wait(600);
    s.see(inDoc('[data-b="b10"]'), 60);
    await s.wait(600);
    const at = inDoc('[data-b="b8"]');
    s.tap(at);
    if (s.phone) {
      await s.wait(500);
      s.tap(`${at} .tapbar button`, "Edit");
    }
    await s.wait(450);
    await s.type(`${at} textarea`, "- [ ] Add a passkey from Settings, and name the device", 26);
    await s.wait(700);
    document.querySelector<HTMLElement>(`${at} textarea`)?.blur();
    await s.wait(500);
    s.tap(inDoc('[data-b="b10"] .box8'));
    await s.wait(1700);
  },
  "doc-both": async (s) => {
    const { world, wait } = s;
    planned(s, "changing", { writing: "cc" });
    await wait(500);
    toDoc(s);
    await wait(400);
    s.see(inDoc('[data-b="b10"]'), 70);
    await wait(500);
    const at = inDoc('[data-b="b8"]');
    s.tap(at);
    if (s.phone) {
      await wait(400);
      s.tap(`${at} .tapbar button`, "Edit");
    }
    await wait(300);
    const typed = s.type(
      `${at} textarea`,
      "- [ ] Add a passkey from Settings, with a name you can read later",
      11,
    );
    typed.catch(() => undefined);
    await wait(600);
    const after = plan({ access: true, pin: true, rest: true });
    const change = (id: string): void => {
      const next = after.find((b) => b.id === id);
      if (next !== undefined) world.block("passkey", id, () => next);
    };
    change("b9");
    await wait(1300);
    change("b5");
    await typed;
    await wait(400);
    document.querySelector<HTMLElement>(`${at} textarea`)?.blur();
    world.doc("passkey", { kept: ["b8"] });
    await wait(2200);
  },
  "doc-raw": async (s) => {
    planned(s, "done");
    await s.wait(400);
    toDoc(s);
    for (let i = 0; i < 2; i++) {
      await s.wait(1500);
      s.tap('[aria-label="Markdown"]');
    }
    await s.wait(1400);
  },
  "doc-versions": async (s) => {
    planned(s, "changed", {
      blocks: plan({ access: true, pin: true, rest: true }),
      versions: VERSIONS,
    });
    await s.wait(400);
    toDoc(s);
    await s.wait(900);
    s.tap('[aria-label="Versions"]');
    await s.wait(1100);
    const w = document.querySelector<HTMLElement>(".dver .trk")?.offsetWidth ?? 0;
    const k = document.querySelector(".dver .kn");
    if (k !== null) {
      await s.drag(".dver .kn", { x: -w, y: 0 }, 3100);
      await s.wait(400);
      await s.drag(".dver .kn", { x: 0.75 * w, y: 0 }, 2300);
    }
    await s.wait(900);
    s.tap(".dver .btn.p");
    await s.wait(2600);
  },
  "doc-many": async (s) => {
    planned(s, "builds", {}, { docs: ["passkey", "reader", "rules"] });
    await s.wait(400);
    toDoc(s);
    await s.wait(300);
    s.tap(".dall");
    await s.wait(1500);
    s.tap('.dgrid [data-key="passkey"]');
    await s.wait(1850);
    s.tap(".dchip", "Sign-in rules");
    await s.wait(1750);
    s.tap(".dall");
    await s.wait(1900);
  },
  "doc-lit": async (s) => {
    planned(s, "builds", {}, { docs: ["passkey", "rules"] });
    await s.wait(400);
    toDoc(s);
    await s.wait(1300);
    s.world.session("passkey", { docs: ["passkey", "reader", "rules"], doc: "reader" });
    await s.wait(2200);
    s.tap(".dchip.lit");
    await s.wait(2100);
  },
  "doc-drag": async (s) => {
    planned(s, "builds");
    await s.wait(900);
    const w = document.querySelector<HTMLElement>(".sess")?.offsetWidth ?? 0;
    await s.drag(".dvd", { x: -0.127 * w, y: 0 }, 900);
    await s.wait(300);
    await s.drag(".dvd", { x: 0.22 * w, y: 0 }, 1100);
    await s.wait(200);
    await s.drag(".dvd", { x: -0.093 * w, y: 0 }, 700);
    await s.wait(600);
    for (const t of ["To-dos", "Files", "Docs"]) {
      s.tap(".dph .fl button", t);
      await s.wait(1200);
    }
  },
  "doc-phone": async (s) => {
    planned(s, "builds", {}, { docs: ["passkey"] });
    await s.wait(700);
    s.world.session("passkey", { doc: "rules" });
    await s.wait(20);
    s.world.session("passkey", { doc: "passkey" });
    await s.wait(1300);
    for (const v of ["Doc", "Terminal", "Chat", "Terminal", "Doc"]) {
      s.tap(".tog button", v);
      await s.wait(v === "Terminal" ? 1700 : 1300);
    }
    await s.wait(700);
  },
  "doc-gone": async (s) => {
    planned(s, "builds");
    await s.wait(400);
    toDoc(s);
    await s.wait(1200);
    s.world.doc("passkey", { deleted: now() });
    await s.wait(2200);
    s.tap(".dgone .btn");
    await s.wait(1900);
  },

  // Artifacts
  "art-load": async ({ world, put, wait }) => {
    const { docs } = world.store.state;
    world.hide("docs");
    put("/artifacts");
    await wait(2200);
    if (docs !== undefined) world.set({ docs });
    await wait(1900);
  },
  "art-new-agent": async ({ world, put, wait }) => {
    put("/artifacts");
    await wait(1100);
    world.docs.set("notif", {
      ...passkey({}, now()),
      id: "notif",
      title: "Notifications plan",
      changed: now(),
      pinned: false,
      comments: 0,
    });
    world.doc("notif", {});
    await wait(2800);
  },
  "art-filter": async ({ put, wait, tap, type }) => {
    put("/artifacts");
    for (const f of ["devbox", "moi", "feed", "All"]) {
      await wait(1200);
      tap(".actl .fl button", f);
    }
    await wait(900);
    await type(".actl input", "plan", 4);
    await wait(1700);
    await type(".actl input", "", 1);
    await wait(500);
  },
  "art-pin": async ({ world, put, wait, tap }) => {
    world.doc("rules", { pinned: false });
    world.doc("reader", { pinned: false });
    put("/artifacts");
    await wait(1100);
    tap('[data-key="rules"] .pinme');
    await wait(2100);
    world.doc("rules", { pinned: false });
    await wait(1700);
  },
  "art-delete": async ({ put, wait, tap, see, phone }) => {
    // On the phone a doc is deleted from its own menu, which leads back to the list.
    const drop = async (): Promise<void> => {
      if (!phone) {
        tap('[data-key="fonts"] .del8');
        return;
      }
      put("/artifacts/fonts");
      await wait(500);
      tap('[aria-label="More"]');
      await wait(500);
      tap(".menu button", "Delete");
      await wait(500);
    };
    put("/artifacts");
    await wait(1000);
    await drop();
    await wait(1500);
    tap(".toast button");
    await wait(1500);
    await drop();
    await wait(1700);
    see(".delf", 200);
    await wait(500);
    tap(".delf");
    await wait(500);
    see(".delf", 200);
    await wait(2200);
  },
  "art-open": async ({ put, wait, tap }) => {
    put("/artifacts");
    await wait(1000);
    tap(".dcard");
    await wait(2800);
  },
  "art-reader": async ({ world, put, wait }) => {
    world.force("docs/passkey");
    put("/artifacts/passkey");
    await wait(2200);
    world.unforce("docs/passkey");
    await wait(1800);
  },
  "art-blank": async ({ world, put, wait, type, tap }) => {
    const { id = "" } = await world.act({ do: "doc-new" });
    put(`/artifacts/${id}`);
    await wait(500);
    const line = async (n: number, text: string, fast: number): Promise<void> => {
      const b = `n${String(n)}`;
      if (n > 1) world.doc(id, (d) => ({ ...d, blocks: [...d.blocks, { id: b, t: "p", md: "" }] }));
      await wait(120);
      tap(`[data-b="${b}"]`);
      if (document.querySelector(`[data-b="${b}"] .tapbar`) !== null) {
        await wait(60);
        tap(`[data-b="${b}"] .tapbar button`, "Edit");
      }
      await wait(160);
      await type(`[data-b="${b}"] textarea`, text, fast);
      await wait(200);
      document.querySelector<HTMLElement>(`[data-b="${b}"] textarea`)?.blur();
      await wait(200);
    };
    await line(1, "# Backups, explained", 22);
    await line(2, "What runs, when, and how to get a file back.", 34);
    await line(3, "## Every night", 24);
    await line(4, "- [ ] Snapshot, then send it away", 28);
    await line(5, "- [ ] Try a restore on Sundays", 28);
    await wait(1500);
  },
  "art-send": async (s) => {
    s.world.doc("passkey", { comments_: notes("draft", 1) });
    s.put("/artifacts/passkey");
    await s.wait(1200);
    s.tap("[data-send]");
    await s.wait(1900);
    s.tap(".who button");
    await s.wait(2900);
  },
  "art-more": async (s) => {
    s.put("/artifacts/passkey");
    await s.wait(900);
    s.tap('[aria-label="More"]');
    await s.wait(1400);
    s.tap(".menu button:nth-child(2)");
    s.ui().toast("Copied as markdown", { tick: true, ms: 1800 });
    await s.wait(2200);
  },
  "art-start": async (s) => {
    s.put("/artifacts/passkey");
    await s.wait(900);
    s.ui().begin({ doc: { id: "passkey", title: "Passkey sign-in plan" }, text: "" });
    await s.wait(800);
    await s.type(".nw .prompt", "Read the passkey plan, then build the first step.", 44);
    await s.wait(500);
    s.ui().begin();
    s.tap(".nw", undefined);
    await readPlan(s);
  },
  "art-git": async ({ world, put, wait }) => {
    put("/artifacts");
    await wait(900);
    const d = world.store.state.docs;
    if (d === undefined) return;
    world.set({ docs: { ...d, waiting: 2 } });
    await wait(2800);
    world.set({ docs: d });
    await wait(2400);
  },
  "art-empty": async ({ world, put, wait }) => {
    world.set({ docs: { list: [], bin: [] } });
    put("/artifacts");
    await wait(4200);
  },

  // Pull requests
  "pr-load": async ({ world, put, wait }) => {
    world.force("pulls");
    put("/pulls");
    await wait(2200);
    world.unforce("pulls");
    await wait(1700);
  },
  "pr-list": async ({ world, put, wait }) => {
    put("/pulls");
    await wait(1500);
    world.pull("devbox", 212, { state: "ready" });
    await wait(2800);
  },
  "pr-past": async ({ put, wait, tap }) => {
    put("/pulls");
    await wait(1000);
    tap(".fl button", "Merged and closed");
    await wait(1700);
    tap(".selp");
    await wait(1200);
    tap(".menu.sel button", "moi");
    await wait(2000);
  },
  "pr-who": async ({ put, wait, tap }) => {
    put("/pulls");
    await wait(900);
    tap(".selp");
    await wait(1200);
    tap(".menu.sel button", "Dependency updates");
    await wait(2300);
  },
  "pr-small": async ({ put, wait, tap }) => {
    put("/pulls");
    await wait(60);
    tap(".selp");
    await wait(300);
    tap(".menu.sel button", "Dependency updates");
    await wait(1000);
    for (const k of ["moi211", "moi209"]) {
      tap(`[data-key="${k}"] .btn`);
      await wait(2100);
    }
    await wait(1300);
  },
  "pr-merge": async ({ put, wait, tap }) => {
    put("/pulls/moi/213");
    await wait(1100);
    tap(".abar .btn.p");
    await wait(6900);
  },
  "pr-none": async ({ world, put, wait }) => {
    world.force("pulls", { v: { list: [] } });
    put("/pulls");
    await wait(3600);
  },
  "pr-open": async ({ put, wait, tap, over }) => {
    put("/pulls");
    await wait(900);
    tap('[data-key="feed38"] .plain');
    await wait(1700);
    const page = (): HTMLElement | null => document.querySelector(".view:not(.push-out) .pg");
    for (const [from, to] of [
      [0, 360],
      [360, 760],
      [760, 0],
    ] as const) {
      await over(600, (p) => {
        page()?.scrollTo(0, from + (to - from) * (1 - (1 - p) ** 3));
      });
      await wait(800);
    }
  },
  "pr-page": async ({ world, put, wait }) => {
    world.force("pulls/feed/38");
    put("/pulls/feed/38");
    await wait(2200);
    world.unforce("pulls/feed/38");
    await wait(1600);
  },
  "pr-tabs": async ({ put, wait, tap, see }) => {
    put("/pulls/feed/38");
    await wait(1100);
    tap(".ptabs button", "CI, 1 failed");
    await wait(1900);
    see(".fcard", 200);
    await wait(1200);
    see(".pgt", 0);
    await wait(700);
    tap(".ptabs button", "3 files");
    await wait(1900);
    tap(".ptabs button", "Conversation");
    await wait(1300);
  },
  "pr-diff": async ({ put, wait, tap, see }) => {
    put("/pulls/feed/38");
    await wait(60);
    tap(".ptabs button", "3 files");
    await wait(1900);
    see(".fileh", 110);
    await wait(1400);
    tap(".fileh");
    await wait(1700);
  },
  "pr-states": async ({ put, wait }) => {
    for (const { r, n } of PLACES) {
      put(`/pulls/${r}/${String(n)}`);
      await wait(1250);
    }
  },
  "pr-close": async ({ put, wait, tap }) => {
    put("/pulls/feed/38");
    await wait(900);
    tap(".deck .btn.dg");
    await wait(1500);
    tap(".sheet .btn.dg");
    await wait(3000);
    tap(".abar .btn.p");
    await wait(2700);
  },
  "pr-anyway": async ({ put, wait, tap }) => {
    put("/pulls/devbox/209");
    await wait(1100);
    tap(".abar .btn.p");
    await wait(3200);
  },
  "pr-revert": async ({ put, wait, tap }) => {
    put("/pulls/moi/210");
    await wait(900);
    tap(".abar .btn:nth-child(2)");
    await wait(1500);
    tap(".sheet .btn.p");
    await wait(3300);
    tap(".deck .btn.dg");
    await wait(1500);
    tap(".sheet .btn.dg");
    await wait(2700);
  },
  "pr-moved": async ({ world, put, wait, tap }) => {
    put("/pulls/moi/213");
    await wait(1100);
    world.refuse = "There is a newer commit. Nothing was merged";
    tap(".abar .btn.p");
    await wait(900);
    world.pull("moi", 213, { state: "waiting", review: "due" });
    await wait(4000);
  },
  "pr-part": async ({ world, put, wait, tap }) => {
    const path = "pulls/feed/38/files";
    world.force(path);
    put("/pulls/feed/38");
    await wait(60);
    tap(".ptabs button", "3 files");
    await wait(1500);
    world.force(path, { bad: { code: "slow", text: "" } });
    await wait(1800);
    world.force(path);
    tap(".tabb .btn", "Try again");
    await wait(1200);
    world.force(path, { v: FILES });
    await wait(2000);
  },
  "pr-bare": async ({ world, put, wait, tap }) => {
    const p = world.pulls.find((x) => x.repo === "feed" && x.number === 37);
    if (p === undefined) return;
    const page = { ...p, html: "https://github.com", body: "", notes: [] };
    world.force("pulls/feed/37", { v: page });
    put("/pulls/feed/37");
    await wait(1800);
    tap(".ptabs button", "CI");
    await wait(1800);
    world.force("pulls/feed/37", { v: { ...page, state: "closed", ended: now() } });
    await wait(1800);
    world.force("pulls/feed/37", { v: { ...page, files: 0 } });
    world.force("pulls/feed/37/files", { v: [] });
    await wait(200);
    tap(".ptabs button", "0 files");
    await wait(1800);
  },
  "pr-send": async (s) => {
    s.put("/pulls/feed/38");
    await s.wait(60);
    s.tap(".ptabs button", "CI, 1 failed");
    await s.wait(700);
    s.see(".fcard", 200);
    await s.wait(1100);
    s.tap(".toag");
    await s.wait(900);
    await s.type(
      ".nw .prompt",
      "This test fails on feed #38. Run it alone, find out why, and fix it on its branch.",
      50,
    );
    await s.wait(700);
    s.tap(".nw [data-start]");
    await s.wait(3200);
  },
  "pr-ask": async (s) => {
    s.put("/pulls/feed/38");
    await s.wait(1000);
    s.tap(".abar .btn");
    await s.wait(900);
    await s.type(".nw .prompt", "Review feed #38 and tell me what you'd change.", 40);
    await s.wait(600);
    s.tap(".nw [data-start]");
    await s.wait(3000);
  },
  "pr-connect": async (s) => {
    const { world, wait } = s;
    world.force("pulls", { bad: { code: "not-connected", text: "" } });
    s.put("/pulls");
    await wait(1700);
    s.tap(".emp .btn.p");
    await wait(260);
    s.show(
      <Pair
        world={world}
        over={() => {
          s.show();
        }}
      />,
    );
    await wait(2300);
    s.tap(".bsh .y");
    await wait(2200);
    await wait(1100);
    world.force("pulls");
    await wait(1100);
    world.unforce("pulls");
    await wait(1600);
  },
  "pr-noconn": async ({ world, put, wait, tap }) => {
    world.pairing = "no";
    world.force("pulls", { bad: { code: "not-connected", text: "" } });
    put("/pulls");
    await wait(60);
    tap(".emp .btn.p");
    await wait(2700);
    for (const code of ["refused", "not-dashboard"]) {
      world.force("pulls", { bad: { code, text: "" } });
      put("/runs");
      put("/pulls");
      await wait(2700);
    }
  },
  "pr-push": async ({ show, wait }) => {
    const all: Push[] = [
      { title: "feed #38 failed twice", text: "import::keeps_the_order, in unit" },
      { title: "Main is red in feed", text: "1 failure, after Imports read on every core" },
      { title: "The night failed in moi", text: "restore debian 2 did not come back" },
      { title: "Release 1.4.0 of moi failed", text: "The image was not published" },
    ];
    show(<Lock pushes={[]} />);
    await wait(600);
    for (let i = 1; i <= all.length; i++) {
      show(<Lock pushes={all.slice(0, i)} />);
      await wait(1150);
    }
    await wait(1900);
  },
  "pr-err": async ({ world, put, wait, tap }) => {
    world.force("pulls", { bad: { code: "dashboard", text: "" } });
    put("/pulls");
    await wait(3400);
    world.force("pulls");
    tap(".emp .btn");
    await wait(1000);
    world.unforce("pulls");
    await wait(1700);
  },

  // Runs
  "run-load": async ({ world, put, wait }) => {
    world.force("runs");
    put("/runs");
    await wait(2200);
    world.unforce("runs");
    await wait(1700);
  },
  "run-list": async ({ world, put, wait }) => {
    put("/runs");
    await wait(1100);
    world.runs = [newRun(now()), ...world.runs];
    world.tell("runs");
    await wait(1800);
    world.run(912, { state: "running", began: now() - 2000 });
    await wait(1500);
    world.run(901, { state: "passed", ended: now(), began: now() - 5 * MIN, checks: 445 });
    await wait(2300);
  },
  "run-filter": async ({ world, put, wait, tap }) => {
    put("/runs");
    await wait(900);
    for (const [i, to, path] of [
      [1, "moi", "runs?repo=moi"],
      [2, "Failed", "runs?repo=moi&state=failed"],
    ] as const) {
      world.force(path);
      tap(`.sels .selw:nth-child(${String(i)}) .selp`);
      await wait(1000);
      tap(".menu.sel button", to);
      await wait(700);
      world.unforce(path);
      await wait(1500);
    }
    await wait(700);
  },
  "run-page": async (s) => {
    s.world.force("runs/feed/902");
    s.put("/runs/feed/902");
    await s.wait(2200);
    s.world.unforce("runs/feed/902");
    await s.wait(2200);
  },
  "run-live": async (s) => {
    const { world, put, wait, tap } = s;
    world.page({ ...run("queued", now()), repo: "feed" });
    put("/runs/feed/900");
    await wait(1300);
    world.page({ ...run("planned", now()), repo: "feed" });
    await wait(1300);
    let open = false;
    const watch = setInterval(() => {
      const unit = [...document.querySelectorAll<HTMLElement>(".su")][1];
      if (unit === undefined) return;
      const goes = unit.textContent.includes("so far");
      if (goes === open) return;
      open = goes;
      unit.click();
    }, 120);
    try {
      await live(s, 0, LENGTH, 10_500);
    } finally {
      clearInterval(watch);
    }
    tap("body");
    await wait(2200);
  },
  "run-ready": async (s) => {
    s.world.page({ ...running(now(), 0.72), repo: "feed" });
    s.put("/runs/feed/900");
    s.see(".su", 250);
    await s.wait(500);
    s.tap(".su:nth-of-type(4)");
    await live(s, 0.72, 2.7, 9500);
    await s.wait(1500);
  },
  "run-early": async (s) => {
    s.world.page({ ...running(now(), 1.3, { early: true }), repo: "feed" });
    s.put("/runs/feed/900");
    await live(s, 1.3, 1.95, 1500, { early: true });
    await s.wait(1200);
    await live(s, 1.95, 2.5, 2300, { early: true, bad: (t) => t > 2.4 });
    await s.wait(2600);
  },
  "run-log": async ({ put, wait, tap, see }) => {
    put("/runs/feed/902");
    await wait(700);
    see(".su", 250);
    await wait(900);
    tap(".su:nth-of-type(2)");
    await wait(1500);
    tap(".sux .btn");
    await wait(500);
    see(".su.on", 140);
    await wait(1600);
    await wait(2500);
  },
  "run-logs": async (s) => {
    const { world, wait } = s;
    const page = run("failed", now(), 902);
    const show = (change: Partial<(typeof page.jobs)[number]>, state = page.state): void => {
      world.page({
        ...page,
        repo: "feed",
        state,
        jobs: page.jobs.map((j) => {
          if (j.name !== "image") return j;
          const { checks: _, ...rest } = j;
          return { ...rest, ...change };
        }),
      });
    };
    show({});
    s.put("/runs/feed/902");
    await wait(200);
    s.see(".su", 250);
    s.tap(".su:nth-of-type(3)");
    const log = "runs/feed/902/jobs/3/log";
    const none = undefined as unknown as number;
    const steps: (() => unknown)[] = [
      () => {
        show({ state: "queued", started: none, ended: none });
      },
      () => {
        show({ state: "running", ended: none, passed: 4, last: [] });
      },
      () => {
        show({ state: "cancelled", started: none, ended: none });
      },
      async () => {
        world.force(log, { v: { text: "" } });
        show({ state: "passed" });
        await wait(200);
        s.tap(".sux .btn");
      },
      () => {
        show({ state: "standards" });
      },
      async () => {
        world.force(log, { bad: { code: "slow", text: "" } });
        show({ state: "failed" });
        await wait(100);
        s.tap(".su.on");
        await wait(200);
        s.tap(".su:nth-of-type(3)");
        await wait(200);
        s.tap(".sux .btn");
      },
    ];
    for (const step of steps) {
      await step();
      await wait(2300);
    }
  },
  "run-gone": async ({ put, wait }) => {
    put("/runs/feed/1");
    await wait(3800);
  },
  "run-states": async (s) => {
    for (const k of KINDS) {
      s.world.page({ ...run(k, now()), id: 900, repo: run(k, now()).repo });
      s.put(`/runs/${run(k, now()).repo}/900`);
      await s.wait(1350);
    }
  },
  "run-cancel": async (s) => {
    const { world, wait, tap } = s;
    world.page({ ...running(now(), 1.2), repo: "feed" });
    s.put("/runs/feed/900");
    await live(s, 1.2, 1.9, 1300);
    tap(".abar .btn");
    await wait(1700);
    tap(".sheet .btn.dg");
    await wait(2100);
    world.page({ ...run("half", now()), repo: "feed" });
    await wait(1700);
    tap(".abar .btn.p");
    await wait(2300);
  },
  "run-none": async ({ world, put, wait }) => {
    world.force("runs", { v: { list: [], left: 0, repos: [] } });
    put("/runs");
    await wait(3200);
  },

  // While devbox sleeps
  "zz-open": async (s) => {
    sleepNow(s);
    s.world.set({ gate: { is: "out", passkey: true, pin: true } });
    s.put("/");
    await s.wait(1600);
    s.tap(".lnk");
    await s.wait(4600);
    s.tap('.tab[data-p="/runs"]');
    await s.wait(2200);
  },
  "zz-tab": async (s) => {
    sleepNow(s);
    s.put("/pulls");
    await s.wait(900);
    for (const p of ["/", "/sessions", "/artifacts"]) {
      s.tap(`.tab[data-p="${p}"]`);
      await s.wait(2500);
    }
    s.tap(".emp .btn.p");
    await s.wait(2300);
  },
  "zz-push": async (s) => {
    sleepNow(s);
    s.put("/pulls/feed/38?ci");
    const push = [{ title: "feed #38 failed twice", text: "import::keeps_the_order, in unit" }];
    s.show(<Lock pushes={[]} />);
    await s.wait(700);
    s.show(<Lock pushes={push} />);
    await s.wait(1600);
    s.tap(".lk");
    s.show(<Lock pushes={push} away />);
    await s.wait(500);
    s.show();
    await s.wait(600);
    s.see(".fcard", 200);
    await s.wait(2400);
  },
  "zz-agent": async (s) => {
    sleepNow(s);
    s.put("/pulls/feed/38?ci");
    await s.wait(400);
    s.see(".fcard", 200);
    await s.wait(1000);
    s.tap(".toag");
    await s.wait(700);
    await s.type(
      ".nw .prompt",
      "This test fails on feed #38. Run it alone, find out why, and fix it on its branch.",
      200,
    );
    await s.wait(1600);
    s.tap(".nw [data-start]");
    await s.wait(11_000);
  },

  // Real time
  "rt-drop": async ({ world, put, wait }) => {
    put("/runs");
    await wait(1200);
    world.set({ line: "trying" });
    await wait(2300);
    world.set({ line: "live" });
    await wait(300);
    world.run(901, { state: "passed", ended: now(), began: now() - 5 * MIN, checks: 445 });
    await wait(250);
    world.runs = [{ ...newRun(now() - 4000), state: "running" }, ...world.runs];
    world.tell("runs");
    await wait(2800);
  },
  "rt-reset": async ({ world, put, wait }) => {
    put("/pulls");
    await wait(900);
    world.set({ line: "reading" });
    await wait(1700);
    world.set({ line: "live" });
    world.pulls = world.pulls
      .filter((p) => p.repo !== "moi" || p.number !== 213)
      .map((p) =>
        p.number === 212
          ? { ...p, state: "ready" }
          : p.number === 38
            ? { ...p, state: "waiting" }
            : p,
      );
    world.tell("pulls");
    await wait(3000);
  },
  "rt-tap": async ({ world, put, wait, tap }) => {
    put("/runs/feed/902");
    await wait(1100);
    world.refuse = "GitHub said no: these jobs run already";
    tap(".abar .btn.p");
    await wait(4600);
  },
  "rt-chat": async ({ world, put, wait, tap }) => {
    const c = world.store.state.chats.list;
    if (c === undefined) return;
    const head = c.items.slice(0, 3);
    const words = SAID.split(" ");
    const half = Math.floor(words.length * 0.45);
    const say = async (from: number, to: number): Promise<void> => {
      for (let i = from; i <= to; i++) {
        world.chatSet("list", {
          ...c,
          items: [
            ...head,
            {
              id: "c4",
              k: "say",
              text: `${words.slice(0, i).join(" ")} `,
              streaming: i < words.length,
            },
          ],
        });
        await wait(70);
      }
    };
    world.chatSet("list", { ...c, items: head });
    put("/sessions/list");
    await wait(700);
    await say(1, half);
    world.set({ line: "trying" });
    await wait(1900);
    world.set({ line: "live" });
    await say(half + 1, words.length);
    await wait(900);
    tap(".tog button", "Terminal");
    await wait(1900);
    world.set({ line: "trying" });
    for (const s of world.sinks) s.line(false);
    await wait(1700);
    world.set({ line: "live" });
    for (const s of world.sinks) s.line(true);
    await wait(1900);
  },
  "rt-power": async (s) => {
    sleepNow(s);
    s.put("/sessions");
    await s.wait(1500);
    s.world.set({ power: { state: "waking", since: now() } });
    await s.wait(2100);
    s.world.set({ power: { state: "awake", since: now() } });
    await s.wait(3300);
  },
  "rt-gone": async ({ world, put, wait }) => {
    put("/sessions");
    await wait(1200);
    world.set({ gate: { is: "removed" } });
    await wait(3600);
  },

  // A terminal, a new session, ⌘K
  "term-open": async ({ put, wait }) => {
    put("/sessions/code");
    await wait(3600);
  },
  "new-sheet": async ({ put, ui, wait, tap, type }) => {
    put("/");
    await wait(700);
    ui().begin();
    await wait(700);
    tap(".nw .kinds button:nth-child(2)");
    await wait(400);
    await type(".nw .prompt", "Add a notifications page to Settings", 30);
    await wait(700);
    tap(".nw [data-start]");
    await wait(2600);
  },
  "new-out": async ({ put, ui, wait, tap }) => {
    put("/");
    await wait(700);
    ui().begin();
    await wait(700);
    tap(".nw .kinds button:nth-child(3)");
    await wait(2200);
  },
  "pal-open": async ({ put, ui, wait, type }) => {
    put("/");
    await wait(700);
    ui().find();
    await wait(1100);
    await type(".pal input", "pass", 4);
    await wait(900);
    document
      .querySelector(".pal input")
      ?.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    await wait(1900);
  },

  // History
  "hist-load": async ({ world, put, wait }) => {
    const { history: h } = world.store.state;
    world.hide("history");
    put("/history");
    await wait(2200);
    if (h !== undefined) world.set({ history: h });
    await wait(1500);
  },
  "hist-search": async ({ put, wait, type }) => {
    put("/history");
    await wait(900);
    await type(".search input", "boot", 3);
    await wait(1500);
    await type(".search input", "", 1);
    await wait(1400);
  },

  // Settings
  "set-toggle": async ({ put, wait, tap, choose, phone }) => {
    put("/settings/notifications");
    await wait(1000);
    tap(".sw");
    await wait(1700);
    if (phone) choose('select[aria-label="System"]', "batched");
    else tap(".srow:nth-of-type(2) .fl button", "Batched");
    await wait(1700);
  },
  "set-open": async ({ put, wait, tap, ui }) => {
    put("/");
    await wait(1100);
    tap(".gear");
    await wait(2300);
    ui().go("/", "pop");
    await wait(1400);
  },
  "set-refused": async ({ put, wait, ui }) => {
    put("/settings/connections");
    await wait(1100);
    ui().toast(REFUSED);
    await wait(2400);
  },
  "set-all": async ({ put, wait, phone, ui }) => {
    put("/settings");
    if (phone) await wait(1200);
    for (const s of [
      "notifications",
      "agents",
      "connections",
      "mac",
      "machines",
      "repositories",
      "devices",
      "devbox",
      "keys",
      "demo",
    ]) {
      if (phone) put(`/settings/${s}`);
      else ui().go(`/settings/${s}`, "still");
      await wait(1500);
    }
  },

  // devbox
  "box-load": async ({ world, put, wait }) => {
    const { load: l } = world.store.state;
    world.hide("load");
    put("/devbox");
    await wait(2200);
    if (l !== undefined) world.set({ load: l });
    await wait(2100);
  },
  "box-live": async ({ world, put, wait }) => {
    put("/devbox");
    const l = load();
    let at = l.history;
    for (let k = 0; k < 6; k++) {
      await wait(1000);
      const next = Math.min(
        4.6,
        Math.max(1.5, (at.at(-1) ?? 0) / GIB + (Math.random() - 0.45) * 0.28),
      );
      at = [...at.slice(1), next * GIB];
      const more = next * GIB - l.memory.parts.slice(1).reduce((a, p) => a + p.bytes, 0);
      world.load({
        history: at,
        memory: {
          ...l.memory,
          parts: l.memory.parts.map((p, i) =>
            i === 0 ? { ...p, bytes: Math.max(0.2 * GIB, more) } : p,
          ),
        },
      });
    }
  },
  "box-stop": async ({ world, put, wait, tap, see }) => {
    world.set({ load: load(true) });
    put("/devbox");
    await wait(600);
    see(".ka", 300);
    await wait(600);
    tap(".ka .row .btn.w");
    await wait(1300);
    let at = load(true).history;
    for (let k = 1; k <= 12; k++) {
      at = [...at.slice(1), (3.4 + 1.1 * Math.exp(-k * 0.8) + Math.sin(k * 1.7) * 0.03) * GIB];
      world.load({ history: at });
      await wait(130);
    }
    await wait(1400);
  },
  "box-full": async ({ world, put, wait }) => {
    put("/devbox");
    await wait(900);
    const l = load(true);
    world.load({
      room: 0,
      memory: {
        ...l.memory,
        parts: l.memory.parts.map((p) => (p.kind === "leftover" ? { ...p, bytes: 1.3 * GIB } : p)),
      },
    });
    await wait(3400);
  },
  "box-keep": async ({ world, put, wait, tap, see }) => {
    world.set({ load: load(true) });
    put("/devbox");
    await wait(500);
    see(".ka", 300);
    await wait(700);
    tap(".ka .row:nth-child(2) .btn:not(.w)");
    await wait(1700);
    tap(".sec .btn");
    await wait(3000);
  },
  "box-warn": async ({ world, put, wait, tap }) => {
    world.set({
      sessions: sessions().map((s) =>
        s.state === "run"
          ? { ...s, state: "idle", status: s.agent === "tm" ? "Idle" : "Finished" }
          : s,
      ),
    });
    put("/sessions");
    await wait(900);
    world.set({ power: { ...world.store.state.power, sleeps: now() + 60_000 } });
    await wait(6200);
    tap(".zwarn .btn");
    document.body.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true }));
    await wait(2100);
  },
  "box-sleep": async ({ world, put, wait }) => {
    put("/");
    await wait(500);
    void world.sleep(5200);
    await wait(6400);
  },

  // Getting around
  "nav-page": async ({ put, wait, tap, phone }) => {
    put("/");
    const to = phone
      ? ["/sessions", "/pulls", "/runs", "/artifacts", "/"]
      : ["/sessions", "/artifacts", "/history", "/settings", "/"];
    for (const p of to) {
      await wait(1300);
      tap(phone ? `.tab[data-p="${p}"]` : `.nav[href="${p}"]`);
      await wait(700);
    }
  },
  "nav-push": async ({ put, wait, tap, ui }) => {
    put("/sessions");
    await wait(1000);
    tap('[data-key="list"]');
    await wait(2000);
    ui().go("/sessions", "pop");
    await wait(1500);
  },

  // Signing in and waking
  "sign-in": async (s) => {
    sleepNow(s);
    s.world.set({ gate: { is: "out", passkey: true, pin: true } });
    s.put("/");
    await s.wait(1700);
    s.tap(".pk .btn.p");
    await s.wait(12_600);
  },
  boot: async (s) => {
    s.put("/");
    await boot(s);
  },
  "first-run": async ({ world, put, wait }) => {
    const first = (step: number, typed?: string): Gate => ({
      is: "first",
      step,
      phone: "https://dev.example.com/first#FAKE-one-time-link",
      ...(typed === undefined ? {} : { typed }),
    });
    world.set({ gate: first(0) });
    put("/");
    await wait(2300);
    world.set({ gate: first(1, "") });
    for (const d of ["4", "42", "427", "4271"]) {
      await wait(260);
      world.set({ gate: first(1, d) });
    }
    await wait(1260);
    world.set({ gate: first(2) });
    await wait(2300);
  },
  setup: async ({ world, put, wait }) => {
    world.set({ gate: { is: "setup" } });
    put("/");
    await wait(3200);
  },
  "code-boot": async ({ show, over, wait }) => {
    const wake = (phase: number, part: number): Wake => ({
      began: now(),
      phase,
      part,
      took: [3200, 6000, 4100, 2800, 5500].slice(0, phase),
      usual: 22_000,
      repos: [],
    });
    await over(3200, (p) => {
      const at = Math.min(4.999, p * 5);
      show(<PowerUp editor retry={() => undefined} wake={wake(Math.floor(at), at % 1)} />);
    });
    await wait(500);
    show(<Editor />);
    await wait(2200);
  },

  // Offline and errors
  offline: async ({ world, put, wait }) => {
    put("/");
    await wait(1000);
    world.set({ line: "offline", seen: now() - 2 * MIN - 5000 });
    await wait(2800);
    world.set({ line: "live" });
    await wait(1300);
  },
  limit: async ({ world, put, wait }) => {
    put("/sessions");
    await wait(800);
    world.session("offline", { resumes: new Date(2026, 11, 25, 14, 0).getTime() });
    await wait(3200);
  },
  mismatch: async ({ world, put, wait }) => {
    put("/");
    world.set({ power: { ...world.store.state.power, mismatch: { speaks: 33, tested: 31 } } });
    await wait(4600);
  },
  "no-wake": async ({ world, put, wait }) => {
    put("/");
    world.set({
      power: {
        state: "waking",
        since: now(),
        wake: {
          began: now(),
          phase: 1,
          part: 0.98,
          took: [3200],
          usual: 22_000,
          repos: [],
          error:
            "Restoring its memory failed: not enough room on the server's disk. Nothing was lost.",
          detail:
            'Error: Failed restoring checkpoint: write /var/lib/incus/…/state: no space left on device\nTried again without the saved memory: storage pool "default" is full',
        },
      },
    });
    await wait(5000);
  },
};

/** "Read the passkey plan, then build it": the doc comes up beside the session as it is read. */
async function readPlan(s: Stagehand): Promise<void> {
  const { world, wait } = s;
  const after = { blocks: plan({ access: true, pin: true, rest: true }) };
  planned(s, "start", after, { docs: [] });
  await wait(1100);
  world.chatSet("passkey", planChat("reads"));
  world.doc("passkey", { reading: true });
  world.session("passkey", { docs: ["passkey"], doc: "passkey", status: "Reading a doc" });
  await wait(1500);
  toDoc(s);
  await wait(700);
  world.doc("passkey", { reading: false });
  world.chatSet("passkey", planChat("builds"));
  world.session("passkey", { status: "Writing code" });
  await wait(3200);
}
