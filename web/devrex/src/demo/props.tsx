import type { JSX } from "preact";
import type { ClipName } from "../mech/clips.ts";
import { Mech } from "../mech/Mech.tsx";
import { ICON, Mark } from "../ui/icons.tsx";

// What is around DevRex and not of it: the phone's Lock Screen and the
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

interface Push {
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
