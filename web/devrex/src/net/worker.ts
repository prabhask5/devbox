// The page's side of the service worker (sw/worker.ts).

let renewed = (): void => undefined;

/** Keeps the app in this browser, goes where a notification that was tapped leads, and says that
 * there is a newer release. It never loads by itself: that is the user's to say. */
export function startWorker(go: (path: string) => void, fresh: () => void): void {
  renewed = fresh;
  document.addEventListener("visibilitychange", () => {
    if (document.visibilityState === "visible") lookForNew();
  });
  if (!("serviceWorker" in navigator)) {
    lookForNew();
    return;
  }
  navigator.serviceWorker.addEventListener("message", (m) => {
    const said = m.data as { go?: string };
    if (said.go !== undefined) go(said.go);
  });
  navigator.serviceWorker.register("/sw.js").then(lookForNew, () => {
    // Without it the app is as before: it needs the line to open, and gets no notifications.
  });
}

/** The files this page was made of. */
const mine = (): string[] =>
  [...document.querySelectorAll<HTMLElement>("script[src], link[rel=stylesheet]")]
    .map((e) => new URL(e.getAttribute("src") ?? e.getAttribute("href") ?? "", location.href))
    .filter((u) => u.origin === location.origin && u.pathname.split("/")[1] === "assets")
    .map((u) => u.pathname);

let looking = false;
/** Looks whether the server has a newer release than this page: when the app opens, when it comes
 * back to the screen, and when the live stream comes back after the server restarted. */
export function lookForNew(): void {
  if (looking) return;
  looking = true;
  void (async (): Promise<void> => {
    try {
      const r = await fetch("/files.json", { cache: "no-cache", redirect: "error" });
      const { files } = (await r.json()) as { files: string[] };
      if (mine().every((f) => files.includes(f))) return;
      await kept();
      renewed();
    } catch {
      // No signal, or a sign-in in front of the address: it is looked at again.
    } finally {
      looking = false;
    }
  })();
}

/** Has the worker keep the new release first, which is what a reload is given. */
function kept(): Promise<void> {
  return new Promise((yes) => {
    const worker = "serviceWorker" in navigator ? navigator.serviceWorker.controller : null;
    if (worker === null) {
      yes();
      return;
    }
    const { port1, port2 } = new MessageChannel();
    port1.onmessage = () => {
      yes();
    };
    setTimeout(yes, 20_000);
    worker.postMessage({ look: true }, [port2]);
  });
}

/** What a notification was about is on the page: it goes from the Lock Screen too. */
export async function seen(path: string): Promise<void> {
  if (!("serviceWorker" in navigator)) return;
  const worker = await navigator.serviceWorker.getRegistration();
  for (const n of (await worker?.getNotifications()) ?? [])
    if ((n.data as { path?: string } | null)?.path?.split("?")[0] === path) n.close();
}
