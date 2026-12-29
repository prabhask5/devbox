// @vitest-environment happy-dom
// The one live connection: what it says, and when it comes back.
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { Line } from "@devbox/devrex/net/line.ts";
import type { Event as Change } from "@devbox/devrex/net/line.ts";

/** A server whose streams the test holds. */
interface Stream {
  url: string;
  say: (event: string, data: unknown) => void;
  end: () => void;
  gone: boolean;
}
let streams: Stream[] = [];
let answers: "stream" | "nothing" | 401 = "stream";
let asked = 0;
const visible = vi.spyOn(document, "visibilityState", "get");
const online = vi.spyOn(navigator, "onLine", "get");

beforeEach(() => {
  vi.useFakeTimers();
  vi.spyOn(Math, "random").mockReturnValue(0.5);
  visible.mockReturnValue("visible");
  online.mockReturnValue(true);
  streams = [];
  asked = 0;
  answers = "stream";
  vi.stubGlobal("fetch", (url: string, o: RequestInit) => {
    asked++;
    if (answers === "nothing") return Promise.reject(new TypeError("no server"));
    if (answers === 401) return Promise.resolve(new Response(null, { status: 401 }));
    let to: ReadableStreamDefaultController<Uint8Array> | undefined;
    const body = new ReadableStream<Uint8Array>({
      start: (c) => {
        to = c;
      },
    });
    const text = new TextEncoder();
    const s: Stream = {
      url,
      gone: false,
      say: (event, data) =>
        to?.enqueue(text.encode(`event: ${event}\ndata: ${JSON.stringify(data)}\n\n`)),
      end: () => to?.close(),
    };
    o.signal?.addEventListener("abort", () => {
      s.gone = true;
    });
    streams.push(s);
    return Promise.resolve(new Response(body));
  });
});
afterEach(() => {
  vi.unstubAllGlobals();
  vi.useRealTimers();
});

const opens = (): { line: Line; said: string[]; got: number[] } => {
  const said: string[] = [];
  const got: number[] = [];
  const line = new Line({
    url: (after) => `/live?after=${String(after)}`,
    look: (name, path) => said.push(`${name} looks at ${path}`),
    on: (e: Change) => got.push(e.n),
    again: () => said.push("again"),
    back: () => said.push("back"),
    state: (s) => said.push(s),
    removed: () => said.push("removed"),
  });
  line.start();
  return { line, said, got };
};
const settle = (ms = 0): Promise<unknown> => vi.advanceTimersByTimeAsync(ms);

test("it goes on after the last number it saw, and takes the same number once", async () => {
  const { line, said, got } = opens();
  await settle();
  streams[0]?.say("ready", { n: 7, line: "a", again: true });
  streams[0]?.say("change", { n: 8, k: "x", names: [] });
  streams[0]?.say("change", { n: 8, k: "x", names: [] });
  streams[0]?.say("change", { n: 9, k: "x", names: [] });
  await settle();
  expect(got).toEqual([8, 9]);
  expect(said, "the first time there is nothing to read again").toEqual(["a looks at ", "live"]);
  streams[0]?.end();
  await settle(1000);
  expect(streams[1]?.url).toBe("/live?after=9");
  streams[1]?.say("ready", { n: 30, line: "b", again: true });
  await settle();
  expect(said.slice(2)).toEqual(["reading", "again", "b looks at ", "live", "back"]);
  line.stop();
});

test("without an answer it tries after one second, twice as long each time, thirty at most", async () => {
  answers = "nothing";
  const { line, said } = opens();
  await settle();
  const at: number[] = [];
  for (let s = 0; s < 130; s++) {
    const had = asked;
    await settle(1000);
    if (asked > had) at.push(s + 1);
  }
  expect(at).toEqual([1, 3, 7, 15, 31, 61, 91, 121]);
  expect(said, "and says so once that takes two seconds").toEqual(["trying"]);
  line.stop();
});

test("signal, or somebody who looks again, makes it try at once", async () => {
  answers = "nothing";
  const { line } = opens();
  await settle(16_000);
  let had = asked;
  dispatchEvent(new Event("online"));
  await settle();
  expect(asked).toBe(had + 1);
  await settle(5000);
  had = asked;
  document.dispatchEvent(new Event("visibilitychange"));
  await settle();
  expect(asked).toBe(had + 1);
  line.stop();
});

test("with no signal it does not try at all", async () => {
  const { line, said } = opens();
  await settle();
  online.mockReturnValue(false);
  dispatchEvent(new Event("offline"));
  await settle(120_000);
  expect(asked).toBe(1);
  expect(streams[0]?.gone).toBe(true);
  expect(said).toEqual(["offline"]);
  line.stop();
});

test("thirty seconds out of sight it lets go, and is back when it is looked at", async () => {
  const { line } = opens();
  await settle();
  streams[0]?.say("ready", { n: 1, line: "a", again: false });
  await settle();
  visible.mockReturnValue("hidden");
  document.dispatchEvent(new Event("visibilitychange"));
  await settle(29_000);
  expect(streams[0]?.gone).toBe(false);
  await settle(2000);
  expect(streams[0]?.gone).toBe(true);
  await settle(600_000);
  expect(asked).toBe(1);
  visible.mockReturnValue("visible");
  document.dispatchEvent(new Event("visibilitychange"));
  await settle();
  expect(asked).toBe(2);
  line.stop();
});

test("a stream that has said nothing for 45 seconds is dead", async () => {
  const { line } = opens();
  await settle();
  streams[0]?.say("ready", { n: 1, line: "a", again: false });
  await settle(44_000);
  expect(asked).toBe(1);
  await settle(2500);
  expect(asked).toBe(2);
  line.stop();
});

test("somebody who was signed out is told, and it does not try again", async () => {
  answers = 401;
  const { said } = opens();
  await settle(60_000);
  expect(said).toEqual(["removed"]);
  expect(asked).toBe(1);
});
