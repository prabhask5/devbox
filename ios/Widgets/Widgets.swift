import AppIntents
import Core
import Standards
import SwiftUI
import WidgetKit

@main
struct Widgets: WidgetBundle {
  var body: some Widget {
    NeedsWidget()
    QuestionWidget()
    DevboxWidget()
    PowerWidget()
    NeedsRing()
    GoingOn()
    PowerControl()
    SessionsControl()
  }
}

nonisolated struct Entry: TimelineEntry {
  let date: Date
  let it: Glance?
}

/// Asked again after a quarter of an hour; anew whenever the app gets another state. One that is not asked in time turns
/// gray by itself. It wakes nothing.
nonisolated struct Provider: TimelineProvider {
  func placeholder(in context: Context) -> Entry { Entry(date: .now, it: nil) }
  func getSnapshot(in context: Context, completion: @escaping (Entry) -> Void) {
    completion(Entry(date: .now, it: Glance.kept(in: Standards.shared)))
  }
  func getTimeline(in context: Context, completion: @escaping @Sendable (Timeline<Entry>) -> Void) {
    Task {
      var it = Glance.kept(in: Standards.shared)
      // (one that the app has just written is not asked for again)
      if it.map({ Date.now.timeIntervalSince($0.at) > 60 }) ?? true {
        it = await Glance.read(in: Standards.shared) ?? it
      }
      var all = [Entry(date: .now, it: it)]
      if let it { all.append(Entry(date: max(.now, it.at) + Glance.old + 1, it: it)) }
      completion(Timeline(entries: all, policy: .after(.now + 900)))
    }
  }
}

// MARK: The Home Screen

struct NeedsWidget: Widget {
  var body: some WidgetConfiguration {
    StaticConfiguration(kind: "needs", provider: Provider()) { NeedsView(entry: $0) }
      .configurationDisplayName("Needs you")
      .description("How many things wait for you.")
      .supportedFamilies([.systemSmall])
  }
}
private struct NeedsView: View {
  let entry: Entry
  var body: some View {
    Aged(entry: entry) { it in
      let n = it.needs.count
      VStack(alignment: .leading, spacing: 4) {
        StillEyes(mood(it), wide: 58)
        Spacer(minLength: 0)
        Text(n > 0 ? "\(n)" : it.power == .asleep ? "Asleep" : "Nothing")
          .font(Letters.font(n > 0 ? 44 : 24, .bold, .title)).contentTransition(.numericText())
        Text(
          n == 1
            ? it.needs[0].title
            : n > 1
              ? "things need you"
              : it.running.isEmpty ? "No agent is at work" : "\(it.running.count) at work"
        )
        .font(Letters.font(13.5)).foregroundStyle(Ink.quiet).lineLimit(2)
      }
      .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .leading)
    }
    .widgetURL(
      Ways.url(entry.it?.needs.count == 1 ? "/sessions/\(entry.it?.needs[0].id ?? "")" : "/"))
  }
}

struct QuestionWidget: Widget {
  var body: some WidgetConfiguration {
    StaticConfiguration(kind: "question", provider: Provider()) { QuestionView(entry: $0) }
      .configurationDisplayName("The question")
      .description("What an agent asks, with its answers.")
      .supportedFamilies([.systemMedium])
      .contentMarginsDisabled()
  }
}
private struct QuestionView: View {
  let entry: Entry
  var body: some View {
    let one = entry.it?.needs.first
    Aged(entry: entry, back: one == nil ? Ink.page : one?.state == .asking ? Ink.amber : Ink.rose) {
      it in
      if let one {
        VStack(alignment: .leading, spacing: 7) {
          HStack(spacing: 9) {
            StillEyes(one.state == .asking ? .asks : .bad, wide: 34)
            Text(one.title).font(Letters.font(13.5, .semibold)).lineLimit(1)
            Spacer(minLength: 4)
            Text(one.place).font(Letters.font(12.5)).opacity(0.7).lineLimit(1)
          }
          Text(one.question ?? one.status).font(Letters.font(16.5, .semibold, .title)).lineLimit(2)
          Spacer(minLength: 0)
          HStack(spacing: 8) {
            if let ask = one.ask {
              ForEach(one.answers, id: \.self) { label in
                Button(intent: AnswerIt(one.id, ask, label)) {
                  word(label, label == one.answers.first)
                }
              }
            }
            if one.answers.isEmpty, let url = Ways.url("/sessions/\(one.id)") {
              Link(destination: url) { word("Open", true) }
            }
          }
          .buttonStyle(.plain)
        }
        .foregroundStyle(Ink.dark)
        .padding(16)
      } else {
        HStack(spacing: 14) {
          StillEyes(mood(it), wide: 74)
          VStack(alignment: .leading, spacing: 2) {
            Text("Nothing needs you").font(Letters.font(18, .bold, .title))
            Text(it.running.isEmpty ? "No agent is at work." : "\(it.running.count) at work.")
              .font(Letters.font(13.5)).foregroundStyle(Ink.quiet)
          }
          Spacer(minLength: 0)
        }
        .padding(16)
      }
    }
    .widgetURL(Ways.url(one.map { "/sessions/\($0.id)" } ?? "/"))
  }
  private func word(_ words: String, _ main: Bool) -> some View {
    Text(words).font(Letters.font(14, .semibold)).lineLimit(1).minimumScaleFactor(0.7)
      .frame(maxWidth: .infinity, minHeight: 36)
      .foregroundStyle(main ? .white : Ink.dark)
      .background(main ? Ink.dark : Ink.dark.opacity(0.12), in: .capsule)
  }
}

struct DevboxWidget: Widget {
  var body: some WidgetConfiguration {
    StaticConfiguration(kind: "devbox", provider: Provider()) { DevboxView(entry: $0) }
      .configurationDisplayName("devbox")
      .description("How it stands, and who is at work.")
      .supportedFamilies([.systemLarge])
  }
}
private struct DevboxView: View {
  let entry: Entry
  var body: some View {
    Aged(entry: entry) { it in
      let all = it.needs + it.running
      VStack(alignment: .leading, spacing: 12) {
        HStack(spacing: 12) {
          StillEyes(mood(it), wide: 52)
          VStack(alignment: .leading, spacing: 0) {
            Text(Say.needs(it.needs.count)).font(Letters.font(18, .bold, .title))
            Text(state(it)).font(Letters.font(13)).foregroundStyle(Ink.quiet)
          }
          Spacer(minLength: 0)
        }
        VStack(spacing: 0) {
          ForEach(all.prefix(4)) { one in
            Link(destination: Ways.url("/sessions/\(one.id)") ?? URL.temporaryDirectory) {
              HStack(spacing: 10) {
                Circle().fill(
                  one.state == .asking ? Ink.amber : one.state == .working ? Ink.mint : Ink.coral
                ).frame(width: 8, height: 8)
                VStack(alignment: .leading, spacing: 0) {
                  Text(one.title).font(Letters.font(14, .semibold)).lineLimit(1)
                  Text("\(one.place) · \(one.status)").font(Letters.font(12)).lineLimit(1)
                    .foregroundStyle(Ink.faint)
                }
                Spacer(minLength: 0)
              }
              .padding(.vertical, 7)
            }
          }
          if all.isEmpty {
            Text("No agent is at work.").font(Letters.font(14)).foregroundStyle(Ink.quiet)
              .frame(maxWidth: .infinity, alignment: .leading).padding(.vertical, 10)
          }
        }
        Spacer(minLength: 0)
        if it.power == .asleep || it.power == .stopped {
          Button(intent: PowerUp()) { PowerWord() }.buttonStyle(.plain)
        } else if let used = it.memoryUsed, let memory = it.memory, memory > 0 {
          VStack(alignment: .leading, spacing: 6) {
            HStack {
              Text("Memory")
              Spacer()
              Text("\(Say.size(used)) of \(Say.wholeSize(memory))").monospacedDigit()
            }
            .font(Letters.font(12.5)).foregroundStyle(Ink.quiet)
            ProgressView(value: min(1, Double(used) / Double(memory))).tint(Ink.mint)
          }
        }
      }
      .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
    }
    .widgetURL(Ways.url("/devbox"))
  }
  private func state(_ it: Glance) -> String {
    switch it.power {
    case .awake: "devbox is awake"
    case .asleep, .stopped: "devbox is asleep"
    case .waking: "devbox wakes up"
    case .stopping: "devbox is going to sleep"
    case .unknown: "devbox"
    }
  }
}

struct PowerWidget: Widget {
  var body: some WidgetConfiguration {
    StaticConfiguration(kind: "power", provider: Provider()) { PowerView(entry: $0) }
      .configurationDisplayName("Power up")
      .description("Wakes devbox, and says whether it sleeps.")
      .supportedFamilies([.systemSmall])
  }
}
private struct PowerView: View {
  let entry: Entry
  var body: some View {
    Aged(entry: entry) { it in
      let asleep = it.power == .asleep || it.power == .stopped
      VStack(alignment: .leading, spacing: 3) {
        StillEyes(mood(it), wide: 58)
        Spacer(minLength: 0)
        Text(asleep ? "Asleep" : it.power == .waking ? "Waking" : "Awake")
          .font(Letters.font(22, .bold, .title))
        if let since = it.since {
          Text("since \(since.formatted(date: .omitted, time: .shortened))")
            .font(Letters.font(12.5)).foregroundStyle(Ink.quiet)
        }
        if asleep { Button(intent: PowerUp()) { PowerWord() }.buttonStyle(.plain).padding(.top, 5) }
      }
      .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .leading)
    }
    .widgetURL(Ways.url("/devbox"))
  }
}
private struct PowerWord: View {
  var body: some View {
    Label("Power up", systemImage: "power").font(Letters.font(14, .semibold))
      .frame(maxWidth: .infinity, minHeight: 36)
      .foregroundStyle(Ink.onKey).background(Ink.key, in: .capsule)
  }
}

// MARK: The Lock Screen

struct NeedsRing: Widget {
  var body: some WidgetConfiguration {
    StaticConfiguration(kind: "ring", provider: Provider()) { entry in
      let n = entry.it?.needs.count ?? 0
      ZStack {
        AccessoryWidgetBackground()
        VStack(spacing: 2) {
          Image(systemName: n > 0 ? "questionmark.bubble.fill" : "checkmark")
            .font(.system(size: 13, weight: .semibold))
          Text(entry.it == nil ? "–" : "\(n)").font(Letters.font(20, .bold, .title))
        }
      }
      .widgetAccentable()
      .accessibilityElement()
      .accessibilityLabel(Say.needs(n))
      .widgetURL(Ways.url("/"))
      .containerBackground(.clear, for: .widget)
    }
    .configurationDisplayName("Needs you")
    .description("How many things wait for you.")
    .supportedFamilies([.accessoryCircular])
  }
}

// MARK: What they are made of

private func mood(_ it: Glance) -> StillEyes.Mood {
  if it.power == .asleep || it.power == .stopped { return .sleeps }
  guard let first = it.needs.first else { return .calm }
  return first.state == .asking ? .asks : .bad
}

/// His visor with two eyes, standing still.
struct StillEyes: View {
  enum Mood { case calm, asks, bad, sleeps }
  let mood: Mood
  let wide: Double
  init(_ mood: Mood, wide: Double) { (self.mood, self.wide) = (mood, wide) }
  var body: some View {
    let k = wide / 44
    let ink = mood == .asks ? Ink.asks : mood == .bad ? Ink.fault : Ink.glow
    RoundedRectangle(cornerRadius: 10 * k, style: .continuous).fill(Ink.visor)
      .overlay {
        HStack(spacing: 6 * k) {
          ForEach(0..<2, id: \.self) { _ in
            RoundedRectangle(cornerRadius: 1.5 * k).fill(ink)
              .frame(width: 10 * k, height: (mood == .sleeps ? 1.6 : mood == .asks ? 9 : 7.5) * k)
          }
        }
      }
      .frame(width: wide, height: wide * 26 / 44)
      .accessibilityHidden(true)
  }
}

/// A widget's contents on the page's colour; gray with its age once they are older than half an hour.
private struct Aged<Content: View>: View {
  let entry: Entry
  var back = Ink.page
  @ViewBuilder let content: (Glance) -> Content
  var body: some View {
    Group {
      if let it = entry.it {
        let old = it.isOld(entry.date)
        content(it)
          .saturation(old ? 0 : 1).opacity(old ? 0.7 : 1)
          .overlay(alignment: .bottomTrailing) {
            if old {
              Text(it.at, style: .relative).font(Letters.font(10.5)).foregroundStyle(Ink.quiet)
                .multilineTextAlignment(.trailing).padding(4)
            }
          }
      } else {
        VStack(alignment: .leading, spacing: 8) {
          StillEyes(.sleeps, wide: 58)
          Text("Open DevRex and connect it.").font(Letters.font(13.5)).foregroundStyle(Ink.quiet)
        }
        .padding(8)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
      }
    }
    .foregroundStyle(Ink.text)
    .containerBackground(back, for: .widget)
  }
}

// MARK: Controls

struct PowerControl: ControlWidget {
  var body: some ControlWidgetConfiguration {
    StaticControlConfiguration(kind: "power.control") {
      ControlWidgetButton(action: PowerUp()) { Label("Power up", systemImage: "power") }
    }
    .displayName("Power up")
    .description("Wakes devbox.")
  }
}
struct SessionsControl: ControlWidget {
  var body: some ControlWidgetConfiguration {
    StaticControlConfiguration(kind: "sessions.control") {
      let n = Glance.kept(in: Standards.shared)?.needs.count ?? 0
      ControlWidgetButton(action: OpenPage(n > 0 ? "/" : "/sessions")) {
        Label(
          n > 0 ? Say.needs(n) : "Sessions",
          systemImage: n > 0 ? "questionmark.bubble.fill" : "terminal.fill")
      }
    }
    .displayName("Needs you")
    .description("Opens what waits for you, or your sessions.")
  }
}
