// Demo mode is on in this browser from the moment /demo is opened until Exit, or for a day. While it
// is, every other page opens as its twin under /demo.
const KEY = "devrex-demo";
const DAY = 24 * 60 * 60 * 1000;

export const isDemo = (path: string): boolean => path === "/demo" || path.startsWith("/demo/");

export function demoOn(now = Date.now()): boolean {
  try {
    return Number(localStorage.getItem(KEY) ?? "0") > now;
  } catch {
    return false; // without storage there is only /demo itself
  }
}

export function enterDemo(now = Date.now()): void {
  try {
    localStorage.setItem(KEY, String(now + DAY));
  } catch {
    // As above.
  }
}

export function leaveDemo(): void {
  try {
    localStorage.removeItem(KEY);
  } catch {
    // As above.
  }
  location.assign(location.pathname.slice("/demo".length) || "/");
}

/** Where a page goes instead while demo mode is on. */
export function twin(path: string, on: boolean): string | undefined {
  return on && !isDemo(path) ? `/demo${path === "/" ? "" : path}` : undefined;
}
