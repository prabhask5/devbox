import type { JSX } from "preact";
import { useEffect, useState } from "preact/hooks";
import { usePart, useUi } from "../context.ts";
import { AGENT } from "../text.ts";
import type { Settings as All, When } from "../types.ts";
import { Avatar } from "../ui/icons.tsx";
import { Choice, Head, Page, Section, ShapeHead, Switch } from "../ui/kit.tsx";
import { ListShape } from "./history.tsx";

const TABS = [
  "Notifications",
  "Agents",
  "Devices",
  "devbox",
  "Repositories",
  "Terminal keys",
  "Look",
  "Demo",
] as const;
type Tab = (typeof TABS)[number];
const WHEN: { value: When; label: string }[] = [
  { value: "now", label: "At once" },
  { value: "batched", label: "Batched" },
  { value: "off", label: "Off" },
];
const LOOK = [
  { value: "system", label: "Like the system" },
  { value: "night", label: "Night" },
  { value: "day", label: "Day" },
] as const;

export function Settings(): JSX.Element {
  const { phone, backend } = useUi();
  const all = usePart((s) => s.settings);
  const [tab, open] = useState<Tab>("Notifications");
  useEffect(() => {
    backend.need("settings");
  }, []);
  const at = TABS.indexOf(tab);
  return (
    <Page
      ready={all !== undefined}
      shape={
        <>
          <ShapeHead />
          <ListShape />
        </>
      }
    >
      <Head title="Settings" {...(phone ? { back: { to: "/", label: "Home" } } : {})} />
      {all === undefined ? null : phone ? (
        <div>
          {TABS.map((t) => (
            <Part key={t} tab={t} all={all} />
          ))}
        </div>
      ) : (
        <div class="set2">
          <nav class="snav it">
            {TABS.map((t) => (
              <button
                key={t}
                type="button"
                aria-current={t === tab}
                onClick={() => {
                  open(t);
                }}
              >
                {t}
              </button>
            ))}
          </nav>
          {/* The one chosen, and what comes after it, as far as the page goes. */}
          <div class="parts">
            {TABS.slice(at, at === 0 ? 3 : at + 1).map((t) => (
              <Part key={t} tab={t} all={all} />
            ))}
          </div>
        </div>
      )}
    </Page>
  );
}

const Row = ({
  title,
  about,
  children,
}: {
  title: string;
  about: string;
  children?: JSX.Element | JSX.Element[] | string;
}): JSX.Element => (
  <div class="srow">
    <div>
      <b>{title}</b>
      <small>{about}</small>
    </div>
    {children}
  </div>
);

function Part({ tab, all }: { tab: Tab; all: All }): JSX.Element {
  const { backend, toast, store } = useUi();
  const set = (key: string, value: unknown, change: Partial<All>, said: string): void => {
    const had = store.state.settings;
    store.set({ settings: { ...all, ...change } });
    backend.act({ do: "set", key, value }).then(
      () => {
        toast(said, { tick: true, ms: 2000 });
      },
      () => {
        if (had !== undefined) store.set({ settings: had });
        toast("It was not saved");
      },
    );
  };
  const when = (key: "needs" | "system", title: string, about: string): JSX.Element => (
    <Row title={title} about={about}>
      <Choice<When>
        options={WHEN}
        value={all.notify[key]}
        pick={(v) => {
          set(
            `notify.${key}`,
            v,
            { notify: { ...all.notify, [key]: v } },
            `Saved. ${title}: ${WHEN.find((w) => w.value === v)?.label.toLowerCase() ?? ""}`,
          );
        }}
      />
    </Row>
  );
  const rows = (): JSX.Element => {
    switch (tab) {
      case "Notifications":
        return (
          <>
            {when("needs", "Needs you", "An agent asks, or stops for you")}
            {when("system", "System", "devbox full, usage limits, new sign-ins")}
            <Row
              title="Quiet hours"
              about={`${all.quiet.from} to ${all.quiet.to}. Needs you still rings`}
            >
              <Switch
                label="Quiet hours"
                on={all.quiet.on}
                set={(on) => {
                  set(
                    "quiet.on",
                    on,
                    { quiet: { ...all.quiet, on } },
                    `Saved. Quiet hours are ${on ? "on" : "off"}`,
                  );
                }}
              />
            </Row>
          </>
        );
      case "Agents":
        return (
          <>
            {all.agents.map((a) => (
              <div class="srow g" key={a.kind}>
                <Avatar kind={a.kind} />
                <div>
                  <b>{AGENT[a.kind]}</b>
                  <small>
                    {a.signedIn
                      ? `Signed in${a.plan === undefined ? "" : `, ${a.plan}`}`
                      : "Not signed in"}
                  </small>
                </div>
                <button
                  type="button"
                  class={`btn ${a.signedIn ? "" : "p"}`}
                  onClick={() => {
                    void backend.act({
                      do: "set",
                      key: `agent.${a.kind}`,
                      value: a.signedIn ? "manage" : "signin",
                    });
                  }}
                >
                  {a.signedIn ? "Manage" : "Sign in"}
                </button>
              </div>
            ))}
          </>
        );
      case "Devices":
        return (
          <>
            {all.devices.map((d) => (
              <Row key={d.id} title={d.name} about={`${d.how}${d.here ? ", this device" : ""}`}>
                {d.here ? (
                  ""
                ) : (
                  <button
                    type="button"
                    class="btn"
                    onClick={() => {
                      set(
                        "device.remove",
                        d.id,
                        { devices: all.devices.filter((x) => x.id !== d.id) },
                        `${d.name} was removed`,
                      );
                    }}
                  >
                    Remove
                  </button>
                )}
              </Row>
            ))}
          </>
        );
      case "devbox":
        return (
          <Row
            title="Sleep"
            about="5 minutes after the last agent stops, with a warning a minute before"
          />
        );
      case "Repositories":
        return (
          <>
            {all.repos.map((r) => (
              <Row key={r.name} title={r.name} about={r.state} />
            ))}
          </>
        );
      case "Terminal keys":
        return <Row title="The row of keys" about={all.keys.join("  ")} />;
      case "Look":
        return (
          <Row title="Night and day" about="Night is DevRex's own; day is there for the sun">
            <Choice
              options={LOOK}
              value={all.look}
              pick={(look) => {
                set("look", look, { look }, "Saved");
              }}
            />
          </Row>
        );
      case "Demo":
        return (
          <Row
            title="Demo"
            about="Everything DevRex can look like, with invented work. Nothing in it reaches devbox"
          >
            <a class="btn" href="/demo">
              Open the demo
            </a>
          </Row>
        );
    }
  };
  return (
    <>
      <Section>{tab}</Section>
      <div class="card it">{rows()}</div>
    </>
  );
}
