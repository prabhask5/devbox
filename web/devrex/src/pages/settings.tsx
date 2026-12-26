import type { ComponentChildren, JSX } from "preact";
import { useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";
import { useNow, usePart, useUi } from "../context.ts";
import { AGENT, gib, plural, span, wholeGib } from "../text.ts";
import type { AgentKind, Settings as All, When } from "../types.ts";
import { Avatar, Dot, ICON } from "../ui/icons.tsx";
import { Choice, Head, Page, ShapeHead, Switch } from "../ui/kit.tsx";
import { ListShape } from "./history.tsx";
import { useAsk } from "./sheets.tsx";

const SECTIONS = [
  { id: "notifications", name: "Notifications", icon: ICON.clock },
  { id: "agents", name: "Agents", icon: ICON.sessions },
  { id: "connections", name: "Connections", icon: ICON.plug },
  { id: "mac", name: "Your Mac", icon: ICON.mac },
  { id: "machines", name: "Machines", icon: ICON.cloud },
  { id: "repositories", name: "Repositories", icon: ICON.branch },
  { id: "devices", name: "Devices", icon: ICON.key },
  { id: "devbox", name: "devbox", icon: ICON.bolt },
  { id: "keys", name: "Terminal keys", icon: ICON.command },
  { id: "demo", name: "Demo", icon: ICON.image },
] as const;
type Id = (typeof SECTIONS)[number]["id"];
const WHEN: { value: When; label: string }[] = [
  { value: "now", label: "At once" },
  { value: "batched", label: "Batched" },
  { value: "off", label: "Off" },
];
const whenOf = (w: When): string => WHEN.find((x) => x.value === w)?.label ?? "";

/** What is said when a server's own sign-in page came back without letting DevRex in. */
export const REFUSED = "It did not let DevRex in. Sign in again from here";

export function Settings({ at }: { at?: string }): JSX.Element {
  const { phone, backend, go, toast } = useUi();
  const all = usePart((s) => s.settings);
  useEffect(() => backend.need("settings"), []);
  useEffect(() => {
    if (location.search !== "?refused") return;
    history.replaceState(history.state, "", location.pathname);
    toast(REFUSED);
  }, []);
  const section = SECTIONS.find((s) => s.id === at) ?? (phone ? undefined : SECTIONS[0]);
  const shape = (
    <>
      <ShapeHead />
      <ListShape />
    </>
  );
  if (phone) {
    return (
      <Page ready={all !== undefined} shape={shape}>
        <Head
          title={section?.name ?? "Settings"}
          back={
            section === undefined
              ? { to: "/", label: "Home" }
              : { to: "/settings", label: "Settings" }
          }
        />
        {all === undefined ? null : section === undefined ? (
          <div class="card it">
            {SECTIONS.map((s) => (
              <button
                type="button"
                class="srow g plain"
                key={s.id}
                onClick={() => {
                  go(`/settings/${s.id}`, "push");
                }}
              >
                <span class="av tm">{s.icon}</span>
                <span>
                  <b>{s.name}</b>
                </span>
                <span class="val">
                  {brief(s.id, all)} {ICON.forward}
                </span>
              </button>
            ))}
          </div>
        ) : (
          <div class="only8">
            <Part id={section.id} all={all} />
          </div>
        )}
      </Page>
    );
  }
  return (
    <Page ready={all !== undefined} shape={shape}>
      <Head title="Settings" />
      {all === undefined || section === undefined ? null : (
        <div class="set2">
          <nav class="snav it" aria-label="Settings">
            {SECTIONS.map((s) => (
              <button
                key={s.id}
                type="button"
                aria-current={s.id === section.id}
                onClick={() => {
                  go(`/settings/${s.id}`, "still");
                }}
              >
                {s.name}
              </button>
            ))}
          </nav>
          <div class="parts in8" key={section.id}>
            <Part id={section.id} all={all} />
          </div>
        </div>
      )}
    </Page>
  );
}

/** What the phone's list says of a section. */
function brief(id: Id, all: All): string {
  const inn = all.agents.filter((a) => a.signedIn).length;
  switch (id) {
    case "notifications":
      return `Needs you, ${whenOf(all.notify.needs).toLowerCase()}`;
    case "agents":
      return `${String(inn)} of ${String(all.agents.length)} signed in`;
    case "connections":
      return String(all.connections.length);
    case "mac":
      return all.mac === undefined ? "None" : all.mac.connected ? "Connected" : "Away";
    case "machines":
      return minutes(all);
    case "repositories":
      return `${String(all.repos.length)}${all.repos.some((r) => r.kept === true) ? "" : ", all current"}`;
    case "devices":
      return String(all.devices.length);
    case "devbox":
      return all.version;
    case "keys":
      return String(all.keys.length);
    case "demo":
      return "";
  }
}
const minutes = (all: All): string =>
  `${String(all.machines.used)} of ${all.machines.free.toLocaleString("en-GB")} min`;

const Row = ({
  title,
  about,
  children,
  icon,
}: {
  title: string;
  about?: ComponentChildren;
  children?: ComponentChildren;
  icon?: JSX.Element;
}): JSX.Element => (
  <div class={`srow ${icon === undefined ? "" : "g"}`}>
    {icon === undefined ? null : <span class="av tm">{icon}</span>}
    <div>
      <b>{title}</b>
      {about === undefined ? null : <small>{about}</small>}
    </div>
    {children}
  </div>
);
const Card = ({
  title,
  children,
  note,
}: {
  title: string;
  children: ComponentChildren;
  note?: string;
}): JSX.Element => (
  <>
    <h2 class="sec it">{title}</h2>
    <div class="card it">{children}</div>
    {note === undefined ? null : <p class="note2 it">{note}</p>}
  </>
);
const Btn = ({
  children,
  press,
  kind = "",
  off = false,
}: {
  children: ComponentChildren;
  press: () => void;
  kind?: string;
  off?: boolean;
}): JSX.Element => (
  <button type="button" class={`btn ${kind}`} disabled={off} onClick={press}>
    {children}
  </button>
);

function Part({ id, all }: { id: Id; all: All }): JSX.Element {
  const ui = useUi();
  const { backend, toast, store, phone, sheet, go } = ui;
  const now = useNow();
  const ask = useAsk();
  // What is chosen shows at once, and is put back when devbox does not take it.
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
  const open = (key: string, value: unknown): void => {
    backend.act({ do: "set", key, value }).then(
      ({ id: to }) => {
        // An agent signs in in a terminal of its own; a connection on its own page, which comes back.
        if (to?.startsWith("/") === true) go(to, "push");
        else if (to !== undefined) location.assign(to);
      },
      (e: unknown) => {
        toast(e instanceof Error ? e.message : "devbox did not answer");
      },
    );
  };
  switch (id) {
    case "notifications": {
      const when = (key: "needs" | "ci" | "system", title: string, about: string): JSX.Element => {
        const choose = (v: When): void => {
          set(
            `notify.${key}`,
            v,
            { notify: { ...all.notify, [key]: v } },
            `Saved. ${title}: ${whenOf(v).toLowerCase()}`,
          );
        };
        return (
          <Row title={title} about={about}>
            {phone ? (
              <Pick
                name={title}
                value={all.notify[key]}
                options={WHEN.map((w): [string, string] => [w.value, w.label])}
                set={(v) => {
                  choose(v as When);
                }}
                more
              />
            ) : (
              <Choice<When> options={WHEN} value={all.notify[key]} pick={choose} />
            )}
          </Row>
        );
      };
      const { quiet } = all;
      return (
        <Card title="Notifications">
          {when("needs", "Needs you", "An agent asks, or stops for you")}
          {phone ? when("ci", "CI", "After the second failure") : null}
          {when("system", "System", "devbox full, usage limits, new sign-ins")}
          <Row
            title="Quiet hours"
            about={
              <>
                <Time
                  value={quiet.from}
                  name="From"
                  set={(from) => {
                    set("quiet.from", from, { quiet: { ...quiet, from } }, "Saved");
                  }}
                />{" "}
                to{" "}
                <Time
                  value={quiet.to}
                  name="To"
                  set={(to) => {
                    set("quiet.to", to, { quiet: { ...quiet, to } }, "Saved");
                  }}
                />
                . Needs you still rings
              </>
            }
          >
            <Switch
              label="Quiet hours"
              on={quiet.on}
              set={(on) => {
                set(
                  "quiet.on",
                  on,
                  { quiet: { ...quiet, on } },
                  `Saved. Quiet hours are ${on ? "on" : "off"}`,
                );
              }}
            />
          </Row>
        </Card>
      );
    }
    case "agents": {
      const kind = all.start.agent === "last" ? "cc" : all.start.agent;
      const models = all.agents.find((a) => a.kind === kind)?.models ?? [];
      return (
        <>
          <Card title="Agents">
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
                <Btn
                  kind={a.signedIn ? "" : "p"}
                  press={() => {
                    open(`agent.${a.kind}`, a.signedIn ? "manage" : "signin");
                  }}
                >
                  {a.signedIn ? "Manage" : "Sign in"}
                </Btn>
              </div>
            ))}
          </Card>
          <Card
            title="New sessions start with"
            note="Agents may do anything inside devbox without asking. devbox itself is the wall around them."
          >
            <Row title="Agent">
              <Pick
                name="Agent"
                value={all.start.agent}
                options={[
                  ["last", "The last one used"],
                  ...all.agents.map((a): [string, string] => [a.kind, AGENT[a.kind]]),
                ]}
                set={(v) => {
                  set(
                    "start.agent",
                    v,
                    { start: { ...all.start, agent: v as AgentKind | "last" } },
                    "Saved",
                  );
                }}
              />
            </Row>
            <Row title="Model and effort" about="Kept for each agent">
              <Pick
                name="Model and effort"
                value={`${all.start.model}, ${all.start.effort.toLowerCase()}`}
                options={models.flatMap((m) =>
                  (m.efforts.length === 0 ? [""] : m.efforts).map((e): [string, string] => {
                    const v = e === "" ? m.name : `${m.name}, ${e.toLowerCase()}`;
                    return [v, v];
                  }),
                )}
                set={(v) => {
                  const [model = "", effort = ""] = v.split(", ");
                  const said = effort.charAt(0).toUpperCase() + effort.slice(1);
                  set("start.model", v, { start: { ...all.start, model, effort: said } }, "Saved");
                }}
              />
            </Row>
          </Card>
        </>
      );
    }
    case "connections":
      return (
        <>
          <Card
            title="Connections"
            note="Every agent gets the same connections, in every new session."
          >
            {all.connections.map((c) => (
              <Row
                key={c.id}
                title={c.name}
                icon={c.builtIn === undefined ? ICON.plug : ICON.branch}
                about={c.builtIn ?? (c.state === "in" ? "Signed in as you" : "Sign-in ran out")}
              >
                {c.builtIn !== undefined ? (
                  <span class="val">All agents</span>
                ) : c.state === "in" ? (
                  <Btn
                    press={() => {
                      set(
                        "connection.remove",
                        c.id,
                        { connections: all.connections.filter((x) => x.id !== c.id) },
                        `${c.name} was removed`,
                      );
                    }}
                  >
                    Remove
                  </Btn>
                ) : (
                  <Btn
                    kind="p"
                    press={() => {
                      open("connection.signin", c.id);
                    }}
                  >
                    Sign in
                  </Btn>
                )}
              </Row>
            ))}
            {phone && all.dashboard !== undefined ? (
              <Row
                title="Standards dashboard"
                icon={ICON.runs}
                about="For PRs and runs, on all your devices"
              >
                <Btn
                  press={() => {
                    const { dashboard: _, ...rest } = all;
                    void backend.act({ do: "set", key: "dashboard.remove", value: true });
                    store.set({ settings: rest });
                    toast("The dashboard was removed", { tick: true });
                  }}
                >
                  Remove
                </Btn>
              </Row>
            ) : null}
          </Card>
          <div class="it" style={{ marginTop: "14px" }}>
            <Btn
              press={() => {
                sheet((close) => <AddConnection close={close} />, "Add a connection", 460);
              }}
            >
              {ICON.plus}Add a connection
            </Btn>
          </div>
        </>
      );
    case "mac":
      return (
        <>
          {all.mac === undefined ? null : (
            <Card title="Your Mac">
              <Row
                title={all.mac.name}
                icon={ICON.mac}
                about={
                  <>
                    <Dot state={all.mac.connected ? "run" : "idle"} />{" "}
                    {all.mac.connected
                      ? `Connected, ${all.mac.about}`
                      : "Away. It connects by itself"}
                  </>
                }
              >
                <Btn
                  press={() => {
                    const { mac: _, ...rest } = all;
                    void backend.act({ do: "set", key: "mac.remove", value: true });
                    store.set({ settings: rest });
                    toast("Your Mac was disconnected", { tick: true });
                  }}
                >
                  Disconnect
                </Btn>
              </Row>
              <Row
                title="Agents may use it"
                about="They build and try iPhone apps in the Simulator, in a copy of the repo"
              >
                <Switch
                  label="Agents may use it"
                  on={all.mac.agents}
                  set={(agents) => {
                    if (all.mac === undefined) return;
                    set(
                      "mac.agents",
                      agents,
                      { mac: { ...all.mac, agents } },
                      `Saved. Agents may ${agents ? "" : "not "}use your Mac`,
                    );
                  }}
                />
              </Row>
            </Card>
          )}
          {all.computers.length === 0 ? null : (
            <Card title="Computers that can ssh devbox">
              {all.computers.map((c) => (
                <Row
                  key={c.id}
                  title={c.name}
                  icon={ICON.key}
                  about={c.seen === 0 ? "Not used yet" : `Used ${span(now - c.seen)} ago`}
                >
                  <Btn
                    press={() => {
                      set(
                        "computer.remove",
                        c.id,
                        { computers: all.computers.filter((x) => x.id !== c.id) },
                        `${c.name} was removed`,
                      );
                    }}
                  >
                    Remove
                  </Btn>
                </Row>
              ))}
            </Card>
          )}
          <Connect />
        </>
      );
    case "machines": {
      const { used, free, now: up } = all.machines;
      const part = free === 0 ? 0 : used / free;
      return (
        <>
          <Card title="GitHub's machines">
            <div class="mach">
              <Row
                title="Private repos this month"
                about={`${String(used)} of ${free.toLocaleString("en-GB")} free minutes`}
              >
                <span class="val">{Math.round(part * 100)}%</span>
              </Row>
              <div class="bar">
                <i style={{ "--w": `${String(Math.min(100, part * 100))}%` }} />
              </div>
            </div>
            <Row title="Public repos">
              <span class="val">Free</span>
            </Row>
            <Row title="When the free minutes are gone">
              <span class="val">Run on devbox, one at a time</span>
            </Row>
          </Card>
          <Card title="Running now">
            {up.length === 0 ? (
              <Row title="None" about="An agent starts one when work is too big for devbox" />
            ) : null}
            {up.map((m) => (
              <Row
                key={m.id}
                title={m.title}
                icon={ICON.cloud}
                about={[
                  m.system,
                  m.cpus === undefined ? "" : `${String(m.cpus)} CPUs`,
                  m.memory === undefined ? "" : wholeGib(m.memory).replace("GiB", "GB"),
                  m.state === "starting" ? "starting" : `up ${span(now - m.since)}`,
                ]
                  .filter(Boolean)
                  .join(", ")}
              >
                <Btn
                  kind="w"
                  press={() => {
                    backend.act({ do: "machine-stop", machine: m.id }).then(
                      () => {
                        toast("Stopped", { tick: true });
                      },
                      () => {
                        toast("It did not stop");
                      },
                    );
                  }}
                >
                  Stop
                </Btn>
              </Row>
            ))}
          </Card>
        </>
      );
    }
    case "repositories":
      return <Repos all={all} />;
    case "devices":
      return (
        <>
          <Card title="Devices">
            {all.devices.map((d) => (
              <Row
                key={d.id}
                title={d.name}
                icon={ICON.key}
                about={`${d.how}, ${d.here ? "this device" : `seen ${now - d.seen < 86_400_000 ? "today" : `${String(Math.round((now - d.seen) / 86_400_000))} days ago`}`}`}
              >
                {d.here ? null : (
                  <Btn
                    press={() => {
                      set(
                        "device.remove",
                        d.id,
                        { devices: all.devices.filter((x) => x.id !== d.id) },
                        `${d.name} was removed`,
                      );
                    }}
                  >
                    Remove
                  </Btn>
                )}
              </Row>
            ))}
          </Card>
          <Card title="Ways in" note="Removing a device ends its connection at once.">
            <Row
              title="PIN"
              about="For a device with no passkey. Five wrong tries lock it for 15 minutes"
            >
              <Btn
                press={() => {
                  sheet((close) => <PinSheet close={close} set={!all.pin} />, "PIN", 420);
                }}
              >
                {all.pin ? "Change" : "Set"}
              </Btn>
            </Row>
            <Row
              title="Add a device"
              about="Sign in there with a passkey from this one, or run devbox passkey on your server"
            >
              <Btn
                press={() => {
                  sheet((close) => <AddDevice close={close} />, "Add a device", 420);
                }}
              >
                Add
              </Btn>
            </Row>
            <Row title="Sign out" about="On this device">
              <Btn
                press={() => {
                  ask({
                    title: "Sign out",
                    text: "This device asks for your passkey again the next time.",
                    yes: "Sign out",
                    go: () => {
                      void backend.act({ do: "set", key: "sign-out", value: true });
                    },
                  });
                }}
              >
                Sign out
              </Btn>
            </Row>
          </Card>
        </>
      );
    case "devbox":
      return <Box version={all.version} />;
    case "keys":
      return (
        <Keys
          keys={all.keys}
          set={(keys) => {
            set("keys", keys, { keys }, "Saved");
          }}
        />
      );
    case "demo":
      return (
        <Card title="Demo">
          <Row title="Every screen, on invented data" about="Nothing in it reaches devbox">
            <Btn
              kind="p"
              press={() => {
                if (backend.demo) go("/");
                else location.assign("/demo");
              }}
            >
              Open the demo
            </Btn>
          </Row>
        </Card>
      );
  }
}

const Time = ({
  value,
  set,
  name,
}: {
  value: string;
  set: (v: string) => void;
  name: string;
}): JSX.Element => (
  <label class="time8">
    {value}
    <input
      type="time"
      value={value}
      aria-label={name}
      onChange={(e) => {
        if (e.currentTarget.value !== "") set(e.currentTarget.value);
      }}
    />
  </label>
);

const Pick = ({
  value,
  options,
  set,
  name,
  more = false,
}: {
  value: string;
  options: [string, string][];
  set: (v: string) => void;
  name: string;
  /** With the arrow that says it opens. */
  more?: boolean;
}): JSX.Element => (
  <label class="val pickc">
    {options.find(([v]) => v === value)?.[1] ?? value} {more ? ICON.forward : null}
    <select
      aria-label={name}
      value={value}
      onChange={(e) => {
        set(e.currentTarget.value);
      }}
    >
      {options.map(([v, l]) => (
        <option key={v} value={v}>
          {l}
        </option>
      ))}
    </select>
  </label>
);

function AddConnection({ close }: { close: () => void }): JSX.Element {
  const { backend, toast } = useUi();
  const [address, type] = useState("");
  const [name, call] = useState("");
  const box = useRef<HTMLInputElement>(null);
  useLayoutEffect(() => {
    box.current?.focus({ preventScroll: true });
  }, []);
  const good = /^https:\/\/[^\s/]+/.test(address.trim());
  // "https://mcp.example.com" is called Example until it is called something else.
  const guess = (): string => {
    const host = /^https:\/\/([^\s/:]+)/.exec(address.trim())?.[1] ?? "";
    const part = host.split(".").at(-2) ?? "";
    return part.charAt(0).toUpperCase() + part.slice(1);
  };
  return (
    <>
      <h3>Add a connection</h3>
      <p class="sub2">Claude Code, Codex and opencode all get it, in every new session.</p>
      <label class="fld">
        <span>Address</span>
        <input
          ref={box}
          type="url"
          value={address}
          placeholder="https://mcp.example.com"
          onInput={(e) => {
            type(e.currentTarget.value);
          }}
        />
      </label>
      <label class="fld">
        <span>Name</span>
        <input
          value={name}
          placeholder={guess() === "" ? "Example" : guess()}
          onInput={(e) => {
            call(e.currentTarget.value);
          }}
        />
      </label>
      <div class="shf">
        <span class="fit">You sign in on its own page</span>
        <button
          type="button"
          class="btn p"
          disabled={!good}
          onClick={() => {
            const value = {
              address: address.trim(),
              name: name.trim() === "" ? guess() : name.trim(),
            };
            backend.act({ do: "set", key: "connection.add", value }).then(
              ({ id }) => {
                close();
                if (id === undefined) toast(`${value.name} was added`, { tick: true });
                else location.assign(id);
              },
              (e: unknown) => {
                toast(e instanceof Error ? e.message : "It was not added");
              },
            );
          }}
        >
          Continue
        </button>
      </div>
    </>
  );
}

/** One line that lets a new computer in, once, for ten minutes. */
function Connect(): JSX.Element {
  const { backend, toast } = useUi();
  const [line, know] = useState<string>();
  useEffect(() => {
    let on = true;
    const ask = (): void => {
      backend.act({ do: "set", key: "connect", value: true }).then(
        ({ id }) => {
          if (on) know(id);
        },
        () => {
          if (on) know("");
        },
      );
    };
    ask();
    const id = setInterval(ask, 9 * 60_000);
    return () => {
      on = false;
      clearInterval(id);
    };
  }, []);
  return (
    <Card title="Connect a computer">
      <div class="srow" style={{ padding: "14px 16px" }}>
        <div>
          <b>Paste this in its terminal</b>
          <small>
            It lets <code>ssh devbox</code> in and, on a Mac, connects it for agents. Works once,
            for 10 minutes.
          </small>
          <button
            type="button"
            class="cp plain"
            aria-label="Copy the line"
            onClick={() => {
              if (line === undefined || line === "") return;
              navigator.clipboard.writeText(line).then(
                () => {
                  toast("Copied", { tick: true });
                },
                () => {
                  toast("This browser does not let a page copy");
                },
              );
            }}
          >
            {line === "" ? "devbox did not answer" : (line ?? "…")}
          </button>
        </div>
      </div>
    </Card>
  );
}

function Repos({ all }: { all: All }): JSX.Element {
  const { backend, toast, begin } = useUi();
  const [open, show] = useState(false);
  const [busy, set] = useState(false);
  // What differs comes first; the rest that is current folds into one row.
  const told = all.repos.filter((r) => r.kept === true || !r.state.startsWith("All current"));
  const first = told.slice(0, 3);
  const rest = all.repos.filter((r) => !first.includes(r));
  const rows = open ? [...first, ...rest] : first;
  return (
    <>
      <Card title="Repositories">
        {rows.map((r) => (
          <Row key={r.name} title={r.name} icon={ICON.branch} about={r.state}>
            {r.kept === true ? (
              <Btn
                press={() => {
                  begin({
                    text: `Look at what is uncommitted or unpushed in ${r.name}, and tell me what it is.`,
                  });
                }}
              >
                See
              </Btn>
            ) : null}
          </Row>
        ))}
        {open || rest.length === 0 ? null : (
          <button
            type="button"
            class="srow g plain"
            onClick={() => {
              show(true);
            }}
          >
            <span class="av tm">{ICON.branch}</span>
            <span>
              <b>{rest.length} more</b>
              <small>
                {rest.every((r) => r.kept !== true) ? "All current" : "Not all current"}
              </small>
            </span>
          </button>
        )}
      </Card>
      <div class="it" style={{ marginTop: "14px" }}>
        <Btn
          off={busy}
          press={() => {
            set(true);
            backend.act({ do: "set", key: "sync", value: true }).then(
              () => {
                set(false);
                toast("Every repo is current", { tick: true });
              },
              () => {
                set(false);
                toast("The sync did not finish");
              },
            );
          }}
        >
          {busy ? (
            <>
              <span class="spin" />
              Syncing…
            </>
          ) : (
            "Sync now"
          )}
        </Btn>
      </div>
      {all.docsRepo === null ? null : (
        <Card title="Docs">
          <Row title="Backed up to" about={`${all.docsRepo.name}, private`}>
            <span class="val">
              {all.docsRepo.waiting === 0
                ? "Current"
                : `${String(all.docsRepo.waiting)} ${plural(all.docsRepo.waiting, "change")} waiting`}
            </span>
          </Row>
        </Card>
      )}
    </>
  );
}

function PinSheet({ close, set }: { close: () => void; set: boolean }): JSX.Element {
  const { backend, toast } = useUi();
  const [pin, type] = useState("");
  const box = useRef<HTMLInputElement>(null);
  useLayoutEffect(() => {
    box.current?.focus({ preventScroll: true });
  }, []);
  return (
    <>
      <h3>{set ? "Set a PIN" : "Change the PIN"}</h3>
      <p class="sub2">Six digits, for a device where no passkey works.</p>
      <Pins value={pin} type={type} input={box} />
      <div class="two">
        <button type="button" class="btn" onClick={close}>
          Not now
        </button>
        <button
          type="button"
          class="btn p"
          disabled={pin.length !== 6}
          onClick={() => {
            backend.act({ do: "set", key: "pin", value: pin }).then(
              () => {
                close();
                toast("Saved. The new PIN works now", { tick: true });
              },
              (e: unknown) => {
                type("");
                toast(e instanceof Error ? e.message : "It was not saved");
              },
            );
          }}
        >
          {set ? "Set it" : "Change it"}
        </button>
      </div>
    </>
  );
}

/** Six dots that fill as digits are typed. */
export const Pins = ({
  value,
  type,
  input,
}: {
  value: string;
  type: (v: string) => void;
  input: { current: HTMLInputElement | null };
}): JSX.Element => (
  <label class="pins">
    {[0, 1, 2, 3, 4, 5].map((i) => (
      <i key={i} class={i < value.length ? "on" : ""} />
    ))}
    <input
      ref={input}
      type="password"
      inputMode="numeric"
      autocomplete="one-time-code"
      maxLength={6}
      value={value}
      aria-label="Six digits"
      onInput={(e) => {
        type(e.currentTarget.value.replace(/\D/g, "").slice(0, 6));
      }}
    />
  </label>
);

const AddDevice = ({ close }: { close: () => void }): JSX.Element => (
  <>
    <h3>Add a device</h3>
    <div class="goes">
      <p>
        {ICON.link}
        <span>
          Open {location.host} on it<small>In its browser</small>
        </span>
      </p>
      <p>
        {ICON.key}
        <span>
          Choose Sign in with a passkey
          <small>
            Then the passkey of another device, and scan the code it shows with this one
          </small>
        </span>
      </p>
      <p>
        {ICON.command}
        <span>
          Or run devbox passkey on your server
          <small>Its link makes a new passkey, once, within 10 minutes</small>
        </span>
      </p>
    </div>
    <div class="shf">
      <button type="button" class="btn p" onClick={close}>
        Done
      </button>
    </div>
  </>
);

function Box({ version }: { version: string }): JSX.Element {
  const { backend } = useUi();
  const { after } = usePart((s) => s.power);
  const load = usePart((s) => s.load);
  useEffect(() => backend.need("load"), []);
  return (
    <Card title="devbox">
      <Row
        title="Size"
        about={
          load === undefined
            ? "Said while it is awake"
            : `${String(load.cpus)} CPUs, ${gib(load.memory.total).replace(".0", "")} GiB, ${wholeGib(load.disk.total)}. devbox up changes it`
        }
      />
      <Row title="Sleeps after" about="Nothing runs, with a warning a minute before">
        <span class="val">{after === undefined ? "Never" : span(after)}</span>
      </Row>
      <Row title="Version" about="Installs updates at night, while nothing runs">
        <span class="val">{version}</span>
      </Row>
    </Card>
  );
}

const MORE = [
  "esc",
  "tab",
  "ctrl",
  "↑",
  "↓",
  "←",
  "→",
  "|",
  "~",
  "/",
  "-",
  "_",
  ":",
  "$",
  "*",
  "&",
];

/** The eight keys under the phone's terminal: drag one to move it, hold it to change it. */
function Keys({ keys, set }: { keys: string[]; set: (k: string[]) => void }): JSX.Element {
  const [from, take] = useState<number>();
  const [over, point] = useState<number>();
  const [change, open] = useState<number>();
  const box = useRef<HTMLDivElement>(null);
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  const start = useRef({ x: 0, y: 0 });
  const at = (e: PointerEvent): number | undefined => {
    const hit = document.elementFromPoint(e.clientX, e.clientY)?.closest("[data-key8]");
    const i = hit instanceof HTMLElement ? Number(hit.dataset.key8) : NaN;
    return Number.isNaN(i) ? undefined : i;
  };
  return (
    <Card
      title="Keys under the terminal on your phone"
      note="Drag to reorder. Hold one to change it."
    >
      <div class="kcap" ref={box}>
        {keys.map((k, i) => (
          <button
            type="button"
            key={i}
            data-key8={i}
            class={`${from === i ? "held" : ""} ${over === i && from !== i ? "over" : ""}`}
            onPointerDown={(e) => {
              start.current = { x: e.clientX, y: e.clientY };
              take(i);
              point(i);
              timer.current = setTimeout(() => {
                take(undefined);
                open(i);
              }, 500);
              e.currentTarget.releasePointerCapture(e.pointerId);
            }}
            onPointerMove={(e) => {
              if (Math.hypot(e.clientX - start.current.x, e.clientY - start.current.y) > 8)
                clearTimeout(timer.current);
              if (from !== undefined) point(at(e));
            }}
            onPointerUp={(e) => {
              clearTimeout(timer.current);
              const to = at(e);
              if (from !== undefined && to !== undefined && to !== from) {
                const next = [...keys];
                const [one = ""] = next.splice(from, 1);
                next.splice(to, 0, one);
                set(next);
              }
              take(undefined);
              point(undefined);
            }}
            onKeyDown={(e) => {
              if (e.key === "Enter" || e.key === " ") {
                e.preventDefault();
                open(i);
              }
            }}
          >
            {k}
          </button>
        ))}
      </div>
      {change === undefined ? null : (
        <div class="kpick in8">
          {MORE.filter((k) => !keys.includes(k)).map((k) => (
            <button
              type="button"
              key={k}
              onClick={() => {
                set(keys.map((x, i) => (i === change ? k : x)));
                open(undefined);
              }}
            >
              {k}
            </button>
          ))}
        </div>
      )}
    </Card>
  );
}
