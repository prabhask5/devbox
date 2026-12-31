import type { Store } from "./store.ts";
import type { AgentKind, Bot, Load, Schedule } from "./types.ts";

/** Something the user does. The page shows its result at once; a refusal puts it back and is said. */
export type Act =
  | { do: "answer"; session: string; ask: string; answers: string[][] }
  | { do: "send"; session: string; text: string; id: string; images?: string[]; plan?: boolean }
  | { do: "interrupt"; session: string }
  /** What waits for a machine of GitHub's runs on devbox now. */
  | { do: "here"; session: string }
  | { do: "model"; session: string; model: string; effort: string }
  | { do: "start"; start: Start }
  | { do: "end"; session: string }
  | { do: "resume"; session: string }
  | { do: "shots"; session: string }
  | { do: "spot"; session: string; shot: string; x: number; y: number; text: string; id: string }
  | { do: "spots-send"; session: string }
  | { do: "schedule"; schedule: Omit<Schedule, "id"> & { id?: string } }
  | { do: "schedule-run"; id: string }
  | { do: "schedule-drop"; id: string }
  | { do: "stop"; keeper: string }
  | { do: "stop-rest" }
  | { do: "keep"; keeper: string }
  | { do: "sleep" }
  | { do: "wake" }
  /** With `sleeps`, by the notification of the sleep that was announced for then. */
  | { do: "stay"; sleeps?: number }
  | { do: "sign-in"; how: "passkey" | "passcode"; passcode?: string }
  /** The sign-in was shown to have worked, and the app may come. */
  | { do: "in" }
  | { do: "sign-out" }
  | { do: "sign-out-all" }
  /** Chooses the passcode; `was` is the one there is. */
  | { do: "passcode"; passcode: string; was?: string }
  | { do: "passcode-check"; passcode: string }
  | { do: "passcode-later" }
  | { do: "passkey-make" }
  | { do: "passkey-drop"; id: string }
  | { do: "device-out"; id: string }
  /** A link that lets one more device in: it comes back as `url`. */
  | { do: "device-add" }
  /** The token itself comes back as `id`, once, and the address it is for as `url`. */
  | { do: "token-make"; name: string }
  | { do: "token-stop"; id: string }
  | { do: "agent-in"; kind: Bot }
  | { do: "agent-answer"; kind: Bot; text: string }
  | { do: "agent-cancel"; kind: Bot }
  /** Whether this device gets notifications. */
  | { do: "pushes"; on: boolean }
  | { do: "push-test" }
  | { do: "set"; key: string; value: unknown }
  | { do: "artifact-new" }
  | { do: "artifact-title"; artifact: string; title: string }
  | { do: "artifact-edit"; artifact: string; block: string; markdown: string }
  /** The user is in an element, or left it: what others change in it waits meanwhile. */
  | { do: "artifact-hold"; artifact: string; block: string; on: boolean }
  | { do: "artifact-check"; artifact: string; block: string; done: boolean }
  | { do: "artifact-pin"; artifact: string; pinned: boolean }
  | { do: "artifact-delete"; artifact: string }
  | { do: "artifact-restore"; artifact: string }
  | { do: "artifact-version"; artifact: string; version: number }
  | { do: "comment"; artifact: string; block: string; words?: string; text: string; id: string }
  | { do: "comment-drop"; artifact: string; id: string }
  | { do: "comment-reply"; artifact: string; id: string; text: string }
  | { do: "comments-send"; artifact: string; to: string };

interface Start {
  agent: AgentKind;
  repo: string;
  text: string;
  /** The branch it goes on; a new one from the default branch when absent. */
  branch?: string;
  artifact?: string;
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

/** What something that was done comes back with. */
export interface Done {
  id?: string;
  url?: string;
  /** A sleep was called off. */
  kept?: boolean;
}

/** Why something could not be read or done. */
export interface Problem {
  /** `line`, `gone`, or what the server's answer said. */
  code: string;
  text: string;
  /** Seconds until it is worth another try. */
  wait?: number;
}

/** Where the app's data comes from: devbox, or the demo. */
export interface Backend {
  /** Shows the demo: opens it, or, where one is in it already, what leads through it. */
  showDemo(): void;
  /** Where the description of the API is. */
  readonly description: string;
  /** Reads parts of the store, and keeps them read until the returned function is called. */
  need(...parts: Part[]): () => void;
  act(a: Act): Promise<Done>;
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
  /** Tries at once to reach a server that does not answer. */
  again(): void;
  /** Says which page the user looks at. */
  look(path: string): void;
  terminal(session: string, sink: TerminalSink): TerminalLine;
  /** Keeps a picture or a file for a message, and says where it is. */
  upload(file: File): Promise<string>;
}

export type Part = "sessions" | "load" | "artifacts" | "history" | "settings" | "schedules" | "log";

export interface App {
  store: Store;
  backend: Backend;
}

export const inUse = (l: Load): number => l.memory.parts.reduce((a, p) => a + p.bytes, 0);
