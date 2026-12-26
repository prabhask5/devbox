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
  docs: string[];
  /** The doc its agent touched last. */
  doc?: string;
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

interface Machine {
  id: string;
  session: string;
  title: string;
  system: "Linux" | "macOS";
  cpus?: number;
  memory?: number;
  state: "starting" | "up";
  since: number;
}

export interface Model {
  name: string;
  about: string;
  efforts: string[];
}

export type When = "now" | "batched" | "off";

export interface Settings {
  notify: { needs: When; ci: When; system: When };
  quiet: { on: boolean; from: string; to: string; zone?: string };
  agents: { kind: AgentKind; signedIn: boolean; plan?: string; models: Model[] }[];
  /** What new sessions start with. */
  start: { agent: AgentKind | "last"; model: string; effort: string };
  connections: { id: string; name: string; state: "in" | "out"; builtIn?: string }[];
  /** The dashboard that pull requests and runs come from. */
  dashboard?: { address: string };
  mac?: { name: string; connected: boolean; about: string; agents: boolean };
  computers: { id: string; name: string; seen: number }[];
  machines: { used: number; free: number; from?: number; now: Machine[] };
  devices: { id: string; name: string; how: string; here: boolean; seen: number }[];
  pin: boolean;
  repos: { name: string; state: string; kept?: boolean }[];
  docsRepo: { name: string; waiting: number } | null;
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

export interface DocInfo {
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

export interface Doc extends DocInfo {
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
  doc?: string;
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
  pull?: number;
  started: string[];
}

export type ChatItem =
  | { id: string; k: "you"; text: string; images?: string[] }
  | { id: string; k: "subs"; subs: Sub[] }
  | { id: string; k: "shots"; count: number; changed: number; first: Shot[] }
  | { id: string; k: "note"; text: string; icon: "stop" | "clock" }
  | { id: string; k: "dead"; agent: AgentKind; at: number; text: string }
  | { id: string; k: "comments"; doc: string; texts: string[]; fresh?: boolean }
  | { id: string; k: "from"; title: string; lines: string[]; command?: string }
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
  kind: "file" | "folder" | "doc";
  name: string;
  where: string;
  value: string;
}

/** The line to devbox: up, trying again (said after two seconds), or reading everything again. */
export type LineState = "live" | "trying" | "reading" | "offline";

// Pull requests and runs, as the standards dashboard says them. It only ever adds: what is not named
// here is left out.

export type PullState =
  | "ready"
  | "waiting"
  | "failing"
  | "standards"
  | "behind"
  | "conflicts"
  | "checking"
  | "draft"
  | "merged"
  | "closed";
export type RunState =
  | "queued"
  | "held"
  | "running"
  | "passed"
  | "failed"
  | "standards"
  | "cancelled"
  | "stopping"
  | "flaky";

export interface Pull {
  repo: string;
  number: number;
  title: string;
  author: string;
  bot: boolean;
  state: PullState;
  review?: "reviewed" | "due" | "none";
  branch: string;
  commit: string;
  created: number;
  ended?: number;
  added: number;
  removed: number;
  files: number;
  /** Failures of its newest run. */
  failures?: number;
  run?: number;
}

interface PullNote {
  id: string;
  by: string;
  bot: boolean;
  at: number;
  /** Safe HTML, as the dashboard gives it. */
  html: string;
  verdict?: "approved" | "changes";
  /** The line of code it is about. */
  at_?: string;
}

export interface PullPage extends Pull {
  /** Its page on GitHub. */
  html: string;
  /** Safe HTML; empty when there is no description. */
  body: string;
  notes: PullNote[];
}

export interface PullFile {
  path: string;
  added: number;
  removed: number;
  /** Why no lines are shown. */
  why?: string;
  lines: [op: "+" | "-" | " " | "@", old: number | null, now: number | null, text: string][];
}

export interface Run {
  repo: string;
  id: number;
  title: string;
  kind: string;
  state: RunState;
  began: number;
  ended?: number;
  checks?: number;
  failures?: number;
  branch: string;
  commit: string;
  pull?: number;
}

export interface TestLine {
  name: string;
  verdict: "passed" | "failed" | "skipped";
  seconds: number;
}

export interface Failure {
  name: string;
  suite: string;
  place?: string;
  output: string;
  command: string;
}

export interface Job {
  id: number;
  name: string;
  state: RunState;
  queued: number;
  started?: number;
  ended?: number;
  /** How many checks it had. */
  checks?: number;
  failures?: number;
  tests?: TestLine[];
  /** While it runs: the step it is at, the steps that ended, and its tests so far. */
  doing?: string;
  steps?: { name: string; seconds: number; ok: boolean }[];
  passed?: number;
  failed?: number;
  last?: TestLine[];
}

export interface RunPage extends Run {
  jobs: Job[];
  failed: Failure[];
  flakes: Failure[];
  /** Why it has no jobs yet, or none at all. */
  why?: "planned" | "never" | "nothing";
  /** The run it waits for. */
  behind?: { id: number; title: string };
  /** Jobs that passed in an earlier attempt and did not run again. */
  kept?: number;
  /** How many failed in all, when more than are named here. */
  all?: number;
  /** What was not this repository's to fix. */
  broken: { name: string; output: string }[];
  attempt?: number;
  minutes?: number;
}

export interface Past {
  list: Pull[];
  left: number;
  repos: string[];
}
export interface Runs {
  list: Run[];
  left: number;
  repos: string[];
}
/** What waits on GitHub, for Home. */
export type Waits = { k: "ready"; pull: Pull } | { k: "red"; run: Run };

/** What stands before the app, when somebody is not in it. */
export type Gate =
  | { is: "setup" }
  | {
      is: "out";
      /** There is a passkey for this address, and a PIN. */
      passkey: boolean;
      pin: boolean;
      /** The PIN is locked until then. */
      locked?: number;
    }
  /** The first time: `phone` is the link for the phone, when it is known already; there may be a PIN. */
  | { is: "first"; phone?: string; pin?: boolean; step?: number; typed?: string }
  | { is: "removed" };
