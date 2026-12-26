import type { APIRequestContext } from "@playwright/test";

/** The stack tests/e2e/harness runs: where it listens and what the tests know about it. */
const CONTROL = "http://127.0.0.1:27100";
export const CODE = "https://127.0.0.1:27101";
export const DEV = "https://127.0.0.1:27102";
export const WAKE_PASSWORD = "FAKE-password";

/**
 * Back to "asleep with saved memory, every service fine" behind a gateway that remembers nothing.
 * `warn` is how long before an idle sleep its warning is given: none unless a test asks.
 */
export async function reset(request: APIRequestContext, warn?: string): Promise<void> {
  const response = await request.post(`${CONTROL}/reset`, {
    params: warn ? { warn } : {},
  });
  if (!response.ok()) throw new Error(`reset: ${await response.text()}`);
}

/** Steers the fakes, e.g. `{ incus: "down" }`, `{ code: "down" }`, `{ start: "fail" }`, `{ idle: "1s" }`. */
export async function set(
  request: APIRequestContext,
  changes: Record<string, string>,
): Promise<void> {
  const response = await request.post(`${CONTROL}/set`, { params: changes });
  if (!response.ok()) throw new Error(`set: ${await response.text()}`);
}

export interface IncusState {
  status: string;
  stateful: boolean;
  stateChanges: { action: string; stateful?: boolean }[] | null;
}

/** What the fake Incus has been asked to do. */
export async function incus(request: APIRequestContext): Promise<IncusState> {
  return (await (await request.get(`${CONTROL}/incus`)).json()) as IncusState;
}

/** Plays `devbox pair`: a pairing link with this token, for a key named `name`. */
export async function pair(request: APIRequestContext, token: string, name: string): Promise<void> {
  const response = await request.post(`${CONTROL}/pair`, {
    params: { token, name },
  });
  if (!response.ok()) throw new Error(`pair: ${await response.text()}`);
}

/** What the gateway kept of the key a pairing link brought, or null. */
export async function pairReceived(
  request: APIRequestContext,
): Promise<{ key: string; fingerprint: string } | null> {
  const response = await request.get(`${CONTROL}/pair-received`);
  return response.ok() ? ((await response.json()) as { key: string; fingerprint: string }) : null;
}

/** A paired device logs in over the gateway's SSH, as Rex does when it is opened: a wake. */
export async function sshWake(request: APIRequestContext): Promise<void> {
  const response = await request.post(`${CONTROL}/ssh-wake`);
  if (!response.ok()) throw new Error(`ssh-wake: ${await response.text()}`);
}

/** The gateway's status, as this host asks for it. */
export async function gatewayStatus(
  request: APIRequestContext,
): Promise<{ phase: string; vm: string; state?: string }> {
  return (await (await request.get(`${CODE}/__devbox/status`)).json()) as {
    phase: string;
    vm: string;
    state?: string;
  };
}

/** `/__devbox/status` as the user sees it, read by the harness with a wake cookie of its own. */
export async function ownerStatus(request: APIRequestContext): Promise<{
  lifecycle?: string;
  idle?: { lastActivity?: { at: number; kind: string; detail: string } };
}> {
  return (await (await request.get(`${CONTROL}/owner-status`)).json()) as {
    lifecycle?: string;
    idle?: { lastActivity?: { at: number; kind: string; detail: string } };
  };
}

/** DevRex's address, for its demo: no devrexd, and a devbox that sleeps. */
export async function site(request: APIRequestContext): Promise<void> {
  const response = await request.post(`${CONTROL}/reset`, { params: { site: "1" } });
  if (!response.ok()) throw new Error(`reset: ${await response.text()}`);
}

/** A devbox with a whole devrexd in it, awake, and the cookie of somebody who is signed in. */
export async function devrex(request: APIRequestContext, awake = true): Promise<string> {
  const response = await request.post(`${CONTROL}/reset`, { params: { devrex: "1" } });
  if (!response.ok()) throw new Error(`reset: ${await response.text()}`);
  const session = await request.post(`${CONTROL}/session`);
  if (!session.ok()) throw new Error(`session: ${await session.text()}`);
  const cookie = await session.text();
  if (awake) {
    const api = { headers: { Cookie: `devbox_in=${cookie}`, Origin: DEV } };
    await request.post(`${DEV}/api/v1/power/wake`, api);
    for (;;) {
      const power = (await (await request.get(`${DEV}/api/v1/power`, api)).json()) as {
        state: string;
      };
      // devrexd answers a moment after the devbox does.
      if (power.state === "awake" && (await request.get(`${DEV}/api/v1/sessions`, api)).ok()) break;
      await new Promise((yes) => setTimeout(yes, 100));
    }
  }
  return cookie;
}

/** The link that `devbox passkey` prints, as a path. */
export async function link(request: APIRequestContext): Promise<string> {
  return (await request.post(`${CONTROL}/link`)).text();
}

/** Whoever the standards dashboard belongs to says yes on its page, which is at `url`. */
export async function letIn(request: APIRequestContext, url: string): Promise<void> {
  await request.post(`${CONTROL}/let-in`, { params: { page: url } });
}
