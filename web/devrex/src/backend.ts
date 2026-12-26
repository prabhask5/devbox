import type { Store } from "./store.ts";
import type { AgentKind, Load, Schedule } from "./types.ts";

/** Something the user does. The page shows its result at once; a refusal puts it back and is said. */
export type Act =
  | { do: "answer"; session: string; ask: string; answers: string[][] }
  | { do: "send"; session: string; text: string; id: string; images?: string[]; plan?: boolean }
  | { do: "interrupt"; session: string }
  | { do: "model"; session: string; model: string; effort: string }
  | { do: "start"; start: Start }
  | { do: "end"; session: string }
  | { do: "resume"; session: string }
  | { do: "shots"; session: string }
  | { do: "spot"; session: string; shot: string; x: number; y: number; text: string; id: string }
  | { do: "spots-send"; session: string }
  | { do: "machine-stop"; machine: string }
  | { do: "schedule"; schedule: Omit<Schedule, "id"> & { id?: string } }
  | { do: "schedule-run"; id: string }
  | { do: "schedule-drop"; id: string }
  | { do: "stop"; keeper: string }
  | { do: "stop-rest" }
  | { do: "keep"; keeper: string }
  | { do: "sleep" }
  | { do: "wake" }
  | { do: "stay" }
  | { do: "sign-in"; how: "passkey" | "pin"; pin?: string }
  | { do: "passkey-make" }
  /** The sign-in was shown to have worked, and the app may come. */
  | { do: "in" }
  | { do: "pushes" }
  | { do: "set"; key: string; value: unknown }
  | { do: "doc-new" }
  | { do: "doc-title"; doc: string; title: string }
  | { do: "doc-edit"; doc: string; block: string; markdown: string }
  /** The user is in an element, or left it: what others change in it waits meanwhile. */
  | { do: "doc-hold"; doc: string; block: string; on: boolean }
  | { do: "doc-check"; doc: string; block: string; done: boolean }
  | { do: "doc-pin"; doc: string; pinned: boolean }
  | { do: "doc-delete"; doc: string }
  | { do: "doc-restore"; doc: string }
  | { do: "doc-version"; doc: string; version: number }
  | { do: "comment"; doc: string; block: string; words?: string; text: string; id: string }
  | { do: "comment-drop"; doc: string; id: string }
  | { do: "comment-reply"; doc: string; id: string; text: string }
  | { do: "comments-send"; doc: string; to: string }
  | { do: "pull"; repo: string; number: number; commit: string; what: PullAct }
  | { do: "run"; repo: string; id: number; what: RunAct };

export type PullAct =
  "merge" | "merge-anyway" | "close" | "reopen" | "revert" | "update" | "drop-branch" | "again";
export type RunAct = "cancel" | "again" | "again-all";

interface Start {
  agent: AgentKind;
  repo: string;
  text: string;
  /** The branch it goes on; a new one from the default branch when absent. */
  branch?: string;
  doc?: string;
  model?: string;
  effort?: string;
  plan?: boolean;
  images?: string[];
}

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

/** Why something could not be read. */
export interface Problem {
  /** `line`, `gone`, `slow`, or what the server's answer said. */
  code: string;
  text: string;
}

/** Where the app's data comes from: devbox, or the demo. */
export interface Backend {
  readonly demo: boolean;
  /** Reads parts of the store, and keeps them read until the returned function is called. */
  need(...parts: Part[]): () => void;
  act(a: Act): Promise<{ id?: string }>;
  /**
   * Reads what one page shows, by its path in the API, and gives it again whenever it changes,
   * until the returned function is called.
   */
  // eslint-disable-next-line @typescript-eslint/no-unnecessary-type-parameters -- the page says what the path gives
  live<T>(path: string, got: (v: T) => void, bad: (p: Problem) => void): () => void;
  /** Reads once: a search, or what comes next in a list. */
  read<T>(path: string): Promise<T>;
  /** Holds a session's chat open until the returned function is called. */
  chat(session: string): () => void;
  /** Says which page the user looks at. */
  look(path: string): void;
  terminal(session: string, sink: TerminalSink): TerminalLine;
  /** Keeps a picture or a file for a message, and says where it is. */
  upload(file: File): Promise<string>;
}

export type Part =
  "sessions" | "load" | "docs" | "history" | "settings" | "schedules" | "waits" | "log";

export interface App {
  store: Store;
  backend: Backend;
}

export const inUse = (l: Load): number => l.memory.parts.reduce((a, p) => a + p.bytes, 0);
