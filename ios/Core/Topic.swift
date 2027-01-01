import Foundation
import Wire

/// Something that is read, each from its own place on the server. `DevRex.look` keeps it current while it is shown.
public enum Topic: Hashable, Sendable {
  case power, log, load, sessions, history, artifacts, schedules
  case settings, agents, connections, devices, passkeys, tokens, repos
  case artifact(String)
  /// It as it was then.
  case version(artifact: String, Int)
  case changes(session: String)
  case screens(session: String)
  case closing(session: String)
  case helper(session: String, String)
  case branches(repo: String)
  case signingIn(Agent)

  var path: String {
    let part = Address.part
    return switch self {
    case .power: "power"
    case .log: "power/log"
    case .load: "load"
    case .sessions: "sessions"
    case .history: "history"
    case .artifacts: "artifacts"
    case .schedules: "schedules"
    case .settings: "settings"
    case .agents: "agents"
    case .connections: "connections"
    case .devices: "devices"
    case .passkeys: "auth/passkeys"
    case .tokens: "tokens"
    case .repos: "repos"
    case .artifact(let id): "artifacts/" + part(id)
    case .version(let id, let n): "artifacts/\(part(id))/versions/\(n)"
    case .changes(let id): "sessions/\(part(id))/changes"
    case .screens(let id): "sessions/\(part(id))/screens"
    case .closing(let id): "sessions/\(part(id))/closing"
    case .helper(let id, let sub): "sessions/\(part(id))/subagents/\(part(sub))"
    case .branches(let repo): "repos/\(part(repo))/branches"
    case .signingIn(let agent): "agents/\(agent.rawValue)/in"
    }
  }

  /// It is still there when the app is opened the next time. What would be lost by closing a session and how a
  /// sign-in stands are only true now.
  var isKept: Bool {
    switch self {
    case .closing, .signingIn, .branches: false
    default: true
    }
  }

  /// Whether what the server names as changed is this, or all below that.
  func isUnder(_ name: String) -> Bool {
    path == name || name.contains("/") && path.hasPrefix(name + "/")
      // (the list's own name says that something in it is another, and not which)
      || name == "agents" && path.hasPrefix("agents/")
  }

  /// What the app reads in any case, in this order.
  static let always: [Topic] = [.power, .sessions, .settings, .load, .artifacts, .agents, .log]
}

/// Why a page has nothing, or nothing new.
public enum Missing: Equatable, Sendable {
  /// *Nothing is there*: it was deleted or closed.
  case gone
  /// devbox sleeps, and this was never read before.
  case asleep
  /// *Not on this phone yet*
  case noSignal
  /// *This did not arrive*, with the server's own sentence where it has one.
  case failed(String?)
}
