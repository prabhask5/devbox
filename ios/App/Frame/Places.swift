import Foundation

/// Where one can be in DevRex. The paths are the web app's: notifications, widgets and links have them.
nonisolated enum Place: Hashable, Sendable {
  case home, sessions, artifacts, history, settings
  case devbox
  case session(String)
  case sub(session: String, sub: String, title: String)
  case changes(String)
  case shots(String)
  case shot(session: String, shot: String)
  case artifact(String)
  /// A link names it, and nobody has written it yet.
  case unwritten(String)
  case connection, notifications, lock, keys, passcode, devices, tokens, agents, connections
  case repositories, box, about
  case missing(String)

  /// The five places of the bar, in its order.
  static let tabs: [Place] = [.home, .sessions, .artifacts, .history, .settings]

  init(path: String) {
    let bare = path.split(separator: "?", omittingEmptySubsequences: false).first ?? ""
    let p = bare.split(separator: "/").map { String($0).removingPercentEncoding ?? String($0) }
    switch (p.first, p.count) {
    case (nil, _): self = .home
    case ("devbox", 1): self = .devbox
    case ("sessions", 1), ("scheduled", 1): self = .sessions
    case ("sessions", 2): self = .session(p[1])
    case ("sessions", 3) where p[2] == "changes": self = .changes(p[1])
    case ("sessions", 3) where p[2] == "screens": self = .shots(p[1])
    case ("sessions", 4) where p[2] == "screens": self = .shot(session: p[1], shot: p[3])
    case ("artifacts", 1): self = .artifacts
    case ("artifacts", 2): self = .artifact(p[1])
    case ("history", 1): self = .history
    case ("settings", 1): self = .settings
    case ("settings", 2): self = Self.pages[p[1]] ?? .missing(path)
    default: self = .missing(path)
    }
  }

  private static let pages: [String: Place] = [
    "connection": .connection, "notifications": .notifications, "lock": .lock, "keys": .keys,
    "passcode": .passcode, "devices": .devices, "tokens": .tokens, "agents": .agents,
    "connections": .connections, "repositories": .repositories, "repos": .repositories,
    "devbox": .box, "box": .box, "about": .about,
  ]

  /// What the server is told one looks at: no notification comes about that.
  var path: String {
    switch self {
    case .home: "/"
    case .sessions: "/sessions"
    case .artifacts: "/artifacts"
    case .history: "/history"
    case .settings: "/settings"
    case .devbox: "/devbox"
    case .session(let id), .sub(let id, _, _): "/sessions/" + id
    case .changes(let id): "/sessions/\(id)/changes"
    case .shots(let id): "/sessions/\(id)/screens"
    case .shot(let id, let shot): "/sessions/\(id)/screens/\(shot)"
    case .artifact(let id): "/artifacts/" + id
    case .unwritten, .missing: ""
    default: "/settings/" + (Self.pages.first { $0.value == self }?.key ?? "")
    }
  }

  /// Which of the bar's places it belongs to.
  var tab: Place {
    switch self {
    case .home, .devbox, .missing: .home
    case .sessions, .session, .sub, .changes, .shots, .shot: .sessions
    case .artifacts, .artifact, .unwritten: .artifacts
    case .history: .history
    default: .settings
    }
  }

  /// Where *back* leads when the page was opened from outside.
  var parent: Place {
    switch self {
    case .sub(let id, _, _), .changes(let id), .shots(let id): .session(id)
    case .shot(let id, _): .shots(id)
    default: tab
    }
  }
  var hasBar: Bool { Self.tabs.contains(self) || self == .devbox || isMissing }
  private var isMissing: Bool { if case .missing = self { true } else { false } }

  var name: String {
    switch self {
    case .home: "Home"
    case .sessions: "Sessions"
    case .artifacts: "Artifacts"
    case .history: "History"
    case .settings: "Settings"
    default: "The page before"
    }
  }
  var sign: Glyph {
    switch self {
    case .sessions: .sessions
    case .artifacts: .artifact
    case .history: .history
    case .settings: .settings
    default: .home
    }
  }
}
