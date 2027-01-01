import Foundation
import Testing
import Wire

@testable import Core

/// What belongs to one server never reaches another, and nothing of it stays.
@MainActor @Suite struct LeavingTests {
  private func other() throws -> (Account, About) {
    let about: JSON = [
      "name": "DevRex", "version": "2.9.0", "power": "awake", "proof": ["passcode"],
    ]
    return (
      Account(address: try Address(typed: "other.example.com"), token: World.token),
      try #require(About(about))
    )
  }
  private func files(_ hand: Hand) -> [String] {
    (try? FileManager.default.contentsOfDirectory(atPath: hand.folder.path)) ?? []
  }

  /// The keychain has another server than the folder is of: none of what lies there is shown.
  @Test(.timeLimit(.minutes(1))) func whatIsAnothersIsNotShown() async throws {
    let hand = try await Hand.connected()
    hand.devrex.drafts[Drafts.newSession] = "for the first"
    hand.devrex.sight(false)
    #expect(await eventually { self.files(hand).count > 3 })
    try await Task.sleep(for: .milliseconds(100))
    let world = World(.empty)
    await world.behave(.gone)
    let next = Hand(world, folder: hand.folder)
    try other().0.keep(in: next.vault)
    await next.devrex.start()
    #expect(next.devrex.sessions == nil && next.devrex.drafts[Drafts.newSession] == "")
    #expect(next.devrex.stage == .reading)
  }

  @Test(.timeLimit(.minutes(1))) func aWipeThatFailsConnectsNothing() async throws {
    let hand = try await Hand.connected()
    let (account, about) = try other()
    hand.devrex.isWiped = { _ in false }
    try await Task.sleep(for: .milliseconds(150))  // (what was asked before is answered)
    let asked = await hand.world.asked.count
    #expect(await !hand.devrex.enter(account, about))
    #expect(hand.devrex.stage == .connect)
    #expect(Account.kept(in: hand.vault)?.address != account.address)
    try await Task.sleep(for: .milliseconds(100))
    #expect(await hand.world.asked.count == asked)
    hand.devrex.isWiped = { _ in true }
    #expect(await hand.devrex.enter(account, about))
    #expect(hand.devrex.address == account.address)
  }

  /// Pages that close after it put nothing back: no draft, no chat, no list.
  @Test(.timeLimit(.minutes(1))) func afterForgettingNothingComesBack() async throws {
    let hand = try await Hand.connected()
    let chat = hand.devrex.chat("list")
    let page = hand.opens(chat)
    let line = hand.devrex.terminal("code")
    line.resize(.init(columns: 80, rows: 24))
    #expect(await eventually { chat.state == .open && line.state == .open })
    hand.devrex.forget()
    let said = await hand.world.asked.filter { !$0.hasPrefix("GET") }
    hand.devrex.drafts[Drafts.message("list")] = "late"
    hand.devrex.drafts.write()
    page.cancel()
    hand.devrex.sight(false)
    #expect(!line.type(Data("rm\r".utf8)))
    #expect(await chat.send("late") == .signedOut)
    #expect(await hand.devrex.press(.sleep) == .signedOut)
    try await Task.sleep(for: .milliseconds(300))
    #expect(files(hand).isEmpty && chat.items == nil)
    #expect(await hand.world.messages.isEmpty)
    #expect(await hand.world.asked.filter { !$0.hasPrefix("GET") } == said)
  }

  /// A message without an answer is sent once more: not to the server that took the place of its own.
  @Test(.timeLimit(.minutes(1))) func aMessageOfTheOneIsNotSentToTheOther() async throws {
    let hand = try await Hand.connected()
    let chat = hand.devrex.chat("list")
    _ = hand.opens(chat)
    #expect(await eventually { chat.state == .open })
    await hand.world.behave(.slow(.milliseconds(150)))
    let sending = Task { await chat.send("for the first") }
    let pressing = Task { await hand.devrex.press(.stopRest) }
    try await Task.sleep(for: .milliseconds(40))
    await hand.world.behave(.well)
    let (account, about) = try other()
    #expect(await hand.devrex.enter(account, about))
    #expect(await sending.value == .signedOut)
    #expect(await pressing.value == .signedOut)
    #expect(await hand.count("POST sessions/list/messages") == 1)
    #expect(await hand.count("POST awake/stop-rest") == 1)
  }

  @Test(.timeLimit(.minutes(1))) func whatNobodyAnsweredIsNotSaidToBeDone() async throws {
    let hand = try await Hand.connected()
    await hand.world.behave(.mute)
    for deed in [Deed.hush("https://ci.example.com/x"), .syncRepos, .stop(session: "list")] {
      #expect(await hand.devrex.press(deed) == .unsure)
      #expect(await Glance.press(deed, in: hand.vault, transport: hand.world) == .unsure)
    }
    await hand.world.behave(.babble)
    #expect(await hand.devrex.press(.hush("https://ci.example.com/x")) == .unsure)
    #expect(await Glance.press(.stopRest, in: hand.vault, transport: hand.world) == .unsure)
  }

  /// What was kept yesterday begins nothing on the Lock Screen, and is no news.
  @Test(.timeLimit(.minutes(1))) func yesterdayBeginsNothing() async throws {
    let hand = try await Hand.connected()
    #expect(await eventually { Going.all(hand.devrex)?.isEmpty == false })
    hand.devrex.sight(false)
    try await Task.sleep(for: .milliseconds(200))
    let world = World(.still, pace: 0.05)
    await world.behave(.gone)
    let next = Hand(world, vault: hand.vault, folder: hand.folder)
    await next.devrex.start()
    #expect(next.devrex.sessions?.contains { $0.state == .working } == true)
    #expect(Going.all(next.devrex) == nil)
    await world.behave(.well)
    #expect(await eventually { Going.all(next.devrex) != nil })
    #expect(
      await eventually { Going.all(next.devrex)?.contains { $0.about == "session:list" } == false })
    #expect(!next.news.contains { if case .finished = $0 { true } else { false } })
    await world.behave(.noSignal)
    next.devrex.signal(false)
    #expect(Going.all(next.devrex) == nil)
  }

  /// A second press waits until the sign of the first is gone: by then the server may be another.
  @Test(.timeLimit(.minutes(1))) func aPressThatWaitedIsNotForTheNextServer() async throws {
    let hand = try await Hand.connected()
    await hand.world.behave(.slow(.milliseconds(200)))
    #expect(await hand.devrex.press(.here(session: "list")).isDone)
    let second = Task { await hand.devrex.press(.here(session: "list")) }
    try await Task.sleep(for: .milliseconds(20))
    #expect(hand.devrex.isAtWork(.here(session: "list")))
    await hand.world.behave(.well)
    let (account, about) = try other()
    #expect(await hand.devrex.enter(account, about))
    #expect(await second.value == .signedOut)
    #expect(await hand.count("POST sessions/list/wait/here") == 1)
  }

  @Test(.timeLimit(.minutes(1))) func aWakeOfYesterdayBeginsNothing() async throws {
    let hand = try await Hand.connected(.long)
    #expect(await eventually { Going.all(hand.devrex)?.first?.what == .wake })
    hand.devrex.sight(false)
    try await Task.sleep(for: .milliseconds(200))
    let world = World()
    await world.behave(.gone)
    let next = Hand(world, vault: hand.vault, folder: hand.folder)
    await next.devrex.start()
    #expect(next.devrex.power?.state == .waking && Going.all(next.devrex) == nil)
  }

  @Test(.timeLimit(.minutes(1))) func asleepItsOldListSaysNothingOfNow() async throws {
    let hand = try await Hand.connected(.asleep)
    #expect(await eventually { hand.devrex.asOf(.sessions) != nil })
    #expect(hand.devrex.sessions?.contains { $0.state == .working } == true)
    #expect(Going.all(hand.devrex) == nil)
  }
}
