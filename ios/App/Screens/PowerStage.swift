import Core
import SwiftUI

/// A wake, a sleep, and what stands in the way of them, over everything: one number drives his ring, his fins, his body
/// and the list.
struct PowerStage: View {
  @Environment(Desk.self) private var desk
  @Environment(\.accessibilityReduceMotion) private var calm
  @State private var began = Date.now
  @State private var wasWaking = false
  @State private var isReady = false
  @State private var away = false

  var body: some View {
    let power = desk.dev.power
    Group {
      if let mismatch = power?.mismatch {
        Mismatched(it: mismatch)
      } else if isReady {
        StagePage(
          him: .ready, parts: 5, done: 1, title: "Ready",
          line: power?.wake.map(Say.synced) ?? "Everything goes on where it was."
        ) { Spacer() }
      } else if let wake = power?.wake, wake.error != nil {
        Failed(wake: wake)
      } else if power?.state == .waking, let wake = power?.wake {
        Waking(wake: wake)
      } else if power?.state == .stopping, let down = power?.down {
        Going(down: down)
      } else if power?.isAway == true, !desk.dev.isAtWork(.wake) {
        Standby(power: power)
      } else {
        // the press is on its way
        StagePage(
          him: power?.isAway == true ? .boot : .down, u: 0.02, parts: power?.isAway == true ? 5 : 3,
          done: 0, title: power?.isAway == true ? "Powering up" : "Going to sleep",
          line: "devbox is told."
        ) { Spacer() }
      }
    }
    .scaleEffect(away && !calm ? 7 : 1, anchor: UnitPoint(x: 0.5, y: 0.3))
    .opacity(away ? 0 : 1)
    .overlay(alignment: .topTrailing) {
      if power?.mismatch == nil, !isReady { Leave() }
    }
    .onChange(of: power?.state, initial: true) { was, now in
      if now == .waking { wasWaking = true }
      guard now == .awake else { return }
      if wasWaking || was == .asleep || was == .stopped {
        ready()
      } else if was == .stopping {
        leaves()
      } else if Date.now.timeIntervalSince(began) > 2 {
        leaves()
      }
    }
  }

  private func ready() {
    guard !isReady else { return }
    isReady = true
    Feel.play(.success, .clang)
    Task {
      try? await Task.sleep(for: .milliseconds(1900))
      withAnimation(calm ? Move.quick : Move.eye) { away = true }
      try? await Task.sleep(for: .milliseconds(calm ? 160 : 740))
      desk.isAtStage = false
    }
  }
  private func leaves() { withAnimation(.easeOut(duration: 0.3)) { desk.isAtStage = false } }

  /// One may look at the app while it wakes.
  private struct Leave: View {
    @Environment(Desk.self) private var desk
    @Environment(\.screen) private var screen
    var body: some View {
      Round(.cross, "To the app") {
        withAnimation(.easeOut(duration: 0.3)) { desk.isAtStage = false }
      }
      .environment(\.colorScheme, .dark)
      .padding(.trailing, 16).padding(.top, screen.top - 1).ignoresSafeArea()
    }
  }
}

private struct Waking: View {
  let wake: Wake
  @Environment(Desk.self) private var desk
  private static let says = [
    "Opening one eye.", "Remembering where everything was.", "Warming up the servos.",
    "Finding its claws.", "Fetching what happened without it.",
  ]
  private static let names = [
    "Waking the VM", "Restoring memory", "Starting Rex", "Starting DevRex", "Syncing repos",
  ]
  var body: some View {
    let done = min(1, (Double(wake.phase) + wake.part) / 5)
    let gone = max(0, desk.now.timeIntervalSince(wake.began))
    StagePage(
      him: .boot, u: done, parts: 5, done: done, title: "Powering up",
      line: Self.says[min(4, max(0, wake.phase))]
    ) {
      HStack(spacing: 4) {
        Text(Say.took(gone)).fontWeight(.semibold).foregroundStyle(Ink.stageText)
          .contentTransition(.numericText())
        Text(
          wake.isLong(desk.now)
            ? ", longer than usual"
            : wake.usual > 0 ? "of about \(Int(wake.usual.rounded())) s" : "")
      }
      .face(15.5).monospacedDigit().foregroundStyle(Ink.stageQuiet).padding(.top, 8)
      Phases(
        all: Self.names.enumerated().map { i, name in
          .init(
            name: name,
            side: i < wake.phase
              ? (wake.took.indices.contains(i) ? Say.took(wake.took[i]) : "")
              : i == wake.phase && wake.each.indices.contains(i)
                ? "of about \(Say.took(wake.each[i]))" : "",
            part: i < wake.phase ? 1 : i == wake.phase ? wake.part : nil)
        }, at: wake.phase)
      if !wake.repos.isEmpty, wake.phase >= 4 { Repos2(all: wake.repos) }
      Spacer(minLength: 0)
    }
    .onChange(of: wake.phase) { Feel.play(.tap, .notch) }
  }
}

/// The steps of a wake or a sleep: done, going on, to come.
private struct Phases: View {
  struct One {
    let name: String
    let side: String
    /// Nil: to come.
    let part: Double?
  }
  let all: [One]
  let at: Int
  var body: some View {
    VStack(spacing: 3) {
      ForEach(Array(all.enumerated()), id: \.offset) { i, one in
        let (done, on) = (i < at, i == at)
        HStack(spacing: 11) {
          Circle().fill(done ? Ink.glow : .clear)
            .overlay {
              if !done {
                Circle().strokeBorder(
                  on ? Ink.glow : Color(uiColor: .of(0x38426C)), lineWidth: 2)
              } else {
                Sign(.tick, 12, fixed: true).foregroundStyle(Ink.onKey)
              }
            }
            .frame(width: 20, height: 20)
          Text(one.name).face(15, .semibold, most: 1.3)
          Spacer(minLength: 8)
          Text(one.side).face(13.5, most: 1.3).monospacedDigit()
        }
        .foregroundStyle(
          on ? Ink.stageText : Color(uiColor: .of(done ? 0xCDD5EF : 0x6F7AA3))
        )
        .padding(.horizontal, 12).frame(minHeight: 38)
        .background {
          if on {
            GeometryReader { g in
              Color(uiColor: .of(0x1D2445, 0.67))
              Ink.glow.opacity(0.2).frame(width: g.size.width * (one.part ?? 0))
                .animation(.linear(duration: 0.4), value: one.part)
            }
            .clipShape(.capsule)
          }
        }
        .accessibilityElement(children: .combine)
      }
    }
    .padding(.top, 10)
  }
}

private struct Repos2: View {
  let all: [Wake.Repo]
  var body: some View {
    // (those that move or failed first, as many as fit)
    let first =
      all.filter { $0.state != .waits && $0.state != .done } + all.filter { $0.state == .done }
      + all.filter { $0.state == .waits }
    VStack(spacing: 10) {
      Flow(spacing: 6) {
        ForEach(first.prefix(9)) { one in
          HStack(spacing: 6) {
            switch one.state {
            case .waits: Light(Ink.gray)
            case .comes: Eyes(.work, wide: 24)
            case .done: Sign(.tick, 13, fixed: true)
            case .failed: Sign(.warn, 13, fixed: true)
            }
            Text(one.name).lineLimit(1)
            if one.commits > 0 { Text("+\(one.commits)").foregroundStyle(Ink.lilac) }
          }
          .face(13, .semibold, most: 1.2)
          .foregroundStyle(
            one.state == .done ? Ink.glow : one.state == .failed ? Ink.rose : Ink.stageQuiet
          )
          .padding(.horizontal, 11).frame(minHeight: 30)
          .background(.white.opacity(0.08), in: .capsule)
        }
      }
      Text("\(all.count { $0.state == .done }) of \(Say.plural(all.count, "repo"))").face(14)
        .monospacedDigit().foregroundStyle(Ink.stageQuiet)
    }
    .padding(.top, 14)
  }
}

private struct Failed: View {
  let wake: Wake
  @Environment(Desk.self) private var desk
  var body: some View {
    StagePage(
      him: .fault, cam: .hurt, parts: 5, done: (Double(wake.phase) + wake.part) / 5, bad: true,
      title: "It did not wake", line: wake.error ?? ""
    ) {
      Spacer(minLength: 10)
      VStack(spacing: 9) {
        Key("Try again", .main, .wide, of: .wake) { desk.wakes() }
        if let detail = wake.detail, !detail.isEmpty {
          Key("What happened", .plain, .wide) {
            desk.opens {
              Titled("What happened")
              CodeBlock(detail)
              Key("Copy", .plain, .wide, sign: .copy) { desk.copy(detail) }.padding(.top, 12)
            }
          }
        }
      }
    }
  }
}

private struct Going: View {
  let down: Down
  @Environment(Desk.self) private var desk
  var body: some View {
    let part = min(1, (Double(down.phase) + down.part) / 3)
    StagePage(
      him: .down, u: part, parts: 3, done: part, title: "Going to sleep",
      line: down.left > 0
        ? "About \(Say.plural(Int(down.left.rounded(.up)), "second")) left." : "A moment more."
    ) {
      Phases(
        all: [
          .init(name: "Upkeep", side: down.upkeep.map(Say.took) ?? "", part: down.part),
          .init(
            name: "Saving memory",
            side: down.total > 0 && down.phase >= 1
              ? "\(Told.gib(down.saved)) of \(Told.gib(down.total)) GiB" : "", part: down.part),
          .init(name: "Asleep", side: "", part: nil),
        ], at: down.phase)
      Spacer(minLength: 10)
      if down.wakesAgain {
        Text("It wakes again right after.").face(15, .semibold).foregroundStyle(Ink.glow)
      } else {
        Key("Wake it right after", .main, .wide, of: .wake) {
          Task { if await desk.does(.wake) != nil { Feel.play(.success, .latch) } }
        }
      }
    }
  }
}

private struct Standby: View {
  let power: Power?
  @Environment(Desk.self) private var desk
  var body: some View {
    let ago = power.map { Say.span(desk.now.timeIntervalSince($0.since)) }
    StagePage(
      him: .off, title: "devbox is powered down",
      line: [
        ago.map { "It went to sleep \($0) ago." }, power?.why, "Everything goes on where it was.",
      ]
      .compactMap(\.self).joined(separator: " ")
    ) {
      Spacer(minLength: 10)
      PowerKey(size: .wide)
    }
  }
}

private struct Mismatched: View {
  let it: Power.Mismatch
  @Environment(Desk.self) private var desk
  var body: some View {
    StagePage(
      him: .fault, cam: .hurt, done: 1, bad: true, title: "Rex changed under DevRex",
      line:
        "Rex now speaks API revision \(it.speaks). DevRex is tested up to \(it.tested), so it stops rather than guess."
    ) {
      Spacer(minLength: 10)
      VStack(spacing: 9) {
        Key("Copy: devbox update", .main, .wide) { desk.copy("devbox update") }
        Key("What changed", .plain, .wide) {
          if let url = URL(string: "https://github.com/prabhask5/devbox/releases") {
            desk.safari(url)
          }
        }
      }
    }
  }
}
