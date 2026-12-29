import type { LineState } from "../types.ts";

/** One thing that changed, by its number in the one sequence. */
export interface Event {
  n: number;
  k: string;
  v?: unknown;
  /** The paths of the API that answer something else now. */
  names: string[];
}

export interface LineOptions {
  url: (after: number) => string;
  /** Says what is open on this screen, to the stream of that name. */
  look: (line: string, path: string) => void;
  /** Each event, in order. */
  on: (e: Event) => void;
  /** What was missed is not known any more: everything shown is read again. */
  again: () => void;
  /** It is up after it was down: the server may be another release's by now. */
  back: () => void;
  state: (s: LineState) => void;
  /** Nobody is signed in here any more. */
  removed: () => void;
}

const FIRST = 1000;
const LONGEST = 30_000;
/** A stream that has said nothing for this long is dead: a comment comes every 20 seconds. */
const SILENCE = 45_000;
/** That it is down shows once that has taken this long. */
const SAY = 2000;
/** A page nobody looks at lets its stream go after this long. */
const HIDDEN = 30_000;

/** The one live connection, server-sent events: it comes back by itself, and says the last number it
 * saw. It is read by hand, because the browser's own reader tells neither that a sign-in ended nor
 * that the stream went silent. */
export class Line {
  private last = 0;
  private now: AbortController | undefined;
  private name: string | undefined;
  private wait = FIRST;
  private retry: ReturnType<typeof setTimeout> | undefined;
  private silence: ReturnType<typeof setTimeout> | undefined;
  private saying: ReturnType<typeof setTimeout> | undefined;
  private hiding: ReturnType<typeof setTimeout> | undefined;
  private on = false;
  private was = false;
  private looks = "";
  private readonly stops: (() => void)[] = [];

  constructor(private readonly o: LineOptions) {}

  start(): void {
    if (this.on) return;
    this.on = true;
    const listen = (on: EventTarget, name: string, f: () => void): void => {
      on.addEventListener(name, f);
      this.stops.push(() => {
        on.removeEventListener(name, f);
      });
    };
    listen(window, "online", () => {
      this.try();
    });
    listen(window, "offline", () => {
      this.drop();
      this.off();
    });
    listen(document, "visibilitychange", () => {
      clearTimeout(this.hiding);
      this.tell();
      if (document.visibilityState === "visible") this.try();
      else
        this.hiding = setTimeout(() => {
          this.drop();
        }, HIDDEN);
    });
    void this.connect();
  }

  stop(): void {
    this.on = false;
    for (const s of this.stops.splice(0)) s();
    this.drop();
    clearTimeout(this.hiding);
    clearTimeout(this.saying);
    this.saying = undefined;
    this.was = false;
  }

  /** What the user looks at: devbox sends no notification of that. */
  look(path: string): void {
    if (this.looks === path) return;
    this.looks = path;
    this.tell();
  }

  private tell(): void {
    if (this.name !== undefined)
      this.o.look(this.name, document.visibilityState === "visible" ? this.looks : "");
  }

  /** Tries at once, when it is not up and not on its way. */
  try(): void {
    if (!this.on || this.now !== undefined) return;
    clearTimeout(this.retry);
    this.wait = FIRST;
    void this.connect();
  }

  private drop(): void {
    clearTimeout(this.retry);
    clearTimeout(this.silence);
    const s = this.now;
    this.now = undefined;
    this.name = undefined;
    s?.abort();
  }

  private async connect(): Promise<void> {
    if (!navigator.onLine) {
      this.off();
      return;
    }
    this.say();
    const s = new AbortController();
    this.now = s;
    this.heard();
    const mine = (): boolean => this.now === s;
    try {
      const r = await fetch(this.o.url(this.last), {
        credentials: "include",
        cache: "no-store",
        redirect: "error",
        headers: { Accept: "text/event-stream" },
        signal: s.signal,
      });
      if (r.status === 401 && mine()) {
        this.stop();
        this.o.removed();
        return;
      }
      if (!r.ok || r.body === null) throw new Error(String(r.status));
      const reader = r.body.pipeThrough(new TextDecoderStream()).getReader();
      let rest = "";
      for (;;) {
        const { done, value } = await reader.read();
        if (done || !mine()) break;
        this.heard();
        const parts = (rest + value).split("\n\n");
        rest = parts.pop() ?? "";
        for (const part of parts) if (mine()) this.said(part);
      }
    } catch {
      // It ended, or never began: both are tried again below.
    }
    if (!mine()) return;
    this.now = undefined;
    this.name = undefined;
    clearTimeout(this.silence);
    this.later();
  }

  private said(text: string): void {
    let name = "";
    let data = "";
    for (const line of text.split("\n")) {
      if (line.startsWith("event: ")) name = line.slice(7);
      else if (line.startsWith("data: ")) data += line.slice(6);
    }
    if (name === "ready") {
      const r = JSON.parse(data) as { n: number; line: string; again: boolean };
      const first = this.last === 0;
      this.last = r.n;
      this.name = r.line;
      this.wait = FIRST;
      clearTimeout(this.saying);
      this.saying = undefined;
      if (r.again && !first) {
        this.o.state("reading");
        this.o.again();
      }
      this.tell();
      this.o.state("live");
      if (this.was) this.o.back();
      this.was = true;
      return;
    }
    if (name !== "change") return;
    const e = JSON.parse(data) as Event;
    // The same number twice is the same event.
    if (e.n <= this.last) return;
    this.last = e.n;
    this.o.on(e);
  }

  private heard(): void {
    clearTimeout(this.silence);
    this.silence = setTimeout(() => {
      this.drop();
      this.later();
    }, SILENCE);
  }

  private later(): void {
    if (!this.on) return;
    if (!navigator.onLine) {
      this.off();
      return;
    }
    this.say();
    // Not all at the same moment, when a gateway that restarted has many.
    const wait = this.wait * (0.85 + Math.random() * 0.3);
    this.wait = Math.min(LONGEST, this.wait * 2);
    this.retry = setTimeout(() => {
      void this.connect();
    }, wait);
  }

  /** There is no signal: nothing to try, and nothing to say but that. */
  private off(): void {
    clearTimeout(this.saying);
    this.saying = undefined;
    this.o.state("offline");
  }

  /** Says that it connects again, once that takes long enough to notice. */
  private say(): void {
    this.saying ??= setTimeout(() => {
      this.o.state("trying");
    }, SAY);
  }
}
