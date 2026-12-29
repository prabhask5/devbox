// The lock of this device: off until its user wants it. It asks for the passcode after a while out
// of sight, and opens with no signal, because what it compares with is kept here: not the passcode,
// but what 600,000 rounds make of it.
import { useEffect, useState } from "preact/hooks";
import { Refused } from "./net/http.ts";

interface Kept {
  /** Minutes out of sight until it asks. */
  after: number;
  digits: number;
  salt: string;
  made: string;
  wrong: number;
  until: number;
  /** When the page was last seen. */
  left: number;
  /** There is a passkey for this address, too. */
  passkey?: boolean;
}

/** What the lock can ask of the server, when it can be asked. */
export type Check = (passcode: string) => Promise<unknown>;

/** The demo keeps one of its own. */
const KEY = `devrex-lock${/^\/demo(\/|$)/.test(location.pathname) ? "-demo" : ""}`;
const ROUNDS = 600_000;
const FREE = 5;

function read(): Kept | undefined {
  try {
    return (JSON.parse(localStorage.getItem(KEY) ?? "null") as Kept | null) ?? undefined;
  } catch {
    return undefined;
  }
}
const heard = new Set<() => void>();
function write(k: Kept | undefined): void {
  try {
    if (k === undefined) localStorage.removeItem(KEY);
    else localStorage.setItem(KEY, JSON.stringify(k));
  } catch {
    // A browser that keeps nothing has no lock.
  }
  for (const f of [...heard]) f();
}

const hex = (b: ArrayBuffer | Uint8Array): string =>
  [...new Uint8Array(b)].map((x) => x.toString(16).padStart(2, "0")).join("");

async function make(code: string, salt: string): Promise<string> {
  const text = new TextEncoder();
  const key = await crypto.subtle.importKey("raw", text.encode(code), "PBKDF2", false, [
    "deriveBits",
  ]);
  const how = { name: "PBKDF2", hash: "SHA-256", salt: text.encode(salt), iterations: ROUNDS };
  return hex(await crypto.subtle.deriveBits(how, key, 256));
}

/** Switches it on. The server looked at the passcode before. */
export async function keepLock(after: number, code: string): Promise<void> {
  const salt = hex(crypto.getRandomValues(new Uint8Array(16)));
  const made = await make(code, salt);
  write({
    ...read(),
    after,
    digits: code.length,
    salt,
    made,
    wrong: 0,
    until: 0,
    left: Date.now(),
  });
}

export function lockAfter(after: number): void {
  const k = read();
  if (k !== undefined) write({ ...k, after });
}

export function lockKnows(passkey: boolean): void {
  const k = read();
  if (k !== undefined && (k.passkey ?? false) !== passkey) write({ ...k, passkey });
}

export const dropLock = (): void => {
  write(undefined);
};

export const lockState = (): Kept | undefined => read();

/** Minutes until it asks, or nothing while it is off. */
export function useLock(): number | undefined {
  const [now, set] = useState(() => read()?.after);
  useEffect(() => {
    const on = (): void => {
      set(read()?.after);
    };
    on();
    heard.add(on);
    return () => {
      heard.delete(on);
    };
  }, []);
  return now;
}

/** Tries a passcode against what is kept here. One that was changed on another device is asked of
 * the server. */
export async function unlock(code: string, check: Check): Promise<void> {
  const k = read();
  if (k === undefined) return;
  const wait = Math.ceil((k.until - Date.now()) / 1000);
  if (wait > 0) throw new Refused("wait", "", 429, wait);
  if ((await make(code, k.salt)) === k.made) {
    write({ ...k, wrong: 0, until: 0, left: Date.now() });
    return;
  }
  const known = await check(code).then(
    () => true,
    (e: unknown) => {
      if (e instanceof Refused && e.wait > 0) throw e;
      return false;
    },
  );
  if (known) {
    await keepLock(k.after, code);
    return;
  }
  const wrong = k.wrong + 1;
  const seconds = wrong < FREE ? 0 : Math.min(3600, 30 * 2 ** (wrong - FREE));
  write({ ...k, wrong, until: seconds > 0 ? Date.now() + seconds * 1000 : 0 });
  throw new Refused("refused", "Not that one.", 401, seconds);
}

/** Whether the page is locked, and what opens it. */
export function useLocked(): [boolean, () => void] {
  const due = (): boolean => {
    const k = read();
    return k !== undefined && Date.now() - k.left >= k.after * 60_000;
  };
  const [locked, set] = useState(due);
  const seen = (): void => {
    const k = read();
    if (k === undefined) return;
    try {
      localStorage.setItem(KEY, JSON.stringify({ ...k, left: Date.now() }));
    } catch {
      // As above.
    }
  };
  useEffect(() => {
    let away = document.hidden;
    const on = (): void => {
      if (document.hidden) {
        if (!away) seen();
        away = true;
        // At once: what the system photographs for its list of apps is the lock and not the page.
        if (read()?.after === 0) set(true);
        return;
      }
      away = false;
      if (due()) set(true);
    };
    // A page that is ended without a word was last seen half a minute ago at most.
    const id = setInterval(() => {
      if (!document.hidden) seen();
    }, 30_000);
    // The demo does not go out of sight.
    const now = (): void => {
      set(read() !== undefined);
    };
    document.addEventListener("visibilitychange", on);
    addEventListener("pagehide", on);
    addEventListener("lock-now", now);
    // Signed out, or switched off, there is nothing to open.
    const off = (): void => {
      if (read() === undefined) set(false);
    };
    heard.add(off);
    return () => {
      clearInterval(id);
      document.removeEventListener("visibilitychange", on);
      removeEventListener("pagehide", on);
      removeEventListener("lock-now", now);
      heard.delete(off);
    };
  }, []);
  return [
    locked,
    () => {
      seen();
      set(false);
    },
  ];
}
