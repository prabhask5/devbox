import Core
import SwiftUI

/// The conversation with an agent. It goes along with what comes while one is at its end, and stays where one reads.
struct ChatView: View {
  let session: Session
  @Environment(Desk.self) private var desk
  @Environment(\.leaf) private var leaf
  @Environment(\.screen) private var screen
  @State private var at = ScrollPosition(edge: .bottom)
  @State private var isAtEnd = true
  @State private var seen = 0
  /// So many of the newest are shown.
  @State private var most = 80

  var body: some View {
    let chat = desk.dev.chat(session.id)
    let all = chat.items ?? []
    let shown = Array(all.suffix(most))
    let under = (desk.feet[leaf] ?? 120) + (desk.keyboard > 0 ? desk.keyboard - 14 : 0)
    ScrollView {
      LazyVStack(alignment: .leading, spacing: 14) {
        if all.count > shown.count {
          HStack {
            Text("\(all.count - shown.count) older messages").foregroundStyle(Ink.faint)
            Spacer()
            Key("Show", .plain, .small) { most += 200 }
          }
          .face(14)
        }
        ForEach(shown) { item in
          ItemView(item: item, session: session.id, sending: chat.sending[item.id])
            .transition(.opacity.animation(.easeOut(duration: 0.3)))
        }
        if chat.items == nil {
          Reading { ChatShape() }
        } else if all.isEmpty {
          Empty(
            .prompt, "Nothing is said yet", "Tell it what to do. It has its own copy to do it in.",
            small: true)
        } else if session.state == .working, all.allSatisfy(Self.isYou) {
          Empty(
            .belt, "\(session.agent.name) is on its way",
            "With its own copy of \(session.repo ?? "devbox").", small: true)
        }
        // (asked where the chat does not have it: in a terminal, or before its line came)
        if let ask = session.ask, chat.items != nil, !all.contains(where: { Self.asks($0, ask.id) })
        {
          AskCard(ask: ask, session: session.id)
        }
        if session.state == .working { Busy(session: session) }
        if session.state == .paused { Paused(session: session) }
      }
      .padding(.horizontal, 16)
      .padding(.top, screen.top + 58)
      .padding(.bottom, under + 12)
      .frame(minHeight: screen.height, alignment: .bottom)
    }
    .defaultScrollAnchor(.bottom)
    .scrollPosition($at)
    .scrollIndicators(.hidden)
    .scrollDismissesKeyboard(.interactively)
    .dissolves(keys: true, foot: under + 24)
    .ignoresSafeArea(.container)
    .onScrollGeometryChange(for: Bool.self) {
      $0.contentSize.height - $0.visibleRect.maxY < 60
    } action: { _, now in
      isAtEnd = now
      if now { seen = all.count }
    }
    .onChange(of: chat.items) {
      guard isAtEnd else { return }
      seen = all.count
      withAnimation(.easeOut(duration: 0.22)) { at.scrollTo(edge: .bottom) }
    }
    .onChange(of: under) { if isAtEnd { at.scrollTo(edge: .bottom) } }
    .onChange(of: desk.toTop) {
      if desk.top.id == leaf { withAnimation { at.scrollTo(edge: .bottom) } }
    }
    .overlay(alignment: .bottom) {
      if !isAtEnd, !all.isEmpty { toEnd(max(0, all.count - seen), under) }
    }
    .animation(Move.menu, value: isAtEnd)
    .foregroundStyle(Ink.text)
    .stands { Composer(session: session) }
    .task { await chat.run() }
  }

  private static func asks(_ item: Item, _ id: String) -> Bool {
    if case .asks(let ask) = item.what { ask.id == id } else { false }
  }
  private static func isYou(_ item: Item) -> Bool {
    if case .you = item.what { true } else { false }
  }

  private func toEnd(_ new: Int, _ under: Double) -> some View {
    Button {
      Feel.play(.tap)
      withAnimation(.easeOut(duration: 0.4)) { at.scrollTo(edge: .bottom) }
    } label: {
      HStack(spacing: 7) {
        Sign(.up, 16, fixed: true).rotationEffect(.degrees(180))
        if new > 0 { Text(Say.plural(new, "more message")) }
      }
      .face(15, .semibold).padding(.horizontal, 15).frame(minWidth: 44, minHeight: 42)
      .contentShape(.capsule)
    }
    .buttonStyle(.plain)
    .glassEffect(.regular.interactive(), in: .capsule)
    .padding(.bottom, under + 10)
    .transition(.scale(scale: 0.6).combined(with: .opacity))
    .accessibilityLabel("To the end")
  }
}

/// What it does now, and for how long.
private struct Busy: View {
  let session: Session
  @Environment(Desk.self) private var desk
  @State private var since = Date.now
  var body: some View {
    HStack(spacing: 10) {
      Eyes(.work)
      Text(session.status).face(15, .semibold).foregroundStyle(Ink.quiet)
        .contentTransition(.opacity)
      Text(Say.span(desk.now.timeIntervalSince(since))).face(15).monospacedDigit()
        .foregroundStyle(Ink.faint)
    }
    .onChange(of: session.status) { since = .now }
    .accessibilityElement(children: .combine)
  }
}

private struct Paused: View {
  let session: Session
  var body: some View {
    HStack(spacing: 10) {
      Eyes(.sleeps)
      Text(
        "Its usage limit is reached"
          + (session.resumes.map { ". It goes on at \(Say.clock($0)) by itself." } ?? ".")
      )
      .face(15, .semibold).foregroundStyle(Ink.quiet)
    }
  }
}

/// One thing in a conversation.
struct ItemView: View {
  let item: Item
  let session: String
  let sending: ChatLine.Sending?
  @Environment(Desk.self) private var desk

  var body: some View {
    switch item.what {
    case .you(let text, let images):
      You(id: item.id, text: text, images: images, session: session, sending: sending)
    case .says(let text, _, let isQuiet):
      Said2(text: text).equatable()
        .foregroundStyle(isQuiet ? Ink.faint : Ink.text)
        .frame(maxWidth: .infinity, alignment: .leading)
        .contextMenu { Button("Copy", systemImage: "doc.on.doc") { desk.copy(text) } }
    case .tools(let tools): Tools(all: tools, session: session)
    case .asks(let ask): AskCard(ask: ask, session: session)
    case .helpers(let all): Helpers(all: all, session: session)
    case .screens(let count, let changed, let first):
      ScreensStrip(count: count, changed: changed, first: first, session: session)
    case .note(let text, let isStop):
      Chip(back: Ink.card) {
        if isStop { Sign(.stop, 15) }
        Text(text).lineLimit(3)
      }
    case .ended(let agent, let at, let output):
      Died(agent: agent, at: at, output: output, session: session)
    case .comments(let artifact, let all):
      VStack(alignment: .leading, spacing: 8) {
        Chip(action: { desk.go(.artifact(artifact)) }) {
          Sign(.artifact, 15)
          Text(desk.dev.artifacts?.list.first { $0.id == artifact }?.title ?? "An artifact")
        }
        ForEach(Array(all.enumerated()), id: \.offset) { Text($0.element).face(16) }
      }
      .padding(.horizontal, 15).padding(.vertical, 11)
      .background(Ink.raised, in: .rect(cornerRadius: 22, style: .continuous))
      .frame(maxWidth: .infinity, alignment: .trailing)
    }
  }
}

/// Words that did not change are not set again.
private struct Said2: View, @MainActor Equatable {
  let text: String
  var body: some View { WrittenView(text) }
  static func == (a: Self, b: Self) -> Bool { a.text == b.text }
}

private struct You: View {
  let id: String
  let text: String
  let images: [String]
  let session: String
  let sending: ChatLine.Sending?
  @Environment(Desk.self) private var desk
  var body: some View {
    VStack(alignment: .trailing, spacing: 7) {
      VStack(alignment: .leading, spacing: 9) {
        if !images.isEmpty {
          Flow {
            ForEach(images, id: \.self) {
              Picture(source: $0, fills: true, most: 200).frame(width: 76, height: 76)
                .clipShape(.rect(cornerRadius: 14, style: .continuous))
            }
          }
        }
        if !text.isEmpty { Text(text).face(16).lineSpacing(3) }
      }
      .padding(.horizontal, 15).padding(.vertical, 11)
      .background(
        Ink.raised,
        in: UnevenRoundedRectangle(
          topLeadingRadius: 22, bottomLeadingRadius: 22, bottomTrailingRadius: 7,
          topTrailingRadius: 22, style: .continuous)
      )
      .opacity(sending == nil ? 1 : 0.55)
      .contextMenu { Button("Copy", systemImage: "doc.on.doc") { desk.copy(text) } }
      if case .failed = sending {
        HStack(spacing: 8) {
          Text("Not sent").face(13.5).foregroundStyle(Ink.coral)
          Key("Try again", .plain, .small) {
            Task {
              let how = await desk.dev.chat(session).sendAgain(id)
              if !how.isDone { desk.says(how) }
            }
          }
          Key("Take it back", .plain, .small) {
            guard let it = desk.dev.chat(session).takeBack(id) else { return }
            desk.dev.drafts[Drafts.message(session)] = it.text
            desk.tookBack += 1
          }
        }
      }
    }
    .padding(.leading, 56)
    .frame(maxWidth: .infinity, alignment: .trailing)
    .animation(.easeOut(duration: 0.2), value: sending)
  }
}

// MARK: Tools

private struct Tools: View {
  let all: [Tool]
  let session: String
  var body: some View {
    VStack(spacing: 0) {
      ForEach(all) { one in
        if one.id != all.first?.id { Rectangle().fill(Ink.line).frame(height: 1) }
        ToolRow(one: one)
        if one.state == .runs { Waits(session: session) }
      }
    }
    .card(20)
  }

  /// Nothing of GitHub's is free yet: it can run on devbox.
  private struct Waits: View {
    let session: String
    @Environment(Desk.self) private var desk
    var body: some View {
      if let machine = desk.dev.chat(session).machine, machine.state == .waits, machine.canRunHere {
        HStack(spacing: 10) {
          Key("Run on devbox", .plain, .small, of: .here(session: session)) {
            Task { await desk.does(.here(session: session)) }
          }
          Text("waited \(Say.span(desk.now.timeIntervalSince(machine.since)))").face(13.5)
            .monospacedDigit().foregroundStyle(Ink.faint)
          Spacer(minLength: 0)
        }
        .padding(.horizontal, 14).padding(.bottom, 12)
      }
    }
  }
}

private struct ToolRow: View {
  let one: Tool
  @Environment(Desk.self) private var desk
  @State private var isOpen = false
  var body: some View {
    VStack(alignment: .leading, spacing: 0) {
      Button {
        if let artifact = one.artifact { return desk.go(.artifact(artifact)) }
        guard one.opens else { return }
        Feel.play(.tick)
        withAnimation(Move.fold) { isOpen.toggle() }
      } label: {
        label
      }
      .buttonStyle(Gives(scale: 1))
      .accessibilityHint(one.opens ? "Opens what came out" : "")
      if isOpen {
        VStack(alignment: .leading, spacing: 8) {
          if !one.diff.isEmpty { DiffView(lines: Array(one.diff.prefix(400))) }
          if let output = one.output, !output.isEmpty {
            CodeBlock(String(output.suffix(12_000))).padding(.horizontal, 10)
          }
        }
        .padding(.bottom, 10)
        .transition(.opacity)
      } else if !one.diff.isEmpty, one.diff.count <= 8 {
        DiffView(lines: one.diff).padding(.bottom, 8)
      }
    }
  }
  private var label: some View {
    HStack(spacing: 9) {
      switch one.state {
      case .runs: Eyes(.work)
      case .done: Sign(.tick, 17).foregroundStyle(Ink.mint)
      case .failed: Sign(.cross, 17).foregroundStyle(Ink.coral)
      case .stopped: Sign(.stop, 17).foregroundStyle(Ink.faint)
      }
      Text(one.name).face(14.5, .semibold)
      if let place = one.place {
        HStack(spacing: 5) {
          Sign(place == .mac ? .mac : .cloud, 13)
          Text(place == .mac ? "GitHub’s Mac" : "GitHub")
        }
        .face(12, .semibold, most: 1.2).foregroundStyle(Ink.quiet)
        .padding(.horizontal, 8).frame(minHeight: 24).background(Ink.pressed, in: .capsule)
      }
      Text(one.argument).face(13, .medium, .code).foregroundStyle(Ink.quiet).lineLimit(1)
        .truncationMode(.middle)
        .frame(maxWidth: .infinity, alignment: .leading)
      Text(side).face(13).monospacedDigit().foregroundStyle(Ink.faint).lineLimit(1)
    }
    .padding(.horizontal, 14).padding(.vertical, 6)
    .frame(minHeight: 46)
    .foregroundStyle(Ink.text)
    .contentShape(.rect)
  }
  private var side: String {
    let time = one.took.map(Say.took)
    switch one.state {
    case .failed: return ["failed", time].compactMap(\.self).joined(separator: ", ")
    case .stopped: return "stopped"
    default: return one.said ?? time ?? ""
    }
  }
}

private struct Helpers: View {
  let all: [Helper]
  let session: String
  @Environment(Desk.self) private var desk
  var body: some View {
    Rows(inset: 14) {
      HStack {
        Text(Say.plural(all.count, "subagent")).face(14.5, .semibold)
        Spacer()
        Text("\(all.count { $0.ended != nil }) done").face(13).foregroundStyle(Ink.faint)
      }
      .padding(.horizontal, 14).frame(minHeight: 46)
      ForEach(all) { one in
        Row(
          one.title, one.now,
          action: { desk.go(.sub(session: session, sub: one.id, title: one.title)) },
          lead: {
            Group {
              if one.ended == nil { Eyes(.work) } else { Sign(.tick).foregroundStyle(Ink.mint) }
            }
            .frame(width: 34)
          }
        ) {
          HStack(spacing: 6) {
            Text(Say.span((one.ended ?? desk.now).timeIntervalSince(one.since))).monospacedDigit()
            Forward()
          }
        }
      }
    }
  }
}

private struct ScreensStrip: View {
  let count: Int
  let changed: Int
  let first: [Shot]
  let session: String
  @Environment(Desk.self) private var desk
  var body: some View {
    Button {
      desk.go(.shots(session))
    } label: {
      VStack(alignment: .leading, spacing: 9) {
        HStack(spacing: 6) {
          ForEach(first.prefix(4)) { one in
            Color.clear.aspectRatio(0.72, contentMode: .fit)
              .overlay { Picture(source: one.source, says: one.name, fills: true, most: 260) }
              .clipShape(.rect(cornerRadius: 12, style: .continuous))
          }
        }
        Chip(back: Ink.card) {
          Sign(.image, 15)
          Text(
            Say.plural(count, "screen")
              + (changed > 0 ? ", \(changed) changed since last time" : ""))
        }
      }
      .contentShape(.rect)
    }
    .buttonStyle(Gives())
  }
}

/// Its program ended: he sags over the card, and it can go on.
private struct Died: View {
  let agent: Agent
  let at: Date?
  let output: String
  let session: String
  @Environment(Desk.self) private var desk
  var body: some View {
    VStack(alignment: .leading, spacing: 10) {
      Text("\(agent.name) stopped unexpectedly").face(18, .semibold, .title)
      Text(
        "Its program ended\(at.map { " at " + Say.clock($0) } ?? ""). Everything it wrote is still here, and it can go on from its last message."
      )
      .face(15).foregroundStyle(Ink.quiet)
      Flow {
        Key("Resume", .main, of: .resume(session: session)) { desk.resume(session) }
        if !output.isEmpty {
          Key("Its last output") {
            desk.opens {
              Titled("Its last output")
              CodeBlock(output)
              Key("Copy", .plain, .wide, sign: .copy) { desk.copy(output) }.padding(.top, 12)
            }
          }
        }
      }
    }
    .padding(16)
    .frame(maxWidth: .infinity, alignment: .leading)
    .tinted(Ink.rose)
    .padding(.top, 88)
    .overlay(alignment: .topTrailing) {
      Rex(.fault, cam: .hurt, floor: false).frame(width: 152, height: 106).offset(x: -4, y: -10)
        .allowsHitTesting(false)
    }
  }
}

extension View {
  /// A card in the colour of what it is about.
  fileprivate func tinted(_ ink: Color, _ much: Double = 1) -> some View {
    background {
      let shape = RoundedRectangle(cornerRadius: 24, style: .continuous)
      shape.fill(Ink.card)
      shape.fill(ink.opacity(0.17 * much))
      shape.strokeBorder(ink.opacity(0.33 * much), lineWidth: 1.5)
    }
  }
}

// MARK: Questions

/// What an agent asks: one press answers; or several, one after the other, with own words.
private struct AskCard: View {
  let ask: Ask
  let session: String
  @Environment(Desk.self) private var desk
  @State private var at = 0
  @State private var chosen: [Int: Set<String>] = [:]
  @State private var own: [Int: String] = [:]
  @State private var pressed: String?

  var body: some View {
    // (one that was answered has gone from the session)
    let isOpen = desk.dev.session(session)?.ask?.id == ask.id && !ask.isStopped
    if ask.questions.indices.contains(at) {
      let question = ask.questions[at]
      let isQuick = ask.questions.count == 1 && !question.isMany
      VStack(alignment: .leading, spacing: 12) {
        Text(question.text).face(18, .semibold, .title, most: 1.4)
          .fixedSize(horizontal: false, vertical: true)
        if isQuick { quick(question, isOpen) } else { several(question).disabled(!isOpen) }
        if isOpen {
          words
          if !isQuick || !(own[at] ?? "").isEmpty { foot }
        } else {
          Text("Answered").face(13.5, .semibold).foregroundStyle(Ink.faint)
        }
      }
      .padding(16)
      .frame(maxWidth: .infinity, alignment: .leading)
      .tinted(Ink.amber, isOpen ? 1 : 0.35)
    }
  }

  @ViewBuilder private func quick(_ question: Question, _ isOpen: Bool) -> some View {
    Flow {
      ForEach(Array(question.options.enumerated()), id: \.element.id) { i, one in
        Key(one.label, i == 0 ? .main : .plain, waits: pressed == one.label, off: !isOpen) {
          sends([[one.label]], pressed: one.label)
        }
      }
    }
    if let note = question.options.first?.note, !note.isEmpty {
      Text(note).face(13.5).foregroundStyle(Ink.faint)
    }
  }
  private func several(_ question: Question) -> some View {
    VStack(spacing: 0) {
      ForEach(question.options) { one in
        Option(
          one.label, one.note, on: chosen[at]?.contains(one.label) ?? false, many: question.isMany
        ) {
          var now = chosen[at] ?? []
          if !question.isMany {
            now = [one.label]
          } else if now.remove(one.label) == nil {
            now.insert(one.label)
          }
          chosen[at] = now
        }
        .padding(.horizontal, -14)
      }
    }
  }
  private var words: some View {
    TextField(
      "", text: Binding(get: { own[at] ?? "" }, set: { own[at] = $0 }),
      prompt: Text("Something else…").foregroundStyle(Ink.faint), axis: .vertical
    )
    .face(16, most: 1.4).lineLimit(1...5)
    .padding(.horizontal, 14).padding(.vertical, 11)
    .background(Ink.raised, in: .rect(cornerRadius: 16, style: .continuous))
    .accessibilityLabel("Own words")
  }
  private var foot: some View {
    let isLast = at == ask.questions.count - 1
    return HStack {
      if ask.questions.count > 1 {
        Text("\(at + 1) of \(ask.questions.count)").face(13.5).foregroundStyle(Ink.faint)
      }
      if at > 0 {
        Key("Back", .plain, .small) { withAnimation(.easeOut(duration: 0.2)) { at -= 1 } }
      }
      Spacer()
      Key(isLast ? "Send" : "Next", .main, waits: pressed == "", off: answer(at).isEmpty) {
        if isLast {
          sends(ask.questions.indices.map(answer), pressed: "")
        } else {
          Feel.play(.tick)
          withAnimation(.easeOut(duration: 0.2)) { at += 1 }
        }
      }
    }
  }

  private func answer(_ i: Int) -> [String] {
    let words = (own[i] ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
    let options = ask.questions[i].options.map(\.label).filter { chosen[i]?.contains($0) ?? false }
    guard !words.isEmpty else { return options }
    return ask.questions[i].isMany ? options + [words] : [words]
  }
  private func sends(_ answers: [[String]], pressed: String) {
    guard self.pressed == nil else { return }
    self.pressed = pressed
    Feel.play(.tap, .knock)
    Task {
      if await desk.does(.answer(session: session, ask: ask.id, answers)) != nil {
        Feel.play(.success, .clang)
      }
      self.pressed = nil
    }
  }
}
