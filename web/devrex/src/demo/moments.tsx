import type { JSX } from "preact";
import type { Ui } from "../context.ts";
import { REFUSED } from "../pages/settings.tsx";
import { PowerUp } from "../pages/stages.tsx";
import type { ChatItem, Artifact, Gate, Machine, Session, Tool, Wake } from "../types.ts";
import type { ClipName } from "../mech/clips.ts";
import type { Id } from "./catalog.ts";
import { SAID, DIFF, NONE, planChat, saved, standing } from "./chats.ts";
import type { PlanScene, Scene } from "./chats.ts";
import { COMMENTS, VERSIONS, notes, passkey, plan } from "./artifacts.ts";
import { Editor, Lock, Solo } from "./props.tsx";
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
  artifact: Partial<Artifact> = {},
  change: Partial<Session> = {},
): void {
  world.chatSet("passkey", planChat(k));
  world.artifacts.set("passkey", passkey(artifact, now()));
  world.artifact("passkey", {});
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
  world.put({
    ...had,
    state: status === "Finished" ? "idle" : "run",
    status,
    artifacts: ["passkey"],
    artifact: "passkey",
    ...change,
  });
  put("/sessions/passkey");
}
/** On the phone the artifact is one of three views. */
const toDoc = ({ phone, tap }: Stagehand): void => {
  if (phone) tap(".tog button", "Artifact");
};
const inDoc = (s: string): string => `.artifact ${s}`;

async function boot({ world, wait }: Stagehand): Promise<void> {
  void world.wake();
  await wait(9800);
}

const sleepNow = ({ world }: Stagehand): void => {
  world.set({ power: { state: "asleep", since: now() - 38 * MIN - 5000 } });
};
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
    world.set({ sessions: sessions().filter((s) => s.ask === undefined || s.id === "lint") });
    put("/");
    await wait(900);
    world.set({ sessions: sessions().filter((s) => s.ask === undefined) });
    await wait(4600);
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
  "one-wait": async (s) => {
    const { world, wait } = s;
    scene(s, "wait");
    s.put("/sessions/saved");
    await wait(2600);
    const ask = NONE(now());
    world.session("saved", { state: "need", status: "Waiting on you", ask });
    world.chatSet("saved", (c) => ({ ...c, items: [...c.items, { id: "s3", k: "ask", ask }] }));
    await wait(2600);
    s.tap(".ask .btn");
    await wait(900);
    const machine = (m: Partial<Machine>): void => {
      world.chatSet("saved", (c) =>
        c.machine === undefined ? c : { ...c, machine: { ...c.machine, ...m } },
      );
    };
    machine({ here: true });
    await wait(2800);
    world.chatSet("saved", (c) => ({
      ...c,
      machine: { system: "Linux", state: "up", since: now() },
      items: c.items.map((i) =>
        i.k === "tools" ? { ...i, tools: i.tools.map((t) => ({ ...t, where: "github" })) } : i,
      ),
    }));
    await wait(2000);
  },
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

  // An artifact beside its session
  "artifact-make": async (s) => {
    const { world, wait } = s;
    world.chatSet("passkey", planChat("asked"));
    world.artifacts.set("passkey", passkey({ title: "Passkey sign-in plan" }, now()));
    planned(s, "asked", {}, { artifacts: [] });
    await wait(1200);
    const whole = plan();
    world.artifacts.set("passkey", { ...passkey({ blocks: [] }, now()), writing: "cc" });
    world.artifact("passkey", {});
    world.chatSet("passkey", planChat("writes"));
    world.session("passkey", { artifacts: ["passkey"], artifact: "passkey", status: "Writing an artifact" });
    await wait(900);
    toDoc(s);
    await wait(300);
    const pause = [300, 520, 560, 200, 620, 180, 260, 240, 330, 300, 200, 380, 200, 400];
    for (let i = 1; i <= whole.length; i++) {
      world.artifact("passkey", { blocks: whole.slice(0, i) });
      s.see(inDoc(`[data-b="b${String(i)}"]`), 40);
      await wait(pause[i - 1] ?? 300);
    }
    await wait(500);
    world.artifact("passkey", ({ writing: _, ...d }) => d);
    world.chatSet("passkey", planChat("done"));
    world.session("passkey", { state: "idle", status: "Finished" });
    s.see(inDoc('[data-b="b1"]'), 0);
    await wait(2000);
  },
  "artifact-read": readPlan,
  "artifact-comment": async (s) => {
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
  "artifact-fix": async (s) => {
    const { world, wait, tap, see } = s;
    planned(s, "done", { comments_: notes("draft") });
    await wait(500);
    toDoc(s);
    await wait(700);
    tap("[data-send]");
    await wait(300);
    world.chatSet("passkey", planChat("sent"));
    world.session("passkey", { state: "run", status: "Changing the artifact" });
    await wait(1000);
    world.artifact("passkey", { writing: "cc" });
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
    world.artifact("passkey", ({ writing: _, ...d }) => ({ ...d, versions: VERSIONS }));
    world.chatSet("passkey", planChat("changed"));
    world.session("passkey", { state: "idle", status: "Finished" });
    await wait(2200);
  },
  "artifact-reply": async (s) => {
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
  "artifact-edit": async (s) => {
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
  "artifact-both": async (s) => {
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
    world.artifact("passkey", { kept: ["b8"] });
    await wait(2200);
  },
  "artifact-raw": async (s) => {
    planned(s, "done");
    await s.wait(400);
    toDoc(s);
    for (let i = 0; i < 2; i++) {
      await s.wait(1500);
      s.tap('[aria-label="Markdown"]');
    }
    await s.wait(1400);
  },
  "artifact-versions": async (s) => {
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
  "artifact-many": async (s) => {
    planned(s, "builds", {}, { artifacts: ["passkey", "reader", "rules"] });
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
  "artifact-lit": async (s) => {
    planned(s, "builds", {}, { artifacts: ["passkey", "rules"] });
    await s.wait(400);
    toDoc(s);
    await s.wait(1300);
    s.world.session("passkey", { artifacts: ["passkey", "reader", "rules"], artifact: "reader" });
    await s.wait(2200);
    s.tap(".dchip.lit");
    await s.wait(2100);
  },
  "artifact-drag": async (s) => {
    planned(s, "builds");
    await s.wait(900);
    const w = document.querySelector<HTMLElement>(".sess")?.offsetWidth ?? 0;
    await s.drag(".dvd", { x: -0.127 * w, y: 0 }, 900);
    await s.wait(300);
    await s.drag(".dvd", { x: 0.22 * w, y: 0 }, 1100);
    await s.wait(200);
    await s.drag(".dvd", { x: -0.093 * w, y: 0 }, 700);
    await s.wait(600);
    for (const t of ["To-dos", "Files", "Artifacts"]) {
      s.tap(".dph .fl button", t);
      await s.wait(1200);
    }
  },
  "artifact-phone": async (s) => {
    planned(s, "builds", {}, { artifacts: ["passkey"] });
    await s.wait(700);
    s.world.session("passkey", { artifact: "rules" });
    await s.wait(20);
    s.world.session("passkey", { artifact: "passkey" });
    await s.wait(1300);
    for (const v of ["Artifact", "Terminal", "Chat", "Terminal", "Artifact"]) {
      s.tap(".tog button", v);
      await s.wait(v === "Terminal" ? 1700 : 1300);
    }
    await s.wait(700);
  },
  "artifact-gone": async (s) => {
    planned(s, "builds");
    await s.wait(400);
    toDoc(s);
    await s.wait(1200);
    s.world.artifact("passkey", { deleted: now() });
    await s.wait(2200);
    s.tap(".dgone .btn");
    await s.wait(1900);
  },

  // Artifacts
  "art-load": async ({ world, put, wait }) => {
    const { artifacts } = world.store.state;
    world.hide("artifacts");
    put("/artifacts");
    await wait(2200);
    if (artifacts !== undefined) world.set({ artifacts });
    await wait(1900);
  },
  "art-new-agent": async ({ world, put, wait }) => {
    put("/artifacts");
    await wait(1100);
    world.artifacts.set("notif", {
      ...passkey({}, now()),
      id: "notif",
      title: "Notifications plan",
      changed: now(),
      pinned: false,
      comments: 0,
    });
    world.artifact("notif", {});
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
    world.artifact("rules", { pinned: false });
    world.artifact("reader", { pinned: false });
    put("/artifacts");
    await wait(1100);
    tap('[data-key="rules"] .pinme');
    await wait(2100);
    world.artifact("rules", { pinned: false });
    await wait(1700);
  },
  "art-delete": async ({ put, wait, tap, see, phone }) => {
    // On the phone an artifact is deleted from its own menu, which leads back to the list.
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
    world.force("artifacts/passkey");
    put("/artifacts/passkey");
    await wait(2200);
    world.unforce("artifacts/passkey");
    await wait(1800);
  },
  "art-blank": async ({ world, put, wait, type, tap }) => {
    const { id = "" } = await world.act({ do: "artifact-new" });
    put(`/artifacts/${id}`);
    await wait(500);
    const line = async (n: number, text: string, fast: number): Promise<void> => {
      const b = `n${String(n)}`;
      if (n > 1) world.artifact(id, (d) => ({ ...d, blocks: [...d.blocks, { id: b, t: "p", md: "" }] }));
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
    s.world.artifact("passkey", { comments_: notes("draft", 1) });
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
    s.ui().begin({ artifact: { id: "passkey", title: "Passkey sign-in plan" }, text: "" });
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
    const d = world.store.state.artifacts;
    if (d === undefined) return;
    world.set({ artifacts: { ...d, waiting: 2 } });
    await wait(2800);
    world.set({ artifacts: d });
    await wait(2400);
  },
  "art-empty": async ({ world, put, wait }) => {
    world.set({ artifacts: { list: [], bin: [] } });
    put("/artifacts");
    await wait(4200);
  },

  // While devbox sleeps
  "zz-tab": async (s) => {
    sleepNow(s);
    s.put("/settings");
    await s.wait(900);
    for (const p of ["/", "/sessions", "/history", "/artifacts"]) {
      s.tap(`.tab[data-p="${p}"]`);
      await s.wait(2500);
    }
    s.tap(".emp .btn.p");
    await s.wait(2300);
  },
  // Real time
  "rt-drop": async ({ world, put, wait }) => {
    put("/sessions");
    await wait(1200);
    world.set({ line: "trying" });
    await wait(2300);
    world.set({ line: "live" });
    await wait(300);
    world.session("list", { state: "idle", status: "Finished" });
    await wait(250);
    world.put(NOTIFY());
    await wait(2800);
  },
  "rt-reset": async ({ world, put, wait }) => {
    put("/sessions");
    await wait(900);
    world.set({ line: "reading" });
    await wait(1700);
    world.set({
      line: "live",
      sessions: [
        NOTIFY(),
        ...sessions()
          .filter((s) => s.id !== "lint")
          .map((s) => (s.id === "list" ? { ...s, state: "idle" as const, status: "Finished" } : s)),
      ],
    });
    await wait(3000);
  },
  "rt-tap": async ({ world, put, wait, tap }) => {
    put("/settings/notifications");
    await wait(1100);
    world.refuse = "It was not kept: the server's disk is full";
    tap(".sw");
    await wait(4000);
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
    for (const p of ["/sessions", "/artifacts", "/history", "/settings", "/"]) {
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
  "nav-note": async ({ world, put, wait, tap, show }) => {
    put("/");
    const asks = NOTIFY();
    const pushes = [{ title: asks.title, text: asks.ask?.questions[0]?.text ?? "" }];
    show(<Lock pushes={[]} />);
    await wait(700);
    world.put(asks);
    show(<Lock pushes={pushes} />);
    await wait(1600);
    tap(".lk");
    put(`/sessions/${asks.id}`);
    show(<Lock pushes={pushes} away />);
    await wait(500);
    show();
    await wait(3000);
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

/** "Read the passkey plan, then build it": the artifact comes up beside the session as it is read. */
async function readPlan(s: Stagehand): Promise<void> {
  const { world, wait } = s;
  const after = { blocks: plan({ access: true, pin: true, rest: true }) };
  planned(s, "start", after, { artifacts: [] });
  await wait(1100);
  world.chatSet("passkey", planChat("reads"));
  world.artifact("passkey", { reading: true });
  world.session("passkey", { artifacts: ["passkey"], artifact: "passkey", status: "Reading an artifact" });
  await wait(1500);
  toDoc(s);
  await wait(700);
  world.artifact("passkey", { reading: false });
  world.chatSet("passkey", planChat("builds"));
  world.session("passkey", { status: "Writing code" });
  await wait(3200);
}
