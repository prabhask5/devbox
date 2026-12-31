import type { ComponentChildren, JSX } from "preact";
import { useEffect, useMemo, useState } from "preact/hooks";
import { encode } from "uqr";
import { usePart, useUi } from "../context.ts";
import type { ClipName } from "../mech/clips.ts";
import { Mech } from "../mech/Mech.tsx";
import { Scene } from "../mech/Scene.tsx";
import { after, reduced } from "../motion.ts";
import { canPasskey } from "../net/passkey.ts";
import type { Gate as At } from "../types.ts";
import { Dock } from "../ui/dock.tsx";
import { Eyes } from "../ui/eyes.tsx";
import { ICON } from "../ui/icons.tsx";
import { useChoice } from "../ui/keypad.tsx";
import { Copy } from "../ui/copy.tsx";
import { say } from "../ui/slip.tsx";
import { SignIn } from "./door.tsx";
import { Stage } from "./stages.tsx";

/** What stands before the app: no passcode yet, signed out, the first run, or somebody who is in and
 * has none yet. */
export function Gate({ at }: { at: At }): JSX.Element {
  switch (at.is) {
    case "setup":
      return <Setup />;
    case "first":
      return <First />;
    case "choose":
      return <First later />;
    case "removed":
    case "out":
      return <Out at={at} />;
  }
}

function Out({ at }: { at: Extract<At, { is: "out" | "removed" }> }): JSX.Element {
  const link = usePart((s) => s.link);
  useEffect(() => {
    if (at.is === "removed")
      say({
        text: "You are signed out.",
        about: "Sign in to go on.",
        ms: 6000,
        mood: "sleep",
        key: "out",
      });
  }, [at.is]);
  useEffect(() => {
    if (link !== undefined)
      say({ text: "That link did not work.", about: link, closes: true, mood: "bad", key: "link" });
  }, [link]);
  return <SignIn digits={at.digits ?? 0} wait={at.wait ?? 0} passkey={at.passkey === true} />;
}

function Setup(): JSX.Element {
  const link = usePart((s) => s.link);
  return (
    <Stage
      look="standby"
      clip="off"
      title="Choose your passcode"
      about={
        link ??
        "A passcode opens DevRex, and there is none yet. Run this on your server and open the link it prints."
      }
    >
      <Copy text="devbox passcode" class="cmdl" />
    </Stage>
  );
}

/** The mascot on one side and what is asked for on the other; on a phone one above the other. */
function Side({
  done,
  clip,
  again = 0,
  children,
}: {
  done: number;
  clip: ClipName;
  again?: number;
  children: ComponentChildren;
}): JSX.Element {
  return (
    <section class="full door asks">
      <div class="view9">
        <div class="dock">
          <Dock segments={3} done={done} />
          <Mech clip={clip} again={again} />
        </div>
      </div>
      <div class="ask9">{children}</div>
    </section>
  );
}

/** The first run, a third of the ring for each step: a passcode, a passkey, and the phone. Who was in
 * before with a passkey alone is asked for a passcode once, and for nothing else. */
function First({ later = false }: { later?: boolean }): JSX.Element {
  const { backend, phone, refused } = useUi();
  const [step, go] = useState<"code" | "key" | "phone">("code");
  const [link, find] = useState<string>();
  const [busy, set] = useState(false);
  const end = (): void => {
    void backend.act({ do: "in" });
  };
  const next = (): void => {
    if (later) end();
    else if (step === "code" && canPasskey()) go("key");
    else go("phone");
  };
  const choice = useChoice({
    was: false,
    digits: 0,
    check: () => Promise.resolve(),
    keep: (passcode) => backend.act({ do: "passcode", passcode }).then(next),
  });
  useEffect(() => {
    if (step === "phone" && !phone && link === undefined)
      backend.act({ do: "device-add" }).then(
        ({ url }) => {
          find(url);
        },
        () => {
          refused();
        },
      );
  }, [step]);
  const at = { code: 0, key: 1, phone: 2 }[step];
  const typed =
    step === "code" ? (choice.typed / choice.of) * 0.5 + (choice.step === "again" ? 0.5 : 0) : 0;
  const done = useRise((at + (step === "code" ? typed : 0.12)) / 3, at / 3);
  if (step === "code")
    return (
      <Side done={done} clip={choice.step === "again" ? "confirm" : "watch"}>
        <h2>{choice.title}</h2>
        <p>{choice.about}</p>
        {choice.pad}
        {later ? (
          <button
            type="button"
            class="lnk"
            onClick={() => {
              void backend.act({ do: "passcode-later" });
              end();
            }}
          >
            Not now
          </button>
        ) : null}
      </Side>
    );
  if (step === "key")
    return (
      <section class="full offer9">
        <Scene name="key" />
        <h2>Add a passkey?</h2>
        <p>
          Then Face ID or Touch ID opens DevRex here. Your passcode goes on working, on every
          device.
        </p>
        <div class="pk">
          <button
            type="button"
            class="btn p"
            disabled={busy}
            onClick={() => {
              set(true);
              backend.act({ do: "passkey-make" }).then(next, () => {
                set(false);
                refused();
              });
            }}
          >
            {busy ? <Eyes mood="work" /> : ICON.passkey}
            Add a passkey
          </button>
          <button type="button" class="btn" onClick={next}>
            Not now
          </button>
          <small>You can add one later, in Settings under Passcode.</small>
        </div>
      </section>
    );
  if (phone)
    return (
      <Side done={done} clip="alert">
        <h2>Let it knock</h2>
        <p>DevRex sends a notification when an agent needs you, and when devbox sleeps or wakes.</p>
        <div class="pk">
          <button
            type="button"
            class="btn p"
            onClick={() => {
              backend.act({ do: "pushes", on: true }).then(end, () => {
                refused();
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
      </Side>
    );
  return (
    <Side done={done} clip="confirm">
      <h2>Pair your iPhone</h2>
      <p>Point its camera at this code.</p>
      <Qr text={link} />
      <div class="pk">
        <button type="button" class="btn" onClick={end}>
          Later
        </button>
      </div>
    </Side>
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
export function Qr({ text }: { text: string | undefined }): JSX.Element {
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
    <div class="qr">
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
