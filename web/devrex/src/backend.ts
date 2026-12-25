import type { Doc, Load } from "./types.ts";
import type { Store } from "./store.ts";

/** Something the user does. The page shows its result at once; a refusal puts it back and is said. */
export type Act =
  | { do: "answer"; session: string; ask: string; text: string }
  | { do: "send"; session: string; text: string; id: string }
  | { do: "interrupt"; session: string }
  | {
      do: "start";
      agent: string;
      repo: string;
      text: string;
      doc?: string;
      model?: string;
      effort?: string;
    }
  | { do: "end"; session: string }
  | { do: "resume"; ended: string }
  | { do: "stop"; keeper: string }
  | { do: "keep"; keeper: string }
  | { do: "sleep" }
  | { do: "wake" }
  | { do: "set"; key: string; value: unknown }
  | { do: "doc-new" }
  | { do: "doc-edit"; doc: string; block: string; markdown: string }
  | { do: "doc-check"; doc: string; block: string; done: boolean }
  | { do: "doc-pin"; doc: string; pinned: boolean }
  | { do: "doc-delete"; doc: string }
  | { do: "doc-restore"; doc: string }
  | { do: "doc-version"; doc: string; version: number }
  | { do: "comment"; doc: string; block: string; words?: string; text: string; id: string }
  | { do: "comment-drop"; doc: string; id: string }
  | { do: "comment-reply"; doc: string; id: string; text: string }
  | { do: "comments-send"; doc: string; to: string };

export interface TerminalLine {
  write(data: string): void;
  resize(cols: number, rows: number): void;
  close(): void;
}

export interface TerminalSink {
  /** The screen as it is now: what was there before goes. */
  screen(data: Uint8Array | string): void;
  data(data: Uint8Array | string): void;
  line(up: boolean): void;
  ended(): void;
}

/** Where the app's data comes from: devbox, or the demo. */
export interface Backend {
  readonly demo: boolean;
  /** Reads a part again; its page asks when it opens. */
  need(part: "sessions" | "load" | "docs" | "history" | "settings"): void;
  act(a: Act): Promise<{ id?: string }>;
  /** Holds a session's chat open until the returned function is called. */
  chat(session: string): () => void;
  terminal(session: string, sink: TerminalSink): TerminalLine;
  doc(id: string, got: (d: Doc | "gone") => void): () => void;
  docAt(id: string, version: number): Promise<Doc>;
  searchHistory(words: string): Promise<string[]>;
  signedIn(): boolean;
}

export interface App {
  store: Store;
  backend: Backend;
}

export const inUse = (l: Load): number => l.memory.parts.reduce((a, p) => a + p.bytes, 0);
