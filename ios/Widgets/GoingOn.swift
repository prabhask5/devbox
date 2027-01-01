import ActivityKit
import AppIntents
import Core
import Standards
import SwiftUI
import WidgetKit

/// What goes on after DevRex is left, in the Dynamic Island and on the Lock Screen: an agent at work, a wake, a sleep.
struct GoingOn: Widget {
  var body: some WidgetConfiguration {
    ActivityConfiguration(for: DevRexActivityAttributes.self) { context in
      VStack(spacing: 11) {
        HStack(spacing: 13) {
          StillEyes(mood(context.state), wide: 50)
          Told2(now: context.state)
          Count(now: context.state).font(Letters.font(20, .bold, .title)).frame(
            maxWidth: 92, alignment: .trailing)
        }
        Under(it: context.attributes, now: context.state)
      }
      .foregroundStyle(Ink.stageText)
      .padding(16)
      .activityBackgroundTint(Color(uiColor: .of(0x0E1225, 0.8)))
      .activitySystemActionForegroundColor(Ink.glow)
      .environment(\.colorScheme, .dark)
      .widgetURL(Ways.url(context.attributes.url))
    } dynamicIsland: { context in
      let (it, now) = (context.attributes, context.state)
      return DynamicIsland {
        DynamicIslandExpandedRegion(.leading) { StillEyes(mood(now), wide: 46).padding(.top, 4) }
        DynamicIslandExpandedRegion(.center) { Told2(now: now) }
        DynamicIslandExpandedRegion(.trailing) {
          Count(now: now).font(Letters.font(18, .bold, .title))
        }
        DynamicIslandExpandedRegion(.bottom) { Under(it: it, now: now) }
      } compactLeading: {
        StillEyes(mood(now), wide: 32)
      } compactTrailing: {
        Count(now: now).font(Letters.font(13, .semibold)).frame(maxWidth: 52)
      } minimal: {
        StillEyes(mood(now), wide: 24)
      }
      .widgetURL(Ways.url(it.url))
      .keylineTint(now.state == "need" ? Ink.asks : Ink.glow)
    }
  }
}

private func mood(_ now: DevRexActivityAttributes.ContentState) -> StillEyes.Mood {
  switch now.state {
  case "need": .asks
  case "fail", "stop", "failed": .bad
  case "sleep": .sleeps
  default: .calm
  }
}

private struct Told2: View {
  let now: DevRexActivityAttributes.ContentState
  var body: some View {
    VStack(alignment: .leading, spacing: 1) {
      Text(now.title).font(Letters.font(15, .semibold)).lineLimit(2)
      if !now.text.isEmpty {
        Text(now.text).font(Letters.font(13)).foregroundStyle(Ink.stageQuiet).lineLimit(1)
      }
    }
    .frame(maxWidth: .infinity, alignment: .leading)
  }
}

/// How far it is, how long is left, or for how long it goes on: counting by itself.
private struct Count: View {
  let now: DevRexActivityAttributes.ContentState
  var body: some View {
    Group {
      if now.isOver {
        Image(systemName: mood(now) == .bad ? "xmark" : "checkmark")
      } else if now.state == "need" {
        Image(systemName: "questionmark")
      } else if let done = now.done {
        Text("\(Int((done * 100).rounded()))%")
      } else if let began = now.startedAt {
        Text(Date(timeIntervalSince1970: Double(began)), style: .timer)
      }
    }
    .monospacedDigit().lineLimit(1).minimumScaleFactor(0.6).multilineTextAlignment(.trailing)
  }
}

/// A bar where it is known how far it is; the answers where an agent asks.
private struct Under: View {
  let it: DevRexActivityAttributes
  let now: DevRexActivityAttributes.ContentState
  var body: some View {
    if let done = now.done, !now.isOver {
      ProgressView(value: min(1, max(0, done))).tint(Ink.glow)
    } else if now.state == "need" {
      let id = it.about.replacing("session:", with: "")
      let one = Glance.kept(in: Standards.shared)?.needs.first { $0.id == id }
      let shows = Standards.shared.value(Bool.self, for: "question.shown") ?? true
      VStack(alignment: .leading, spacing: 9) {
        if shows, let question = one?.question {
          Text(question).font(Letters.font(14)).lineLimit(2)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        HStack(spacing: 8) {
          if shows, let one, let ask = one.ask {
            ForEach(one.answers, id: \.self) { label in
              Button(intent: AnswerIt(one.id, ask, label)) {
                word(label, label == one.answers.first)
              }
            }
          }
          Button(intent: OpenPage(it.url)) { word("Open", one?.answers.isEmpty ?? true) }
        }
        .buttonStyle(.plain)
      }
    }
  }
  private func word(_ words: String, _ main: Bool) -> some View {
    Text(words).font(Letters.font(14, .semibold)).lineLimit(1).minimumScaleFactor(0.7)
      .frame(maxWidth: .infinity, minHeight: 36)
      .foregroundStyle(main ? Ink.dark : .white)
      .background(main ? Ink.amber : .white.opacity(0.16), in: .capsule)
  }
}
