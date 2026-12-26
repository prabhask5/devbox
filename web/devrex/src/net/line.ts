import type { LineState } from "../types.ts";

/** One thing that changed, by its number in the one sequence. */
export interface Event {
  n: number;
  k: string;
  v?: unknown;
}

export interface LineOptions {
  url: (after: number) => string;
  /** Each event, in order. */
  on: (e: Event) => void;
  /** What was missed is too much: everything shown is read again. */
  again: () => void;
  state: (s: LineState) => void;
  /** This device was removed. */
  removed: () => void;
}

const FIRST = 1000;
const LONGEST = 30_000;
/** A line that has said nothing for this long is dead: a beat comes every 15 seconds. */
const SILENCE = 45_000;
/** "Connecting again" shows once that has taken this long. */
const SAY = 2000;
/** A page nobody looks at lets its line go after this long. */
const HIDDEN = 30_000;

/** The one live connection: it comes back by itself, and says the last number it saw. */
export class Line {
  private last = 0;
  private socket: WebSocket | undefined;
  private wait = FIRST;
  private retry: ReturnType<typeof setTimeout> | undefined;
  private silence: ReturnType<typeof setTimeout> | undefined;
  private saying: ReturnType<typeof setTimeout> | undefined;
  private hiding: ReturnType<typeof setTimeout> | undefined;
  private on = false;
  private up = false;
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
      this.now();
    });
    listen(window, "offline", () => {
      this.drop();
      this.o.state("offline");
    });
    listen(document, "visibilitychange", () => {
      clearTimeout(this.hiding);
      this.tell();
      if (document.visibilityState === "visible") this.now();
      else
        this.hiding = setTimeout(() => {
          this.drop();
        }, HIDDEN);
    });
    this.connect();
  }

  stop(): void {
    this.on = false;
    for (const s of this.stops.splice(0)) s();
    this.drop();
    clearTimeout(this.saying);
    this.saying = undefined;
  }

  /** What the user looks at: devbox sends no notification of that. */
  look(path: string): void {
    if (this.looks === path) return;
    this.looks = path;
    this.tell();
  }

  private tell(): void {
    if (this.up)
      this.socket?.send(
        JSON.stringify({ look: document.visibilityState === "visible" ? this.looks : "" }),
      );
  }

  /** Tries at once, when it is not up and not on its way. */
  private now(): void {
    if (!this.on || this.socket !== undefined) return;
    clearTimeout(this.retry);
    this.wait = FIRST;
    this.connect();
  }

  private drop(): void {
    clearTimeout(this.retry);
    clearTimeout(this.silence);
    const s = this.socket;
    this.socket = undefined;
    this.up = false;
    s?.close();
  }

  private connect(): void {
    if (!navigator.onLine) {
      this.o.state("offline");
      return;
    }
    this.say();
    const s = new WebSocket(this.o.url(this.last));
    this.socket = s;
    this.heard();
    s.onmessage = (m) => {
      if (this.socket !== s) return;
      this.heard();
      let e: Event;
      try {
        e = JSON.parse(String(m.data)) as Event;
      } catch {
        return;
      }
      if (e.k === "reset") {
        this.last = e.n;
        this.o.state("reading");
        this.o.again();
        return;
      }
      if (e.k === "ready") {
        this.last = Math.max(this.last, e.n);
        this.wait = FIRST;
        clearTimeout(this.saying);
        this.saying = undefined;
        this.up = true;
        this.tell();
        this.o.state("live");
        return;
      }
      if (e.k === "beat") return;
      // The same number twice is the same event.
      if (e.n <= this.last) return;
      this.last = e.n;
      this.o.on(e);
    };
    s.onclose = (c) => {
      if (this.socket !== s) return;
      this.socket = undefined;
      this.up = false;
      clearTimeout(this.silence);
      if (c.code === 4001) {
        this.stop();
        this.o.removed();
        return;
      }
      this.later();
    };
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
      this.o.state("offline");
      return;
    }
    this.say();
    // Not all at the same moment, when a gateway that restarted has many.
    const wait = this.wait * (0.85 + Math.random() * 0.3);
    this.wait = Math.min(LONGEST, this.wait * 2);
    this.retry = setTimeout(() => {
      this.connect();
    }, wait);
  }

  /** Says that it connects again, once that takes long enough to notice. */
  private say(): void {
    this.saying ??= setTimeout(() => {
      this.o.state("trying");
    }, SAY);
  }
}
