import Foundation
import Testing
import Wire

@testable import Core

/// Against DevRex's own gateway with an invented devbox behind it, never a real one: what it is tried with is in
/// `DEVREX_AT`, `DEVREX_TOKEN` and `DEVREX_PASSCODE`. Without them the invented server alone is tried.
private let asked = ProcessInfo.processInfo.environment
@MainActor
@Suite(.enabled(if: asked["DEVREX_AT"] != nil, "needs a gateway of the tests"), .serialized)
struct RealTests {
  private func connected() async throws -> DevRex {
    #if os(Linux)
      let sockets: any Sockets = PlainSockets()
    #else
      let sockets: any Sockets = NetworkSockets()
    #endif
    let folder = FileManager.default.temporaryDirectory.appendingPathComponent("devrex-\(UUID())")
    let it = DevRex(sockets: sockets, vault: Pocket(), folder: folder)
    let door = Door()
    let found = try await door.look(at: asked["DEVREX_AT"] ?? "")
    let account = try await door.ask(found, token: asked["DEVREX_TOKEN"] ?? "")
    #expect(await it.enter(account, found.about))
    try #require(
      await eventually { it.stage == .open && it.sessions?.count == 1 && it.reach == .fine })
    return it
  }

  @Test(.timeLimit(.minutes(1))) func itIsReadAndChanged() async throws {
    let it = try await connected()
    #expect(it.about?.takesPasscode == true && it.about?.pushKey != nil)
    for topic in [Topic.tokens, .devices, .passkeys, .log, .settings] { await it.read(topic) }
    #expect(it.ownToken?.name == "DevRex on iPhone" && it.devices != nil && it.passkeys != nil)
    #expect(it.log?.first?.what == .slept)
    for deed in [
      Deed.look(.day), .keys(["esc", "tab", "ctrl", "←", "↑", "↓", "→", "|"]), .startWith(.codex),
      .startWith(nil), .rings([.needs: .now, .power: .off, .system: .batched]),
      .models([.claude: "claude-sonnet-5-6"]), .efforts([.claude: "Low"]), .wake, .sleep,
    ] { #expect(await it.press(deed).isDone, "\(deed)") }
    #expect(it.settings?.look == .day && it.settings?.ring(.power) == .off)
    #expect(it.settings?.models[.claude] == "claude-sonnet-5-6" && it.settings?.start == nil)
    let stay = await it.press(.stay(Date(timeIntervalSince1970: 0.007)))
    #expect(stay.answer?.wasKept == true)
    let other = await it.press(.stay(Date(timeIntervalSince1970: 9)))
    #expect(other.answer?.wasKept == false)
    guard case .refused = await it.press(.testRing) else {
      Issue.record("a test went out")
      return
    }
    #expect(await it.upload(Data("x".utf8), name: "a b.png") == .taken("00000000-a b.png"))
  }

  @Test(.timeLimit(.minutes(1))) func itsOwnLinesAreOpened() async throws {
    let it = try await connected()
    let chat = it.chat("x")
    let page = Task { await chat.run() }
    #expect(
      await eventually {
        chat.items?.first?.what == .says("Hi there", isComing: false, isQuiet: false)
      })
    page.cancel()
    let line = it.terminal("x")
    var text = ""
    line.prints = { bytes, _ in text += String(decoding: bytes, as: UTF8.self) }
    line.resize(.init(columns: 52, rows: 30))
    #expect(await eventually { text == "size cols=52&rows=30\r\n" })
    line.type(Data("ls".utf8))
    #expect(await eventually { text.hasSuffix("ls") })
    line.resize(.init(columns: 52, rows: 20))
    #expect(await eventually { line.state == .ended })
  }

  @Test(.timeLimit(.minutes(1))) func whatNeedsThePasscodeIsDoneWithIt() async throws {
    let it = try await connected()
    let code = asked["DEVREX_PASSCODE"] ?? ""
    #expect(await it.press(.makeToken("Watch"), passcode: "000000") == .wrongPasscode)
    #expect(await it.press(.checkPasscode, passcode: code).isDone)
    let made = await it.press(.makeToken("Watch"), passcode: code)
    #expect(made.answer?.token?.hasPrefix("dr_") == true)
    let watch = try #require(it.tokens?.first { $0.name == "Watch" })
    #expect(await it.press(.stopToken(watch.id), passcode: code).isDone)
    #expect(it.tokens?.contains { $0.id == watch.id } == false)
    let added = await it.press(.addDevice, passcode: code)
    #expect(added.answer?.url?.contains("/link/") == true)
    #expect(await it.press(.changePasscode(to: "7654321"), passcode: code).isDone)
    #expect(it.settings?.digits == 7)
    #expect(await it.press(.changePasscode(to: code), passcode: "7654321").isDone)
    #expect(await it.press(.signOutEverywhere, passcode: code).isDone)
    #expect(it.devices == [] && it.stage == .open)
  }

  /// The last: its token is stopped with it.
  @Test(.timeLimit(.minutes(1))) func zSigningOutStopsTheToken() async throws {
    let it = try await connected()
    #expect(await it.press(.signOutHere, passcode: asked["DEVREX_PASSCODE"] ?? "").isDone)
    #expect(it.stage == .connect)
    do {
      let door = Door()
      _ = try await door.ask(
        door.look(at: asked["DEVREX_AT"] ?? ""), token: asked["DEVREX_TOKEN"] ?? "")
      Issue.record("the token goes on")
    } catch {}
  }
}
