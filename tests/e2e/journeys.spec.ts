// The demo's journeys (web/devrex/src/demo/journeys.tsx) are how a person looks at all of DevRex. So each is played here
// to its end, and all of them together have to show every sentence the app can say, every scene of the mascot and every
// movement: what is added to the app and to no journey fails the last test.
import { readFileSync, readdirSync } from "node:fs";
import { basename, join } from "node:path";
import { expect, test } from "@playwright/test";
import type { BrowserContextOptions, Page } from "@playwright/test";
import ts from "typescript";
import { DEV } from "./stack.ts";
import { aside, faults, underDot } from "./player.ts";
import type { Player } from "./player.ts";

const SRC = join(import.meta.dirname, "../../web/devrex/src");
const read = (at: string): string => readFileSync(join(SRC, at), "utf8");
const under = (at: string): string[] =>
  readdirSync(at, { withFileTypes: true }).flatMap((f) =>
    f.isDirectory() ? under(join(at, f.name)) : [join(at, f.name)],
  );
const all = (from: string, what: RegExp): string[] =>
  [...from.matchAll(what)].map((m) => m[1] ?? "");

const SOURCES = under(SRC).filter((f) => !f.includes("/demo/"));
const MOVES = SOURCES.filter((f) => f.endsWith(".css")).flatMap((f) =>
  all(readFileSync(f, "utf8"), /@keyframes ([\w-]+)/g),
);
const SCENES = all(read("mech/scenes.ts"), /^ {2}([a-z]\w*): \{$/gm);

/** What no journey can show, each with the reason. */
const EDITOR = "the editor's own address, which the demo is not at (editor.spec.ts)";
const NOT_SHOWN: Record<string, string> = {
  "Opening the editor": EDITOR,
  "The editor did not open. It may still be starting.": EDITOR,
  "The editor did not open.": EDITOR,
  "The editor is not open": EDITOR,
  "This browser does not let a page copy": "the browser's own refusal",
};

/** What only one of the two layouts has. */
const COMPUTER = [
  "Who should make these changes?",
  "Plans and artifacts, kept on devbox.",
  "Plans and artifacts, kept on devbox and backed up to your private repo.",
  "Saved as you type",
  "All systems holding",
  "devbox is awake, and full.",
  "devbox is awake, with room for",
  "GiB of memory,",
  "Pair your iPhone",
  "Point its camera at this code.",
  "Ended sessions. Search them, or pick one up where it stopped.",
  "Asked its agent to take them again",
  "Drag to compare with before.",
  "all on GitHub",
  "not on GitHub yet",
  "The width of the artifact",
  "Its agent keeps no list for this.",
  "See the changes",
  "Its memory is saved. Everything goes on where it was.",
  "It went to sleep",
  "New agent session",
  "Search or jump to",
  "Nothing is running. Any key, click or tap keeps it awake.",
];
const PHONE = [
  "Who should do it?",
  "Copied as markdown",
  "Your artifacts live on it.",
  "Let it knock",
  "DevRex sends a notification when an agent needs you, and when devbox sleeps or wakes.",
  "devbox is asleep. It powers up first",
  "How long it thinks before it acts.",
  "As it stood",
  "Nothing is running. Tap anywhere to keep it.",
];
/** The movements of the computer's cards, and of its warning. */
const COMPUTER_MOVES = ["actv", "zin"];

/** Every sentence and longer label in the app's source; of one that is put together, its parts. */
function sentences(): string[] {
  const out = new Set<string>();
  for (const f of SOURCES.filter((x) => /\/(pages|ui)\/.*\.tsx?$|\/(App\.tsx|text\.ts)$/.test(x))) {
    const see = (n: ts.Node): void => {
      // Nothing of these is shown.
      if (
        ts.isCallExpression(n) &&
        /^console\.|\b(closest|querySelector(All)?|matchMedia)$/.test(n.expression.getText())
      )
        return;
      if (ts.isImportDeclaration(n) || ts.isLiteralTypeNode(n)) return;
      if (ts.isJsxAttribute(n) && /^(class|style|d|viewBox|src|href)$/.test(n.name.getText()))
        return;
      let words = "";
      if (ts.isJsxText(n))
        words = n.text
          .split("\n")
          .map((l) => l.trim())
          .join(" ");
      else if (
        ts.isStringLiteralLike(n) ||
        ts.isTemplateHead(n) ||
        ts.isTemplateMiddleOrTemplateTail(n)
      )
        words = n.text;
      words = words.trim();
      // Three words or more, and not the names of classes, a selector or a drawing.
      if (
        /[a-z]{3}/.test(words) &&
        /^[\s"“”.,:()]*[A-Za-z][^<>{}=/]*\s\S+\s\S/.test(words) &&
        !/^[a-z]+\(|\*$/.test(words) &&
        !/^[a-z0-9-]+( [a-z0-9-]+)*$/.test(words)
      )
        out.add(words);
      ts.forEachChild(n, see);
    };
    see(
      ts.createSourceFile(
        basename(f),
        readFileSync(f, "utf8"),
        ts.ScriptTarget.Latest,
        true,
        ts.ScriptKind.TSX,
      ),
    );
  }
  return [...out].filter((s) => !(s in NOT_SHOWN));
}
const SAYS = sentences();

type What = "says" | "moves" | "scenes";
const seen: Record<What, Set<string>> = {
  says: new Set(),
  moves: new Set(),
  scenes: new Set(),
};
/** Writes down what shows, for as long as the page is open. */
async function watch(page: Page): Promise<void> {
  await page.exposeFunction("saw", (what: What, them: string[]) => {
    for (const x of them) seen[what].add(x);
  });
  await page.addInitScript((says) => {
    sessionStorage.setItem("devrex-opened", "1"); // the first journey has the opening
    let left = says;
    const had = new Set<string>();
    const saw = (what: string, them: string[]): void => {
      const now = them.filter((x) => !had.has(what + x));
      for (const x of now) had.add(what + x);
      if (now.length > 0)
        (window as unknown as { saw: (a: string, b: string[]) => void }).saw(what, now);
    };
    const look = (): void => {
      const app = document.getElementById("app");
      if (app === null) return;
      const named = [...app.querySelectorAll("[aria-label], [placeholder], [title]")].flatMap((e) =>
        ["aria-label", "placeholder", "title"].map((n) => e.getAttribute(n) ?? ""),
      );
      for (const e of app.querySelectorAll("textarea")) named.push(e.value);
      const words = [app.textContent.replace(/\s+/g, " "), ...named].join("\n");
      const got = left.filter((x) => words.includes(x));
      left = left.filter((x) => !got.includes(x));
      saw("says", got);
      saw(
        "scenes",
        [...app.querySelectorAll<HTMLElement>("[data-scene]")].map((e) => e.dataset.scene ?? ""),
      );
      saw(
        "moves",
        document
          .getAnimations()
          .flatMap((a) => (a instanceof CSSAnimation ? [a.animationName] : [])),
      );
    };
    // Whatever is on the page, however shortly: a busy machine may not get to a clock in time.
    const time = performance.now.bind(performance);
    let last = 0;
    new MutationObserver(() => {
      if (time() - last < 30) return;
      look();
      last = time();
    }).observe(document, {
      subtree: true,
      childList: true,
      characterData: true,
      attributeFilter: ["class", "aria-label"],
    });
    window.setInterval(look, 40);
    look();
  }, SAYS);
}

/** Plays one journey to its end, six times as fast as it is meant, and says what was wrong. */
async function plays(page: Page, i: number, name: string): Promise<string[]> {
  const wrong = new Set<string>();
  page.on("pageerror", (e) => wrong.add(`“${name}”: ${String(e)}`));
  page.on("console", (m) => {
    // One journey has a page that breaks: that it says where is right.
    if (
      m.type() === "error" &&
      !(name === "When something is wrong" && m.text().includes("is not a function"))
    )
      wrong.add(`“${name}”: ${m.text()}`);
  });
  await watch(page);
  await page.goto(`${DEV}/demo`);
  await page.waitForFunction(() => "journeys" in window);
  await page.evaluate((n) => {
    const w = window as unknown as Player;
    w.journeysPace(6);
    w.journeys.start(n);
  }, i);
  const there = new Map<string, number>();
  const off = new Map<string, number>();
  for (;;) {
    // What only comes by, a page that is pushed in, is not under it.
    const covered = await page.evaluate(underDot);
    for (const c of there.keys()) if (!covered.includes(c)) there.delete(c);
    for (const c of covered) there.set(c, (there.get(c) ?? 0) + 1);
    // What moves to its place is not there yet.
    const beside = [...(await page.evaluate(aside)), ...(await page.evaluate(faults))];
    for (const c of off.keys()) if (!beside.includes(c)) off.delete(c);
    for (const c of beside) off.set(c, (off.get(c) ?? 0) + 1);
    const is = await page.evaluate((n) => {
      const { playing, missed } = (window as unknown as Player).journeys;
      const says = document.querySelector(".demo-bar p span");
      return {
        over: playing?.journey !== n,
        step: playing?.step ?? 0,
        missed: [...missed],
        wide: document.documentElement.scrollWidth - innerWidth,
        away: document.querySelector("#app .main")?.getBoundingClientRect().top ?? 0,
        lines: says === null ? 0 : says.getBoundingClientRect().height / 17,
      };
    }, i);
    const where = `“${name}”, step ${String(is.step + 1)}`;
    for (const m of is.missed) wrong.add(m);
    if (is.over) return [...wrong];
    for (const [c, times] of there) if (times > 3) wrong.add(`${where}: under the dot: ${c}`);
    for (const [c, times] of off) if (times > 2) wrong.add(`${where}: ${c}`);
    if (is.wide > 0) wrong.add(`${where}: wider than the screen`);
    if (is.away < 0) wrong.add(`${where}: the page was scrolled away`);
    if (is.lines > 2.5) wrong.add(`${where}: its sentence has more than two lines`);
    await page.waitForTimeout(150);
  }
}

const listed = async (
  page: Page,
): Promise<{ id: string; name: string; parts: number; steps: number }[]> => {
  await page.goto(`${DEV}/demo`);
  await page.waitForFunction(() => "journeys" in window);
  return page.evaluate(() =>
    (window as unknown as Player).journeys.on.journeys.map((j) => ({
      id: j.id,
      name: j.name,
      parts: j.steps.filter((s) => s.part !== undefined).length,
      steps: j.steps.length,
    })),
  );
};

test("a journey has four to eight parts, and the line is cut by how long they really take", async ({
  page,
}) => {
  const lengths = JSON.parse(read("demo/lengths.json")) as Record<
    "phone" | "computer",
    Record<string, number[]>
  >;
  for (const j of await listed(page)) {
    expect(j.parts, `the parts of ${j.id}`).toBeGreaterThanOrEqual(4);
    expect(j.parts, `the parts of ${j.id}`).toBeLessThanOrEqual(8);
    for (const size of ["phone", "computer"] as const)
      expect(
        lengths[size][j.id]?.length,
        `${j.id} on a ${size}: measure it again (tests/e2e/lengths.ts)`,
      ).toBe(j.steps);
  }
});

test("the journeys play to their ends, and show everything the app has", async ({
  browser,
  page,
}, info) => {
  test.setTimeout(1_200_000);
  // Everything moves on the phone; on the computer it is played as for somebody who wants less of that.
  const less = info.project.name === "chromium";
  // A journey asks no server for anything, so four are played beside each other.
  const journeys = [...(await listed(page)).entries()];
  const count = journeys.length;
  const wrong: string[] = [];
  const lane = async (): Promise<void> => {
    for (let it = journeys.shift(); it !== undefined; it = journeys.shift()) {
      const context = await browser.newContext({
        ...(info.project.use as BrowserContextOptions),
        ...(less ? { reducedMotion: "reduce" as const } : {}),
      });
      const own = await context.newPage();
      const bad = await plays(own, it[0], it[1].name);
      if (bad.length > 0)
        await info.attach(it[1].name, {
          body: await own.screenshot(),
          contentType: "image/png",
        });
      wrong.push(...bad);
      await context.close();
    }
  };
  await Promise.all([lane(), lane(), lane(), lane()]);

  const others = less ? PHONE : COMPUTER;
  const missing = (want: string[], had: Set<string>): string[] =>
    want.filter((x) => !had.has(x) && !others.includes(x));
  expect(count).toBeGreaterThan(9);
  expect(SAYS.length).toBeGreaterThan(200);
  expect(SCENES.length).toBeGreaterThan(15);
  expect(
    {
      wrong,
      sentences: missing(SAYS, seen.says),
      scenes: missing(less ? SCENES.filter((x) => x !== "moon") : SCENES, seen.scenes),
      movements: less ? [] : missing(MOVES, seen.moves).filter((x) => !COMPUTER_MOVES.includes(x)),
    },
    "each of these belongs in a journey (web/devrex/src/demo/journeys.tsx)",
  ).toEqual({ wrong: [], sentences: [], scenes: [], movements: [] });
});
