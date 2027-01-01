import Foundation
import UserNotifications

/// Opens what came sealed, and puts the server's own words into the notification. What can't be opened is shown as it
/// came: it names the app and says nothing else.
nonisolated final class Notifications: UNNotificationServiceExtension {
  private var show: ((UNNotificationContent) -> Void)?
  private var came: UNNotificationContent?

  override func didReceive(
    _ request: UNNotificationRequest,
    withContentHandler show: @escaping (UNNotificationContent) -> Void
  ) {
    (self.show, came) = (show, request.content)
    guard let made = request.content.mutableCopy() as? UNMutableNotificationContent,
      let text = request.content.userInfo["sealed"] as? String, let sealed = Data(url64: text),
      let kept = Kept.all, let open = try? Sealed.open(sealed, key: kept.key, auth: kept.auth),
      let said = (try? JSONSerialization.jsonObject(with: open)) as? [String: Any],
      let title = said["title"] as? String
    else { return show(request.content) }
    made.title = title
    made.body = said["body"] as? String ?? ""
    if let badge = said["badge"] as? Int { made.badge = NSNumber(value: badge) }
    if said["silent"] as? Bool == true { made.sound = nil }
    let kind = said["kind"] as? String ?? ""
    made.threadIdentifier = said["thread"] as? String ?? kind
    made.categoryIdentifier = said["category"] as? String ?? kind
    switch said["level"] as? String {
    case "time-sensitive": made.interruptionLevel = .timeSensitive
    case "passive": made.interruptionLevel = .passive
    case "active": made.interruptionLevel = .active
    default: break
    }
    made.userInfo["url"] = said["url"] as? String
    made.userInfo["about"] = said["about"] as? String
    show(made)
  }

  override func serviceExtensionTimeWillExpire() {
    if let came { show?(came) }
  }
}
