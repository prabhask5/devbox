import AppIntents
import Foundation

/// What a control, a widget, an activity or a shortcut asks of the app. The app says here what each of them does; what is
/// not the app never does any of it.
@MainActor enum Ways {
  static var opens: (@MainActor (String) -> Void)?
  /// Does it, and says what went wrong: nil when it is done.
  static var does: (@MainActor (Ask) async -> String?)?

  nonisolated enum Ask: Sendable, Equatable {
    case wake
    case answer(session: String, ask: String, String)
  }

  nonisolated static func url(_ path: String) -> URL? { URL(string: "devrex://open" + path) }
}

/// Opens DevRex at a page.
struct OpenPage: AppIntent {
  static let title: LocalizedStringResource = "Open a page of DevRex"
  static let isDiscoverable = false
  static let openAppWhenRun = true
  @Parameter(title: "Page") var path: String

  init() { path = "/" }
  init(_ path: String) { self.path = path }
  @MainActor func perform() async throws -> some IntentResult {
    Ways.opens?(path)
    return .result()
  }
}

struct WontDo: Error, CustomLocalizedStringResourceConvertible {
  let words: String
  var localizedStringResource: LocalizedStringResource { "\(words)" }
}

/// *Power up*, of a person's own press. The app opens with it, and shows the wake.
struct PowerUp: AppIntent {
  static let title: LocalizedStringResource = "Power up"
  static let description = IntentDescription("Wakes your devbox.")
  static let openAppWhenRun = true
  @MainActor func perform() async throws -> some IntentResult {
    Ways.opens?("/")
    if let wrong = await Ways.does?(.wake) { throw WontDo(words: wrong) }
    return .result()
  }
}

/// An answer, from a widget or the Lock Screen. The phone has to be unlocked for it.
struct AnswerIt: LiveActivityIntent {
  static let title: LocalizedStringResource = "Answer"
  static let isDiscoverable = false
  static let authenticationPolicy = IntentAuthenticationPolicy.requiresAuthentication
  @Parameter(title: "Session") var session: String
  @Parameter(title: "Question") var ask: String
  @Parameter(title: "Answer") var label: String
  init() { (session, ask, label) = ("", "", "") }
  init(_ session: String, _ ask: String, _ label: String) {
    (self.session, self.ask, self.label) = (session, ask, label)
  }
  @MainActor func perform() async throws -> some IntentResult {
    if let wrong = await Ways.does?(.answer(session: session, ask: ask, label)) {
      throw WontDo(words: wrong)
    }
    return .result()
  }
}
