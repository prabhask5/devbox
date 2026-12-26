import { expect, test } from "@playwright/test";
import type { APIRequestContext } from "@playwright/test";
import { CODE, DEV, devrex, set } from "./stack.ts";

interface Health {
  status: "ok" | "problem";
  problems: string[];
  vm: string;
}

async function health(request: APIRequestContext): Promise<{ code: number; body: Health }> {
  const response = await request.get(`${CODE}/__devbox/health`);
  return { code: response.status(), body: (await response.json()) as Health };
}

const problems = (request: APIRequestContext) => async () => (await health(request)).body.problems;

// Scenario 7: the gateway's health follows the faults injected around it.
test("health follows Incus, a failed wake and the devbox's services", async ({ request }) => {
  const cookie = await devrex(request, false);
  const press = async (what: "wake" | "sleep"): Promise<void> => {
    const answer = await request.post(`${DEV}/api/v1/power/${what}`, {
      headers: { Cookie: `devbox_in=${cookie}`, Origin: DEV },
    });
    expect(answer.status()).toBe(202);
  };
  await expect.poll(async () => (await health(request)).body.vm).toBe("stopped");
  expect(await health(request)).toMatchObject({ code: 200, body: { status: "ok", problems: [] } });

  // The Incus daemon goes away and comes back.
  await set(request, { incus: "down" });
  await expect
    .poll(problems(request))
    .toEqual(["Incus API unreachable: incus: connect: no such file or directory"]);
  expect((await health(request)).code).toBe(503);
  await set(request, { incus: "up" });
  await expect.poll(problems(request)).toEqual([]);

  // A wake that fails is a problem until one succeeds.
  await set(request, { start: "fail" });
  await press("wake");
  await expect
    .poll(problems(request))
    .toEqual(['last wake failed: incus: Failed to start device "eth0"']);
  await set(request, { start: "ok", startMs: "0" });
  await press("wake");
  await expect.poll(problems(request)).toEqual([]);
  // The wake has to be over before the next faults.
  await expect
    .poll(async () => {
      const now = (await (await request.get(`${CODE}/__devbox/status`)).json()) as {
        vm: string;
        phase: string;
      };
      return `${now.vm} ${now.phase}`;
    })
    .toBe("running idle");

  // The VM is up but code-server stops answering.
  await set(request, { code: "down" });
  await expect.poll(problems(request)).toEqual(["VM is up but code-server is not responding"]);
  await set(request, { code: "up" });
  await expect.poll(problems(request)).toEqual([]);

  // Asleep is healthy.
  await press("sleep");
  await expect.poll(async () => (await health(request)).body.vm).toBe("stopped");
  expect(await health(request)).toMatchObject({ code: 200, body: { status: "ok", problems: [] } });
});
