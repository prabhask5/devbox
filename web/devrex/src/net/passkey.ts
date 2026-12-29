import type { Http } from "./http.ts";
import { Refused } from "./http.ts";

interface Question {
  challenge: string;
  party: string;
  algorithms: number[];
  ids: string[];
}

/** Whether this browser has passkeys at this address: they need one that is https, or this computer. */
export const canPasskey = (): boolean =>
  typeof PublicKeyCredential !== "undefined" && window.isSecureContext;

const bytes = (text: string): Uint8Array<ArrayBuffer> =>
  Uint8Array.from(atob(text.replaceAll("-", "+").replaceAll("_", "/")), (c) => c.charCodeAt(0));
const text = (b: ArrayBuffer): string =>
  btoa(String.fromCharCode(...new Uint8Array(b)))
    .replaceAll("+", "-")
    .replaceAll("/", "_")
    .replace(/=+$/, "");

/** What the system's sheet ended with, for a person. */
function ended(e: unknown): Refused {
  const name = e instanceof Error ? e.name : "";
  if (name === "NotAllowedError" || name === "AbortError")
    return new Refused("refused", "No passkey was used. Try again when you like.");
  return new Refused("refused", "This browser could not use a passkey here.");
}

/** Signs in with a passkey: the system asks for the face, the finger or the device's code. */
export async function usePasskey(http: Http): Promise<void> {
  const { value: q } = await http.get<Question>("auth/passkey");
  let c: Credential | null;
  try {
    c = await navigator.credentials.get({
      publicKey: {
        challenge: bytes(q.challenge),
        rpId: q.party,
        allowCredentials: q.ids.map((id) => ({ id: bytes(id), type: "public-key" })),
        userVerification: "required",
        timeout: 120_000,
      },
    });
  } catch (e) {
    throw ended(e);
  }
  if (!(c instanceof PublicKeyCredential)) throw ended(undefined);
  const r = c.response as AuthenticatorAssertionResponse;
  await http.call("POST", "auth/passkey", {
    challenge: q.challenge,
    id: text(c.rawId),
    client: text(r.clientDataJSON),
    data: text(r.authenticatorData),
    signature: text(r.signature),
  });
}

/**
 * Makes a passkey for this devbox, kept wherever the system keeps the user's. A device that has it
 * already, from another of the user's, signs in with it.
 */
export async function makePasskey(http: Http): Promise<void> {
  const { value: q } = await http.get<Question>("auth/passkey");
  let c: Credential | null;
  try {
    c = await navigator.credentials.create({
      publicKey: {
        challenge: bytes(q.challenge),
        rp: { id: q.party, name: "devbox" },
        // One owner: a passkey made again takes the place of the one before on that device.
        user: {
          id: new TextEncoder().encode("devbox-owner"),
          name: "devbox",
          displayName: "devbox",
        },
        pubKeyCredParams: q.algorithms.map((alg) => ({ alg, type: "public-key" })),
        excludeCredentials: q.ids.map((id) => ({ id: bytes(id), type: "public-key" })),
        authenticatorSelection: { residentKey: "preferred", userVerification: "required" },
        attestation: "none",
        timeout: 300_000,
      },
    });
  } catch (e) {
    if (e instanceof Error && e.name === "InvalidStateError") {
      await usePasskey(http);
      return;
    }
    throw ended(e);
  }
  if (!(c instanceof PublicKeyCredential)) throw ended(undefined);
  const r = c.response as AuthenticatorAttestationResponse;
  await http.call("PUT", "auth/passkey", {
    challenge: q.challenge,
    client: text(r.clientDataJSON),
    attestation: text(r.attestationObject),
  });
}
