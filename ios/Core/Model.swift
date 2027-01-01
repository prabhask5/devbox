import Foundation

// What DevRex's server says, as the app shows it. What is not known is nil. A word this version does not know is no
// reason to show nothing: it becomes the plainest there is. Times are the phone's `Date`, lengths are seconds, sizes
// are bytes.

/// Who works in a session: one of three agents, or nobody, in a plain terminal.
public enum Agent: String, CaseIterable, Codable, Hashable, Identifiable, Sendable {
  case claude = "cc"
  case codex = "cx"
  case opencode = "oc"
  case terminal = "tm"

  public var id: String { rawValue }
  public var name: String {
    switch self {
    case .claude: "Claude Code"
    case .codex: "Codex"
    case .opencode: "opencode"
    case .terminal: "Terminal"
    }
  }
  /// The three that a terminal is none of.
  public static let bots: [Agent] = [.claude, .codex, .opencode]
}

public enum Author: Hashable, Sendable {
  case you
  case agent(Agent)
  public var name: String { if case .agent(let it) = self { it.name } else { "You" } }
}

// MARK: Sessions

public struct Question: Hashable, Sendable {
  public struct Option: Hashable, Sendable, Identifiable {
    public var label: String
    public var note: String?
    public var id: String { label }
  }
  public var text: String
  /// The first is the one the agent recommends.
  public var options: [Option]
  /// More than one answer may be chosen.
  public var isMany: Bool
}

public struct Ask: Hashable, Sendable, Identifiable {
  public var id: String
  public var questions: [Question]
  public var at: Date
  /// The session stopped: there is nothing to answer, only to open.
  public var isStopped: Bool
}

public struct Session: Hashable, Sendable, Identifiable {
  public enum State: String, Codable, Sendable {
    case working = "run"
    case asking = "need"
    /// It waits until its plan's limit is over: `resumes`.
    case paused = "sleep"
    case failed = "fail"
    case idle
    /// Its agent's program ended.
    case ended = "stop"
  }
  public struct Piece: Hashable, Sendable {
    public enum Tone: String, Sendable { case plain, dim, ok, ask, bad }
    public var text: String
    public var tone: Tone
  }
  public var id: String
  public var agent: Agent
  public var title: String
  /// The repository, or devbox for a plain terminal.
  public var place: String
  /// What stands beside the place ("tail -f"); its age where there is none.
  public var note: String?
  public var state: State
  public var status: String
  public var started: Date
  /// The last lines of its terminal.
  public var preview: [[Piece]]
  /// The last minutes' output, the oldest first, 0 to 100.
  public var activity: [Int]
  public var ask: Ask?
  public var artifacts: [String]
  /// The one its agent touched last.
  public var artifact: String?
  public var repo: String?
  public var branch: String?
  public var resumes: Date?
  public var ended: Date?

  /// It is one of the things that need the user.
  public var needsYou: Bool { state == .asking || state == .failed || state == .ended }
  /// What can be pressed without opening it: the first two answers, where one press is an answer.
  public var quickAnswers: [String] {
    guard let ask, !ask.isStopped, ask.questions.count == 1, !ask.questions[0].isMany else {
      return []
    }
    return ask.questions[0].options.prefix(2).map(\.label)
  }
}

/// One that is closed.
public struct Ended: Hashable, Sendable, Identifiable {
  public var id: String
  public var agent: Agent
  public var title: String
  public var summary: String
  public var ended: Date
  public var took: TimeInterval
  public var files: Int
  public var tokens: Int
  /// Its transcript is not kept any more: it can't go on.
  public var isGone: Bool
}

/// What a new session begins with.
public struct Start: Hashable, Sendable {
  public var agent: Agent
  public var text: String
  public var repo: String?
  /// Nil: a new one from the default branch.
  public var branch: String?
  /// `Model.id`, or nil for what the agent takes by itself.
  public var model: String?
  public var effort: String?
  public var planFirst: Bool
  /// What `DevRex.upload` gave.
  public var images: [String]
  public var artifact: String?
  public init(
    agent: Agent, text: String = "", repo: String? = nil, branch: String? = nil,
    model: String? = nil, effort: String? = nil, planFirst: Bool = false, images: [String] = [],
    artifact: String? = nil
  ) {
    self.agent = agent
    self.text = text
    self.repo = repo
    self.branch = branch
    self.model = model
    self.effort = effort
    self.planFirst = planFirst
    self.images = images
    self.artifact = artifact
  }
}

/// A session that begins by itself.
public struct Schedule: Hashable, Sendable, Identifiable {
  public enum Repeat: String, CaseIterable, Sendable { case once, daily, weekdays, weekly }
  /// "" for one that is not made yet.
  public var id: String
  public var agent: Agent
  public var title: String
  public var text: String
  public var repeats: Repeat
  /// "07:00", in the user's own time zone.
  public var at: String
  /// 0 for Sunday; for a weekly one.
  public var day: Int?
  public var isOn: Bool
  public var next: Date?
  public var last: Date?
  public var repo: String?
  public var model: String?
  public var effort: String?
  public init(
    id: String = "", agent: Agent, title: String = "", text: String = "", repeats: Repeat = .daily,
    at: String = "07:00", day: Int? = nil, isOn: Bool = true, next: Date? = nil,
    last: Date? = nil, repo: String? = nil, model: String? = nil, effort: String? = nil
  ) {
    self.id = id
    self.agent = agent
    self.title = title
    self.text = text
    self.repeats = repeats
    self.at = at
    self.day = day
    self.isOn = isOn
    self.next = next
    self.last = last
    self.repo = repo
    self.model = model
    self.effort = effort
  }
}

/// What closing a session would lose, and what goes with it.
public struct Closing: Hashable, Sendable {
  public var commits: Int
  public var files: Int
  public var repo: String?
  public var branch: String?
  /// What it started: "a dev server".
  public var started: [String]
  public var losesSomething: Bool { commits > 0 || files > 0 }
}

// MARK: The chat

public struct Item: Hashable, Sendable, Identifiable {
  public enum What: Hashable, Sendable {
    /// The user's own words.
    case you(String, images: [String])
    /// The agent's, in Markdown. `isComing`: more words follow. `isQuiet`: said to another agent.
    case says(String, isComing: Bool, isQuiet: Bool)
    case tools([Tool])
    case asks(Ask)
    case helpers([Helper])
    case screens(count: Int, changed: Int, first: [Shot])
    case note(String, isStop: Bool)
    /// Its program ended, with its last output.
    case ended(Agent, at: Date?, output: String)
    /// What the user said about an artifact.
    case comments(artifact: String, [String])
    /// Older ones that are not shown.
    case more(Int)
  }
  public var id: String
  public var what: What
}

public struct Tool: Hashable, Sendable, Identifiable {
  public enum Place: String, Sendable { case github, mac }
  public enum State: Sendable { case runs, done, failed, stopped }
  public var id: String
  public var name: String
  public var argument: String
  /// Nil: on devbox.
  public var place: Place?
  public var took: TimeInterval?
  /// In place of the time: "3 changes".
  public var said: String?
  public var state: State
  public var diff: [DiffLine]
  public var output: String?
  public var artifact: String?
  public var opens: Bool { !diff.isEmpty || output?.isEmpty == false }
}

public struct DiffLine: Hashable, Sendable {
  public enum What: String, Sendable {
    case added = "+"
    case removed = "-"
    case same = " "
    /// Where in the file: "@@ … @@".
    case place = "@"
  }
  public var what: What
  public var text: String
}

/// An agent that the agent started.
public struct Helper: Hashable, Sendable, Identifiable {
  public var id: String
  public var title: String
  /// What it does now, or what it found.
  public var now: String
  public var since: Date
  public var ended: Date?
}

public struct Todo: Hashable, Sendable {
  public enum State: String, Sendable { case done, now, next }
  public var text: String
  public var state: State
}

public struct Command: Hashable, Sendable, Identifiable {
  public var name: String
  public var about: String
  public var id: String { name }
}

/// What a session has of GitHub's.
public struct Machine: Hashable, Sendable {
  public enum State: String, Sendable { case waits, starting, up }
  /// "Linux", "macOS", "Linux and macOS".
  public var system: String
  public var state: State
  public var since: Date
  /// The tool that waits for it.
  public var step: String?
  /// What waits can be sent to devbox: *Run on devbox*.
  public var canRunHere: Bool
}

/// A file of a session's, with how many lines came and went.
public struct Changed: Hashable, Sendable, Identifiable {
  public var path: String
  public var added: Int
  public var removed: Int
  public var isFresh: Bool
  public var id: String { path }
}

public struct FileDiff: Hashable, Sendable, Identifiable {
  public var path: String
  public var added: Int
  public var removed: Int
  public var lines: [DiffLine]
  public var id: String { path }
}
public struct Changes: Hashable, Sendable {
  public var files: [FileDiff]
  public var isOnGitHub: Bool
}

/// All of a chat at once.
public struct Chat: Hashable, Sendable {
  public var items: [Item] = []
  public var todos: [Todo] = []
  public var files: [Changed] = []
  public var model = ""
  public var effort = ""
  public var models: [Model] = []
  public var commands: [Command] = []
  public var screens: Screens?
  public var machine: Machine?
  public struct Screens: Hashable, Sendable {
    public var count: Int
    public var changed: Int
    public var first: [Shot]
  }
  public init() {}
}

/// A file, a folder or an artifact that `@` found.
public struct Found: Hashable, Sendable, Identifiable {
  public enum Kind: String, Sendable { case file, folder, artifact }
  public var kind: Kind
  public var name: String
  public var place: String
  /// What is put into the text.
  public var value: String
  public var id: String { kind.rawValue + ":" + place + "/" + value }
}

// MARK: Screens

public struct Shot: Hashable, Sendable, Identifiable {
  public struct Note: Hashable, Sendable, Identifiable {
    public var id: String
    /// In parts of the picture's width and height.
    public var x: Double
    public var y: Double
    public var text: String
    public var isSent: Bool
  }
  public var id: String
  public var name: String
  /// For `DevRex.picture`.
  public var source: String
  /// The same screen as it was before, where it looks different now.
  public var before: String?
  public var isPhone: Bool
  public var isNight: Bool
  public var engine: String
  public var notes: [Note]
}
public struct Shots: Hashable, Sendable {
  public var taken: Date
  public var list: [Shot]
}

// MARK: Artifacts

/// One element of an artifact: a heading, a paragraph, a thing to do.
public struct Element: Hashable, Sendable, Identifiable {
  public struct Node: Hashable, Sendable {
    public enum Tone: String, Sendable {
      case plain
      case green = "g"
      case lilac = "l"
      case amber = "a"
    }
    public var name: String
    public var tone: Tone
  }
  /// The words are Markdown: `Written(markdown:)`.
  public enum What: Hashable, Sendable {
    /// 1 to 3.
    case heading(Int, String)
    case paragraph(String)
    case item(String)
    case quote(String)
    case task(String, isDone: Bool)
    /// The first row is the head.
    case table([[String]])
    /// A diagram: what it is drawn of, and its source.
    case drawing([Node], code: String)
    case code(String, language: String)
    case image(source: String, says: String)
    /// For `Written(html:)`.
    case html(String)
    case rule
  }
  public var id: String
  public var what: What

  /// Its words, as far as it has any.
  public var words: String {
    switch what {
    case .heading(_, let it), .paragraph(let it), .item(let it), .quote(let it), .task(let it, _):
      it
    case .table(let rows): rows.map { $0.joined(separator: "\t") }.joined(separator: "\n")
    case .drawing(let nodes, _): nodes.map(\.name).joined(separator: ", ")
    case .code(let it, _), .html(let it): it
    case .image(_, let it): it
    case .rule: ""
    }
  }
}

public struct ArtifactInfo: Hashable, Sendable, Identifiable {
  public var id: String
  public var title: String
  public var repo: String
  public var by: Author
  public var changed: Date
  public var comments: Int
  public var isPinned: Bool
  /// The first elements, for its card.
  public var top: [Element]
  /// It is in the bin since then, for 30 days.
  public var deleted: Date?
  public func daysLeft(_ now: Date = Date()) -> Int? {
    deleted.map { max(0, 30 - Int(now.timeIntervalSince($0) / 86_400)) }
  }
}

public struct Comment: Hashable, Sendable, Identifiable {
  public enum State: String, Sendable { case draft, sent, done }
  public var id: String
  public var element: String
  /// The words it is about; nil for all of the element.
  public var words: String?
  public var text: String
  public var state: State
  /// What the agent said it changed.
  public var answer: String?
  public var reply: String?
}

public struct Version: Hashable, Sendable, Identifiable {
  public var number: Int
  public var by: Author
  public var note: String
  public var at: Date
  public var id: Int { number }
}

public struct Artifact: Hashable, Sendable, Identifiable {
  public struct Worker: Hashable, Sendable, Identifiable {
    public var id: String
    public var title: String
    public var agent: Agent
    public var about: String
  }
  public var info: ArtifactInfo
  public var elements: [Element]
  public var markdown: String
  public var comments: [Comment]
  public var versions: [Version]
  /// The agent that writes in it now.
  public var writing: Agent?
  /// An agent reads it now.
  public var isRead: Bool
  /// The sessions that worked on it, the last one first.
  public var sessions: [Worker]
  /// Elements where the user's words were kept over the agent's.
  public var kept: [String]
  public var id: String { info.id }
}

public struct Artifacts: Hashable, Sendable {
  public var list: [ArtifactInfo]
  public var bin: [ArtifactInfo]
  /// Changes that are not on GitHub yet.
  public var waiting: Int
}

// MARK: devbox

public struct Power: Hashable, Sendable {
  public enum State: String, Codable, Sendable {
    case asleep, stopped, waking, awake, stopping, unknown
  }
  public var state: State
  public var since: Date
  /// What it went to sleep for.
  public var why: String?
  /// The wake under way, or the one that failed.
  public var wake: Wake?
  public var down: Down?
  /// It goes to sleep then, unless somebody is there.
  public var sleeps: Date?
  /// How long nothing runs before it sleeps; nil: only when it is put to sleep.
  public var after: TimeInterval?
  public var mismatch: Mismatch?

  /// Rex speaks an API that DevRex was not tested with.
  public struct Mismatch: Hashable, Sendable {
    public var speaks: Int
    public var tested: Int
  }
  public var isAway: Bool { state == .asleep || state == .stopped }
}

public struct Wake: Hashable, Sendable {
  /// The VM, its memory, Rex, DevRex, the repositories.
  public static let phases = 5
  public var began: Date
  /// 0 to 4; 5 when all are done.
  public var phase: Int
  /// How far that phase is, 0 to 1.
  public var part: Double
  public var took: [TimeInterval]
  public var usual: TimeInterval
  public var each: [TimeInterval]
  public var repos: [Repo]
  /// Why it did not wake.
  public var error: String?
  public var detail: String?
  public struct Repo: Hashable, Sendable, Identifiable {
    public enum State: String, Sendable {
      case waits = "wait"
      case comes = "get"
      case done = "ok"
      case failed = "fail"
    }
    public var name: String
    public var state: State
    public var part: Double
    public var commits: Int
    public var id: String { name }
  }
  /// *longer than usual*
  public func isLong(_ now: Date = Date()) -> Bool {
    usual > 0 && now.timeIntervalSince(began) > usual * 1.25
  }
}

public struct Down: Hashable, Sendable {
  /// 0 upkeep, 1 saving its memory, 2 stopped.
  public var phase: Int
  public var part: Double
  public var upkeep: TimeInterval?
  public var saved: Int64
  public var total: Int64
  public var usual: TimeInterval?
  public var left: TimeInterval
  /// It wakes again right after.
  public var wakesAgain: Bool
}

public struct PowerNote: Hashable, Sendable, Identifiable {
  public enum What: String, Sendable {
    case awake, woke, slept
    case calledOff = "off"
  }
  public var at: Date
  public var what: What
  public var text: String
  public var why: String
  public var id: String { "\(at.timeIntervalSince1970) \(what.rawValue)" }
}

public struct Load: Hashable, Sendable {
  public struct Part: Hashable, Sendable, Identifiable {
    public enum Kind: String, Codable, Sendable { case session, leftover, system }
    public var name: String
    public var bytes: Int64
    public var kind: Kind
    public var id: String { kind.rawValue + name }
  }
  /// Something that keeps it awake.
  public struct Keeper: Hashable, Sendable, Identifiable {
    public var id: String
    public var name: String
    public var why: String
    public var isLeftover: Bool
    public var isAgent: Bool
    public var isKept: Bool
    public var bytes: Int64
  }
  /// All there is.
  public var memory: Int64
  public var parts: [Part]
  public var cpus: Int
  /// 0 to 1.
  public var cpu: Double
  public var diskUsed: Int64
  public var disk: Int64
  /// What keeps it awake, in one line.
  public var awake: String?
  /// Memory in use over the last ten minutes, the oldest first.
  public var history: [Int64]
  public var keeping: [Keeper]
  /// How many more agents fit.
  public var room: Int
  public var used: Int64 { parts.reduce(0) { $0 + $1.bytes } }
}

// MARK: Settings

public enum Ring: String, CaseIterable, Sendable { case now, batched, off }
public enum RingKind: String, CaseIterable, Sendable { case needs, power, system }

public struct ServerSettings: Hashable, Sendable {
  public enum Look: String, CaseIterable, Sendable { case system, night, day }
  public var rings: [RingKind: Ring]
  /// What new sessions start with; nil: the last one used.
  public var start: Agent?
  /// By agent; none: what it takes by itself.
  public var models: [Agent: String]
  public var efforts: [Agent: String]
  /// The eight of the terminal.
  public var keys: [String]
  public var look: Look
  public var hasPasscode: Bool
  /// How many digits the web app's passcode has.
  public var digits: Int
  public var zone: String?
  public func ring(_ kind: RingKind) -> Ring { rings[kind] ?? .now }
}

public struct Model: Hashable, Sendable, Identifiable {
  public var id: String
  public var name: String
  public var about: String
  public var efforts: [String]
  /// The effort it takes by itself.
  public var effort: String?
  public var isDefault: Bool
}

public struct AgentInfo: Hashable, Sendable, Identifiable {
  public var agent: Agent
  public var isSignedIn: Bool
  public var plan: String?
  /// Empty and signed in: they are being asked for.
  public var models: [Model]
  public var id: String { agent.rawValue }
}

/// A sign-in to an agent under way.
public struct SigningIn: Hashable, Sendable {
  public enum Step: String, Sendable { case starts, choose, type, page, checks, done, failed }
  public struct Choice: Hashable, Sendable, Identifiable {
    public var value: String
    public var label: String
    public var note: String?
    public var id: String { value }
  }
  public var step: Step
  public var label: String?
  public var options: [Choice]
  public var placeholder: String?
  public var isSecret: Bool
  /// The page to open.
  public var url: URL?
  /// What is typed there.
  public var code: String?
  /// The page gives a code to bring back.
  public var takesCode: Bool
  public var text: String?
}

/// What agents reach besides devbox.
public struct Link: Hashable, Sendable, Identifiable {
  public var id: String
  public var name: String
  public var isIn: Bool
  /// Why it can't be removed: "Built in, with your token".
  public var builtIn: String?
}

public struct Device: Hashable, Sendable, Identifiable {
  public enum Kind: String, Sendable { case phone, tablet, computer }
  public var id: String
  public var name: String
  public var how: String
  public var kind: Kind
  public var seen: Date
  public var rings: Bool
}

public struct Passkey: Hashable, Sendable, Identifiable {
  public var id: String
  public var name: String
  public var made: Date
  public var seen: Date?
}

public struct Token: Hashable, Sendable, Identifiable {
  public var id: String
  public var name: String
  /// How it begins.
  public var start: String
  public var made: Date
  public var seen: Date?
  /// Notifications go to its phone.
  public var rings: Bool
  /// This app's own.
  public var isThis: Bool
}

public struct Repo: Hashable, Sendable, Identifiable {
  public var name: String
  public var state: String
  /// Something of it is not on GitHub.
  public var isKept: Bool
  public var id: String { name }
}
public struct Repos: Hashable, Sendable {
  public var list: [Repo]
  /// Where artifacts are backed up to.
  public var artifacts: String?
  public var waiting: Int
}

/// What `/instance` says, before there is a token.
public struct About: Hashable, Sendable {
  public var version: String
  public var isConfigured: Bool
  public var power: Power.State
  /// What the app names to its dashboard for notifications.
  public var pushKey: String?
  /// It takes the passcode of an app; an older one has to be updated first.
  public var takesPasscode: Bool
}
