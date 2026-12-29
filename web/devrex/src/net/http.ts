import type { Problem } from "../backend.ts";

/** An answer that is not what was asked for, with what the server said of it. */
export class Refused extends Error implements Problem {
  constructor(
    readonly code: string,
    readonly text: string,
    readonly status = 0,
    /** Seconds until it is worth another try; 0 when that is not said. */
    readonly wait = 0,
  ) {
    super(text);
  }
}

/** Where the API is: this page's own address, or DevRex's beside the editor. */
export interface Place {
  /** "" for this page's own address, or "https://dev.example.com". */
  origin: string;
}

const VERSION = "/api/v1/";

export interface Answer<T> {
  value: T;
  /** When it was true, for one that devbox left before it went to sleep. */
  asOf?: number;
}

type Method = "GET" | "POST" | "PUT" | "PATCH" | "DELETE";

/** Asks the API. Reads go with the tag of what is known, so that nothing comes twice. */
export class Http {
  private readonly known = new Map<string, { tag: string; value: unknown }>();

  constructor(readonly place: Place) {}

  /** The address of a path, for a WebSocket, a stream or a picture. */
  url(path: string, scheme: "http" | "ws" = "http"): string {
    const at = new URL(this.place.origin + VERSION + path, location.href);
    if (scheme === "ws") at.protocol = at.protocol === "http:" ? "ws:" : "wss:";
    return at.href;
  }

  async get<T>(path: string): Promise<Answer<T>> {
    const known = this.known.get(path);
    const r = await this.send("GET", path, undefined, known?.tag);
    if (r.status === 304 && known !== undefined) return { value: known.value as T };
    const value = (await this.body(r)) as T;
    const tag = r.headers.get("ETag");
    if (tag !== null) {
      if (this.known.size > 200) this.known.clear();
      this.known.set(path, { tag, value });
    }
    const asOf = Number(r.headers.get("X-Devbox-As-Of") ?? "0");
    return asOf > 0 ? { value, asOf } : { value };
  }

  async call(method: Exclude<Method, "GET">, path: string, body?: unknown): Promise<unknown> {
    return this.body(await this.send(method, path, body));
  }

  private async send(method: Method, path: string, body: unknown, tag?: string): Promise<Response> {
    const headers: Record<string, string> = {};
    if (tag !== undefined) headers["If-None-Match"] = tag;
    let data: BodyInit | null = null;
    if (body instanceof Blob) data = body;
    else if (body !== undefined) {
      headers["Content-Type"] = "application/json";
      data = JSON.stringify(body);
    }
    try {
      return await fetch(this.url(path), {
        method,
        headers,
        body: data,
        credentials: "include",
        cache: "no-store",
        signal: AbortSignal.timeout(method === "GET" ? 20_000 : 60_000),
      });
    } catch {
      throw new Refused("line", "devbox can't be reached now.");
    }
  }

  private async body(r: Response): Promise<unknown> {
    let value: unknown;
    try {
      value = r.status === 204 ? {} : await r.json();
    } catch {
      // Something in front of the gateway answered: a sign-in page, or an error of its own.
      throw new Refused("line", "devbox can't be reached now.", r.status);
    }
    if (r.ok) return value;
    const said = (value as { error?: { code?: string; message?: string } } | null)?.error;
    throw new Refused(
      said?.code ?? "line",
      said?.message ?? "devbox did not answer.",
      r.status,
      Number(r.headers.get("Retry-After") ?? "0") || 0,
    );
  }
}
