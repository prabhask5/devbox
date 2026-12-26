import type { CSSProperties, JSX } from "preact";
import { useEffect, useRef, useState } from "preact/hooks";
import { inUse } from "../backend.ts";
import { useNow, usePart, useUi } from "../context.ts";
import { Mech } from "../mech/Mech.tsx";
import { reduced, usePresence } from "../motion.ts";
import { clock, gib, size, span, wholeGib } from "../text.ts";
import type { Load } from "../types.ts";
import { colourOf } from "../ui/gauge.tsx";
import { Avatar, Dot, ICON } from "../ui/icons.tsx";
import { Block, Head, Page, Roll, Section, ShapeCard, ShapeHead } from "../ui/kit.tsx";
import { useAsk } from "./sheets.tsx";

export function Devbox(): JSX.Element {
  const { phone, backend } = useUi();
  const load = usePart((s) => s.load);
  useEffect(() => {
    backend.need("load");
    backend.need("log");
  }, []);
  return (
    <Page ready={load !== undefined} shape={<Shape phone={phone} />}>
      {load === undefined ? null : <Full load={load} />}
    </Page>
  );
}

function Full({ load }: { load: Load }): JSX.Element {
  const { phone, backend, toast, begin } = useUi();
  const power = usePart((s) => s.power);
  const log = usePart((s) => s.log) ?? [];
  const now = useNow();
  const ask = useAsk();
  const { total, parts } = load.memory;
  const used = inUse(load);
  const free = total - used;
  const of = gib(total).replace(".0", "");
  const [stopping, stop] = useState<string[]>([]);
  const keepers = usePresence(load.keeping, (k) => k.id);
  const minutes = Math.round(load.sleepsAfter / 60_000);
  return (
    <>
      <Head
        title="devbox"
        {...(phone
          ? {
              right: (
                <span class="pill">
                  <Dot state="run" />
                  {power.state}
                </span>
              ),
            }
          : {
              about: `${String(load.cpus)} CPUs, ${of} GiB of memory, ${wholeGib(load.disk.total)} of disk`,
              right: (
                <button
                  type="button"
                  class="btn"
                  onClick={() => {
                    const sleep = (): void => {
                      backend.act({ do: "sleep" }).catch((e: unknown) => {
                        toast(e instanceof Error ? e.message : "devbox stays awake");
                      });
                    };
                    const busy = load.keeping.map((k) => k.name);
                    if (busy.length === 0 && load.awake === undefined) sleep();
                    else
                      ask({
                        title: "Put devbox to sleep",
                        text: `${[...(load.awake === undefined ? [] : [load.awake.replace(/\.$/, "")]), ...busy].join(", ")}. It is frozen with its memory, and goes on after the wake.`,
                        yes: "Put to sleep",
                        go: sleep,
                      });
                  }}
                >
                  Put to sleep
                </button>
              ),
            })}
      />
      {load.room <= 0 ? (
        <div class="banner a drop" role="status">
          {ICON.warn}
          <span>devbox is nearly full. A new agent needs about 700 MiB; {size(free)} is free.</span>
          <button
            type="button"
            class="btn"
            onClick={() => {
              begin();
            }}
          >
            Open anyway
          </button>
        </div>
      ) : null}
      <div class="btop">
        <div class="card cw it">
          <div class="ct">
            <span>Memory</span>
            <span class="gl">
              <Roll value={Number(gib(used))} digits={1} />
              <span>of {of} GiB</span>
            </span>
          </div>
          <Chart values={load.history} total={total} />
        </div>
        {phone ? null : (
          <div class="card slp it">
            <Mech clip="watch" />
            <div>
              <b>Awake for {span(now - power.since)}</b>
              <p>
                {load.awake === undefined ? "" : `${load.awake} `}It sleeps {minutes} minutes after
                the last agent stops.
              </p>
            </div>
          </div>
        )}
      </div>
      <Section>What's using it</Section>
      <div class="card it" style={{ padding: "18px" }}>
        <div class="stack">
          {parts.map((p, i) => (
            <i
              key={p.name}
              style={
                {
                  "--c": `var(${colourOf(p, i)})`,
                  "--w": `${String((p.bytes / used) * 100)}%`,
                } as CSSProperties
              }
            />
          ))}
        </div>
        <div class="leg">
          {parts.map((p, i) => (
            <p key={p.name} style={{ "--c": `var(${colourOf(p, i)})` } as CSSProperties}>
              <span>{p.name}</span>
              <b>{size(p.bytes)}</b>
            </p>
          ))}
        </div>
      </div>
      <h2 class="sec it">
        Keeping it awake
        {load.keeping.filter((k) => k.agent !== true).length < 2 ? null : (
          <button
            type="button"
            class="btn"
            onClick={() => {
              stop(load.keeping.map((k) => k.id));
              backend.act({ do: "stop-rest" }).then(
                () => {
                  toast("Stopped, except agents", { tick: true });
                },
                () => {
                  stop([]);
                  toast("Not everything stopped");
                },
              );
            }}
          >
            Stop everything except agents
          </button>
        )}
      </h2>
      <div class="card ka it">
        {keepers.map(({ item: k, is }) => (
          <div class={`row ${is}`} key={k.id}>
            <Avatar kind="tm" {...(k.leftover ? { glyph: "warn" as const } : {})} />
            <div>
              <b>{k.name}</b>
              <small>
                {k.kept === true ? (
                  <span class="keptk">{ICON.tick}Kept until you stop it</span>
                ) : (
                  k.why
                )}
              </small>
            </div>
            <div class="rt">
              <button
                type="button"
                class="btn w"
                disabled={stopping.includes(k.id)}
                onClick={() => {
                  const go = (): void => {
                    stop((l) => [...l, k.id]);
                    backend.act({ do: "stop", keeper: k.id }).then(
                      () => {
                        toast(k.bytes > 0 ? `Stopped, ${size(k.bytes)} back` : "Stopped", {
                          tick: true,
                          ms: 2000,
                        });
                      },
                      () => {
                        stop((l) => l.filter((x) => x !== k.id));
                        toast("It did not stop");
                      },
                    );
                  };
                  if (k.agent === true)
                    ask({
                      title: `Stop ${k.name}`,
                      text: "Its agent is at work. What it does now ends; its session stays open.",
                      yes: "Stop it",
                      danger: true,
                      go,
                    });
                  else go();
                }}
              >
                {stopping.includes(k.id) ? <span class="spin" /> : "Stop"}
              </button>
              {k.kept === true || k.agent === true ? null : (
                <button
                  type="button"
                  class="btn"
                  onClick={() => {
                    backend.act({ do: "keep", keeper: k.id }).catch(() => {
                      toast("It was not kept");
                    });
                  }}
                >
                  Keep
                </button>
              )}
            </div>
          </div>
        ))}
        {keepers.length === 0 ? (
          <div class="srow">
            <div>
              <small>
                Only agents at work. It sleeps {minutes} minutes after the last one stops.
              </small>
            </div>
          </div>
        ) : null}
      </div>
      {log.length === 0 ? null : (
        <>
          <Section>Today</Section>
          <div class="card dayl it">
            {log.map((l) => (
              <p
                key={l.at}
                style={
                  {
                    "--c": `var(${{ awake: "--acc", woke: "--acc", slept: "--blu", off: "--amb" }[l.what]})`,
                  } as CSSProperties
                }
              >
                <span>{l.what === "awake" ? "now" : clock(l.at)}</span>
                <i />
                <span>
                  {l.text}
                  <small>{l.why}</small>
                </span>
              </p>
            ))}
          </div>
        </>
      )}
    </>
  );
}

const W = 640;
const H = 158;

function Chart({ values, total }: { values: number[]; total: number }): JSX.Element {
  const svg = useRef<SVGSVGElement>(null);
  useEffect(() => {
    if (reduced()) return;
    svg.current?.animate(
      [{ clipPath: "inset(-10px 100% -10px 0)" }, { clipPath: "inset(-10px 0 -10px 0)" }],
      { duration: 1200, easing: "cubic-bezier(.2,.8,.2,1)" },
    );
  }, []);
  const y = (v: number): number => H - (v / total) * H;
  const d = `M${values.map((v, i) => `${((i / Math.max(1, values.length - 1)) * W).toFixed(1)} ${y(v).toFixed(1)}`).join(" L")}`;
  const step = Math.max(1, Math.round(total / 1024 ** 3 / 2.5));
  const mark = (n: number): number => y(n * step * 1024 ** 3);
  return (
    <>
      <div class="cwr">
        <svg
          ref={svg}
          class="chart"
          viewBox={`0 0 ${String(W)} ${String(H)}`}
          preserveAspectRatio="none"
          role="img"
          aria-label="Memory in use over the last ten minutes"
        >
          <defs>
            <linearGradient id="cfill" x1="0" y1="0" x2="0" y2="1">
              <stop offset="0" stop-color="#8fe8cf" stop-opacity=".34" />
              <stop offset="1" stop-color="#8fe8cf" stop-opacity=".02" />
            </linearGradient>
          </defs>
          {[0, 1, 2].map((n) => (
            <line key={n} class="gd" x1="0" x2={W} y1={mark(n)} y2={mark(n)} />
          ))}
          <path class="ar" d={`${d} L${String(W)} ${String(H)} L0 ${String(H)}Z`} />
          <path class="ln" d={d} />
        </svg>
        <span style={{ top: `${String(mark(2))}px` }}>{2 * step} GiB</span>
        <span style={{ top: `${String(mark(1))}px` }}>{step} GiB</span>
      </div>
      <div class="cwx">
        <span>10 min ago</span>
        <span>now</span>
      </div>
    </>
  );
}

const Shape = ({ phone }: { phone: boolean }): JSX.Element => (
  <>
    <ShapeHead />
    <div class="btop">
      <ShapeCard i={0}>
        <Block w={80} h={14} />
        <Block w="100%" h={158} style={{ marginTop: "22px", borderRadius: "14px" }} />
      </ShapeCard>
      {phone ? null : (
        <ShapeCard i={1}>
          <div style={{ display: "grid", justifyItems: "center", gap: "14px" }}>
            <span
              style={{
                width: "120px",
                height: "120px",
                borderRadius: "60px",
                background: "var(--c2)",
              }}
            />
            <Block w={150} h={14} />
            <Block w={120} />
          </div>
        </ShapeCard>
      )}
    </div>
    <Block w={130} h={14} style={{ margin: "24px 0 12px" }} />
    <ShapeCard i={2}>
      <Block w="100%" h={16} />
      <div class="leg" style={{ marginTop: "16px" }}>
        {[0, 1, 2, 3, 4].map((i) => (
          <Block key={i} w="88%" />
        ))}
      </div>
    </ShapeCard>
  </>
);
