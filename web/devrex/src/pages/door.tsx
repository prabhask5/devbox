import type { JSX } from "preact";
import { useState } from "preact/hooks";
import { usePart, useUi } from "../context.ts";
import { lockState, unlock } from "../lock.ts";
import type { ClipName } from "../mech/clips.ts";
import { Mech } from "../mech/Mech.tsx";
import { after, reduced } from "../motion.ts";
import { canPasskey } from "../net/passkey.ts";
import { Dock } from "../ui/dock.tsx";
import { ICON } from "../ui/icons.tsx";
import { Keypad, LEAST, placeOf, useTries } from "../ui/keypad.tsx";
import type { Tried } from "../ui/keypad.tsx";

/** How long the page still stands once it was the right one. */
const OPENS = 1250;

/** The page a passcode opens. It has no words: DevRex in its ring, the dots, the keys, and the other
 * way in where there is one. It sleeps when devbox does, and while that is not known; each digit
 * lights a part of the ring, and it looks at the key that was pressed. */
function Door({
  digits,
  tried,
  busy,
  right,
  passkey,
  send,
}: {
  digits: number;
  tried: Tried;
  busy: boolean;
  right: boolean;
  passkey: (() => void) | undefined;
  send: (passcode: string) => void;
}): JSX.Element {
  const awake = usePart((s) => s.power.state === "awake" || s.power.state === "waking");
  const [typed, types] = useState({ n: 0, key: "" });
  const part = typed.n / digits;
  // Asleep it comes up a notch with each digit, as it does when it wakes.
  const stirs = !awake && typed.n > 0;
  const clip: ClipName = right
    ? "ready"
    : tried.n > 0 && typed.n === 0 && awake
      ? "no"
      : stirs
        ? "boot"
        : awake
          ? "keys"
          : "off";
  return (
    <section class={`full door ${right ? "right" : ""} ${awake || right ? "" : "dark"}`}>
      <div class="view9">
        <div class={`dock ${awake || right ? "" : "standby"}`}>
          <Dock segments={digits} done={right ? 1 : part} />
          <Mech
            clip={clip}
            again={tried.n}
            {...(clip === "boot" ? { progress: part * 0.72 } : {})}
            look={awake && typed.key !== "" ? placeOf(typed.key) : undefined}
          />
        </div>
      </div>
      <Keypad
        {...{ digits, tried, send }}
        busy={busy || right}
        types={(n, key) => {
          if (n > 0 || !right) types({ n, key });
        }}
        under={
          passkey === undefined ? null : (
            <button type="button" class="btn pk9" disabled={busy || right} onClick={passkey}>
              {ICON.passkey}
              Use a passkey
            </button>
          )
        }
      />
    </section>
  );
}

/** Signing in. */
export function SignIn({
  digits,
  wait,
  passkey,
}: {
  digits: number;
  wait: number;
  passkey: boolean;
}): JSX.Element {
  const { backend } = useUi();
  const asleep = usePart((s) => s.power.state === "asleep" || s.power.state === "stopped");
  const { tried, busy, send } = useTries(wait);
  const [right, is] = useState(false);
  const open = (): void => {
    is(true);
    // Signing in wakes both of them.
    if (asleep) void backend.act({ do: "wake" }).catch(() => undefined);
    after(reduced() ? 0 : OPENS, () => {
      void backend.act({ do: "in" });
    });
  };
  return (
    <Door
      {...{ tried, busy, right }}
      digits={digits === 0 ? LEAST : digits}
      send={(passcode) => {
        send(() => backend.act({ do: "sign-in", how: "passcode", passcode }).then(open));
      }}
      passkey={
        passkey && canPasskey()
          ? (): void => {
              send(() => backend.act({ do: "sign-in", how: "passkey" }).then(open));
            }
          : undefined
      }
    />
  );
}

/** The lock of this device, over everything. It looks at the passcode itself, so that it opens with
 * no signal; one that was changed on another device it asks the server about. */
export function Locked({ open }: { open: () => void }): JSX.Element {
  const { backend } = useUi();
  const kept = lockState();
  const { tried, busy, send } = useTries(Math.max(0, ((kept?.until ?? 0) - Date.now()) / 1000));
  const [right, is] = useState(false);
  const opens = (): void => {
    is(true);
    after(reduced() ? 0 : OPENS, open);
  };
  return (
    <Door
      {...{ tried, busy, right }}
      digits={kept?.digits ?? LEAST}
      send={(passcode) => {
        send(() =>
          unlock(passcode, (code) => backend.act({ do: "passcode-check", passcode: code })).then(
            opens,
          ),
        );
      }}
      passkey={
        kept?.passkey === true && canPasskey()
          ? (): void => {
              send(() => backend.act({ do: "sign-in", how: "passkey" }).then(opens));
            }
          : undefined
      }
    />
  );
}
