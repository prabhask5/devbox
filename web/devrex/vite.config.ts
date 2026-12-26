import { build, defineConfig } from "vite";
import type { Plugin } from "vite";

/** The editor's script: one file of its own, under a name that stays, for the gateway to add to
 * code-server's pages. */
const editor: Plugin = {
  name: "editor",
  apply: "build",
  async closeBundle() {
    await build({
      configFile: false,
      root: import.meta.dirname,
      logLevel: "warn",
      build: {
        target: "es2023",
        emptyOutDir: false,
        copyPublicDir: false,
        lib: {
          entry: "src/editor.ts",
          formats: ["iife"],
          name: "devrex",
          fileName: () => "editor.js",
        },
      },
    });
  },
};

export default defineConfig({
  plugins: [editor],
  // Every file has a name of its own content's hash, so that the gateway lets browsers keep it for
  // good; no data: URLs, which the page's policy refuses.
  build: { target: "es2023", sourcemap: false, assetsInlineLimit: 0, chunkSizeWarningLimit: 700 },
});
