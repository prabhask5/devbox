import Foundation
import Wire

/// Something the user does that the server is asked for. `DevRex.press` does it once.
public enum Deed: Hashable, Sendable {
  // Power. Only a person's own press may be a `wake`: never the opening of the app, a page or a timer.
  case wake, sleep
  /// Calls off the sleep that was announced, by its time where a notification named it.
  case stay(Date?)
  case stopKeeper(String), keep(String), stopRest

  // Sessions
  case start(Start)
  case answer(session: String, ask: String, [[String]])
  case stop(session: String)
  case here(session: String)
  case model(session: String, model: String, effort: String)
  case resume(session: String)
  case close(session: String)
  case rename(session: String, String)
  case takeScreens(session: String)
  case noteOnScreen(session: String, shot: String, id: String, x: Double, y: Double, String)
  case sendNotes(session: String)
  /// Makes one where its id is "", else changes it.
  case schedule(Schedule)
  case runSchedule(String), deleteSchedule(String)

  // Artifacts
  case newArtifact(title: String?)
  case renameArtifact(String, String)
  case pin(String, Bool)
  case deleteArtifact(String), restoreArtifact(String)
  case edit(artifact: String, element: String, markdown: String)
  /// While the user writes in an element an agent leaves it alone.
  case hold(artifact: String, element: String, Bool)
  case tick(artifact: String, element: String, Bool)
  case comment(artifact: String, element: String, id: String, words: String?, String)
  case dropComment(artifact: String, String)
  case reply(artifact: String, comment: String, String)
  /// To a session, or `Deed.newSession`.
  case sendComments(artifact: String, to: String)
  case restoreVersion(artifact: String, Int)

  // Settings
  case rings([RingKind: Ring])
  case startWith(Agent?)
  case models([Agent: String]), efforts([Agent: String])
  case keys([String])
  case look(ServerSettings.Look)
  case zone(String)
  case syncRepos
  case signIn(Agent), signInSays(Agent, String), endSignIn(Agent)
  case connect(address: String), signInTo(link: String), removeLink(String)

  // Who may come in: each with the web app's passcode
  case makeToken(String), stopToken(String)
  case addDevice, signOutDevice(String)
  case removePasskey(String)
  case changePasscode(to: String)
  /// Whether the passcode is right, and nothing else.
  case checkPasscode
  case signOutHere, signOutEverywhere

  // Notifications
  case ring(RingAddress), hush(String), testRing

  public static let newSession = "new"
}

/// Where a push for this phone goes: what the dashboard the app came from gave it, and the keys the phone made.
public struct RingAddress: Hashable, Sendable {
  public enum Kind: String, Sendable {
    case device, activity
    case activityStart = "activity_start"
  }
  public var kind: Kind
  public var endpoint: String
  /// For a device alone.
  public var p256dh: String?
  public var auth: String?
  public var wants: [RingKind]?
  /// For an activity alone: `session:<id>`.
  public var about: String?
  public init(
    kind: Kind = .device, endpoint: String, p256dh: String? = nil, auth: String? = nil,
    wants: [RingKind]? = nil, about: String? = nil
  ) {
    self.kind = kind
    self.endpoint = endpoint
    self.p256dh = p256dh
    self.auth = auth
    self.wants = wants
    self.about = about
  }
}

/// What came back. What is in it is shown this once, and is never kept or printed.
public struct Answer: Sendable, Equatable {
  public var id: String?
  /// A page to open, the link for another device, or the address a token is for.
  public var url: String?
  public var token: String?
  /// Of `stay`: whether that sleep was called off.
  public var wasKept: Bool?
  public init() {}
}

/// How something that was pressed ended.
public enum Outcome: Sendable, Equatable {
  /// Done, and what the app shows has it.
  case done(Answer)
  /// No answer came: it may be done all the same. What is there was read again; nothing is sent a second time.
  case unsure
  /// The server said no, in a sentence to show.
  case refused(String)
  /// The thing is not there any more.
  case gone
  /// devbox sleeps: *Power up*.
  case asleep
  case wrongPasscode
  /// Too many tries. Until then the keys rest.
  case wait(until: Date)
  /// It goes with the passcode alone: ask, and press again with it.
  case needsPasscode
  /// The web app has none yet.
  case noPasscode
  /// *This server has to be updated first.*
  case older
  /// Nothing was sent.
  case noSignal
  /// The server was not reached. Nothing was done.
  case notAnswering
  /// The same is at work already. Nothing was sent.
  case busy
  case signedOut

  public var isDone: Bool { if case .done = self { true } else { false } }
  public var answer: Answer? { if case .done(let it) = self { it } else { nil } }
}
