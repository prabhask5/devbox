import type { JSX } from "preact";
import { useEffect, useRef, useState } from "preact/hooks";
import { useNow, usePart, useUi } from "../context.ts";
import { useFlip, usePresence } from "../motion.ts";
import type { Presence } from "../motion.ts";
import { useLive } from "../store.ts";
import { ago, plural, when } from "../text.ts";
import type { Artifact, ArtifactInfo, ArtifactList } from "../types.ts";
import { Empty } from "../ui/empty.tsx";
import { ICON, Tick } from "../ui/icons.tsx";
import { Block, Choice, Head, Page, Section, ShapeCard, ShapeHead, ShapeRows } from "../ui/kit.tsx";
import { Send, Shown, Turned, Versions, byline, useTools } from "./artifact.tsx";

/** The plans and other artifacts of the agents and the user, kept on devbox. */
export function Artifacts(): JSX.Element {
  const { backend, phone } = useUi();
  const artifacts = usePart((s) => s.artifacts);
  const asleep = usePart((s) => s.power.state === "asleep" || s.power.state === "stopped");
  useEffect(() => backend.need("artifacts"), []);
  if (phone && asleep) return <Asleep />;
  return (
    <Page ready={artifacts !== undefined} of={["artifacts"]} shape={<Shape phone={phone} />}>
      {artifacts === undefined ? null : artifacts.list.length === 0 &&
        artifacts.bin.length === 0 ? (
        <None />
      ) : (
        <List artifacts={artifacts} />
      )}
    </Page>
  );
}

const Asleep = (): JSX.Element => {
  const { backend } = useUi();
  return (
    <Page ready shape={null}>
      <Head title="Artifacts" right={<AsleepPill short />} />
      <Empty scene="moon" title="devbox is asleep" about="Your artifacts live on it.">
        <button
          type="button"
          class="btn p"
          onClick={() => {
            void backend.act({ do: "wake" });
          }}
        >
          {ICON.power}Power up
        </button>
      </Empty>
    </Page>
  );
};

/** On the phone: that devbox sleeps, beside a page's title. */
export function AsleepPill({ short = false }: { short?: boolean }): JSX.Element | null {
  const state = usePart((s) => s.power.state);
  const [was, had] = useState(state);
  const { phone } = useUi();
  useEffect(() => {
    // Awake is said for a moment after a wake, and then goes without saying.
    if (state !== "awake" || was === "awake") {
      had(state);
      return;
    }
    const id = setTimeout(() => {
      had(state);
    }, 3000);
    return () => {
      clearTimeout(id);
    };
  }, [state]);
  if (!phone) return null;
  if (state === "waking")
    return (
      <span class="pill okp">
        <span class="spin" />
        waking
      </span>
    );
  if (state === "awake")
    return was === "waking" ? (
      <span class="pill okp">
        <i class="d run" />
        awake
      </span>
    ) : null;
  if (state !== "asleep" && state !== "stopped") return null;
  return (
    <span class="pill">
      {ICON.moon}
      {short ? "asleep" : "devbox asleep"}
    </span>
  );
}

function NewDoc({ small = false }: { small?: boolean }): JSX.Element {
  const { backend, go, refused } = useUi();
  return (
    <button
      type="button"
      class={`btn p ${small ? "sm8" : ""}`}
      onClick={() => {
        backend.act({ do: "artifact-new" }).then(
          ({ id }) => {
            if (id !== undefined) go(`/artifacts/${id}`, "push");
          },
          () => {
            refused();
          },
        );
      }}
    >
      {ICON.plus}New artifact
    </button>
  );
}

function None(): JSX.Element {
  const { phone } = useUi();
  return (
    <>
      <Head title="Artifacts" right={<NewDoc small={phone} />} />
      <Empty
        scene="press"
        title="Nothing printed yet"
        about="Ask any agent for a plan, or start one yourself. Everything written lands here."
      >
        <NewDoc />
      </Empty>
    </>
  );
}

export const Card = ({
  d,
  pin = false,
  lit = false,
  is = "",
  open,
}: {
  d: ArtifactInfo;
  pin?: boolean;
  lit?: boolean;
  is?: Presence;
  open: (from: DOMRect) => void;
}): JSX.Element => {
  const now = useNow();
  return (
    <button
      type="button"
      class={`dcard plain ${lit ? "lit" : ""} ${is}`}
      data-key={d.id}
      onClick={(e) => {
        open(e.currentTarget.getBoundingClientRect());
      }}
    >
      <div class="mini" aria-hidden="true">
        <div class="artifact">
          {d.top.map((b) => (
            <div
              key={b.id}
              class={`bk ${{ h1: "h1", h2: "h2", h3: "h2", p: "p", li: "li", quote: "qt", task: "tk", table: "tb", drawing: "k-dia", code: "pre", image: "img", html: "pre", rule: "rule" }[b.t]} ${b.t === "task" && b.done ? "ok" : ""}`}
            >
              <Shown b={b} />
            </div>
          ))}
        </div>
      </div>
      {pin ? <span class="pinb on">{ICON.pin}</span> : null}
      <span class="t">
        <b>{d.title}</b>
        <span class="p">
          <span class="dtag">{d.repo}</span>
          <em>{lit ? "changing now" : ago(now - d.changed, d.changed)}</em>
        </span>
      </span>
    </button>
  );
};

function List({ artifacts }: { artifacts: ArtifactList }): JSX.Element {
  const { phone, backend, go, toast, refused } = useUi();
  const now = useNow();
  const [words, type] = useState("");
  const [repo, pick] = useState("All");
  const [bin, open] = useState(false);
  const [gone, hide] = useState<string[]>([]);
  const box = useRef<HTMLDivElement>(null);
  const repos = ["All", ...new Set(artifacts.list.map((d) => d.repo).filter((r) => r !== ""))];
  const q = words.trim().toLowerCase();
  const list = artifacts.list
    .filter((d) => !gone.includes(d.id) && (repo === "All" || d.repo === repo))
    .filter((d) => q === "" || d.title.toLowerCase().includes(q));
  const quiet = repo + q;
  const pinned = usePresence(
    list.filter((d) => d.pinned),
    (d) => d.id,
    quiet + pinsOf(artifacts),
  );
  const rest = usePresence(
    list.filter((d) => !d.pinned),
    (d) => d.id,
    quiet + pinsOf(artifacts),
  );
  useFlip(box, [...pinned, ...rest].map((x) => x.item.id + x.is).join() + String(pinned.length));
  const drop = (d: ArtifactInfo): void => {
    hide((l) => [...l, d.id]);
    let back = false;
    toast(`Deleted ${d.title}`, {
      undo: () => {
        back = true;
        hide((l) => l.filter((x) => x !== d.id));
        void backend.act({ do: "artifact-restore", artifact: d.id });
      },
    });
    backend.act({ do: "artifact-delete", artifact: d.id }).then(
      () => {
        if (!back) hide((l) => l.filter((x) => x !== d.id));
      },
      () => {
        hide((l) => l.filter((x) => x !== d.id));
        refused();
      },
    );
  };
  const waiting = artifacts.waiting ?? 0;
  return (
    <div data-flip="" ref={box}>
      <Head
        title="Artifacts"
        {...(phone
          ? {}
          : {
              about:
                waiting > 0
                  ? "Plans and artifacts, kept on devbox."
                  : "Plans and artifacts, kept on devbox and backed up to your private repo.",
            })}
        right={<NewDoc small={phone} />}
      />
      <Backup waiting={waiting} />
      <div class="actl it">
        <label class="search">
          {ICON.search}
          <input
            type="search"
            value={words}
            placeholder="Search artifacts"
            aria-label="Search artifacts"
            onInput={(e) => {
              type(e.currentTarget.value);
            }}
          />
        </label>
        <Choice options={repos} value={repos.includes(repo) ? repo : "All"} pick={pick} />
      </div>
      {pinned.length === 0 ? null : (
        <>
          <Section>Pinned</Section>
          <div class="apin it">
            {pinned.map(({ item: d, is }) => (
              <Card
                key={d.id}
                d={d}
                pin
                is={is}
                open={(from) => {
                  go(`/artifacts/${d.id}`, "push", from);
                }}
              />
            ))}
          </div>
        </>
      )}
      {rest.length === 0 ? (
        pinned.length > 0 ? null : (
          <Empty
            scene={q === "" ? "press" : "search"}
            title={q === "" ? "None of that repository" : "Nothing matches"}
            about={q === "" ? "Its agents have written no artifact yet." : "Try fewer words."}
          />
        )
      ) : (
        <>
          <Section>{pinned.length > 0 ? "Everything else" : "Artifacts"}</Section>
          <div class="card it">
            {rest.map(({ item: d, is }) => (
              <div class={`row arow ${is}`} key={d.id} data-key={d.id}>
                <button
                  type="button"
                  class="plain cover8"
                  aria-label={d.title}
                  onClick={() => {
                    go(`/artifacts/${d.id}`, "push");
                  }}
                />
                <button
                  type="button"
                  class={`av ${d.by === "you" ? "dd" : d.by} pinme`}
                  aria-label={`Pin ${d.title}`}
                  onClick={() => {
                    backend.act({ do: "artifact-pin", artifact: d.id, pinned: true }).catch(() => {
                      refused();
                    });
                  }}
                >
                  {ICON.artifact}
                  {ICON.pin}
                </button>
                <div>
                  <b>{d.title}</b>
                  <small>{byline(d.by)}</small>
                </div>
                <div class="rt">
                  {d.comments === 0 ? null : (
                    <span
                      class="cc1"
                      aria-label={`${String(d.comments)} ${plural(d.comments, "comment")}`}
                    >
                      {ICON.comment}
                      {d.comments}
                    </span>
                  )}
                  {d.repo === "" ? null : <span class="dtag">{d.repo}</span>}
                  <em>{ago(now - d.changed, d.changed)}</em>
                  <button
                    type="button"
                    class="ib del8"
                    aria-label={`Delete ${d.title}`}
                    onClick={() => {
                      drop(d);
                    }}
                  >
                    {ICON.bin}
                  </button>
                </div>
              </div>
            ))}
          </div>
        </>
      )}
      {artifacts.bin.length === 0 ? null : (
        <>
          <button
            type="button"
            class={`delf ${bin ? "on" : ""}`}
            aria-expanded={bin}
            onClick={() => {
              open(!bin);
            }}
          >
            {ICON.forward}Recently deleted
          </button>
          {bin ? (
            <div class="card opens8" style={{ marginTop: "10px" }}>
              {artifacts.bin.map((d) => (
                <div class="row" key={d.id}>
                  <span class="av dd">{ICON.bin}</span>
                  <div>
                    <b>{d.title}</b>
                    <small>Gone for good in {left(now, d.deleted ?? now)}</small>
                  </div>
                  <div class="rt">
                    <button
                      type="button"
                      class="btn"
                      onClick={() => {
                        void backend.act({ do: "artifact-restore", artifact: d.id });
                      }}
                    >
                      Put back
                    </button>
                  </div>
                </div>
              ))}
            </div>
          ) : null}
        </>
      )}
    </div>
  );
}

const pinsOf = (artifacts: ArtifactList): string =>
  artifacts.list
    .filter((d) => d.pinned)
    .map((d) => d.id)
    .join();
const left = (now: number, deleted: number): string => {
  const days = Math.max(1, 30 - Math.floor((now - deleted) / 86_400_000));
  return `${String(days)} ${plural(days, "day")}`;
};

/** Says that GitHub does not have the last changes yet, and when it has them again. */
function Backup({ waiting }: { waiting: number }): JSX.Element | null {
  const [is, set] = useState<"" | "waits" | "back">(waiting > 0 ? "waits" : "");
  useEffect(() => {
    if (waiting > 0) {
      set("waits");
      return;
    }
    if (is !== "waits") return;
    set("back");
    const id = setTimeout(() => {
      set("");
    }, 1900);
    return () => {
      clearTimeout(id);
    };
  }, [waiting]);
  if (is === "") return null;
  if (is === "back")
    return (
      <div class="banner back8" role="status">
        <Tick />
        <span>Backed up again.</span>
      </div>
    );
  return (
    <div class="banner drop" role="status">
      {ICON.offline}
      <span>
        GitHub isn't answering. {waiting} {plural(waiting, "change is", "changes are")} safe on
        devbox and will back up by {waiting === 1 ? "itself" : "themselves"}.
      </span>
    </div>
  );
}

/** One artifact as a whole page. */
export function Reader({ id }: { id: string }): JSX.Element {
  const { backend, phone, go, begin } = useUi();
  const now = useNow();
  const { value: artifact, bad } = useLive<Artifact>(backend, `artifacts/${id}`);
  const { tools, raw, at, see } = useTools(artifact, {
    pin: true,
    gone: () => {
      go("/artifacts", "pop");
    },
  });
  const back = { to: "/artifacts", label: "Artifacts" };
  if ((bad !== undefined && bad.code !== "line") || (artifact?.deleted ?? 0) > 0) {
    const name = id.startsWith("~") ? decodeURIComponent(id.slice(1)) : undefined;
    return (
      <Page ready shape={null}>
        <Head title="" back={back} />
        <Empty
          scene={name === undefined ? "drawer" : "press"}
          title={name === undefined ? "That artifact is not here" : `No artifact is called ${name}`}
          about={
            name === undefined
              ? "It was deleted. Look in Recently deleted, where it stays for 30 days."
              : "A link names it, but nobody has written it yet."
          }
        >
          <button
            type="button"
            class="btn p"
            onClick={() => {
              if (name === undefined) {
                go("/artifacts", "pop");
                return;
              }
              void backend.act({ do: "artifact-new" }).then(({ id: made }) => {
                if (made === undefined) return;
                void backend.act({ do: "artifact-title", artifact: made, title: name });
                go(`/artifacts/${made}`, "none");
              });
            }}
          >
            {name === undefined ? "See all artifacts" : "Start it"}
          </button>
        </Empty>
      </Page>
    );
  }
  const blank =
    artifact?.blocks.length === 0 || (artifact?.blocks.length === 1 && artifact.title === "");
  return (
    <Page
      ready={artifact !== undefined}
      of={[`artifacts/${id}`]}
      fixed
      shape={
        <>
          <ShapeHead />
          <div class="fillx" style={{ display: "flex" }}>
            <ShapeCard i={0} style={{ flex: 1 }}>
              <LinesShape />
            </ShapeCard>
          </div>
        </>
      }
    >
      {artifact === undefined ? null : (
        <>
          {phone ? (
            <Head title="" back={back} right={tools} bare />
          ) : (
            <header class="hd it">
              <div class="chips">
                <button
                  type="button"
                  class="btn"
                  onClick={() => {
                    go("/artifacts", "pop");
                  }}
                >
                  {ICON.back}Artifacts
                </button>
                <span class="dtag" style={{ height: "28px" }}>
                  {artifact.repo === "" ? "No repo" : artifact.repo}
                </span>
                <span class="said8">
                  {blank
                    ? "Saved as you type"
                    : `${byline(artifact.by)}, ${when(now - artifact.changed, artifact.changed)}`}
                </span>
              </div>
              <div class="chips">
                {tools}
                <button
                  type="button"
                  class="btn p"
                  onClick={() => {
                    begin({ artifact: { id: artifact.id, title: artifact.title } });
                  }}
                >
                  {ICON.plus}New session
                </button>
              </div>
            </header>
          )}
          <div class="rdc fillx wide it">
            <Turned artifact={artifact} raw={raw} {...(at === undefined ? {} : { at })} />
            <Send artifact={artifact} />
            {at === undefined ? null : (
              <Versions
                artifact={artifact}
                at={at}
                see={see}
                restored={() => {
                  see(undefined);
                }}
              />
            )}
          </div>
        </>
      )}
    </Page>
  );
}

const LinesShape = (): JSX.Element => (
  <div style={{ display: "grid", gap: "14px", padding: "12px 14px" }}>
    <Block w="62%" h={26} style={{ borderRadius: "8px" }} />
    <Block w="94%" />
    <Block w="78%" />
    <Block w="100%" h={74} style={{ borderRadius: "16px", margin: "6px 0" }} />
    <Block w="30%" h={17} />
    <Block w="90%" />
    <Block w="84%" />
    <Block w="52%" />
    <Block w="26%" h={17} style={{ marginTop: "8px" }} />
    {[70, 58, 74, 62].map((w) => (
      <span
        key={w}
        style={{
          display: "grid",
          gridTemplateColumns: "19px 1fr",
          gap: "10px",
          alignItems: "center",
        }}
      >
        <Block w={19} h={19} style={{ borderRadius: "7px" }} />
        <Block w={`${String(w)}%`} />
      </span>
    ))}
  </div>
);

const Shape = ({ phone }: { phone: boolean }): JSX.Element => (
  <>
    <ShapeHead />
    <Block w="100%" h={38} style={{ borderRadius: "19px", marginBottom: "22px" }} />
    <Block w={70} h={14} style={{ marginBottom: "12px" }} />
    <div class="apin">
      {(phone ? [0, 1] : [0, 1, 2]).map((i) => (
        <ShapeCard key={i} i={i}>
          <span
            class="sk"
            style={{ height: phone ? "92px" : "104px", margin: "-16px -16px 0", borderRadius: 0 }}
          />
          <span style={{ display: "grid", gap: "8px", marginTop: "14px" }}>
            <Block w="66%" h={13} />
            <Block w="38%" h={10} />
          </span>
        </ShapeCard>
      ))}
    </div>
    <Block w={110} h={14} style={{ margin: "24px 0 12px" }} />
    <ShapeCard i={3} style={{ padding: "0 14px" }}>
      <ShapeRows n={4} />
    </ShapeCard>
  </>
);
