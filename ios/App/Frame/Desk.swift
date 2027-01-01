import Core
import Foundation
import Observation
import SwiftUI
import Wire

/// What is on the screen and over it: where one is, what is asked, what is said. Every page has it from the environment.
@MainActor @Observable
final class Desk {
  let dev: DevRex
  let lock: Lock
  let choices: Choices
  let ringer: Ringer
  init(_ dev: DevRex, lock: Lock, choices: Choices, ringer: Ringer) {
    (self.dev, self.lock, self.choices, self.ringer) = (dev, lock, choices, ringer)
  }

  /// Now: it goes on each second while the app is looked at.
  private(set) var now = Date.now
  func ticks() async {
    while !Task.isCancelled {
      now = .now
      try? await Task.sleep(for: .seconds(1))
    }
  }

  // MARK: Where one is

  struct Leaf: Identifiable, Equatable {
    let id: Int
    let place: Place
  }
  private(set) var leaves = [Leaf(id: 0, place: .home)]
  var top: Leaf { leaves[leaves.count - 1] }
  private(set) var tab = Place.home
  /// Where the next page comes from: 1 from the right, -1 from the left.
  private(set) var side = 1.0
  /// Whether the last change was from one place of the bar to another.
  private(set) var isTurn = false
  /// Counts the taps on the place one is at: the page goes to its top.
  var toTop = 0
  /// Counts the presses on the bar, for its eyes.
  private(set) var turns = 0
  @ObservationIgnored private var next = 1
  @ObservationIgnored private var went = ContinuousClock.now - .seconds(1)

  /// Opened by *Reply*: the keyboard comes with it.
  var writesAtOnce = false
  /// Counts the messages that were taken back into the box they were written in.
  var tookBack = 0
  /// Which of the sessions are shown, until the app ends.
  var filter = "All"

  func go(_ place: Place) {
    guard place != top.place else {
      toTop += 1
      return
    }
    if Place.tabs.contains(place) { return turn(to: place) }
    // (a thumb that pressed twice opens one page)
    guard ContinuousClock.now - went > .milliseconds(300) else { return }
    went = .now
    Feel.play(.tap, .latch)
    leavesPage()
    (isTurn, side) = (false, 1)
    withAnimation(Move.page) { leaves.append(Leaf(id: number(), place: place)) }
  }

  /// A place of the bar.
  func turn(to place: Place) {
    if leaves.first?.place == place {
      Feel.play(.tick)
      guard leaves.count > 1 else {
        toTop += 1
        return
      }
      leavesPage()
      isTurn = false
      return withAnimation(Move.page) { leaves.removeLast(leaves.count - 1) }
    }
    Feel.play(.tick, .latch)
    leavesPage()
    let from = Place.tabs.firstIndex(of: tab) ?? 0
    let to = Place.tabs.firstIndex(of: place) ?? 0
    (isTurn, side) = (true, to >= from ? 1 : -1)
    withAnimation(Move.lens) { tab = place }
    turns += 1
    withAnimation(.easeOut(duration: 0.2)) { leaves = [Leaf(id: number(), place: place)] }
  }

  func back() {
    Feel.play(.tap)
    leavesPage()
    (isTurn, side) = (false, -1)
    guard leaves.count > 1 else {
      let parent = top.place.parent
      tab = parent.tab
      return withAnimation(Move.page) { leaves = [Leaf(id: number(), place: parent)] }
    }
    withAnimation(Move.page) { _ = leaves.removeLast() }
  }

  /// A page in the place of the one that is there, without a movement.
  func replaces(_ place: Place, all: Bool = true) {
    let leaf = Leaf(id: number(), place: place)
    leaves = all ? [leaf] : leaves.dropLast() + [leaf]
    tab = place.tab
  }

  /// What was asked for from outside while the app was locked: it opens once the lock did.
  @ObservationIgnored private var waits: String?
  @ObservationIgnored private var beginsNext = false
  func unlocked() {
    if beginsNext {
      beginsNext = false
      begins()
    }
    guard let path = waits else { return }
    waits = nil
    open(path: path)
  }
  /// *New session* of the icon's menu: once the lock is open and the film is over.
  func beginsSoon() {
    guard !lock.isLocked else {
      beginsNext = true
      return
    }
    Task {
      try? await Task.sleep(for: .milliseconds(700))
      if dev.stage == .open { begins() }
    }
  }
  /// From a notification, a widget, a link, or the icon.
  func open(path: String) {
    guard !lock.isLocked else {
      waits = path
      return
    }
    let parts = URLComponents(string: path)
    let place = Place(path: path)
    closes()
    if path.hasPrefix("/scheduled") { filter = "Scheduled" }
    if let sleeps = parts?.queryItems?.first(where: { $0.name == "sleeps" })?.value {
      stays(sleeps: Int(sleeps))
    }
    guard place != top.place else { return }
    if Place.tabs.contains(place) { return turn(to: place) }
    if leaves.first?.place != place.tab {
      leaves = [Leaf(id: number(), place: place.tab)]
      tab = place.tab
    }
    went = .now - .seconds(1)
    go(place)
  }

  private func leavesPage() {
    closes()
    withAnimation(Move.bar) { isSmall = false }
    UIApplication.shared.sendAction(
      #selector(UIResponder.resignFirstResponder), to: nil, from: nil, for: nil)
  }
  private func number() -> Int {
    next += 1
    return next
  }

  // MARK: What a page asks of the frame

  private(set) var isSmall = false
  func scrolled(_ leaf: Int, from: Double, to: Double) {
    guard leaf == top.id, abs(to - from) > 2, top.place.hasBar else { return }
    let small = to > 40 && (to > from + 6 || isSmall && to >= from)
    if small != isSmall { withAnimation(Move.bar) { isSmall = small } }
  }
  /// How high what stands at the foot of a page is (a composer, a bar of its own), by leaf.
  var feet: [Int: Double] = [:]
  /// How much of the screen the keyboard takes.
  var keyboard = 0.0

  // MARK: What is asked over a page

  struct Sheet: Identifiable {
    let id = UUID()
    /// He looks over its edge.
    let peek: RexState?
    let content: AnyView
    /// It was closed without an answer.
    var off: (() -> Void)?
  }
  private(set) var sheet: Sheet?

  func opens<V: View>(
    peek: RexState? = nil, off: (() -> Void)? = nil, @ViewBuilder _ content: () -> V
  ) {
    guard !isAsking else { return }
    let new = Sheet(peek: peek, content: AnyView(content()), off: off)
    Feel.play(.tap, .servo)
    let old = sheet
    withAnimation(Move.sheet) { sheet = new }
    old?.off?()
  }
  /// What a sheet asked for is on its way: it can't be called off any more, and stays until there is an answer.
  var isAsking = false
  /// Called off: a tap beside it, or pulled down.
  func closes() {
    guard let it = sheet, !isAsking else { return }
    withAnimation(Move.sheetOut) { sheet = nil }
    it.off?()
  }
  /// It had its answer.
  func finishes(_ id: UUID? = nil) {
    guard let it = sheet, id == nil || it.id == id else { return }
    isAsking = false
    withAnimation(Move.sheetOut) { sheet = nil }
  }

  // MARK: Over everything

  /// A passcode is being chosen.
  var choosing: Chooses?
  /// The wake or the sleep is looked at, in full.
  var isAtStage = false
  /// A token or a code is on the screen: the app switcher gets no picture of it.
  var hidesInSwitcher = false
  /// *Play the opening again*.
  var film = 0
  /// *Open it with Face ID?* is asked.
  var offers = false
  /// Counts the times the page arrives anew: out of the opening, the lock, Connect.
  private(set) var arrivals = 0
  func arrives() { arrivals += 1 }

  // MARK: What is said

  /// What you did, over the bar.
  let said = Messages()
  /// What arrives, out of the Dynamic Island.
  let isle = Isle()

  func done(_ title: String, _ line: String? = nil) {
    Feel.play(.success, .latch)
    said.say(.says(title, about: line, key: UUID().uuidString))
  }
  func undo(_ title: String, run: @escaping @MainActor @Sendable () async -> Void) {
    Feel.play(.success, .latch)
    said.say(.undo(title, run: run))
  }
  func refused(_ sentence: String?, again: (@MainActor @Sendable () async -> Void)? = nil) {
    Feel.play(.error, .refuse)
    say(bad: "That was not done.", sentence ?? "Nothing was changed.", again: again)
  }
  /// It may be done all the same.
  func unsure() { say(bad: "No answer yet.", "It may be done all the same.", again: nil) }
  private func say(
    bad title: String, _ line: String, again: (@MainActor @Sendable () async -> Void)?
  ) {
    let key = "bad " + UUID().uuidString
    said.say(
      .stays(
        title, about: line, key: key, button: again.map { Messages.Button("Try again", run: $0) }))
    Task {
      try? await Task.sleep(for: .seconds(8))
      said.take(back: key)
    }
  }
  func copy(_ text: String, says: String = "Copied") {
    UIPasteboard.general.string = text
    done(says)
  }
  /// A token: it leaves the clipboard after a minute, and never reaches another device.
  func copySecret(_ text: String) {
    UIPasteboard.general.setItems(
      [["public.utf8-plain-text": text]],
      options: [.localOnly: true, .expirationDate: Date.now.addingTimeInterval(60)])
    done("Copied", "It is gone from the clipboard in a minute.")
  }
}
