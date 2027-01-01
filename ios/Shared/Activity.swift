import ActivityKit
import Foundation

/// What goes on after DevRex is left: an agent at work, a wake, a sleep. The server writes the same words for a session;
/// its name must match to the letter.
nonisolated struct DevRexActivityAttributes: ActivityAttributes, Sendable {
  struct ContentState: Codable, Hashable, Sendable {
    /// A session's `run`, `need`, `sleep`, and its end: `idle`, `fail`, `stop`, `ended`; for devbox `running`, `failed`, `done`.
    var state: String
    var title: String
    var text: String
    /// 0 to 1, or nil where nobody knows.
    var done: Double?
    /// Seconds since 1970.
    var startedAt: Int?
    var endsAt: Int?
    /// Grows with each that is sent.
    var version: Int?

    enum CodingKeys: String, CodingKey {
      case state, title, text, done, version
      case startedAt = "started_at"
      case endsAt = "ends_at"
    }
    var isOver: Bool { !["run", "need", "sleep", "running"].contains(state) }
  }
  /// `session`, or `power` for a wake or a sleep.
  var what: String
  /// `session:<id>`
  var about: String
  /// The page of it.
  var url: String
}
