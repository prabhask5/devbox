// DevRex's part in the editor's pages, added to each by the gateway: a minute before devbox goes to
// sleep it says so on top, and any key or click calls that off; when devbox goes, the page makes
// room for the boot screen, which comes back here afterwards.
import { Line } from "./net/line.ts";
import type { Power } from "./types.ts";

const api = (document.currentScript as HTMLScriptElement | null)?.dataset.api ?? "";
const url = (path: string): string => `${api}/api/v1/${path}`;

let card: HTMLElement | undefined;
let ticks: ReturnType<typeof setInterval> | undefined;

const css = `
:host{all:initial;position:fixed;z-index:2147483647;top:14px;left:50%;transform:translateX(-50%);
font:500 13px/1.4 Inter,system-ui,sans-serif}
div{display:flex;align-items:center;gap:14px;padding:10px 10px 10px 16px;border-radius:18px;
background:#f3d08a;color:#14182c;box-shadow:0 14px 40px #0007;animation:c .42s cubic-bezier(.2,1.3,.4,1)}
b{display:block;font-weight:650}
span{opacity:.75;font-size:12px}
button{all:unset;cursor:pointer;background:#14182c;color:#f1f2fb;border-radius:999px;padding:8px 14px;
font-weight:650;white-space:nowrap}
button:focus-visible{outline:2px solid #14182c;outline-offset:2px}
@keyframes c{from{transform:translateY(-24px) scale(.96);opacity:0}}
@media (prefers-reduced-motion:reduce){div{animation:none}}`;

const stay = (): void => {
  if (card === undefined) return;
  hide();
  void fetch(url("power/stay"), { method: "POST", credentials: "include" }).catch(() => undefined);
};

function hide(): void {
  clearInterval(ticks);
  card?.remove();
  card = undefined;
}

function warn(at: number): void {
  if (card !== undefined) return;
  card = document.createElement("devrex-warning");
  const root = card.attachShadow({ mode: "open" });
  const style = document.createElement("style");
  style.textContent = css;
  const box = document.createElement("div");
  box.setAttribute("role", "status");
  const text = document.createElement("p");
  text.style.margin = "0";
  const title = document.createElement("b");
  const about = document.createElement("span");
  about.textContent = "Nothing is running. Any key or click keeps it awake.";
  const keep = document.createElement("button");
  keep.textContent = "Keep it awake";
  text.append(title, about);
  box.append(text, keep);
  root.append(style, box);
  const draw = (): void => {
    const left = Math.max(0, Math.round((at - Date.now()) / 1000));
    title.textContent =
      left > 0 ? `devbox goes to sleep in ${String(left)} s` : "devbox goes to sleep now";
  };
  draw();
  ticks = setInterval(draw, 1000);
  document.documentElement.append(card);
}

function hear(p: Power): void {
  if (p.state !== "awake" && p.state !== "unknown") {
    // What stands at this address while devbox is away is the boot screen.
    location.reload();
    return;
  }
  if (p.sleeps === undefined) hide();
  else warn(p.sleeps);
}

const read = (): void => {
  fetch(url("power"), { credentials: "include" })
    .then((r) => r.json())
    .then((p: Power) => {
      hear(p);
    })
    .catch(() => undefined);
};

if (api !== "") {
  addEventListener("keydown", stay, true);
  addEventListener("pointerdown", stay, true);
  new Line({
    url: (after) => `${url("live").replace(/^http/, "ws")}?after=${String(after)}`,
    on: (e) => {
      if (e.k === "power") hear(e.v as Power);
    },
    again: read,
    state: () => undefined,
    removed: () => {
      location.reload();
    },
  }).start();
  read();
}
