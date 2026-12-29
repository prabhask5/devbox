/** What the demo keeps for this tab: how its bar was, and where a journey was left. */
export function keep(name: string, v: unknown): void {
  try {
    if (v === undefined) sessionStorage.removeItem(name);
    else sessionStorage.setItem(name, JSON.stringify(v));
  } catch {
    // Without storage it is as it was the first time.
  }
}
export function read<T>(name: string): T | undefined {
  try {
    const v = sessionStorage.getItem(name);
    return v === null ? undefined : (JSON.parse(v) as T);
  } catch {
    return undefined;
  }
}
