import Foundation

/// What goes on and can stand on the Lock Screen: each agent at work, a wake, a sleep. The server goes on with a
/// session's by pushes, in the same words.
public struct Going: Identifiable, Hashable, Sendable {
  public enum What: String, Codable, Sendable { case session, wake, sleep }
  public let what: What
  /// By this it is registered for pushes: `session:<id>`.
  public let about: String
  /// The page it opens.
  public let url: String
  public let agent: Agent?
  public let state: String
  public let title: String
  public let text: String
  /// 0 to 1, or nil where nobody knows.
  public let done: Double?
  public let startedAt: Date?
  public let endsAt: Date?
  public var id: String { about }

  /// All there are now. Nil while nobody knows: before the server has said how it stands, and while what is shown is
  /// old or from before a sleep. Begin none then, and end none.
  @MainActor public static func all(_ it: DevRex, now: Date = Date()) -> [Going]? {
    guard it.isCurrent(.power) else { return nil }
    var out: [Going] = []
    if let wake = it.power?.wake, it.power?.state == .waking { out.append(Going(wake)) }
    if let down = it.power?.down, it.power?.state == .stopping { out.append(Going(down, now)) }
    guard it.isCurrent(.sessions) else { return out.isEmpty ? nil : out }
    for one in it.sessions ?? [] where one.agent != .terminal {
      // (one that failed or is done needs no light)
      guard [.working, .asking, .paused].contains(one.state) else { continue }
      out.append(
        Going(
          what: .session, about: "session:" + one.id, url: "/sessions/" + one.id, agent: one.agent,
          state: one.state.rawValue, title: one.title, text: one.status, done: nil,
          startedAt: one.started, endsAt: one.resumes))
    }
    return out
  }

  private init(_ it: Wake) {
    self.init(
      what: .wake, about: "wake", url: "/devbox", agent: nil,
      state: it.error == nil ? "running" : "failed",
      title: it.error == nil ? "devbox wakes up" : "It did not wake",
      text: it.error ?? Say.phase(it), done: it.done, startedAt: it.began,
      endsAt: it.usual > 0 ? it.began + it.usual : nil)
  }
  private init(_ it: Down, _ now: Date) {
    self.init(
      what: .sleep, about: "sleep", url: "/devbox", agent: nil, state: "running",
      title: "devbox is going to sleep", text: Say.phase(it), done: it.phase == 1 ? it.part : nil,
      startedAt: nil, endsAt: it.left > 0 ? now + it.left : nil)
  }
  private init(
    what: What, about: String, url: String, agent: Agent?, state: String, title: String,
    text: String, done: Double?, startedAt: Date?, endsAt: Date?
  ) {
    self.what = what
    self.about = about
    self.url = url
    self.agent = agent
    self.state = state
    self.title = title
    self.text = text
    self.done = done
    self.startedAt = startedAt
    self.endsAt = endsAt
  }
}

extension Wake {
  /// How far all of it is, 0 to 1, by how long each phase usually takes.
  public var done: Double {
    let each = self.each.count == Self.phases ? self.each : Array(repeating: 1, count: Self.phases)
    let all = each.reduce(0, +)
    guard all > 0, phase < Self.phases else { return phase >= Self.phases ? 1 : 0 }
    return min((each.prefix(max(phase, 0)).reduce(0, +) + each[max(phase, 0)] * part) / all, 1)
  }
}
