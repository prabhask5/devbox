import type { Act, Backend, Part, Problem, TerminalLine, TerminalSink } from "../backend.ts";
import { EMPTY, Store } from "../store.ts";
import type { State } from "../store.ts";
import type { Chat, ChatItem, Gate, Power, Session, Settings } from "../types.ts";
import { Github, outdates } from "./github.ts";
import type { Answer, Http } from "./http.ts";
import { Refused } from "./http.ts";
import { forget, keep, readKept } from "./kept.ts";
import type { Kept } from "./kept.ts";
import { Line } from "./line.ts";
import type { Event } from "./line.ts";
import { makePasskey, usePasskey } from "./passkey.ts";
import { subscribe } from "./push.ts";
import { seen } from "./worker.ts";
import { Wire } from "./wire.ts";

interface Me {
  gate?: Gate;
  device?: string;
  version: string;
}

/** The parts of the store that are one answer of the API each. */
const PATH: Partial<Record<Part, string>> = {
  sessions: "sessions",
  load: "load",
  docs: "docs",
  history: "history",
  schedules: "schedules",
  waits: "waits",
  log: "power/log",
};

/** What the settings are put together from: each asked for by itself, so that one that can't be
 * reached leaves the others. */
const SETTINGS = [
  "settings",
  "agents",
  "connections",
  "computers",
  "machines",
  "devices",
  "repos",
  "dashboard",
] as const;

/** Whether an event makes a path old. */
function old(e: Event, path: string): boolean {
  const id = typeof e.v === "string" ? e.v : ((e.v as { id?: string } | null)?.id ?? "");
  const under = (p: string): boolean =>
    path === p || path.startsWith(`${p}/`) || path.startsWith(`${p}?`);
  switch (e.k) {
    case "session":
      return under(`sessions/${id}`);
    case "screens":
      return under(`sessions/${id}/screens`);
    case "doc":
      return under(`docs/${id}`) || path.startsWith("docs/~");
    case "pull":
    case "run":
    case "live":
      return outdates(e.k, id, path);
    default:
      return false;
  }
}

const after = (ms: number): Promise<void> =>
  new Promise((yes) => {
    setTimeout(yes, ms);
  });

interface Reader {
  path: string;
  got: (v: unknown) => void;
  bad: (p: Problem) => void;
}

const problem = (e: unknown): Problem =>
  e instanceof Refused ? { code: e.code, text: e.text } : { code: "line", text: String(e) };

/** devbox, over its API. */
export class Devbox implements Backend {
  readonly demo = false;
  readonly store = new Store();
  private readonly line: Line;
  private readonly github: Github;
  private readonly readers = new Set<Reader>();
  private readonly wanted = new Map<Part, number>();
  private readonly reading = new Map<string, Promise<void>>();
  private readonly stale = new Set<string>();
  private kept = new Map<string, Kept>();
  private in = false;
  private readonly inside = (): boolean => this.in;

  constructor(
    readonly http: Http,
    /** Only the way in is shown: at the editor's address. */
    private readonly gate: boolean,
    private readonly go: (path: string) => void = () => undefined,
  ) {
    this.github = new Github(http);
    this.line = new Line({
      url: (after) => http.url(`live?after=${String(after)}`, "ws"),
      on: (e) => {
        this.heard(e);
      },
      again: () => {
        this.everything();
      },
      state: (s) => {
        this.store.set(
          s === "live" ? { line: s, seen: Date.now() } : { line: s, seen: this.lastSeen() },
        );
      },
      removed: () => {
        void this.out({ is: "removed" });
      },
    });
    setInterval(() => {
      if (this.store.state.line === "live") this.beat = Date.now();
    }, 5000);
    // The sidebar's own line about devbox needs no more than this.
    setInterval(() => {
      if (this.in && document.visibilityState === "visible" && this.awake())
        void this.fetch("load");
    }, 15_000);
  }
  private beat = Date.now();
  private lastSeen(): number {
    return this.store.state.line === "live" ? this.beat : this.store.state.seen;
  }

  /** Opens the app: with what was kept, at once; then with who this is and how devbox stands. */
  async open(): Promise<void> {
    this.kept = await readKept();
    this.fromKept();
    const link = /^\/link\/([\w-]+)$/.exec(location.pathname)?.[1];
    if (link !== undefined) {
      history.replaceState({}, "", "/");
      try {
        await this.http.call("POST", `auth/link/${link}`);
      } catch (e) {
        this.store.set({ link: problem(e).text });
      }
    }
    for (let wait = 1000; ; wait = Math.min(30_000, wait * 2)) {
      try {
        await this.who();
        return;
      } catch {
        // Not reachable: what was kept is on the page, and who this is is asked again.
        this.store.set({ line: navigator.onLine ? "trying" : "offline" });
        await after(wait);
      }
    }
  }

  private async who(): Promise<void> {
    const [{ value: me }, { value: power }] = await Promise.all([
      this.http.get<Me>("me"),
      this.http.get<Power>("power"),
    ]);
    this.store.set({ power, line: "live", seen: Date.now() });
    if (me.gate !== undefined) {
      await this.out(me.gate);
      return;
    }
    this.enter();
  }

  private enter(): void {
    this.in = true;
    this.store.drop("gate");
    this.line.start();
    this.everything();
  }

  private async out(gate: Gate): Promise<void> {
    this.in = false;
    this.line.stop();
    await forget();
    this.kept.clear();
    this.store.reset({ ...EMPTY, power: this.store.state.power, gate, seen: Date.now() });
    void this.watchPower();
  }

  /** While nobody is in, how devbox stands is asked for: a wake that runs is shown to anyone. */
  private async watchPower(): Promise<void> {
    while (!this.in) {
      await after(this.store.state.power.state === "waking" ? 700 : 5000);
      if (this.inside() || document.visibilityState !== "visible") continue;
      try {
        this.store.set({ power: (await this.http.get<Power>("power")).value });
      } catch {
        // Asked again.
      }
    }
  }

  // Reading

  private fromKept(): void {
    const change: Partial<State> = {};
    let seen = 0;
    for (const [part, path] of Object.entries(PATH)) {
      const k = this.kept.get(path);
      if (k === undefined) continue;
      Object.assign(change, { [part]: k.value });
      seen = Math.max(seen, k.at);
    }
    const all = this.settingsOf((p) => this.kept.get(p)?.value);
    if (all !== undefined) change.settings = all;
    const power = this.kept.get("power");
    if (power !== undefined) change.power = power.value as Power;
    this.store.set({ ...change, seen });
  }

  /** Reads one path into what is kept and whoever shows it; one read at a time for each. */
  private fetch(path: string): Promise<void> {
    const now = this.reading.get(path);
    if (now !== undefined) {
      this.stale.add(path);
      return now;
    }
    const run = (async (): Promise<void> => {
      try {
        do {
          this.stale.delete(path);
          const { value, asOf } = await this.ask(path);
          const at = asOf ?? Date.now();
          this.kept.set(path, { value, at });
          void keep(path, value, at);
          this.show(path, value);
        } while (this.stale.has(path));
      } catch (e) {
        this.missed(path, e);
      } finally {
        this.reading.delete(path);
      }
    })();
    this.reading.set(path, run);
    return run;
  }

  /** One path as the page knows it: GitHub's come from the dashboard, in its own shapes. */
  private async ask(path: string): Promise<Answer<unknown>> {
    return Github.has(path)
      ? { value: await this.github.read(path) }
      : this.http.get<unknown>(path);
  }

  private show(path: string, value: unknown): void {
    for (const r of [...this.readers]) if (r.path === path) r.got(value);
    const part = Object.entries(PATH).find(([, p]) => p === path)?.[0];
    if (part !== undefined) this.store.set({ [part]: value });
    if (SETTINGS.some((p) => p === path)) {
      const settings = this.settingsOf((p) => this.kept.get(p)?.value);
      if (settings !== undefined) this.store.set({ settings });
    }
  }

  private missed(path: string, e: unknown): void {
    const p = problem(e);
    if (p.code === "sign-in") {
      void this.who().catch(() => undefined);
      return;
    }
    for (const r of [...this.readers]) if (r.path === path) r.bad(p);
  }

  private settingsOf(read: (path: string) => unknown): Settings | undefined {
    const own = read("settings") as Settings | undefined;
    if (own === undefined) return undefined;
    const agents = read("agents") as Settings["agents"] | undefined;
    const connections = read("connections") as Settings["connections"] | undefined;
    const computers = read("computers") as Pick<Settings, "computers" | "mac"> | undefined;
    const machines = read("machines") as Settings["machines"] | undefined;
    const devices = read("devices") as Settings["devices"] | undefined;
    const repos = read("repos") as Pick<Settings, "repos" | "docsRepo"> | undefined;
    const dashboard = read("dashboard") as { address?: string } | undefined;
    return {
      ...own,
      agents: agents ?? [],
      connections: connections ?? [],
      computers: computers?.computers ?? [],
      ...(computers?.mac === undefined ? {} : { mac: computers.mac }),
      machines: machines ?? { used: 0, free: 0, now: [] },
      devices: devices ?? [],
      repos: repos?.repos ?? [],
      docsRepo: repos?.docsRepo ?? null,
      ...(dashboard?.address === undefined ? {} : { dashboard: { address: dashboard.address } }),
    };
  }

  /** Everything on the page is read again: after a start, and when too much was missed. */
  private everything(): void {
    if (this.gate) return;
    void this.fetch("power/log");
    void this.fetch("sessions");
    void this.fetch("docs");
    void this.fetch("load");
    for (const part of this.wanted.keys()) this.part(part);
    for (const path of new Set([...this.readers].map((r) => r.path))) void this.fetch(path);
    void this.fetch("settings");
  }

  private part(part: Part): void {
    if (part === "settings") for (const p of SETTINGS) void this.fetch(p);
    else {
      const path = PATH[part];
      if (path !== undefined) void this.fetch(path);
    }
  }

  need(...parts: Part[]): () => void {
    const ends = parts.map((p) => this.want(p));
    return () => {
      for (const end of ends) end();
    };
  }

  private want(part: Part): () => void {
    const n = this.wanted.get(part) ?? 0;
    this.wanted.set(part, n + 1);
    if (this.in && n === 0) this.part(part);
    // What devbox uses changes all the time: it is asked for while somebody looks.
    const again =
      part === "load"
        ? setInterval(() => {
            if (this.in && document.visibilityState === "visible" && this.awake())
              void this.fetch("load");
          }, 2000)
        : undefined;
    return () => {
      clearInterval(again);
      const left = (this.wanted.get(part) ?? 1) - 1;
      if (left <= 0) this.wanted.delete(part);
      else this.wanted.set(part, left);
    };
  }

  private awake(): boolean {
    return this.store.state.power.state === "awake";
  }

  // eslint-disable-next-line @typescript-eslint/no-unnecessary-type-parameters -- as in Backend
  live<T>(path: string, got: (v: T) => void, bad: (p: Problem) => void): () => void {
    const r: Reader = { path, got: got as (v: unknown) => void, bad };
    this.readers.add(r);
    const had = this.kept.get(path);
    if (had !== undefined) r.got(had.value);
    if (this.store.state.line === "offline") {
      if (had === undefined)
        r.bad({ code: "line", text: "You're offline, and this was not read before." });
    } else void this.fetch(path);
    return () => {
      this.readers.delete(r);
    };
  }

  async read<T>(path: string): Promise<T> {
    return (await this.ask(path)).value as T;
  }

  // What changed

  private heard(e: Event): void {
    this.beat = Date.now();
    switch (e.k) {
      case "power": {
        const power = e.v as Power;
        const was = this.store.state.power.state;
        this.store.set({ power });
        void keep("power", power, Date.now());
        if (power.state !== was) void this.fetch("power/log");
        return;
      }
      case "box":
        // devrexd is there (again): what it says may have changed while nobody listened.
        if ((e.v as { up: boolean }).up) this.everything();
        return;
      case "session":
        this.session(e.v as Session | { id: string; gone: true });
        break;
      case "schedule":
        void this.fetch("schedules");
        return;
      case "doc":
        void this.fetch("docs");
        break;
      case "settings":
      case "device":
      case "machine":
      case "repo":
      case "agent":
      case "connection":
      case "computer":
        if (this.wanted.has("settings"))
          for (const p of SETTINGS) if (p === "settings" || p.startsWith(e.k)) void this.fetch(p);
        break;
      case "notice":
        void this.fetch("waits");
        return;
      case "pull":
      case "run":
        if (this.wanted.has("waits")) void this.fetch("waits");
        break;
    }
    for (const path of new Set([...this.readers].map((r) => r.path)))
      if (old(e, path)) void this.fetch(path);
  }

  private session(s: Session | { id: string; gone: true }): void {
    const list = this.store.state.sessions ?? [];
    let sessions: Session[];
    if ("gone" in s) {
      sessions = list.filter((x) => x.id !== s.id);
      if (this.wanted.has("history")) void this.fetch("history");
    } else
      sessions = list.some((x) => x.id === s.id)
        ? list.map((x) => (x.id === s.id ? s : x))
        : [s, ...list];
    this.kept.set("sessions", { value: sessions, at: Date.now() });
    this.store.set({ sessions });
  }

  // Chat and terminal

  private chatNow(id: string, f: (c: Chat) => Chat): void {
    const c = this.store.state.chats[id];
    if (c !== undefined) this.store.set({ chats: { ...this.store.state.chats, [id]: f(c) } });
  }

  chat(session: string): () => void {
    const path = `sessions/${session}/chat`;
    const had = this.kept.get(path);
    if (had !== undefined && this.store.state.chats[session] === undefined)
      this.store.set({
        chats: { ...this.store.state.chats, [session]: had.value as Chat },
      });
    // Its items as they are, for the next change; the page gets them once a frame at most.
    const wire = new Wire(
      () => this.http.url(path, "ws"),
      (m) => {
        if (typeof m === "string") this.said(session, JSON.parse(m) as Said);
      },
    );
    return () => {
      wire.close();
      const c = this.store.state.chats[session];
      if (c !== undefined) {
        this.kept.set(path, { value: c, at: Date.now() });
        void keep(path, c, Date.now());
      }
    };
  }

  private said(session: string, m: Said): void {
    if ("chat" in m) {
      // What was sent and is not in the transcript yet stays where it is.
      const mine = (this.store.state.chats[session]?.items ?? []).filter(
        (i) => this.sent.has(i.id) && !m.chat.items.some((x) => x.id === i.id),
      );
      this.store.set({
        chats: {
          ...this.store.state.chats,
          [session]: { ...m.chat, items: [...m.chat.items, ...mine] },
        },
      });
      return;
    }
    this.chatNow(session, (c) => {
      let { items } = c;
      if (m.item !== undefined) {
        const { item } = m;
        const i = items.findIndex((x) => x.id === item.id);
        if (i >= 0) items = items.with(i, item);
        else {
          // What the user just sent waits below whatever the agent still says.
          const pending = items.filter((x) => this.sent.has(x.id));
          items =
            item.k === "you"
              ? [...items.filter((x) => !this.sent.has(x.id)), item, ...pending]
              : [...items, item];
        }
        this.sent.delete(item.id);
      }
      if (m.more !== undefined) {
        const { id, text } = m.more;
        items = items.map((x) =>
          x.id === id && x.k === "say" ? { ...x, text: x.text + text } : x,
        );
      }
      if (m.drop !== undefined) items = items.filter((x) => x.id !== m.drop);
      return { ...c, ...m.meta, items };
    });
  }
  /** Messages the agent's own transcript does not have yet. */
  private readonly sent = new Set<string>();

  look(path: string): void {
    this.line.look(path);
    void seen(path);
  }

  terminal(session: string, sink: TerminalSink): TerminalLine {
    let size: [number, number] = [80, 24];
    const typed = new TextEncoder();
    const wire = new Wire(
      () =>
        this.http.url(
          `sessions/${session}/terminal?cols=${String(size[0])}&rows=${String(size[1])}`,
          "ws",
        ),
      (m) => {
        if (m instanceof ArrayBuffer) {
          const kind = new Uint8Array(m, 0, 1)[0];
          const rest = new Uint8Array(m, 1);
          if (kind === 1) sink.screen(rest);
          else sink.data(rest);
          return;
        }
        const said = JSON.parse(m) as { ended?: boolean };
        if (said.ended === true) {
          wire.close();
          sink.ended();
        }
      },
      (up) => {
        sink.line(up);
      },
    );
    return {
      write: (data) => {
        wire.send(typed.encode(data));
      },
      resize: (cols, rows) => {
        size = [cols, rows];
        wire.send(JSON.stringify({ size }));
      },
      close: () => {
        wire.close();
      },
    };
  }

  async upload(file: File): Promise<string> {
    const { id } = (await this.http.call(
      "POST",
      `uploads?name=${encodeURIComponent(file.name)}`,
      file,
    )) as { id: string };
    return this.http.url(`uploads/${id}`);
  }

  // Acting

  /** Shows what an act comes to at once, and puts it back when devbox says no. */
  private async at<T>(change: () => () => void, call: () => Promise<T>): Promise<T> {
    if (this.store.state.line === "offline")
      throw new Refused("line", "You're offline. Nothing was changed.");
    const back = change();
    try {
      return await call();
    } catch (e) {
      back();
      throw e;
    }
  }

  private change(id: string, change: Partial<Session> | undefined): () => () => void {
    return () => {
      const had = this.store.state.sessions;
      if (had !== undefined)
        this.store.set({
          sessions:
            change === undefined
              ? had.filter((s) => s.id !== id)
              : had.map((s) => (s.id === id ? { ...s, ...change } : s)),
        });
      return () => {
        if (had !== undefined) this.store.set({ sessions: had });
      };
    };
  }

  async act(a: Act): Promise<{ id?: string }> {
    const { http, store } = this;
    const none = (): (() => void) => () => undefined;
    const call = (
      method: "POST" | "PUT" | "PATCH" | "DELETE",
      path: string,
      body?: unknown,
      change: () => () => void = none,
    ): Promise<{ id?: string }> =>
      this.at(change, () => http.call(method, path, body) as Promise<{ id?: string }>);
    switch (a.do) {
      case "answer":
        return call(
          "POST",
          `sessions/${a.session}/answer`,
          { ask: a.ask, answers: a.answers },
          () => {
            const undo = this.change(a.session, { state: "run", status: "Working" })();
            store.set({
              sessions: (store.state.sessions ?? []).map((s) => {
                if (s.id !== a.session) return s;
                const { ask: _, ...rest } = s;
                return rest;
              }),
            });
            return undo;
          },
        );
      case "send": {
        const { do: _, session, ...message } = a;
        return call("POST", `sessions/${session}/messages`, message, () => {
          this.sent.add(a.id);
          const item: ChatItem = {
            id: a.id,
            k: "you",
            text: a.text,
            ...(a.images === undefined ? {} : { images: a.images }),
          };
          this.chatNow(session, (c) => ({ ...c, items: [...c.items, item] }));
          return () => {
            this.sent.delete(a.id);
            this.chatNow(session, (c) => ({ ...c, items: c.items.filter((i) => i.id !== a.id) }));
          };
        });
      }
      case "interrupt":
        return call("POST", `sessions/${a.session}/stop`);
      case "model":
        return call(
          "POST",
          `sessions/${a.session}/model`,
          { model: a.model, effort: a.effort },
          () => {
            const had = store.state.chats[a.session];
            this.chatNow(a.session, (c) => ({ ...c, model: a.model, effort: a.effort }));
            return () => {
              if (had !== undefined)
                this.chatNow(a.session, (c) => ({ ...c, model: had.model, effort: had.effort }));
            };
          },
        );
      case "start":
        return call("POST", "sessions", a.start);
      case "end":
        return call(
          "DELETE",
          `sessions/${a.session}`,
          undefined,
          this.change(a.session, undefined),
        );
      case "resume":
        return call("POST", `sessions/${a.session}/resume`);
      case "shots":
        return call("POST", `sessions/${a.session}/screens`);
      case "spot": {
        const { id, x, y, text } = a;
        const done = await call("POST", `sessions/${a.session}/screens/${a.shot}/comments`, {
          id,
          x,
          y,
          text,
        });
        void this.fetch(`sessions/${a.session}/screens`);
        return done;
      }
      case "spots-send":
        return call("POST", `sessions/${a.session}/screens/send`);
      case "machine-stop":
        return call("DELETE", `machines/${a.machine}`);
      case "schedule": {
        const { id, ...rest } = a.schedule;
        const schedule = { ...rest, zone: Intl.DateTimeFormat().resolvedOptions().timeZone };
        const done = await (id === undefined
          ? call("POST", "schedules", schedule)
          : call("PUT", `schedules/${id}`, schedule));
        void this.fetch("schedules");
        return done;
      }
      case "schedule-run":
        return call("POST", `schedules/${a.id}/run`);
      case "schedule-drop":
        return call("DELETE", `schedules/${a.id}`);
      case "stop":
        return this.thenLoad(call("POST", `awake/${a.keeper}/stop`));
      case "stop-rest":
        return this.thenLoad(call("POST", "awake/stop-rest"));
      case "keep":
        return this.thenLoad(call("POST", `awake/${a.keeper}/keep`));
      case "sleep":
        return call("POST", "power/sleep");
      case "wake":
        return call("POST", "power/wake", undefined, () => {
          const { power } = store.state;
          if (power.down !== undefined)
            store.set({ power: { ...power, down: { ...power.down, again: true } } });
          return () => {
            store.set({ power });
          };
        });
      case "stay":
        return call("POST", "power/stay", undefined, () => {
          const { power } = store.state;
          const { sleeps: _, ...rest } = power;
          store.set({ power: rest });
          return () => {
            store.set({ power });
          };
        });
      case "sign-in":
        if (a.how === "passkey") await usePasskey(http);
        else await http.call("POST", "auth/pin", { pin: a.pin });
        return {};
      case "passkey-make":
        await makePasskey(http);
        return {};
      case "in":
        this.enter();
        return {};
      case "pushes":
        await subscribe(http);
        return {};
      case "set":
        return this.set(a.key, a.value);
      case "doc-new":
        return call("POST", "docs");
      case "doc-title":
        return call("PATCH", `docs/${a.doc}`, { title: a.title });
      case "doc-pin":
        return call("PATCH", `docs/${a.doc}`, { pinned: a.pinned }, () => {
          const had = store.state.docs;
          const list = had?.list.map((d) => (d.id === a.doc ? { ...d, pinned: a.pinned } : d));
          if (had !== undefined && list !== undefined) store.set({ docs: { ...had, list } });
          return () => {
            if (had !== undefined) store.set({ docs: had });
          };
        });
      case "doc-edit":
        return call("PUT", `docs/${a.doc}/blocks/${a.block}`, { markdown: a.markdown });
      case "doc-hold":
        return call(a.on ? "POST" : "DELETE", `docs/${a.doc}/blocks/${a.block}/hold`);
      case "doc-check":
        return call("PUT", `docs/${a.doc}/blocks/${a.block}`, { done: a.done });
      case "doc-delete":
        return call("DELETE", `docs/${a.doc}`);
      case "doc-restore":
        return call("POST", `docs/${a.doc}/restore`);
      case "doc-version":
        return call("POST", `docs/${a.doc}/versions/${String(a.version)}/restore`);
      case "comment": {
        const { do: _, doc, ...comment } = a;
        return call("POST", `docs/${doc}/comments`, comment);
      }
      case "comment-drop":
        return call("DELETE", `docs/${a.doc}/comments/${a.id}`);
      case "comment-reply":
        return call("POST", `docs/${a.doc}/comments/${a.id}/reply`, { text: a.text });
      case "comments-send":
        return call("POST", `docs/${a.doc}/comments/send`, { to: a.to });
      case "pull":
        await this.at(none, () => this.github.actOnPull(a.repo, a.number, a.what, a.commit));
        this.actedOn(`pulls/${a.repo}/${String(a.number)}`);
        return {};
      case "run":
        await this.at(none, () => this.github.actOnRun(a.repo, a.id, a.what));
        this.actedOn(`runs/${a.repo}/${String(a.id)}`);
        return {};
    }
  }

  /** What was acted on is read again at once; the rest follows with the dashboard's own word. */
  private actedOn(path: string): void {
    for (const p of new Set([...this.readers].map((r) => r.path)))
      if (p === path || /^(pulls|runs)(\?|$)/.test(p)) void this.fetch(p);
    if (this.wanted.has("waits")) void this.fetch("waits");
  }

  private async thenLoad(done: Promise<{ id?: string }>): Promise<{ id?: string }> {
    const v = await done;
    void this.fetch("load");
    return v;
  }

  /** One setting, by the name its page gives it. What a page opens with it comes back as `id`. */
  private async set(key: string, value: unknown): Promise<{ id?: string }> {
    const { http } = this;
    const all = this.store.state.settings;
    const [part = "", name = ""] = key.split(".");
    const id = String(value);
    const open = (v: unknown): { id?: string } => {
      const url = (v as { url?: string }).url;
      return url === undefined ? {} : { id: url };
    };
    switch (part) {
      case "notify":
      case "quiet":
      case "start":
        // The page has put the whole of it in the store already.
        await http.call("PATCH", "settings", {
          [part]:
            part === "quiet"
              ? { ...all?.quiet, zone: Intl.DateTimeFormat().resolvedOptions().timeZone }
              : all?.[part],
        });
        return {};
      case "keys":
      case "look":
        await http.call("PATCH", "settings", { [part]: value });
        return {};
      case "pin":
        await http.call("PUT", "auth/pin", { pin: id });
        return {};
      case "agent": {
        const { session } = (await http.call("POST", `agents/${name}/in`)) as { session: string };
        return { id: `/sessions/${session}` };
      }
      case "connection":
        if (name === "remove") await http.call("DELETE", `connections/${id}`);
        else if (name === "signin") return open(await http.call("POST", `connections/${id}/in`));
        else return open(await http.call("POST", "connections", { address: value }));
        return {};
      case "mac":
        await http.call(
          "PATCH",
          "computers",
          name === "remove" ? { mac: null } : { agents: value },
        );
        return {};
      case "computer":
        await http.call("DELETE", `computers/${encodeURIComponent(id)}`);
        return {};
      case "connect":
        return { id: ((await http.call("POST", "computers")) as { line: string }).line };
      case "device":
        if (name === "remove") await http.call("DELETE", `devices/${id}`);
        else return open(await http.call("POST", "devices"));
        return {};
      case "sign-out":
        await http.call("POST", "auth/out");
        await this.out((await http.get<Me>("me")).value.gate ?? { is: "setup" });
        this.go("/");
        return {};
      case "sync":
        await http.call("POST", "repos/sync");
        void this.fetch("repos");
        return {};
      case "dashboard":
        if (name !== "remove")
          return open(await http.call("POST", "dashboard/pair", { address: value }));
        await http.call("DELETE", "dashboard");
        void this.fetch("dashboard");
        return {};
    }
    throw new Refused("wrong", `There is no setting ${key}.`);
  }
}

/** What the chat's own line says: the whole of it first, then each change. */
type Said =
  | { chat: Chat }
  | {
      item?: ChatItem;
      more?: { id: string; text: string };
      drop?: string;
      meta?: Partial<Omit<Chat, "items">>;
    };
