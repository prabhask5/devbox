import ActivityKit
import Core
import CryptoKit
import Foundation
import Observation
import Standards
import SwiftUI
import UIKit
import UserNotifications
import Wire

/// Notifications while DevRex is closed. The app gets an address for its push token from the dashboard it was installed
/// from, and gives that address with keys of its own to the server. What comes is sealed; the notification service
/// opens it. Nothing here knows a key of Apple's.
@MainActor @Observable
final class Ringer {
  enum Stand: Equatable {
    /// Nobody was asked yet, or it is switched off here.
    case off
    case on
    /// In iOS Settings.
    case denied
  }
  var stand = Stand.off
  /// At work with *Turn them on*, *Let it ring*.
  private(set) var isAtWork = false
  private(set) var isTesting = false

  @ObservationIgnored private let choices: Choices
  @ObservationIgnored private var dev: DevRex?
  @ObservationIgnored private var waiting: CheckedContinuation<Data?, Never>?
  @ObservationIgnored private var token: Data?
  @ObservationIgnored private var following: [String: Task<Void, Never>] = [:]

  init(_ choices: Choices) { self.choices = choices }

  /// Why it does not ring, as a sentence.
  struct Silent: Error { let why: String }

  func begins(with dev: DevRex) { self.dev = dev }

  /// What iOS says of it now.
  func looks() async {
    #if STEPS
      if Standards.demo != nil { return }
    #endif
    switch await UNUserNotificationCenter.current().notificationSettings().authorizationStatus {
    case .denied: stand = .denied
    case .authorized, .provisional, .ephemeral: stand = choices.rings ? .on : .off
    default: stand = .off
    }
  }
  /// At each launch everything once more: tokens and addresses change.
  func renews() async {
    await looks()
    guard stand == .on else { return }
    try? await registers()
  }

  /// *Turn them on*: iOS asks, the address is made, the server gets it, and the test rings. Says why it does not.
  func letItRing() async throws(Silent) {
    guard !isAtWork else { return }
    isAtWork = true
    defer { isAtWork = false }
    let center = UNUserNotificationCenter.current()
    let may = (try? await center.requestAuthorization(options: [.alert, .sound, .badge])) ?? false
    guard may else {
      stand = .denied
      throw Silent(why: "Notifications are off for DevRex in iOS Settings.")
    }
    choices.rings = true
    stand = .on
    try await registers()
    try await test()
  }
  func off() async {
    choices.rings = false
    await looks()
    guard let kept = Kept.all, let dev else { return }
    for one in kept.endpoints.values {
      await dev.press(.hush(one))
      await Relay.forgets(one)
    }
    Kept.forgets()
  }
  /// The server is none of ours any more.
  func forgets() {
    let old = Kept.all.map { Array($0.endpoints.values) } ?? []
    Kept.forgets()
    stand = .off
    for task in following.values { task.cancel() }
    following = [:]
    Task { for one in old { await Relay.forgets(one) } }
  }

  /// The web's own test, to this iPhone.
  func test() async throws(Silent) {
    guard let dev else { return }
    isTesting = true
    defer { isTesting = false }
    let how = await dev.press(.testRing)
    guard !how.isDone else { return }
    throw Silent(why: Self.words(how))
  }

  private func registers() async throws(Silent) {
    guard let dev else { return }
    guard let sender = dev.about?.pushKey else {
      throw Silent(why: "Your DevRex can't ring this iPhone yet. Update it.")
    }
    guard Relay.isThere else {
      throw Silent(why: "This build of the app came without a dashboard, so nothing can ring it.")
    }
    guard let token = await asksIOS() else {
      throw Silent(why: "iOS gave no address for this iPhone. Try again with a signal.")
    }
    var kept =
      Kept.all
      ?? Kept(
        key: P256.KeyAgreement.PrivateKey().rawRepresentation,
        auth: Data((0..<16).map { _ in UInt8.random(in: 0...255) }))
    if kept.sender != sender { (kept.sender, kept.endpoints) = (sender, [:]) }
    let at = try await Relay.address(
      for: token, kind: "device", sender: sender, old: kept.endpoints["device"])
    kept.endpoints["device"] = at
    guard kept.keeps(), let mine = try? P256.KeyAgreement.PrivateKey(rawRepresentation: kept.key)
    else { throw Silent(why: "The iPhone could not write it down.") }
    let how = await dev.press(
      .ring(
        RingAddress(
          endpoint: at, p256dh: mine.publicKey.x963Representation.url64, auth: kept.auth.url64,
          wants: RingKind.allCases)))
    guard how.isDone else { throw Silent(why: Self.words(how)) }
    follows(sender)
  }

  /// The token of this iPhone, as iOS gives it.
  private func asksIOS() async -> Data? {
    if let token { return token }
    waiting?.resume(returning: nil)
    return await withCheckedContinuation { then in
      waiting = then
      UIApplication.shared.registerForRemoteNotifications()
      Task {
        try? await Task.sleep(for: .seconds(15))
        gets(nil)
      }
    }
  }
  func gets(_ new: Data?) {
    if let new { token = new }
    waiting?.resume(returning: new ?? token)
    waiting = nil
  }

  // MARK: Live Activities

  /// The server starts them, and keeps those that run current.
  private func follows(_ sender: String) {
    guard following["start"] == nil, choices.agentsInIsland else { return }
    following["start"] = Task { [weak self] in
      for await token in Activity<DevRexActivityAttributes>.pushToStartTokenUpdates {
        await self?.gives(token, kind: "activity_start", sender: sender, about: nil)
      }
    }
    following["activities"] = Task { [weak self] in
      for activity in Activity<DevRexActivityAttributes>.activities {
        self?.follows(activity, sender)
      }
      for await activity in Activity<DevRexActivityAttributes>.activityUpdates {
        self?.follows(activity, sender)
      }
    }
  }
  private func follows(_ one: Activity<DevRexActivityAttributes>, _ sender: String) {
    guard following[one.id] == nil else { return }
    let about = one.attributes.about
    following[one.id] = Task { [weak self] in
      for await token in one.pushTokenUpdates {
        await self?.gives(token, kind: "activity", sender: sender, about: about)
      }
    }
  }
  private func gives(_ token: Data, kind: String, sender: String, about: String?) async {
    guard let dev, let kept = Kept.all else { return }
    guard
      let at = try? await Relay.address(
        for: token, kind: kind, sender: sender, old: about == nil ? kept.endpoints[kind] : nil)
    else { return }
    if about == nil, var now = Kept.all {
      now.endpoints[kind] = at
      now.keeps()
    }
    await dev.press(
      .ring(
        RingAddress(
          kind: kind == "activity" ? .activity : .activityStart, endpoint: at, about: about)))
  }
  func activitiesChanged() {
    guard !choices.agentsInIsland else {
      Task { await renews() }
      return
    }
    for task in following.values { task.cancel() }
    following = [:]
    Task {
      for one in Activity<DevRexActivityAttributes>.activities {
        await one.end(nil, dismissalPolicy: .immediate)
      }
      guard let at = Kept.all?.endpoints["activity_start"] else { return }
      await dev?.press(.hush(at))
    }
  }

  static func words(_ how: Outcome) -> String {
    if how == .gone { return "Your DevRex can't ring this iPhone yet. Update it." }
    guard let said = Say.sentence(how) else { return "Your server isn’t answering." }
    return said.text ?? said.title
  }
}

/// The dashboard that hands notifications on to Apple.
private enum Relay {
  private static func said(_ key: String) -> String? {
    guard let text = Bundle.main.object(forInfoDictionaryKey: key) as? String, !text.isEmpty else {
      return nil
    }
    return text
  }
  static var isThere: Bool { said("StandardsUpdates") != nil && said("StandardsKey") != nil }

  static func address(for token: Data, kind: String, sender: String, old: String?)
    async throws(Ringer.Silent) -> String
  {
    let body: [String: JSON] = [
      "phone": .text(UIDevice.current.identifierForVendor?.uuidString ?? ""),
      "model": .text(model), "build": .int(Int64(Standards.build)),
      "version": .text(Standards.version), "kind": .text(kind),
      "token": .text(token.map { String(format: "%02x", $0) }.joined()),
      "topic": .text(Bundle.main.bundleIdentifier ?? ""), "sender": .text(sender),
      "endpoint": old.map(JSON.text) ?? .null,
    ]
    guard let (status, answer) = await ask("POST", .object(body)) else {
      throw .init(why: "Your dashboard didn't answer. Try again.")
    }
    if status == 200, let at = answer["endpoint"]?.text { return at }
    switch (status, answer["why"]?.text) {
    case (409, "unknown"):
      throw .init(
        why:
          "Your dashboard doesn't know this iPhone yet. Open the app's page there once in Safari.")
    case (409, _):
      throw .init(why: "Your dashboard has no key from Apple yet, so nothing can ring.")
    case (404, _): throw .init(why: "Your dashboard is older. Update it, and try again.")
    case (403, _): throw .init(why: "This app is not shared with this iPhone any more.")
    default: throw .init(why: "Your dashboard didn't answer. Try again.")
    }
  }
  static func forgets(_ endpoint: String) async {
    _ = await ask("DELETE", ["endpoint": .text(endpoint)])
  }

  private static func ask(_ method: String, _ body: JSON) async -> (Int, JSON)? {
    guard let at = said("StandardsUpdates").flatMap(URL.init(string:)),
      let key = said("StandardsKey")
    else { return nil }
    var request = URLRequest(
      url: at.appending(path: "push"), cachePolicy: .reloadIgnoringLocalCacheData,
      timeoutInterval: 15)
    request.httpMethod = method
    request.setValue("Bearer \(key)", forHTTPHeaderField: "authorization")
    request.setValue("application/json", forHTTPHeaderField: "content-type")
    request.httpBody = try? JSONEncoder().encode(body)
    guard let (data, answer) = try? await URLSession.shared.data(for: request) else { return nil }
    return (
      (answer as? HTTPURLResponse)?.statusCode ?? 0,
      (try? JSONDecoder().decode(JSON.self, from: data)) ?? .null
    )
  }

  private static let model: String = {
    var it = utsname()
    uname(&it)
    return withUnsafeBytes(of: &it.machine) { raw in
      String(decoding: raw.prefix { $0 != 0 }, as: UTF8.self)
    }
  }()
}
