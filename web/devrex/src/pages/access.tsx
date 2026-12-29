// Who may open DevRex: the passcode with its passkeys and the lock, the devices, the API's tokens.
import type { JSX } from "preact";
import { useEffect, useState } from "preact/hooks";
import { useNow, usePart, useUi } from "../context.ts";
import type { Ui } from "../context.ts";
import { dropLock, keepLock, lockAfter, lockKnows, useLock } from "../lock.ts";
import { Mech } from "../mech/Mech.tsx";
import { Scene } from "../mech/Scene.tsx";
import { usePresence } from "../motion.ts";
import { canPasskey } from "../net/passkey.ts";
import { day, plural, when } from "../text.ts";
import type { Device, Settings } from "../types.ts";
import { Copy } from "../ui/copy.tsx";
import { Empty } from "../ui/empty.tsx";
import { Eyes } from "../ui/eyes.tsx";
import { ICON } from "../ui/icons.tsx";
import { Keypad, placeOf, useChoice, useTries } from "../ui/keypad.tsx";
import { Card, Choose, Row } from "../ui/rows.tsx";
import { Qr } from "./gate.tsx";

/** "today", "yesterday", "3 December". */
const on = (t: number, now: number): string => {
  const d = day(t, now);
  if (d === "Today" || d === "Yesterday") return d.toLowerCase();
  return new Date(t).toLocaleDateString("en-GB", { day: "numeric", month: "long" });
};

const AFTER: [string, string][] = [
  ["0", "At once"],
  ["1", "One minute"],
  ["5", "Five minutes"],
  ["60", "One hour"],
];
const afterOf = (n: number): string =>
  (AFTER.find(([v]) => v === String(n))?.[1] ?? "Five minutes").toLowerCase();

/** The mascot over a keypad, looking at the key that was pressed. */
function Pad({
  title,
  about,
  pad,
  look,
}: {
  title: string;
  about: string;
  pad: JSX.Element;
  look: string;
}): JSX.Element {
  return (
    <div class="pad9">
      <div class="port9">
        <Mech clip="keys" look={look === "" ? undefined : placeOf(look)} />
      </div>
      <h3>{title}</h3>
      <p class="sub2">{about}</p>
      {pad}
    </div>
  );
}

function ChangeIt({ all, close }: { all: Settings; close: () => void }): JSX.Element {
  const { backend, toast } = useUi();
  const lock = useLock();
  const choice = useChoice({
    was: all.passcode,
    digits: all.digits,
    check: (passcode) => backend.act({ do: "passcode-check", passcode }),
    keep: async (passcode, was) => {
      await backend.act({ do: "passcode", passcode, ...(was === undefined ? {} : { was }) });
      if (lock !== undefined) await keepLock(lock, passcode);
      close();
      toast("The new passcode works now", { about: "On every device, from the next time." });
    },
  });
  return <Pad title={choice.title} about={choice.about} pad={choice.pad} look="" />;
}
const changePasscode = (ui: Ui, all: Settings): void => {
  ui.sheet((close) => <ChangeIt all={all} close={close} />, "Passcode", 400);
};

function SwitchOn({ all, close }: { all: Settings; close: () => void }): JSX.Element {
  const { backend, toast } = useUi();
  const { tried, busy, send } = useTries();
  const [key, press] = useState("");
  return (
    <Pad
      title="Your passcode"
      about="This device keeps what it needs to ask for it, also with no signal."
      look={key}
      pad={
        <Keypad
          {...{ tried, busy }}
          digits={all.digits}
          types={(_, k) => {
            press(k);
          }}
          send={(code) => {
            send(async () => {
              await backend.act({ do: "passcode-check", passcode: code });
              await keepLock(5, code);
              lockKnows(all.passkeys.length > 0 && canPasskey());
              close();
              toast("The lock is on", { about: "It asks after five minutes away." });
            });
          }}
        />
      }
    />
  );
}

/** Switches the lock of this device: on with the passcode, off at once. */
export function setLock(ui: Ui, all: Settings, on: boolean): void {
  if (!on) {
    dropLock();
    ui.toast("The lock is off");
  } else if (!all.passcode) changePasscode(ui, all);
  else ui.sheet((close) => <SwitchOn all={all} close={close} />, "Lock", 400);
}

export function Passcode({ all }: { all: Settings }): JSX.Element {
  const ui = useUi();
  const { backend, toast, refused, ask } = ui;
  const now = useNow();
  const lock = useLock();
  const [busy, set] = useState(false);
  const keys = usePresence(all.passkeys, (p) => p.id);
  const known = all.passkeys.length > 0 && canPasskey();
  useEffect(() => {
    lockKnows(known);
  }, [known]);
  return (
    <>
      <Card>
        <Row
          title={all.passcode ? "Change it" : "Choose one"}
          about="6 to 12 digits. It asks for the one you have first."
          press={() => {
            changePasscode(ui, all);
          }}
        />
        <Row title="Ask for it" about="When you come back after" local>
          {lock === undefined ? (
            <button
              type="button"
              class="btn"
              onClick={() => {
                setLock(ui, all, true);
              }}
            >
              Off
            </button>
          ) : (
            <Choose
              name="Ask for it"
              value={String(lock)}
              options={AFTER}
              set={(v) => {
                lockAfter(Number(v));
              }}
            />
          )}
        </Row>
      </Card>
      <Card title="Passkeys">
        {all.passkeys.length === 0 && keys.length === 0 ? (
          <Empty
            small
            scene="key"
            title="No passkey yet"
            about="Your face or finger opens DevRex then."
          />
        ) : (
          keys.map(({ item: p, is }) => (
            <Row
              key={p.id}
              of={is}
              title={p.name}
              about={`Added ${on(p.made, now)}, ${p.seen === 0 ? "never used" : `used ${when(now - p.seen, p.seen)}`}`}
            >
              <button
                type="button"
                class="btn"
                onClick={() => {
                  ask({
                    title: `Remove the passkey of ${p.name}?`,
                    about: "It opens DevRex no more. Your passcode goes on working.",
                    verb: "Remove it",
                    do: () => backend.act({ do: "passkey-drop", id: p.id }),
                  });
                }}
              >
                Remove
              </button>
            </Row>
          ))
        )}
      </Card>
      <button
        type="button"
        class="btn wide it"
        disabled={busy || !canPasskey()}
        onClick={() => {
          set(true);
          backend.act({ do: "passkey-make" }).then(
            () => {
              set(false);
              toast("The passkey was added");
            },
            () => {
              set(false);
              refused();
            },
          );
        }}
      >
        {busy ? <Eyes mood="work" /> : ICON.plus}
        Add a passkey
      </button>
      <p class="note2 it">
        Face ID, Touch ID or a security key. A passkey is optional: the passcode always works too.
      </p>
      <p class="note2 it">
        Forgotten your passcode? Run <code>devbox passcode</code> on the server for a new link.
      </p>
    </>
  );
}

const SIGN = { phone: ICON.phone, tablet: ICON.phone, computer: ICON.mac } as const;

export function Devices({ all }: { all: Settings }): JSX.Element {
  const { backend, ask, sheet } = useUi();
  const now = useNow();
  const list = usePresence(all.devices, (d) => d.id);
  const out = (d: Device): void => {
    ask({
      title: `Sign out ${d.name}?`,
      about: "It asks for the passcode the next time, and forgets what it kept.",
      verb: "Sign it out",
      do: () => backend.act({ do: "device-out", id: d.id }),
    });
  };
  return (
    <>
      <Card>
        {list.map(({ item: d, is }) => (
          <Row
            key={d.id}
            of={is}
            icon={SIGN[d.kind]}
            title={d.name}
            about={d.here ? "Here now" : `Last seen ${when(now - d.seen, d.seen)}`}
          >
            {d.here ? (
              <em class="here9">This one</em>
            ) : (
              <button
                type="button"
                class="btn"
                onClick={() => {
                  out(d);
                }}
              >
                Sign out
              </button>
            )}
          </Row>
        ))}
      </Card>
      <div class="two9 it">
        <button
          type="button"
          class="btn"
          data-local
          onClick={() => {
            ask({
              title: "Sign out here?",
              about: "What this device keeps of your server is deleted.",
              verb: "Sign out",
              do: () => backend.act({ do: "sign-out" }),
            });
          }}
        >
          Sign out here
        </button>
        <button
          type="button"
          class="btn"
          onClick={() => {
            ask({
              title: "Sign out everywhere?",
              about: "Every device asks for the passcode again, this one too.",
              verb: "Sign out",
              do: () => backend.act({ do: "sign-out-all" }),
            });
          }}
        >
          Sign out everywhere
        </button>
      </div>
      <p class="note2 it">Tokens go on working. Stop them under API tokens.</p>
      <button
        type="button"
        class="btn wide it"
        onClick={() => {
          sheet((close) => <AddDevice close={close} />, "Add a device", 420);
        }}
      >
        {ICON.plus}Add a device
      </button>
    </>
  );
}

/** A link that signs one more device in, once. */
function AddDevice({ close }: { close: () => void }): JSX.Element {
  const { backend, refused } = useUi();
  const [url, know] = useState<string>();
  useEffect(() => {
    backend.act({ do: "device-add" }).then(
      (d) => {
        know(d.url);
      },
      () => {
        close();
        refused();
      },
    );
  }, []);
  return (
    <div class="pad9">
      <Scene name="devices" class="low9" />
      <h3>Add a device</h3>
      <p class="sub2">
        Point its camera at this code, or open the link on it. It works once, for ten minutes.
      </p>
      <Qr text={url} />
      {url === undefined ? <Eyes mood="work" /> : <Copy text={url} />}
      <button type="button" class="btn wide" onClick={close}>
        Done
      </button>
    </div>
  );
}

export function Tokens({ all }: { all: Settings }): JSX.Element {
  const { backend, ask, refused } = useUi();
  const now = useNow();
  const [name, type] = useState("");
  const [made, show] = useState<{ token: string; url: string; name: string }>();
  const [busy, set] = useState(false);
  const list = usePresence(all.tokens, (t) => t.id);
  const make = (): void => {
    const what = name.trim() === "" ? "iPhone app" : name.trim();
    set(true);
    backend.act({ do: "token-make", name: what }).then(
      ({ id, url }) => {
        set(false);
        type("");
        show({ token: id ?? "", url: url ?? location.origin, name: what });
      },
      () => {
        set(false);
        refused();
      },
    );
  };
  return (
    <>
      {made === undefined ? null : (
        <div class="card tk9 drop" key={made.token}>
          <Scene name="ticket" />
          <b>For {made.name === "iPhone app" ? "the iPhone app" : made.name}</b>
          <p>Type both into the app once. The token is shown only now.</p>
          <span>Address</span>
          <Copy text={made.url} label="Copy the address" />
          <span>Token</span>
          <Copy text={made.token} label="Copy the token" />
        </div>
      )}
      {all.tokens.length === 0 && list.length === 0 ? (
        made === undefined ? (
          <Empty
            small
            scene="ticket"
            title="No token yet"
            about="Make one, and an app or a script can talk to your devbox."
          />
        ) : null
      ) : (
        <Card>
          {list.map(({ item: t, is }) => (
            <Row
              key={t.id}
              of={is}
              title={t.name}
              about={`${t.start}…, ${t.seen === undefined || t.seen === 0 ? "never used" : `used ${when(now - t.seen, t.seen)}`}`}
            >
              <button
                type="button"
                class="btn"
                onClick={() => {
                  ask({
                    title: `Stop the token of ${t.name}?`,
                    about: "What uses it is cut off at once. This cannot be undone.",
                    verb: "Stop it",
                    do: () => backend.act({ do: "token-stop", id: t.id }),
                  });
                }}
              >
                Stop it
              </button>
            </Row>
          ))}
        </Card>
      )}
      <form
        class="it"
        onSubmit={(e) => {
          e.preventDefault();
          make();
        }}
      >
        <label class="box9">
          <span>What is the new one for?</span>
          <input
            value={name}
            maxLength={60}
            placeholder="iPhone app"
            onInput={(e) => {
              type(e.currentTarget.value);
            }}
          />
        </label>
        <button type="submit" class="btn p wide" disabled={busy}>
          {busy ? <Eyes mood="work" /> : null}
          Make a token
        </button>
      </form>
    </>
  );
}

/** What the list of Settings says of these pages. */
export function useAccess(all: Settings): { lock: string; devices: string; tokens: string } {
  const lock = useLock();
  const others = all.devices.filter((d) => !d.here).length;
  usePart((s) => s.settings);
  return {
    lock:
      lock === undefined
        ? "Asks for your passcode after five minutes away."
        : `Asks for your passcode ${lock === 0 ? "at once" : `after ${afterOf(lock)} away`}.`,
    devices:
      others === 0 ? "This one" : `This one and ${String(others)} ${plural(others, "other")}`,
    tokens: all.tokens.length === 0 ? "None" : `${String(all.tokens.length)} in use`,
  };
}
