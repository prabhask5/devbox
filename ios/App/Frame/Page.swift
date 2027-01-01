import Core
import SwiftUI

/// How large the screen is, and how much of it the clock takes.
struct ScreenSize: Equatable {
  var width = 402.0
  var height = 874.0
  var top = 59.0
  var bottom = 34.0
}
extension EnvironmentValues {
  @Entry var screen = ScreenSize()
  /// Which page of the stack this is.
  @Entry var leaf = 0
  /// Whether the page is the one that is looked at. What moves on and on rests otherwise.
  @Entry var seen = true
}

/// A page that scrolls: its big title or, with a way back, round keys at the top; its blocks; room for what floats.
struct Page<End: View, Tools: View, Content: View>: View {
  let title: String?
  /// Smaller, under the keys at the top: a page that one goes back from.
  let isInner: Bool
  let about: String?
  let size: Double
  let end: End
  let tools: Tools
  let content: Content

  @Environment(Desk.self) private var desk
  @Environment(\.leaf) private var leaf
  @Environment(\.screen) private var screen
  @State private var at = ScrollPosition(edge: .top)

  init(
    _ title: String?, size: Double = 33, @ViewBuilder end: () -> End = { EmptyView() },
    @ViewBuilder content: () -> Content
  ) where Tools == EmptyView {
    (self.title, isInner, about, self.size) = (title, false, nil, size)
    (self.end, tools, self.content) = (end(), EmptyView(), content())
  }
  init(
    back title: String?, about: String? = nil, size: Double = 25,
    @ViewBuilder end: () -> End = { EmptyView() },
    @ViewBuilder tools: () -> Tools = { EmptyView() }, @ViewBuilder content: () -> Content
  ) {
    (self.title, isInner, self.about, self.size) = (title, true, about, size)
    (self.end, self.tools, self.content) = (end(), tools(), content())
  }

  var body: some View {
    let foot = desk.feet[leaf] ?? 0
    ScrollView {
      VStack(alignment: .leading, spacing: 0) {
        Blocks {
          if title != nil || End.self != EmptyView.self { head }
          content
        }
      }
      .foregroundStyle(Ink.text)
      .padding(.top, screen.top + (isInner ? 58 : 5))
      .padding(.horizontal, 16)
      .padding(.bottom, max(desk.top.place.hasBar ? 118 : 44, foot + 24))
      .frame(maxWidth: .infinity, minHeight: screen.height, alignment: .topLeading)
    }
    .scrollPosition($at)
    .scrollIndicators(.hidden)
    .scrollDismissesKeyboard(.interactively)
    .dissolves(keys: isInner, foot: desk.top.place.hasBar ? 118 : foot > 0 ? foot + 30 : 0)
    .ignoresSafeArea(.container)
    .onScrollGeometryChange(for: Double.self) {
      $0.contentOffset.y + $0.contentInsets.top
    } action: {
      desk.scrolled(leaf, from: $0, to: $1)
    }
    .onChange(of: desk.toTop) {
      if desk.top.id == leaf { withAnimation(.easeOut(duration: 0.35)) { at.scrollTo(edge: .top) } }
    }
    .background { Ground() }
    .overlay(alignment: .top) { if isInner { Tops(title: nil) { tools } } }
  }

  @ViewBuilder private var head: some View {
    VStack(alignment: .leading, spacing: 4) {
      HStack(alignment: .center, spacing: 12) {
        if let title {
          Text(title).face(size, .bold, .title, most: 1.35).tracking(-0.02 * size)
            .contentTransition(.numericText())
            .fixedSize(horizontal: false, vertical: true)
            .accessibilityAddTraits(.isHeader)
        }
        Spacer(minLength: 0)
        end
      }
      .frame(minHeight: isInner ? 30 : 46)
      if let about { Text(about).face(15.5).foregroundStyle(Ink.quiet) }
    }
    .padding(.bottom, 14)
  }
}

/// The ground of a page, with rings of his steps in its upper corner.
struct Ground: View {
  var body: some View {
    Ink.page.overlay(alignment: .topTrailing) {
      Canvas { c, size in
        for i in 1...5 {
          let r = Double(i) * 59
          c.stroke(
            Path(ellipseIn: CGRect(x: size.width - r, y: -r, width: 2 * r, height: 2 * r)),
            with: .color(Ink.text.opacity(0.06 * (1 - Double(i - 1) / 5))), lineWidth: 1)
        }
      }
      .frame(height: 320)
    }
    .ignoresSafeArea()
    .accessibilityHidden(true)
  }
}

/// The blocks of a page: each comes a little after the one over it when one goes to another place of the bar.
struct Blocks<Content: View>: View {
  @ViewBuilder let content: Content
  @Environment(Desk.self) private var desk
  @Environment(\.leaf) private var leaf
  @Environment(\.accessibilityReduceMotion) private var calm
  @State private var there = true
  @State private var from = 0.0

  var body: some View {
    Group(subviews: content) { all in
      ForEach(Array(all.enumerated()), id: \.element.id) { i, one in
        let n = Double(min(i, 8))
        one
          .offset(x: there ? 0 : from * (26 + 9 * n))
          .opacity(there ? 1 : 0)
          .animation(there ? Move.tab.delay(0.026 * n) : nil, value: there)
      }
    }
    .onAppear {
      guard desk.isTurn, desk.leaves.count == 1, desk.top.id == leaf, !calm else { return }
      (from, there) = (desk.side, false)
      Task { there = true }
    }
  }
}

extension View {
  /// What scrolls dissolves before the clock and before what floats at the foot, so that no words stand under glass.
  /// Nor under the round keys at its top, where it has them.
  func dissolves(keys: Bool, foot: Double = 0) -> some View {
    modifier(Dissolving(keys: keys, foot: foot))
  }
}
private struct Dissolving: ViewModifier {
  let keys: Bool
  let foot: Double
  @Environment(\.screen) private var screen
  func body(content: Content) -> some View {
    content
      .scrollEdgeEffectHidden(true, for: .all)
      .overlay(alignment: .top) {
        LinearGradient(
          stops: [
            .init(color: Ink.page, location: 0),
            .init(color: Ink.page.opacity(0.94), location: keys ? 0.72 : 0.62),
            .init(color: Ink.page.opacity(0), location: 1),
          ], startPoint: .top, endPoint: .bottom
        )
        .frame(height: screen.top + (keys ? 62 : 8)).allowsHitTesting(false).ignoresSafeArea()
      }
      .overlay(alignment: .bottom) {
        if foot > 0 {
          LinearGradient(
            stops: [
              .init(color: Ink.page.opacity(0), location: 0),
              .init(color: Ink.page.opacity(0.88), location: 0.45),
              .init(color: Ink.page, location: 1),
            ], startPoint: .top, endPoint: .bottom
          )
          .frame(height: foot).allowsHitTesting(false).ignoresSafeArea()
        }
      }
  }
}

/// The round keys over a page that one goes back from.
struct Tops<End: View>: View {
  let title: String?
  let end: End
  @Environment(Desk.self) private var desk
  @Environment(\.screen) private var screen
  init(title: String?, @ViewBuilder end: () -> End) { (self.title, self.end) = (title, end()) }
  var body: some View {
    GlassEffectContainer(spacing: 8) {
      HStack(spacing: 8) {
        Round(.back, "Back") { desk.back() }
        Spacer(minLength: 0)
        end
      }
    }
    .overlay {
      if let title {
        Text(title).face(16, .semibold, .title, most: 1.2).lineLimit(1).padding(.horizontal, 60)
          .allowsHitTesting(false)
      }
    }
    .foregroundStyle(Ink.text)
    .padding(.horizontal, 16)
    .padding(.top, screen.top - 1)
    .ignoresSafeArea(.container)
  }
}

extension View {
  /// A bar of glass at the foot of a page that has no place in the bar: what is sent, whom it reaches.
  func foot<Bar: View>(@ViewBuilder _ bar: () -> Bar) -> some View {
    modifier(Footed(bar: bar()))
  }
  /// It stands at the foot, over the keyboard, and the page keeps room for it.
  func stands<Bar: View>(@ViewBuilder _ bar: () -> Bar) -> some View {
    modifier(Standing(bar: bar()))
  }
}
private struct Footed<Bar: View>: ViewModifier {
  let bar: Bar
  func body(content: Content) -> some View {
    content.stands {
      HStack(spacing: 10) { bar }
        .face(15, .semibold)
        .foregroundStyle(Ink.text)
        .padding(.leading, 20).padding(.trailing, 8).padding(.vertical, 8)
        .frame(maxWidth: .infinity, minHeight: 58)
        .glassEffect(.regular, in: .rect(cornerRadius: 29, style: .continuous))
        .padding(.horizontal, 16)
    }
  }
}
private struct Standing<Bar: View>: ViewModifier {
  let bar: Bar
  @Environment(Desk.self) private var desk
  @Environment(\.leaf) private var leaf
  func body(content: Content) -> some View {
    content
      .overlay(alignment: .bottom) {
        bar
          .onGeometryChange(for: Double.self) {
            $0.size.height
          } action: {
            desk.feet[leaf] = $0 + 22
          }
          .padding(.bottom, desk.keyboard > 0 ? desk.keyboard + 8 : 22)
          .ignoresSafeArea(.container)
      }
      .onDisappear { desk.feet[leaf] = nil }
  }
}

/// A page's contents: as they were read, or its shape, or why there is nothing.
struct Loaded<Value, Content: View, Form: View>: View {
  let value: Value?
  let topic: Topic
  /// What it says where it is gone.
  var gone: (RexState, String, String, String, () -> Void)?
  @ViewBuilder let content: (Value) -> Content
  @ViewBuilder let form: () -> Form
  @Environment(Desk.self) private var desk

  init(
    _ value: Value?, _ topic: Topic, gone: (RexState, String, String, String, () -> Void)? = nil,
    @ViewBuilder content: @escaping (Value) -> Content, @ViewBuilder form: @escaping () -> Form
  ) {
    (self.value, self.topic, self.gone, self.content, self.form) = (
      value, topic, gone, content, form
    )
  }

  var body: some View {
    let missing = desk.dev.missing(topic)
    if let gone, missing == .gone {
      Empty(gone.0, gone.1, gone.2) { Key(gone.3, .main, action: gone.4) }.padding(.top, 50)
    } else if let value {
      content(value)
    } else {
      switch missing {
      case nil: Reading { form() }
      case .gone:
        Empty(.lost, "Nothing is there", "What it led to may be gone.") {
          Key("To the first page", .main) { desk.turn(to: .home) }
        }
        .padding(.top, 50)
      case .asleep:
        Empty(.moon, "devbox is asleep", "What was not opened before stays on it until it wakes.") {
          PowerKey()
        }
        .padding(.top, 50)
      case .noSignal:
        Empty(
          .signal, "Not on this phone yet",
          "Without a line to devbox only what you opened before is here."
        ) { again }
        .padding(.top, 50)
      case .failed(let why):
        Empty(.fault, "This did not arrive", why ?? "devbox did not answer.") { again }
          .padding(.top, 50)
      }
    }
  }
  private var again: some View { Again(topic: topic) }

  private struct Again: View {
    let topic: Topic
    @Environment(Desk.self) private var desk
    @State private var tries = false
    var body: some View {
      Key("Try again", .main, waits: tries) {
        tries = true
        Task {
          await desk.dev.read(topic)
          tries = false
        }
      }
    }
  }
}

/// *Power up*.
struct PowerKey: View {
  var size = Key.Size.row
  @Environment(Desk.self) private var desk
  var body: some View {
    Key("Power up", .main, size, of: .wake, sign: .power) { desk.wakes() }
  }
}

/// devbox sleeps, and this is how it stood.
struct AsleepBar: View {
  let since: Date?
  @Environment(Desk.self) private var desk
  var body: some View {
    HStack(spacing: 12) {
      Sign(.moon)
      VStack(alignment: .leading, spacing: 0) {
        Text("devbox is asleep").face(15.5, .semibold)
        if let since {
          Text("As it stood \(Say.span(desk.now.timeIntervalSince(since))) ago").face(13.5)
            .foregroundStyle(Ink.stageQuiet)
        }
      }
      .frame(maxWidth: .infinity, alignment: .leading)
      Key("Power up", .main, .small, of: .wake) { desk.wakes() }
    }
    .foregroundStyle(Ink.stageText)
    .padding(.leading, 16).padding(.trailing, 12).padding(.vertical, 12)
    .background(Color(uiColor: .of(0x1A2146)), in: .rect(cornerRadius: 24, style: .continuous))
    .environment(\.colorScheme, .dark)
    .padding(.bottom, 12)
  }
}
/// Its pill beside a title.
struct AsleepPill: View {
  var body: some View {
    Chip(back: Ink.card, height: 38) {
      Sign(.moon, 15)
      Text("asleep")
    }
  }
}
extension View {
  /// Grey, and not to be pressed: how it stood before.
  func grey(_ on: Bool) -> some View {
    saturation(on ? 0.05 : 1).opacity(on ? 0.55 : 1).allowsHitTesting(!on)
  }
}
