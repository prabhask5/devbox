import Core
import Standards
import SwiftUI
import UniformTypeIdentifiers

// Every button of the server's: what is asked first, the web app's passcode where it takes one, and what is said after.
extension Desk {
  /// Does it, and says what went wrong, with the same again where that helps. Nil where it was not done.
  @discardableResult
  func does(_ deed: Deed, again: Bool = true) async -> Answer? {
    let how = await dev.press(deed)
    guard again else { return says(how) }
    return says(how) { await self.does(deed) }
  }

  @discardableResult
  func says(_ how: Outcome, again: (@MainActor @Sendable () async -> Void)? = nil) -> Answer? {
    switch how {
    case .done(let answer): return answer
    case .busy, .needsPasscode, .signedOut: break
    case .unsure: unsure()
    case .asleep:
      Feel.play(.error, .refuse)
      said.say(
        .stays(
          "devbox is asleep.", about: "Power it up first.", key: "bad asleep",
          button: .init("Power up") { await self.does(.wake) }))
    case .refused(let words): refused(words.isEmpty ? nil : words, again: again)
    case .noSignal, .notAnswering: refused(nil, again: again)
    default:
      if let it = Say.sentence(how) {
        refused([it.title, it.text].compactMap(\.self).joined(separator: " "))
      }
    }
    return nil
  }

  /// Asks before something final. The sheet stays until it is done.
  func sure(
    _ title: String, _ line: String, _ verb: String, mild: Bool = false, of deed: Deed? = nil,
    peek: RexState = .watch, yes: @escaping @MainActor () async -> Bool
  ) {
    Feel.play(.warning)
    opens(peek: peek) {
      Sure(title: title, line: line, verb: verb, mild: mild, of: deed) {
        // (what it asks next may be over the page by then, and stays)
        let asked = self.sheet?.id
        self.isAsking = true
        let isDone = await yes()
        if self.sheet?.id == asked { self.isAsking = false }
        if isDone { self.finishes(asked) }
      }
    }
  }
  /// The same for one deed.
  func sure(
    _ title: String, _ line: String, _ verb: String, mild: Bool = false, _ deed: Deed,
    done: @escaping @MainActor () -> Void = {}
  ) {
    sure(title, line, verb, mild: mild, of: deed) {
      let how = await self.dev.press(deed)
      if how.isDone { done() } else { self.says(how) }
      // (what went wrong is said over the page, and the sheet has nothing more to ask)
      return true
    }
  }

  // MARK: The web app's passcode

  /// Typed each time for one thing, held until the answer, and never sent twice.
  func prove(
    _ title: String? = nil, _ line: String, _ deed: Deed,
    done: @escaping @MainActor (Answer) -> Void
  ) {
    guard dev.about?.takesPasscode != false else {
      return refused("This server has to be updated first.")
    }
    guard let settings = dev.settings, settings.hasPasscode else {
      return refused("There is no passcode yet. Choose one in the web app first.")
    }
    let digits = settings.digits
    opens {
      Proving(title: title, line: line, digits: digits) { typed in
        await self.dev.press(deed, passcode: typed)
      } done: { answer in
        self.finishes()
        done(answer)
      }
    }
  }

  // MARK: Power

  /// Only for a finger's own press.
  func wakes() {
    Feel.play(.rise, .charge)
    Task {
      if await does(.wake) != nil { withAnimation(.easeOut(duration: 0.3)) { isAtStage = true } }
    }
  }
  func sleeps() {
    let work = (dev.sessions ?? []).filter { $0.state == .working && $0.agent != .terminal }
    let names = Told.list(work.map(\.title))
    sure(
      "Put devbox to sleep?",
      work.isEmpty
        ? "Nothing is at work. Everything goes on where it was when it wakes."
        : work.count == 1
          ? "\(names) is at work. It freezes with devbox, and goes on when it wakes."
          : "\(names) are at work. They freeze with devbox, and go on when it wakes.",
      "Put it to sleep", mild: true, .sleep
    ) {
      Feel.play(.rise, .winddown)
      withAnimation(.easeOut(duration: 0.3)) { self.isAtStage = true }
    }
  }
  func stays(sleeps: Int? = nil) {
    isle.take(back: "sleeps")
    Task {
      let at = sleeps.map { Date(timeIntervalSince1970: Double($0) / 1000) }
      if await does(.stay(at))?.wasKept == true {
        let minutes = Int((dev.power?.after ?? 300) / 60)
        done("Awake for \(Say.plural(minutes, "more minute"))")
      }
    }
  }
  func stop(_ it: Load.Keeper) {
    sure(
      "Stop \(it.name)?", "It ends now. What it did not save is lost.", "Stop it",
      .stopKeeper(it.id)
    ) {
      self.done("Stopped", it.name)
    }
  }
  func keep(_ it: Load.Keeper) {
    Task { if await does(.keep(it.id)) != nil { done("Kept until you stop it") } }
  }
  func stopRest() {
    sure(
      "Stop everything but agents?",
      "Whatever closed terminals left running ends. Agents go on.", "Stop them", .stopRest
    ) { self.done("Only agents are left running") }
  }

  // MARK: Sessions

  /// *New session*, with what is known already.
  func begins(
    agent: Agent? = nil, text: String = "", artifact: ArtifactInfo? = nil, repo: String? = nil,
    later: Bool = false
  ) {
    opens {
      NewSession(agent: agent, text: text, artifact: artifact, repo: repo, later: later)
    }
  }
  func answer(_ session: Session, _ label: String) async -> Bool {
    guard let ask = session.ask else { return false }
    Feel.play(.tap, .knock)
    guard await does(.answer(session: session.id, ask: ask.id, [[label]])) != nil else {
      return false
    }
    Feel.play(.success, .clang)
    return true
  }
  func reply(_ id: String) {
    writesAtOnce = true
    go(.session(id))
  }
  func resume(_ id: String) {
    Task {
      guard let answer = await does(.resume(session: id)) else { return }
      let new = answer.id ?? id
      if top.place == .session(id), new == id { return }
      go(.session(new))
    }
  }
  func asksToClose(_ session: Session) {
    opens { ClosingSheet(session: session) }
  }
  /// The editor at `code.`, in Safari, which signs in there by itself.
  func editor(_ session: Session? = nil) {
    guard let address = dev.address,
      var parts = URLComponents(url: address.origin, resolvingAgainstBaseURL: false)
    else { return }
    if let host = parts.host, host.hasPrefix("dev.") { parts.host = "code." + host.dropFirst(4) }
    parts.path = "/"
    if let session, session.repo != nil {
      parts.queryItems = [URLQueryItem(name: "session", value: session.id)]
    }
    if let url = parts.url { safari(url) }
  }
  func safari(_ url: URL) {
    Feel.play(.tap)
    finishes()
    UIApplication.shared.open(url)
  }
  func safari(path: String) {
    if let address = dev.address { safari(address.origin.appending(path: path)) }
  }

  func turn(_ schedule: Schedule, on: Bool) {
    var new = schedule
    new.isOn = on
    Task { await does(.schedule(new)) }
  }

  // MARK: Artifacts

  func newArtifact(_ title: String? = nil) {
    Task {
      if let id = await does(.newArtifact(title: title), again: false)?.id { go(.artifact(id)) }
    }
  }
  func open(artifact title: String) {
    if let id = dev.artifactID(named: title) { go(.artifact(id)) } else { go(.unwritten(title)) }
  }
  func delete(_ it: ArtifactInfo) {
    Task {
      guard await does(.deleteArtifact(it.id)) != nil else { return }
      if top.place == .artifact(it.id) { back() }
      Feel.play(.tap, .gone)
      undo("\(it.title) is deleted") { await self.does(.restoreArtifact(it.id)) }
    }
  }
  func putBack(_ it: ArtifactInfo) {
    Task { if await does(.restoreArtifact(it.id)) != nil { done("\(it.title) is back") } }
  }
  func pin(_ it: ArtifactInfo) {
    Task {
      if await does(.pin(it.id, !it.isPinned)) != nil { done(it.isPinned ? "Unpinned" : "Pinned") }
    }
  }

  // MARK: Settings

  func turnsRinging(on: Bool) async {
    guard on else {
      await ringer.off()
      return
    }
    do throws(Ringer.Silent) {
      try await ringer.letItRing()
    } catch {
      refused(error.why)
    }
  }
  func looks(_ look: ServerSettings.Look) {
    let old = choices.look
    withAnimation(.easeInOut(duration: 0.35)) { choices.look = look.rawValue }
    Task {
      if await does(.look(look)) == nil { withAnimation { choices.look = old } }
    }
  }

  // MARK: The phone's own lock

  enum Chooses: Identifiable {
    /// Switched on, switched off, changed.
    case lock, lockOff, lockAgain
    var id: Self { self }
  }
  func steps(_ what: Chooses) -> ChoosePage.Steps {
    let lock = lock
    let knows: (String) async -> Lock.Answer = { await lock.enter($0) }
    switch what {
    case .lock:
      return .init { code in
        guard await lock.choose(code) else { return "The iPhone could not write it down." }
        self.offers = lock.hasFace
        if !lock.hasFace { self.done("Locked", "It asks after five minutes away.") }
        return nil
      }
    case .lockOff:
      return .init(
        knows: { code in
          let how = await lock.enter(code)
          if how == .right { lock.switchOff() }
          return how
        }, nowDigits: lock.digits, isOnlyNow: true, done: { _ in nil })
    case .lockAgain:
      return .init(knows: knows, nowDigits: lock.digits) { code in
        guard await lock.choose(code) else { return "The iPhone could not write it down." }
        self.done("The new passcode works now")
        return nil
      }
    }
  }

  // MARK: The server itself

  func disconnects() {
    sure(
      "Disconnect this phone?",
      "What DevRex keeps here is deleted. Nothing changes on your server; its token goes on working until you stop it.",
      "Disconnect"
    ) {
      if !self.dev.forget() {
        self.refused("The iPhone could not throw the token away. Try it again.")
      }
      return true
    }
  }
  /// Its token is stopped with the passcode. Where that can't be, the phone forgets it by itself.
  func signsOutHere() {
    guard dev.canAsk, dev.about?.takesPasscode == true, dev.settings?.hasPasscode == true else {
      return disconnects()
    }
    prove("Sign out here?", "This phone’s token is stopped.", .signOutHere) { _ in
      self.done("Signed out")
    }
  }
  /// The server is another, or none: nothing of it stays on the screen or on the phone.
  func forgets() {
    finishes()
    replaces(.home)
    isAtStage = false
    lock.switchOff()
    choices.forgets()
    ringer.forgets()
  }

  // MARK: What the server tells while DevRex is open

  func tells(_ news: DevRex.News) {
    switch news {
    case .asks(let session):
      guard top.place != .session(session.id) else { return Feel.play(.warning, .call) }
      Feel.play(.warning, .call)
      isle.say(
        Isle.News(
          key: "session " + session.id, mark: .eyes(.asks), title: session.title,
          words: session.ask?.questions.first?.text ?? session.status, button: "Answer", stays: 6,
          asks: true
        ) { self.reply(session.id) })
    case .stopped(let session):
      guard top.place != .session(session.id) else { return }
      Feel.play(.error, .refuse)
      isle.say(
        Isle.News(
          key: "session " + session.id, mark: .eyes(.bad), title: session.title,
          words: session.status, button: "Open", stays: 6
        ) { self.go(.session(session.id)) })
    case .finished(let session):
      guard top.place != .session(session.id) else { return }
      Feel.play(.success, .sent)
      isle.say(
        Isle.News(
          key: "session " + session.id, title: session.title, words: "It has finished.", stays: 3.6
        ) { self.go(.session(session.id)) })
    case .awake:
      isle.take(back: "sleeps")
      guard !isAtStage else { return }
      let note = dev.log?.first { $0.what == .woke }
      isle.say(
        Isle.News(
          key: "power", title: note?.text ?? "devbox is awake", words: note?.why))
    case .asleep:
      isle.take(back: "sleeps")
      guard !isAtStage else { return }
      isle.say(
        Isle.News(
          key: "power", mark: .eyes(.sleeps), title: "devbox is asleep",
          words: "Everything goes on where it was."))
    case .noSignal:
      Feel.play(.warning)
      isle.say(
        Isle.News(
          key: "signal", mark: .eyes(.sleeps), title: "No signal.",
          words: "You see it as it was."))
    case .notAnswering:
      Feel.play(.warning)
      isle.say(
        Isle.News(
          key: "signal", mark: .eyes(.work), title: "Your server isn’t answering.",
          words: "Nothing is lost. It keeps trying.", button: "Try now", stays: nil
        ) { self.dev.tryNow() })
    case .back:
      Feel.play(.success, .latch)
      isle.say(Isle.News(key: "signal", title: "Back online.", words: "Everything is new again."))
    case .closedTheDoor:
      Feel.play(.error, .refuse)
      isle.say(
        Isle.News(
          key: "signal", mark: .eyes(.bad), title: "This token was stopped.",
          words: "Give this phone another one to go on.", stays: 8))
    case .newer(let version):
      isle.say(
        Isle.News(
          key: "newer", title: "devbox was updated.",
          words: "It is \(version) now, and all is where it was."))
    }
  }
}

/// The web app's passcode, in a sheet. Wrong: he says no, and the same keys stay.
struct Proving: View {
  var title: String?
  let line: String
  let digits: Int
  let ask: (String) async -> Outcome
  let done: (Answer) -> Void
  @Environment(Desk.self) private var desk
  @State private var typing = Typing()
  @State private var him = RexState.keys

  var body: some View {
    VStack(spacing: 0) {
      Rex(him, cam: .perch, at: typing.at, presses: typing.presses, floor: false)
        .frame(width: 210, height: 150).padding(.vertical, -6)
      Titled(
        title ?? "The web app’s passcode", line + " This phone does not keep it.", middle: true)
      Keypad(typing: typing, small: true) { typed in
        // (it was called off in the moment in which the last dot lit: nothing is sent)
        guard desk.sheet != nil, !desk.isAsking else { return }
        desk.isAsking = true
        Task {
          let how = await ask(typed)
          desk.isAsking = false
          switch how {
          case .done(let answer): done(answer)
          case .wrongPasscode:
            typing.fail()
            refuses()
          case .wait(let until):
            typing.fail("")
            refuses()
            typing.rests = until
          default:
            desk.finishes()
            desk.says(how)
          }
        }
      }
    }
    .onAppear { typing.digits = digits }
  }
  private func refuses() {
    him = .no
    Task {
      try? await Task.sleep(for: .milliseconds(1100))
      him = .keys
    }
  }
}
