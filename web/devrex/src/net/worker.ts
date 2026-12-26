// The page's side of the service worker (sw/worker.ts).

/** Something the user wrote is on the page, and a page load would lose it. */
const written = (): boolean =>
  [...document.querySelectorAll<HTMLInputElement | HTMLTextAreaElement>("input, textarea")].some(
    (i) => i.value !== "" && !i.classList.contains("xterm-helper-textarea"),
  ) || document.querySelector("[contenteditable=true]:focus") !== null;

/** Keeps the app in this browser, and goes where a notification that was tapped leads. */
export function startWorker(go: (path: string) => void): void {
  if (!("serviceWorker" in navigator)) return;
  navigator.serviceWorker.addEventListener("message", (m) => {
    const said = m.data as { go?: string; new?: boolean };
    if (said.go !== undefined) go(said.go);
    if (said.new === true) renew();
  });
  navigator.serviceWorker.register("/sw.js").catch(() => {
    // Without it the app is as before: it needs the line to open, and gets no notifications.
  });
}

let waiting = false;
/** There is a newer release: it takes this one's place the next time nobody looks. */
function renew(): void {
  if (waiting) return;
  waiting = true;
  const now = (): void => {
    if (document.visibilityState === "hidden" && !written()) location.reload();
  };
  document.addEventListener("visibilitychange", now);
  now();
}

/** What a notification was about is on the page: it goes from the Lock Screen too. */
export async function seen(path: string): Promise<void> {
  if (!("serviceWorker" in navigator)) return;
  const worker = await navigator.serviceWorker.getRegistration();
  for (const n of (await worker?.getNotifications()) ?? [])
    if ((n.data as { path?: string } | null)?.path === path) n.close();
}
