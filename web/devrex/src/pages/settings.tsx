import type { JSX } from "preact";
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "preact/hooks";
import { useNow, usePart, useUi } from "../context.ts";
import { useLock } from "../lock.ts";
import { usePresence } from "../motion.ts";
import { AGENT, gib, plural, span, wholeGib } from "../text.ts";
import type { Bot, Settings as All, When } from "../types.ts";
import { Copy } from "../ui/copy.tsx";
import { Empty } from "../ui/empty.tsx";
import { Eyes, Wait } from "../ui/eyes.tsx";
import { Avatar, Dot, ICON } from "../ui/icons.tsx";
import { Choice, Head, Page, ShapeHead, Switch, css } from "../ui/kit.tsx";
import { EffortDial, ModelList, effortName, modelName, startsWith, used } from "../ui/model.tsx";
import type { Picked } from "../ui/model.tsx";
import { Card, Choose, Row } from "../ui/rows.tsx";
import { Devices, Passcode, Tokens, setLock, useAccess } from "./access.tsx";
import { ListShape } from "./history.tsx";
import { signInTo } from "./signin.tsx";

const PAGES = {
  notifications: { name: "Notifications", icon: ICON.bell },
  passcode: { name: "Passcode", icon: ICON.key, about: "It opens DevRex on every device." },
  devices: { name: "Devices", icon: ICON.phone },
  tokens: {
    name: "API tokens",
    icon: ICON.ticket,
    about:
      "For your iPhone app or a script. Whoever has one can start sessions and use the terminal.",
  },
  agents: {
    name: "Agents",
    icon: ICON.sessions,
    about: "What each one starts with, and who is signed in.",
  },
  connections: { name: "Connections", icon: ICON.plug },
  mac: { name: "Your Mac", icon: ICON.mac },
  repositories: { name: "Repositories", icon: ICON.branch },
  devbox: { name: "devbox", icon: ICON.bolt },
  keys: { name: "Terminal keys", icon: ICON.command },
  about: { name: "About", icon: ICON.about },
} as const;
type Id = keyof typeof PAGES;
const isPage = (at: string | undefined): at is Id => at !== undefined && at in PAGES;

const WHEN: { value: When; label: string }[] = [
  { value: "now", label: "At once" },
  { value: "batched", label: "Batched" },
  { value: "off", label: "Off" },
];
const whenOf = (w: When): string => WHEN.find((x) => x.value === w)?.label ?? "";

/** What is said when a server's own sign-in page came back without letting DevRex in. */
const REFUSED = "It did not let DevRex in. Sign in again from here";

type Set = (key: string, value: unknown, change: Partial<All>, said?: string) => void;

/** What is chosen shows at once, and is put back when devbox does not take it. */
function useSet(all: All): Set {
  const { backend, toast, refused, store } = useUi();
  return (key, value, change, said = "Saved") => {
    const had = store.state.settings;
    store.set({ settings: { ...all, ...change } });
    backend.act({ do: "set", key, value }).then(
      () => {
        toast(said);
      },
      () => {
        if (had !== undefined) store.set({ settings: had });
        refused();
      },
    );
  };
}

/** Its list, and a page for whatever is more than a switch: the same on a phone and a computer. */
export function Settings({ at }: { at?: string }): JSX.Element {
  const { backend, toast } = useUi();
  const all = usePart((s) => s.settings);
  useEffect(() => backend.need("settings"), []);
  useEffect(() => {
    if (location.search !== "?refused") return;
    history.replaceState(history.state, "", location.pathname);
    toast(REFUSED, { mood: "bad" });
  }, []);
  const page = isPage(at) ? PAGES[at] : undefined;
  return (
    <Page
      ready={all !== undefined}
      of={["settings"]}
      shape={
        <>
          <ShapeHead />
          <ListShape />
        </>
      }
      class="narrow9"
    >
      <Head
        title={page?.name ?? "Settings"}
        {...(page === undefined ? {} : { back: { to: "/settings", label: "Settings" } })}
        {...(page !== undefined && "about" in page ? { about: page.about } : {})}
      />
      {all === undefined ? null : isPage(at) ? <Part id={at} all={all} /> : <List all={all} />}
    </Page>
  );
}

const system = matchMedia("(prefers-color-scheme: dark)");

function List({ all }: { all: All }): JSX.Element {
  const ui = useUi();
  const { go, phone, backend } = ui;
  const set = useSet(all);
  const lock = useLock();
  const access = useAccess(all);
  const night = all.look === "night" || (all.look === "system" && system.matches);
  const inn = all.agents.filter((a) => a.signedIn).length;
  const says: Record<Id, string> = {
    notifications: `Needs you, ${whenOf(all.notify.needs).toLowerCase()}`,
    passcode: "Change it, passkeys, and how soon it asks",
    devices: access.devices,
    tokens: access.tokens,
    agents: `${String(inn)} of ${String(all.agents.length)} signed in`,
    connections: String(all.connections.length),
    mac: all.mac === undefined ? "None" : all.mac.connected ? "Connected" : "Away",
    repositories: `${String(all.repos.length)}${all.repos.some((r) => r.kept === true) ? "" : ", all current"}`,
    devbox: all.version,
    keys: all.keys.join(" "),
    about: "Version, API, source",
  };
  const to = (id: Id): JSX.Element => (
    <Row
      key={id}
      icon={PAGES[id].icon}
      title={PAGES[id].name}
      about={says[id]}
      press={() => {
        go(`/settings/${id}`, "push");
      }}
    />
  );
  return (
    <Card>
      <Row
        icon={night ? ICON.moon : ICON.sun}
        title="Night"
        about={`Follows your ${phone ? "phone" : "computer"} unless you change it.`}
      >
        <Switch
          label="Night"
          on={night}
          set={(on) => {
            // What the system has by itself is followed again.
            const look = on === system.matches ? "system" : on ? "night" : "day";
            set("look", look, { look }, on ? "Night it is" : "Day it is");
          }}
        />
      </Row>
      {to("notifications")}
      <Row icon={ICON.lock} title="Lock" about={access.lock}>
        <Switch
          label="Lock"
          on={lock !== undefined}
          set={(on) => {
            setLock(ui, all, on);
          }}
        />
      </Row>
      {(
        [
          "passcode",
          "devices",
          "tokens",
          "agents",
          "connections",
          "mac",
          "repositories",
          "devbox",
          "keys",
        ] as const
      ).map(to)}
      <Row icon={ICON.play} title="Demo mode" about="Every part of DevRex, on invented data">
        <button
          type="button"
          class="btn"
          onClick={() => {
            if (backend.demo) go("/");
            else location.assign("/demo");
          }}
        >
          Open
        </button>
      </Row>
      {to("about")}
    </Card>
  );
}

function Part({ id, all }: { id: Id; all: All }): JSX.Element {
  switch (id) {
    case "notifications":
      return <Notifications all={all} />;
    case "passcode":
      return <Passcode all={all} />;
    case "devices":
      return <Devices all={all} />;
    case "tokens":
      return <Tokens all={all} />;
    case "agents":
      return <Agents all={all} />;
    case "connections":
      return <Connections all={all} />;
    case "mac":
      return <Mac all={all} />;
    case "repositories":
      return <Repos all={all} />;
    case "devbox":
      return <Box version={all.version} />;
    case "keys":
      return <KeysPart all={all} />;
    case "about":
      return <About version={all.version} />;
  }
}

function Notifications({ all }: { all: All }): JSX.Element {
  const { phone } = useUi();
  const set = useSet(all);
  const when = (key: "needs" | "system", title: string, about: string): JSX.Element => {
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
          <Choose
            name={title}
            value={all.notify[key]}
            options={WHEN.map((w): [string, string] => [w.value, w.label])}
            set={(v) => {
              choose(v as When);
            }}
          />
        ) : (
          <Choice<When> options={WHEN} value={all.notify[key]} pick={choose} />
        )}
      </Row>
    );
  };
  const { quiet } = all;
  return (
    <Card>
      {when("needs", "Needs you", "An agent asks, or stops for you")}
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

/** The three agents, each with the model and the effort its new sessions start with. */
function Agents({ all }: { all: All }): JSX.Element {
  const ui = useUi();
  const set = useSet(all);
  return (
    <>
      {all.agents.map((a) => (
        <Agent key={a.kind} a={a} all={all} />
      ))}
      <Card
        title="New sessions start with"
        note="Agents may do anything inside devbox without asking. devbox itself is the wall around them."
      >
        <Row title="Agent" icon={ICON.sessions}>
          <Choose
            name="Agent"
            value={all.start.agent}
            options={[
              ["last", "The last one used"],
              ...all.agents.map((a): [string, string] => [a.kind, AGENT[a.kind]]),
            ]}
            set={(v) => {
              set("start.agent", v, { start: { agent: v as Bot | "last" } });
            }}
          />
        </Row>
      </Card>
      {all.agents.some((a) => a.signedIn) ? null : (
        <button
          type="button"
          class="btn p wide it"
          onClick={() => {
            signInTo(ui, "cc");
          }}
        >
          Sign in to Claude Code
        </button>
      )}
    </>
  );
}

function Agent({ a, all }: { a: All["agents"][number]; all: All }): JSX.Element {
  const ui = useUi();
  const set = useSet(all);
  const at = startsWith(all, a.kind);
  const keep = (p: Picked): void => {
    if (p.model !== at.model)
      set("models", p.model, { models: { ...all.models, [a.kind]: p.model } });
    if (p.effort !== at.effort)
      set("efforts", p.effort, { efforts: { ...all.efforts, [a.kind]: p.effort } });
  };
  const efforts = used(a.models, at.model)?.efforts ?? [];
  return (
    <div class={`card ag9 it ${a.kind}`} data-of="agents">
      <div class="srow g">
        <Avatar kind={a.kind} />
        <span class="tx9">
          <b>{AGENT[a.kind]}</b>
          <small>
            <Dot state={a.signedIn ? "run" : "need"} />{" "}
            {a.signedIn ? (a.plan ?? "Signed in") : "Not signed in"}
          </small>
        </span>
        <button
          type="button"
          class={`btn ${a.signedIn ? "" : "p"}`}
          onClick={() => {
            signInTo(ui, a.kind);
          }}
        >
          {a.signedIn ? "Change" : "Sign in"}
        </button>
      </div>
      {!a.signedIn ? null : a.models.length === 0 ? (
        <div class="srow">
          <Wait label="Asking it for its models" />
        </div>
      ) : (
        <>
          <Row
            title="Model"
            about={modelName(a.models, at.model) + (at.model === "" ? ", its default" : "")}
            press={() => {
              ui.sheet(
                (close) => (
                  <>
                    <h3>{AGENT[a.kind]}&rsquo;s model</h3>
                    <ModelList
                      models={a.models}
                      value={at.model}
                      pick={(model) => {
                        keep({ ...at, model });
                        close();
                      }}
                    />
                  </>
                ),
                "Model",
                460,
              );
            }}
          />
          {efforts.length === 0 ? null : (
            <div class="srow one9">
              <span class="tx9">
                <b>Effort</b>
                <small>{effortName(a.models, at)}</small>
              </span>
              <EffortDial
                models={a.models}
                value={at}
                pick={(effort) => {
                  keep({ ...at, effort });
                }}
              />
            </div>
          )}
        </>
      )}
    </div>
  );
}

function Connections({ all }: { all: All }): JSX.Element {
  const ui = useUi();
  const { backend, refused, sheet, ask } = ui;
  const list = usePresence(all.connections, (c) => c.id);
  const signIn = (id: string): void => {
    backend.act({ do: "set", key: "connection.signin", value: id }).then(
      ({ id: to }) => {
        if (to !== undefined) location.assign(to);
      },
      () => {
        refused();
      },
    );
  };
  return (
    <>
      {list.length === 0 ? (
        <Empty
          small
          scene="plug"
          title="Nothing plugged in"
          about="A connection gives every agent a tool of yours: your issues, your documents, your logs."
        />
      ) : (
        <Card note="Every agent gets the same connections, in every new session.">
          {list.map(({ item: c, is }) => (
            <Row
              key={c.id}
              of={is}
              title={c.name}
              icon={c.builtIn === undefined ? ICON.plug : ICON.branch}
              about={
                <>
                  <Dot state={c.state === "in" ? "run" : "need"} />{" "}
                  {c.builtIn ?? (c.state === "in" ? "Signed in as you" : "Its sign-in ran out")}
                </>
              }
            >
              {c.builtIn !== undefined ? (
                <span class="val">All agents</span>
              ) : c.state === "in" ? (
                <button
                  type="button"
                  class="btn"
                  onClick={() => {
                    ask({
                      title: `Remove ${c.name}?`,
                      about: "No new session has it. To have it again you sign in on its page.",
                      verb: "Remove it",
                      do: () => backend.act({ do: "set", key: "connection.remove", value: c.id }),
                    });
                  }}
                >
                  Remove
                </button>
              ) : (
                <button
                  type="button"
                  class="btn p"
                  onClick={() => {
                    signIn(c.id);
                  }}
                >
                  Sign in
                </button>
              )}
            </Row>
          ))}
        </Card>
      )}
      <button
        type="button"
        class="btn wide it"
        onClick={() => {
          sheet((close) => <AddConnection close={close} />, "Add a connection", 460);
        }}
      >
        {ICON.plus}Add a connection
      </button>
    </>
  );
}

function Mac({ all }: { all: All }): JSX.Element {
  const { backend, ask } = useUi();
  const set = useSet(all);
  const now = useNow();
  const { mac } = all;
  const list = usePresence(all.computers, (c) => c.id);
  return (
    <>
      {mac === undefined ? (
        <Empty
          small
          scene="devices"
          title="No Mac yet"
          about="With one, agents build and try iPhone apps in its Simulator."
        />
      ) : (
        <Card>
          <Row
            title={mac.name}
            icon={ICON.mac}
            about={
              <>
                <Dot state={mac.connected ? "run" : "idle"} />{" "}
                {mac.connected ? `Connected, ${mac.about}` : "Away. It connects by itself"}
              </>
            }
          >
            <button
              type="button"
              class="btn"
              onClick={() => {
                ask({
                  title: `Disconnect ${mac.name}?`,
                  about: "Agents use it no more. The line below connects it again.",
                  verb: "Disconnect",
                  do: () => backend.act({ do: "set", key: "mac.remove", value: true }),
                });
              }}
            >
              Disconnect
            </button>
          </Row>
          <Row
            title="Agents may use it"
            about="They build and try iPhone apps in the Simulator, in a copy of the repo"
          >
            <Switch
              label="Agents may use it"
              on={mac.agents}
              set={(agents) => {
                set(
                  "mac.agents",
                  agents,
                  { mac: { ...mac, agents } },
                  `Agents may ${agents ? "" : "not "}use your Mac`,
                );
              }}
            />
          </Row>
        </Card>
      )}
      {list.length === 0 ? null : (
        <Card title="Computers that can ssh devbox">
          {list.map(({ item: c, is }) => (
            <Row
              key={c.id}
              of={is}
              title={c.name}
              icon={ICON.key}
              about={c.seen === 0 ? "Not used yet" : `Used ${span(now - c.seen)} ago`}
            >
              <button
                type="button"
                class="btn"
                onClick={() => {
                  ask({
                    title: `Remove ${c.name}?`,
                    about: "ssh devbox lets it in no more, and it needs a new line to connect.",
                    verb: "Remove it",
                    do: () => backend.act({ do: "set", key: "computer.remove", value: c.id }),
                  });
                }}
              >
                Remove
              </button>
            </Row>
          ))}
        </Card>
      )}
      <Connect />
    </>
  );
}

/** A repository's own light: current, behind, or with something of the user's that is not on GitHub. */
const light = (r: All["repos"][number]): string =>
  r.kept === true ? "need" : r.state.startsWith("All current") ? "run" : "sleep";

const SOME = 12;

/** Every repository, what differs first, with a search once there are many. */
function Repos({ all }: { all: All }): JSX.Element {
  const { backend, toast, refused, begin } = useUi();
  const [open, show] = useState(false);
  const [busy, set] = useState(false);
  const [words, type] = useState("");
  const list = useMemo(
    () =>
      all.repos
        .toSorted((a, b) => {
          const rank = (r: All["repos"][number]): number =>
            r.kept === true ? 0 : r.state.startsWith("All current") ? 2 : 1;
          return rank(a) - rank(b);
        })
        .filter((r) => r.name.toLowerCase().includes(words.trim().toLowerCase())),
    [all.repos, words],
  );
  const shown = open || words !== "" ? list : list.slice(0, SOME);
  const kept = all.repos.filter((r) => r.kept === true).length;
  if (all.repos.length === 0)
    return (
      <Empty
        scene="belt"
        title="No repository yet"
        about="Every repository of yours on GitHub comes here by itself, and stays current."
      >
        <SyncButton busy={busy} go={sync} />
      </Empty>
    );
  function sync(): void {
    set(true);
    backend.act({ do: "set", key: "sync", value: true }).then(
      () => {
        set(false);
        toast("Every repo is current");
      },
      () => {
        set(false);
        refused();
      },
    );
  }
  return (
    <>
      <div class={`belt9 it ${busy ? "on" : ""}`} aria-hidden="true">
        {all.repos.map((r, i) => (
          <i key={r.name} class={light(r)} style={css({ "--i": i % 24 })} />
        ))}
      </div>
      <p class="hs it">
        {String(all.repos.length)} {plural(all.repos.length, "repository", "repositories")},{" "}
        {kept === 0 ? "all current" : `${String(kept)} with work that is not on GitHub`}
      </p>
      {all.repos.length > SOME ? (
        <label class="search it">
          {ICON.search}
          <input
            type="search"
            value={words}
            placeholder="Find a repository"
            aria-label="Find a repository"
            onInput={(e) => {
              type(e.currentTarget.value);
            }}
          />
        </label>
      ) : null}
      {shown.length === 0 ? (
        <Empty small scene="search" title="No such repository" about="Try fewer letters." />
      ) : (
        <Card>
          {shown.map((r) => (
            <div class="srow rp9" key={r.name}>
              <Dot state={light(r)} />
              <span class="tx9">
                <b>{r.name}</b>
                {r.state.startsWith("All current") ? null : <small>{r.state}</small>}
              </span>
              {r.kept === true ? (
                <button
                  type="button"
                  class="btn"
                  onClick={() => {
                    begin({
                      text: `Look at what is uncommitted or unpushed in ${r.name}, and tell me what it is.`,
                    });
                  }}
                >
                  See
                </button>
              ) : null}
            </div>
          ))}
          {shown.length < list.length ? (
            <button
              type="button"
              class="srow plain more9"
              data-local
              onClick={() => {
                show(true);
              }}
            >
              Show {String(list.length - shown.length)} more
            </button>
          ) : null}
        </Card>
      )}
      <SyncButton busy={busy} go={sync} />
      {all.artifactsRepo === null ? null : (
        <Card title="Artifacts">
          <Row
            icon={ICON.artifact}
            title="Backed up to"
            about={`${all.artifactsRepo.name}, private`}
          >
            <span class="val">
              {all.artifactsRepo.waiting === 0
                ? "Current"
                : `${String(all.artifactsRepo.waiting)} ${plural(all.artifactsRepo.waiting, "change")} waiting`}
            </span>
          </Row>
        </Card>
      )}
    </>
  );
}

const SyncButton = ({ busy, go }: { busy: boolean; go: () => void }): JSX.Element => (
  <button type="button" class="btn wide it" disabled={busy} onClick={go}>
    {busy ? <Eyes mood="work" /> : ICON.turn}
    {busy ? "Syncing" : "Sync now"}
  </button>
);

function About({ version }: { version: string }): JSX.Element {
  const { backend } = useUi();
  const to =
    (href: string): (() => void) =>
    () => {
      window.open(href, "_blank", "noreferrer");
    };
  return (
    <>
      <Empty scene="done" title="DevRex" about={`Version ${version}`} />
      <Card>
        <Row
          icon={ICON.raw}
          title="The API's description"
          about="Every address an app or a script can use"
          press={to(
            backend.demo
              ? "https://github.com/prabhask5/devbox/blob/main/docs/iphone-app.md"
              : "/api/v1/openapi.json",
          )}
        />
        <Row
          icon={ICON.branch}
          title="The source"
          about="github.com/prabhask5/devbox"
          press={to("https://github.com/prabhask5/devbox")}
        />
      </Card>
    </>
  );
}

function KeysPart({ all }: { all: All }): JSX.Element {
  const set = useSet(all);
  return (
    <Keys
      keys={all.keys}
      set={(keys) => {
        set("keys", keys, { keys });
      }}
    />
  );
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

function AddConnection({ close }: { close: () => void }): JSX.Element {
  const { backend, toast, refused } = useUi();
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
                if (id === undefined) toast(`${value.name} was added`);
                else location.assign(id);
              },
              () => {
                refused();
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
  const { backend } = useUi();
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
      <div class="srow one9">
        <div>
          <b>Paste this in its terminal</b>
          <small>
            It lets <code>ssh devbox</code> in and, on a Mac, connects it for agents. Works once,
            for 10 minutes.
          </small>
          {line === undefined ? (
            <Wait label="Making the line" />
          ) : line === "" ? (
            <p class="none9">devbox did not answer</p>
          ) : (
            <Copy text={line} label="Copy the line" class="long9" />
          )}
        </div>
      </div>
    </Card>
  );
}

function Box({ version }: { version: string }): JSX.Element {
  const { backend } = useUi();
  const { after } = usePart((s) => s.power);
  const load = usePart((s) => s.load);
  useEffect(() => backend.need("load"), []);
  return (
    <Card>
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
