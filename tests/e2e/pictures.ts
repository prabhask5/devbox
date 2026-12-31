// Makes the pictures of the README from DevRex's demo, so that they show the app as it is:
//
//   pnpm -C tests/e2e run pictures
//
// It needs no server: Vite serves the app, and the demo's data is invented. The demo's own dot stays out of them.
import { spawn } from "node:child_process";
import { fileURLToPath } from "node:url";
import { chromium } from "@playwright/test";

const PORT = 5199;
const file = (path: string): string => fileURLToPath(new URL(`../../${path}`, import.meta.url));

const PICTURES = [
  { name: "devrex", page: "/demo", width: 1280, height: 800, phone: false },
  { name: "devrex-phone", page: "/demo/sessions/list", width: 390, height: 800, phone: true },
];

const vite = spawn(
  file("web/devrex/node_modules/.bin/vite"),
  ["--port", String(PORT), "--strictPort"],
  {
    cwd: file("web/devrex"),
    stdio: ["ignore", "pipe", "inherit"],
  },
);
try {
  await new Promise<void>((up, fails) => {
    vite.stdout.on("data", (said: Buffer) => {
      if (said.toString().includes("Local:")) up();
    });
    vite.on("exit", () => {
      fails(new Error(`the app is not served on port ${String(PORT)}`));
    });
  });
  const browser = await chromium.launch();
  for (const { name, page: path, width, height, phone } of PICTURES) {
    const page = await browser.newPage({
      viewport: { width, height },
      deviceScaleFactor: 2,
      colorScheme: "dark",
      isMobile: phone,
      hasTouch: phone,
    });
    await page.addInitScript(() => {
      sessionStorage.setItem("devrex-opened", "1");
    });
    await page.goto(`http://localhost:${String(PORT)}${path}`);
    await page.addStyleTag({ content: ".demo-layer{display:none!important}" });
    // What arrives with a movement has arrived.
    await page.waitForTimeout(2500);
    await page.screenshot({ path: file(`docs/images/${name}.png`) });
    await page.close();
  }
  await browser.close();
} finally {
  vite.kill();
}
