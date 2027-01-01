import Core
import Standards
import SwiftUI
import UserNotifications

@main
struct Main: App {
  @UIApplicationDelegateAdaptor(Delegate.self) private var delegate
  var body: some Scene {
    WindowGroup { Whole() }
  }
}

/// What the app is made of, once.
@MainActor
enum Once {
  static let desk: Desk = {
    let choices = Choices()
    let ringer = Ringer(choices)
    let folder = URL.applicationSupportDirectory.appending(path: "devrex")
    let dev = DevRex(vault: Standards.shared, folder: folder)
    let desk = Desk(
      dev, lock: Lock(in: Standards.shared, marks: .standard), choices: choices, ringer: ringer)
    ringer.begins(with: dev)
    dev.onNews = { [weak desk] in desk?.tells($0) }
    dev.onForget = { [weak desk] in desk?.forgets() }
    return desk
  }()
  static let signal = Signal { desk.dev.signal($0) }
  static let outside = Outside(desk)
}

/// The app itself, or in a test and a preview the step it was opened with.
struct Whole: View {
  #if STEPS
    @State private var step = Standards.demo
  #endif
  @Environment(\.scenePhase) private var phase

  var body: some View {
    #if STEPS
      if let step { Demo(step: step) { self.step = $0 } } else { app }
    #else
      app
    #endif
  }

  private var app: some View {
    Root(desk: Once.desk, opens: true)
      .task {
        _ = (Once.signal, Once.outside)
        await Once.desk.dev.start()
        await Once.desk.ringer.renews()
      }
      .onChange(of: phase, initial: true) { _, now in
        let desk = Once.desk
        desk.dev.sight(now == .active)
        switch now {
        case .active:
          desk.lock.comesBack()
          Task { await Updates.shared.check() }
        case .background: desk.lock.goesAway()
        default: break
        }
      }
      .onChange(of: Once.desk.dev.sessions) { Once.outside.follows() }
      .onChange(of: Once.desk.dev.power) { Once.outside.follows() }
      .onOpenURL { Once.desk.open(url: $0) }
  }
}

extension Desk {
  /// `devrex://open/sessions/list`, from a widget or an activity.
  func open(url: URL) {
    let query = url.query(percentEncoded: true).map { "?" + $0 } ?? ""
    open(path: url.path(percentEncoded: true) + query)
  }
}

/// Something of the icon's menu was chosen.
final class Scenes: NSObject, UIWindowSceneDelegate {
  func windowScene(
    _ scene: UIWindowScene, performActionFor item: UIApplicationShortcutItem
  ) async -> Bool {
    Self.does(item.type)
    return true
  }
  static func does(_ type: String) {
    let desk = Once.desk
    guard type == "new" else { return desk.open(path: type) }
    desk.beginsSoon()
  }
}

/// What iOS tells an app and not a view.
final class Delegate: NSObject, UIApplicationDelegate, UNUserNotificationCenterDelegate {
  func application(
    _ application: UIApplication,
    didFinishLaunchingWithOptions options: [UIApplication.LaunchOptionsKey: Any]? = nil
  ) -> Bool {
    Letters.register()
    let center = UNUserNotificationCenter.current()
    center.delegate = self
    // (a button outside DevRex may have started it, without a window)
    _ = Once.outside
    application.shortcutItems = [
      Self.item("new", "New session", "plus"), Self.item("/sessions", "Sessions", "terminal"),
      Self.item("/devbox", "devbox", "server.rack"),
    ]
    let open = UNNotificationAction(identifier: "open", title: "Open", options: .foreground)
    let stay = UNNotificationAction(
      identifier: "stay", title: "Keep it awake", options: .authenticationRequired)
    center.setNotificationCategories([
      UNNotificationCategory(identifier: "needs", actions: [open], intentIdentifiers: []),
      UNNotificationCategory(identifier: "sleeps", actions: [stay], intentIdentifiers: []),
    ])
    return true
  }

  func application(
    _ application: UIApplication, didRegisterForRemoteNotificationsWithDeviceToken token: Data
  ) { Once.desk.ringer.gets(token) }
  func application(
    _ application: UIApplication, didFailToRegisterForRemoteNotificationsWithError error: any Error
  ) { Once.desk.ringer.gets(nil) }

  /// Held on the icon.
  private static func item(_ type: String, _ title: String, _ image: String)
    -> UIApplicationShortcutItem
  {
    UIApplicationShortcutItem(
      type: type, localizedTitle: title, localizedSubtitle: nil,
      icon: UIApplicationShortcutIcon(systemImageName: image))
  }
  func application(
    _ application: UIApplication, configurationForConnecting session: UISceneSession,
    options: UIScene.ConnectionOptions
  ) -> UISceneConfiguration {
    let how = UISceneConfiguration(name: nil, sessionRole: session.role)
    how.delegateClass = Scenes.self
    if let item = options.shortcutItem { Scenes.does(item.type) }
    return how
  }

  /// Upright, and nothing else.
  func application(
    _ application: UIApplication, supportedInterfaceOrientationsFor window: UIWindow?
  ) -> UIInterfaceOrientationMask { .portrait }

  /// While DevRex is open the island has what its server tells it by the line. What only a push says is shown there,
  /// too, and nothing is swallowed.
  nonisolated func userNotificationCenter(
    _ center: UNUserNotificationCenter, willPresent notification: UNNotification
  ) async -> UNNotificationPresentationOptions {
    let content = notification.request.content
    let kind = content.userInfo["kind"] as? String ?? content.categoryIdentifier
    let (title, words) = (content.title, content.body)
    let url = content.userInfo["url"] as? String
    return await MainActor.run { Self.shows(kind, title, words, url) }
  }
  @MainActor private static func shows(
    _ kind: String, _ title: String, _ words: String, _ url: String?
  ) -> UNNotificationPresentationOptions {
    let desk = Once.desk
    guard !desk.lock.isLocked else { return [.banner, .list, .sound] }
    // (an agent's question, a wake and a sleep come by the line already)
    guard !["needs", "power", "sleeps"].contains(kind) else { return [] }
    Feel.play(.warning, .call)
    desk.isle.say(
      Isle.News(
        key: "push " + title, title: title, words: words, stays: 4.5,
        act: url.map { path in { desk.open(path: path) } }))
    return []
  }

  nonisolated func userNotificationCenter(
    _ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse
  ) async {
    let said = response.notification.request.content.userInfo
    let action = response.actionIdentifier
    guard action != UNNotificationDismissActionIdentifier,
      let path = said["url"] as? String
    else { return }
    let (session, ask) = (said["session"] as? String, said["ask"] as? String)
    if action.hasPrefix("answer "), let session, let ask {
      await Self.answers(session, ask, String(action.dropFirst(7)), path)
    } else {
      await Self.opens(path, action)
    }
  }

  /// An answer from the Lock Screen. What became of it is said there, too, where it was not done.
  @MainActor private static func answers(
    _ session: String, _ ask: String, _ label: String, _ path: String
  ) async {
    let deed = Deed.answer(session: session, ask: ask, [[label]])
    let how = await Glance.press(deed, in: Standards.shared)
    guard !how.isDone else { return }
    let said = Say.sentence(how)
    let content = UNMutableNotificationContent()
    content.title = said?.title ?? "That was not done."
    content.body = said?.text ?? "Open DevRex to answer."
    content.userInfo = ["url": path]
    try? await UNUserNotificationCenter.current().add(
      UNNotificationRequest(identifier: "answer \(ask)", content: content, trigger: nil))
  }
  @MainActor private static func opens(_ path: String, _ action: String) async {
    if action == "stay" {
      let sleeps = URLComponents(string: path)?.queryItems?.first { $0.name == "sleeps" }?.value
      let at = sleeps.flatMap(Double.init).map { Date(timeIntervalSince1970: $0 / 1000) }
      let how = await Glance.press(.stay(at), in: Standards.shared)
      guard how.answer?.wasKept != true else { return }
      let content = UNMutableNotificationContent()
      content.title = "It may sleep all the same."
      content.body = Say.sentence(how)?.title ?? "That came too late."
      content.userInfo = ["url": "/devbox"]
      try? await UNUserNotificationCenter.current().add(
        UNNotificationRequest(identifier: "stay", content: content, trigger: nil))
      return
    }
    let desk = Once.desk
    await desk.dev.start()
    desk.open(path: path)
  }
}
