import Foundation
import Observation
import Synchronization
import Wire

#if canImport(FoundationNetworking)
  import FoundationNetworking
#endif

/// The app's side of one server: how it stands, kept current over one line, and everything that can be asked of it.
/// Each part is its own property and changes only when it differs, so that a page is drawn again for its own part alone.
///
/// Nothing here wakes devbox but `press(.wake)`, which is for a finger alone.
@MainActor @Observable
public final class DevRex {
  /// What the whole app shows.
  public enum Stage: Equatable, Sendable {
    /// No server yet, or none any more.
    case connect
    /// Nothing is kept, and the first answer is on its way.
    case reading
    /// Nothing is kept, and there is no signal or no answer: `reach` says which.
    case nothing
    case open
  }
  /// What is worth a word out of the Dynamic Island.
  public enum News: Equatable, Sendable {
    case asks(Session)
    /// It failed, or its agent's program ended.
    case stopped(Session)
    case finished(Session)
    case awake
    case asleep
    case noSignal
    case notAnswering
    case back
    /// The token was stopped: everything that was kept is gone, and `stage` is `connect`.
    case closedTheDoor
    case newer(version: String)
  }
  /// How long things take; shorter in a test.
  public struct Pace: Sendable {
    public var old = Duration.seconds(4)
    public var nothing = Duration.seconds(10)
    public var write = Duration.seconds(5)
    /// How often what devbox uses is asked for while somebody looks at it.
    public var load = Duration.seconds(2)
    public var live = Live.Rules(lookWithout: .seconds(30))
    public var line = Line.Rules()
    public var limits = Connection.Limits()
    public init() {
      limits.read = .seconds(20)
      limits.act = .seconds(60)
    }
  }

  // MARK: What there is. Nil: never read.

  public private(set) var stage = Stage.connect
  /// The server's address, for Settings and Safari.
  public private(set) var address: Address?
  public private(set) var about: About?
  /// What is shown is not how it is now: everything in gray, and no button of the server's can be pressed.
  public private(set) var isOld = false
  public private(set) var oldSince: Date?
  public private(set) var reach = Reach.State.unknown

  public private(set) var power: Power?
  public private(set) var log: [PowerNote]?
  public private(set) var load: Load?
  public private(set) var sessions: [Session]?
  public private(set) var history: [Ended]?
  public private(set) var artifacts: Artifacts?
  public private(set) var schedules: [Schedule]?
  public private(set) var settings: ServerSettings?
  public private(set) var agents: [AgentInfo]?
  public private(set) var connections: [Link]?
  public private(set) var devices: [Device]?
  public private(set) var passkeys: [Passkey]?
  public private(set) var tokens: [Token]?
  public private(set) var repos: Repos?

  private var wholes: [Topic: Artifact] = [:]
  private var changed: [String: Changes] = [:]
  private var shots: [String: Shots] = [:]
  private var closings: [String: Closing] = [:]
  private var helped: [Topic: [Item]] = [:]
  private var branched: [String: [String]] = [:]
  private var signing: [Agent: SigningIn] = [:]
  private var missing: [Topic: Missing] = [:]
  private var ages: [Topic: Date] = [:]
  /// Artifacts that something wrote in, and when last: *changing now* for 5 seconds.
  public private(set) var stirred: [String: Date] = [:]

  public func session(_ id: String) -> Session? { sessions?.first { $0.id == id } }
  /// By its id. A link names one by its title: `artifactID(named:)`.
  public func artifact(_ id: String) -> Artifact? { wholes[.artifact(id)] }
  public func version(_ n: Int, of id: String) -> Artifact? { wholes[.version(artifact: id, n)] }
  public func artifactID(named title: String) -> String? {
    artifacts?.list.first { $0.title == title }?.id
      ?? artifacts?.list.first { $0.title.caseInsensitiveCompare(title) == .orderedSame }?.id
  }
  public func changes(_ session: String) -> Changes? { changed[session] }
  public func screens(_ session: String) -> Shots? { shots[session] }
  public func closing(_ session: String) -> Closing? { closings[session] }
  public func helper(_ id: String, of session: String) -> [Item]? {
    helped[.helper(session: session, id)]
  }
  public func branches(_ repo: String) -> [String]? { branched[repo] }
  public func signingIn(_ agent: Agent) -> SigningIn? { signing[agent] }
  /// Why there is nothing, or nothing new. What was read before is shown all the same.
  public func missing(_ topic: Topic) -> Missing? { missing[topic] }
  /// From when it is, where it is not from now: devbox sleeps and its last list is shown.
  public func asOf(_ topic: Topic) -> Date? { ages[topic] }
  /// It is as the server says now, and not as it was kept or when devbox went to sleep.
  public func isCurrent(_ topic: Topic) -> Bool { !isOld && current.contains(topic) }
  /// What needs the user, the one that has waited longest first; one that stopped comes last.
  public var needs: [Session] {
    (sessions ?? []).filter(\.needsYou).sorted {
      let (a, b) = ($0.state == .asking, $1.state == .asking)
      return a != b ? a : ($0.ask?.at ?? $0.started) < ($1.ask?.at ?? $1.started)
    }
  }
  /// This app's own token on the server.
  public var ownToken: Token? { tokens?.first(where: \.isThis) }

  @ObservationIgnored public var onNews: (@MainActor (News) -> Void)?
  /// The widgets are to be drawn again.
  @ObservationIgnored public var onGlance: (@MainActor () -> Void)?
  /// The token is gone: the app forgets whatever else it kept of this server.
  @ObservationIgnored public var onForget: (@MainActor () -> Void)?

  /// What is being written and was not sent.
  public let drafts: Drafts

  // MARK: Inside

  @ObservationIgnored let transport: Ages
  @ObservationIgnored let sockets: any Sockets
  @ObservationIgnored let vault: any Vault
  @ObservationIgnored let pace: Pace
  @ObservationIgnored let last: LastState
  @ObservationIgnored private let presses = Presses()
  @ObservationIgnored private(set) var connection: Connection?
  @ObservationIgnored private var live: Live?
  @ObservationIgnored private var listening: Task<Void, Never>?
  @ObservationIgnored private var opening: Task<Void, Never>?
  @ObservationIgnored private var reached = Reach()
  @ObservationIgnored private var hasSignal = true
  @ObservationIgnored private var inFront = true
  private var mine: Set<String> = []

  /// Another number once the server is another, or none: whatever was asked before is nobody's.
  @ObservationIgnored private(set) var life = 0
  @ObservationIgnored private var hasLine = false
  @ObservationIgnored private var line: String?
  @ObservationIgnored private var page = ""
  @ObservationIgnored private var hasAnswered = false
  @ObservationIgnored private var heardAt: Date?
  @ObservationIgnored private var followed: [Topic: Int] = [:]
  /// Those that are being read now; true where it changed meanwhile.
  @ObservationIgnored private var reading: [Topic: Bool] = [:]
  /// What was pressed and is shown already, and the server was not heard of yet: what it says of it now is older.
  @ObservationIgnored private var held: [Topic: Int] = [:]
  @ObservationIgnored private var tags: [Topic: String] = [:]
  @ObservationIgnored private var chats: [String: ChatLine] = [:]
  @ObservationIgnored private var lines: [String: Line] = [:]
  @ObservationIgnored private var glanced: Glance?
  @ObservationIgnored private var toldZone: String?
  /// What the server itself said since the app came to the front, and not what was kept.
  private var current: Set<Topic> = []
  @ObservationIgnored private var left: ContinuousClock.Instant?
  @ObservationIgnored private let folder: URL
  /// What was kept of the server before is on its way out.
  @ObservationIgnored private var wiping: Task<Bool, Never>?
  /// For a test: whether nothing is left in the folder.
  @ObservationIgnored var isWiped: (URL) -> Bool = { folder in
    (try? FileManager.default.contentsOfDirectory(atPath: folder.path))?.isEmpty ?? true
  }

  /// `folder` is the app's own and in no backup; `vault` is what the app and its widgets share.
  public init(
    transport: any Transport = Network(), sockets: any Sockets = NetworkSockets(), vault: any Vault,
    folder: URL, pace: Pace = Pace()
  ) {
    self.transport = Ages(transport)
    self.sockets = sockets
    self.vault = vault
    self.pace = pace
    self.folder = folder
    last = LastState(in: folder, every: pace.write)
    drafts = Drafts(in: folder)
  }

  // MARK: Begin and end

  /// At the start of the app: with the server that is kept, and how it was when it was last seen.
  public func start() async {
    guard connection == nil, let account = Account.kept(in: vault) else { return }
    let mine = life
    // what lies here may be another server's: a phone that was set up anew, or a wipe that failed
    let isOurs = owner == account.address.origin.absoluteString
    if !isOurs { _ = await wipe() }
    guard life == mine, connection == nil else { return }
    await begin(account, readsKept: isOurs)
  }

  /// A server that `Door` let the app in to. False when the phone could not keep it, or could not throw away what it
  /// had of another one: then nothing is connected, and nothing was sent.
  public func enter(_ account: Account, _ about: About) async -> Bool {
    leave()
    let mine = life
    guard await wipe(), life == mine, account.keep(in: vault) else { return false }
    self.about = about
    await begin(account, readsKept: false)
    return true
  }

  /// Whose things are in the folder.
  private var whose: URL { folder.appendingPathComponent("server") }
  private var owner: String? {
    (try? Data(contentsOf: whose)).map { String(decoding: $0, as: UTF8.self) }
  }
  private func own(_ address: Address) {
    Drafts.write(Data(address.origin.absoluteString.utf8), to: whose)
  }
  /// True once nothing of any server is left.
  private func wipe() async -> Bool { await beginWipe().value }
  /// (Begun at once: one that began later would take what the next server left.)
  @discardableResult
  private func beginWipe() -> Task<Bool, Never> {
    let before = wiping
    let task = Task { [last, folder, isWiped] in
      _ = await before?.value
      await last.forgetAll()
      return isWiped(folder)
    }
    wiping = task
    return task
  }

  private func begin(_ account: Account, readsKept: Bool) async {
    life += 1
    let mine = life
    let one = Connection(
      address: account.address, token: account.token, transport: transport, limits: pace.limits)
    connection = one
    address = account.address
    stage = .reading
    hasAnswered = false
    reached = Reach()
    own(account.address)
    drafts.open()
    if about == nil, readsKept, let kept = await last.last("instance") {
      about = JSON(parsing: kept.body).flatMap(About.init)
    }
    for topic in Topic.always { await showKept(topic) }
    guard life == mine else { return }
    if sessions != nil { stage = .open }
    opening = Task { [weak self, pace] in
      try? await Task.sleep(for: pace.old)
      guard !Task.isCancelled else { return }
      self?.takesLong()
      try? await Task.sleep(for: pace.nothing - pace.old)
      guard !Task.isCancelled else { return }
      self?.hasNothing()
    }
    listen(one)
    if !hasSignal { heard(reached.signal(false, now: Date())) }
    Task { await readAbout() }
  }
  private func takesLong() { if !hasAnswered, stage == .open { grows(old: true) } }
  private func hasNothing() {
    guard !hasAnswered, stage == .reading else { return }
    stage = .nothing
    if reach == .unknown { reach = .notAnswering }
  }

  /// *Disconnect*, and what a stopped token does: nothing of this server stays on the phone. False where the keychain
  /// would not let the token go: it is there still, and the next start would use it.
  @discardableResult
  public func forget() -> Bool {
    let isGone = Account.forget(in: vault)
    leave()
    beginWipe()
    onForget?()
    return isGone
  }

  /// Nothing is read, sent or typed any more, and nothing is shown.
  private func leave() {
    life += 1
    let old = live
    live = nil
    listening?.cancel()
    opening?.cancel()
    Task { await old?.stop() }
    connection = nil
    address = nil
    about = nil
    stage = .connect
    clear()
    drafts.close()
  }

  private func clear() {
    for it in chats.values { it.end() }
    for it in lines.values { it.close() }
    (chats, lines) = ([:], [:])
    (power, log, load, sessions, history) = (nil, nil, nil, nil, nil)
    (artifacts, schedules, settings, agents) = (nil, nil, nil, nil)
    (connections, devices, passkeys, tokens, repos) = (nil, nil, nil, nil, nil)
    (wholes, changed, shots, closings) = ([:], [:], [:], [:])
    (helped, branched, signing, missing, ages, stirred) = ([:], [:], [:], [:], [:], [:])
    (tags, held, reading) = ([:], [:], [:])
    isOld = false
    oldSince = nil
    reach = .unknown
    hasLine = false
    line = nil
    heardAt = nil
    glanced = nil
    toldZone = nil
    current = []
    vault.set(nil, for: Glance.key)
  }

  // MARK: What iOS says

  /// The app is in front, or is not any more. Out of sight the line is let go after 30 seconds.
  public func sight(_ inFront: Bool) {
    self.inFront = inFront
    if !inFront {
      left = left ?? .now
    } else if let since = left {
      left = nil
      // (iOS may have stopped the app meanwhile: nothing was heard for all that time)
      if .now - since > pace.live.outOfSight { current = [] }
    }
    tellPage()
    for it in chats.values { it.seen(inFront) }
    for it in lines.values { it.seen(inFront) }
    if !inFront { drafts.write() }
    Task { [live, last] in
      await live?.sight(inFront)
      if !inFront, connection != nil { await last.write() }
    }
  }
  /// The phone has signal, or has none (`Signal` says it).
  public func signal(_ has: Bool) {
    hasSignal = has
    guard connection != nil else { return }
    heard(reached.signal(has, now: Date()))
    if has { tryNow() }
  }
  /// *Try now*, and *Try again* on a page that did not arrive.
  public func tryNow() {
    Task { [live] in await live?.now() }
    for it in chats.values { it.again() }
    for it in lines.values where it.state != .open { it.again() }
    for topic in Array(missing.keys) where missing[topic] != .gone { readSoon(topic) }
  }
  /// What is open on the phone: `/`, `/sessions/<id>`. No notification comes about that.
  public func shows(page: String) {
    guard self.page != page else { return }
    self.page = page
    tellPage()
  }
  private func tellPage() {
    guard let connection, let line else { return }
    let body = JSON.object(["look": .text(inFront ? page : "")]).data
    Task { _ = try? await connection.act("PUT", "live/" + Address.part(line), body: body) }
  }

  // MARK: The line

  private func listen(_ one: Connection) {
    let new = Live(one, rules: pace.live) { id in id.map { ["after": $0] } ?? [:] }
    live = new
    let mine = life
    listening = Task { [weak self] in
      for await word in await new.words() {
        guard let self, self.life == mine else { return }
        self.hears(word)
      }
    }
  }

  private func hears(_ word: Live.Word) {
    switch word {
    case .ready(let data):
      let it = JSON(parsing: data) ?? .null
      hasLine = true
      line = it.text("line")
      heard(reached.heard(word, now: Date()))
      hears(answer: Date())
      tellPage()
      // (what it was told before it broke off comes as changes, but for what is too long ago)
      if it["again"]?.bool != false || !hasAnswered {
        readAll()
      } else {
        readSoon(.power)
        readSoon(.sessions)
      }
      if hasAnswered { Task { await readAbout() } }
    case .change(let data): if let it = JSON(parsing: data) { changes(it) }
    case .look:
      if hasLine, heardAt.map({ Date().timeIntervalSince($0) < 1 }) == true { return }
      readSoon(.power)
      readSoon(.sessions)
    case .lost:
      hasLine = false
      line = nil
      heard(reached.heard(word, now: Date()))
    case .signedOut: heard(reached.heard(word, now: Date()))
    case .resting:
      hasLine = false
      line = nil
      current = []
    case .connecting, .other: break
    }
  }

  private func changes(_ it: JSON) {
    hears(answer: Date())
    let value = it["v"] ?? .null
    var names = it.strings("names")
    switch it.text("k") {
    case "power":
      if let new = Power(value) {
        names.removeAll { $0 == "power" }
        // (a read that is on its way is older)
        if reading[.power] != nil { reading[.power] = true }
        show(new)
        current.insert(.power)
        let mine = life
        Task { if life == mine { await last.keep(value.data, for: Topic.power.path) } }
      }
    case "box":
      // devbox is there again: whatever it says may have changed while nobody listened
      if value.flag("up") { readAll() }
      return
    case "session":
      guard let id = value.text("id") else { break }
      if value.flag("gone") {
        show(sessions: (sessions ?? []).filter { $0.id != id })
      } else if let new = Session(value), sessions != nil {
        var all = sessions ?? []
        if let i = all.firstIndex(where: { $0.id == id }) {
          all[i] = new
        } else {
          all.insert(new, at: 0)
        }
        show(sessions: all)
      }
      if reading[.sessions] != nil {
        reading[.sessions] = true
        names.removeAll { $0 == "sessions" }
      } else if sessions != nil, hasAnswered {
        names.removeAll { $0 == "sessions" }
      }
    case "artifact": if let id = value.text("id"), id != "~" { stir(id) }
    default: break
    }
    for topic in Set(Topic.always).union(followed.keys)
    where names.contains(where: topic.isUnder) { readSoon(topic) }
  }

  private func stir(_ id: String) {
    let now = Date()
    stirred[id] = now
    Task {
      try? await Task.sleep(for: .seconds(5))
      if stirred[id] == now { stirred[id] = nil }
    }
  }

  private func heard(_ news: Reach.News?) {
    if reached.state != .unknown || stage != .nothing { set(\.reach, reached.state) }
    switch news {
    case .noSignal:
      if stage == .reading { stage = .nothing }
      grows(old: true)
      onNews?(.noSignal)
    case .notAnswering:
      grows(old: true)
      onNews?(.notAnswering)
    case .back: onNews?(.back)
    case .signedOut: closed()
    case nil: break
    }
  }
  /// The server was heard of: what is shown is how it is.
  private func hears(answer at: Date) {
    heardAt = at
    // (a word that was on its way still when the signal went)
    if reached.state != .noSignal { grows(old: false) }
  }

  func closed() {
    guard connection != nil else { return }
    forget()
    onNews?(.closedTheDoor)
  }

  private func grows(old: Bool) {
    if old, isOld { return }
    set(\.oldSince, old ? heardAt ?? ages[.sessions] : nil)
    set(\.isOld, old)
  }

  private func set<Value: Equatable>(_ key: ReferenceWritableKeyPath<DevRex, Value>, _ new: Value) {
    if self[keyPath: key] != new { self[keyPath: key] = new }
  }

  // MARK: Reading

  /// Keeps it current while it is shown; ends with the task it is in. What was read before is there at once.
  ///
  ///     .task(id: session) { await devrex.look(.changes(session: session)) }
  public func look(_ topics: Topic...) async {
    for topic in topics { followed[topic, default: 0] += 1 }
    defer {
      for topic in topics {
        followed[topic, default: 1] -= 1
        if followed[topic] == 0 { followed[topic] = nil }
      }
    }
    for topic in topics {
      await showKept(topic)
      readSoon(topic)
    }
    let isLoad = topics.contains(.load)
    while !Task.isCancelled {
      try? await Task.sleep(for: isLoad ? pace.load : .seconds(3600))
      // what devbox uses changes all the time, and nobody is told of it
      if !Task.isCancelled, isLoad, inFront, power?.state == .awake { readSoon(.load) }
    }
  }
  /// Reads it once now, and comes back when it is there or is not to be had.
  public func read(_ topic: Topic) async { await fetch(topic) }

  private func readAll() {
    for topic in Topic.always { readSoon(topic) }
    for topic in followed.keys where !Topic.always.contains(topic) { readSoon(topic) }
  }
  private func readSoon(_ topic: Topic) { Task { await fetch(topic) } }

  private func showKept(_ topic: Topic) async {
    guard connection != nil, topic.isKept, !has(topic) else { return }
    let mine = life
    guard let kept = await last.last(topic.path), let it = await Self.understood(topic, kept.body),
      life == mine, !has(topic)
    else { return }
    it.show(self)
    ages[topic] = kept.at
    heardAt = max(heardAt ?? kept.at, kept.at)
  }

  /// One at a time; what changed while it was read is read after it.
  private func fetch(_ topic: Topic) async {
    guard reading[topic] == nil else {
      reading[topic] = true
      // whoever waits for it waits for the one that has the change
      while reading[topic] != nil, !Task.isCancelled {
        try? await Task.sleep(for: .milliseconds(20))
      }
      return
    }
    let mine = life
    repeat {
      reading[topic] = false
      guard let connection, life == mine else { return }
      do throws(Trouble) {
        let tag = has(topic) ? tags[topic] : nil
        let answer = try await connection.read(topic.path, etag: tag)
        guard life == mine else { return }
        let age = transport.age(of: topic.path)
        if let answer {
          guard let it = await Self.understood(topic, answer.body) else { throw .notUnderstood }
          guard life == mine else { return }
          // (something newer is shown already)
          if reading[topic] == true || held[topic] != nil { continue }
          it.show(self)
          tags[topic] = answer.etag
          if topic.isKept { await last.keep(answer.body, for: topic.path, at: age ?? Date()) }
        }
        guard life == mine else { return }
        if missing[topic] != nil { missing[topic] = nil }
        if ages[topic] != age { ages[topic] = age }
        if age == nil { current.insert(topic) } else { current.remove(topic) }
        answered()
      } catch {
        guard life == mine else { return }
        misses(topic, error)
      }
    } while reading[topic] == true && held[topic] == nil
    reading[topic] = nil
  }

  private func answered() {
    if !hasLine, reached.state != .noSignal { hears(answer: Date()) } else { heardAt = Date() }
    guard !hasAnswered || stage != .open, power != nil else { return }
    hasAnswered = true
    opening?.cancel()
    stage = .open
  }

  private func misses(_ topic: Topic, _ error: Trouble) {
    let why: Missing
    switch error {
    case .signedOut: return closed()
    case .noSignal: why = .noSignal
    case .refused(let no) where no.status == 404: why = .gone
    case .wait(_, let no), .refused(let no):
      why = no.code == "asleep" ? .asleep : .failed(no.message.isEmpty ? nil : no.message)
    default: why = .failed(nil)
    }
    if why == .gone { drop(topic) }
    if missing[topic] != why { missing[topic] = why }
  }

  private func has(_ topic: Topic) -> Bool {
    switch topic {
    case .power: power != nil
    case .log: log != nil
    case .load: load != nil
    case .sessions: sessions != nil
    case .history: history != nil
    case .artifacts: artifacts != nil
    case .schedules: schedules != nil
    case .settings: settings != nil
    case .agents: agents != nil
    case .connections: connections != nil
    case .devices: devices != nil
    case .passkeys: passkeys != nil
    case .tokens: tokens != nil
    case .repos: repos != nil
    case .artifact, .version: wholes[topic] != nil
    case .changes(let id): changed[id] != nil
    case .screens(let id): shots[id] != nil
    case .closing(let id): closings[id] != nil
    case .helper: helped[topic] != nil
    case .branches(let repo): branched[repo] != nil
    case .signingIn(let agent): signing[agent] != nil
    }
  }
  private func drop(_ topic: Topic) {
    switch topic {
    case .artifact, .version: wholes[topic] = nil
    case .changes(let id): changed[id] = nil
    case .screens(let id): shots[id] = nil
    case .closing(let id): closings[id] = nil
    case .signingIn(let agent): signing[agent] = nil
    default: break
    }
  }

  /// What was read, and where it goes.
  private struct Came: Sendable { let show: @MainActor @Sendable (DevRex) -> Void }

  @concurrent private static func understood(_ topic: Topic, _ body: Data) async -> Came? {
    guard let it = JSON(parsing: body) else { return nil }
    func list<Row: Sendable>(_ make: (JSON) -> Row?) -> [Row]? { it.list?.compactMap(make) }
    switch topic {
    case .power: return Power(it).map { v in Came { $0.show(v) } }
    case .log: return list(PowerNote.init).map { v in Came { $0.set(\.log, v) } }
    case .load: return Load(it).map { v in Came { $0.set(\.load, v) } }
    case .sessions: return list(Session.init).map { v in Came { $0.show(sessions: v) } }
    case .history: return list(Ended.init).map { v in Came { $0.set(\.history, v) } }
    case .artifacts: return Artifacts(it).map { v in Came { $0.set(\.artifacts, v) } }
    case .schedules: return list(Schedule.init).map { v in Came { $0.set(\.schedules, v) } }
    case .settings: return ServerSettings(it).map { v in Came { $0.show(v) } }
    case .agents: return list(AgentInfo.init).map { v in Came { $0.set(\.agents, v) } }
    case .connections: return list(Link.init).map { v in Came { $0.set(\.connections, v) } }
    case .devices: return list(Device.init).map { v in Came { $0.set(\.devices, v) } }
    case .passkeys: return list(Passkey.init).map { v in Came { $0.set(\.passkeys, v) } }
    case .tokens: return list(Token.init).map { v in Came { $0.set(\.tokens, v) } }
    case .repos: return Repos(it).map { v in Came { $0.set(\.repos, v) } }
    case .artifact, .version:
      return Artifact(it).map { v in Came { if $0.wholes[topic] != v { $0.wholes[topic] = v } } }
    case .changes(let id):
      return Changes(it).map { v in Came { if $0.changed[id] != v { $0.changed[id] = v } } }
    case .screens(let id):
      return Shots(it).map { v in Came { if $0.shots[id] != v { $0.shots[id] = v } } }
    case .closing(let id): return Closing(it).map { v in Came { $0.closings[id] = v } }
    case .helper:
      return list(Item.init).map { v in Came { if $0.helped[topic] != v { $0.helped[topic] = v } } }
    case .branches(let repo): return Came { $0.branched[repo] = it.list?.compactMap(\.text) ?? [] }
    case .signingIn(let agent):
      return SigningIn(it).map { v in Came { if $0.signing[agent] != v { $0.signing[agent] = v } } }
    }
  }

  private func show(_ new: ServerSettings) {
    set(\.settings, new)
    // an agent's schedules are in the user's own time zone: the server hears which that is, once
    let zone = TimeZone.current.identifier
    guard hasLine, new.zone != zone, toldZone != zone else { return }
    toldZone = zone
    Task { await press(.zone(zone)) }
  }
  private func show(_ new: Power) {
    let old = power
    guard old != new else { return }
    power = new
    if hasAnswered, let old, old.state != new.state {
      // (what was kept from yesterday and is another today is no news)
      let isNews = current.contains(.power)
      if new.state == .awake {
        if isNews { onNews?(.awake) }
        readAll()
        for it in chats.values { it.again() }
        for it in lines.values where it.state != .open { it.again() }
      }
      if isNews, new.state == .asleep { onNews?(.asleep) }
      readSoon(.log)
    }
    glance()
  }
  private func show(sessions new: [Session]) {
    let old = sessions
    guard old != new else { return }
    sessions = new
    if current.contains(.sessions), let old, let onNews {
      let before = Dictionary(old.map { ($0.id, $0) }, uniquingKeysWith: { $1 })
      for it in new {
        guard let was = before[it.id] else {
          if it.state == .asking { onNews(.asks(it)) }
          continue
        }
        switch it.state {
        case .asking where was.ask?.id != it.ask?.id || was.state != .asking: onNews(.asks(it))
        case .failed where was.state != .failed, .ended where was.state != .ended:
          onNews(.stopped(it))
        case .idle where was.state == .working && it.agent != .terminal: onNews(.finished(it))
        default: break
        }
      }
    }
    glance()
  }
  private func glance() {
    let new = Glance(sessions ?? [], power, load)
    guard glanced.map({ !new.looksLike($0) }) ?? true else { return }
    glanced = new
    new.keep(in: vault)
    onGlance?()
  }

  private func readAbout() async {
    guard let address else { return }
    let mine = life
    let bare = Connection(address: address, token: nil, transport: transport, limits: pace.limits)
    guard let (body, _) = try? await bare.read("instance", etag: nil), life == mine,
      let new = JSON(parsing: body).flatMap(About.init)
    else { return }
    let was = about?.version
    set(\.about, new)
    await last.keep(body, for: "instance")
    if let was, was != new.version { onNews?(.newer(version: new.version)) }
  }

  // MARK: Buttons

  /// It is at work: it takes no second press.
  public func isAtWork(_ deed: Deed) -> Bool { mine.contains(deed.key) }
  /// The same from 120 ms on, and for 400 ms at least: his eyes where its words were.
  public func showsWork(_ deed: Deed) -> Bool { presses.shows(deed.key) }
  /// The server can be asked for something now.
  public var canAsk: Bool { stage == .open && !isOld && reach != .noSignal }

  /// Does it once. What is shown at once (a switch, a tick, a pin) goes back by itself where it was not done. The
  /// passcode is in this one request and nowhere else. `accepted` runs when the server took it.
  @discardableResult
  public func press(
    _ deed: Deed, passcode: String? = nil, accepted: @escaping @MainActor () -> Void = {}
  ) async -> Outcome {
    guard connection != nil else { return .signedOut }
    if reach == .noSignal { return .noSignal }
    if deed.asksPasscode {
      if about?.takesPasscode == false { return .older }
      if passcode == nil { return .needsPasscode }
    }
    guard mine.insert(deed.key).inserted else { return .busy }
    // (the sign of the press before it stays for its 400 ms, and that one is over)
    let life = life
    while presses.isBusy(deed.key) { try? await Task.sleep(for: .milliseconds(20)) }
    return await withCheckedContinuation { ends in
      presses.press(deed.key) {
        let outcome = await self.does(deed, passcode, life, accepted)
        self.mine.remove(deed.key)
        ends.resume(returning: outcome)
      }
    }
  }

  private func does(
    _ deed: Deed, _ passcode: String?, _ mine: Int, _ accepted: @MainActor () -> Void
  ) async -> Outcome {
    // (what was pressed for one server never reaches another)
    guard let connection, life == mine else { return .signedOut }
    let topics = deed.reads
    let back = shows(deed)
    if back != nil { for topic in topics { held[topic, default: 0] += 1 } }
    let letGo = {
      guard back != nil else { return }
      for topic in topics {
        self.held[topic, default: 1] -= 1
        if self.held[topic] == 0 { self.held[topic] = nil }
      }
    }
    let to = deed.request(passcode: passcode)
    do throws(Trouble) {
      let it = JSON(
        parsing: try await connection.act(to.method, to.path, to.query, body: to.body?.data))
      // (whatever answers so is not the server, and nobody knows whether it was done)
      if it?.object == nil { throw .notUnderstood }
      guard life == mine else { return .signedOut }
      letGo()
      accepted()
      let answer = Answer(it ?? .null)
      done(deed, answer)
      if deed == .signOutHere {
        forget()
        return .done(answer)
      }
      await readAgain(topics)
      return .done(answer)
    } catch {
      guard life == mine else { return .signedOut }
      letGo()
      back?()
      let outcome = Outcome(error)
      if outcome == .signedOut { closed() } else if outcome != .noSignal { await readAgain(topics) }
      return outcome
    }
  }
  /// Done is what the page shows: what it lists is read before anybody is told, for two seconds at most.
  private func readAgain(_ topics: [Topic]) async {
    guard !topics.isEmpty else { return }
    let all = Task {
      for topic in topics where topics.count == 1 || self.has(topic) || self.followed[topic] != nil
      {
        await self.fetch(topic)
      }
    }
    _ = try? await first(within: .seconds(2)) { await all.value }
  }

  /// A message, by the id the phone gave it: with that the server never takes it twice.
  func says(_ text: String, _ id: String, _ images: [String], _ planFirst: Bool, to session: String)
    async -> Outcome
  {
    guard let connection else { return .signedOut }
    if reach == .noSignal { return .noSignal }
    var body: [String: JSON] = ["id": .text(id), "text": .text(text)]
    if !images.isEmpty { body["images"] = .list(images.map(JSON.text)) }
    if planFirst { body["plan"] = true }
    let mine = life
    do throws(Trouble) {
      try await connection.act(
        "POST", "sessions/\(Address.part(session))/messages", body: JSON.object(body).data)
      return .done(Answer())
    } catch {
      let outcome = Outcome(error)
      if outcome == .signedOut, life == mine { closed() }
      return outcome
    }
  }

  // MARK: What is shown before the server said so

  /// Shows it, and gives what puts it back. Nil where the button waits instead.
  private func shows(_ deed: Deed) -> (() -> Void)? {
    switch deed {
    case .pin(let id, let isPinned):
      return swap(\.artifacts) { all in
        if let i = all.list.firstIndex(where: { $0.id == id }) { all.list[i].isPinned = isPinned }
      }
    case .tick(let id, let element, let isDone):
      let topic = Topic.artifact(id)
      guard let old = wholes[topic],
        let i = old.elements.firstIndex(where: { $0.id == element }),
        case .task(let words, _) = old.elements[i].what
      else { return nil }
      wholes[topic]?.elements[i].what = .task(words, isDone: isDone)
      let new = wholes[topic]
      return { if self.wholes[topic] == new { self.wholes[topic] = old } }
    case .schedule(let it) where !it.id.isEmpty:
      return swap(\.schedules) { all in
        if let i = all.firstIndex(where: { $0.id == it.id }) { all[i] = it }
      }
    case .rings(let it): return swap(\.settings) { $0.rings = it }
    case .startWith(let it): return swap(\.settings) { $0.start = it }
    case .models(let it): return swap(\.settings) { $0.models = it }
    case .efforts(let it): return swap(\.settings) { $0.efforts = it }
    case .keys(let it): return swap(\.settings) { $0.keys = it }
    case .look(let it): return swap(\.settings) { $0.look = it }
    default: return nil
    }
  }
  private func swap<Value: Equatable>(
    _ key: ReferenceWritableKeyPath<DevRex, Value?>, _ change: (inout Value) -> Void
  ) -> (() -> Void)? {
    guard let old = self[keyPath: key] else { return nil }
    var new = old
    change(&new)
    self[keyPath: key] = new
    return { if self[keyPath: key] == new { self[keyPath: key] = old } }
  }
  /// The server took it, and says what follows in a moment: until then the page has it already.
  private func done(_ deed: Deed, _ answer: Answer) {
    switch deed {
    case .answer(let id, let ask, _):
      guard var it = session(id), it.ask?.id == ask else { return }
      it.ask = nil
      it.state = .working
      it.status = "Working"
      show(sessions: (sessions ?? []).map { $0.id == id ? it : $0 })
    case .close(let id): show(sessions: (sessions ?? []).filter { $0.id != id })
    case .stay:
      guard answer.wasKept != false, var it = power, it.sleeps != nil else { return }
      it.sleeps = nil
      show(it)
    case .signIn(let agent), .endSignIn(let agent): signing[agent] = nil
    default: break
    }
  }

  // MARK: What is asked for once

  /// Files, folders and artifacts by a part of their name. Nil: it did not arrive.
  public func find(_ words: String, in session: String) async -> [Found]? {
    await ask("find", ["q": words, "session": session])?.list?.compactMap(Found.init)
  }
  /// Which of the closed sessions say that. Nil: it did not arrive.
  public func search(_ words: String) async -> Set<String>? {
    await ask("history", ["q": words])?.list.map { Set($0.compactMap(\.text)) }
  }
  private func ask(_ path: String, _ query: [String: String]) async -> JSON? {
    guard let connection, let (body, _) = try? await connection.read(path, query, etag: nil) else {
      return nil
    }
    return JSON(parsing: body)
  }

  /// A picture of a chat, an artifact or a screen, by the address that is written there. Nil where it is gone, or is
  /// none of this server's.
  public func picture(_ source: String) async -> Data? {
    guard let connection, let path = Self.path(of: source, at: connection.address) else {
      return nil
    }
    return try? await connection.read(path, etag: nil)?.body
  }
  private static func path(of source: String, at address: Address) -> String? {
    var rest = source[...]
    let own = address.origin.absoluteString
    if rest.hasPrefix(own) { rest = rest.dropFirst(own.count) }
    let version = "/api/v1/"
    guard rest.hasPrefix(version), !rest.contains("..") else { return nil }
    return String(rest.dropFirst(version.count))
  }

  public enum Upload: Equatable, Sendable {
    /// For `Start.images` and `ChatLine.send`.
    case taken(String)
    /// *… was not taken.* Why, where the server said it.
    case not(String?)
  }
  /// Sends a picture or a file up, to go with a message. At most 50 MB.
  public func upload(_ data: Data, name: String) async -> Upload {
    guard let connection, let token = connection.token, reach != .noSignal else { return .not(nil) }
    var request = URLRequest(url: connection.address.url("uploads", ["name": name]))
    request.httpMethod = "POST"
    request.httpBody = data
    request.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")
    request.setValue("application/octet-stream", forHTTPHeaderField: "Content-Type")
    request.setValue("application/json", forHTTPHeaderField: "Accept")
    let (transport, sent) = (transport, request)
    guard
      let reply = try? await first(
        within: .seconds(600), { try await transport.answer(sent) })
    else { return .not(nil) }
    let it = JSON(parsing: reply.body)
    if reply.status == 200, let id = it?.text("id") { return .taken(id) }
    if reply.status == 401, it?["error"]?.text("code") == "sign-in" { closed() }
    return .not(it?["error"]?.words("message"))
  }

  // MARK: Lines of a session's own

  /// Its chat. The same one each time, so that what was read stays; `run()` while it is shown.
  public func chat(_ session: String) -> ChatLine {
    if let it = chats[session] { return it }
    let it = ChatLine(session, self)
    chats[session] = it
    return it
  }
  /// Its terminal. Its first `resize` opens it; `leaveTerminal` when the page goes.
  public func terminal(_ session: String) -> Line {
    if let it = lines[session], it.state != .closed { return it }
    let it = Line(rules: pace.line, sockets: sockets) { [weak self] size in
      self?.socket(
        "sessions/\(Address.part(session))/terminal",
        ["cols": "\(size.columns)", "rows": "\(size.rows)"])
    }
    lines[session] = it
    return it
  }
  public func leaveTerminal(_ session: String) {
    lines[session]?.close()
    lines[session] = nil
  }
  func socket(_ path: String, _ query: [String: String] = [:]) -> URLRequest? {
    guard let connection, let token = connection.token else { return nil }
    var request = URLRequest(url: connection.address.url(path, query))
    request.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")
    return request
  }
}

/// The transport, which also notes of when a list is that devbox left before it went to sleep.
final class Ages: Transport {
  private let under: any Transport
  private let all = Mutex<[String: Date]>([:])
  init(_ under: any Transport) { self.under = under }

  func answer(_ request: URLRequest) async throws -> Reply {
    let reply = try await under.answer(request)
    if request.httpMethod == "GET", let path = request.url?.path(percentEncoded: true) {
      let at = reply.headers["x-devbox-as-of"].flatMap(Double.init)
      all.withLock { $0[path] = at.map { Date(timeIntervalSince1970: $0 / 1000) } }
    }
    return reply
  }
  func pour(_ request: URLRequest) async throws -> Pouring { try await under.pour(request) }
  func age(of path: String) -> Date? { all.withLock { $0["/api/v1/" + path] } }
}
