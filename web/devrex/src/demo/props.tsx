import type { JSX } from "preact";
import { useState } from "preact/hooks";
import type { ClipName } from "../mech/clips.ts";
import { Mech } from "../mech/Mech.tsx";
import { ICON, Mark } from "../ui/icons.tsx";
import type { World } from "./world.ts";

// What is around DevRex and not of it: the phone's Lock Screen, the dashboard's own page, the
// editor. Only the demo draws them, to show what happens there.

/** The machine alone on its stage. */
export const Solo = ({
  clip,
  progress,
  title,
  about,
}: {
  clip: ClipName;
  progress?: number;
  title: string;
  about: string;
}): JSX.Element => (
  <section class="full">
    <div class="big">
      <Mech clip={clip} {...(progress === undefined ? {} : { progress })} />
      <h2>{title}</h2>
      <p>{about}</p>
    </div>
  </section>
);

export interface Push {
  title: string;
  text: string;
}
export const Lock = ({
  pushes,
  open,
  away = false,
}: {
  pushes: Push[];
  open?: () => void;
  away?: boolean;
}): JSX.Element => (
  <div class={`lock ${away ? "away" : ""}`}>
    <div class="dt">Friday 25 December</div>
    <div class="tm2">9:41</div>
    {pushes.map((p) => (
      <button type="button" class="lk grown8" key={p.title} onClick={open}>
        <span class="t">
          <span class="mark pmk">
            <Mark />
          </span>
          <span>
            <b>{p.title}</b>
            <small>{p.text}</small>
          </span>
          <span class="when">now</span>
        </span>
      </button>
    ))}
  </div>
);

/** The standards dashboard's own page, asking whether to let DevRex in. */
export function Pair({ world, over }: { world: World; over: () => void }): JSX.Element {
  const [busy, set] = useState(false);
  const [out, leave] = useState(false);
  const end = (state: "in" | "no", ms: number): void => {
    set(state === "in");
    setTimeout(() => {
      leave(true);
      world.pairing = state;
      setTimeout(over, 330);
    }, ms);
  };
  return (
    <div class={`bsh ${out ? "out" : ""}`}>
      <div class="bbar">
        <span>Cancel</span>
        <b>{ICON.lock}ci.example.com</b>
        <i />
      </div>
      <div class="bpg">
        <h4>Let DevRex in?</h4>
        <p>
          It can do what this page does: see every repository, merge, release and close. Say yes
          only if you have just asked for this in the app. You can remove it in Settings.
        </p>
        <p style={{ marginBottom: 0 }}>Compare: DevRex has to show the same six signs.</p>
        <p class="sgn">K7qX2m</p>
        <div class="two">
          <button
            type="button"
            onClick={() => {
              end("no", 100);
            }}
          >
            Not now
          </button>
          <button
            type="button"
            class="y"
            onClick={() => {
              end("in", 1000);
            }}
          >
            {busy ? (
              <>
                <span class="spin" />
                Letting it in…
              </>
            ) : (
              "Let it in"
            )}
          </button>
        </div>
      </div>
    </div>
  );
}

const CODE = `export function Saved() {
  const items = useSaved();
  if (items === undefined) return <Shape />;
  return (
    <List>
      {items.map((a) => (
        <Row key={a.id} article={a} />
      ))}
    </List>
  );
}`;

/** The editor, seen from outside. */
export const Editor = (): JSX.Element => (
  <div class="ed in8">
    <div class="a1">
      {ICON.file}
      {ICON.search}
      {ICON.branch}
      {ICON.bolt}
    </div>
    <div class="a2">
      <b>reader</b>
      {["web", "  pages"].map((x) => (
        <div key={x}>{x}</div>
      ))}
      <u> Saved.tsx</u>
      {["    Library.tsx", "  styles", "tests", "package.json"].map((x) => (
        <div key={x}>{x}</div>
      ))}
    </div>
    <div class="a3">
      {CODE.split(/\b(export function|const|if|return|undefined)\b/).map((w, i) =>
        i % 2 === 0 ? w : w === "undefined" ? <em key={i}>{w}</em> : <i key={i}>{w}</i>,
      )}
    </div>
    <div class="a4">
      <em>~/code/reader</em> git status{"\n"}
      <s>On branch main, clean</s>
      {"\n"}
      <em>~/code/reader</em> ▌
    </div>
  </div>
);
