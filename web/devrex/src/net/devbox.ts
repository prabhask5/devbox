import type { Act, Backend, Done, Part, Problem, TerminalLine, TerminalSink } from "../backend.ts";
import { EMPTY, Store } from "../store.ts";
import type { State } from "../store.ts";
import type { Chat, ChatItem, Gate, Power, Session, Settings } from "../types.ts";
import type { Http } from "./http.ts";
import { Refused } from "./http.ts";
import { dropLock } from "../lock.ts";
import { forget, keep, readKept } from "./kept.ts";
import type { Kept } from "./kept.ts";
import { Line } from "./line.ts";
import type { Event } from "./line.ts";
import { makePasskey, usePasskey } from "./passkey.ts";
import { glow } from "./glow.ts";
import { subscribe, unsubscribe } from "./push.ts";
import { lookForNew, seen } from "./worker.ts";
import { keepLook } from "../viewport.ts";
import { Wire } from "./wire.ts";
import { dropDrafts } from "../draft.ts";

interface Me {
  gate?: Gate;
  device?: string;
  /** There is no passcode yet, and nobody was asked for one. */
  choose?: boolean;
  version: string;
}

/** That this device was signed out with no signal: the server is told once there is one. */
const OUT = "devrex-signed-out";
const flag = {
  is: (): boolean => {
    try {
      return localStorage.getItem(OUT) !== null;
    } catch {
      return false;
    }
  },
  set: (on: boolean): void => {
    try {
      if (on) localStorage.setItem(OUT, "1");
      else localStorage.removeItem(OUT);
    } catch {
      // Without storage the server is told at once, or not at all.
    }
  },
};

/** The parts of the store that are one answer of the API each. */
const PATH: Partial<Record<Part, string>> = {
  sessions: "sessions",
  load: "load",
  artifacts: "artifacts",
  history: "history",
  schedules: "schedules",
  log: "power/log",
};

/** What the settings are put together from: each asked for by itself, so that one that can't be
 * reached leaves the others. */
const SETTINGS = [
  "settings",
  "agents",
  "connections",
  "devices",
  "repos",
  "auth/passkeys",
  "tokens",
] as const;

/** Whether what changed at a name is on a path: a list's own, or everything under one thing. */
const under = (name: string, path: string): boolean =>
  path === name ||
  path.startsWith(`${name}?`) ||
  (name.includes("/") && path.startsWith(`${name}/`));

const MINE = 1500;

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
  e instanceof Refused
    ? { code: e.code, text: e.text, wait: e.wait }
    : { code: "line", text: String(e) };

/** devbox, over its API. */
export class Devbox implements Backend {
  readonly description = "/api/v1/openapi.json";
  readonly store = new Store();
  private readonly line: Line;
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
    this.line = new Line({
      url: (after) => http.url(`live${after === 0 ? "" : `?after=${String(after)}`}`),
      look: (line, path) => {
        void http.call("PUT", `live/${line}`, { look: path }).catch(() => undefined);
      },
      on: (e) => {
        this.heard(e);
      },
      again: () => {
        this.everything();
      },
      back: () => {
        lookForNew();
      },
      state: (s) => {
        this.store.set(
          s === "live" ? { line: s, seen: Date.now() } : { line: s, seen: this.lastSeen() },
        );
      },
      removed: () => {
        void this.who().catch(() => this.out({ is: "removed" }));
      },
    });
    // Whatever the stream missed without knowing: a list that did not change costs nothing.
    setInterval(() => {
      if (!this.in || document.visibilityState !== "visible" || !navigator.onLine) return;
      this.line.try();
      void this.fetch("power");
      void this.fetch("sessions");
    }, 30_000);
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
    if (flag.is()) {
      // Signed out with no signal: nothing of before is shown, and the server hears of it first.
      this.kept.clear();
      this.store.reset({ ...EMPTY, gate: { is: "out" }, seen: Date.now() });
    }
    const link = /^\/link\/([\w-]+)$/.exec(location.pathname)?.[1];
    if (link !== undefined) {
      history.replaceState({}, "", "/");
      dispatchEvent(new PopStateEvent("popstate")); // the page behind it is the first one
      try {
        const me = (await this.http.call("POST", `auth/link/${link}`)) as Me;
        flag.set(false);
        if (me.gate?.is === "first") {
          await this.out(me.gate);
          return;
        }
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
    if (flag.is()) {
      try {
        await this.http.call("POST", "auth/out");
      } catch (e) {
        if (problem(e).code !== "sign-in") throw e;
      }
      flag.set(false);
    }
    const [{ value: me }, { value: power }] = await Promise.all([
      this.http.get<Me>("me"),
      this.http.get<Power>("power"),
    ]);
    this.store.set({ power, line: "live", seen: Date.now() });
    if (me.gate !== undefined) {
      await this.out(me.gate);
      return;
    }
    if (me.choose === true) {
      this.store.set({ gate: { is: "choose" } });
      return;
    }
    this.enter();
  }

  private enter(): void {
    this.in = true;
    this.store.drop("gate");
    this.line.start();
    this.everything();
    void this.where().catch(() => undefined);
  }

  /** The server hears which time zone its user is in, when that is another than it knows. */
  private async where(): Promise<void> {
    const zone = Intl.DateTimeFormat().resolvedOptions().timeZone;
    const { value } = await this.http.get<{ zone?: string }>("settings");
    if (value.zone !== zone) await this.http.call("PATCH", "settings", { zone });
  }

  /** Nobody is in: what this browser kept of devbox goes. */
  private async out(to: Gate): Promise<void> {
    // The last digit sends a passcode: how many it has is known before the server says it again.
    const { settings, gate: was } = this.store.state;
    const digits =
      settings?.digits ?? (was !== undefined && "digits" in was ? was.digits : undefined);
    const gate: Gate =
      (to.is === "out" || to.is === "removed") && to.digits === undefined && digits !== undefined
        ? { ...to, digits }
        : to;
    this.in = false;
    this.line.stop();
    await forget();
    dropLock();
    dropDrafts();
    this.kept.clear();
    this.store.reset({ ...EMPTY, power: this.store.state.power, gate, seen: Date.now() });
    void this.watchPower();
  }

  private watching = false;
  /** While nobody is in, how devbox stands is asked for: a wake that runs is shown to anyone. */
  private async watchPower(): Promise<void> {
    if (this.watching) return;
    this.watching = true;
    while (!this.in) {
      await after(this.store.state.power.state === "waking" ? 700 : 5000);
      if (this.inside() || document.visibilityState !== "visible") continue;
      try {
        this.store.set({ power: (await this.http.get<Power>("power")).value, line: "live" });
      } catch {
        this.store.set({ line: navigator.onLine ? "trying" : "offline" });
      }
    }
    this.watching = false;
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
    if (all !== undefined) {
      change.settings = all;
      keepLook(all.look);
    }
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
          const { value, asOf } = await this.http.get<unknown>(path);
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

  private show(path: string, value: unknown): void {
    const { failed } = this.store.state;
    if (failed?.[path] !== undefined)
      this.store.set({
        failed: Object.fromEntries(Object.entries(failed).filter(([p]) => p !== path)),
      });
    for (const r of [...this.readers]) if (r.path === path) r.got(value);
    const part = Object.entries(PATH).find(([, p]) => p === path)?.[0];
    if (part !== undefined) this.store.set({ [part]: value });
    if (path === "power") this.store.set({ power: value as Power });
    if (SETTINGS.some((p) => p === path)) {
      const settings = this.settingsOf((p) => this.kept.get(p)?.value);
      if (settings !== undefined) {
        this.store.set({ settings });
        keepLook(settings.look);
      }
    }
  }

  private missed(path: string, e: unknown): void {
    const p = problem(e);
    if (p.code === "sign-in") {
      void this.who().catch(() => undefined);
      return;
    }
    this.store.set({ failed: { ...this.store.state.failed, [path]: p } });
    for (const r of [...this.readers]) if (r.path === path) r.bad(p);
  }

  private settingsOf(read: (path: string) => unknown): Settings | undefined {
    const own = read("settings") as Settings | undefined;
    // One of the release before may be kept here still.
    if (own?.models === undefined) return undefined;
    const agents = read("agents") as Settings["agents"] | undefined;
    const connections = read("connections") as Settings["connections"] | undefined;
    const devices = read("devices") as Settings["devices"] | undefined;
    const repos = read("repos") as Pick<Settings, "repos" | "artifactsRepo"> | undefined;
    return {
      ...own,
      // What is kept may be of a release that did not have this kind yet.
      notify: { ...{ power: "now" }, ...own.notify },
      agents: agents ?? [],
      connections: connections ?? [],
      devices: devices ?? [],
      passkeys: (read("auth/passkeys") as Settings["passkeys"] | undefined) ?? [],
      tokens: (read("tokens") as Settings["tokens"] | undefined) ?? [],
      repos: repos?.repos ?? [],
      artifactsRepo: repos?.artifactsRepo ?? null,
    };
  }

  /** Everything on the page is read again: after a start, and when too much was missed. */
  private everything(): void {
    void this.fetch("power");
    if (this.gate) return;
    void this.fetch("power/log");
    void this.fetch("sessions");
    void this.fetch("artifacts");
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
    return (await this.http.get<unknown>(path)).value as T;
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
      default:
        for (const name of e.names) {
          const part = Object.entries(PATH).find(([, p]) => p === name)?.[0] as Part | undefined;
          if (name === "artifacts" || (part !== undefined && this.wanted.has(part)))
            void this.fetch(name);
          if (this.wanted.has("settings") && SETTINGS.some((p) => p === name))
            void this.fetch(name);
        }
        if (Date.now() - this.acted > MINE) glow(e.names);
    }
    for (const path of new Set([...this.readers].map((r) => r.path)))
      if (e.names.some((name) => under(name, path))) void this.fetch(path);
  }
  /** When this device last changed something: what changes right after is its own doing. */
  private acted = 0;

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
      const { machine, ...meta } = m.meta ?? {};
      const next: Chat = { ...c, ...meta, items };
      if (machine === null) delete next.machine;
      else if (machine !== undefined) next.machine = machine;
      return next;
    });
  }
  /** Messages the agent's own transcript does not have yet. */
  private readonly sent = new Set<string>();

  again(): void {
    if (this.in) {
      this.line.try();
      for (const path of Object.keys(this.store.state.failed ?? {})) void this.fetch(path);
    } else void this.who().catch(() => undefined);
  }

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

  async act(a: Act): Promise<Done> {
    const { http, store } = this;
    this.acted = Date.now();
    const none = (): (() => void) => () => undefined;
    const call = (
      method: "POST" | "PUT" | "PATCH" | "DELETE",
      path: string,
      body?: unknown,
      change: () => () => void = none,
    ): Promise<Done> => this.at(change, () => http.call(method, path, body) as Promise<Done>);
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
      case "here":
        return call("POST", `sessions/${a.session}/wait/here`);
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
        return this.then(
          call("POST", `sessions/${a.session}/screens/${a.shot}/comments`, { id, x, y, text }),
          `sessions/${a.session}/screens`,
        );
      }
      case "spots-send":
        return call("POST", `sessions/${a.session}/screens/send`);
      case "schedule": {
        const { id, ...rest } = a.schedule;
        const schedule = { ...rest, zone: Intl.DateTimeFormat().resolvedOptions().timeZone };
        const had = store.state.schedules;
        return this.then(
          id === undefined
            ? call("POST", "schedules", schedule)
            : call("PUT", `schedules/${id}`, schedule, () => {
                if (had !== undefined)
                  store.set({ schedules: had.map((s) => (s.id === id ? { ...s, ...rest } : s)) });
                return () => {
                  if (had !== undefined) store.set({ schedules: had });
                };
              }),
          "schedules",
        );
      }
      case "schedule-run":
        return call("POST", `schedules/${a.id}/run`);
      case "schedule-drop":
        return this.then(call("DELETE", `schedules/${a.id}`), "schedules");
      case "stop":
        return this.then(call("POST", `awake/${a.keeper}/stop`), "load");
      case "stop-rest":
        return this.then(call("POST", "awake/stop-rest"), "load");
      case "keep":
        return this.then(call("POST", `awake/${a.keeper}/keep`), "load");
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
        // The server says whether that sleep can still be called off.
        if (a.sleeps !== undefined) return call("POST", `power/stay?sleeps=${String(a.sleeps)}`);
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
        else await http.call("POST", "auth/passcode", { passcode: a.passcode });
        return {};
      case "in":
        this.enter();
        return {};
      case "sign-out":
        // The device is cleared at once; with no signal the server hears of it when there is one.
        flag.set(true);
        await this.out({ is: "out" });
        this.go("/");
        void this.who().catch(() => undefined);
        return {};
      case "sign-out-all":
        await http.call("POST", "auth/out/everywhere");
        await this.who();
        this.go("/");
        return {};
      case "passcode":
        await http.call("PUT", "auth/passcode", {
          passcode: a.passcode,
          ...(a.was === undefined ? {} : { was: a.was }),
        });
        return {};
      case "passcode-check":
        await http.call("POST", "auth/passcode/check", { passcode: a.passcode });
        return {};
      case "passcode-later":
        await http.call("POST", "auth/passcode/later");
        return {};
      case "passkey-make":
        return this.then(makePasskey(http), "auth/passkeys");
      case "passkey-drop":
        return this.then(call("DELETE", `auth/passkeys/${a.id}`), "auth/passkeys");
      case "device-out":
        return this.then(call("DELETE", `devices/${a.id}`), "devices");
      case "device-add":
        return (await http.call("POST", "devices")) as Done;
      case "token-make": {
        const made = (await http.call("POST", "tokens", { name: a.name })) as {
          token: string;
          url: string;
        };
        await this.fetch("tokens");
        return { id: made.token, url: made.url };
      }
      case "token-stop":
        return this.then(call("DELETE", `tokens/${a.id}`), "tokens");
      case "agent-in":
        return call("POST", `agents/${a.kind}/in`);
      case "agent-answer":
        return call("PUT", `agents/${a.kind}/in`, { text: a.text });
      case "agent-cancel":
        return call("DELETE", `agents/${a.kind}/in`);
      case "pushes":
        return this.then(a.on ? subscribe(http) : unsubscribe(http), "devices");
      case "push-test":
        // One that turns out to be known nowhere is off from then on.
        return call("POST", "push/test").catch(async (e: unknown) => {
          await this.fetch("devices");
          throw e;
        });
      case "set":
        return this.set(a.key, a.value);
      case "artifact-new":
        return call("POST", "artifacts");
      case "artifact-title":
        return call("PATCH", `artifacts/${a.artifact}`, { title: a.title });
      case "artifact-pin":
        return call("PATCH", `artifacts/${a.artifact}`, { pinned: a.pinned }, () => {
          const had = store.state.artifacts;
          const list = had?.list.map((d) => (d.id === a.artifact ? { ...d, pinned: a.pinned } : d));
          if (had !== undefined && list !== undefined) store.set({ artifacts: { ...had, list } });
          return () => {
            if (had !== undefined) store.set({ artifacts: had });
          };
        });
      case "artifact-edit":
        return call("PUT", `artifacts/${a.artifact}/blocks/${a.block}`, { markdown: a.markdown });
      case "artifact-hold":
        return call(a.on ? "POST" : "DELETE", `artifacts/${a.artifact}/blocks/${a.block}/hold`);
      case "artifact-check":
        return call("PUT", `artifacts/${a.artifact}/blocks/${a.block}`, { done: a.done });
      case "artifact-delete":
        return call("DELETE", `artifacts/${a.artifact}`);
      case "artifact-restore":
        return call("POST", `artifacts/${a.artifact}/restore`);
      case "artifact-version":
        return this.then(
          call("POST", `artifacts/${a.artifact}/versions/${String(a.version)}/restore`),
          `artifacts/${a.artifact}`,
        );
      case "comment": {
        const { do: _, artifact, ...comment } = a;
        return this.then(
          call("POST", `artifacts/${artifact}/comments`, comment),
          `artifacts/${artifact}`,
        );
      }
      case "comment-drop":
        return this.then(
          call("DELETE", `artifacts/${a.artifact}/comments/${a.id}`),
          `artifacts/${a.artifact}`,
        );
      case "comment-reply":
        return this.then(
          call("POST", `artifacts/${a.artifact}/comments/${a.id}/reply`, { text: a.text }),
          `artifacts/${a.artifact}`,
        );
      case "comments-send":
        return this.then(
          call("POST", `artifacts/${a.artifact}/comments/send`, { to: a.to }),
          `artifacts/${a.artifact}`,
        );
    }
  }

  /** Done is what the page shows: what it lists is read again before it hears so, and not after. */
  private async then(done: Promise<unknown>, ...lists: string[]): Promise<Done> {
    const v = (await done) as Done | undefined;
    await Promise.all(lists.map((path) => this.fetch(path)));
    return v ?? {};
  }

  showDemo(): void {
    location.assign("/demo");
  }

  /** One setting, by the name its page gives it. What a page opens with it comes back as `id`. */
  private async set(key: string, value: unknown): Promise<Done> {
    const { http } = this;
    const all = this.store.state.settings;
    const [part = "", name = ""] = key.split(".");
    const id = String(value);
    const open = (v: unknown): Done => {
      const url = (v as Done).url;
      return url === undefined ? {} : { id: url };
    };
    switch (part) {
      case "notify":
      case "start":
      case "models":
      case "efforts":
        // The page has put the whole of it in the store already.
        await http.call("PATCH", "settings", {
          [part]: all?.[part],
        });
        return {};
      case "keys":
      case "look":
        await http.call("PATCH", "settings", { [part]: value });
        return {};
      case "connection":
        if (name === "remove")
          return this.then(http.call("DELETE", `connections/${id}`), "connections");
        else if (name === "signin") return open(await http.call("POST", `connections/${id}/in`));
        else {
          const made = open(await http.call("POST", "connections", { address: value }));
          return made.id === undefined ? this.then(Promise.resolve(made), "connections") : made;
        }
      case "sync":
        await http.call("POST", "repos/sync");
        void this.fetch("repos");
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
      /** A machine that ended is null. */
      meta?: Partial<Omit<Chat, "items" | "machine">> & { machine?: Chat["machine"] | null };
    };
