// @vitest-environment happy-dom
// What the app says, asks and keeps on this device, each part by itself.
import { render } from "preact";
import type { JSX } from "preact";
import { act } from "preact/test-utils";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import {
  dropLock,
  keepLock,
  lockAfter,
  lockState,
  unlock,
  useLocked,
} from "@devbox/devrex/lock.ts";
import { Refused } from "@devbox/devrex/net/http.ts";
import type { Bot, Model, Settings } from "@devbox/devrex/types.ts";
import { Keypad, placeOf } from "@devbox/devrex/ui/keypad.tsx";
import { effortName, modelName, startsWith } from "@devbox/devrex/ui/model.tsx";
import { Slips, say, silence, unsay } from "@devbox/devrex/ui/slip.tsx";

let host: HTMLElement;
beforeEach(() => {
  vi.useFakeTimers({ now: new Date(2026, 11, 24, 12) });
  localStorage.clear();
  host = document.createElement("div");
  document.body.append(host);
});
afterEach(() => {
  render(null, host);
  host.remove();
  silence();
  dropLock();
  vi.useRealTimers();
});
const show = async (it: JSX.Element): Promise<void> => {
  await act(() => {
    render(it, host);
  });
};
const later = (ms: number): Promise<void> =>
  act(async () => {
    await vi.advanceTimersByTimeAsync(ms);
  });
const press = (name: string): Promise<void> =>
  act(() => {
    const all = [...host.querySelectorAll("button")];
    const it = all.find((b) => b.textContent === name || b.getAttribute("aria-label") === name);
    if (it === undefined) throw new Error(`no button "${name}"`);
    it.click();
  });

// What it says

test("a message goes by itself after four seconds, and one with Undo after six, with a line", async () => {
  await show(<Slips />);
  await act(() => {
    say({ text: "Saved", ms: 4000 });
  });
  expect(host.textContent).toContain("Saved");
  await later(3900);
  expect(host.textContent).toContain("Saved");
  await later(400);
  expect(host.querySelector(".slip")).toBeNull();
  const undo = vi.fn();
  await act(() => {
    say({ text: "Deleted", ms: 6000, line: true, button: { label: "Undo", do: undo } });
  });
  expect(host.querySelector<HTMLElement>(".slip > i")?.style.animationDuration).toBe("6000ms");
  await later(5500);
  await press("Undo");
  expect(undo).toHaveBeenCalledOnce();
  await later(300);
  expect(host.querySelector(".slip")).toBeNull();
});

test("a message stays as long for whoever wants less motion", async () => {
  vi.spyOn(window, "matchMedia").mockImplementation(
    (media) => ({ media, matches: media.includes("reduce") }) as MediaQueryList,
  );
  await show(<Slips />);
  await act(() => {
    say({ text: "Deleted", ms: 6000 });
  });
  await later(5500);
  expect(host.textContent).toContain("Deleted");
  vi.restoreAllMocks();
});

test("messages come one at a time, and one with something to do waits until it is done", async () => {
  await show(<Slips />);
  await act(() => {
    say({
      text: "A new version is there.",
      closes: true,
      button: { label: "Reload", do: vi.fn() },
    });
    say({ text: "Saved", ms: 4000 });
  });
  expect(host.querySelectorAll(".slip")).toHaveLength(1);
  expect(host.textContent, "what goes by itself is first").toContain("Saved");
  await later(4300);
  expect(host.textContent).toContain("A new version is there.");
  await later(600_000);
  expect(host.textContent).toContain("A new version is there.");
  await press("Put it away");
  await later(300);
  expect(host.querySelector(".slip")).toBeNull();
});

test("of what can be said again there is one, the last", async () => {
  await show(<Slips />);
  await act(() => {
    say({ text: "1 more message.", key: "more", closes: true });
    say({ text: "2 more messages.", key: "more", closes: true });
  });
  expect(host.textContent).toContain("2 more messages.");
  await act(() => {
    unsay("more");
  });
  expect(host.querySelector(".slip")).toBeNull();
});

// The keys

const NONE = { n: 0, text: "", until: 0 };

test("the last digit sends the passcode, from the keys or a keyboard, and there is no button for it", async () => {
  const send = vi.fn();
  await show(<Keypad digits={6} tried={NONE} busy={false} send={send} />);
  for (const k of ["1", "2", "3"]) await press(k);
  expect(host.querySelectorAll(".dots9 .on")).toHaveLength(3);
  await press("Delete");
  await act(() => {
    for (const key of ["3", "4", "5", "6"])
      dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true }));
  });
  expect(send).toHaveBeenCalledExactlyOnceWith("123456");
  expect(host.querySelector(".dots9")?.textContent, "the digits are never shown").toBe("");
});

test("a wrong one empties the dots, and after too many the keys wait and count down", async () => {
  const send = vi.fn();
  await show(<Keypad digits={6} tried={NONE} busy={false} send={send} />);
  await press("1");
  await show(
    <Keypad digits={6} tried={{ ...NONE, n: 1, text: "Not that one." }} busy={false} send={send} />,
  );
  expect(host.querySelectorAll(".dots9 .on")).toHaveLength(0);
  expect(host.textContent).toContain("Not that one.");
  await show(
    <Keypad
      digits={6}
      tried={{ n: 2, text: "", until: Date.now() + 90_000 }}
      busy={false}
      send={send}
    />,
  );
  expect(host.textContent).toContain("1:30");
  await later(31_000);
  expect(host.textContent).toContain("0:59");
  const key = [...host.querySelectorAll("button")].find((b) => b.textContent === "1");
  expect(key?.disabled).toBe(true);
});

test("DevRex looks at the key that was pressed", () => {
  expect(placeOf("1")).toEqual({ x: -1, y: 0.25 });
  expect(placeOf("6")).toEqual({ x: 1, y: 0.5 });
  expect(placeOf("0")).toEqual({ x: 0, y: 1 });
});

// The lock

const never = (): Promise<unknown> => Promise.reject(new Refused("line", "", 0, 0));
const tries = (code: string, check = never): Promise<string> =>
  unlock(code, check).then(
    () => "open",
    (e: unknown) => (e instanceof Refused ? `${e.code} ${String(e.wait)}` : String(e)),
  );

test("the lock opens with no signal, keeps no passcode, and waits after five wrong ones", async () => {
  await keepLock(5, "246810");
  expect(JSON.stringify(localStorage)).not.toContain("246810");
  expect(await tries("246810")).toBe("open");
  for (let i = 0; i < 4; i++) expect(await tries("111111")).toBe("refused 0");
  expect(await tries("111111")).toBe("refused 30");
  expect(await tries("246810"), "none is looked at while it waits").toBe("wait 30");
  vi.setSystemTime(Date.now() + 31_000);
  expect(await tries("111111")).toBe("refused 60");
  vi.setSystemTime(Date.now() + 61_000);
  expect(await tries("246810")).toBe("open");
  expect(lockState()?.wrong).toBe(0);
});

test("a passcode that was changed on another device opens it, once the server knows it", async () => {
  await keepLock(5, "246810");
  expect(await tries("135791", () => Promise.resolve())).toBe("open");
  expect(await tries("135791"), "and from then on with no signal").toBe("open");
  expect(await tries("246810")).toBe("refused 0");
});

test("it asks after so many minutes away, and not before", async () => {
  const Page = (): JSX.Element => <p>{useLocked()[0] ? "locked" : "open"}</p>;
  await keepLock(5, "246810");
  await show(<Page />);
  expect(host.textContent).toBe("open");
  const away = async (ms: number): Promise<void> => {
    const hidden = vi.spyOn(document, "hidden", "get").mockReturnValue(true);
    await act(() => {
      document.dispatchEvent(new Event("visibilitychange"));
    });
    vi.setSystemTime(Date.now() + ms);
    hidden.mockReturnValue(false);
    await act(() => {
      document.dispatchEvent(new Event("visibilitychange"));
    });
    hidden.mockRestore();
  };
  await away(4 * 60_000);
  expect(host.textContent).toBe("open");
  await away(5 * 60_000);
  expect(host.textContent).toBe("locked");
  await act(() => {
    dropLock();
  });
  expect(host.textContent, "switched off there is nothing to open").toBe("open");
  await keepLock(5, "246810");
  lockAfter(0);
  await away(1);
  expect(host.textContent, "at once").toBe("locked");
});

// Models

const model = (m: Partial<Model> & { name: string }): Model => ({ about: "", efforts: [], ...m });
const MINE: Record<Bot, Model[]> = {
  cc: [
    model({ id: "opus", name: "Opus 5.6", efforts: ["Low", "High", "Max"], default: true }),
    model({ id: "haiku", name: "Haiku 5.5" }),
  ],
  cx: [model({ name: "GPT-6.3", efforts: ["Low", "Extra high"], effort: "Low", default: true })],
  oc: [],
};
const settings = (models: Record<Bot, string>, efforts: Record<Bot, string>): Settings =>
  ({
    models,
    efforts,
    agents: (["cc", "cx", "oc"] as const).map((kind) => ({
      kind,
      signedIn: true,
      models: MINE[kind],
    })),
  }) as unknown as Settings;

test("a new session starts with its own agent's model and effort", () => {
  const all = settings({ cc: "opus", cx: "", oc: "" }, { cc: "High", cx: "extra high", oc: "Max" });
  expect(startsWith(all, "cc")).toEqual({ model: "opus", effort: "High" });
  expect(startsWith(all, "cx")).toEqual({ model: "", effort: "extra high" });
  expect(startsWith(all, "oc"), "no effort that its model does not have").toEqual({
    model: "",
    effort: "",
  });
  expect(startsWith(undefined, "cc")).toEqual({ model: "", effort: "" });
});

test("a choice reads as a model with its version, also when nothing was chosen", () => {
  expect(modelName(MINE.cc, "")).toBe("Opus 5.6");
  expect(modelName(MINE.cc, "haiku")).toBe("Haiku 5.5");
  expect(modelName([], ""), "and as nothing where nobody said what there is").toBe("");
  expect(effortName(MINE.cc, { model: "", effort: "max" })).toBe("Max");
  expect(effortName(MINE.cc, { model: "", effort: "" })).toBe("Its own");
  expect(effortName(MINE.cx, { model: "", effort: "" })).toBe("Low");
  expect(effortName(MINE.cc, { model: "haiku", effort: "" })).toBe("");
});
