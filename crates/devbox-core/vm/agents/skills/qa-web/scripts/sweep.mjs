#!/usr/bin/env node
// Photographs the pages of a local web app and collects the defects a machine can see:
//
//   node sweep.mjs <base url> [path…] [--crawl <pages>] [--state <storage.json>] [--out <dir>] [--webkit]
//
// Every page is opened on a phone and a desktop, in light and dark. For each it writes a full-page
// screenshot and notes: the status, console errors, uncaught exceptions, failed requests of the
// app's own, broken images, content wider than the screen, and serious accessibility violations.
// The report is <out>/report.json; a summary is printed. Exit code: 0 clean, 1 findings, 2 could
// not run. Layout and taste are for whoever looks at the pictures.
import { existsSync, mkdirSync, rmSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { homedir } from "node:os";
import { join, resolve } from "node:path";
import { parseArgs } from "node:util";

const stop = (why) => {
  console.error(`sweep: ${why}`);
  process.exit(2);
};

let args;
try {
  args = parseArgs({
    allowPositionals: true,
    options: {
      crawl: { type: "string", default: "0" },
      state: { type: "string" },
      out: { type: "string", default: ".qa" },
      webkit: { type: "boolean", default: false },
    },
  });
} catch (error) {
  stop(error.message);
}
const [baseText, ...paths] = args.positionals;
if (!baseText || !URL.canParse(baseText)) stop("usage: sweep.mjs <base url> [path…] [--crawl <pages>] [--state <file>] [--out <dir>] [--webkit]");
const base = new URL(baseText);
// It follows links by itself, so it only ever does that to something that can be thrown away.
if (!["localhost", "127.0.0.1", "[::1]"].includes(base.hostname) && !base.hostname.endsWith(".localhost"))
  stop(`${base.hostname} is not this machine: start the app locally (the dev-stack skill)`);

// Playwright and axe as devbox installs them, in step with the browsers that are there.
const modules = process.env.QA_MODULES ?? join(homedir(), ".local/lib/devbox/browser/node_modules");
if (!existsSync(modules)) stop(`${modules} is not there: \`sudo moi devbox up\` on the server installs the browsers`);
const load = createRequire(join(modules, "x.js"));
const { chromium, webkit } = load("playwright");
const axe = load("axe-core").source;

const out = resolve(args.values.out);
const shots = join(out, "shots");
rmSync(shots, { recursive: true, force: true });
mkdirSync(shots, { recursive: true });

const SCREENS = {
  phone: { viewport: { width: 390, height: 844 }, deviceScaleFactor: 2, isMobile: true, hasTouch: true },
  desktop: { viewport: { width: 1440, height: 900 } },
};
// Links that end a session or change something are not followed.
const AVOID = /log-?out|sign-?out|delete|remove|unsubscribe|export|download/i;

/** In the page: images that did not load, and what sticks out of a page wider than its screen. */
const inspect = () => {
  const name = (el) => el.tagName.toLowerCase() + (el.id ? `#${el.id}` : "") + [...el.classList].slice(0, 2).map((c) => `.${c}`).join("");
  // As wide as the screen itself: a page that is too wide widens a phone's layout viewport with it.
  const width = Math.min(document.documentElement.clientWidth, window.screen.width);
  const wide = document.documentElement.scrollWidth > width + 1;
  return {
    images: [...document.images].filter((i) => i.complete && !i.naturalWidth && i.currentSrc).map((i) => i.currentSrc),
    overflow: wide
      ? [...document.body.querySelectorAll("*")]
          .filter((el) => el.getBoundingClientRect().right + window.scrollX > width + 1)
          .slice(0, 5)
          .map(name)
      : [],
    wide,
    links: [...document.querySelectorAll("a[href]")].map((a) => a.href),
  };
};

const slug = (url) => (url.pathname + url.search).replace(/[^a-z0-9]+/gi, "-").replace(/^-|-$/g, "").slice(0, 80) || "home";
const engine = args.values.webkit ? webkit : chromium;
const browser = await engine
  .launch(process.env.QA_BROWSER ? { executablePath: process.env.QA_BROWSER } : {})
  .catch((error) => stop(`the browser does not start: ${error.message.split("\n")[0]}`));

const queue = (paths.length ? paths : [base.pathname + base.search]).map((path) => new URL(path, base));
const seen = new Set(queue.map(String));
const limit = Math.max(queue.length, Number(args.values.crawl) || 0);
const results = [];

for (let at = 0; at < queue.length; at += 1) {
  const url = queue[at];
  for (const [screen, device] of Object.entries(SCREENS)) {
    for (const colorScheme of ["light", "dark"]) {
      const context = await browser.newContext({ ...device, colorScheme, ...(args.values.state && { storageState: args.values.state }) });
      const page = await context.newPage();
      const findings = [];
      const add = (kind, detail) => {
        if (!findings.some((f) => f.kind === kind && f.detail === detail)) findings.push({ kind, detail });
      };
      page.on("console", (m) => m.type() === "error" && !/^Failed to load resource/.test(m.text()) && add("console", m.text().slice(0, 300)));
      page.on("pageerror", (e) => add("exception", String(e).slice(0, 300)));
      page.on("response", (r) => r.status() >= 400 && r.url().startsWith(base.origin) && r.url() !== url.href && add("request", `${r.status()} ${r.request().method()} ${r.url()}`));
      page.on("requestfailed", (r) => r.url().startsWith(base.origin) && !/ABORTED|cancelled/i.test(r.failure()?.errorText ?? "") && add("request", `${r.failure()?.errorText} ${r.url()}`));
      const shot = join(shots, `${String(at + 1).padStart(2, "0")}-${slug(url)}-${screen}-${colorScheme}.png`);
      try {
        const response = await page.goto(url.href, { waitUntil: "load", timeout: 60_000 });
        if (response && response.status() >= 400) add("status", `${response.status()}`);
        // A dev server's live reload never goes idle: give the page a moment, not for ever.
        await page.waitForLoadState("networkidle", { timeout: 3_000 }).catch(() => {});
        const found = await page.evaluate(inspect);
        for (const image of found.images) add("image", image);
        if (found.wide) add("overflow", `wider than the screen: ${found.overflow.join(", ") || "the page"}`);
        await page.evaluate(axe);
        const { violations } = await page.evaluate(() => window.axe.run(document, { resultTypes: ["violations"] }));
        for (const v of violations.filter((v) => ["serious", "critical"].includes(v.impact)))
          add("accessibility", `${v.id}: ${v.help} (${v.nodes.slice(0, 3).map((n) => n.target.join(" ")).join("; ")})`);
        await page.screenshot({ path: shot, fullPage: true, animations: "disabled" });
        for (const href of found.links) {
          const next = new URL(href);
          next.hash = "";
          if (next.origin !== base.origin || AVOID.test(next.pathname) || seen.has(next.href) || queue.length >= limit) continue;
          seen.add(next.href);
          queue.push(next);
        }
      } catch (error) {
        add("page", error.message.split("\n")[0]);
      }
      results.push({ url: url.href, screen, scheme: colorScheme, engine: args.values.webkit ? "WebKit" : "Chromium", shot: existsSync(shot) ? shot : null, findings });
      await context.close();
    }
  }
}
await browser.close();
writeFileSync(join(out, "report.json"), `${JSON.stringify(results, null, 2)}\n`);

// The same defect on four screens is one line.
const grouped = new Map();
for (const { url, screen, scheme, findings } of results)
  for (const { kind, detail } of findings) {
    const key = `${url}\n  ${kind}: ${detail}`;
    grouped.set(key, [...(grouped.get(key) ?? []), `${screen}/${scheme}`]);
  }
let last = "";
for (const [key, where] of grouped) {
  const [url, line] = key.split("\n");
  if (url !== last) console.log(url);
  last = url;
  console.log(`${line}  [${where.length === 4 ? "everywhere" : where.join(", ")}]`);
}
console.log(`${queue.length} page(s), ${results.length} screenshots in ${shots}, ${grouped.size} finding(s)`);
process.exit(grouped.size ? 1 : 0);
