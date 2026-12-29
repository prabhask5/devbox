// Demo mode is on in this tab from the moment /demo is opened until Exit, or until the tab closes.
// While it is, every other page opens as its twin under /demo.
const KEY = "devrex-demo";

export const isDemo = (path: string): boolean => path === "/demo" || path.startsWith("/demo/");

export function demoOn(): boolean {
  try {
    return sessionStorage.getItem(KEY) !== null;
  } catch {
    return false; // without storage there is only /demo itself
  }
}

export function enterDemo(): void {
  try {
    sessionStorage.setItem(KEY, "1");
  } catch {
    // As above.
  }
}

/** Back to where it was entered from. */
export function leaveDemo(): void {
  try {
    sessionStorage.removeItem(KEY);
  } catch {
    // As above.
  }
  location.assign("/");
}

/** Where a page goes instead while demo mode is on. */
export function twin(path: string, on: boolean): string | undefined {
  return on && !isDemo(path) ? `/demo${path === "/" ? "" : path}` : undefined;
}
