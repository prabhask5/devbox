import type { AgentKind } from "./types.ts";

export const AGENT: Record<AgentKind, string> = {
  cc: "Claude Code",
  cx: "Codex",
  oc: "opencode",
  tm: "Terminal",
};

const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;

/** How long something took or runs: "12 min", "1 h 36 min". */
export function span(ms: number): string {
  if (ms < MINUTE) return `${String(Math.max(0, Math.round(ms / 1000)))} s`;
  const min = Math.floor(ms / MINUTE);
  return min < 60
    ? `${String(min)} min`
    : `${String(Math.floor(min / 60))} h${min % 60 === 0 ? "" : ` ${String(min % 60)} min`}`;
}

/** How long, in the one largest unit: "2 min", "1 h", "3 days". */
export function short(ms: number): string {
  if (ms < MINUTE) return "now";
  if (ms < HOUR) return `${String(Math.floor(ms / MINUTE))} min`;
  if (ms < DAY) return `${String(Math.floor(ms / HOUR))} h`;
  const days = Math.floor(ms / DAY);
  return days === 1 ? "1 day" : `${String(days)} days`;
}

const midnight = (t: number): number => new Date(t).setHours(0, 0, 0, 0);

/** Words to look for, as a computer types them: an iPhone makes quotation marks curly. */
export const plain = (words: string): string =>
  words
    .trim()
    .replace(/[\u201c\u201d\u201e]/g, '"')
    .replace(/[\u2018\u2019]/g, "'");

/** The day something happened, seen from `now`: "Today", "Yesterday", "Tuesday", "20 Dec". */
export function day(t: number, now: number): string {
  const days = Math.round((midnight(now) - midnight(t)) / DAY);
  if (days <= 0) return "Today";
  if (days === 1) return "Yesterday";
  if (days < 7) return new Date(t).toLocaleDateString("en-GB", { weekday: "long" });
  return new Date(t).toLocaleDateString("en-GB", { day: "numeric", month: "short" });
}

/** How long ago, as a list says it: "2 min", "1 h", "yesterday", "Tuesday", "20 Dec". */
export function ago(ms: number, t: number): string {
  if (ms < MINUTE) return "now";
  const d = day(t, t + ms);
  if (d === "Today") return short(ms);
  return d === "Yesterday" ? "yesterday" : d;
}

/** The same in a sentence: "2 min ago", "just now", "yesterday", "on Tuesday". */
export function when(ms: number, t: number): string {
  const s = ago(ms, t);
  if (s === "now") return "just now";
  if (/ (min|h)$/.test(s)) return `${s} ago`;
  return s === "yesterday" ? s : `on ${s}`;
}

/** The time of day: "14:06". */
export const clock = (t: number): string =>
  new Date(t).toLocaleTimeString("en-GB", { hour: "2-digit", minute: "2-digit" });

const GIB = 1024 ** 3;
const MIB = 1024 ** 2;
export const gib = (bytes: number): string => (bytes / GIB).toFixed(1);
/** A size as devbox's memory list says it: "1.1 GiB", "740 MiB". */
export const size = (bytes: number): string =>
  bytes >= GIB ? `${gib(bytes)} GiB` : `${String(Math.round(bytes / MIB / 10) * 10)} MiB`;
export const wholeGib = (bytes: number): string => `${String(Math.round(bytes / GIB))} GiB`;

export const tokens = (n: number): string =>
  n >= 1000 ? `${String(Math.round(n / 1000))}k` : String(n);

const FEW = ["no", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine"];
export const few = (n: number): string => FEW[n] ?? String(n);
export const plural = (n: number, one: string, many = `${one}s`): string => (n === 1 ? one : many);
