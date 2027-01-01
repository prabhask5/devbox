import Core
import Foundation
import Standards
import UserNotifications

/// Opens what came sealed, and puts the server's own words into the notification. What can't be opened is shown as it
/// came: it names the app and says nothing else.
nonisolated final class Notifications: UNNotificationServiceExtension {
  private var show: ((UNNotificationContent) -> Void)?
  private var made: UNMutableNotificationContent?

  override func didReceive(
    _ request: UNNotificationRequest,
    withContentHandler show: @escaping (UNNotificationContent) -> Void
  ) {
    self.show = show
    guard let made = request.content.mutableCopy() as? UNMutableNotificationContent,
      let text = request.content.userInfo["sealed"] as? String, let sealed = Data(url64: text),
      let kept = Kept.all, let open = try? Sealed.open(sealed, key: kept.key, auth: kept.auth),
      let said = (try? JSONSerialization.jsonObject(with: open)) as? [String: Any],
      let title = said["title"] as? String
    else { return show(request.content) }
    self.made = made
    made.title = title
    made.body = said["body"] as? String ?? ""
    if let badge = said["badge"] as? Int { made.badge = NSNumber(value: badge) }
    if said["silent"] as? Bool == true { made.sound = nil }
    let kind = said["kind"] as? String ?? ""
    let url = said["url"] as? String ?? "/"
    made.threadIdentifier = said["thread"] as? String ?? kind
    made.categoryIdentifier = url.contains("sleeps=") ? "sleeps" : kind
    switch said["level"] as? String {
    case "time-sensitive": made.interruptionLevel = .timeSensitive
    case "passive": made.interruptionLevel = .passive
    case "active": made.interruptionLevel = .active
    default: break
    }
    made.userInfo["url"] = url
    made.userInfo["kind"] = kind
    made.userInfo["about"] = said["about"] as? String
    if kind == "needs", Standards.shared.value(Bool.self, for: "question.shown") == false {
      made.body = "Open DevRex to see it."
      return show(made)
    }
    let parts = url.split(separator: "/").map(String.init)
    guard kind == "needs", parts.count == 2, parts[0] == "sessions" else { return show(made) }
    answers(made, parts[1], show)
  }

  /// The first two answers stand under the question. Without a signal it comes without them.
  private func answers(
    _ made: UNMutableNotificationContent, _ session: String,
    _ show: @escaping (UNNotificationContent) -> Void
  ) {
    let way = Way(made: made, show: show)
    Task {
      let now = await Glance.read(in: Standards.shared)
      guard let one = now?.needs.first(where: { $0.id == session }), let ask = one.ask,
        !one.answers.isEmpty
      else { return way.show(way.made) }
      let name = "needs " + ask
      let center = UNUserNotificationCenter.current()
      var all = await center.notificationCategories().filter { !$0.identifier.hasPrefix("needs ") }
      let actions = one.answers.map {
        UNNotificationAction(
          identifier: "answer " + $0, title: $0, options: .authenticationRequired)
      }
      all.insert(UNNotificationCategory(identifier: name, actions: actions, intentIdentifiers: []))
      center.setNotificationCategories(all)
      // (iOS has them once it was asked for them again)
      _ = await center.notificationCategories()
      way.made.categoryIdentifier = name
      way.made.userInfo["session"] = session
      way.made.userInfo["ask"] = ask
      way.show(way.made)
    }
  }
  /// What iOS gives a service is its alone, and no other thread's.
  private struct Way: @unchecked Sendable {
    let made: UNMutableNotificationContent
    let show: (UNNotificationContent) -> Void
  }

  override func serviceExtensionTimeWillExpire() {
    if let made { show?(made) }
  }
}
