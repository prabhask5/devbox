// What was read last, kept in this browser: shown at once when the app opens, and all there is
// while it is offline. Without a database to keep it in the app reads everything each time.

const NAME = "devrex";
const STORE = "kept";
const MOST = 300;

export interface Kept {
  value: unknown;
  at: number;
}

const ask = <T>(r: IDBRequest<T>): Promise<T> =>
  new Promise((yes, no) => {
    r.onsuccess = () => {
      yes(r.result);
    };
    r.onerror = () => {
      no(r.error ?? new Error("the browser's database failed"));
    };
  });

let opened: Promise<IDBDatabase> | undefined;
const open = (): Promise<IDBDatabase> =>
  (opened ??= (() => {
    const r = indexedDB.open(NAME, 1);
    r.onupgradeneeded = () => {
      r.result.createObjectStore(STORE);
    };
    return ask(r);
  })());

export async function readKept(): Promise<Map<string, Kept>> {
  try {
    const s = (await open()).transaction(STORE).objectStore(STORE);
    const [keys, values] = await Promise.all([ask(s.getAllKeys()), ask(s.getAll())]);
    return new Map(keys.map((k, i) => [k as string, values[i] as Kept]));
  } catch {
    return new Map();
  }
}

export async function keep(path: string, value: unknown, at: number): Promise<void> {
  try {
    const s = (await open()).transaction(STORE, "readwrite").objectStore(STORE);
    await ask(s.put({ value, at } satisfies Kept, path));
    if ((await ask(s.count())) <= MOST) return;
    // The page read longest ago goes; the lists every start needs were read last.
    const [keys, values] = await Promise.all([ask(s.getAllKeys()), ask(s.getAll())]);
    const old = keys
      .map((k, i) => ({ k, at: (values[i] as Kept).at }))
      .toSorted((a, b) => a.at - b.at)
      .slice(0, keys.length - MOST);
    for (const o of old) s.delete(o.k);
  } catch {
    // Kept or not, it is on the page.
  }
}

/** Nothing of devbox stays in a browser that was signed out. */
export async function forget(): Promise<void> {
  try {
    const s = (await open()).transaction(STORE, "readwrite").objectStore(STORE);
    await ask(s.clear());
  } catch {
    // There was nothing to forget.
  }
}
