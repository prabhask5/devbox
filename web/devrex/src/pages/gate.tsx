import type { JSX } from "preact";
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "preact/hooks";
import { encode } from "uqr";
import { usePart, useUi } from "../context.ts";
import { Mech } from "../mech/Mech.tsx";
import { after, reduced } from "../motion.ts";
import { span } from "../text.ts";
import type { Gate as At } from "../types.ts";
import { ICON } from "../ui/icons.tsx";
import { Pins } from "./settings.tsx";
import { Stage } from "./stages.tsx";

/** What stands before the app: no passkey yet, signed out, the first run, or a removed device. */
export function Gate({ at }: { at: At }): JSX.Element {
  switch (at.is) {
    case "setup":
      return <Setup />;
    case "first":
      return <First at={at} />;
    case "removed":
      return <Removed />;
    case "out":
      return <SignIn at={at} />;
  }
}

function Setup(): JSX.Element {
  const { toast } = useUi();
  const link = usePart((s) => s.link);
  return (
    <Stage
      look="standby"
      clip="off"
      title="Set up your passkey"
      about={
        link ??
        "devbox opens with a passkey, and there isn't one yet. Run this on your server and open the link it prints."
      }
    >
      <div class="cmdl">
        devbox passkey
        <button
          type="button"
          class="btn"
          onClick={() => {
            navigator.clipboard.writeText("devbox passkey").then(
              () => {
                toast("Copied", { tick: true });
              },
              () => {
                toast("This browser does not let a page copy");
              },
            );
          }}
        >
          Copy
        </button>
      </div>
    </Stage>
  );
}

const FACE =
  "M8 20V12a4 4 0 0 1 4-4h8M40 8h8a4 4 0 0 1 4 4v8M52 40v8a4 4 0 0 1-4 4h-8M20 52h-8a4 4 0 0 1-4-4v-8M22 24v4M38 24v4M30 25v10h-3M23 42c4 3 10 3 14 0";

/** That the system checks a passkey, and that it was the right one. */
const Face = ({ is }: { is: "" | "on" | "ok" }): JSX.Element => (
  <div class={`fid ${is === "" ? "" : "on"} ${is === "ok" ? "ok" : ""}`} aria-hidden="true">
    <svg
      viewBox="0 0 60 60"
      fill="none"
      stroke={is === "ok" ? "#8fe8cf" : "#f1f2fb"}
      stroke-width={is === "ok" ? "4.5" : "3"}
      stroke-linecap="round"
      stroke-linejoin="round"
    >
      <path d={is === "ok" ? "M15 31l10 10 20-22" : FACE} />
    </svg>
    <span class="ring" />
  </div>
);

function SignIn({ at }: { at: At & { is: "out" } }): JSX.Element {
  const { backend, phone, go, toast, now } = useUi();
  const power = usePart((s) => s.power);
  const asleep = power.state === "asleep" || power.state === "stopped";
  const [face, show] = useState<"" | "on" | "ok">("");
  const [pad, pin] = useState(false);
  const [digits, type] = useState("");
  const [bad, say] = useState(usePart((s) => s.link) ?? "");
  const input = useRef<HTMLInputElement>(null);
  const over = (wake: boolean, to?: string): void => {
    show("ok");
    after(900, () => {
      // Straight on into the wake when that is what the page was opened for.
      if (wake && asleep) void backend.act({ do: "wake" });
      if (to !== undefined) go(to, "none");
      void backend.act({ do: "in" });
    });
  };
  const enter = (to?: string): void => {
    show("on");
    say("");
    backend.act({ do: "sign-in", how: "passkey" }).then(
      () => {
        over(to === undefined, to);
      },
      (e: unknown) => {
        show("");
        say(e instanceof Error ? e.message : "The passkey was not taken");
      },
    );
  };
  useLayoutEffect(() => {
    if (pad) input.current?.focus({ preventScroll: true });
  }, [pad]);
  useEffect(() => {
    if (digits.length !== 6) return;
    backend.act({ do: "sign-in", how: "pin", pin: digits }).then(
      () => {
        over(true);
      },
      (e: unknown) => {
        type("");
        say(e instanceof Error ? e.message : "That is not the PIN");
      },
    );
  }, [digits]);
  const locked = at.locked !== undefined && at.locked > now();
  return (
    <Stage
      look={asleep ? "standby" : ""}
      clip={asleep ? "off" : "watch"}
      title={pad ? "Your PIN" : asleep ? "devbox is powered down" : "DevRex"}
      about={
        bad !== ""
          ? bad
          : locked
            ? "Five wrong tries. The PIN works again in 15 minutes; a passkey works now."
            : pad
              ? "Six digits."
              : asleep
                ? `It went to sleep ${span(now() - power.since).replace(/ min$/, " minutes")} ago, ${power.why ?? "with nothing running"}.`
                : "Your devbox's sessions, terminals and docs."
      }
    >
      {pad && !locked ? <Pins value={digits} type={type} input={input} /> : null}
      <div class="pk">
        <button
          type="button"
          class="btn p"
          disabled={face !== "" || !at.passkey}
          onClick={() => {
            enter();
          }}
        >
          Sign in with a passkey
        </button>
        {at.pin && !locked ? (
          <button
            type="button"
            class="btn"
            onClick={() => {
              if (!pad) pin(true);
              else {
                pin(false);
                type("");
                say("");
              }
            }}
          >
            {pad ? "Back" : "Use a PIN"}
          </button>
        ) : null}
      </div>
      {phone && asleep && !pad ? (
        <button
          type="button"
          class="lnk"
          onClick={() => {
            enter("/pulls");
          }}
        >
          {ICON.pull}PRs and runs, without waking it
        </button>
      ) : null}
      {at.passkey || at.pin ? null : (
        <button
          type="button"
          class="lnk"
          onClick={() => {
            toast("Run devbox passkey on your server", {});
          }}
        >
          No way in on this device?
        </button>
      )}
      <Face is={face} />
    </Stage>
  );
}

/** Three steps, a third of the ring each: a passkey, a PIN, and the phone. */
function First({ at }: { at: At & { is: "first" } }): JSX.Element {
  const { backend, phone, toast } = useUi();
  const [step, go] = useState(at.step ?? 0);
  const [digits, type] = useState(at.step === 1 ? "" : "");
  const [face, show] = useState<"" | "on" | "ok">("");
  const input = useRef<HTMLInputElement>(null);
  useEffect(() => {
    if (at.step !== undefined) go(at.step);
  }, [at.step]);
  useLayoutEffect(() => {
    if (step === 1) input.current?.focus({ preventScroll: true });
  }, [step]);
  // The phone comes in with a link of its own.
  const [link, find] = useState(at.phone);
  useEffect(() => {
    if (step === 2 && !phone && link === undefined)
      backend.act({ do: "set", key: "device.add", value: true }).then(
        ({ id }) => {
          find(id);
        },
        (e: unknown) => {
          toast(e instanceof Error ? e.message : "devbox did not answer");
        },
      );
  }, [step]);
  const done = useRise((step + 1) / 3, step / 3);
  const end = (): void => {
    void backend.act({ do: "in" });
  };
  const no = (e: unknown): void => {
    show("");
    toast(e instanceof Error ? e.message : "It was not saved");
  };
  const common = { segments: 3, done } as const;
  if (step === 0)
    return (
      <Stage
        key="0"
        {...common}
        clip="watch"
        title="Make a passkey"
        about="Your devbox has one door. Touch ID or Face ID opens it, with no password."
      >
        <div class="pk fades8">
          <button
            type="button"
            class="btn p"
            disabled={face !== ""}
            onClick={() => {
              show("on");
              backend.act({ do: "passkey-make" }).then(() => {
                show("ok");
                after(700, () => {
                  show("");
                  go(at.pin === true ? 2 : 1);
                });
              }, no);
            }}
          >
            Create a passkey
          </button>
        </div>
        <Face is={face} />
      </Stage>
    );
  if (step === 1)
    return (
      <Stage
        key="1"
        {...common}
        clip="confirm"
        title="Set a PIN"
        about="For a device with no passkey. Five wrong tries lock it for 15 minutes."
      >
        <div class="fades8">
          <Pins value={at.typed ?? digits} type={type} input={input} />
        </div>
        <div class="pk fades8">
          <button
            type="button"
            class="btn p"
            disabled={digits.length !== 6 && at.typed === undefined}
            onClick={() => {
              backend.act({ do: "set", key: "pin", value: digits }).then(() => {
                go(2);
              }, no);
            }}
          >
            Set the PIN
          </button>
          <button
            type="button"
            class="btn"
            onClick={() => {
              go(2);
            }}
          >
            Skip
          </button>
        </div>
      </Stage>
    );
  if (phone)
    return (
      <Stage
        key="2p"
        {...common}
        clip="confirm"
        title="Let it knock"
        about="DevRex sends a notification when an agent needs you, and stays quiet otherwise."
      >
        <div class="pk fades8">
          <button
            type="button"
            class="btn p"
            onClick={() => {
              backend.act({ do: "pushes" }).then(end, (e: unknown) => {
                toast(e instanceof Error ? e.message : "This browser does not let it");
                end();
              });
            }}
          >
            Allow notifications
          </button>
          <button type="button" class="btn" onClick={end}>
            Not now
          </button>
        </div>
      </Stage>
    );
  return (
    <Stage
      key="2"
      {...common}
      clip="confirm"
      title="Pair your iPhone"
      about="Point its camera at this code."
    >
      <Qr text={link} />
      <div class="pk fades8">
        <button type="button" class="btn" onClick={end}>
          Later
        </button>
      </div>
    </Stage>
  );
}

/** A number that goes from where it was to where it is now, for the ring. */
function useRise(to: number, from: number): number {
  const [at, set] = useState(reduced() ? to : from);
  useEffect(
    () =>
      after(30, () => {
        set(to);
      }),
    [to],
  );
  return at;
}

/** A link as a code for a camera. */
function Qr({ text }: { text: string | undefined }): JSX.Element {
  // Until there is a link, its room is there.
  const code = useMemo(() => encode(text ?? "devbox", { ecc: "M", border: 0 }), [text]);
  const d = useMemo(
    () =>
      code.data
        .flatMap((row, y) =>
          row.flatMap((on, x) => (on ? [`M${String(x)} ${String(y)}h1v1h-1z`] : [])),
        )
        .join(""),
    [code],
  );
  return (
    <div class="qr fades8">
      <svg
        viewBox={`0 0 ${String(code.size)} ${String(code.size)}`}
        role="img"
        aria-label="A code for your iPhone's camera"
        shape-rendering="crispEdges"
      >
        {text === undefined ? null : <path d={d} fill="#14182e" />}
      </svg>
    </div>
  );
}

function Removed(): JSX.Element {
  const { phone } = useUi();
  return (
    <section class="full fades8">
      <div class="big">
        <Mech clip="watch" />
        <h2>This {phone ? "iPhone" : "device"} was removed</h2>
        <p>Sign in again to use DevRex on it.</p>
        <button
          type="button"
          class="btn p"
          style={{ marginTop: "20px" }}
          onClick={() => {
            location.reload();
          }}
        >
          Sign in
        </button>
      </div>
    </section>
  );
}
