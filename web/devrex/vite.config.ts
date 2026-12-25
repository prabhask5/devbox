import { defineConfig } from "vite";

export default defineConfig({
  // Every file has a name of its own content's hash, so that the gateway lets browsers keep it for
  // good; no data: URLs, which the page's policy refuses.
  build: { target: "es2023", sourcemap: false, assetsInlineLimit: 0, chunkSizeWarningLimit: 700 },
});
