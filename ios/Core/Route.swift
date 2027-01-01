import Foundation
import Wire

/// An address of the web app, from a notification, a widget or a link, and the page of the app it is.
public enum Route: Hashable, Sendable {
  public enum Setting: String, CaseIterable, Sendable {
    case notifications, lock, passcode, devices, tokens, agents, connections, repositories, devbox
    case keys, about
  }
  case home
  /// `sleeps`: it came by the notification of that sleep, which it calls off: `Deed.stay`.
  case devbox(sleeps: Date?)
  case sessions, scheduled
  case session(String)
  case changes(session: String)
  case screens(session: String, shot: String?)
  case artifacts
  case artifact(String)
  /// By its title, as artifacts name each other.
  case artifactNamed(String)
  case history
  case settings(Setting?)
  /// *Nothing is there.*
  case nowhere

  /// A path, or the whole address of a page.
  public init(_ address: String) {
    guard let it = URLComponents(string: address) else {
      self = .nowhere
      return
    }
    let parts = it.path.split(separator: "/").map(String.init)
    let second = parts.count > 1 ? parts[1] : nil
    switch (parts.first, parts.count) {
    case (nil, _): self = .home
    case ("devbox", 1):
      let sleeps = it.queryItems?.first { $0.name == "sleeps" }?.value.flatMap(Double.init)
      self = .devbox(
        sleeps: sleeps.flatMap { $0 > 0 ? Date(timeIntervalSince1970: $0 / 1000) : nil })
    case ("sessions", 1): self = .sessions
    case ("scheduled", 1): self = .scheduled
    case ("sessions", 2): self = .session(second ?? "")
    case ("sessions", 3) where parts[2] == "changes": self = .changes(session: parts[1])
    case ("sessions", 3) where parts[2] == "screens":
      self = .screens(session: parts[1], shot: nil)
    case ("sessions", 4) where parts[2] == "screens":
      self = .screens(session: parts[1], shot: parts[3])
    case ("artifacts", 1): self = .artifacts
    case ("artifacts", 2):
      self =
        parts[1].hasPrefix("~") ? .artifactNamed(String(parts[1].dropFirst())) : .artifact(parts[1])
    case ("history", 1): self = .history
    case ("settings", 1): self = .settings(nil)
    case ("settings", 2): self = Setting(rawValue: parts[1]).map(Route.settings) ?? .nowhere
    default: self = .nowhere
    }
  }

  /// For `DevRex.shows(page:)`: what the server calls it.
  public var page: String {
    let part = Address.part
    return switch self {
    case .home: "/"
    case .devbox: "/devbox"
    case .sessions: "/sessions"
    case .scheduled: "/scheduled"
    case .session(let id): "/sessions/" + part(id)
    case .changes(let id): "/sessions/\(part(id))/changes"
    case .screens(let id, let shot):
      "/sessions/\(part(id))/screens" + (shot.map { "/" + part($0) } ?? "")
    case .artifacts: "/artifacts"
    case .artifact(let id): "/artifacts/" + part(id)
    case .artifactNamed(let name): "/artifacts/~" + part(name)
    case .history: "/history"
    case .settings(let it): "/settings" + (it.map { "/" + $0.rawValue } ?? "")
    case .nowhere: ""
    }
  }
}
