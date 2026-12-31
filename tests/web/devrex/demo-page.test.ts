import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { expect, test } from "vitest";

const src = join(import.meta.dirname, "../../../web/devrex/src");
const files = readdirSync(src, { recursive: true, encoding: "utf8" }).filter(
  (f) => /\.(tsx?|css)$/.test(f) && !f.startsWith("demo/"),
);

test("the app's styles have no selector for the demo", () => {
  const styles = files.filter((f) => f.endsWith(".css"));
  expect(styles.length).toBeGreaterThan(3);
  for (const f of styles) expect(readFileSync(join(src, f), "utf8"), f).not.toMatch(/demo/i);
});

test("nothing of the app asks whether it is the demo, but for where it starts and what it keeps", () => {
  const may = new Set(["main.tsx", "viewport.ts", "lock.ts", "draft.ts", "opening.ts"]);
  const asks = files.filter((f) =>
    f.endsWith(".tsx") || f.endsWith(".ts")
      ? !may.has(f) &&
        /\b(isDemo|demoOn|inDemo)\b|\.demo\b|["'`]\/demo|data-demo/.test(
          readFileSync(join(src, f), "utf8")
            .replaceAll('location.assign("/demo")', "")
            .replaceAll(/\/\*[\s\S]*?\*\/|\/\/ .*/g, ""),
        )
      : false,
  );
  expect(asks).toEqual([]);
});
