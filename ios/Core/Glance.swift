import Foundation
import Wire

/// How things stand, small enough for the keychain that the app and its widgets share. Kept there by `DevRex`, and by
/// a widget that asked for itself; gone with the token.
public struct Glance: Codable, Equatable, Sendable {
  public static let key = "glance"
  /// Older than this it is gray, with its age.
  public static let old: TimeInterval = 30 * 60

  public struct One: Codable, Equatable, Identifiable, Sendable {
    public var id: String
    public var agent: Agent
    public var title: String
    public var place: String
    public var state: Session.State
    public var status: String
    public var started: Date
    /// What it asks, and the answers that one press gives.
    public var ask: String?
    public var question: String?
    public var answers: [String]
    /// The deed of such a press.
    public func answer(_ label: String) -> Deed? {
      ask.map { .answer(session: id, ask: $0, [[label]]) }
    }
  }
  /// By the phone's clock.
  public var at: Date
  public var power: Power.State
  /// Since when it is asleep or awake.
  public var since: Date?
  /// What needs the user.
  public var needs: [One]
  /// What is at work.
  public var running: [One]
  public var memoryUsed: Int64?
  public var memory: Int64?
  public func isOld(_ now: Date = Date()) -> Bool { now.timeIntervalSince(at) > Self.old }

  public init(_ sessions: [Session], _ power: Power?, _ load: Load?, at: Date = Date()) {
    func one(_ it: Session) -> One {
      let (title, status) = (String(it.title.prefix(120)), String(it.status.prefix(120)))
      let question = it.ask?.questions.first?.text
      return One(
        id: it.id, agent: it.agent, title: title, place: it.place, state: it.state, status: status,
        started: it.started, ask: it.ask?.id, question: question.map { String($0.prefix(300)) },
        answers: it.quickAnswers)
    }
    self.at = at
    self.power = power?.state ?? .unknown
    since = power?.since
    let asking =
      sessions.filter { $0.state == .asking }
      + sessions.filter {
        $0.needsYou && $0.state != .asking
      }
    needs = asking.prefix(5).map(one)
    running = sessions.filter { $0.state == .working }.prefix(5).map(one)
    memoryUsed = load?.used
    memory = load?.memory
  }

  /// Nothing of it that a person would call another.
  func looksLike(_ other: Glance) -> Bool {
    power == other.power && needs == other.needs && running == other.running
  }

  public static func kept(in vault: some Vault) -> Glance? {
    vault.data(for: key).flatMap { try? JSONDecoder().decode(Glance.self, from: $0) }
  }
  public func keep(in vault: some Vault) {
    if let data = try? JSONEncoder().encode(self) { vault.set(data, for: Self.key) }
  }

  private static func connection(_ account: Account, _ transport: any Transport) -> Connection {
    var limits = Connection.Limits()
    limits.read = .seconds(8)
    limits.act = .seconds(15)
    return Connection(
      address: account.address, token: account.token, transport: transport, limits: limits)
  }

  /// For a widget whose time has come: how it stands now, or what is kept where no answer comes. It wakes nothing, and
  /// never forgets the server: that is the app's to do.
  public static func read(in vault: some Vault, transport: any Transport = Network()) async
    -> Glance?
  {
    let before = kept(in: vault)
    guard let account = Account.kept(in: vault) else { return nil }
    let one = connection(account, transport)
    guard let (power, _) = try? await one.read("power", etag: nil),
      let now = JSON(parsing: power).flatMap(Power.init)
    else { return before }
    let list = try? await one.read("sessions", etag: nil)
    let load = now.state == .awake ? try? await one.read("load", etag: nil) : nil
    let sessions = list.flatMap { JSON(parsing: $0.body)?.list?.compactMap(Session.init) }
    var new = Glance(
      sessions ?? [], now, load.flatMap { JSON(parsing: $0.body) }.flatMap(Load.init))
    if sessions == nil, let before { (new.needs, new.running) = (before.needs, before.running) }
    if load == nil { (new.memoryUsed, new.memory) = (before?.memoryUsed, before?.memory) }
    // (the app may have been told meanwhile that its token is stopped)
    guard Account.kept(in: vault) == account else { return nil }
    new.keep(in: vault)
    return new
  }

  /// For a button of a widget, of Control Center, a Live Activity or a notification, without the app: does it once.
  /// What goes with the passcode is not for here.
  public static func press(
    _ deed: Deed, in vault: some Vault, transport: any Transport = Network()
  ) async -> Outcome {
    guard let account = Account.kept(in: vault) else { return .signedOut }
    if deed.asksPasscode { return .needsPasscode }
    let to = deed.request(passcode: nil)
    do throws(Trouble) {
      let body = try await connection(account, transport).act(
        to.method, to.path, to.query, body: to.body?.data)
      guard let it = JSON(parsing: body), it.object != nil else { return .unsure }
      return .done(Answer(it))
    } catch {
      return Outcome(error)
    }
  }
}
