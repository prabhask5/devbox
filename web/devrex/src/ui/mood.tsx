import type { JSX } from "preact";
import { useState } from "preact/hooks";
import { useUi } from "../context.ts";
import type { Model } from "../types.ts";
import { ICON } from "./icons.tsx";
import { Menu, css } from "./kit.tsx";
import { EffortDial, ModelList, effortName, modelName, used } from "./model.tsx";
import type { Picked } from "./model.tsx";

/** The model and, beside it, how hard it thinks: two choices, each with a list of its own. On a
 * phone it comes from the bottom, on a computer it opens over its button. */
export function Mood({
  models,
  value,
  set,
  off = false,
}: {
  models: Model[];
  value: Picked;
  set: (p: Picked) => void;
  off?: boolean;
}): JSX.Element | null {
  const { phone, sheet } = useUi();
  const [open, show] = useState<"model" | "effort">();
  if (models.length === 0 && value.model === "") return null;
  const efforts = used(models, value.model)?.efforts ?? [];
  const effort = effortName(models, value);
  const list = (close: () => void): JSX.Element => (
    <ModelList
      models={models}
      value={value.model}
      pick={(model) => {
        const has = used(models, model)?.efforts.includes(value.effort) === true;
        set({ model, effort: has ? value.effort : "" });
        close();
      }}
    />
  );
  const dial = (close: () => void): JSX.Element => (
    <EffortDial
      models={models}
      value={value}
      pick={(e) => {
        set({ ...value, effort: e });
        close();
      }}
    />
  );
  const press = (what: "model" | "effort"): void => {
    if (!phone) {
      show(open === what ? undefined : what);
      return;
    }
    sheet(
      (close) => (
        <>
          <h3>{what === "model" ? "Model" : "Effort"}</h3>
          {what === "model" ? null : <p class="sub2">How long it thinks before it acts.</p>}
          {what === "model" ? list(close) : dial(close)}
        </>
      ),
      what === "model" ? "Model" : "Effort",
    );
  };
  const close = (): void => {
    show(undefined);
  };
  const lit = efforts.indexOf(effort) + 1;
  return (
    <>
      <span class="menuw">
        {open === "model" ? (
          <Menu close={close} class="up9">
            {list(close)}
          </Menu>
        ) : null}
        <button
          type="button"
          class="chip"
          disabled={off}
          aria-expanded={open === "model"}
          aria-label={`Model: ${modelName(models, value.model)}`}
          onClick={() => {
            press("model");
          }}
        >
          {ICON.model}
          <span key={value.model} class="flips">
            {modelName(models, value.model)}
          </span>
        </button>
      </span>
      {efforts.length === 0 ? null : (
        <span class="menuw">
          {open === "effort" ? (
            <Menu close={close} class="up9 slim9">
              {dial(close)}
            </Menu>
          ) : null}
          <button
            type="button"
            class="chip"
            disabled={off}
            aria-expanded={open === "effort"}
            aria-label={`Effort: ${effort}`}
            onClick={() => {
              press("effort");
            }}
          >
            <span class="cells" style={css({ "--n": efforts.length })} aria-hidden="true">
              {efforts.map((e, i) => (
                <i key={e} class={i < lit ? "lit" : ""} style={css({ "--i": i })} />
              ))}
            </span>
            <span key={effort} class="flips">
              {effort}
            </span>
          </button>
        </span>
      )}
    </>
  );
}
