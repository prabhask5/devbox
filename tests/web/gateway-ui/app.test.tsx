// @vitest-environment happy-dom
import { cleanup, render, screen } from "@testing-library/preact";
import { afterEach, expect, test, vi } from "vitest";
import { App, followup } from "@devbox/gateway-ui/App.tsx";
import type { Boot } from "@devbox/gateway-ui/App.tsx";
import type { GatewayStatus } from "@devbox/gateway-ui/status.ts";
import { fixture } from "./fixtures.ts";

afterEach(cleanup);

function show(name: string, handlers: { onSkip?: () => void; onRetry?: () => void } = {}) {
  const { boot, status, now } = fixture(name);
  const view = render(
    <App
      boot={boot}
      status={status}
      now={now ?? 0}
      next="/workspace?folder=/home/dev/code#top"
      onSkip={handlers.onSkip ?? (() => undefined)}
      onRetry={handlers.onRetry ?? (() => undefined)}
    />,
  );
  return { ...view, then: followup(boot, status) };
}

const text = (selector: string) =>
  [...document.querySelectorAll(selector)].map((el) => el.textContent.trim());
const dot = () => document.querySelector(".dot")?.className;

test("asleep: asks for the wake password and returns to the page asked for", () => {
  const { then } = show("asleep-signin");
  expect(screen.getByRole("heading").textContent).toBe("Devbox is asleep");
  expect(text(".sub")).toEqual([
    "Enter your wake password to start it. This device will be remembered.",
  ]);
  expect(text(".brand")).toEqual(["code.example.com"]);

  const form = document.querySelector("form");
  expect(form?.method).toBe("post");
  expect(form?.getAttribute("action")).toBe("/__devbox/login");
  const password = screen.getByLabelText<HTMLInputElement>("Wake password");
  expect(password.type).toBe("password");
  expect(password.name).toBe("password");
  expect(password.required).toBe(true);
  expect(password.getAttribute("autocomplete")).toBe("current-password");
  expect(document.querySelector<HTMLInputElement>("input[name=next]")?.value).toBe(
    "/workspace?folder=/home/dev/code#top",
  );
  expect(screen.getByRole("button").textContent).toBe("Wake");
  expect(screen.queryByRole("alert")).toBeNull();
  expect(screen.queryByRole("progressbar")).toBeNull();
  expect(then).toBe("none");
});

test("asleep: shows why signing in failed", () => {
  show("signin-error");
  expect(screen.getByRole("alert").textContent).toBe("Wrong password.");
});

test("waking: title by kind, typical duration, progress and the steps that take time", () => {
  const { then } = show("waking");
  expect(screen.getByRole("heading").textContent).toBe("Waking your devbox");
  expect(text(".sub")).toEqual(["Usually takes about 3.4s (median of last 7)"]);
  expect(dot()).toBe("dot live");
  expect(text(".meta span")).toEqual(["1.9s", "about 1.5s left"]);
  expect(screen.getByRole("progressbar").getAttribute("aria-valuenow")).toBe("56");
  // A step expected to take under half a second has no row of its own: Rex and code-server
  // start within the VM's step, and the repositories always have theirs.
  expect(text("li .lbl")).toEqual([
    "Starting the devboxRestoring saved memory — your sessions pick up where they left off",
    "Syncing repositories from GitHub",
  ]);
  expect([...document.querySelectorAll("li")].map((li) => li.className)).toEqual([
    "active",
    "pending",
  ]);
  expect(text("li .t")).toEqual(["1.9s / ~2.4s", "~0.3s"]);
  expect(screen.queryByRole("button", { name: "Open now" })).toBeNull();
  expect(text("footer")[0]).toMatch(/^Went to sleep .+ \(idle 15m\)$/);
  expect(text("pre")).toEqual(["Restoring the devbox from its saved memory"]);
  expect(then).toBe("none");
});

test("syncing: repository progress, the current repository and Open now", () => {
  const onSkip = vi.fn();
  show("syncing", { onSkip });
  expect(text(".meta span")).toEqual(["6.8s", "about 0.8s left"]);
  // Rex started in no time: it has no row, and a step that took longer than expected has one.
  expect(text("li .lbl").map((label) => label.slice(0, 12))).toEqual([
    "Starting the",
    "Waiting for ",
    "Syncing repo",
  ]);
  expect([...document.querySelectorAll("li")].map((li) => li.className)).toEqual([
    "done",
    "done",
    "active",
  ]);
  expect(text("li .t")).toEqual(["2.5s", "2.4s", "0.6s / ~1.4s"]);
  expect(text("li small").at(-1)).toBe("0 of 3 repositories · lantern");
  expect(text(".chip")).toEqual(["lantern…"]);
  screen.getByText("Open now").click();
  expect(onSkip).toHaveBeenCalledOnce();
});

test("syncing: a repository whose result is in is drawn once, not also as the one running", () => {
  const { boot, status, now } = fixture("syncing-results");
  const sync = status?.wake?.sync;
  if (!status || !sync) throw new Error("the fixture has no sync");
  const done = { ...sync, current: sync.results[1]?.name };
  render(
    <App
      boot={boot}
      status={{ ...status, wake: { ...status.wake, sync: done } } as typeof status}
      now={now ?? 0}
      next="/"
      onSkip={() => undefined}
      onRetry={() => undefined}
    />,
  );
  expect(text(".chip")).toEqual(["dotfiles", "devbox ↓", "website", "moi ⚠", "old-api ✕"]);
});

test("a step that took under half a second is in the step before it", () => {
  const { boot, status, now } = fixture("syncing");
  const wake = status?.wake;
  if (!status || !wake) throw new Error("the fixture has no wake");
  const start = wake.phases.start?.end ?? 0;
  const phases = {
    ...wake.phases,
    rex: { start, end: start + 300 },
    code: { start: start + 300, end: start + 700 },
  };
  render(
    <App
      boot={boot}
      status={{ ...status, wake: { ...wake, phases } }}
      now={now ?? 0}
      next="/"
      onSkip={() => undefined}
      onRetry={() => undefined}
    />,
  );
  // 2.5s of the VM, 0.3s of Rex and 0.4s of code-server: one row, 3.2s.
  expect(text("li .t")).toEqual(["3.2s", "0.6s / ~1.4s"]);
});

test("the live copy of the dotfiles is named as what it is, apart from the repository", () => {
  const { boot, status, now } = fixture("syncing-results");
  const sync = status?.wake?.sync;
  if (!status || !sync) throw new Error("the fixture has no sync");
  const mirror = { name: "~/dotfiles", status: "current", detail: "up to date on main" };
  const withMirror = { ...sync, results: [...sync.results, mirror], current: "~/dotfiles" };
  render(
    <App
      boot={boot}
      status={{ ...status, wake: { ...status.wake, sync: withMirror } } as typeof status}
      now={now ?? 0}
      next="/"
      onSkip={() => undefined}
      onRetry={() => undefined}
    />,
  );
  expect(text(".chip").at(-1)).toBe("dotfiles (live copy)");
  expect(document.querySelector(".chip:last-child")?.getAttribute("title")).toBe(
    "~/dotfiles, the copy of your dotfiles that shells and agents read: up to date, nothing to do: up to date on main",
  );
  expect(text("li small").at(-1)).toMatch(/ · dotfiles \(live copy\)$/);
});

test("Open now stands above the repositories, and Ready keeps its place", () => {
  show("syncing-results");
  const button = screen.getByRole("button", { name: "Open now" });
  const repos = document.querySelector(".repos");
  if (!repos) throw new Error("no repositories are drawn");
  expect(button.compareDocumentPosition(repos) & Node.DOCUMENT_POSITION_FOLLOWING).not.toBe(0);
  cleanup();
  show("ready");
  expect(screen.queryByRole("button", { name: "Open now" })).toBeNull();
  expect(document.querySelector(".row .kept")).not.toBeNull();
});

test("syncing: every result is a chip marked by its outcome", () => {
  show("syncing-results");
  expect(text(".chip")).toEqual([
    "dotfiles",
    "devbox ↓",
    "website",
    "moi ⚠",
    "old-api ✕",
    "notes…",
  ]);
  expect([...document.querySelectorAll(".chip")].map((chip) => chip.className)).toEqual([
    "chip current",
    "chip updated",
    "chip cloned",
    "chip conflict",
    "chip error",
    "chip syncing",
  ]);
  expect(document.querySelector(".chip.conflict")?.getAttribute("title")).toContain(
    "left exactly as it was",
  );
  // No chip is a colour alone: each says what its state is.
  expect([...document.querySelectorAll(".chip")].map((chip) => chip.getAttribute("title"))).toEqual(
    expect.arrayContaining([
      expect.stringMatching(/^up to date, nothing to do/),
      "being synced now",
    ]),
  );
  expect(text(".meta span")[1]).toBe("a few more seconds");
});

test("cold boot without history: says it is learning", () => {
  show("cold-first");
  expect(screen.getByRole("heading").textContent).toBe("Booting your devbox");
  expect(text(".sub")).toEqual(["First wake — learning how long this takes"]);
  expect(text(".brand")).toEqual(["code.example.com"]);
  expect(text("li small")[0]).toBe("Fresh boot");
  expect(text("footer")).toEqual([""]);
});

test("a skipped phase is struck through", () => {
  show("sync-skipped");
  expect([...document.querySelectorAll("li")].map((li) => li.className).at(-1)).toBe("skipped");
  expect(text("li .t").at(-1)).toBe("skipped");
});

test("ready: says what opens and reloads into it", () => {
  const { then } = show("ready");
  expect(screen.getByRole("heading").textContent).toBe("Ready");
  expect(text(".sub")).toEqual(["Opening VS Code…"]);
  expect(dot()).toBe("dot ok");
  // Where the time went, on the clock above it.
  expect(text(".meta span")).toEqual(["3.5s", "done: memory restored 2.5s"]);
  expect(screen.getByRole("progressbar").getAttribute("aria-valuenow")).toBe("100");
  expect(then).toBe("open");
});

test("error: the reason and Try again", () => {
  const onRetry = vi.fn();
  const { then } = show("error", { onRetry });
  expect(screen.getByRole("heading").textContent).toBe("Couldn't wake the devbox");
  expect(text(".sub")).toEqual(["code-server did not come up within 3m0s"]);
  expect(dot()).toBe("dot bad");
  expect(text(".meta span")).toEqual(["183s", ""]);
  screen.getByText("Try again").click();
  expect(onRetry).toHaveBeenCalledOnce();
  expect(then).toBe("none");
});

test("stopping, with a wake asked for: it wakes once the memory is saved", () => {
  const { then } = show("stopping");
  expect(screen.getByRole("heading").textContent).toBe("Going to sleep…");
  expect(text(".sub")).toEqual([
    "Saving its memory. You asked to wake it: it wakes as soon as that is done.",
  ]);
  expect(screen.queryByRole("progressbar")).toBeNull();
  expect(then).toBe("none");
});

test("reconnecting: names the service that is not answering and retries", () => {
  const { then } = show("reconnecting");
  expect(screen.getByRole("heading").textContent).toBe("Reconnecting…");
  expect(text(".sub")).toEqual(["The devbox is up but code-server isn't answering yet."]);
  expect(then).toBe("reconnect");
});

test("unconfigured: how to set it up, and nothing to sign in to", () => {
  const { then } = show("unconfigured");
  expect(screen.getByRole("heading").textContent).toBe("devbox is not set up yet");
  expect(text(".sub")).toEqual(["Run devbox up on the server to finish setting it up."]);
  expect(document.querySelector("form")).toBeNull();
  expect(then).toBe("none");
});

test("status changes are announced to screen readers", () => {
  show("waking");
  const live = document.querySelector("[aria-live=polite]");
  expect(live?.querySelector("h1")?.textContent).toBe("Waking your devbox");
  expect(live?.querySelector(".sub")).not.toBeNull();
});

test("before the first event it says it is connecting", () => {
  const { boot } = fixture("waking");
  render(
    <App
      boot={boot}
      status={undefined}
      now={0}
      next="/"
      onSkip={() => undefined}
      onRetry={() => undefined}
    />,
  );
  expect(screen.getByRole("heading").textContent).toBe("Connecting…");
});

test("a wake that came during maintenance waits for it first", () => {
  const { boot, status, now } = fixture("waking");
  const wake = status?.wake;
  if (!status || !wake) throw new Error("the waking fixture has a wake");
  render(
    <App
      boot={boot}
      status={{
        ...status,
        phase: "waking",
        wake: {
          ...wake,
          current: "maintenance",
          phases: { maintenance: { start: wake.requestedAt } },
        },
      }}
      now={now ?? 0}
      next="/"
      onSkip={() => undefined}
      onRetry={() => undefined}
    />,
  );
  expect(text("li .lbl")[0]).toBe(
    "Finishing the devbox's maintenanceUpdates run while nobody uses the devbox; never stopped half-way",
  );
  expect(text("li .t")[0]).toBe("1.9s");
  expect([...document.querySelectorAll("li")].map((li) => li.className)).toEqual([
    "active",
    "pending",
    "pending",
  ]);
});

test("maintenance before a sleep, with nobody waiting yet", () => {
  const { boot, status, now } = fixture("stopping");
  if (!status) throw new Error("the stopping fixture has a status");
  render(
    <App
      boot={boot}
      status={{ ...status, phase: "maintaining" }}
      now={now ?? 0}
      next="/"
      onSkip={() => undefined}
      onRetry={() => undefined}
    />,
  );
  expect(screen.getByRole("heading").textContent).toBe("Finishing maintenance…");
});

/** The status once its wake is over, the VM running or stopped since. */
function ended(status: GatewayStatus, vm: "running" | "stopped"): GatewayStatus {
  if (!status.wake) throw new Error("a status with a wake");
  return { ...status, phase: "idle", vm, wake: { ...status.wake, done: true } };
}

/** The waking fixture as a page without the cookie, or one that asks, sees it. */
function asOther(
  boot: Partial<Boot>,
  change: (status: GatewayStatus) => GatewayStatus = (status) => status,
  followed = false,
) {
  const waking = fixture("waking");
  if (!waking.status?.wake) throw new Error("the waking fixture has a wake");
  const shown = { ...waking.boot, ...boot };
  const status = change({
    ...waking.status,
    wake: { ...waking.status.wake, reason: "ssh" },
  });
  const onWake = vi.fn();
  render(
    <App
      boot={shown}
      status={status}
      now={waking.now ?? 0}
      next="/"
      onSkip={() => undefined}
      onRetry={() => undefined}
      onWake={onWake}
      followed={followed}
    />,
  );
  return { then: followup(shown, status, followed), onWake };
}

test("without the cookie, a wake started elsewhere shows live, without the form", () => {
  const { then } = asOther({ needsAuth: true });
  expect(screen.getByRole("heading").textContent).toBe(
    "Waking: started from Rex or SSH at 04:53 EDT",
  );
  expect(text(".sub")).toEqual(["It asks for your wake password when it is ready."]);
  expect(screen.getByRole("progressbar")).not.toBeNull();
  // Rex and code-server are expected in under half a second here: part of the VM's row.
  expect(text("li .lbl").length).toBe(2);
  expect(text(".meta span")).toEqual(["1.9s", "about 1.5s left"]);
  expect(document.querySelector("form")).toBeNull();
  expect(then).toBe("none");
});

test("without the cookie, the wake it followed ends at the form of an awake devbox", () => {
  const done = (status: GatewayStatus) => ended(status, "running");
  const { then } = asOther({ needsAuth: true }, done, true);
  expect(screen.getByRole("heading").textContent).toBe("Ready");
  expect(text(".sub")).toEqual(["It asks for your wake password next."]);
  expect(then).toBe("open");
  cleanup();
  // Loaded again, or loaded after the wake: the form, and it stays. The devbox is awake, so
  // signing in opens the editor and wakes nothing.
  const before = asOther({ needsAuth: true }, done, false);
  expect(screen.getByRole("heading").textContent).toBe("Devbox is awake");
  expect(text(".sub")).toEqual([
    "Enter your wake password to open it. This device will be remembered.",
  ]);
  expect(document.querySelector("form")).not.toBeNull();
  expect(screen.getByRole("button").textContent).toBe("Open");
  expect(before.then).toBe("none");
});

test("without the cookie, the form comes back when the devbox goes to sleep", () => {
  const { then } = asOther({ needsAuth: true }, (status) => ({
    ...status,
    phase: "stopping",
    vm: "running",
  }));
  expect(document.querySelector("form")).not.toBeNull();
  expect(screen.queryByRole("progressbar")).toBeNull();
  expect(then).toBe("none");
});

test("a page nobody may have been looking at asks before it wakes the devbox", () => {
  const asleep = (status: GatewayStatus) => ended(status, "stopped");
  const { then, onWake } = asOther({ askWake: true }, asleep);
  expect(screen.getByRole("heading").textContent).toBe("Devbox is asleep");
  expect(screen.queryByRole("progressbar")).toBeNull();
  expect(then).toBe("none");
  screen.getByText("Wake it").click();
  expect(onWake).toHaveBeenCalledOnce();
  cleanup();
  // Once a wake runs, it shows like any other.
  asOther({ askWake: true });
  expect(screen.getByRole("heading").textContent).toBe(
    "Waking: started from Rex or SSH at 04:53 EDT",
  );
  expect(screen.queryByText("Wake it")).toBeNull();
});

// An editor page open while the user puts the VM to sleep follows the sleep
// (going to sleep, then asleep, by whom and when, in this device's zone) and wakes the VM only
// when they click or press a key in it.
test("a page that asks follows a sleep to the end and says who put it to sleep, and when", () => {
  const saving = (status: GatewayStatus): GatewayStatus => ({
    ...ended(status, "running"),
    // the sleep before this one, which the footer must not name while this one goes on
    lastStop: {
      at: Date.UTC(2026, 11, 15, 19, 38),
      reason: "idle 5m",
      mode: "stateful",
      ms: 78000,
    },
    phase: "stopping",
    sleeping: {
      began: status.serverNow - 30000,
      by: "you",
      reason: "put to sleep by you",
      step: "saving",
      stepBegan: status.serverNow - 40000,
      expectMs: 90000,
    },
  });
  const { then } = asOther({ askWake: true }, saving, false);
  expect(screen.getByRole("heading").textContent).toBe("Going to sleep…");
  // The save cannot be stopped, and the page says so. It says how long the save
  // has left, as every other place does, and never when it is "back": it is asleep then.
  expect(text(".sub")[0]).toBe(
    "Saving its memory, then it sleeps (about 50s): this can't be stopped. Press Wake it, or any key, to wake it as soon as the save ends.",
  );
  expect(then).toBe("none");
  // While this sleep goes on, the footer is this sleep's, never the one before
  expect(text("footer")[0]).toMatch(
    /^Going to sleep since \d\d:\d\d [A-Z]+ \(put to sleep by you\)$/,
  );
  cleanup();
  const asleep = (status: GatewayStatus): GatewayStatus => ({
    ...ended(status, "stopped"),
    state: "asleep",
    lastStop: {
      at: Date.UTC(2026, 11, 16, 1, 35),
      by: "you",
      reason: "put to sleep by you",
      mode: "stateful",
      ms: 80000,
    },
  });
  const after = asOther({ askWake: true }, asleep, false);
  expect(screen.getByRole("heading").textContent).toBe("Devbox is asleep");
  expect(text(".sub")).toEqual([
    "It was put to sleep by you at 20:35 EST. Press Wake it, or any key, to wake it: opening this page never does.",
  ]);
  expect(after.then).toBe("none");
  screen.getByText("Wake it").click();
  expect(after.onWake).toHaveBeenCalledOnce();
});

// A click during the save is never left unanswered until the save ends, a minute and more: the
// gateway answers it in the status at once (`sleeping.wakesAfter`), and the page says so.
test("a click during the save is answered at once: waking as soon as the save ends", () => {
  const saving =
    (wakesAfter?: string) =>
    (status: GatewayStatus): GatewayStatus => ({
      ...ended(status, "running"),
      phase: "stopping",
      sleeping: {
        began: status.serverNow - 60000,
        reason: "idle 5m",
        step: "saving",
        stepBegan: status.serverNow - 40000,
        expectMs: 90000,
        ...(wakesAfter ? { wakesAfter } : {}),
      },
    });
  asOther({ askWake: true }, saving(), false);
  expect(text(".sub")[0]).toMatch(/^Saving its memory, then it sleeps \(about 50s\): /);
  cleanup();
  const clicked = asOther({ askWake: true }, saving("the boot screen's button"), false);
  expect(screen.getByRole("heading").textContent).toBe("Going to sleep…");
  expect(text(".sub")).toEqual(["Waking as soon as the save ends (about 50s)."]);
  expect(clicked.then).toBe("none");
});

// Before its memory is saved, a sleep is called off by a click or a key, and the page says so.
test("before the save, the page says that a click or a key keeps it awake", () => {
  const looking = (status: GatewayStatus): GatewayStatus => ({
    ...ended(status, "running"),
    phase: "stopping",
    sleeping: {
      began: status.serverNow - 5000,
      reason: "idle 5m",
      step: "looking",
      stepBegan: status.serverNow - 1000,
    },
  });
  asOther({ askWake: true }, looking, false);
  expect(text(".sub")).toEqual([
    "A last look at what runs, then its memory is saved. Press Wake it, or any key, to keep it awake.",
  ]);
});

test("a wake that waited for the last sleep to be saved says so, and its parts add up", () => {
  const { boot, status } = fixture("ready");
  const wake = status?.wake;
  const start = wake?.phases.start;
  if (!status || !wake || !start) throw new Error("the ready fixture has a wake that started");
  // The request came 6s before the restore could begin.
  render(
    <App
      boot={boot}
      status={{ ...status, wake: { ...wake, requestedAt: start.start - 6000 } }}
      now={start.start + 40000}
      next="/"
      onSkip={() => undefined}
      onRetry={() => undefined}
    />,
  );
  expect(text("li .lbl")[0]).toContain("Waiting to start");
  expect(text("li .t")[0]).toBe("6.0s");
  expect(text(".meta span")[1]).toBe("done: waiting to start 6.0s, memory restored 2.5s");
});

test("a step past its estimate says a few more seconds, never a count below zero", () => {
  const { boot, status } = fixture("waking");
  const wake = status?.wake;
  const id = wake?.current;
  const current = id ? wake.phases[id] : undefined;
  if (!status || !wake || !id || id === "maintenance" || !current)
    throw new Error("the waking fixture has an estimated step under way");
  render(
    <App
      boot={boot}
      status={status}
      now={current.start + wake.eta.phases[id] + 5000}
      next="/"
      onSkip={() => undefined}
      onRetry={() => undefined}
    />,
  );
  expect(text("li.active .t")[0]).toContain("a few more seconds");
});
