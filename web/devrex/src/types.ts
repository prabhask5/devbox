// What devbox says to the app. The Go side (internal/devapi) writes these shapes; the fixtures in
// tests/fixtures/devapi hold the two together. Times are milliseconds since 1970, sizes are bytes.

export type AgentKind = "cc" | "cx" | "oc" | "tm";
/** What a session does now: works, asks, waits for its plan's limit, stopped with an error, idle. */
type SessionState = "run" | "need" | "sleep" | "fail" | "idle";
type Tone = "dim" | "ok" | "ask" | "bad";
/** One line of a terminal's preview, as pieces of text with a tone. */
export type Line = [text: string, tone?: Tone][];

export interface Ask {
  id: string;
  text: string;
  /** The answers the agent offers; the first is the one it recommends. */
  options: string[];
  at: number;
  /** The session stopped instead of asking: there is nothing to answer, only to open. */
  stopped?: boolean;
}

export interface Session {
  id: string;
  agent: AgentKind;
  title: string;
  /** The repository, or the machine for a terminal of the server. */
  place: string;
  /** What stands beside the place in a list ("tail -f", "zsh"); a session's age when absent. */
  note?: string;
  state: SessionState;
  status: string;
  started: number;
  preview: Line[];
  /** The last minutes' output, oldest first, 0 to 100. */
  activity: number[];
  ask?: Ask;
  docs: string[];
  /** For a session that waits for its plan's limit. */
  resumes?: number;
  /** For an agent session whose terminal is gone. */
  ended?: number;
}

type PowerState = "asleep" | "stopped" | "waking" | "awake" | "stopping" | "unknown";

export interface RepoSync {
  name: string;
  state: "wait" | "get" | "ok" | "fail";
  /** How far its fetch is, 0 to 1. */
  part: number;
  commits: number;
}

export interface Wake {
  began: number;
  /** The phase it is in, 0 to 4; 5 when all are done. */
  phase: number;
  /** How far that phase is by the last wakes' times, 0 to 1. */
  part: number;
  /** What each finished phase took. */
  took: number[];
  /** How long the whole wake usually takes. */
  usual: number;
  repos: RepoSync[];
  error?: string;
}

export interface Power {
  state: PowerState;
  since: number;
  wake?: Wake;
  /** Rex speaks an API DevRex was not tested with. */
  mismatch?: { speaks: number; tested: number };
}

export interface MemoryPart {
  name: string;
  bytes: number;
  kind: "session" | "leftover" | "system";
}

interface Keeper {
  id: string;
  name: string;
  why: string;
  leftover: boolean;
  bytes: number;
}

export interface Load {
  memory: { total: number; parts: MemoryPart[] };
  cpus: number;
  cpu: number;
  disk: { used: number; total: number };
  /** The memory in use over the last ten minutes, oldest first. */
  history: number[];
  keeping: Keeper[];
  /** Milliseconds without an agent after which devbox sleeps. */
  sleepsAfter: number;
  /** How many more agents fit. */
  room: number;
}

export interface Ended {
  id: string;
  agent: AgentKind;
  title: string;
  summary: string;
  ended: number;
  took: number;
  files: number;
  tokens: number;
}

export type When = "now" | "batched" | "off";

export interface Settings {
  notify: { needs: When; system: When };
  quiet: { on: boolean; from: string; to: string };
  agents: { kind: AgentKind; signedIn: boolean; plan?: string }[];
  devices: { id: string; name: string; how: string; here: boolean; seen: number }[];
  repos: { name: string; state: string }[];
  keys: string[];
  look: "system" | "night" | "day";
}

type Author = "cc" | "cx" | "oc" | "you";

type Block =
  | { id: string; t: "h1" | "h2" | "h3" | "p" | "li" | "quote"; md: string }
  | { id: string; t: "task"; md: string; done: boolean }
  | { id: string; t: "table"; rows: string[][] }
  | { id: string; t: "drawing"; nodes: { name: string; tone?: "g" | "l" | "a" }[]; code: string }
  | { id: string; t: "code"; code: string; lang: string }
  | { id: string; t: "image"; src: string; alt: string }
  | { id: string; t: "html"; html: string }
  | { id: string; t: "rule" };

interface DocInfo {
  id: string;
  title: string;
  repo: string;
  by: Author;
  changed: number;
  comments: number;
  pinned: boolean;
  /** The first blocks, for its preview. */
  top: Block[];
  deleted?: number;
}

interface Comment {
  id: string;
  block: string;
  /** The words it is about, when it is not about the whole element. */
  words?: string;
  text: string;
  state: "draft" | "sent" | "done";
  /** What the agent said it changed. */
  answer?: string;
}

interface Version {
  n: number;
  by: Author;
  note: string;
  at: number;
}

export interface Doc extends DocInfo {
  blocks: Block[];
  markdown: string;
  comments_: Comment[];
  versions: Version[];
  /** The agent that writes in it now. */
  writing?: AgentKind;
  /** The last session that worked on it. */
  session?: string;
}

export interface Docs {
  list: DocInfo[];
  bin: DocInfo[];
  /** Changes GitHub does not have yet, when it cannot be reached. */
  waiting?: number;
}

export interface Tool {
  id: string;
  name: string;
  arg: string;
  /** Milliseconds it took; absent while it runs. */
  ms?: number;
  /** Said in place of the time ("new", "3 changes"). */
  said?: string;
  failed?: boolean;
  diff?: [op: "+" | "-" | " ", text: string][];
  doc?: string;
}

export type ChatItem =
  | { id: string; k: "you"; text: string }
  | { id: string; k: "comments"; doc: string; texts: string[] }
  | { id: string; k: "say"; text: string; streaming?: boolean }
  | { id: string; k: "tools"; tools: Tool[] }
  | { id: string; k: "ask"; ask: Ask };

export interface Chat {
  items: ChatItem[];
  todos: { text: string; state: "done" | "now" | "next" }[];
  files: { path: string; added: number; removed: number; fresh: boolean }[];
  model: string;
  effort: string;
}

/** The line to devbox: up, trying again (said after two seconds), or reading everything again. */
export type LineState = "live" | "trying" | "reading" | "offline";
