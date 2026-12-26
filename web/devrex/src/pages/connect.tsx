import type { JSX } from "preact";
import { useEffect, useRef, useState } from "preact/hooks";
import { useUi } from "../context.ts";
import { Mech } from "../mech/Mech.tsx";
import { after } from "../motion.ts";
import { ICON } from "../ui/icons.tsx";
import { Head, Page } from "../ui/kit.tsx";

/** What the gateway says of a pairing that was begun: where to say yes, and the signs to compare. */
export interface Pairing {
  address: string;
  open: string;
  signs: string;
  state: "waits" | "in" | "no";
}

/** Letting the dashboard's sign-in happen once, for all devices: PRs and runs come from it. */
export function Connect({
  why,
  done,
}: {
  why: "not-connected" | "refused" | "not-dashboard";
  done: () => void;
}): JSX.Element {
  const { backend, toast } = useUi();
  const [at, set] = useState<Pairing>();
  const [is, say] = useState<"ask" | "no" | "gone" | "not" | "in">(
    why === "refused" ? "gone" : why === "not-dashboard" ? "not" : "ask",
  );
  const [address, type] = useState("");
  const sheet = useRef<Window | null>(null);
  useEffect(() => {
    let on = true;
    backend.read<Pairing>("dashboard/pair").then(
      (p) => {
        if (!on) return;
        set(p);
        type((typed) => (typed === "" ? p.address : typed));
      },
      () => undefined,
    );
    return () => {
      on = false;
    };
  }, []);
  const waits = useRef(false);
  const look = (): void => {
    if (waits.current) return;
    waits.current = true;
    const end = Date.now() + 5 * 60_000;
    const step = (): void => {
      backend.read<Pairing>("dashboard/pair").then(
        (p) => {
          if (p.state === "waits" && Date.now() < end) {
            setTimeout(step, 1000);
            return;
          }
          waits.current = false;
          sheet.current?.close();
          say(p.state === "in" ? "in" : "no");
          if (p.state === "in") after(1700, done);
        },
        () => {
          setTimeout(step, 2000);
        },
      );
    };
    step();
  };
  const text = {
    ask: {
      clip: "watch",
      title: "Connect your standards dashboard",
      about: "PRs and runs come from it, through DevRex. You do this once, for good.",
      button: "Connect",
    },
    in: {
      clip: "confirm",
      title: "Connected",
      about: "Your pull requests and runs are on their way.",
      button: "",
    },
    no: {
      clip: "watch",
      title: "It was not let in",
      about: "You pressed Not now on the dashboard. Connect again whenever you like.",
      button: "Connect",
    },
    gone: {
      clip: "alert",
      title: "Connect it again",
      about: "DevRex was removed in the dashboard's settings, or was away for 90 days.",
      button: "Connect",
    },
    not: {
      clip: "fault",
      title: "That is not a standards dashboard",
      about: `${address === "" ? "It" : address} answered with something else. A sign-in in front of it may be covering its API.`,
      button: "Try again",
    },
  } as const;
  const t = text[is];
  return (
    <Page ready shape={null}>
      <Head title="Pull requests" />
      <div class="emp it" key={is}>
        <Mech clip={t.clip} />
        <h2>{t.title}</h2>
        <p>{t.about}</p>
        {t.button === "" ? null : (
          <>
            <label class="adr">
              {ICON.link}
              <input
                value={address}
                aria-label="The dashboard's address"
                autocapitalize="off"
                spellcheck={false}
                onInput={(e) => {
                  type(e.currentTarget.value);
                }}
              />
            </label>
            {is !== "ask" || at === undefined ? null : (
              <p class="cnk">
                It will show <b>{at.signs}</b>
              </p>
            )}
            <button
              type="button"
              class="btn p"
              onClick={() => {
                // Opened in the press itself, or the browser keeps it shut.
                const w = backend.demo ? null : window.open("about:blank", "_blank");
                sheet.current = w;
                backend.act({ do: "set", key: "dashboard.pair", value: address.trim() }).then(
                  ({ id }) => {
                    if (id !== undefined && w !== null) w.location.href = id;
                    look();
                  },
                  (e: unknown) => {
                    w?.close();
                    say("not");
                    toast(e instanceof Error ? e.message : "It did not answer");
                  },
                );
              }}
            >
              {t.button}
            </button>
          </>
        )}
      </div>
    </Page>
  );
}
