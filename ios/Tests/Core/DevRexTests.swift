import Foundation
import Testing
import Wire

@testable import Core

@MainActor @Suite struct DevRexTests {
  @Test(.timeLimit(.minutes(1)), arguments: World.Scene.allCases)
  func everySceneIsReadWhole(scene: World.Scene) async throws {
    let hand = try await Hand.connected(scene)
    for topic in [
      Topic.power, .log, .load, .history, .schedules, .connections, .devices, .passkeys, .tokens,
      .repos,
    ] {
      await hand.devrex.read(topic)
    }
    #expect(hand.devrex.power?.state != .unknown)
    #expect(hand.devrex.devices != nil && hand.devrex.tokens?.first?.isThis == true)
    #expect(hand.devrex.log != nil && hand.devrex.passkeys != nil && hand.devrex.schedules != nil)
  }

  @Test(.timeLimit(.minutes(1))) func whatItSaysOfThingsIsWhatIsThere() async throws {
    let hand = try await Hand.connected()
    let it = hand.devrex
    #expect(it.needs.map(\.id) == ["init", "passkey", "lint"])
    #expect(it.session("passkey")?.quickAnswers == ["30 days", "Until it closes"])
    #expect(it.session("lint")?.quickAnswers == [])
    #expect(it.session("list")?.preview.first?.first == .init(text: "$", tone: .dim))
    await it.read(.load)
    #expect(it.load?.memory == 5 << 30)
    #expect(it.load?.room == 2 && it.load?.keeping.first?.isLeftover == true)
    await it.read(.artifact("passkey"))
    let plan = try #require(it.artifact("passkey"))
    #expect(plan.elements.first?.what == .heading(1, "Passkey sign-in plan"))
    #expect(plan.versions.count == 3 && plan.markdown.hasPrefix("# Passkey"))
    #expect(it.artifactID(named: "sign-in rules") == "rules")
    await it.read(.version(artifact: "passkey", 1))
    #expect(it.version(1, of: "passkey")!.elements.count < plan.elements.count)
    await it.read(.changes(session: "list"))
    #expect(it.changes("list")?.files.first?.lines.contains { $0.what == .added } == true)
    await it.read(.screens(session: "list"))
    let shot = try #require(it.screens("list")?.list.first { $0.before != nil })
    #expect(await it.picture(shot.source)?.count ?? 0 > 1000)
    #expect(await it.picture("https://elsewhere.example.com/api/v1/shots/a/b.png") == nil)
    await it.read(.closing(session: "passkey"))
    #expect(it.closing("passkey")?.losesSomething == true)
    await it.read(.branches(repo: "devbox"))
    #expect(it.branches("devbox")?.first == "main")
    await it.read(.helper(session: "list", "u1"))
    #expect(it.helper("u1", of: "list")?.count == 4 || it.helper("u1", of: "list")?.count == 3)
    #expect(await it.search("firewalld") == ["h3"])
    #expect(await it.find("list", in: "list")?.isEmpty == false)
    #expect(await it.find("nothing like it", in: "list") == [])
  }

  @Test(.timeLimit(.minutes(1))) func whatChangesElsewhereIsHere() async throws {
    let hand = try await Hand.connected(.calm)
    hand.look(.changes(session: "list"))
    #expect(await eventually { hand.devrex.changes("list") != nil })
    await hand.world.asks("Which colour?", ["Mint", "Coral"], in: "gateway")
    #expect(await eventually { hand.devrex.session("gateway")?.state == .asking })
    #expect(
      hand.news.contains { if case .asks(let it) = $0 { it.id == "gateway" } else { false } })
    let before = await hand.count("GET sessions/list/changes")
    await hand.world.change(session: "list", ["status": "Pushing"])
    #expect(await eventually { await hand.count("GET sessions/list/changes") > before })
    #expect(hand.devrex.session("list")?.status == "Pushing")
    await hand.world.change(session: "list", ["state": "idle"])
    #expect(
      await eventually {
        hand.news.contains { if case .finished(let it) = $0 { it.id == "list" } else { false } }
      })
  }

  /// Only a person wakes devbox.
  @Test(.timeLimit(.minutes(1))) func nothingButAPressWakesIt() async throws {
    let hand = try await Hand.connected(.asleep)
    let it = hand.devrex
    for topic in [Topic.load, .artifacts, .history, .artifact("passkey"), .repos] {
      hand.look(topic)
    }
    let chat = it.chat("list")
    _ = hand.opens(chat)
    it.terminal("code").resize(.init(columns: 80, rows: 24))
    it.sight(false)
    it.sight(true)
    it.tryNow()
    await hand.world.cut()
    #expect(await eventually { it.missing(.artifact("passkey")) == .asleep })
    try await Task.sleep(for: .milliseconds(300))
    #expect(await !hand.world.asked.contains { $0.hasPrefix("POST") })
    #expect(await eventually { await hand.count("PATCH settings") == 1 })
    #expect(it.power?.isAway == true && it.asOf(.sessions) != nil && it.sessions?.isEmpty == false)
    #expect(it.asOf(.power) == nil)
    #expect(await it.press(.stop(session: "list")) == .asleep)

    #expect(await it.press(.wake).isDone)
    #expect(await eventually { it.power?.state == .waking })
    #expect(await eventually { it.power?.state == .awake })
    #expect(hand.news.contains(.awake))
    #expect(await eventually { it.asOf(.sessions) == nil && it.artifact("passkey") != nil })
    #expect(await eventually { chat.items?.isEmpty == false })
  }

  @Test(.timeLimit(.minutes(1))) func aSleepIsCalledOffByItsTime() async throws {
    let hand = try await Hand.connected(.warns)
    let sleeps = try #require(hand.devrex.power?.sleeps)
    let other = await hand.devrex.press(.stay(sleeps + 5))
    #expect(other.answer?.wasKept == false)
    #expect(hand.devrex.power?.sleeps == sleeps)
    let it = await hand.devrex.press(.stay(sleeps))
    #expect(it.answer?.wasKept == true)
    #expect(hand.devrex.power?.sleeps == nil)
    #expect(await hand.devrex.press(.sleep).isDone)
    #expect(await eventually { hand.devrex.power?.state == .asleep })
  }

  @Test(.timeLimit(.minutes(1))) func anAnswerGoesThroughAndTheCardGoes() async throws {
    let hand = try await Hand.connected()
    let it = hand.devrex
    let deed = Deed.answer(session: "passkey", ask: "q1", [["30 days"]])
    async let first = it.press(deed)
    async let second = it.press(deed)
    let both = await [first, second]
    #expect(both.contains { $0.isDone } && both.contains(.busy))
    #expect(it.session("passkey")?.state == .working && it.session("passkey")?.ask == nil)
    #expect(await hand.count("POST sessions/passkey/answer") == 1)
    #expect(
      await it.press(.answer(session: "init", ask: "old", [["x"]]))
        == .refused("It does not ask that any more."))
  }

  @Test(.timeLimit(.minutes(1))) func aSwitchThatIsRefusedGoesBack() async throws {
    let hand = try await Hand.connected()
    let it = hand.devrex
    for topic in [Topic.schedules, .artifact("passkey")] {
      hand.look(topic)
      await it.read(topic)
    }
    var schedule = try #require(it.schedules?.first)
    schedule.isOn = false
    await hand.world.behave(.refuses("Not now."))
    let element = try #require(
      it.artifact("passkey")?.elements.first {
        if case .task(_, false) = $0.what { true } else { false }
      })
    let (pins, settings) = (it.artifacts, it.settings)
    #expect(await it.press(.schedule(schedule)) == .refused("Not now."))
    #expect(await it.press(.pin("rules", true)) == .refused("Not now."))
    #expect(await it.press(.look(.day)) == .refused("Not now."))
    #expect(
      await it.press(.tick(artifact: "passkey", element: element.id, true)) == .refused("Not now."))
    #expect(it.schedules?.first?.isOn == true && it.artifacts == pins && it.settings == settings)
    #expect(it.artifact("passkey")?.elements.first { $0.id == element.id } == element)

    await hand.world.behave(.well)
    #expect(await it.press(.schedule(schedule)).isDone)
    #expect(await it.press(.pin("rules", true)).isDone)
    #expect(await it.press(.look(.day)).isDone)
    #expect(await it.press(.tick(artifact: "passkey", element: element.id, true)).isDone)
    #expect(it.schedules?.first?.isOn == false && it.settings?.look == .day)
    #expect(it.artifacts?.list.first { $0.id == "rules" }?.isPinned == true)
    #expect(it.artifact("passkey")?.elements.first { $0.id == element.id } != element)
  }

  /// While a switch is on its way, what the server said before does not turn it back for a moment.
  @Test(.timeLimit(.minutes(1))) func aSwitchDoesNotFlicker() async throws {
    let hand = try await Hand.connected()
    await hand.world.behave(.slow(.milliseconds(60)))
    let press = Task { await hand.devrex.press(.look(.night)) }
    #expect(await eventually { hand.devrex.settings?.look == .night })
    for _ in 0..<8 {
      await hand.world.tells("settings", ["settings"])
      try await Task.sleep(for: .milliseconds(10))
      #expect(hand.devrex.settings?.look == .night)
    }
    #expect(await press.value.isDone)
    #expect(hand.devrex.settings?.look == .night)
  }

  @Test(.timeLimit(.minutes(1))) func everyDeedHasItsPlaceOnTheServer() async throws {
    let hand = try await Hand.connected()
    let it = hand.devrex
    let code = World.passcode
    let made = await it.press(.newArtifact(title: "A plan"))
    let id = try #require(made.answer?.id)
    #expect(it.artifacts?.list.contains { $0.id == id } == true)
    let begun = await it.press(.start(Start(agent: .codex, text: "Do it", repo: "feed")))
    let new = try #require(begun.answer?.id)
    #expect(it.session(new)?.agent == .codex)
    let deeds: [Deed] = [
      .renameArtifact(id, "Another"), .hold(artifact: id, element: "b1", true),
      .edit(artifact: id, element: "b1", markdown: "# Another"),
      .hold(artifact: id, element: "b1", false),
      .comment(artifact: id, element: "b1", id: "c1", words: "Another", "Why?"),
      .reply(artifact: id, comment: "c1", "Because"), .sendComments(artifact: id, to: new),
      .dropComment(artifact: id, "c1"), .restoreVersion(artifact: id, 1), .deleteArtifact(id),
      .restoreArtifact(id), .rename(session: new, "Better"), .stop(session: new),
      .model(session: new, model: "GPT-5.5", effort: "Low"), .here(session: new),
      .takeScreens(session: new),
      .noteOnScreen(session: new, shot: "today-phone-day", id: "n1", x: 0.5, y: 0.25, "Larger"),
      .sendNotes(session: new), .close(session: new), .resume(session: "h1"),
      .schedule(Schedule(agent: .claude, title: "New", text: "Look")), .runSchedule("sc1"),
      .deleteSchedule("sc2"), .stopKeeper("k1"), .keep("k2"), .stopRest,
      .rings([.needs: .now, .power: .off, .system: .batched]), .startWith(.codex), .startWith(nil),
      .models([.claude: "claude-sonnet-5-6"]), .efforts([.claude: "Low"]),
      .keys(["esc", "tab"]), .zone("Europe/London"), .syncRepos, .signIn(.opencode),
      .signInSays(.opencode, "sub"), .endSignIn(.opencode),
      .connect(address: "https://mcp.example.com/"), .signInTo(link: "sentry"),
      .removeLink("linear"),
      .ring(
        RingAddress(endpoint: "https://ci.example.com/x", p256dh: "k", auth: "a", wants: [.needs])),
      .testRing, .hush("https://ci.example.com/x"), .checkPasscode, .makeToken("Watch"),
      .stopToken("t1"), .addDevice, .signOutDevice("d2"), .removePasskey("p1"), .signOutEverywhere,
      .changePasscode(to: "1234567"),
    ]
    for deed in deeds {
      if deed.asksPasscode { #expect(await it.press(deed) == .needsPasscode) }
      let outcome = await it.press(deed, passcode: code)
      #expect(outcome.isDone, "\(deed): \(outcome)")
    }
    #expect(it.settings?.ring(.power) == .off && it.settings?.digits == 7)
    #expect(it.artifacts?.list.first { $0.id == id }?.title == "Another")
    #expect(await it.press(.testRing) == .refused("Notifications are not on for this device."))
    #expect(await !hand.world.asked.contains { $0.contains(code) })
    #expect(await it.press(.signOutHere, passcode: "1234567").isDone)
    #expect(it.stage == .connect && Account.kept(in: hand.vault) == nil)
  }

  @Test(.timeLimit(.minutes(1))) func thePasscodeIsTypedForEachAndCounted() async throws {
    let hand = try await Hand.connected()
    let it = hand.devrex
    let made = await it.press(.makeToken("Watch"), passcode: World.passcode)
    #expect(
      made.answer?.token == "dr_FAKE3xQ8mWk2" && made.answer?.url == "https://devrex.example.com")
    #expect(!"\(made)".contains("FAKE") && !"\(Deed.changePasscode(to: "999999"))".contains("999"))
    #expect(it.tokens?.contains { $0.name == "Watch" } == true)
    for _ in 0..<5 {
      #expect(await it.press(.addDevice, passcode: "000000") == .wrongPasscode)
    }
    guard case .wait(let until) = await it.press(.addDevice, passcode: World.passcode) else {
      Issue.record("it did not wait")
      return
    }
    #expect(until > Date() + 20 && it.stage == .open)
    await hand.world.changeAbout(["proof": nil])
    await hand.world.cut()
    #expect(await eventually { it.about?.takesPasscode == false })
    let before = await hand.count("POST tokens")
    #expect(await it.press(.makeToken("Old"), passcode: World.passcode) == .older)
    #expect(await hand.count("POST tokens") == before)
  }

  /// A token that was made and whose answer was lost is there, and is not made again.
  @Test(.timeLimit(.minutes(1))) func aLostAnswerIsNotSentAgain() async throws {
    let hand = try await Hand.connected()
    await hand.world.behave(.mute)
    #expect(await hand.devrex.press(.makeToken("Watch"), passcode: World.passcode) == .unsure)
    #expect(await hand.count("POST tokens") == 1)
    #expect(hand.devrex.tokens?.contains { $0.name == "Watch" } == true)
  }

  @Test(.timeLimit(.minutes(1))) func withoutSignalNothingIsSentAndAllStays() async throws {
    let hand = try await Hand.connected()
    let it = hand.devrex
    await hand.world.behave(.noSignal)
    it.signal(false)
    #expect(await eventually { it.isOld && it.reach == .noSignal })
    let sent = await hand.world.asked.count
    #expect(await it.press(.sleep) == .noSignal)
    #expect(await hand.world.asked.count { $0.hasPrefix("POST") } == 0 && sent > 0)
    #expect(it.sessions?.isEmpty == false && !it.canAsk && it.oldSince != nil)
    await it.read(.changes(session: "list"))
    #expect(it.missing(.changes(session: "list")) == .noSignal)
    await hand.world.behave(.well)
    it.signal(true)
    #expect(await eventually { !it.isOld && it.canAsk && hand.news.contains(.back) })
    #expect(await eventually { it.changes("list") != nil })
  }

  @Test(.timeLimit(.minutes(1))) func theNextStartShowsWhatWasLastThere() async throws {
    let hand = try await Hand.connected()
    await hand.devrex.read(.history)
    let chat = hand.devrex.chat("list")
    let page = hand.opens(chat)
    #expect(await eventually { chat.items?.isEmpty == false })
    hand.devrex.drafts[Drafts.message("list")] = "half a thought"
    hand.devrex.drafts.write()
    page.cancel()
    try await Task.sleep(for: .milliseconds(300))
    hand.devrex.sight(false)
    try await Task.sleep(for: .milliseconds(300))

    let world = World(.home)
    await world.behave(.gone)
    let next = Hand(world, vault: hand.vault, folder: hand.folder)
    await next.devrex.start()
    #expect(next.devrex.stage == .open)
    #expect(next.devrex.sessions == hand.devrex.sessions)
    #expect(next.devrex.drafts[Drafts.message("list")] == "half a thought")
    #expect(await eventually { next.devrex.isOld && next.devrex.reach == .notAnswering })
    next.look(.history)
    #expect(await eventually { next.devrex.history?.count == 4 })
    let old = next.devrex.chat("list")
    _ = next.opens(old)
    #expect(await eventually { old.items == chat.items && old.models == chat.models })
  }

  @Test(.timeLimit(.minutes(1))) func aStoppedTokenLeavesNothing() async throws {
    let hand = try await Hand.connected()
    await hand.world.stopToken()
    #expect(await eventually { hand.devrex.stage == .connect })
    #expect(hand.news.contains(.closedTheDoor) && hand.devrex.sessions == nil)
    #expect(Account.kept(in: hand.vault) == nil && Glance.kept(in: hand.vault) == nil)
    let next = Hand(World(), vault: hand.vault, folder: hand.folder)
    await next.devrex.start()
    #expect(next.devrex.stage == .connect)
    #expect(await hand.devrex.press(.wake) == .signedOut)
  }

  @Test(.timeLimit(.minutes(1))) func nobodyThereAtTheFirstStartIsSaid() async throws {
    let hand = Hand(World())
    await hand.world.behave(.gone)
    Account(address: try Address(typed: World.address), token: World.token).keep(in: hand.vault)
    await hand.devrex.start()
    #expect(hand.devrex.stage == .reading)
    #expect(await eventually { hand.devrex.stage == .nothing })
    await hand.world.behave(.well)
    #expect(await eventually { hand.devrex.stage == .open })
  }

  /// Back after a moment it hears what it missed; after long it reads everything again.
  @Test(.timeLimit(.minutes(1))) func theLineGoesOnWhereItWas() async throws {
    let hand = try await Hand.connected()
    await hand.world.cut()
    await hand.world.change(session: "code", ["status": "Busy"])
    #expect(await eventually { hand.devrex.session("code")?.status == "Busy" })
    #expect(await eventually { await hand.world.asked.contains { $0.hasPrefix("GET live after") } })
    #expect(await eventually { hand.devrex.reach == .fine })
    await hand.world.cut()
    await hand.world.forgetEvents()
    let before = await hand.count("GET settings")
    #expect(await eventually { await hand.count("GET settings") > before })
  }

  @Test(.timeLimit(.minutes(1))) func theServerHearsWhatIsOpen() async throws {
    let hand = try await Hand.connected()
    hand.devrex.shows(page: Route.session("list").page)
    #expect(await eventually { await hand.world.looks == "/sessions/list" })
    hand.devrex.sight(false)
    #expect(await eventually { await hand.world.looks == "" })
  }

  @Test(.timeLimit(.minutes(1))) func anArtifactThatIsWrittenInShinesAndIsReadAgain() async throws {
    let hand = try await Hand.connected()
    hand.look(.artifact("passkey"))
    #expect(await eventually { hand.devrex.artifact("passkey") != nil })
    let old = try #require(hand.devrex.artifact("passkey"))
    let element = try #require(
      old.elements.first { if case .paragraph = $0.what { true } else { false } })
    _ = await hand.devrex.press(
      .edit(artifact: "passkey", element: element.id, markdown: element.words + " Always."))
    let new = try #require(hand.devrex.artifact("passkey"))
    #expect(hand.devrex.stirred["passkey"] != nil)
    #expect(new.changes(since: old).changed[element.id]?.parts.last?.what == .new)
    _ = await hand.devrex.press(.deleteArtifact("passkey"))
    #expect(await eventually { hand.devrex.missing(.artifact("passkey")) == .gone })
    #expect(hand.devrex.artifact("passkey") == nil && hand.devrex.artifacts?.bin.count == 1)
  }

  @Test(.timeLimit(.minutes(1))) func anUploadIsTakenOrSaysWhyNot() async throws {
    let hand = try await Hand.connected()
    #expect(await hand.devrex.upload(Data("x".utf8), name: "a b.png") == .taken("0a1b2c3d-a b.png"))
    await hand.world.behave(.refuses("Files up to 50 MB can be sent."))
    #expect(
      await hand.devrex.upload(Data("x".utf8), name: "b") == .not("Files up to 50 MB can be sent."))
  }

  @Test(.timeLimit(.minutes(1))) func aWidgetReadsAndPressesByItself() async throws {
    let hand = try await Hand.connected()
    let kept = try #require(Glance.kept(in: hand.vault))
    #expect(kept.needs.count == 3 && kept.needs.first?.answers.count == 2)
    let deed = try #require(kept.needs.first { $0.id == "passkey" }?.answer("30 days"))
    #expect(await Glance.press(deed, in: hand.vault, transport: hand.world).isDone)
    #expect(await Glance.press(.addDevice, in: hand.vault, transport: hand.world) == .needsPasscode)
    let new = await Glance.read(in: hand.vault, transport: hand.world)
    #expect(new?.needs.contains { $0.id == "passkey" } == false && new?.memory == 5 << 30)
    await hand.world.behave(.gone)
    #expect(await Glance.read(in: hand.vault, transport: hand.world) == new)
  }

  @Test(.timeLimit(.minutes(1))) func signingInToAnAgentGoesStepByStep() async throws {
    let hand = try await Hand.connected()
    let it = hand.devrex
    hand.look(.signingIn(.opencode))
    _ = await it.press(.signIn(.opencode))
    #expect(await eventually { it.signingIn(.opencode)?.step == .choose })
    _ = await it.press(.signInSays(.opencode, "sub"))
    #expect(await eventually { it.signingIn(.opencode)?.isSecret == true })
    _ = await it.press(.signInSays(.opencode, "FAKE"))
    #expect(await eventually { it.signingIn(.opencode)?.step == .done })
    #expect(await eventually { it.agents?.last?.isSignedIn == true })
  }

  @Test(.timeLimit(.minutes(1))) func whatGoesOnStandsOnTheLockScreen() async throws {
    let hand = try await Hand.connected()
    #expect(Going.all(hand.devrex)?.map(\.about).contains("session:list") == true)
    let waking = try await Hand.connected(.long)
    let it = try #require(Going.all(waking.devrex)?.first)
    #expect(it.what == .wake && it.done! > 0.4 && waking.devrex.power?.wake?.isLong() == true)
  }
}
