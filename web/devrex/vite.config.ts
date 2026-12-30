import { createHash } from "node:crypto";
import { build, defineConfig } from "vite";
import type { Plugin, Rolldown } from "vite";

/** A script of one file, under a name that stays. */
const alone = (entry: string, name: string): Promise<unknown> =>
  build({
    configFile: false,
    root: import.meta.dirname,
    logLevel: "warn",
    publicDir: false,
    build: {
      target: "es2023",
      emptyOutDir: false,
      lib: { entry, formats: ["iife"], name: "devrex", fileName: () => name },
    },
  });

/** The page changes without its files changing, too. */
const hash = (page: Rolldown.OutputAsset | Rolldown.OutputChunk | undefined): string => {
  if (page?.type !== "asset") throw new Error("the app has no page");
  return createHash("sha256").update(page.source).digest("hex").slice(0, 12);
};

const others: Plugin = {
  name: "others",
  apply: "build",
  enforce: "post",
  /** What the service worker keeps: the app's files, and apart from them what only the demo has. */
  generateBundle(_, bundle) {
    // Nothing is painted before the app has said whether it is night: a first frame in the system's
    // mode would be a flash for who chose the other.
    const page = bundle["index.html"];
    if (page?.type !== "asset") throw new Error("the app has no page");
    page.source = String(page.source).replace(
      '<script type="module" ',
      '<script type="module" blocking="render" ',
    );
    const all = Object.keys(bundle)
      .filter((f) => f.startsWith("assets/"))
      .map((f) => `/${f}`)
      .toSorted();
    const theirs = (f: string): boolean => /\/(Demo|shots)-/.test(f);
    this.emitFile({
      type: "asset",
      fileName: "files.json",
      source: JSON.stringify({
        files: all.filter((f) => !theirs(f)),
        demo: all.filter(theirs),
        page: hash(bundle["index.html"]),
      }),
    });
  },
  async closeBundle() {
    // For the gateway to add to code-server's pages; and the service worker.
    await alone("src/editor.ts", "editor.js");
    await alone("sw/worker.ts", "sw.js");
  },
};

export default defineConfig({
  // Files are named beside each other, so that the gateway can serve them under /demo too.
  base: "./",
  plugins: [others],
  // Every file has a name of its own content's hash, so that the gateway lets browsers keep it for
  // good; no data: URLs, which the page's policy refuses.
  build: { target: "es2023", sourcemap: false, assetsInlineLimit: 0, chunkSizeWarningLimit: 700 },
});
