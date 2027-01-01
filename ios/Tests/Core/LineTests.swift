import Foundation
import Testing
import Wire

@testable import Core

@MainActor @Suite struct ChatTests {
  private func words(_ chat: ChatLine) -> [String] {
    (chat.items ?? []).compactMap { if case .says(let it, _, _) = $0.what { it } else { nil } }
  }

  @Test(.timeLimit(.minutes(1))) func itIsReadAndGoesOn() async throws {
    let hand = try await Hand.connected(.calm)
    let chat = hand.devrex.chat("list")
    _ = hand.opens(chat)
    #expect(await eventually { chat.state == .open && chat.items?.count == 5 })
    #expect(chat.todos.count == 4 && chat.models.count == 3 && chat.model == "Opus 5.6")
    guard case .tools(let tools) = chat.items?[2].what else {
      Issue.record("no tools")
      return
    }
    #expect(tools.allSatisfy { $0.state == .done } && tools[1].opens)
    await hand.world.says("One word after the other.", in: "list", id: "x1")
    #expect(await eventually { self.words(chat).last == "One word after the other." })
    guard case .says(_, let isComing, _) = chat.items?.last?.what else { return }
    #expect(!isComing)
  }

  @Test(.timeLimit(.minutes(1))) func aMessageIsThereAtOnceAndIsSaidOnce() async throws {
    let hand = try await Hand.connected()
    let chat = hand.devrex.chat("list")
    _ = hand.opens(chat)
    #expect(await eventually { chat.state == .open })
    await hand.world.behave(.slow(.milliseconds(80)))
    let sending = Task { await chat.send("Go on", images: ["0a1b2c3d-a.png"]) }
    #expect(
      await eventually {
        chat.items?.last?.what == .you("Go on", images: ["/api/v1/uploads/0a1b2c3d-a.png"])
      })
    #expect(chat.sending.values.contains(.going))
    #expect(await sending.value.isDone)
    #expect(chat.sending.isEmpty)
    #expect(await eventually { self.words(chat).last?.hasPrefix("I have read it") == true })
    #expect(chat.items?.count { if case .you("Go on", _) = $0.what { true } else { false } } == 1)
    #expect(await hand.world.messages == ["Go on"])
  }

  /// Its answer is lost: it is sent again under its id, and the agent hears it once.
  @Test(.timeLimit(.minutes(1))) func aLostAnswerSaysNothingTwice() async throws {
    let hand = try await Hand.connected()
    let chat = hand.devrex.chat("code")
    _ = hand.opens(chat)
    #expect(await eventually { chat.state == .open })
    await hand.world.behave(.mute)
    _ = await chat.send("Once")
    await hand.world.behave(.well)
    for id in chat.sending.keys { await chat.sendAgain(id) }
    #expect(await hand.world.messages == ["Once"])
    #expect(await eventually { chat.sending.isEmpty })
    #expect(chat.items?.count { if case .you("Once", _) = $0.what { true } else { false } } == 1)
  }

  @Test(.timeLimit(.minutes(1))) func oneThatWasRefusedCanBeTakenBack() async throws {
    let hand = try await Hand.connected()
    let chat = hand.devrex.chat("list")
    _ = hand.opens(chat)
    #expect(await eventually { chat.state == .open })
    await hand.world.behave(.refuses("Its agent ended."))
    #expect(await chat.send("Lost") == .refused("Its agent ended."))
    let (id, how) = try #require(chat.sending.first)
    #expect(how == .failed(.refused("Its agent ended.")))
    #expect(chat.takeBack(id)?.text == "Lost" && chat.sending.isEmpty)
    #expect(chat.items?.contains { $0.id == id } == false)
  }

  @Test(.timeLimit(.minutes(1))) func itComesBackAndKeepsWhatItHad() async throws {
    let hand = try await Hand.connected()
    let chat = hand.devrex.chat("list")
    let page = hand.opens(chat)
    #expect(await eventually { chat.state == .open })
    let had = chat.items
    await hand.world.cut()
    #expect(await eventually { chat.state == .lost })
    #expect(chat.items == had)
    #expect(await eventually { chat.state == .open })
    page.cancel()
    #expect(await eventually { chat.state == .open })
    hand.devrex.chat("list").close()
    #expect(chat.state == .closed && hand.devrex.chat("list") === chat)
  }

  @Test(
    .timeLimit(.minutes(1)),
    arguments: [
      World.Scene.helpers, .screens, .machine, .queue, .dead, .interrupted, .choices, .retry,
    ])
  func everyMomentOfAChatIsRead(scene: World.Scene) async throws {
    let hand = try await Hand.connected(scene)
    let chat = hand.devrex.chat("saved")
    _ = hand.opens(chat)
    #expect(await eventually { chat.state == .open })
    let items = chat.items ?? []
    func has(_ of: (Item.What) -> Bool) -> Bool { items.contains { of($0.what) } }
    switch scene {
    case .helpers: #expect(has { if case .helpers(let all) = $0 { all.count == 3 } else { false } })
    case .screens:
      #expect(has { if case .screens(16, 2, let first) = $0 { !first.isEmpty } else { false } })
    case .machine: #expect(chat.machine?.state == .up)
    case .queue:
      #expect(chat.machine?.canRunHere == true)
      #expect(await hand.devrex.press(.here(session: "saved")).isDone)
      #expect(await eventually { chat.machine == nil })
    case .dead: #expect(has { if case .ended(.claude, _, _) = $0 { true } else { false } })
    case .interrupted: #expect(has { if case .note(_, true) = $0 { true } else { false } })
    case .choices:
      let ask = try #require(hand.devrex.session("saved")?.ask)
      #expect(ask.questions.count == 2 && ask.questions[0].isMany)
      let deed = Deed.answer(
        session: "saved", ask: ask.id, [["A computer", "A tablet"], ["My own words"]])
      #expect(await hand.devrex.press(deed).isDone)
      #expect(
        await eventually {
          chat.items?.contains { if case .asks = $0.what { true } else { false } } == false
        })
    default:
      #expect(has { if case .tools(let all) = $0 { all[0].state == .failed } else { false } })
    }
  }

  @Test(.timeLimit(.minutes(1))) func anotherModelIsThereAtOnceOrGoesBack() async throws {
    let hand = try await Hand.connected()
    let chat = hand.devrex.chat("list")
    _ = hand.opens(chat)
    #expect(await eventually { chat.state == .open })
    await hand.world.behave(.refuses("Not now."))
    #expect(await chat.choose(model: "Haiku 5.5", effort: "") == .refused("Not now."))
    #expect(chat.model == "Opus 5.6" && chat.effort == "High")
    await hand.world.behave(.well)
    #expect(await chat.choose(model: "Sonnet 5.6", effort: "Low").isDone)
    #expect(chat.model == "Sonnet 5.6")
  }
}

@MainActor @Suite struct TerminalTests {
  @MainActor final class Screen {
    var text = ""
    var anew = 0
    init(_ line: Line) {
      line.prints = { [weak self] bytes, anew in
        guard let self else { return }
        if anew {
          self.text = ""
          self.anew += 1
        }
        self.text += String(decoding: bytes, as: UTF8.self)
      }
    }
  }

  @Test(.timeLimit(.minutes(1))) func aShellIsDrawnTypedInAndEnds() async throws {
    let hand = try await Hand.connected()
    let line = hand.devrex.terminal("code")
    let screen = Screen(line)
    #expect(!line.type(Data("early".utf8)))
    line.resize(.init(columns: 52, rows: 30))
    #expect(await eventually { line.state == .open && screen.text.contains("412 passed") })
    #expect(screen.anew == 1 && !screen.text.utf8.contains(1))
    line.type(Data("ls\r".utf8))
    #expect(await eventually { screen.text.contains("ls: done") })
    for rows in 20..<30 { line.resize(.init(columns: 52, rows: rows)) }
    #expect(await eventually { await hand.count("SIZE {\"size\":[52,29]}") == 1 })
    #expect(await hand.world.asked.count { $0.hasPrefix("SIZE") } == 1)
    line.type(Data("exit\r".utf8))
    #expect(await eventually { line.state == .ended })
    line.again()
    try await Task.sleep(for: .milliseconds(60))
    #expect(line.state == .ended && !line.type(Data("x".utf8)))
  }

  @Test(.timeLimit(.minutes(1))) func itComesBackDrawnAnew() async throws {
    let hand = try await Hand.connected()
    let line = hand.devrex.terminal("code")
    let screen = Screen(line)
    line.resize(.init(columns: 80, rows: 24))
    #expect(await eventually { line.state == .open })
    await hand.world.cut()
    #expect(await eventually { screen.anew == 2 && line.state == .open })
    #expect(hand.devrex.terminal("code") === line)
    hand.devrex.leaveTerminal("code")
    #expect(line.state == .closed && hand.devrex.terminal("code") !== line)
  }
}
