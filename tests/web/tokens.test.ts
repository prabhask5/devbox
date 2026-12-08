import { readFileSync } from "node:fs";
import { expect, test } from "vitest";
import { tokensCss } from "@devbox/gateway-ui/tokens.ts";
import type { Tokens } from "@devbox/gateway-ui/tokens.ts";

const root = new URL("../../", import.meta.url);
const tokens = JSON.parse(
  readFileSync(new URL("web/gateway-ui/tokens.json", root), "utf8"),
) as Tokens;

// The table in web/README.md.
const design: Record<string, string> = {
  "--bg": "#0b0d10",
  "--bg2": "#101318",
  "--card": "#14181e",
  "--card2": "#1a1f27",
  "--line": "#242a33",
  "--line2": "#2e3540",
  "--text": "#e7e9ec",
  "--dim": "#9198a3",
  "--faint": "#5d6570",
  "--accent": "#7cc4ff",
  "--accent-ink": "#06111c",
  "--ok": "#5fd38d",
  "--warn": "#f2c14e",
  "--bad": "#ff6b6b",
  "--progress-from": "#4aa3ff",
  "--progress-to": "#7cc4ff",
  "--radius-card": "16px",
  "--radius-control": "12px",
  "--radius-chip": "99px",
  "--font-sans": 'ui-sans-serif, -apple-system, BlinkMacSystemFont, "Segoe UI", Inter, sans-serif',
  "--font-mono": 'ui-monospace, "SF Mono", Menlo, "JetBrains Mono", monospace',
};

test("the CSS variables are the design tokens", () => {
  const css = tokensCss(tokens);
  expect(css.startsWith(":root{") && css.endsWith("}")).toBe(true);
  const variables = Object.fromEntries(
    css
      .slice(":root{".length, -1)
      .split(";")
      .map((declaration) => {
        const colon = declaration.indexOf(":");
        return [declaration.slice(0, colon), declaration.slice(colon + 1)];
      }),
  );
  expect(variables).toEqual(design);
});

test("the built boot screen carries the tokens and uses no colour outside them", () => {
  const page = readFileSync(new URL("internal/gateway/boot.gen.html", root), "utf8");
  expect(page).toContain(tokensCss(tokens));
  const style = /<style>(.*?)<\/style>/s.exec(page)?.[1] ?? "";
  const rules = style.slice(tokensCss(tokens).length);
  // Tints of token colours are written as 8-digit hex; anything else must be a variable.
  const literals = [...rules.matchAll(/#[0-9a-f]{3,8}\b/gi)].map((m) => m[0].toLowerCase());
  const allowed = new Set([...Object.values(tokens.color), "#fff"]);
  for (const literal of literals) {
    expect(literal.length === 9 || allowed.has(literal), literal).toBe(true);
  }
});

test("the boot screen and the pairing page carry the same tab icon, in the tokens' colours", () => {
  const page = readFileSync(new URL("internal/gateway/boot.gen.html", root), "utf8");
  const pair = readFileSync(new URL("internal/gateway/pair.go", root), "utf8");
  const href = /<link\s+rel="icon"\s+type="image\/svg\+xml"\s+href="([^"]+)"/.exec(page)?.[1] ?? "";
  expect(href, "the boot screen has a tab icon").not.toBe("");
  // inline, so that a sleeping VM is never asked for it
  expect(href.startsWith("data:image/svg+xml,")).toBe(true);
  expect(pair).toContain(`href="${href}"`);
  const colours = [...decodeURIComponent(href).matchAll(/#[0-9a-f]{6}/gi)].map((m) => m[0]);
  expect(colours).toEqual([tokens.color.bg, tokens.color.accent]);
});
