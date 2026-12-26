import type { Shot } from "../types.ts";

// Pictures of an invented reading app, drawn here, for what an agent's pictures look like.

const DAY = { bg: "#f4efe4", ink: "#26231d", line: "#e0d8c8", main: "#c9643a", soft: "#dcb8a0" };
const NIGHT = { bg: "#1c1a24", ink: "#efe9dc", line: "#36323f", main: "#e9a96a", soft: "#5a4a48" };

const NAMES = ["Today", "Saved", "Library", "Empty"] as const;
const TITLES = ["Good morning", "Saved", "Library", "Nothing yet"];

function picture(kind: number, phone: boolean, night: boolean, old = false): string {
  const c = night ? NIGHT : DAY;
  const w = phone ? 200 : 600;
  const h = 400;
  const pad = phone ? 18 : 42;
  const inner = w - 2 * pad;
  const title = phone ? 24 : 40;
  const bar = phone ? 9 : 15;
  let y = pad;
  const parts: string[] = [];
  const box = (
    x: number,
    wide: number,
    high: number,
    fill: string,
    round: number,
    opacity = 1,
  ): void => {
    parts.push(
      `<rect x="${String(x)}" y="${y.toFixed(1)}" width="${wide.toFixed(1)}" height="${high.toFixed(1)}" rx="${String(round)}" fill="${fill}" opacity="${String(opacity)}"/>`,
    );
  };
  y += title * 0.8;
  parts.push(
    `<text x="${String(pad)}" y="${String(y)}" font-family="Georgia,serif" font-weight="700" font-size="${String(title)}" fill="${c.ink}">${TITLES[kind] ?? ""}</text>`,
  );
  const gap = old ? (phone ? 5 : 11) : phone ? 9 : 24;
  y += phone ? 16 : 26;
  const line = (part: number): void => {
    box(pad, inner * part, bar, c.line, bar / 2);
    y += bar + gap;
  };
  const button = (at: number, opacity = 1): void => {
    y = at;
    const high = phone ? 30 : 50;
    box(pad, inner, high, c.main, high / 2, opacity);
  };
  const low = h - pad - (phone ? 30 : 50);
  if (kind === 0) {
    line(0.62);
    box(pad, inner, phone ? 88 : 130, c.soft, 14);
    y += (phone ? 88 : 130) + gap;
    line(1);
    line(0.8);
    button(low);
  } else if (kind === 1) {
    for (const p of old ? [1, 0.9, 0.7, 1] : [1, 0.9, 0.7, 1, 0.84, 0.6]) line(p);
    button(old ? y + 2 : low, old ? 1 : 0.35);
  } else if (kind === 2) {
    const n = 3;
    const g = phone ? 8 : 24;
    const each = (inner - g * (n - 1)) / n;
    const high = (h - pad - y - g) / 2;
    for (let r = 0; r < 2; r++) {
      for (let i = 0; i < n; i++) box(pad + i * (each + g), each, high, c.soft, 14);
      y += high + g;
    }
  } else {
    line(0.7);
    line(0.46);
    button(low);
  }
  return `data:image/svg+xml,${encodeURIComponent(
    `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${String(w)} ${String(h)}" width="${String(w * 2)}" height="${String(h * 2)}"><rect width="100%" height="100%" fill="${c.bg}"/>${parts.join("")}</svg>`,
  )}`;
}

export const shots = (): Shot[] =>
  [false, true].flatMap((night) =>
    // In the order the page shows them: the computer's three, the phones, and the empty one.
    (
      [
        [0, false],
        [1, false],
        [2, false],
        [0, true],
        [1, true],
        [2, true],
        [3, true],
        [3, false],
      ] as const
    ).map(([kind, phone]) => ({
      id: `${NAMES[kind].toLowerCase()}-${phone ? "phone" : "computer"}-${night ? "night" : "day"}`,
      name: NAMES[kind],
      src: picture(kind, phone, night),
      phone,
      night,
      engine: "WebKit",
      ...(kind === 1 ? { before: picture(1, phone, night, true) } : {}),
      notes:
        kind === 1 && !phone && !night
          ? [
              {
                id: "s1",
                x: 0.7,
                y: 0.58,
                text: "The rows are too close to the button.",
                sent: false,
              },
            ]
          : [],
    })),
  );

/** The first few, as they stand in a chat. */
export const strip = (): Shot[] => {
  const all = shots();
  const at = (id: string): Shot[] => all.filter((s) => s.id === id);
  return [
    ...at("today-computer-day"),
    ...at("today-computer-night"),
    ...at("library-computer-day"),
    ...at("empty-computer-night"),
  ];
};
/** A pasted picture, as an attachment. */
export const pasted = (n: number): string => picture(n === 0 ? 0 : 2, false, n === 1);
