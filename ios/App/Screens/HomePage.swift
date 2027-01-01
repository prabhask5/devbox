import Core
import SwiftUI

/// What needs the user, what runs, and how devbox is.
struct HomePage: View {
  @Environment(Desk.self) private var desk
  /// What was answered here, and with what: its card stands as light for a moment.
  @State private var said: [String: String] = [:]

  var body: some View {
    let dev = desk.dev
    let needs = dev.needs
    let running = (dev.sessions ?? []).filter { $0.state == .working }
    let asleep = dev.power?.isAway ?? false
    Group {
      if dev.sessions == nil {
        Page(nil) {
          Loaded(dev.sessions, .sessions) { _ in
            EmptyView()
          } form: {
            Ghost(240, 32, radius: 12)
            Ghost(nil, 176, radius: 24)
            GhostRows(1)
            GhostRows(3)
          }
        }
      } else if needs.isEmpty, said.isEmpty {
        Page("Home") {
          if asleep { AsleepBar(since: dev.power?.since) }
          VStack(spacing: 0) {
            Empty(
              running.isEmpty ? .bays : .work, "Nothing needs you",
              running.isEmpty
                ? "No agent is running. DevRex will ping you the moment one gets stuck."
                : "\(Self.count(running.count)) working. DevRex will ping you the moment one gets stuck."
            ) {
              if running.isEmpty {
                Key("New session") { desk.begins() }
              } else {
                Key("See what’s running") {
                  desk.filter = "Running"
                  desk.turn(to: .sessions)
                }
              }
            }
            if !running.isEmpty { Running(all: running) }
            Reactor()
          }
          .grey(asleep)
        }
      } else {
        Page(Say.needs(max(needs.count, 0)), size: 29) {
          if asleep { AsleepBar(since: dev.power?.since) }
          VStack(spacing: 0) {
            Needs(all: needs, said: $said)
              .overlay(alignment: .topTrailing) {
                Rex(said.isEmpty ? .watch : .confirm, cam: .sill, floor: false)
                  .frame(width: 112, height: 92)
                  .mask(
                    LinearGradient(
                      stops: [
                        .init(color: .black, location: 0.86), .init(color: .clear, location: 1),
                      ],
                      startPoint: .top, endPoint: .bottom)
                  )
                  .offset(x: -2, y: -79)
                  .allowsHitTesting(false)
              }
            if !running.isEmpty { Running(all: running) }
            Reactor()
          }
          .grey(asleep)
        }
      }
    }
    .task { await dev.look(.sessions, .load, .power) }
  }
  static func count(_ n: Int) -> String {
    n == 1
      ? "One agent is"
      : "\(["Two", "Three", "Four", "Five"].indices.contains(n - 2) ? ["Two", "Three", "Four", "Five"][n - 2] : "\(n)") agents are"
  }
}

private struct Needs: View {
  let all: [Session]
  @Binding var said: [String: String]
  @State private var gone: Set<String> = []
  @State private var kept: [Session] = []
  @Environment(\.accessibilityReduceMotion) private var calm

  var body: some View {
    // (one that was answered stays until it has folded)
    let list = kept.filter { one in said[one.id] != nil && !all.contains { $0.id == one.id } } + all
    let lead = list.first { said[$0.id] == nil }?.id
    VStack(spacing: 8) {
      ForEach(list) { one in
        Card(
          one: one, isLead: one.id == lead, said: said[one.id],
          answered: { words in folds(one, words) }
        )
        .transition(
          calm
            ? .opacity
            : .asymmetric(
              insertion: .opacity,
              removal: .offset(x: 60).combined(with: .scale(scale: 0.94)).combined(with: .opacity)))
      }
    }
    .animation(Move.opens, value: lead)
    .animation(Move.fold, value: list.map(\.id))
  }

  /// It stands as light for 0.62 s, folds, and the next one opens.
  private func folds(_ one: Session, _ words: String) {
    kept.append(one)
    withAnimation(.easeOut(duration: 0.15)) { said[one.id] = words }
    Task {
      try? await Task.sleep(for: .milliseconds(calm ? 300 : 620))
      withAnimation(Move.fold) {
        said[one.id] = nil
        kept.removeAll { $0.id == one.id }
      }
    }
  }

  private struct Card: View {
    let one: Session
    let isLead: Bool
    let said: String?
    let answered: (String) -> Void
    @Environment(Desk.self) private var desk
    @State private var works: String?

    var body: some View {
      let bad = one.state != .asking
      let lit = isLead || said != nil
      VStack(alignment: .leading, spacing: 0) {
        HStack(spacing: 12) {
          if lit {
            Badge(
              Self.sign(one.agent), back: Ink.dark,
              ink: said != nil ? Ink.glow : bad ? Ink.rose : Ink.amber)
          } else {
            Badge(one.agent)
          }
          VStack(alignment: .leading, spacing: 1) {
            Text(one.title).face(15.5, .semibold).lineLimit(1)
            Text(lit ? "\(one.place) · \(one.agent.name)" : question).face(13.5).lineLimit(2)
              .foregroundStyle(lit ? Ink.dark.opacity(0.72) : Ink.faint)
          }
          .frame(maxWidth: .infinity, alignment: .leading)
          if lit {
            Text(Say.short(desk.now.timeIntervalSince(one.ask?.at ?? one.ended ?? one.started)))
              .face(13.5).monospacedDigit().foregroundStyle(Ink.dark.opacity(0.72))
          } else {
            Key(bad ? "Open" : "Reply", .plain, .small) { opens() }
          }
        }
        .padding(.leading, 16).padding(.trailing, 13).padding(.vertical, 13)
        if let said {
          HStack(spacing: 9) {
            Sign(.tick)
            Text(said).face(20, .semibold, .title)
          }
          .padding(.horizontal, 18).padding(.bottom, 18)
        } else if isLead {
          Text(question).face(20, .semibold, .title, most: 1.4).tracking(-0.2).lineLimit(5)
            .padding(.horizontal, 18).padding(.bottom, 14)
            .fixedSize(horizontal: false, vertical: true)
          Flow(spacing: 8) {
            if bad {
              Key("Open", .dark) { opens() }
            } else {
              ForEach(Array(one.quickAnswers.enumerated()), id: \.element) { i, label in
                Key(label, i == 0 ? .dark : .soft, waits: works == label) { answers(label) }
              }
              Key("Reply", .soft) { opens() }
            }
          }
          .padding(.horizontal, 14).padding(.bottom, 14)
        }
      }
      .foregroundStyle(lit ? Ink.dark : Ink.text)
      .background(
        said != nil
          ? AnyShapeStyle(
            LinearGradient(
              colors: [Ink.glow, Color(uiColor: .of(0x5FDCBC))], startPoint: .topLeading,
              endPoint: .bottomTrailing))
          : AnyShapeStyle(lit ? (bad ? Ink.rose : Ink.amber) : Ink.card),
        in: .rect(cornerRadius: 26, style: .continuous)
      )
      .contentShape(.rect(cornerRadius: 26))
      .onTapGesture { if said == nil { opens() } }
      .accessibilityElement(children: .contain)
      .accessibilityIdentifier("need \(one.id)")
    }

    private var question: String { one.ask?.questions.first?.text ?? one.status }
    private func opens() {
      if one.state == .asking { desk.reply(one.id) } else { desk.go(.session(one.id)) }
    }
    private func answers(_ label: String) {
      guard works == nil else { return }
      works = label
      Task {
        let done = await desk.answer(one, label)
        works = nil
        if done { answered(label) }
      }
    }
    static func sign(_ agent: Agent) -> Glyph {
      switch agent {
      case .claude: .cc
      case .codex: .cx
      case .opencode: .oc
      case .terminal: .shell
      }
    }
  }
}

/// Things beside each other, in as many lines as they need.
struct Flow: Layout {
  var spacing = 7.0
  func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
    lays(proposal.width ?? .infinity, subviews).size
  }
  func placeSubviews(
    in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()
  ) {
    for (one, at) in zip(subviews, lays(bounds.width, subviews).places) {
      one.place(
        at: CGPoint(x: bounds.minX + at.x, y: bounds.minY + at.y),
        proposal: ProposedViewSize(width: bounds.width, height: nil))
    }
  }
  private func lays(_ width: Double, _ all: Subviews) -> (size: CGSize, places: [CGPoint]) {
    var (x, y, high, wide) = (0.0, 0.0, 0.0, 0.0)
    var places: [CGPoint] = []
    for one in all {
      var size = one.sizeThatFits(.unspecified)
      if size.width > width { size = one.sizeThatFits(ProposedViewSize(width: width, height: nil)) }
      if x > 0, x + size.width > width { (x, y, high) = (0, y + high + spacing, 0) }
      places.append(CGPoint(x: x, y: y))
      x += size.width + spacing
      high = max(high, size.height)
      wide = max(wide, x - spacing)
    }
    return (CGSize(width: wide, height: y + high), places)
  }
}

private struct Running: View {
  let all: [Session]
  @Environment(Desk.self) private var desk
  var body: some View {
    Heading("Running")
    Rows { ForEach(all) { SessionRow(one: $0, hasTime: true) } }
  }
}

/// A session in a list: who works, where, and how it stands. Held, it has a menu.
struct SessionRow: View {
  let one: Session
  var hasTime = false
  @Environment(Desk.self) private var desk
  var body: some View {
    Row(
      one.title,
      [one.place, one.note ?? one.status].filter { !$0.isEmpty }.joined(separator: " · "),
      action: { desk.go(.session(one.id)) }, lead: { Badge(one.agent) }
    ) {
      HStack(spacing: 9) {
        if hasTime {
          Text(Say.span(desk.now.timeIntervalSince(one.started))).monospacedDigit()
        }
        if one.state == .working { Pulse() } else { Light(one.state) }
      }
    }
    .contextMenu {
      Button("Open", systemImage: "rectangle.portrait.and.arrow.forward") {
        desk.go(.session(one.id))
      }
      if one.agent != .terminal {
        Button("Run it on a schedule", systemImage: "clock") {
          desk.opens { ScheduleSheet(Schedule(agent: one.agent, title: one.title, repo: one.repo)) }
        }
      }
      Button("Open in code-server", systemImage: "safari") { desk.editor(one) }
      Button("Close session", systemImage: "trash", role: .destructive) { desk.asksToClose(one) }
    }
    .accessibilityValue(one.status)
  }
}

// MARK: The reactor

/// Him in the ring of devbox's memory, by session. It opens devbox.
private struct Reactor: View {
  @Environment(Desk.self) private var desk
  @Environment(\.accessibilityReduceMotion) private var calm
  @State private var grown = false
  var body: some View {
    if let load = desk.dev.load {
      Heading("devbox")
      Button {
        desk.go(.devbox)
      } label: {
        VStack(spacing: 0) {
          ZStack {
            Arc(from: 130, span: 280, part: 1)
              .stroke(Ink.raised, style: StrokeStyle(lineWidth: 14, lineCap: .round))
            ForEach(Self.arcs(load), id: \.name) { one in
              Arc(from: 130 + one.from + 2, span: max(3, one.length - 6), part: grown ? 1 : 0)
                .stroke(one.color, style: StrokeStyle(lineWidth: 14, lineCap: .round))
            }
            Rex(mood, cam: .ring, floor: false).padding(18)
          }
          .padding(17)
          .frame(width: 250, height: 250)
          .padding(.bottom, -24)
          HStack(alignment: .firstTextBaseline, spacing: 6) {
            Text(Told.gib(load.used)).face(27, .bold, .title).contentTransition(.numericText())
            Text("of \(Told.gib(load.memory)) GiB in use").face(13.5).foregroundStyle(Ink.faint)
          }
          HStack(spacing: 16) {
            Gauge2(name: "CPU", value: Told.percent(load.cpu), part: load.cpu)
            Gauge2(
              name: "Disk", value: Say.wholeSize(load.diskUsed),
              part: Double(load.diskUsed) / Double(max(load.disk, 1)))
          }
          .padding(.horizontal, 18).padding(.top, 14).padding(.bottom, 18)
        }
        .frame(maxWidth: .infinity)
        .foregroundStyle(Ink.text)
        .card()
      }
      .buttonStyle(Gives())
      .accessibilityElement(children: .ignore)
      .accessibilityLabel(
        "devbox: \(Told.gib(load.used)) of \(Told.gib(load.memory)) GiB in use, CPU \(Told.percent(load.cpu))"
      )
      .accessibilityAddTraits(.isButton)
      .onAppear {
        withAnimation(calm ? nil : .timingCurve(0.2, 0.8, 0.2, 1, duration: 0.8).delay(0.15)) {
          grown = true
        }
      }
    }
  }
  private var mood: RexState {
    desk.dev.power?.isAway == true
      ? .off : (desk.dev.sessions ?? []).contains { $0.state == .working } ? .work : .watch
  }

  struct One {
    let name: String
    let from: Double
    let length: Double
    let color: Color
  }
  static func arcs(_ load: Load) -> [One] {
    var from = 0.0
    return load.parts.enumerated().map { i, part in
      let length = max(9, Double(part.bytes) / Double(max(load.memory, 1)) * 280)
      defer { from += length }
      return One(name: part.id, from: from, length: length, color: MemoryInk.of(part, i))
    }
  }
}

/// The colours of what uses the memory.
enum MemoryInk {
  static func of(_ part: Load.Part, _ i: Int) -> Color {
    part.kind == .system
      ? Ink.gray : [Ink.peach, Ink.blue, Ink.lilac, Ink.mint, Ink.amber, Ink.rose][i % 6]
  }
}

private struct Gauge2: View {
  let name: String
  let value: String
  let part: Double
  var body: some View {
    VStack(spacing: 7) {
      HStack {
        Text(name)
        Spacer(minLength: 4)
        Text(value).face(13.5, .semibold).foregroundStyle(Ink.text).monospacedDigit()
      }
      .face(13.5).foregroundStyle(Ink.quiet)
      Capsule().fill(Ink.raised).frame(height: 7)
        .overlay(alignment: .leading) {
          GeometryReader { g in
            Capsule().fill(Ink.mint).frame(width: g.size.width * min(1, max(0.02, part)))
          }
        }
        .animation(.easeOut(duration: 0.5), value: part)
    }
  }
}
