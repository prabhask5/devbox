import type { JSX } from "preact";
import { useEffect, useRef, useState } from "preact/hooks";
import { useKept, useNow, usePart, useUi } from "../context.ts";
import { useFlip } from "../motion.ts";
import { day, plain, plural, span, tokens } from "../text.ts";
import { Empty } from "../ui/empty.tsx";
import { Avatar, ICON } from "../ui/icons.tsx";
import { Block, Does, Head, Page, ShapeCard, ShapeHead } from "../ui/kit.tsx";
import { WhileAsleep } from "../ui/shell.tsx";
import { AsleepPill } from "./artifacts.tsx";
import { Eyes } from "../ui/eyes.tsx";

export function History(): JSX.Element {
  const { backend, phone } = useUi();
  const list = usePart((s) => s.history);
  useEffect(() => backend.need("history"), []);
  return (
    <Page
      ready={list !== undefined}
      of={["history"]}
      shape={
        <>
          <ShapeHead />
          <ListShape />
        </>
      }
    >
      <Head
        title="History"
        {...(phone
          ? { right: <AsleepPill short /> }
          : { about: "Ended sessions. Search them, or pick one up where it stopped." })}
      />
      <WhileAsleep>
        <Ended />
      </WhileAsleep>
    </Page>
  );
}

export const ListShape = (): JSX.Element => (
  <>
    <Block w="100%" h={44} style={{ borderRadius: "14px", marginBottom: "22px" }} />
    {[0, 1, 2, 3].map((i) => (
      <ShapeCard key={i} i={i} style={{ marginBottom: "8px" }}>
        <div class="skr" style={{ height: "62px" }}>
          <span class="sk" />
          <span style={{ display: "grid", gap: "9px" }}>
            <Block w="38%" h={13} />
            <Block w="74%" h={11} />
          </span>
          <span class="sk" />
        </div>
      </ShapeCard>
    ))}
  </>
);

/** Ended sessions by day, with the search over their prompts and transcripts. */
function Ended(): JSX.Element {
  const { backend, toast, refused, go } = useUi();
  const list = usePart((s) => s.history) ?? [];
  const now = useNow(60_000);
  const [words, type] = useKept<string>("words", "");
  const [found, find] = useState<string[]>();
  const [seeks, seek] = useState(false);
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => backend.need("history"), []);
  useEffect(() => {
    if (words.trim() === "") {
      find(undefined);
      seek(false);
      return;
    }
    let on = true;
    seek(true);
    backend.read<string[]>(`history?q=${encodeURIComponent(plain(words))}`).then(
      (ids) => {
        if (!on) return;
        seek(false);
        find(ids);
      },
      () => {
        if (!on) return;
        seek(false);
        refused();
      },
    );
    return () => {
      on = false;
    };
  }, [words]);
  const shown = found === undefined ? list : list.filter((h) => found.includes(h.id));
  useFlip(box, shown.map((h) => h.id).join());
  let had = "";
  return (
    <>
      <label class="search it">
        {seeks ? <Eyes mood="work" /> : ICON.search}
        <input
          type="search"
          value={words}
          placeholder="Search prompts and transcripts"
          aria-label="Search prompts and transcripts"
          onInput={(e) => {
            type(e.currentTarget.value);
          }}
        />
      </label>
      <div class="hs2" ref={box} data-flip="">
        {shown.map((h) => {
          const d = day(h.ended, now);
          const first = d !== had;
          had = d;
          return (
            <div key={h.id}>
              {first ? <h2 class="day it">{d}</h2> : <div style={{ height: "8px" }} />}
              <article class="hc it" data-key={h.id}>
                <Avatar kind={h.agent} />
                <b>{h.title}</b>
                {h.gone === true ? (
                  <em class="gone9">Transcript gone</em>
                ) : (
                  <Does
                    class="btn"
                    does={() =>
                      backend.act({ do: "resume", session: h.id }).then(
                        () => {
                          toast(`${h.title} goes on`);
                          go(`/sessions/${h.id}`, "push");
                        },
                        () => {
                          refused();
                        },
                      )
                    }
                  >
                    Resume
                  </Does>
                )}
                <span />
                <div>
                  <p>{h.summary}</p>
                  <div class="mt">
                    <span>{span(h.took)}</span>
                    <span>
                      {h.files} {plural(h.files, "file")}
                    </span>
                    <span>{tokens(h.tokens)} tokens</span>
                  </div>
                </div>
              </article>
            </div>
          );
        })}
        {shown.length === 0 ? (
          words === "" ? (
            <Empty
              scene="drawer"
              title="The archive is empty"
              about="A session that ends is filed here with what it did. For 7 days you can pick it up where it stopped."
            />
          ) : (
            <Empty scene="search" title="Nothing matches" about="Try fewer words." />
          )
        ) : null}
      </div>
    </>
  );
}
