import Core
import SwiftUI

/// What arrives while DevRex is open: it grows out of the Dynamic Island, black, and turns to glass. His eyes are in it
/// and say by themselves how things are.
@MainActor @Observable
final class Isle {
  struct News: Identifiable {
    enum Mark: Equatable {
      case eyes(Eyes.Mood)
      /// It goes to sleep then: a ring runs out round the seconds.
      case sleeps(Date)
    }
    /// Another one with the same key takes its place.
    let key: String
    var mark = Mark.eyes(.good)
    let title: String
    var words: String?
    var button: String?
    /// Seconds. Nil: until it is taken back.
    var stays: Double? = 3.6
    /// What asks goes before what tells.
    var asks = false
    var act: (() -> Void)?
    var id: String { key }
  }
  private(set) var shown: News?
  private var line: [News] = []
  @ObservationIgnored private var timer: Task<Void, Never>?

  func say(_ news: News) {
    if let now = shown, now.key != news.key, now.asks, !news.asks {
      line.removeAll { $0.key == news.key }
      line.append(news)
      return
    }
    show(news)
  }
  func take(back key: String) {
    line.removeAll { $0.key == key }
    if shown?.key == key { goOn() }
  }
  func goes() { goOn() }

  private func show(_ news: News) {
    timer?.cancel()
    withAnimation(Move.island) { shown = news }
    AccessibilityNotification.Announcement(
      [news.title, news.words].compactMap { $0 }.joined(separator: " ")
    ).post()
    guard let stays = news.stays else { return }
    timer = Task {
      try? await Task.sleep(for: .seconds(stays))
      if !Task.isCancelled { goOn() }
    }
  }
  private func goOn() {
    timer?.cancel()
    withAnimation(.timingCurve(0.3, 1.1, 0.4, 1, duration: 0.42)) { shown = nil }
    guard !line.isEmpty else { return }
    timer = Task {
      try? await Task.sleep(for: .milliseconds(460))
      if !Task.isCancelled, !line.isEmpty { show(line.removeFirst()) }
    }
  }
}

struct IsleView: View {
  let isle: Isle
  @Environment(\.screen) private var screen
  @Environment(\.accessibilityReduceMotion) private var calm
  @Environment(\.accessibilityReduceTransparency) private var solid
  @State private var glass = false

  var body: some View {
    let news = isle.shown
    let open = news != nil
    let size =
      open
      ? CGSize(
        width: min(screen.width - 24, 378), height: news?.button == nil && !isSleep(news) ? 88 : 104
      )
      : CGSize(width: 126, height: 37)
    let shape = RoundedRectangle(cornerRadius: open ? 44 : 19, style: .continuous)
    ZStack {
      if let news {
        words(news)
          .id(news.key)
          .transition(
            .asymmetric(
              insertion: .scale(scale: 0.86).combined(with: .opacity)
                .animation(.easeOut(duration: 0.2).delay(0.12)),
              removal: .opacity.animation(.easeOut(duration: 0.12))))
      }
    }
    .frame(width: size.width, height: size.height)
    .background { shape.fill(.black.opacity(glass && !solid ? 0.5 : 1)) }
    .glassEffect(glass && !solid ? .regular : .identity, in: shape)
    .clipShape(shape)
    .contentShape(shape)
    .onTapGesture { if let news { act(news) } }
    .gesture(
      DragGesture(minimumDistance: 8).onEnded {
        if $0.translation.height < -12, news?.stays != nil { isle.goes() }
      }
    )
    .environment(\.colorScheme, .dark)
    .opacity(open ? 1 : 0.001)
    .padding(.top, 11)
    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
    .ignoresSafeArea()
    .allowsHitTesting(open)
    .task(id: open) {
      guard open else {
        glass = false
        return
      }
      try? await Task.sleep(for: .milliseconds(380))
      withAnimation(.easeOut(duration: 0.3)) { glass = true }
    }
    .accessibilityHidden(!open)
  }

  private func isSleep(_ news: Isle.News?) -> Bool {
    if case .sleeps = news?.mark { true } else { false }
  }

  private func act(_ news: Isle.News) {
    guard news.act != nil || news.stays != nil else { return }
    Feel.play(.tap)
    isle.goes()
    news.act?()
  }

  private func words(_ news: Isle.News) -> some View {
    HStack(spacing: 13) {
      switch news.mark {
      case .eyes(let mood): Eyes(mood, wide: 46)
      case .sleeps(let at): Countdown(until: at)
      }
      VStack(alignment: .leading, spacing: 1) {
        Text(news.title).font(Letters.font(15, .semibold)).lineLimit(2)
        if let words = news.words {
          Text(words).font(Letters.font(13.5)).foregroundStyle(Ink.stageQuiet).lineLimit(2)
        }
      }
      .minimumScaleFactor(0.85)
      .foregroundStyle(Ink.stageText)
      .frame(maxWidth: .infinity, alignment: .leading)
      if let button = news.button {
        Button {
          act(news)
        } label: {
          Text(button).font(Letters.font(13.5, .semibold))
            .foregroundStyle(news.asks ? Ink.dark : Ink.stageText)
            .padding(.horizontal, 13).frame(minHeight: 34)
            .background(news.asks ? Ink.amber : .white.opacity(0.16), in: .capsule)
            .contentShape(.rect.inset(by: -6))
        }
        .buttonStyle(Gives(scale: 0.93))
      }
    }
    .padding(.horizontal, 20).padding(.top, 22)
  }
}

/// Seconds in a ring that runs out.
struct Countdown: View {
  let until: Date
  var body: some View {
    TimelineView(.periodic(from: .now, by: 1)) { at in
      let left = max(0, until.timeIntervalSince(at.date))
      ZStack {
        Circle().stroke(Color(uiColor: .of(0x2B3460)), lineWidth: 4)
        Circle().trim(from: 0, to: min(1, left / 60))
          .stroke(Ink.blue, style: StrokeStyle(lineWidth: 4, lineCap: .round))
          .rotationEffect(.degrees(-90)).animation(.linear(duration: 1), value: left)
        Text("\(Int(left.rounded()))").font(Letters.font(17, .semibold)).monospacedDigit()
          .foregroundStyle(Ink.stageText).contentTransition(.numericText(countsDown: true))
      }
      .frame(width: 48, height: 48)
    }
  }
}
