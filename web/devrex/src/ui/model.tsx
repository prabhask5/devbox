import type { JSX } from "preact";
import type { Bot, Model, Settings } from "../types.ts";
import { ICON } from "./icons.tsx";
import { css } from "./kit.tsx";

/** What an agent calls a model: its id where its name is not enough. */
const idOf = (m: Model): string => m.id ?? m.name;
const modelOf = (models: Model[], v: string): Model | undefined =>
  models.find((m) => idOf(m) === v || m.name === v);

/** What a new session starts with. "" is the agent's own choice, which goes on with its releases. */
export interface Picked {
  model: string;
  effort: string;
}

/** The model that is used for a choice, the agent's own for none. */
export const used = (models: Model[], v: string): Model | undefined =>
  modelOf(models, v) ?? models.find((m) => m.default === true) ?? models[0];

/** How a choice reads: "Opus 5.6", or nothing where the agent did not say what it has. */
export const modelName = (models: Model[], v: string): string => used(models, v)?.name ?? v;
export const effortName = (models: Model[], p: Picked): string => {
  const m = used(models, p.model);
  const e = m?.efforts.find((x) => x.toLowerCase() === p.effort.toLowerCase());
  return e ?? m?.effort ?? (m === undefined || m.efforts.length === 0 ? "" : "Its own");
};

/** What one agent starts with, by the settings. An effort its model does not have is none. */
export function startsWith(all: Settings | undefined, kind: Bot): Picked {
  const models = all?.agents.find((a) => a.kind === kind)?.models ?? [];
  const model = all?.models[kind] ?? "";
  const effort = all?.efforts[kind] ?? "";
  const has = used(models, model)?.efforts.some((e) => e.toLowerCase() === effort.toLowerCase());
  return { model, effort: has === true ? effort : "" };
}

/** An agent's own models with their versions, by whom they come from where there are several. */
export function ModelList({
  models,
  value,
  pick,
}: {
  models: Model[];
  value: string;
  pick: (v: string) => void;
}): JSX.Element {
  const own = models.find((m) => m.default === true);
  const now = modelOf(models, value);
  const row = (v: string, name: string, about: string, i: number, on: boolean): JSX.Element => (
    <button
      type="button"
      key={v}
      role="radio"
      aria-checked={on}
      style={css({ "--i": Math.min(i, 12) })}
      onClick={() => {
        pick(v);
      }}
    >
      <i class="orb">{ICON.tick}</i>
      <span>
        <b>{name}</b>
        {about === "" ? null : <small>{about}</small>}
      </span>
    </button>
  );
  return (
    <div class="mods" role="radiogroup" aria-label="Model">
      {own === undefined
        ? null
        : row(
            "",
            `${own.name}, its default`,
            "Changes when the agent's own choice does",
            0,
            now === undefined,
          )}
      {models
        .filter((m) => m !== own || m === now)
        .map((m, i) => row(idOf(m), m.name, m.about, i + 1, m === now))}
    </div>
  );
}

/** How hard it thinks: a cell for each step, lit up to the one chosen. */
export function EffortDial({
  models,
  value,
  pick,
}: {
  models: Model[];
  value: Picked;
  pick: (effort: string) => void;
}): JSX.Element | null {
  const efforts = used(models, value.model)?.efforts ?? [];
  if (efforts.length === 0) return null;
  const shown = effortName(models, value);
  const at = efforts.findIndex((e) => e === shown);
  return (
    <div class="dial" role="radiogroup" aria-label="Effort" style={css({ "--n": efforts.length })}>
      {efforts.map((e, i) => (
        <button
          type="button"
          key={e}
          role="radio"
          aria-checked={i === at}
          class={i <= at ? "lit" : ""}
          style={css({ "--i": i, "--h": (i + 1) / efforts.length })}
          onClick={() => {
            pick(e);
          }}
        >
          <i />
          {e}
        </button>
      ))}
    </div>
  );
}
