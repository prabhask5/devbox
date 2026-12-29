import type { JSX } from "preact";
import { useEffect, useRef, useState } from "preact/hooks";
import { useUi } from "../context.ts";
import type { Ui } from "../context.ts";
import { Mech } from "../mech/Mech.tsx";
import type { ClipName } from "../mech/clips.ts";
import { Scene } from "../mech/Scene.tsx";
import { after } from "../motion.ts";
import { useLive } from "../store.ts";
import { AGENT } from "../text.ts";
import type { Bot, SigningIn } from "../types.ts";
import { Copy } from "../ui/copy.tsx";
import { Wait } from "../ui/eyes.tsx";
import { Avatar, ICON } from "../ui/icons.tsx";
import { css } from "../ui/kit.tsx";

/** Opens the sign-in to an agent, over whatever page needs it. */
export function signInTo(ui: Ui, kind: Bot): void {
  ui.sheet((close) => <AgentSignIn kind={kind} close={close} />, `Sign in to ${AGENT[kind]}`, 480);
}

/** What DevRex does at each step. */
const CLIP: Record<SigningIn["step"], ClipName> = {
  starts: "keys",
  choose: "watch",
  type: "watch",
  page: "alert",
  checks: "work",
  done: "ready",
  failed: "fault",
};

/** Signing in to an agent: its own sign-in runs on devbox, and its questions are asked here. */
function AgentSignIn({ kind, close }: { kind: Bot; close: () => void }): JSX.Element {
  const { backend, refused, toast } = useUi();
  const [begun, begin] = useState(0);
  const live = useLive<SigningIn>(backend, begun === 0 ? undefined : `agents/${kind}/in`);
  const [sent, wait] = useState(false);
  const is: SigningIn = sent ? { step: "checks" } : (live.value ?? { step: "starts" });
  const over = useRef(false);
  const start = (): void => {
    backend.act({ do: "agent-in", kind }).then(
      () => {
        begin((n) => n + 1);
        live.again();
      },
      () => {
        close();
        refused();
      },
    );
  };
  useEffect(() => {
    start();
    // Left in the middle, it ends on devbox too.
    return () => {
      if (!over.current) void backend.act({ do: "agent-cancel", kind }).catch(() => undefined);
    };
  }, []);
  const key = JSON.stringify(live.value ?? {});
  useEffect(() => {
    wait(false);
  }, [key]);
  useEffect(() => {
    if (is.step !== "done") return;
    over.current = true;
    return after(2200, () => {
      close();
      toast(`${AGENT[kind]} is signed in`);
    });
  }, [is.step]);
  const answer = (text: string): void => {
    wait(true);
    backend.act({ do: "agent-answer", kind, text }).catch(() => {
      wait(false);
      refused();
    });
  };
  return (
    <div class="in9">
      <div class={`port9 ${is.step}`}>
        <Mech clip={CLIP[is.step]} />
        <Avatar kind={kind} />
      </div>
      <h3>{is.step === "done" ? "Signed in" : `Sign in to ${AGENT[kind]}`}</h3>
      <div class="st9" key={`${is.step}${is.label ?? ""}`}>
        <Step is={is} kind={kind} answer={answer} again={start} />
      </div>
    </div>
  );
}

function Step({
  is,
  kind,
  answer,
  again,
}: {
  is: SigningIn;
  kind: Bot;
  answer: (text: string) => void;
  again: () => void;
}): JSX.Element {
  const [text, type] = useState("");
  const [find, look] = useState("");
  const field = (label: string, holder: string, secret: boolean): JSX.Element => (
    <form
      onSubmit={(e) => {
        e.preventDefault();
        if (text.trim() !== "") answer(text.trim());
      }}
    >
      <label class="box9">
        <span>{label}</span>
        <input
          {...(secret ? { type: "password" as const } : { type: "text" as const })}
          autocomplete="off"
          autocapitalize="off"
          spellcheck={false}
          value={text}
          placeholder={holder}
          onInput={(e) => {
            type(e.currentTarget.value);
          }}
        />
      </label>
      <button type="submit" class="btn p wide" disabled={text.trim() === ""}>
        Go on
      </button>
    </form>
  );
  switch (is.step) {
    case "starts":
      return <Wait label={`Asking ${AGENT[kind]} how`} />;
    case "checks":
      return <Wait label="Looking at it" />;
    case "choose": {
      const options = is.options ?? [];
      const shown = options.filter((o) => o.label.toLowerCase().includes(find.toLowerCase()));
      return (
        <>
          {is.label === undefined ? null : <p class="sub2">{is.label}</p>}
          {options.length > 8 ? (
            <label class="search">
              {ICON.search}
              <input
                type="search"
                value={find}
                placeholder="Find one"
                aria-label="Find one"
                onInput={(e) => {
                  look(e.currentTarget.value);
                }}
              />
            </label>
          ) : null}
          <div class="ways9">
            {shown.map((o, i) => (
              <button
                type="button"
                key={o.value}
                style={css({ "--i": Math.min(i, 10) })}
                onClick={() => {
                  answer(o.value);
                }}
              >
                <span>
                  <b>{o.label}</b>
                  {o.note === undefined ? null : <small>{o.note}</small>}
                </span>
                {ICON.forward}
              </button>
            ))}
            {shown.length === 0 ? <p class="sub2">None is called that.</p> : null}
          </div>
        </>
      );
    }
    case "type":
      return field(is.label ?? "Key", is.placeholder ?? "", is.secret === true);
    case "page":
      return (
        <>
          <ol class="how9">
            {is.code === undefined ? null : (
              <li>
                <span>Copy this code</span>
                <Copy text={is.code} class="code9" />
              </li>
            )}
            <li>
              <span>
                {is.takes === true
                  ? "Sign in there, and copy the code it gives you"
                  : "Sign in there"}
              </span>
              <a class="btn p wide" href={is.url ?? ""} target="_blank" rel="noreferrer">
                {ICON.link}
                Open its page
              </a>
            </li>
            {is.takes === true ? (
              <li>{field("Paste the code here", "Code", false)}</li>
            ) : (
              <li>
                <Wait label="Then come back: this goes on by itself" />
              </li>
            )}
          </ol>
          {is.text === undefined ? null : <p class="sub2">{is.text}</p>}
        </>
      );
    case "done":
      return (
        <>
          <Scene name="handshake" />
          <p class="sub2">{is.text ?? "New sessions can use it now."}</p>
        </>
      );
    case "failed":
      return (
        <>
          <p class="sub2">{is.text ?? "It did not let DevRex in."}</p>
          <button type="button" class="btn p wide" onClick={again}>
            Try again
          </button>
        </>
      );
  }
}
