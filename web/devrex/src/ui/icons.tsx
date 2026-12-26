import type { JSX } from "preact";
import type { AgentKind } from "../types.ts";

const line = (d: string, width = 1.7): JSX.Element => (
  <svg
    viewBox="0 0 20 20"
    fill="none"
    stroke="currentColor"
    stroke-width={width}
    stroke-linecap="round"
    stroke-linejoin="round"
    aria-hidden="true"
  >
    <path d={d} />
  </svg>
);

const two = (d: string, dot: string, width: number): JSX.Element => (
  <svg
    viewBox="0 0 20 20"
    fill="none"
    stroke="currentColor"
    stroke-width="1.7"
    stroke-linecap="round"
    stroke-linejoin="round"
    aria-hidden="true"
  >
    <path d={d} />
    <path d={dot} stroke-width={width} />
  </svg>
);

export const ICON = {
  home: line("M3.5 8.8L10 3.5l6.5 5.3V16a1 1 0 0 1-1 1h-11a1 1 0 0 1-1-1zM8 17v-4.5h4V17"),
  sessions: line(
    "M5.5 3.8h9a3 3 0 0 1 3 3v6.4a3 3 0 0 1-3 3h-9a3 3 0 0 1-3-3V6.8a3 3 0 0 1 3-3zM6 8l2.4 2L6 12M10.8 12.3H14",
  ),
  history: line("M3.2 10a6.8 6.8 0 1 0 2-4.8L3.2 7M3.2 3.4V7h3.6M10 6.4V10l2.6 1.7"),
  settings: line(
    "M3 6h7M14.5 6H17M3 14h2.5M10 14h7M14.4 6a2.2 2.2 0 1 1-4.400 0 2.200 2.200 0 0 1 4.400 0zM10 14a2.200 2.200 0 1 1-4.400 0 2.200 2.200 0 0 1 4.400 0z",
  ),
  search: line("M14.5 9a5.500 5.500 0 1 1-11 0 5.500 5.500 0 0 1 11 0zM13.200 13.200L17 17"),
  plus: line("M10 4v12M4 10h12", 2),
  tick: line("M4.5 10.5l3.8 3.8 7.2-8.3", 2.4),
  up: line("M10 16V4.500M5 9.200l5-4.900 5 4.900", 2.1),
  stop: (
    <svg viewBox="0 0 20 20" aria-hidden="true">
      <rect x="5.5" y="5.5" width="9" height="9" rx="2" fill="currentColor" />
    </svg>
  ),
  back: line("M12.5 4L6.5 10l6 6", 2.1),
  forward: line("M8 5l5 5-5 5", 1.9),
  offline: (
    <svg
      viewBox="0 0 20 20"
      fill="none"
      stroke="currentColor"
      stroke-width="1.7"
      stroke-linecap="round"
      stroke-linejoin="round"
      aria-hidden="true"
    >
      <path d="M3 3l14 14M5 9a8 8 0 0 1 3-1.8M2.5 6.5A12 12 0 0 1 6 4.4M15 9a8 8 0 0 0-2-1.4M17.5 6.5A12 12 0 0 0 9 3.6M7.500 12a4 4 0 0 1 3-1" />
      <path d="M10 15.5h.01" stroke-width="2.6" />
    </svg>
  ),
  warn: line("M10 3.2l7.3 12.9H2.7zM10 8.2v3.6M10 14h.01"),
  clock: line("M17 10a7 7 0 1 1-14 0 7 7 0 0 1 14 0zM10 6v4.2l2.7 1.6"),
  doc: line(
    "M5 3h6.500L15.500 7v9a1.300 1.300 0 0 1-1.300 1.300H5A1.300 1.300 0 0 1 3.700 16V4.300A1.300 1.300 0 0 1 5 3zM6.800 9.500h5.600M6.800 12.800h3.800",
  ),
  all: line(
    "M4.600 3h2.600a1.600 1.600 0 0 1 1.600 1.600v2.600a1.600 1.600 0 0 1-1.600 1.600H4.600A1.600 1.600 0 0 1 3 7.200V4.600A1.600 1.600 0 0 1 4.600 3zM12.800 3h2.600A1.600 1.600 0 0 1 17 4.600v2.600a1.600 1.600 0 0 1-1.600 1.600h-2.600a1.600 1.600 0 0 1-1.600-1.600V4.600A1.600 1.600 0 0 1 12.800 3zM4.600 11.200h2.600a1.600 1.600 0 0 1 1.600 1.600v2.600A1.600 1.600 0 0 1 7.200 17H4.600A1.600 1.600 0 0 1 3 15.400v-2.600a1.600 1.600 0 0 1 1.600-1.600zM12.800 11.200h2.600a1.600 1.600 0 0 1 1.600 1.600v2.600a1.600 1.600 0 0 1-1.600 1.600h-2.600a1.600 1.600 0 0 1-1.600-1.600v-2.600a1.600 1.600 0 0 1 1.600-1.600z",
  ),
  raw: line("M6.500 5.500L2.500 10l4 4.500M13.500 5.500l4 4.500-4 4.500", 1.9),
  /** Three dots, for what else can be done. */
  more: (
    <svg viewBox="0 0 20 20" fill="currentColor" aria-hidden="true">
      <circle cx="4.5" cy="10" r="1.6" />
      <circle cx="10" cy="10" r="1.6" />
      <circle cx="15.5" cy="10" r="1.6" />
    </svg>
  ),
  pin: line("M7 3h6l-.7 5.200 2.700 3H5l2.700-3zM10 11.200V17"),
  comment: line(
    "M4 4h12a1.300 1.300 0 0 1 1.300 1.300v7.400A1.300 1.300 0 0 1 16 14H9l-4 3v-3H4a1.300 1.300 0 0 1-1.300-1.300V5.300A1.300 1.300 0 0 1 4 4z",
  ),
  bin: line("M3.500 5.500h13M8 5.500V3.500h4v2M5.200 5.500l.7 11h8.200l.7-11"),
  download: line("M10 3.500v9M6.200 9l3.800 3.800L13.800 9M4 16.500h12"),
  copy: line(
    "M9 7h5.500a2 2 0 0 1 2 2v5.500a2 2 0 0 1-2 2H9a2 2 0 0 1-2-2V9a2 2 0 0 1 2-2zM13 7V5a1.500 1.500 0 0 0-1.500-1.500H5A1.500 1.500 0 0 0 3.500 5v6.500A1.500 1.500 0 0 0 5 13h2",
  ),
  moon: line("M16 11.800A6.800 6.800 0 1 1 8.200 4a5.400 5.400 0 0 0 7.800 7.800z"),
  power: line("M10 3v6.500M6 5.700a6 6 0 1 0 8 0", 2),
  plan: two("M6 4.5h8.5M6 10h8.5M6 15.5h5", "M3 4.5h.01M3 10h.01M3 15.5h.01", 2.6),
  model: line("M10 2.8l1.9 5.3 5.3 1.9-5.3 1.9L10 17.2l-1.9-5.3L2.800 10l5.3-1.900z"),
  image: line(
    "M5.8 4h8.4a3 3 0 0 1 3 3v6a3 3 0 0 1 -3 3h-8.4a3 3 0 0 1 -3 -3v-6a3 3 0 0 1 3 -3zM4 14l3.600-3.600 2.600 2.400 2.600-3 3.600 3.800M7 7.600h.01",
  ),
  file: line("M5 2.800h6l4 4V17.200H5zM11 2.800v4h4"),
  command: line("M12.500 3.500l-5 13", 2),
  cloud: line(
    "M6 15.500a3.700 3.700 0 0 1-.4-7.400 5 5 0 0 1 9.600 1.200 3.200 3.200 0 0 1-.7 6.200z",
  ),
  mac: line(
    "M5.3 4h9.4a1.8 1.8 0 0 1 1.8 1.8v5.4a1.8 1.8 0 0 1 -1.8 1.8h-9.4a1.8 1.8 0 0 1 -1.8 -1.8v-5.4a1.8 1.8 0 0 1 1.8 -1.8zM1.800 16h16.400",
  ),
  subs: line(
    "M7.8 4.8a2.2 2.2 0 1 0 4.4 0 2.2 2.2 0 1 0 -4.4 0zM2.6 15a2.2 2.2 0 1 0 4.4 0 2.2 2.2 0 1 0 -4.4 0zM13 15a2.2 2.2 0 1 0 4.4 0 2.2 2.2 0 1 0 -4.4 0zM10 7v3M4.800 12.800c0-3 10.400-3 10.400 0",
  ),
  branch: line(
    "M4 4.5a2 2 0 1 0 4 0 2 2 0 1 0 -4 0zM4 15.5a2 2 0 1 0 4 0 2 2 0 1 0 -4 0zM12 6.5a2 2 0 1 0 4 0 2 2 0 1 0 -4 0zM6 6.500v7M14 8.500c0 3-4 3-7 4.500",
  ),
  bolt: line("M11 2.800L4.500 11.500H10l-1 5.700 6.500-8.700H10z"),
  plug: line("M7 3v4M13 3v4M5 7h10v2.500a5 5 0 0 1-10 0zM10 14.500V17.500"),
  key: line(
    "M3.3 13a3.2 3.2 0 1 0 6.4 0 3.2 3.2 0 1 0 -6.4 0zM8.900 10.700L16 3.600M13 6.600l2.400 2.400",
  ),
  link: line(
    "M10 3.200a6.800 6.800 0 1 0 0 13.600 6.800 6.800 0 0 0 0-13.600zM3.200 10h13.600M10 3.200c2.400 2.200 3 4.500 3 6.800s-.6 4.600-3 6.800c-2.400-2.200-3-4.500-3-6.800s.6-4.600 3-6.800z",
  ),
  lock: line("M5.500 9h9v7h-9zM7.500 9V6.500a2.500 2.500 0 0 1 5 0V9", 2),
  merge: line(
    "M3.5 4.8a2 2 0 1 0 4 0 2 2 0 1 0 -4 0zM3.5 15.2a2 2 0 1 0 4 0 2 2 0 1 0 -4 0zM12.5 11a2 2 0 1 0 4 0 2 2 0 1 0 -4 0zM5.500 6.800v6.400M5.500 6.800c.4 3 3 4.200 7 4.200",
  ),
  runs: line(
    "M3 5h5M3 10h9M3 15h5M10.2 5a1.8 1.8 0 1 0 3.6 0 1.8 1.8 0 1 0 -3.6 0zM13.7 10a1.8 1.8 0 1 0 3.6 0 1.8 1.8 0 1 0 -3.6 0zM10.2 15a1.8 1.8 0 1 0 3.6 0 1.8 1.8 0 1 0 -3.6 0z",
  ),
  bot: line(
    "M4 8.500h12V15a1.500 1.500 0 0 1-1.500 1.500h-9A1.500 1.500 0 0 1 4 15zM10 8.500V5M7.500 12h.01M12.500 12h.01",
    2,
  ),
  standards: line("M5 17V3.500h9l-2 3 2 3H5"),
  pull: line(
    "M3.5 5a2 2 0 1 0 4 0 2 2 0 1 0 -4 0zM3.5 15a2 2 0 1 0 4 0 2 2 0 1 0 -4 0zM12.5 15a2 2 0 1 0 4 0 2 2 0 1 0 -4 0zM5.5 7v6M14.5 13V8.5A3.5 3.5 0 0 0 11 5H9.5M11.3 3L9.3 5l2 2",
  ),
  cross: line("M5.5 5.5l9 9M14.5 5.5l-9 9", 2.1),
} as const;

const GLYPH: Record<AgentKind | "warn", JSX.Element> = {
  cc: line(
    "M4.500 13.500a5.500 5.500 0 0 1 11 0M2.500 16.500h15M10 3v2.200M3.900 6l1.500 1.500M16.100 6l-1.500 1.500",
    1.9,
  ),
  cx: line(
    "M7.500 3.500C5 3.500 6 8.500 3.500 10 6 11.500 5 16.500 7.500 16.500M12.500 3.500c2.500 0 1.500 5 4 6.500-2.500 1.500-1.500 6.500-4 6.500",
    1.9,
  ),
  oc: line("M8 4H4.500v12H8M12 4h3.500v12H12", 1.9),
  tm: line("M4 5.500L8.500 10 4 14.500M11 15h5", 1.9),
  warn: line(
    "M4.500 4h11A1.500 1.500 0 0 1 17 5.500V7a1.500 1.500 0 0 1-1.500 1.500h-11A1.500 1.500 0 0 1 3 7V5.500A1.500 1.500 0 0 1 4.500 4zM4.500 11.500h11A1.500 1.500 0 0 1 17 13v1.500a1.500 1.500 0 0 1-1.500 1.500h-11A1.500 1.500 0 0 1 3 14.500V13a1.500 1.500 0 0 1 1.500-1.500zM6 6.250h.01M6 13.750h.01",
  ),
};

export const Avatar = ({
  kind,
  small,
  glyph = kind,
}: {
  kind: AgentKind;
  small?: boolean;
  /** Another sign in the same tile. */
  glyph?: AgentKind | "warn";
}): JSX.Element => <span class={`av ${kind} ${small === true ? "s" : ""}`}>{GLYPH[glyph]}</span>;

/** DevRex's head, cut from one shape. */
export const Mark = ({
  body = "#14182e",
  eyes = "#8fe8cf",
}: {
  body?: string;
  eyes?: string;
}): JSX.Element => (
  <svg viewBox="112 8 216 172" aria-hidden="true">
    <path d="M150 72L118 60l26-10zM168 48L146 18l36 12zM204 36L200 6l28 24z" fill={body} />
    <path
      d="M146 124C132 82 156 44 206 38c40-4 70 8 92 32 16 17 24 32 22 46l-6 8-11 17-12-15-12 16-12-15-12 15-12-14-12 13-13-12z"
      fill={body}
    />
    <path d="M160 134h34l10 14 100 2c-6 18-34 28-70 26-40-2-68-16-74-42z" fill={body} />
    <path d="M232 78l54 18-6 15-42-3z" fill={eyes} />
    <circle cx="180" cy="116" r="9" fill={eyes} />
  </svg>
);

export const Tick = (): JSX.Element => <span class="ck">{ICON.tick}</span>;
export const Dot = ({ state }: { state: string }): JSX.Element => <i class={`d ${state}`} />;
