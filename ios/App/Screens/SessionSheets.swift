import Core
import SwiftUI

/// What closing a session would lose, before it is closed.
struct ClosingSheet: View {
  let session: Session
  @Environment(Desk.self) private var desk
  var body: some View {
    let dev = desk.dev
    let topic = Topic.closing(session: session.id)
    let isShell = session.agent == .terminal
    Titled("Close \(session.title)?")
    if isShell {
      Text("What runs in it stops.").face(15).foregroundStyle(Ink.quiet).padding(.bottom, 16)
      keys(loses: false)
    } else if let it = dev.closing(session.id) {
      Rows {
        if it.losesSomething {
          Fact(
            .warn, Self.lost(it) + " are lost",
            "They aren’t on GitHub. Closing deletes them for good.", ink: Ink.coral)
        } else {
          Fact(.tick, "Everything is on GitHub", it.branch, ink: Ink.mint)
        }
        if let repo = it.repo {
          Fact(
            .branch, "Its copy of the repo and its branch go",
            [repo, it.branch].compactMap(\.self).joined(separator: ", "))
        }
        if !it.started.isEmpty {
          Fact(.cloud, "What it started stops", Told.list(it.started))
        }
        Fact(.history, "Its transcript stays 7 days, its summary for good", "In History")
      }
      .padding(.bottom, 16)
      keys(loses: it.losesSomething)
    } else if let missing = dev.missing(topic) {
      if missing == .gone {
        Text("It is closed already.").face(15).foregroundStyle(Ink.quiet).padding(.bottom, 16)
      } else {
        Text("devbox did not say what would be lost. Try again in a moment.").face(15)
          .foregroundStyle(Ink.quiet).padding(.bottom, 16)
      }
      Key("Stay", .plain, .wide) { desk.closes() }
    } else {
      HStack(spacing: 10) {
        Eyes(.work)
        Text("Looking at what would be lost").face(15).foregroundStyle(Ink.quiet)
      }
      .padding(.bottom, 20)
      Key("Stay", .plain, .wide) { desk.closes() }
    }
    Color.clear.frame(height: 0)
      .task { if !isShell { await dev.look(topic) } }
  }

  private func keys(loses: Bool) -> some View {
    VStack(spacing: 9) {
      Key(
        loses ? "Close and lose them" : "Close", loses ? .red : .main, .wide,
        of: .close(session: session.id)
      ) {
        Task {
          guard await desk.does(.close(session: session.id)) != nil else { return }
          desk.finishes()
          if desk.top.place.tab == .sessions, desk.leaves.count > 1 { desk.turn(to: .sessions) }
          desk.done(
            "\(session.title) is closed", session.agent == .terminal ? nil : "It stands in History."
          )
        }
      }
      Key("Stay", .plain, .wide) { desk.closes() }
    }
  }
  private static func lost(_ it: Closing) -> String {
    [
      it.commits > 0 ? Say.plural(it.commits, "commit") : nil,
      it.files > 0 ? Say.plural(it.files, "changed file") : nil,
    ].compactMap(\.self).joined(separator: " and ")
  }
}

/// A line of a sheet that says something and leads nowhere, or somewhere.
struct Fact: View {
  let sign: Glyph
  let title: String
  let line: String?
  let ink: Color
  let action: (() -> Void)?
  init(
    _ sign: Glyph, _ title: String, _ line: String? = nil, ink: Color = Ink.text,
    action: (() -> Void)? = nil
  ) {
    (self.sign, self.title, self.line, self.ink, self.action) = (sign, title, line, ink, action)
  }
  var body: some View {
    Row(
      title, line, wraps: true, action: action, lead: { Badge(sign, ink: ink) },
      end: { if action != nil { Forward() } })
  }
}

/// All there is beside a session's chat.
struct DetailsSheet: View {
  let session: Session
  @Environment(Desk.self) private var desk
  var body: some View {
    let chat = desk.dev.chat(session.id)
    Titled(session.title)
    Rows {
      if session.agent == .terminal {
        Fact(.raw, "Open in code-server", "In Safari") { desk.editor(session) }
        Fact(.slash, "Letters", "\(desk.choices.letters.formatted()) points") {
          desk.opens { LettersSheet() }
        }
      } else {
        Fact(
          .plan, "To-dos",
          chat.todos.isEmpty
            ? "None" : "\(chat.todos.count { $0.state == .done }) of \(chat.todos.count) done"
        ) { desk.opens { TodosSheet(all: chat.todos) } }
        Fact(.file, "Files", chat.files.isEmpty ? "None changed" : "\(chat.files.count) changed") {
          desk.go(.changes(session.id))
        }
        Fact(
          .image, "Screens",
          chat.screens.map { "\($0.count)" + ($0.changed > 0 ? ", \($0.changed) changed" : "") }
            ?? "None yet"
        ) { desk.go(.shots(session.id)) }
        if let it = chat.machine {
          Fact(
            .cloud, "Machine",
            "GitHub, \(it.system), "
              + (it.state == .up
                ? "up \(Say.span(desk.now.timeIntervalSince(it.since)))"
                : it.state == .starting ? "starting" : "waiting for one"))
          if it.canRunHere {
            Fact(.power, "Run it on devbox", "In place of waiting for one of GitHub’s") {
              Task {
                if await desk.does(.here(session: session.id)) != nil { desk.finishes() }
              }
            }
          }
        }
        Fact(.clock, "Run it on a schedule") {
          desk.opens {
            ScheduleSheet(
              Schedule(agent: session.agent, title: session.title, text: first, repo: session.repo))
          }
        }
        Fact(.raw, "Open in code-server", "In Safari") { desk.editor(session) }
      }
      Fact(.comment, "Rename it") { desk.opens { RenameSheet(session: session) } }
      Fact(
        .bin, session.agent == .terminal ? "Close terminal" : "Close session", ink: Ink.coral
      ) { desk.asksToClose(session) }
    }
  }
  /// The first thing that was asked: most of the time what is to run again.
  private var first: String {
    for item in desk.dev.chat(session.id).items ?? [] {
      if case .you(let text, _) = item.what { return text }
    }
    return ""
  }
}

private struct RenameSheet: View {
  let session: Session
  @Environment(Desk.self) private var desk
  @State private var title = ""
  var body: some View {
    Titled("Rename it")
    Field("Name", session.title, $title, done: saves)
    Key("Save", .main, .wide, of: .rename(session: session.id, title), off: title.isEmpty) {
      saves()
    }
    .onAppear { title = session.title }
  }
  private func saves() {
    guard !title.isEmpty else { return }
    Task {
      if await desk.does(.rename(session: session.id, title)) != nil { desk.finishes() }
    }
  }
}

struct TodosSheet: View {
  let all: [Todo]
  @Environment(Desk.self) private var desk
  var body: some View {
    Titled("To-dos")
    if all.isEmpty {
      Text("Its agent has written none.").face(15).foregroundStyle(Ink.quiet).padding(.bottom, 16)
    }
    VStack(alignment: .leading, spacing: 0) {
      ForEach(Array(all.enumerated()), id: \.offset) { _, one in
        HStack(alignment: .firstTextBaseline, spacing: 11) {
          Box(isDone: one.state == .done, isNow: one.state == .now)
          Text(one.text).face(16).foregroundStyle(one.state == .done ? Ink.faint : Ink.text)
            .strikethrough(one.state == .done)
        }
        .padding(.vertical, 8)
      }
    }
    .padding(.bottom, 14)
    Key("Done", .plain, .wide) { desk.finishes() }
  }
}

/// The square of a thing to do.
struct Box: View {
  let isDone: Bool
  var isNow = false
  var body: some View {
    RoundedRectangle(cornerRadius: 7, style: .continuous).fill(isDone ? Ink.mint : .clear)
      .overlay {
        if isDone {
          Sign(.tick, 14, fixed: true).foregroundStyle(Ink.onKey)
        } else {
          RoundedRectangle(cornerRadius: 7, style: .continuous).strokeBorder(Ink.gray, lineWidth: 2)
          if isNow { Light(Ink.mint, glows: true) }
        }
      }
      .frame(width: 22, height: 22)
      .alignmentGuide(.firstTextBaseline) { $0[.bottom] - 5 }
      .accessibilityLabel(isDone ? "done" : isNow ? "at it" : "to do")
  }
}

/// How large the terminal's letters are.
struct LettersSheet: View {
  @Environment(Desk.self) private var desk
  private static let all = [11.0, 12, 13.2, 15, 18]
  var body: some View {
    let size = desk.choices.letters
    let at = Self.all.indices.min { abs(Self.all[$0] - size) < abs(Self.all[$1] - size) } ?? 2
    Titled("Letters", "Or pinch the terminal: the letters grow and the lines set themselves again.")
    VStack(alignment: .leading, spacing: 4) {
      HStack(spacing: 8) {
        Text("~/code").foregroundStyle(Ink.glow)
        Text("cargo test")
      }
      Text("412 passed; 0 failed")
    }
    .font(Letters.font(size, .medium, .code)).foregroundStyle(Ink.onTerminal)
    .frame(maxWidth: .infinity, alignment: .leading).padding(16)
    .background(Ink.terminal, in: .rect(cornerRadius: 22, style: .continuous))
    .padding(.bottom, 16)
    Dial(all: Self.all.map { $0.formatted(.number.precision(.fractionLength(0))) }, at: at) {
      desk.choices.letters = Self.all[$0]
    }
  }
}
