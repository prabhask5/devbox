// The rows and cards Settings is made of.
import type { ComponentChildren, JSX } from "preact";
import type { Presence } from "../motion.ts";
import { ICON } from "./icons.tsx";

/** One line of a list: what it is, how it stands, and what can be done, or the page it opens. */
export function Row({
  title,
  about,
  icon,
  press,
  children,
  local = false,
  of = "",
}: {
  title: ComponentChildren;
  about?: ComponentChildren;
  icon?: JSX.Element | undefined;
  /** It opens something: the whole line is the button. */
  press?: () => void;
  children?: ComponentChildren;
  /** It needs no server. */
  local?: boolean;
  of?: Presence;
}): JSX.Element {
  const body = (
    <>
      {icon === undefined ? null : <span class="av tm">{icon}</span>}
      <span class="tx9">
        <b>{title}</b>
        {about === undefined || about === "" ? null : <small>{about}</small>}
      </span>
      {children}
    </>
  );
  const name = `srow ${icon === undefined ? "" : "g"} ${of}`;
  return press === undefined ? (
    <div class={name} {...(local ? { "data-local": "" } : {})}>
      {body}
    </div>
  ) : (
    <button type="button" class={`${name} plain`} data-local onClick={press}>
      {body}
      <i class="go9">{ICON.forward}</i>
    </button>
  );
}

export const Card = ({
  title,
  children,
  note,
}: {
  title?: string;
  children: ComponentChildren;
  note?: string;
}): JSX.Element => (
  <>
    {title === undefined ? null : <h2 class="sec it">{title}</h2>}
    <div class="card list9 it">{children}</div>
    {note === undefined ? null : <p class="note2 it">{note}</p>}
  </>
);

/** One of a few, by the system's own list. */
export const Choose = ({
  value,
  options,
  set,
  name,
}: {
  value: string;
  options: [string, string][];
  set: (v: string) => void;
  name: string;
}): JSX.Element => (
  <label class="btn pickc">
    <span key={value}>{options.find(([v]) => v === value)?.[1] ?? value}</span>
    <i class="dn9">{ICON.forward}</i>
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
