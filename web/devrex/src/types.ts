// What devbox says to the app. The Go side (internal/devapi, and devrexd) writes these shapes; the fixtures in
// tests/fixtures/devapi hold the two together. Times are milliseconds since 1970, sizes are bytes.

export type AgentKind = "cc" | "cx" | "oc" | "tm";
/** What a session does now: works, asks, waits for its plan's limit, failed, idle, its agent's program ended. */
type SessionState = "run" | "need" | "sleep" | "fail" | "idle" | "stop";
type Tone = "dim" | "ok" | "ask" | "bad";
/** One line of a terminal's preview, as pieces of text with a tone. */
export type Line = [text: string, tone?: Tone][];

export interface Question {
  text: string;
  /** The answers the agent offers; the first is the one it recommends. */
  options: { label: string; note?: string }[];
  /** More than one answer may be chosen. */
  many?: boolean;
}

export interface Ask {
  id: string;
  /** Asked one after another, as a short run of cards. */
  questions: Question[];
  at: number;
  /** The session stopped instead of asking: there is nothing to answer, only to open. */
  stopped?: boolean;
}

export interface Session {
  id: string;
  agent: AgentKind;
  title: string;
  /** The repository, or devbox for a plain terminal. */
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
  artifacts: string[];
  /** The artifact its agent touched last. */
  artifact?: string;
  /** What it works in. */
  repo?: string;
  branch?: string;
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
  /** How long each phase usually takes. */
  each?: number[];
  repos: RepoSync[];
  /** Why it did not wake, for a person. */
  error?: string;
  /** What Incus and the gateway said. */
  detail?: string;
}

/** Its memory is being saved: what is done, and what is left. */
export interface Down {
  /** Upkeep, saving, stopped. */
  phase: number;
  part: number;
  upkeep?: number;
  saved: number;
  total: number;
  /** What the save took the last time. */
  usual?: number;
  left: number;
  /** It wakes again right after. */
  again: boolean;
}

export interface Power {
  state: PowerState;
  since: number;
  /** What it went to sleep for: "with nothing running". */
  why?: string;
  wake?: Wake;
  down?: Down;
  /** It goes to sleep at this time unless somebody is there. */
  sleeps?: number;
  /** How long nothing runs before it sleeps; absent when it never does by itself. */
  after?: number;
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
  /** An agent at work, which is not the user's to clear away with the rest. */
  agent?: boolean;
  kept?: boolean;
  bytes: number;
}

export interface Load {
  memory: { total: number; parts: MemoryPart[] };
  cpus: number;
  cpu: number;
  disk: { used: number; total: number };
  /** What keeps devbox awake, as one line. */
  awake?: string;
  /** The memory in use over the last ten minutes, oldest first. */
  history: number[];
  keeping: Keeper[];
  /** Milliseconds without an agent after which devbox sleeps. */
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
  /** Its transcript is not kept any more, so it cannot go on. */
  gone?: boolean;
}

/** A session that starts by itself. */
export interface Schedule {
  id: string;
  agent: AgentKind;
  title: string;
  repeat: "once" | "daily" | "weekdays" | "weekly";
  /** Hours and minutes in the user's own time zone; a weekly one has its day, 0 for Sunday. */
  at: string;
  day?: number;
  on: boolean;
  next?: number;
  text: string;
  repo?: string;
  model?: string;
  effort?: string;
}

/** A sleep, a wake or a sleep called off, and who or what caused it. */
export interface PowerNote {
  at: number;
  what: "awake" | "woke" | "slept" | "off";
  text: string;
  why: string;
}

/** What a session has of GitHub's. */
export interface Machine {
  system: "Linux" | "macOS" | "Linux and macOS";
  state: "waits" | "starting" | "up";
  since: number;
  /** The step that waits for it. */
  step?: string;
  /** What waits can be sent to devbox: its user goes on waiting. */
  here?: boolean;
}

export interface Model {
  /** What its agent calls it, when that is not its name. */
  id?: string;
  /** With its version: "Opus 5.6". */
  name: string;
  about: string;
  efforts: string[];
  /** The effort it takes by itself, when its agent says. */
  effort?: string;
  /** What its agent takes by itself. */
  default?: boolean;
}

/** The three agents; a terminal has none of what they have. */
export type Bot = Exclude<AgentKind, "tm">;

/** A sign-in to an agent under way: what to show, and what it waits for. */
export interface SigningIn {
  step: "starts" | "choose" | "type" | "page" | "checks" | "done" | "failed";
  label?: string;
  options?: { value: string; label: string; note?: string }[];
  placeholder?: string;
  secret?: boolean;
  /** The page to open. */
  url?: string;
  /** What is typed there. */
  code?: string;
  /** The page gives a code to bring back. */
  takes?: boolean;
  text?: string;
}

export interface Device {
  id: string;
  name: string;
  how: string;
  kind: "phone" | "tablet" | "computer";
  here: boolean;
  seen: number;
}

export interface Passkey {
  id: string;
  name: string;
  made: number;
  seen: number;
}

/** What opens the API for a program. */
export interface Token {
  id: string;
  name: string;
  start: string;
  made: number;
  seen?: number;
}

export type When = "now" | "batched" | "off";

export interface Settings {
  notify: { needs: When; system: When };
  quiet: { on: boolean; from: string; to: string; zone?: string };
  agents: { kind: Bot; signedIn: boolean; plan?: string; models: Model[] }[];
  /** What new sessions start with. */
  start: { agent: Bot | "last" };
  /** Each agent's model and effort for a new session; "" is what the agent takes by itself. */
  models: Record<Bot, string>;
  efforts: Record<Bot, string>;
  connections: { id: string; name: string; state: "in" | "out"; builtIn?: string }[];
  mac?: { name: string; connected: boolean; about: string; agents: boolean };
  computers: { id: string; name: string; seen: number }[];
  devices: Device[];
  passkeys: Passkey[];
  tokens: Token[];
  /** There is a passcode, of so many digits. */
  passcode: boolean;
  digits: number;
  repos: { name: string; state: string; kept?: boolean }[];
  artifactsRepo: { name: string; waiting: number } | null;
  version: string;
  keys: string[];
  look: "system" | "night" | "day";
}

export type Author = "cc" | "cx" | "oc" | "you";

export type Block =
  | { id: string; t: "h1" | "h2" | "h3" | "p" | "li" | "quote"; md: string }
  | { id: string; t: "task"; md: string; done: boolean }
  | { id: string; t: "table"; rows: string[][] }
  | { id: string; t: "drawing"; nodes: { name: string; tone?: "g" | "l" | "a" }[]; code: string }
  | { id: string; t: "code"; code: string; lang: string }
  | { id: string; t: "image"; src: string; alt: string }
  | { id: string; t: "html"; html: string }
  | { id: string; t: "rule" };

export interface ArtifactInfo {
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

export interface Comment {
  id: string;
  block: string;
  /** The words it is about, when it is not about the whole element. */
  words?: string;
  text: string;
  state: "draft" | "sent" | "done";
  /** What the agent said it changed. */
  answer?: string;
  /** A reply the user writes under the answer. */
  reply?: string;
}

export interface Version {
  n: number;
  by: Author;
  note: string;
  at: number;
}

export interface Artifact extends ArtifactInfo {
  blocks: Block[];
  markdown: string;
  comments_: Comment[];
  versions: Version[];
  /** The agent that writes in it now. */
  writing?: AgentKind;
  /** An agent reads it now. */
  reading?: boolean;
  /** Sessions that worked on it, the last one first. */
  sessions: { id: string; title: string; agent: AgentKind; about: string }[];
  /** Where the user kept their words over the agent's. */
  kept?: string[];
}

export interface ArtifactList {
  list: ArtifactInfo[];
  bin: ArtifactInfo[];
  /** Changes GitHub does not have yet, when it cannot be reached. */
  waiting?: number;
}

export interface Tool {
  id: string;
  name: string;
  arg: string;
  /** Where it ran, when that was not devbox. */
  where?: "github" | "mac";
  /** Milliseconds it took; absent while it runs. */
  ms?: number;
  /** Said in place of the time ("new", "3 changes"). */
  said?: string;
  failed?: boolean;
  /** The user stopped it. */
  stopped?: boolean;
  diff?: [op: "+" | "-" | " ", text: string][];
  artifact?: string;
}

interface Sub {
  id: string;
  title: string;
  /** What it does now, or what it found. */
  now: string;
  since: number;
  ended?: number;
}

/** A picture an agent took of a screen it changed. */
export interface Shot {
  id: string;
  /** The screen it is of. */
  name: string;
  src: string;
  phone: boolean;
  night: boolean;
  engine: string;
  /** The same screen as it was before, when it looks different now. */
  before?: string;
  notes: { id: string; x: number; y: number; text: string; sent: boolean }[];
}

export interface Shots {
  taken: number;
  list: Shot[];
}

/** One changed file, as pieces of a diff. */
export interface FileDiff {
  path: string;
  added: number;
  removed: number;
  lines: [op: "+" | "-" | " " | "@", text: string][];
}

/** What closing a session would lose, and what goes with it. */
export interface Closing {
  commits: number;
  files: number;
  repo?: string;
  branch?: string;
  started: string[];
}

export type ChatItem =
  | { id: string; k: "you"; text: string; images?: string[] }
  | { id: string; k: "subs"; subs: Sub[] }
  | { id: string; k: "shots"; count: number; changed: number; first: Shot[] }
  | { id: string; k: "note"; text: string; icon: "stop" | "clock" }
  | { id: string; k: "dead"; agent: AgentKind; at: number; text: string }
  | { id: string; k: "comments"; artifact: string; texts: string[]; fresh?: boolean }
  | { id: string; k: "say"; text: string; streaming?: boolean; quiet?: boolean }
  | { id: string; k: "tools"; tools: Tool[] }
  | { id: string; k: "ask"; ask: Ask };

export interface Chat {
  items: ChatItem[];
  todos: { text: string; state: "done" | "now" | "next" }[];
  files: { path: string; added: number; removed: number; fresh: boolean }[];
  model: string;
  effort: string;
  models: Model[];
  /** The agent's own commands and every skill. */
  commands: { name: string; about: string }[];
  shots?: { count: number; changed: number; first: Shot[] };
  machine?: Machine;
}

/** Something @ or the palette found. */
export interface Found {
  kind: "file" | "folder" | "artifact";
  name: string;
  where: string;
  value: string;
}

/** The line to devbox: up, trying again (said after two seconds), or reading everything again. */
export type LineState = "live" | "trying" | "reading" | "offline";

/** What stands before the app, when somebody is not in it. */
export type Gate =
  | { is: "setup" }
  | {
      is: "out" | "removed";
      /** There is a passkey that works at this address. */
      passkey?: boolean;
      passcode?: boolean;
      /** How many digits it has: the last one sends it. */
      digits?: number;
      /** Seconds until a passcode is looked at again. */
      wait?: number;
    }
  /** The server's link was opened: a passcode is chosen now. */
  | { is: "first" }
  /** Somebody is in, and there is no passcode yet: one is asked for once. */
  | { is: "choose" };
