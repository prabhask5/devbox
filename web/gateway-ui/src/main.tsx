import { render } from "preact";
import type { GatewayStatus } from "./status.ts";
import { App, followup, shownWake } from "./App.tsx";
import type { Boot } from "./App.tsx";
import "./styles.css";

const boot = JSON.parse(document.getElementById("devbox-boot")?.textContent ?? "{}") as Boot;
const root = document.getElementById("app");
const next = boot.next ?? location.pathname + location.search + location.hash;
document.title = "Code · devbox";

let status: GatewayStatus | undefined;
let clockOffset = 0; // the gateway's clock minus this device's
let leaving = false;
// A wake this page saw under way: one without the cookie, or one that asks, follows only that.
let followed = false;
// This page asked for a wake: a sleep called off by it (before its save) opens the editor.
let asked = false;

function reloadIn(ms: number) {
  if (leaving) return;
  leaving = true;
  setTimeout(() => {
    // The page an editor goes to when a sleep begins returns to where it was.
    if (location.pathname.startsWith("/__devbox/")) location.replace(boot.next ?? "/");
    else location.reload();
  }, ms);
}

function skip() {
  void fetch("/__devbox/skip", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: "{}",
  }).then(() => {
    location.reload();
  });
}

// Asks for a wake: the Wake it and Try again buttons. A reload would not do for Try again, since
// the gateway takes a reload no person made (no Sec-Fetch-User, as WebKit sends none) for the
// browser's own and does not wake for it.
function wake() {
  // Awake already (the sleep was called off): open it.
  if (status?.state === "awake" && status.phase === "idle") {
    reloadIn(0);
    return;
  }
  asked = true;
  void fetch("/__devbox/wake", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: "{}",
  });
}

function draw() {
  if (!root) return;
  const live = shownWake(boot, status, followed);
  if (live && !live.done) followed = true;
  render(
    <App
      boot={boot}
      status={status}
      now={Date.now() + clockOffset}
      next={next}
      onSkip={skip}
      onWake={wake}
      followed={followed}
      onRetry={wake}
    />,
    root,
  );
  if (asked && status?.state === "awake" && status.phase === "idle") reloadIn(0);
  const then = followup(boot, status, followed);
  if (then === "open") reloadIn(350);
  if (then === "reconnect") reloadIn(3000);
}

function connect() {
  const events = new EventSource("/__devbox/events");
  events.onmessage = (event: MessageEvent<string>) => {
    status = JSON.parse(event.data) as GatewayStatus;
    clockOffset = status.serverNow - Date.now();
    draw();
  };
  events.onerror = () => {
    events.close();
    setTimeout(connect, 2000);
  };
}

// On a page that asks, a key wakes the devbox as the button does: someone is at it.
if (boot.askWake) {
  document.addEventListener("keydown", (event) => {
    if (event.metaKey || event.ctrlKey || event.altKey || event.key === "Tab") return;
    if (!shownWake(boot, status, followed)) wake();
  });
}

draw();
// A page without the cookie follows too: a wake started anywhere shows on it, live.
if (!boot.unconfigured) {
  connect();
  setInterval(draw, 250);
}
