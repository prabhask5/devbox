import Core
import SwiftUI

/// devbox itself: its memory, what uses it, what keeps it awake, and when it slept and woke.
struct DevboxPage: View {
  @Environment(Desk.self) private var desk

  var body: some View {
    let dev = desk.dev
    let asleep = dev.power?.isAway ?? false
    Page(back: "devbox", size: 33) {
      Button {
        asleep ? desk.wakes() : desk.sleeps()
      } label: {
        HStack(spacing: 8) {
          Light(asleep ? Ink.blue : Ink.mint, glows: !asleep)
          Text(Self.word(dev.power?.state)).face(13.5, .semibold)
        }
        .fixedSize().padding(.horizontal, 15).frame(minHeight: 40).contentShape(.capsule)
      }
      .buttonStyle(.plain)
      .glassEffect(.regular.interactive(), in: .capsule)
      .accessibilityLabel(asleep ? "Asleep. Power up" : "Awake. Put it to sleep")
    } content: {
      if asleep { AsleepBar(since: dev.power?.since) }
      Loaded(dev.load, .load) { load in
        VStack(spacing: 0) {
          if load.room == 0 { Full(load: load) }
          Memory(load: load)
          Uses(load: load)
          if !asleep { Keeping(load: load) }
        }
        .grey(asleep)
      } form: {
        Ghost(nil, 190, radius: 24)
        Ghost(nil, 170, radius: 24)
        GhostRows(2)
      }
      if let log = dev.log { Today(log: log, load: dev.load) }
      Foot(
        dev.power?.after.map {
          "It sleeps after \(Say.plural(Int($0 / 60), "minute")) in which nothing runs, with a warning a minute before."
        } ?? "It sleeps only when you put it to sleep.")
    }
    .task { await dev.look(.load, .log, .power) }
  }
  private static func word(_ state: Power.State?) -> String {
    switch state {
    case .asleep, .stopped: "asleep"
    case .waking: "waking"
    case .stopping: "going"
    case .awake: "awake"
    default: "unknown"
    }
  }
}

private struct Full: View {
  let load: Load
  @Environment(Desk.self) private var desk
  var body: some View {
    HStack(spacing: 12) {
      Sign(.warn)
      Text(
        "devbox is nearly full. A new agent needs about 700 MiB; \(Say.size(max(0, load.memory - load.used))) is free."
      )
      .face(15).frame(maxWidth: .infinity, alignment: .leading)
      Key("Open anyway", .dark, .small) { desk.begins() }
    }
    .foregroundStyle(Ink.dark)
    .padding(.horizontal, 16).padding(.vertical, 14)
    .background(Ink.amber, in: .rect(cornerRadius: 26, style: .continuous))
    .padding(.bottom, 8)
  }
}

private struct Memory: View {
  let load: Load
  var body: some View {
    VStack(spacing: 8) {
      HStack(alignment: .firstTextBaseline) {
        Text("Memory").face(15.5, .semibold)
        Spacer()
        Text(Told.gib(load.used)).face(24, .bold, .title).contentTransition(.numericText())
        Text("of \(Told.gib(load.memory)) GiB").face(13.5).foregroundStyle(Ink.faint)
      }
      Curve(all: load.history.map { Double($0) / Double(max(load.memory, 1)) })
        .frame(height: 130)
      HStack {
        Text("10 min ago")
        Spacer()
        Text("now")
      }
      .face(13.5).foregroundStyle(Ink.faint)
    }
    .padding(16)
    .card()
    .accessibilityElement(children: .ignore)
    .accessibilityLabel("Memory: \(Told.gib(load.used)) of \(Told.gib(load.memory)) GiB in use")
  }
}

/// The last ten minutes as a line with its end as a light.
private struct Curve: View {
  let all: [Double]
  var body: some View {
    let (ink, line) = (Ink.mint, Ink.line)
    Canvas { c, size in
      for part in [1.0 / 3, 2.0 / 3] {
        var p = Path()
        p.move(to: CGPoint(x: 0, y: size.height * part))
        p.addLine(to: CGPoint(x: size.width, y: size.height * part))
        c.stroke(p, with: .color(line), lineWidth: 1)
      }
      guard all.count > 1 else { return }
      let wide = size.width - 8
      let points = all.enumerated().map { i, v in
        CGPoint(
          x: wide * Double(i) / Double(all.count - 1),
          y: 6 + (size.height - 12) * (1 - min(1, max(0, v))))
      }
      var curve = Path()
      curve.move(to: points[0])
      for (a, b) in zip(points, points.dropFirst()) {
        let x = (a.x + b.x) / 2
        curve.addCurve(to: b, control1: CGPoint(x: x, y: a.y), control2: CGPoint(x: x, y: b.y))
      }
      var area = curve
      area.addLine(to: CGPoint(x: points[points.count - 1].x, y: size.height))
      area.addLine(to: CGPoint(x: 0, y: size.height))
      area.closeSubpath()
      c.fill(area, with: .color(ink.opacity(0.15)))
      c.stroke(
        curve, with: .color(ink),
        style: StrokeStyle(lineWidth: 2.6, lineCap: .round, lineJoin: .round))
      let end = points[points.count - 1]
      c.fill(
        Path(ellipseIn: CGRect(x: end.x - 5, y: end.y - 5, width: 10, height: 10)),
        with: .color(ink))
    }
  }
}

private struct Uses: View {
  let load: Load
  var body: some View {
    Heading("What’s using it")
    VStack(spacing: 10) {
      GeometryReader { g in
        HStack(spacing: 2) {
          ForEach(Array(load.parts.enumerated()), id: \.element.id) { i, part in
            RoundedRectangle(cornerRadius: 3).fill(MemoryInk.of(part, i))
              .frame(
                width: max(
                  4,
                  (g.size.width - 2 * Double(load.parts.count)) * Double(part.bytes)
                    / Double(max(load.used, 1))))
          }
        }
      }
      .frame(height: 16).clipShape(.capsule)
      ForEach(Array(load.parts.enumerated()), id: \.element.id) { i, part in
        HStack(spacing: 10) {
          Circle().fill(MemoryInk.of(part, i)).frame(width: 9, height: 9)
          Text(part.name).face(15).lineLimit(1)
          Spacer(minLength: 8)
          Text(Say.size(part.bytes)).face(14, .semibold).monospacedDigit()
        }
        .accessibilityElement(children: .combine)
      }
    }
    .padding(16)
    .card()
  }
}

private struct Keeping: View {
  let load: Load
  @Environment(Desk.self) private var desk
  var body: some View {
    let all = load.keeping.filter { !$0.isAgent }
    Heading("Keeping it awake") {
      if all.contains(where: \.isLeftover) {
        Key("Stop all but agents", .plain, .small, of: .stopRest) { desk.stopRest() }
      }
    }
    if all.isEmpty {
      Empty(
        .sweep, "Nothing is left running",
        load.awake ?? "It sleeps once the last agent has stopped.", small: true
      )
      .card()
    } else {
      Rows {
        ForEach(all) { one in
          HStack(alignment: .top, spacing: 12) {
            Badge(one.isLeftover ? .containers : .shell, back: Ink.high)
            VStack(alignment: .leading, spacing: 1) {
              Text(one.name).face(15.5, .semibold)
              Text(one.isKept ? "Kept until you stop it" : one.why).face(13.5)
                .foregroundStyle(one.isKept ? Ink.mint : Ink.faint)
              HStack(spacing: 7) {
                Key("Stop", .plain, .small, of: .stopKeeper(one.id)) { desk.stop(one) }
                if !one.isKept {
                  Key("Keep", .plain, .small, of: .keep(one.id)) { desk.keep(one) }
                }
              }
              .padding(.top, 9)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
          }
          .padding(14)
        }
      }
    }
  }
}

private struct Today: View {
  let log: [PowerNote]
  let load: Load?
  @State private var isWhole = false
  var body: some View {
    Heading(log.first.map { Calendar.current.isDateInToday($0.at) } == true ? "Today" : "Lately")
    VStack(alignment: .leading, spacing: 0) {
      ForEach(log.prefix(isWhole ? 60 : 6)) { one in
        HStack(alignment: .firstTextBaseline, spacing: 12) {
          Text(one.what == .awake ? "now" : Say.clock(one.at)).face(13.5).monospacedDigit()
            .foregroundStyle(Ink.faint).frame(minWidth: 42, alignment: .leading)
          Light(ink(one.what), glows: one.what == .awake)
          VStack(alignment: .leading, spacing: 1) {
            Text(one.text).face(15, .semibold)
            if !one.why.isEmpty { Text(one.why).face(13.5).foregroundStyle(Ink.faint) }
          }
          .frame(maxWidth: .infinity, alignment: .leading)
        }
        .padding(.horizontal, 16).padding(.vertical, 8)
        .accessibilityElement(children: .combine)
      }
      if log.count > 6, !isWhole {
        Key("Show more", .plain, .small) { withAnimation(Move.fold) { isWhole = true } }
          .padding(.horizontal, 14).padding(.vertical, 8)
      }
    }
    .padding(.vertical, 8)
    .card()
  }
  private func ink(_ what: PowerNote.What) -> Color {
    switch what {
    case .awake, .woke: Ink.mint
    case .slept: Ink.blue
    case .calledOff: Ink.amber
    }
  }
}
