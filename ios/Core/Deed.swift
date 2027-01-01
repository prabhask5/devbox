import Foundation
import Wire

/// Something the user does that the server is asked for. `DevRex.press` does it once.
public enum Deed: Hashable, Sendable {
  // Power. Only a person's own press may be a `wake`: never the opening of the app, a page or a timer.
  case wake, sleep
  /// Calls off the sleep that was announced, by its time where a notification named it.
  case stay(Date?)
  case stopKeeper(String)
  case keep(String)
  case stopRest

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
  case runSchedule(String)
  case deleteSchedule(String)

  // Artifacts
  case newArtifact(title: String?)
  case renameArtifact(String, String)
  case pin(String, Bool)
  case deleteArtifact(String)
  case restoreArtifact(String)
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
  case models([Agent: String])
  case efforts([Agent: String])
  case keys([String])
  case look(ServerSettings.Look)
  case zone(String)
  case syncRepos
  case signIn(Agent)
  case signInSays(Agent, String)
  case endSignIn(Agent)
  case connect(address: String)
  case signInTo(link: String)
  case removeLink(String)

  // Who may come in: each with the web app's passcode
  case makeToken(String)
  case stopToken(String)
  case addDevice
  case signOutDevice(String)
  case removePasskey(String)
  case changePasscode(to: String)
  /// Whether the passcode is right, and nothing else.
  case checkPasscode
  case signOutHere, signOutEverywhere

  // Notifications
  case ring(RingAddress)
  case hush(String)
  case testRing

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

// MARK: How each is asked

extension Deed {
  /// By this it is known to be at work. Nothing that is typed is in it.
  public var key: String {
    switch self {
    case .wake: "wake"
    case .sleep: "sleep"
    case .stay: "stay"
    case .stopKeeper(let id): "stop " + id
    case .keep(let id): "keep " + id
    case .stopRest: "stop rest"
    case .start: "start"
    case .answer(let id, _, _): "answer " + id
    case .stop(let id): "interrupt " + id
    case .here(let id): "here " + id
    case .model(let id, _, _): "model " + id
    case .resume(let id): "resume " + id
    case .close(let id): "close " + id
    case .rename(let id, _): "rename " + id
    case .takeScreens(let id): "screens " + id
    case .noteOnScreen(_, _, let id, _, _, _): "spot " + id
    case .sendNotes(let id): "spots " + id
    case .schedule(let it): "schedule " + it.id
    case .runSchedule(let id): "run " + id
    case .deleteSchedule(let id): "delete schedule " + id
    case .newArtifact: "new artifact"
    case .renameArtifact(let id, _): "title " + id
    case .pin(let id, _): "pin " + id
    case .deleteArtifact(let id): "delete " + id
    case .restoreArtifact(let id): "restore " + id
    case .edit(let id, let element, _): "edit \(id) \(element)"
    case .hold(let id, let element, let on): "hold \(id) \(element) \(on)"
    case .tick(let id, let element, _): "tick \(id) \(element)"
    case .comment(_, _, let id, _, _): "comment " + id
    case .dropComment(_, let id): "drop " + id
    case .reply(_, let id, _): "reply " + id
    case .sendComments(let id, _): "send comments " + id
    case .restoreVersion(let id, _): "version " + id
    case .rings: "rings"
    case .startWith: "start with"
    case .models: "models"
    case .efforts: "efforts"
    case .keys: "keys"
    case .look: "look"
    case .zone: "zone"
    case .syncRepos: "sync"
    case .signIn(let agent): "sign in " + agent.rawValue
    case .signInSays(let agent, _): "says " + agent.rawValue
    case .endSignIn(let agent): "end sign in " + agent.rawValue
    case .connect: "connect"
    case .signInTo(let id): "connection in " + id
    case .removeLink(let id): "connection out " + id
    case .makeToken: "make token"
    case .stopToken(let id): "stop token " + id
    case .addDevice: "add device"
    case .signOutDevice(let id): "device out " + id
    case .removePasskey(let id): "passkey " + id
    case .changePasscode: "passcode"
    case .checkPasscode: "check"
    case .signOutHere: "out"
    case .signOutEverywhere: "out everywhere"
    case .ring(let it): "ring " + it.kind.rawValue + (it.about ?? "")
    case .hush: "hush"
    case .testRing: "test"
    }
  }

  /// The web app's passcode goes with it, typed for this alone.
  public var asksPasscode: Bool {
    switch self {
    case .makeToken, .stopToken, .addDevice, .signOutDevice, .removePasskey, .changePasscode,
      .checkPasscode, .signOutHere, .signOutEverywhere:
      true
    default: false
    }
  }

  /// What is another once it is done.
  var reads: [Topic] {
    switch self {
    case .wake, .sleep, .stay: [.power]
    case .stopKeeper, .keep, .stopRest: [.load]
    case .start, .answer, .stop, .resume, .rename: [.sessions]
    case .close: [.sessions, .history]
    case .here, .model, .zone, .checkPasscode, .hold, .testRing, .hush, .ring: []
    case .takeScreens(let id), .noteOnScreen(let id, _, _, _, _, _), .sendNotes(let id):
      [.screens(session: id)]
    case .schedule, .deleteSchedule: [.schedules]
    case .runSchedule: [.schedules, .sessions]
    case .newArtifact: [.artifacts]
    case .renameArtifact(let id, _), .pin(let id, _), .deleteArtifact(let id),
      .restoreArtifact(let id):
      [.artifacts, .artifact(id)]
    case .edit(let id, _, _), .tick(let id, _, _), .comment(let id, _, _, _, _),
      .dropComment(let id, _), .reply(let id, _, _), .sendComments(let id, _),
      .restoreVersion(let id, _):
      [.artifact(id)]
    case .rings, .startWith, .models, .efforts, .keys, .look, .changePasscode: [.settings]
    case .syncRepos: [.repos]
    case .signIn(let agent), .signInSays(let agent, _): [.signingIn(agent)]
    case .endSignIn: [.agents]
    case .connect, .signInTo, .removeLink: [.connections]
    case .makeToken, .stopToken: [.tokens]
    case .addDevice, .signOutDevice, .signOutEverywhere: [.devices]
    case .removePasskey: [.passkeys]
    case .signOutHere: []
    }
  }

  struct Request {
    var method: String
    var path: String
    var query: [String: String] = [:]
    var body: JSON?
  }

  func request(passcode: String?) -> Request {
    var it = bare
    if let passcode, asksPasscode {
      var body = it.body?.object ?? [:]
      body["proof"] = ["passcode": .text(passcode)]
      it.body = .object(body)
    }
    return it
  }

  private var bare: Request {
    let part = Address.part
    func to(
      _ method: String, _ path: String, _ body: [String: JSON]? = nil,
      _ query: [String: String] = [:]
    ) -> Request {
      Request(method: method, path: path, query: query, body: body.map(JSON.object))
    }
    func session(_ id: String, _ rest: String) -> String { "sessions/\(part(id))\(rest)" }
    func artifact(_ id: String, _ rest: String) -> String { "artifacts/\(part(id))\(rest)" }
    func setting(_ name: String, _ value: JSON) -> Request {
      to("PATCH", "settings", [name: value])
    }
    func byAgent(_ it: [Agent: String]) -> JSON {
      .object(
        Dictionary(uniqueKeysWithValues: Agent.bots.map { ($0.rawValue, .text(it[$0] ?? "")) }))
    }
    switch self {
    case .wake: return to("POST", "power/wake")
    case .sleep: return to("POST", "power/sleep")
    case .stay(let at):
      let named = at.map { ["sleeps": String(Int64(($0.timeIntervalSince1970 * 1000).rounded()))] }
      return to("POST", "power/stay", nil, named ?? [:])
    case .stopKeeper(let id): return to("POST", "awake/\(part(id))/stop")
    case .keep(let id): return to("POST", "awake/\(part(id))/keep")
    case .stopRest: return to("POST", "awake/stop-rest")

    case .start(let it): return to("POST", "sessions", it.json.object)
    case .answer(let id, let ask, let answers):
      return to(
        "POST", session(id, "/answer"),
        ["ask": .text(ask), "answers": .list(answers.map { .list($0.map(JSON.text)) })])
    case .stop(let id): return to("POST", session(id, "/stop"))
    case .here(let id): return to("POST", session(id, "/wait/here"))
    case .model(let id, let model, let effort):
      return to("POST", session(id, "/model"), ["model": .text(model), "effort": .text(effort)])
    case .resume(let id): return to("POST", session(id, "/resume"))
    case .close(let id): return to("DELETE", session(id, ""))
    case .rename(let id, let title): return to("PATCH", session(id, ""), ["title": .text(title)])
    case .takeScreens(let id): return to("POST", session(id, "/screens"))
    case .noteOnScreen(let id, let shot, let note, let x, let y, let text):
      return to(
        "POST", session(id, "/screens/\(part(shot))/comments"),
        ["id": .text(note), "x": .double(x), "y": .double(y), "text": .text(text)])
    case .sendNotes(let id): return to("POST", session(id, "/screens/send"))
    case .schedule(let it):
      return it.id.isEmpty
        ? to("POST", "schedules", it.json.object)
        : to("PUT", "schedules/" + part(it.id), it.json.object)
    case .runSchedule(let id): return to("POST", "schedules/\(part(id))/run")
    case .deleteSchedule(let id): return to("DELETE", "schedules/" + part(id))

    case .newArtifact(let title):
      return to("POST", "artifacts", title.map { ["title": .text($0)] } ?? [:])
    case .renameArtifact(let id, let title):
      return to("PATCH", artifact(id, ""), ["title": .text(title)])
    case .pin(let id, let on): return to("PATCH", artifact(id, ""), ["pinned": .bool(on)])
    case .deleteArtifact(let id): return to("DELETE", artifact(id, ""))
    case .restoreArtifact(let id): return to("POST", artifact(id, "/restore"))
    case .edit(let id, let element, let markdown):
      return to("PUT", artifact(id, "/blocks/" + part(element)), ["markdown": .text(markdown)])
    case .hold(let id, let element, let on):
      return to(on ? "POST" : "DELETE", artifact(id, "/blocks/\(part(element))/hold"))
    case .tick(let id, let element, let isDone):
      return to("PUT", artifact(id, "/blocks/" + part(element)), ["done": .bool(isDone)])
    case .comment(let id, let element, let comment, let words, let text):
      var body: [String: JSON] = [
        "id": .text(comment), "block": .text(element), "text": .text(text),
      ]
      if let words { body["words"] = .text(words) }
      return to("POST", artifact(id, "/comments"), body)
    case .dropComment(let id, let comment):
      return to("DELETE", artifact(id, "/comments/" + part(comment)))
    case .reply(let id, let comment, let text):
      return to("POST", artifact(id, "/comments/\(part(comment))/reply"), ["text": .text(text)])
    case .sendComments(let id, let target):
      return to("POST", artifact(id, "/comments/send"), ["to": .text(target)])
    case .restoreVersion(let id, let n): return to("POST", artifact(id, "/versions/\(n)/restore"))

    case .rings(let it):
      return setting(
        "notify",
        .object(
          Dictionary(
            uniqueKeysWithValues: RingKind.allCases.map {
              ($0.rawValue, .text((it[$0] ?? .now).rawValue))
            })))
    case .startWith(let agent): return setting("start", ["agent": .text(agent?.rawValue ?? "last")])
    case .models(let it): return setting("models", byAgent(it))
    case .efforts(let it): return setting("efforts", byAgent(it))
    case .keys(let it): return setting("keys", .list(it.map(JSON.text)))
    case .look(let it): return setting("look", .text(it.rawValue))
    case .zone(let it): return setting("zone", .text(it))
    case .syncRepos: return to("POST", "repos/sync")
    case .signIn(let agent): return to("POST", "agents/\(agent.rawValue)/in")
    case .signInSays(let agent, let text):
      return to("PUT", "agents/\(agent.rawValue)/in", ["text": .text(text)])
    case .endSignIn(let agent): return to("DELETE", "agents/\(agent.rawValue)/in")
    case .connect(let address): return to("POST", "connections", ["address": .text(address)])
    case .signInTo(let id): return to("POST", "connections/\(part(id))/in")
    case .removeLink(let id): return to("DELETE", "connections/" + part(id))

    case .makeToken(let name): return to("POST", "tokens", ["name": .text(name)])
    case .stopToken(let id): return to("DELETE", "tokens/" + part(id))
    case .addDevice: return to("POST", "devices")
    case .signOutDevice(let id): return to("DELETE", "devices/" + part(id))
    case .removePasskey(let id): return to("DELETE", "auth/passkeys/" + part(id))
    case .changePasscode(let new): return to("PUT", "auth/passcode", ["passcode": .text(new)])
    case .checkPasscode: return to("POST", "auth/passcode/check")
    case .signOutHere: return to("POST", "auth/out")
    case .signOutEverywhere: return to("POST", "auth/out/everywhere")

    case .ring(let it):
      var body: [String: JSON] = [
        "kind": .text(it.kind.rawValue), "endpoint": .text(it.endpoint),
      ]
      if let key = it.p256dh, let auth = it.auth {
        body["keys"] = ["p256dh": .text(key), "auth": .text(auth)]
      }
      if let wants = it.wants { body["wants"] = .list(wants.map { .text($0.rawValue) }) }
      if let about = it.about { body["about"] = .text(about) }
      return to("POST", "push/app", body)
    case .hush(let endpoint): return to("DELETE", "push/app", ["endpoint": .text(endpoint)])
    case .testRing: return to("POST", "push/test")
    }
  }
}

// A token, a passcode or a key may be in them: never printed whole.
extension Deed: CustomStringConvertible, CustomDebugStringConvertible, CustomReflectable {
  public var description: String { "Deed(\(key))" }
  public var debugDescription: String { description }
  public var customMirror: Mirror { Mirror(self, children: ["key": key]) }
}
extension Answer: CustomStringConvertible, CustomDebugStringConvertible, CustomReflectable {
  public var description: String { "Answer" }
  public var debugDescription: String { description }
  public var customMirror: Mirror { Mirror(self, children: []) }
}

extension Outcome {
  init(_ error: Trouble) {
    self = Outcome.of(error)
  }
  private static func of(_ error: Trouble) -> Outcome {
    switch error {
    case .noSignal: return .noSignal
    case .notAnswering: return .notAnswering
    case .signedOut: return .signedOut
    case .wait(let seconds, let no):
      if no.status == 429 { return .wait(until: Date() + seconds) }
      if no.code == "asleep" { return .asleep }
      return no.code.isEmpty ? .unsure : .refused(no.message)
    case .refused(let no):
      switch no.code {
      case "needs_proof": return .needsPasscode
      case "wrong_passcode": return .wrongPasscode
      case "no_passcode": return .noPasscode
      case "gone": return .gone
      case "line": return .unsure
      default: return no.status >= 500 && no.code != "refused" ? .unsure : .refused(no.message)
      }
    case .unanswered, .gate, .notUnderstood, .notKept: return .unsure
    }
  }
}
