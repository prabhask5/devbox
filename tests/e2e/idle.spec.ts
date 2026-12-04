import { expect, test } from "@playwright/test";
import type { APIRequestContext } from "@playwright/test";
import { CODE, WAKE_PASSWORD, incus, reset, set } from "./stack.ts";

interface Status {
  vm: string;
  phase: string;
  authed?: boolean;
  idle?: { idleMs: number; gatewayIdleMs: number; limitMs: number };
  lastStop?: { reason: string; mode: string };
}

async function status(request: APIRequestContext): Promise<Status> {
  return (await (await request.get(`${CODE}/__devbox/status`)).json()) as Status;
}

/** Signs in, which wakes the devbox, and waits until it is up and settled. */
async function wake(request: APIRequestContext) {
  const login = await request.post(`${CODE}/__devbox/login`, { data: { password: WAKE_PASSWORD } });
  expect(login.status()).toBe(202);
  await expect
    .poll(async () => {
      const now = await status(request);
      return `${now.vm} ${now.phase} ${now.idle ? "polled" : "not polled"}`;
    })
    .toBe("running idle polled");
}

test.beforeEach(async ({ request }) => {
  await reset(request);
});

// No traffic → the gateway puts the VM to sleep with its memory saved → a request that is not a
// page load gets the asleep status and wakes nothing → an explicit wake brings it back.
test("an idle devbox is put to sleep, and a wake brings it back", async ({ request }) => {
  await wake(request);
  // Awake, requests reach code-server.
  expect((await request.get(`${CODE}/api/state`)).status()).toBe(200);

  await set(request, { idle: "1s" });
  await expect.poll(async () => (await incus(request)).status).toBe("Stopped");
  const stopped = await incus(request);
  expect(stopped.stateful).toBe(true);
  expect(stopped.stateChanges?.at(-1)).toEqual({ action: "stop", stateful: true, timeout: 120 });

  const asleep = await request.get(`${CODE}/api/state`);
  expect(asleep.status()).toBe(503);
  const body = (await asleep.json()) as Status;
  expect(body).toMatchObject({
    vm: "stopped",
    phase: "idle",
    authed: true,
    lastStop: { mode: "stateful" },
  });
  expect(body.lastStop?.reason).toMatch(/^idle \d+m$/);
  // That request did not wake it.
  expect((await incus(request)).status).toBe("Stopped");

  await set(request, { idle: "15m" });
  expect((await request.post(`${CODE}/__devbox/wake`, { data: {} })).status()).toBe(202);
  await expect.poll(async () => (await status(request)).vm).toBe("running");
  await expect.poll(async () => (await request.get(`${CODE}/api/state`)).status()).toBe(200);
  expect((await incus(request)).stateChanges?.at(-1)).toEqual({
    action: "start",
    stateful: true,
    timeout: -1,
  });
});
