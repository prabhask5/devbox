// DevRex's service worker: the app opens at once from what this browser keeps of it, online or
// not, and notifications arrive while nothing of it is open. What the app shows of a devbox is
// not kept here: the page keeps that itself (src/net/kept.ts).

declare const self: ServiceWorkerGlobalScope;
export {};

const NAME = "app";
/** The one page there is, under every address of the app. */
const PAGE = "/";
/** Which files this release is made of: another list is another release. */
const FILES = "/files.json";
/** When the page was last known to be the newest. */
const CHECKED = "/checked";
/** A page that could not be checked for this long is asked for as a browser would: a sign-in in
 * front of the address may stand in the way, which only a real page load gets past. */
const LONGEST = 7 * 24 * 3600 * 1000;

const files = async (r: Response): Promise<string[]> =>
  ((await r.json()) as { files: string[] }).files;

/** Whatever is kept becomes the release that is served now. Says whether it was another one. */
async function refresh(): Promise<boolean> {
  const cache = await caches.open(NAME);
  // As it is on the server, and never from a sign-in page a request was sent on to.
  const get = async (path: string): Promise<Response> => {
    const r = await fetch(path, { cache: "no-cache", redirect: "error" });
    if (!r.ok) throw new Error(`${path} answered ${String(r.status)}`);
    return r;
  };
  const list = await get(FILES);
  const had = await cache.match(FILES);
  const now = await list.clone().text();
  const checked = (): Promise<void> => cache.put(CHECKED, new Response(String(Date.now())));
  if (had !== undefined && (await had.clone().text()) === now) {
    await checked();
    return false;
  }
  const next = await files(list.clone());
  const before = had === undefined ? [] : await files(had);
  await Promise.all(
    next.map(async (path) => {
      if ((await cache.match(path)) === undefined) await cache.put(path, await get(path));
    }),
  );
  // The page last: it names files that are all there by now.
  await cache.put(PAGE, await get(PAGE));
  await cache.put(FILES, list);
  await checked();
  // A page that is still open is of the release before, and may ask for a part of it yet.
  const keep = new Set([...next, ...before, PAGE, FILES, CHECKED]);
  for (const r of await cache.keys()) if (!keep.has(new URL(r.url).pathname)) await cache.delete(r);
  return had !== undefined;
}

async function tell(message: unknown): Promise<void> {
  for (const c of await self.clients.matchAll({ type: "window" })) c.postMessage(message);
}

let looking: Promise<void> | undefined;
/** Looks for a new release behind the page that was just shown. */
const look = (): Promise<void> =>
  (looking ??= refresh()
    .then(
      (other) => (other ? tell({ new: true }) : undefined),
      () => undefined, // offline, or a sign-in in front: what is kept is what there is
    )
    .finally(() => {
      looking = undefined;
    }));

async function page(e: FetchEvent): Promise<Response> {
  const cache = await caches.open(NAME);
  const kept = await cache.match(PAGE);
  const checked = Number((await (await cache.match(CHECKED))?.text()) ?? "0");
  if (kept !== undefined && Date.now() - checked < LONGEST) {
    e.waitUntil(look());
    return kept;
  }
  try {
    const r = await fetch(e.request);
    e.waitUntil(look());
    return r;
  } catch (bad) {
    if (kept !== undefined) return kept;
    throw bad;
  }
}

async function file(request: Request): Promise<Response> {
  const cache = await caches.open(NAME);
  const kept = await cache.match(request, { ignoreVary: true });
  return kept ?? fetch(request);
}

self.addEventListener("install", (e) => {
  e.waitUntil(refresh().then(() => self.skipWaiting()));
});
self.addEventListener("activate", (e) => {
  e.waitUntil(self.clients.claim());
});
self.addEventListener("fetch", (e) => {
  const at = new URL(e.request.url);
  if (e.request.method !== "GET" || at.origin !== self.location.origin) return;
  // The API answers for itself, and so does whatever stands in front of the gateway.
  if (/^\/(api|cdn-cgi|__devbox)\//.test(at.pathname)) return;
  // The demo has files of its own under its own path, and works without a sign-in: not from here.
  if (/^\/demo(\/|$)/.test(at.pathname)) return;
  if (e.request.mode === "navigate") e.respondWith(page(e));
  else if (at.pathname.startsWith("/assets/")) e.respondWith(file(e.request));
});

interface Pushed {
  title: string;
  body: string;
  path: string;
  tag: string;
}

self.addEventListener("push", (e) => {
  const n = e.data?.json() as Pushed | undefined;
  if (n === undefined) return;
  e.waitUntil(
    self.registration.showNotification(n.title, {
      body: n.body,
      tag: n.tag,
      icon: "/icon-192.png",
      badge: "/icon-192.png",
      data: { path: n.path },
    }),
  );
});

self.addEventListener("notificationclick", (e) => {
  e.notification.close();
  const { path } = e.notification.data as { path: string };
  e.waitUntil(
    (async (): Promise<void> => {
      const open = await self.clients.matchAll({ type: "window" });
      // One that shows the demo stays as it is.
      const app = open.find((c) => !/^\/demo(\/|$)/.test(new URL(c.url).pathname));
      if (app === undefined) {
        await self.clients.openWindow(path);
        return;
      }
      await app.focus();
      app.postMessage({ go: path });
    })(),
  );
});
