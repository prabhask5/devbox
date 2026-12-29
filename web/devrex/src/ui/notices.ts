// What DevRex says that belongs to no page.
import { asApp } from "../viewport.ts";
import { say } from "./slip.tsx";

/** There is a newer release on the server. It is never loaded by itself. */
export function newVersion(reload: () => void): void {
  say({
    text: "A new version is ready.",
    closes: true,
    mood: "good",
    key: "version",
    button: { label: "Reload", do: reload },
  });
}

const SAID = "devrex-home-said";
/** Once, in Safari on an iPhone: only from the Home Screen has it the whole screen, and can ring. */
export function offerHome(): void {
  if (asApp() || !navigator.userAgent.includes("iPhone")) return;
  try {
    if (localStorage.getItem(SAID) !== null) return;
    localStorage.setItem(SAID, "1");
  } catch {
    return; // it would be said every time
  }
  keepAsApp();
}
export function keepAsApp(): void {
  say({
    text: "Keep DevRex as an app.",
    about: "Share, then Add to Home Screen.",
    closes: true,
    key: "home",
  });
}
