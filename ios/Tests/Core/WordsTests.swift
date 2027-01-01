import Foundation
import Testing
import Wire

@testable import Core

@Suite struct WrittenTests {
  private func shape(_ markdown: String) -> [String] {
    func say(_ it: Block) -> String {
      switch it.what {
      case .heading(let n, let words): "h\(n) \(words.text)"
      case .paragraph(let words, _): "p \(words.text)"
      case .list(let list):
        "list\(list.start.map { " \($0)" } ?? "")["
          + list.items.map {
            ($0.isDone.map { $0 ? "x " : "o " } ?? "") + $0.blocks.map(say).joined(separator: ",")
          }.joined(separator: " | ") + "]"
      case .quote(let all): "quote[" + all.map(say).joined(separator: ",") + "]"
      case .code(let code): "code \(code)"
      case .picture(let it): "picture \(it.source) \(it.says)"
      case .table(let table):
        "table "
          + table.rows.map {
            $0.cells.map { $0.blocks.map(\.text).joined() }.joined(separator: "/")
          }.joined(separator: " ; ")
      case .rule: "rule"
      default: "?"
      }
    }
    return Written(markdown: markdown).blocks.map(say)
  }

  @Test func blocks() {
    #expect(
      shape("# One #\nwords\nmore\n\n***\n> said\n> - a\n") == [
        "h1 One", "p words\nmore", "rule", "quote[p said,list[p a]]",
      ])
    #expect(
      shape("- a\n  - b\n\n    c\n- [x] d\n- [ ] e\n\nend") == [
        "list[p a,list[p b,p c] | x p d | o p e]", "p end",
      ])
    #expect(shape("3. a\n4. b\n   on") == ["list 3[p a | p b\non]"])
    #expect(shape("In 1994. It was.\n1994. no list") == ["p In 1994. It was.\n1994. no list"])
    #expect(
      shape("| a | b |\n|---|--:|\n| `x|y` | 2 |\n| 3 |\nafter") == [
        "table a/b ; x|y/2 ; 3/", "p after",
      ])
    #expect(shape("a | b\nno table") == ["p a | b\nno table"])
    #expect(
      shape("see ![it](/api/v1/artifacts/images/a.png) there") == [
        "p see ", "picture /api/v1/artifacts/images/a.png it", "p  there",
      ])
    #expect(shape("") == [] && shape("\n\n") == [])
  }

  /// Words come one by one: whatever is there already is drawn, and a fence that is not closed is code.
  @Test func halfWrittenIsDrawnAsWhatItWillBe() {
    #expect(shape("```ts\nlet a = 1\n\nlet b") == ["code let a = 1\n\nlet b"])
    #expect(shape("~~~\n```\n~~~") == ["code ```"])
    let whole =
      "## T\n\n- a **b** `c` [d](https://example.com)\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n```\nx\n```\n[[Name]] ~~e~~"
    for end in 0...whole.count { _ = Written(markdown: String(whole.prefix(end))) }
    for mark in ["*", "_", "`", "[", "![", ">", "- ", "|", "~", "<", "[["] {
      _ = Written(markdown: String(repeating: mark, count: 3000))
    }
  }

  @Test func aLine() {
    func runs(_ text: String) -> [String] {
      Markdown.runs(text).map { run in
        let link: String =
          switch run.link {
          case .away(let url): "->\(url.absoluteString)"
          case .artifact(let name): "->[[\(name)]]"
          default: ""
          }
        return "\(run.style.rawValue):\(run.text)\(link)"
      }
    }
    #expect(runs("a **b *c*** d") == ["0:a ", "1:b ", "3:c", "0: d"])
    #expect(runs("snake_case_name and _it_") == ["0:snake_case_name and ", "2:it"])
    #expect(runs("2 * 3 * 4") == ["0:2 * 3 * 4"])
    #expect(runs("``a`b`` `c*d*`") == ["16:a`b", "0: ", "16:c*d*"])
    #expect(runs("~~no~~ \\*yes\\*") == ["8:no", "0: *yes*"])
    #expect(
      runs("[**x** y](https://example.com/a_(b)) z") == [
        "1:x->https://example.com/a_(b)", "0: y->https://example.com/a_(b)", "0: z",
      ])
    #expect(
      runs("see https://example.com/a. Then") == [
        "0:see ", "0:https://example.com/a->https://example.com/a", "0:. Then",
      ])
    #expect(
      runs("[[Sign-in rules]], [x](javascript:alert(1))") == [
        "0:Sign-in rules->[[Sign-in rules]]", "0:, x",
      ])
    #expect(runs("**not ended") == ["0:**not ended"])
  }

  @Test func whatChangedIsSaidWordByWord() {
    let it = Compared("three tries, then an hour", "five tries, then an hour")
    #expect(it.parts.map(\.text) == ["three", "five", " tries, then an hour"])
    #expect(it.parts.map(\.what) == [.gone, .new, .same])
    #expect(Compared("same here", "same here").isSame)
    for (a, b) in [("", "a b"), ("a b c d", "b d e"), ("x", "")] {
      let parts = Compared(a, b).parts
      #expect(parts.filter { $0.what != .new }.map(\.text).joined() == a)
      #expect(parts.filter { $0.what != .gone }.map(\.text).joined() == b)
    }
  }

  @Test func htmlIsRead() {
    #expect(Written(html: "<p>a <b>b</b></p><script>x</script>").blocks.map(\.text) == ["a b"])
  }
}

@Suite struct SayTests {
  private let zone = TimeZone(identifier: "UTC")!
  private let now = Date(timeIntervalSince1970: 1_798_153_800)  // Thursday 24 December 2026, 23:10

  @Test func times() {
    #expect(Say.span(65 * 60) == "1 h 5 min" && Say.span(3600) == "1 h" && Say.span(12) == "12 s")
    #expect(Say.took(0.42) == "0.4 s" && Say.took(112) == "1 min")
    #expect(
      Say.ago(now - 30, now, zone: zone) == "now"
        && Say.when(now - 30, now, zone: zone) == "just now")
    #expect(Say.when(now - 125, now, zone: zone) == "2 min ago")
    #expect(Say.ago(now - 86_400, now, zone: zone) == "yesterday")
    #expect(Say.when(now - 3 * 86_400, now, zone: zone) == "on Monday")
    #expect(Say.day(now - 20 * 86_400, now, zone: zone) == "4 Dec")
    #expect(Say.clock(now, zone: zone) == "23:10" && Say.countdown(23.2) == "0:24")
  }
  @Test func numbers() {
    #expect(Say.size(1_181_116_006) == "1.1 GiB" && Say.size(775_946_240) == "740 MiB")
    #expect(Say.tokens(212_000) == "212k" && Say.needs(1) == "1 thing needs you")
    #expect(
      Say.repeats(Schedule(agent: .claude, repeats: .weekly, at: "03:00", day: 1))
        == "Mondays at 03:00")
  }
  @Test func everyOutcomeHasItsWords() {
    for it: Outcome in [
      .unsure, .refused("No."), .gone, .asleep, .wrongPasscode, .wait(until: now), .noPasscode,
      .older, .noSignal, .notAnswering, .signedOut,
    ] { #expect(Say.sentence(it)?.title.isEmpty == false) }
    #expect(Say.sentence(.busy) == nil)
  }
}

@Suite struct RouteTests {
  @Test func everyPageIsFoundByItsAddress() {
    let all: [Route] =
      [
        .home, .devbox(sleeps: nil), .sessions, .scheduled, .session("a b"), .changes(session: "a"),
        .screens(session: "a", shot: nil), .screens(session: "a", shot: "b"), .artifacts,
        .artifact("x"), .artifactNamed("Sign-in rules"), .history, .settings(nil),
      ] + Route.Setting.allCases.map { .settings($0) }
    for it in all { #expect(Route(it.page) == it) }
    #expect(Route("https://devrex.example.com/sessions/a") == .session("a"))
    #expect(
      Route("/devbox?sleeps=1798153800000")
        == .devbox(sleeps: Date(timeIntervalSince1970: 1_798_153_800)))
    #expect(Route("/elsewhere") == .nowhere && Route("/settings/nothing") == .nowhere)
  }
}

@Suite struct DoorTests {
  private func door(_ manner: World.Manner = .well, _ about: [String: JSON?] = [:]) async -> Door {
    let world = World()
    await world.behave(manner)
    await world.changeAbout(about)
    return Door(transport: world)
  }
  private func says(_ door: Door, _ typed: String = World.address) async -> String {
    do throws(Door.No) {
      _ = try await door.look(at: typed)
      return ""
    } catch { return error.words }
  }

  @Test func theAddressIsLookedAt() async throws {
    #expect(await says(door()) == "")
    #expect(await says(door(), "example") == "That is no address.")
    #expect(await says(door(), "http://devrex.example.com") == "It has to begin with https.")
    #expect(await says(door(.gone)) == "No DevRex answers there.")
    #expect(await says(door(.noSignal)) == "No signal.")
    #expect(await says(door(.gate)).contains("in front of DevRex"))
    #expect(await says(door(.well, ["name": "moi"])) == "No DevRex answers there.")
    #expect(await says(door(.well, ["api_version": 2])).contains("newer"))
    let found = try await door(.well, ["configured": false]).look(at: World.address)
    #expect(!found.about.isConfigured)
  }
  @Test func theTokenIsTried() async throws {
    let door = await door()
    let found = try await door.look(at: World.address)
    #expect(try await door.ask(found, token: " Bearer \(World.token) ").token == World.token)
    for (typed, words) in [
      ("abc", "That is not a token of DevRex. They begin with dr_."),
      ("dr_other", "DevRex doesn’t know this token."),
    ] {
      do {
        _ = try await door.ask(found, token: typed)
        Issue.record("it was let in")
      } catch { #expect((error as? Door.No) == Door.No(words: words, isToken: true)) }
    }
    #expect(Door.wrong(token: "dr") == nil && Door.wrong(token: "abc") != nil)
  }
}
