import Foundation
import Observation
import Synchronization
import Wire

/// A session's chat over its own WebSocket: all of it first, then each change. Get it with `DevRex.chat`, and keep
/// `run()` going while it is shown. What was read stays when the line is gone, and is there at the next start.
///
///     .task(id: session) { await devrex.chat(session).run() }
@MainActor @Observable
public final class ChatLine {
  public enum State: Equatable, Sendable {
    case opening, open
    /// It was there, and comes back by itself.
    case lost
    /// It did not open. It is tried again all the same.
    case failed
    case closed
  }
  /// How something the user sent stands.
  public enum Sending: Equatable, Sendable {
    /// Pale.
    case going
    /// *Try again*, or take it back into the box.
    case failed(Outcome)
  }

  public let session: String
  public private(set) var state = State.opening
  /// Nil: never read. What the user sent and the agent has not seen yet stands at its end.
  public private(set) var items: [Item]?
  /// By the id of an item.
  public private(set) var sending: [String: Sending] = [:]
  public private(set) var todos: [Todo] = []
  public private(set) var files: [Changed] = []
  public private(set) var model = ""
  public private(set) var effort = ""
  public private(set) var models: [Model] = []
  public private(set) var commands: [Command] = []
  public private(set) var screens: Chat.Screens?
  public private(set) var machine: Machine?

  @ObservationIgnored private weak var devrex: DevRex?
  /// As the server said it, item by item, so that what is kept is what came.
  @ObservationIgnored private var raw: [String: JSON] = [:]
  @ObservationIgnored private var order: [String] = []
  @ObservationIgnored private var known: [String: Item] = [:]
  @ObservationIgnored private var rest: [String: JSON] = [:]
  @ObservationIgnored private var sent: [Sent] = []
  @ObservationIgnored private var now: One?
  @ObservationIgnored private var retry: Task<Void, Never>?
  @ObservationIgnored private var tries = 0
  @ObservationIgnored private var runs = 0
  /// Its server is forgotten: nothing is asked, sent or kept any more.
  @ObservationIgnored private var isOver = false
  @ObservationIgnored private var away: ContinuousClock.Instant?

  private struct Sent {
    var item: Item
    let text: String
    let images: [String]
    let planFirst: Bool
  }
  private final class One {
    let socket: any Socket
    let came = Came()
    var work: [Task<Void, Never>] = []
    init(_ socket: any Socket) { self.socket = socket }
  }
  /// Words come many times in a second: they are drawn in one go, whenever there is time.
  private final class Came: Sendable {
    let words = Mutex<[String]>([])
    let last = Mutex(ContinuousClock.now)
    func heard() { last.withLock { $0 = .now } }
    func put(_ text: String) -> Bool {
      heard()
      return words.withLock {
        $0.append(text)
        return $0.count == 1
      }
    }
    func take() -> [String] {
      words.withLock {
        defer { $0 = [] }
        return $0
      }
    }
  }

  init(_ session: String, _ devrex: DevRex) {
    self.session = session
    self.devrex = devrex
  }

  private var key: String { "sessions/" + session + "/chat" }

  // MARK: While it is shown

  public func run() async {
    runs += 1
    if !isOver, items == nil, let kept = await devrex?.last.last(key),
      let it = JSON(parsing: kept.body),
      items == nil, !isOver
    {
      take(whole: it)
    }
    if runs > 0, now == nil { open() }
    while !Task.isCancelled { try? await Task.sleep(for: .seconds(3600)) }
    runs -= 1
    if runs == 0 {
      close()
      await keep()
    }
  }

  private func keep() async {
    guard items != nil, !isOver else { return }
    var it = rest
    it["items"] = .list(order.compactMap { raw[$0] })
    await devrex?.last.keep(JSON.object(it).data, for: key)
  }

  /// Connects anew, at once.
  func again() {
    guard runs > 0, state != .open else { return }
    tries = 0
    open()
  }
  func seen(_ inFront: Bool) {
    if !inFront {
      away = away ?? .now
      Task { await keep() }
    } else if let since = away {
      away = nil
      guard runs > 0, .now - since > .seconds(3) else { return }
      tries = 0
      open()
    }
  }
  func end() {
    isOver = true
    close()
    (sent, sending, items) = ([], [:], nil)
    (raw, order, known, rest) = ([:], [], [:], [:])
  }
  func close() {
    retry?.cancel()
    drop()
    state = .closed
  }

  private func drop() {
    guard let it = now else { return }
    now = nil
    for task in it.work { task.cancel() }
    it.socket.close()
  }

  private func open() {
    retry?.cancel()
    drop()
    guard !isOver, let devrex, let request = devrex.socket("sessions/\(Address.part(session))/chat")
    else {
      return
    }
    if items == nil { state = .opening } else if state == .closed { state = .lost }
    let one = One(devrex.sockets.open(request))
    now = one
    let (socket, came, rules) = (one.socket, one.came, devrex.pace.line)
    one.work = [
      Task.detached { [weak self] in
        do {
          while !Task.isCancelled {
            guard case .text(let words) = try await socket.next() else { continue }
            if came.put(words) { await self?.look(came) }
          }
        } catch { await self?.broke(came) }
      },
      Task.detached { [weak self] in
        while !Task.isCancelled {
          try? await Task.sleep(for: rules.ping)
          guard !Task.isCancelled else { return }
          if .now - came.last.withLock({ $0 }) > rules.silence { await self?.broke(came) }
          socket.ping { came.heard() }
        }
      },
    ]
  }

  private func broke(_ came: Came) {
    guard let now, now.came === came else { return }
    look(came)
    drop()
    state = items == nil ? .failed : .lost
    guard let rules = devrex?.pace.line else { return }
    let pause = min(rules.first * (1 << min(tries, 8)), rules.longest)
    tries += 1
    retry = Task { [weak self] in
      try? await Task.sleep(for: pause)
      if !Task.isCancelled { self?.open() }
    }
  }

  // MARK: What it says

  private func look(_ came: Came) {
    guard let now, now.came === came else { return }
    var isAnother = false
    for words in came.take() {
      guard let it = JSON(parsing: Data(words.utf8)) else { continue }
      if let whole = it.part("chat") {
        take(whole: whole)
        isAnother = false
      } else {
        isAnother = take(change: it) || isAnother
      }
      tries = 0
      if state != .open { state = .open }
    }
    if isAnother { show() }
  }

  private func take(whole it: JSON) {
    (raw, order, known) = ([:], [], [:])
    for one in it["items"]?.list ?? [] { put(one) }
    rest = (it.object ?? [:]).filter { $0.key != "items" }
    show()
    showRest()
  }

  /// True where an item is another.
  private func take(change it: JSON) -> Bool {
    var isAnother = false
    if let item = it.part("item") {
      put(item)
      isAnother = true
    }
    if let more = it.part("more"), let id = more.text("id"), let text = more.text("text"),
      case .object(var all)? = raw[id]
    {
      all["text"] = .text((all["text"]?.text ?? "") + text)
      put(.object(all))
      isAnother = true
    }
    if let id = it.text("drop") {
      raw[id] = nil
      known[id] = nil
      order.removeAll { $0 == id }
      isAnother = true
    }
    if let meta = it.part("meta")?.object {
      rest.merge(meta) { $1 }
      showRest()
    }
    return isAnother
  }

  private func put(_ it: JSON) {
    guard let item = Item(it) else { return }
    if raw[item.id] == nil { order.append(item.id) }
    raw[item.id] = it
    known[item.id] = item
    // what was sent is in the agent's own words now
    if sent.contains(where: { $0.item.id == item.id }) {
      sent.removeAll { $0.item.id == item.id }
      sending[item.id] = nil
    }
  }

  private func show() {
    let new = order.compactMap { known[$0] } + sent.map(\.item)
    if items != new { items = new }
  }
  private func showRest() {
    var chat = Chat()
    chat.take(.object(rest))
    if todos != chat.todos { todos = chat.todos }
    if files != chat.files { files = chat.files }
    if model != chat.model { model = chat.model }
    if effort != chat.effort { effort = chat.effort }
    if models != chat.models { models = chat.models }
    if commands != chat.commands { commands = chat.commands }
    if screens != chat.screens { screens = chat.screens }
    if machine != chat.machine { machine = chat.machine }
  }

  // MARK: What the user says

  /// Shows it at once, pale until the server has it. `images` are what `DevRex.upload` gave.
  @discardableResult
  public func send(_ text: String, images: [String] = [], planFirst: Bool = false) async -> Outcome
  {
    if isOver { return .signedOut }
    let id = UUID().uuidString.lowercased()
    let item = Item(id: id, what: .you(text, images: images.map { "/api/v1/uploads/" + $0 }))
    sent.append(Sent(item: item, text: text, images: images, planFirst: planFirst))
    sending[id] = .going
    show()
    return await go(id)
  }
  /// *Try again*. The server knows it by its id, and never takes it twice.
  @discardableResult
  public func sendAgain(_ id: String) async -> Outcome {
    guard case .failed = sending[id] else { return .busy }
    sending[id] = .going
    return await go(id)
  }
  /// Takes one that was not sent away again, for the box it was written in.
  public func takeBack(_ id: String) -> (text: String, images: [String])? {
    guard case .failed = sending[id], let it = sent.first(where: { $0.item.id == id }) else {
      return nil
    }
    sent.removeAll { $0.item.id == id }
    sending[id] = nil
    show()
    return (it.text, it.images)
  }

  private func go(_ id: String) async -> Outcome {
    guard let devrex, let it = sent.first(where: { $0.item.id == id }) else { return .signedOut }
    var outcome = await devrex.says(it.text, id, it.images, it.planFirst, to: session)
    // no answer: with its id the same is never done twice
    if outcome == .unsure, !isOver {
      outcome = await devrex.says(it.text, id, it.images, it.planFirst, to: session)
    }
    // (the agent's own word may have come before the answer)
    guard sent.contains(where: { $0.item.id == id }) else {
      return isOver ? .signedOut : .done(Answer())
    }
    sending[id] = outcome.isDone ? nil : .failed(outcome)
    return outcome
  }

  /// Its model and its effort, at once; back where it was when the server says no.
  @discardableResult
  public func choose(model: String, effort: String) async -> Outcome {
    guard let devrex, !isOver else { return .signedOut }
    let (oldModel, oldEffort) = (self.model, self.effort)
    (self.model, self.effort) = (model, effort)
    let it = await devrex.press(.model(session: session, model: model, effort: effort))
    if !it.isDone, self.model == model, self.effort == effort {
      (self.model, self.effort) = (oldModel, oldEffort)
    }
    return it
  }
}
