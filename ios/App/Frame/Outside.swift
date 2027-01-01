import ActivityKit
import Core
import Standards
import SwiftUI
import UserNotifications
import WidgetKit

/// What is seen of DevRex while it is closed: widgets, the number on its icon, and what goes on.
@MainActor
final class Outside {
  private let desk: Desk
  private var badge = -1
  private var shown: [String: Going]?
  private var version = 0

  init(_ desk: Desk) {
    self.desk = desk
    desk.dev.onGlance = {
      WidgetCenter.shared.reloadAllTimelines()
      ControlCenter.shared.reloadAllControls()
    }
    Ways.opens = { [weak desk] in desk?.open(path: $0) }
    Ways.does = { [weak self] in await self?.does($0) }
  }

  /// The number on the icon, and what goes on.
  func follows() {
    let needs = desk.dev.needs.count
    if needs != badge, desk.dev.sessions != nil {
      badge = needs
      UNUserNotificationCenter.current().setBadgeCount(needs)
    }
    goings()
  }

  /// The app begins what goes on and keeps it current while it runs; then the server does, in the same words. While
  /// nobody knows how things stand, none begins and none ends.
  private func goings() {
    guard ActivityAuthorizationInfo().areActivitiesEnabled, let all = Going.all(desk.dev) else {
      return
    }
    let wanted = all.filter {
      $0.what == .session
        ? desk.choices.agentsInIsland && $0.state != "sleep" : desk.choices.powerInIsland
    }
    let now = Dictionary(wanted.map { ($0.about, $0) }, uniquingKeysWith: { $1 })
    guard now != shown else { return }
    let before = shown ?? [:]
    shown = now
    let running = Activity<DevRexActivityAttributes>.activities
    for (about, it) in now where before[about] != it {
      let state = state(it)
      // (long after its end nobody knows better)
      let content = ActivityContent(
        state: state, staleDate: it.endsAt.map { $0 + 120 } ?? .now + 8 * 3600)
      let mine = running.filter { $0.attributes.about == about && $0.activityState == .active }
      if let one = mine.first {
        // two can begin at once, here and by the server: the younger goes
        for other in mine.dropFirst() { Self.end(other.id, nil, .immediate) }
        if state.isOver {
          Self.end(one.id, content, .after(.now + 300))
        } else {
          Self.update(one.id, content)
        }
      } else if !state.isOver {
        let what = DevRexActivityAttributes(
          what: it.what == .session ? "session" : "power", about: it.about, url: it.url)
        _ = try? Activity.request(
          attributes: what, content: content,
          pushType: desk.ringer.stand == .on && it.what == .session ? .token : nil)
      }
    }
    for one in running where now[one.attributes.about] == nil && one.activityState == .active {
      Self.end(one.id, nil, .immediate)
    }
  }
  private func state(_ it: Going) -> DevRexActivityAttributes.ContentState {
    version = max(version + 1, Int(Date.now.timeIntervalSince1970 * 1000))
    return .init(
      state: it.state, title: it.title, text: it.text, done: it.done,
      startedAt: it.startedAt.map { Int($0.timeIntervalSince1970) },
      endsAt: it.endsAt.map { Int($0.timeIntervalSince1970) }, version: version)
  }

  private typealias Contents = ActivityContent<DevRexActivityAttributes.ContentState>
  /// (an activity is no value that may go from one thread to another: it is found again by its id)
  nonisolated private static func update(_ id: String, _ to: Contents) {
    Task {
      await Activity<DevRexActivityAttributes>.activities.first { $0.id == id }?.update(to)
    }
  }
  nonisolated private static func end(
    _ id: String, _ last: Contents?, _ how: ActivityUIDismissalPolicy
  ) {
    Task {
      await Activity<DevRexActivityAttributes>.activities.first { $0.id == id }?
        .end(last, dismissalPolicy: how)
    }
  }

  /// For a button outside DevRex. Behind its lock nothing that changes something is done.
  private func does(_ ask: Ways.Ask) async -> String? {
    guard !desk.lock.isLocked else { return "Unlock DevRex first." }
    let deed: Deed =
      switch ask {
      case .wake: .wake
      case .answer(let session, let ask, let label): .answer(session: session, ask: ask, [[label]])
      }
    let how = await Glance.press(deed, in: Standards.shared)
    guard !how.isDone else {
      if ask == .wake { withAnimation(.easeOut(duration: 0.3)) { desk.isAtStage = true } }
      return nil
    }
    guard let said = Say.sentence(how) else { return "That was not done." }
    return [said.title, said.text].compactMap(\.self).joined(separator: " ")
  }
}
