import type { CSSProperties, JSX } from "preact";
import { useEffect, useRef } from "preact/hooks";
import { inUse } from "../backend.ts";
import { useNow, usePart, useUi } from "../context.ts";
import type { ClipName } from "../mech/clips.ts";
import { Mech } from "../mech/Mech.tsx";
import { useFlip, usePresence } from "../motion.ts";
import { few, gib, plural, span, wholeGib } from "../text.ts";
import type { Load, Session } from "../types.ts";
import { Gauge } from "../ui/gauge.tsx";
import { Avatar, Dot, ICON } from "../ui/icons.tsx";
import {
  Bar,
  Block,
  Count,
  Head,
  Page,
  Roll,
  Section,
  ShapeCard,
  ShapeHead,
  ShapeRows,
} from "../ui/kit.tsx";
import { WhileAsleep } from "../ui/shell.tsx";
import { Activity, Need, SessionRow, Status } from "./cards.tsx";
import type { Asking } from "./cards.tsx";

const TONE = { cc: "--pch", cx: "--blu", oc: "--lil", tm: "--gray" } as const;
const asks = (s: Session): s is Asking => s.ask !== undefined;

export const NewButton = (): JSX.Element => {
  const { begin } = useUi();
  return (
    <button
      type="button"
      class="btn p"
      onClick={() => {
        begin();
      }}
    >
      {ICON.plus}New session
    </button>
  );
};

const Gear = (): JSX.Element => {
  const { go } = useUi();
  return (
    <button
      type="button"
      class="gear"
      aria-label="Settings"
      onClick={() => {
        go("/settings", "push");
      }}
    >
      {ICON.settings}
    </button>
  );
};

export function Dashboard(): JSX.Element {
  const { phone, backend } = useUi();
  const sessions = usePart((s) => s.sessions);
  const load = usePart((s) => s.load);
  useEffect(() => {
    backend.need("sessions");
    backend.need("load");
  }, []);
  const ready = sessions !== undefined && load !== undefined;
  return (
    <Page ready={ready} shape={<Shape phone={phone} />}>
      {ready ? <Full sessions={sessions} load={load} /> : null}
    </Page>
  );
}

function Full({ sessions, load }: { sessions: Session[]; load: Load }): JSX.Element {
  const { phone, go } = useUi();
  const list = sessions
    .filter(asks)
    .toSorted(
      (a, b) =>
        Number(a.ask.stopped ?? false) - Number(b.ask.stopped ?? false) || b.ask.at - a.ask.at,
    );
  const running = sessions.filter((s) => s.state === "run");
  const shown = usePresence(list, (s) => s.id);
  const box = useRef<HTMLDivElement>(null);
  const lead = shown.findIndex((x) => x.is !== "gone");
  useFlip(box, shown.map((x) => x.item.id + x.is).join());
  const now = useNow();
  const n = list.length;
  if (shown.length === 0) {
    const agents = running.filter((s) => s.agent !== "tm").length;
    return (
      <>
        <Head
          title={phone ? "Home" : "Nothing needs you"}
          right={phone ? <Gear /> : <NewButton />}
        />
        <div class="emp it">
          <Mech clip="watch" />
          <h2>{phone ? "Nothing needs you" : "All systems holding"}</h2>
          <p>
            {agents === 0
              ? "No agent is running."
              : `${few(agents).replace(/^./, (c) => c.toUpperCase())} ${plural(agents, "agent is", "agents are")} working.`}{" "}
            DevRex will ping you the moment one gets stuck.
          </p>
          <button
            type="button"
            class="btn"
            onClick={() => {
              go("/sessions");
            }}
          >
            See what's running
          </button>
        </div>
      </>
    );
  }
  const title = (
    <>
      <Count value={n} /> {plural(n, "thing needs", "things need")} you
    </>
  );
  const needs = (
    <div class="nd it" ref={box} data-flip="">
      {shown.map((x, i) => (
        <Need key={x.item.id} s={x.item} lead={i === lead} is={x.is} />
      ))}
    </div>
  );
  if (phone) {
    const all = (
      <>
        {needs}
        <Section>Running</Section>
        <div class="card it">
          {running.map((s) => (
            <SessionRow
              key={s.id}
              s={s}
              right={
                <>
                  <span class="ela">{span(now - s.started)}</span>
                  <Dot state="run" />
                </>
              }
            />
          ))}
        </div>
        <Section>devbox</Section>
        <Reactor load={load} running={running.length} needs={n} />
      </>
    );
    return (
      <>
        <Head title={title} right={<Gear />} />
        <WhileAsleep>{all}</WhileAsleep>
      </>
    );
  }
  const room =
    load.room <= 0
      ? "devbox is awake, and full."
      : `devbox is awake, with room for ${few(load.room)} more ${plural(load.room, "agent")}.`;
  return (
    <>
      <Head title={title} about={room} right={<NewButton />} />
      <div class="dtop">
        {needs}
        <Reactor load={load} running={running.length} needs={n} />
      </div>
      <Section>Running now</Section>
      <div class="runs">
        {running.map((s) => (
          <button
            key={s.id}
            type="button"
            class="runc it"
            style={{ "--tc": `var(${TONE[s.agent]})` } as CSSProperties}
            onClick={() => {
              go(`/sessions/${s.id}`, "push");
            }}
          >
            <span class="t">
              <Avatar kind={s.agent} />
              <span class="nt">
                <b>{s.title}</b>
                <small>
                  {s.place} ·{" "}
                  {s.agent === "tm"
                    ? "Terminal"
                    : { cc: "Claude Code", cx: "Codex", oc: "opencode" }[s.agent]}
                </small>
              </span>
            </span>
            <Activity values={s.activity} />
            <span class="ft">
              <span class="st">
                <Dot state="run" />
                <Status text={s.status} />
              </span>
              <span class="ela">{span(now - s.started)}</span>
            </span>
          </button>
        ))}
      </div>
    </>
  );
}

/** devbox's load, with the machine inside the ring. */
function Reactor({
  load,
  running,
  needs,
}: {
  load: Load;
  running: number;
  needs: number;
}): JSX.Element {
  const { go } = useUi();
  const had = useRef(needs);
  const clip = useRef<ClipName>(running > 0 ? "work" : "watch");
  if (needs !== had.current) {
    clip.current = needs > had.current ? "alert" : "confirm";
    had.current = needs;
  }
  return (
    <button
      type="button"
      class="card rx it"
      onClick={() => {
        go("/devbox", "push");
      }}
      aria-label="devbox: memory, CPU and disk"
    >
      <span class="gauge">
        <Gauge load={load} />
        <Mech clip={clip.current} />
      </span>
      <span class="gl">
        <Roll value={Number(gib(inUse(load)))} digits={1} fresh />
        <span>of {gib(load.memory.total).replace(".0", "")} GiB in use</span>
      </span>
      <span class="duo">
        <span>
          <span class="p">
            CPU
            <b>
              <Roll value={Math.round(load.cpu * 100)} suffix="%" />
            </b>
          </span>
          <Bar part={load.cpu} />
        </span>
        <span>
          <span class="p">
            Disk<b>{wholeGib(load.disk.used)}</b>
          </span>
          <Bar part={load.disk.used / load.disk.total} />
        </span>
      </span>
    </button>
  );
}

function Shape({ phone }: { phone: boolean }): JSX.Element {
  const r = { borderRadius: "18px" };
  if (phone) {
    return (
      <>
        <ShapeHead />
        <div style={{ display: "grid", gap: "8px" }}>
          <ShapeCard i={0}>
            <Block w="60%" h={14} />
            <Block w="88%" h={20} style={{ margin: "16px 0" }} />
            <Block w="70%" h={36} style={r} />
          </ShapeCard>
          <ShapeCard i={1} style={{ padding: "0 14px" }}>
            <ShapeRows n={1} />
          </ShapeCard>
          <ShapeCard i={2} style={{ padding: "0 14px" }}>
            <ShapeRows n={1} />
          </ShapeCard>
        </div>
        <Block w={90} h={14} style={{ margin: "24px 0 12px" }} />
        <ShapeCard i={3} style={{ padding: "0 14px" }}>
          <ShapeRows n={3} />
        </ShapeCard>
      </>
    );
  }
  return (
    <>
      <ShapeHead />
      <div class="dtop">
        <div style={{ display: "grid", gap: "8px", alignContent: "start" }}>
          <ShapeCard i={0} style={{ padding: "20px 16px" }}>
            <div style={{ display: "grid", gap: "15px" }}>
              <Block w="38%" h={14} />
              <Block w="72%" h={22} />
              <Block w="46%" h={36} style={r} />
            </div>
          </ShapeCard>
          <ShapeCard i={1} style={{ padding: "0 16px" }}>
            <ShapeRows n={1} />
          </ShapeCard>
          <ShapeCard i={2} style={{ padding: "0 16px" }}>
            <ShapeRows n={1} />
          </ShapeCard>
        </div>
        <ShapeCard i={3}>
          <div style={{ display: "grid", justifyItems: "center", gap: "16px" }}>
            <span
              style={{
                width: "182px",
                height: "182px",
                borderRadius: "50%",
                boxShadow: "inset 0 0 0 13px var(--c2)",
              }}
            />
            <Block w={150} h={20} />
            <Block w="100%" h={8} />
          </div>
        </ShapeCard>
      </div>
      <Block w={110} h={14} style={{ margin: "24px 0 14px" }} />
      <div class="runs">
        {[4, 5, 6].map((i) => (
          <ShapeCard key={i} i={i}>
            <div style={{ display: "grid", gap: "14px" }}>
              <Block w="60%" h={14} />
              <Block w="100%" h={28} />
              <Block w="44%" h={11} />
            </div>
          </ShapeCard>
        ))}
      </div>
    </>
  );
}
