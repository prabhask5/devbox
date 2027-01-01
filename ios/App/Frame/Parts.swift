import Core
import SwiftUI

// What every page is made of. Words come as they are; nothing here asks the server by itself.

// MARK: Buttons

/// A button. `of:` is what it does on the server: then it waits by itself (his eyes stand in it from 120 ms on), keeps
/// its size and takes no second press.
struct Key: View {
  enum Style { case plain, main, glass, red, dark, soft }
  enum Size { case small, row, wide }

  let words: String
  var style = Style.plain
  var size = Size.row
  var of: Deed?
  /// At work with something that is no deed.
  var waits = false
  var off = false
  var sign: Glyph?
  let action: () -> Void

  @Environment(Desk.self) private var desk

  init(
    _ words: String, _ style: Style = .plain, _ size: Size = .row, of: Deed? = nil,
    waits: Bool = false, off: Bool = false, sign: Glyph? = nil, action: @escaping () -> Void
  ) {
    (self.words, self.style, self.size, self.of) = (words, style, size, of)
    (self.waits, self.off, self.sign, self.action) = (waits, off, sign, action)
  }

  var body: some View {
    let works = waits || (of.map { desk.dev.showsWork($0) } ?? false)
    let busy = works || (of.map { desk.dev.isAtWork($0) } ?? false)
    Button {
      guard !busy, !off else { return }
      action()
    } label: {
      HStack(spacing: 7) {
        if let sign { Sign(sign, size == .small ? 14 : 16) }
        if !words.isEmpty { Text(words).multilineTextAlignment(.center) }
      }
      .opacity(works ? 0 : 1)
      .overlay { if works { Eyes(.work) } }
    }
    .buttonStyle(KeyLook(style: off && !works ? .plain : style, size: size, off: off && !works))
    .disabled(off)
    .accessibilityValue(works ? "at work" : "")
  }
}

struct KeyLook: ButtonStyle {
  var style = Key.Style.plain
  var size = Key.Size.row
  /// Nothing to press yet: without its colour, and its words can still be read.
  var off = false
  @Environment(\.accessibilityReduceMotion) private var calm

  func makeBody(configuration: Configuration) -> some View {
    let down = configuration.isPressed
    configuration.label
      .face(size == .small ? 13.5 : 15, .semibold)
      .foregroundStyle(off ? Ink.faint : ink)
      .padding(.horizontal, size == .small ? 13 : 18)
      .padding(.vertical, 5)
      .frame(maxWidth: size == .wide ? .infinity : nil)
      .frame(minHeight: size == .small ? 34 : size == .row ? 42 : 50)
      .modifier(Ground(style: style))
      .scaleEffect(down && !calm ? 0.93 : 1)
      .opacity(down && calm ? 0.7 : 1)
      .animation(Move.touch, value: down)
      .contentShape(.rect.inset(by: size == .small ? -5 : -1))
      .onChange(of: down) { if down { Feel.play(.tap) } }
  }

  private var ink: Color {
    switch style {
    case .main: Ink.onKey
    case .red: Color(uiColor: .of(0x260B0A))
    case .dark: .white
    case .soft: Ink.dark
    case .plain, .glass: Ink.text
    }
  }

  private struct Ground: ViewModifier {
    let style: Key.Style
    func body(content: Content) -> some View {
      switch style {
      case .glass: content.glassEffect(.regular, in: .capsule)
      case .red: content.background { Shine(fill: Ink.fault) }
      case .main: content.background { Shine(fill: Ink.key) }
      case .dark: content.background(Ink.dark, in: .capsule)
      case .soft: content.background(Ink.dark.opacity(0.12), in: .capsule)
      case .plain: content.background(Ink.raised, in: .capsule)
      }
    }
  }
  private struct Shine: View {
    let fill: Color
    var body: some View {
      Capsule().fill(fill)
        .overlay {
          Capsule().fill(
            LinearGradient(
              stops: [
                .init(color: .white.opacity(0.28), location: 0),
                .init(color: .clear, location: 0.5),
              ], startPoint: .topLeading, endPoint: .bottomTrailing))
        }
    }
  }
}

/// A round button of glass with a sign in it.
struct Round: View {
  let sign: Glyph
  let name: String
  var on = false
  var tint: Color?
  var size = 44.0
  var of: Deed?
  var waits = false
  let action: () -> Void
  @Environment(Desk.self) private var desk

  init(
    _ sign: Glyph, _ name: String, on: Bool = false, tint: Color? = nil, size: Double = 44,
    of: Deed? = nil, waits: Bool = false, action: @escaping () -> Void
  ) {
    (self.sign, self.name, self.on, self.tint) = (sign, name, on, tint)
    (self.size, self.of, self.waits, self.action) = (size, of, waits, action)
  }

  var body: some View {
    let works = waits || (of.map { desk.dev.showsWork($0) } ?? false)
    Button {
      guard !works, !(of.map { desk.dev.isAtWork($0) } ?? false) else { return }
      Feel.play(.tap)
      action()
    } label: {
      Group {
        if works { Eyes(.work) } else { Sign(sign, 20, fixed: true) }
      }
      .foregroundStyle(tint != nil ? Ink.onKey : on ? Ink.mint : Ink.text)
      .frame(width: size, height: size)
      .contentShape(.circle)
    }
    .buttonStyle(.plain)
    .glassEffect(.regular.tint(tint).interactive(), in: .circle)
    .accessibilityLabel(name)
    .accessibilityValue(works ? "at work" : "")
    .accessibilityAddTraits(on ? .isSelected : [])
  }
}

/// What gives way under the finger: a row, a card.
struct Gives: ButtonStyle {
  var scale = 0.98
  @Environment(\.accessibilityReduceMotion) private var calm
  func makeBody(configuration: Configuration) -> some View {
    configuration.label
      .background(configuration.isPressed ? Ink.pressed : .clear)
      .scaleEffect(configuration.isPressed && !calm ? scale : 1)
      .animation(Move.touch, value: configuration.isPressed)
  }
}

// MARK: His eyes

/// Two eyes in a visor: that something waits, and how things are. Nothing else in DevRex stands for a wait.
struct Eyes: View {
  enum Mood { case calm, work, good, asks, bad, sleeps }
  let mood: Mood
  let wide: Double
  @Environment(\.accessibilityReduceMotion) private var calm
  @State private var far = false
  @State private var shut = false

  init(_ mood: Mood = .calm, wide: Double = 30) { (self.mood, self.wide) = (mood, wide) }

  var body: some View {
    let k = wide / 44
    let color = mood == .asks ? Ink.asks : mood == .bad ? Ink.fault : Ink.glow
    ZStack {
      RoundedRectangle(cornerRadius: 10 * k, style: .continuous).fill(Ink.visor)
        .overlay {
          RoundedRectangle(cornerRadius: 10 * k, style: .continuous)
            .strokeBorder(color.opacity(0.27), lineWidth: 1)
        }
      HStack(spacing: 6 * k) {
        Eye().fill(color)
        Eye().fill(color).scaleEffect(x: -1)
      }
      .frame(width: 26 * k, height: 7.5 * k)
      .scaleEffect(x: 1, y: mood == .sleeps ? 0.2 : shut ? 0.1 : mood == .asks ? 1.25 : 1)
      .offset(x: mood == .work ? (far ? 3.5 : -3.5) * k : 0)
      .opacity(mood == .sleeps ? 0.7 : 1)
    }
    .frame(width: wide, height: wide * 26 / 44)
    .task(id: mood) {
      guard !calm else { return }
      (far, shut) = (false, false)
      if mood == .work {
        withAnimation(.easeInOut(duration: 0.7).repeatForever(autoreverses: true)) { far = true }
      } else if mood == .good {
        withAnimation(.easeOut(duration: 0.12)) { shut = true }
        try? await Task.sleep(for: .milliseconds(140))
        withAnimation(.easeOut(duration: 0.18)) { shut = false }
      }
    }
    .accessibilityHidden(true)
  }

  private nonisolated struct Eye: Shape {
    func path(in r: CGRect) -> Path {
      Path {
        $0.move(to: r.origin)
        $0.addLine(to: CGPoint(x: r.maxX, y: r.height * 0.14))
        $0.addLine(to: CGPoint(x: r.width * 0.94, y: r.maxY))
        $0.addLine(to: CGPoint(x: r.width * 0.08, y: r.maxY))
        $0.closeSubpath()
      }
    }
  }
}

// MARK: Lights and badges

/// How a session stands, as a light.
struct Light: View {
  let color: Color
  var glows = false
  var size = 8.0
  init(_ color: Color, glows: Bool = false, size: Double = 8) {
    (self.color, self.glows, self.size) = (color, glows, size)
  }
  init(_ state: Session.State) {
    switch state {
    case .working: self.init(Ink.mint, glows: true)
    case .asking: self.init(Ink.amber)
    case .failed, .ended: self.init(Ink.coral)
    case .paused: self.init(Ink.blue)
    case .idle: self.init(Ink.gray)
    }
  }
  var body: some View {
    Circle().fill(color).frame(width: size, height: size)
      .background {
        if glows { Circle().fill(color.opacity(0.35)).frame(width: size * 2, height: size * 2) }
      }
      .accessibilityHidden(true)
  }
}

/// Four bars that move while something runs. They rest when the page isn't looked at.
struct Pulse: View {
  @Environment(\.seen) private var seen
  @Environment(\.accessibilityReduceMotion) private var calm
  @State private var up = false
  var body: some View {
    HStack(spacing: 2.5) {
      ForEach(0..<4, id: \.self) { i in
        Capsule().fill(Ink.mint).frame(width: 3, height: 14)
          .scaleEffect(y: up ? 1 : [0.45, 0.8, 0.3, 0.65][i])
          .animation(
            seen && !calm
              ? .easeInOut(duration: [0.7, 0.9, 0.62, 0.8][i]).repeatForever(autoreverses: true)
              : .default, value: up)
      }
    }
    .frame(height: 16)
    .onChange(of: seen && !calm, initial: true) { up = seen && !calm }
    .accessibilityHidden(true)
  }
}

/// Who works: an agent in its colour, or a sign.
struct Badge: View {
  let sign: Glyph
  let back: Color
  let ink: Color
  let size: Double

  init(_ agent: Agent, size: Double = 34) {
    self.size = size
    switch agent {
    case .claude: (sign, back, ink) = (.cc, Ink.peach, Ink.dark)
    case .codex: (sign, back, ink) = (.cx, Ink.blue, Ink.dark)
    case .opencode: (sign, back, ink) = (.oc, Ink.lilac, Ink.dark)
    case .terminal: (sign, back, ink) = (.shell, Ink.high, Ink.text)
    }
  }
  init(_ sign: Glyph, back: Color = Ink.raised, ink: Color = Ink.text, size: Double = 34) {
    (self.sign, self.back, self.ink, self.size) = (sign, back, ink, size)
  }
  var body: some View {
    Sign(sign, size * 0.59, fixed: true)
      .foregroundStyle(ink)
      .frame(width: size, height: size)
      .background(back, in: .rect(cornerRadius: size * 0.32, style: .continuous))
      .accessibilityHidden(true)
  }
}

/// A small capsule with something in it; pressed where it has an action.
struct Chip<Content: View>: View {
  var on = false
  var back = Ink.pressed
  var height = 34.0
  var action: (() -> Void)?
  @ViewBuilder let content: Content

  var body: some View {
    if let action {
      Button {
        Feel.play(.tick)
        action()
      } label: {
        inside
      }
      .buttonStyle(Gives(scale: 0.94)).clipShape(.capsule)
      .accessibilityAddTraits(on ? .isSelected : [])
    } else {
      inside
    }
  }
  private var inside: some View {
    HStack(spacing: 7) { content }
      .face(13.5, .semibold, most: 1.4).lineLimit(1)
      .foregroundStyle(on ? Ink.onKey : Ink.quiet)
      .padding(.horizontal, 12)
      .frame(minHeight: height)
      .background(on ? Ink.key : back, in: .capsule)
      .contentShape(.capsule)
  }
}

// MARK: Cards and rows

/// Rows on one card, with a line between two of them.
struct Rows<Content: View>: View {
  /// Where the line begins.
  var inset = 60.0
  @ViewBuilder let content: Content
  var body: some View {
    VStack(spacing: 0) {
      Group(subviews: content) { all in
        ForEach(all) { one in
          if one.id != all.first?.id {
            Rectangle().fill(Ink.line).frame(height: 1).padding(.leading, inset)
          }
          one
        }
      }
    }
    .card()
  }
}

/// What leads it, a line, a quiet line, what ends it.
struct Row<Lead: View, End: View>: View {
  let title: String
  let line: String?
  /// Long words go on in another line.
  let wraps: Bool
  let action: (() -> Void)?
  let lead: Lead
  let end: End
  @Environment(\.dynamicTypeSize) private var type

  init(
    _ title: String, _ line: String? = nil, wraps: Bool = false, action: (() -> Void)? = nil,
    @ViewBuilder lead: () -> Lead, @ViewBuilder end: () -> End
  ) {
    (self.title, self.line, self.wraps, self.action) = (title, line, wraps, action)
    (self.lead, self.end) = (lead(), end())
  }

  var body: some View {
    if let action {
      Button(action: action) { inside }.buttonStyle(Gives(scale: 1))
    } else {
      inside
    }
  }

  private var inside: some View {
    let big = type.isAccessibilitySize
    let way =
      big && End.self != Forward.self && End.self != Switch.self
      ? AnyLayout(VStackLayout(alignment: .leading, spacing: 8))
      : AnyLayout(HStackLayout(spacing: 12))
    return way {
      HStack(spacing: 12) {
        lead
        VStack(alignment: .leading, spacing: 1) {
          Text(title).face(15.5, .semibold).lineLimit(wraps || big ? nil : 1)
          if let line, !line.isEmpty {
            Text(line).face(13.5).foregroundStyle(Ink.faint).lineLimit(wraps || big ? nil : 1)
          }
        }
        .multilineTextAlignment(.leading)
        .frame(maxWidth: .infinity, alignment: .leading)
      }
      end
        .face(13.5).foregroundStyle(Ink.faint)
    }
    .padding(.horizontal, 14)
    .padding(.vertical, 9)
    .frame(maxWidth: .infinity, minHeight: 64)
    .foregroundStyle(Ink.text)
    .contentShape(.rect)
  }
}
extension Row where Lead == EmptyView {
  init(
    _ title: String, _ line: String? = nil, wraps: Bool = false, action: (() -> Void)? = nil,
    @ViewBuilder end: () -> End
  ) {
    self.init(title, line, wraps: wraps, action: action, lead: { EmptyView() }, end: end)
  }
}
extension Row where Lead == Badge {
  init(
    _ sign: Glyph, _ title: String, _ line: String? = nil, wraps: Bool = true,
    action: (() -> Void)? = nil, @ViewBuilder end: () -> End
  ) {
    self.init(title, line, wraps: wraps, action: action, lead: { Badge(sign) }, end: end)
  }
}

/// A row that leads to a page or a sheet.
struct Leads: View {
  let sign: Glyph?
  let title: String
  let line: String?
  let action: () -> Void

  init(_ sign: Glyph, _ title: String, _ line: String? = nil, to action: @escaping () -> Void) {
    (self.sign, self.title, self.line, self.action) = (sign, title, line, action)
  }
  init(_ title: String, _ line: String? = nil, to action: @escaping () -> Void) {
    (sign, self.title, self.line, self.action) = (nil, title, line, action)
  }
  var body: some View {
    if let sign {
      Row(sign, title, line, action: action) { Forward() }
    } else {
      Row(title, line, wraps: true, action: action) { Forward() }
    }
  }
}

/// It leads somewhere.
struct Forward: View {
  var body: some View { Sign(.forward, 18).foregroundStyle(Ink.faint) }
}

/// A part of a page begins.
struct Heading<End: View>: View {
  let words: String
  let end: End
  init(_ words: String, @ViewBuilder end: () -> End) { (self.words, self.end) = (words, end()) }
  var body: some View {
    HStack {
      Text(words).face(14.5, .semibold, .title).accessibilityAddTraits(.isHeader)
      Spacer(minLength: 8)
      end
    }
    .foregroundStyle(Ink.text)
    .padding(.horizontal, 4).padding(.top, 24).padding(.bottom, 11)
  }
}
extension Heading where End == EmptyView {
  init(_ words: String) { self.init(words) { EmptyView() } }
}

/// Quiet words under something. `code` in backticks is set as code.
struct Foot: View {
  let words: String
  init(_ words: String) { self.words = words }
  var body: some View {
    Text(Told.line(words)).face(14).foregroundStyle(Ink.faint)
      .frame(maxWidth: .infinity, alignment: .leading)
      .padding(.horizontal, 4).padding(.vertical, 12)
  }
}

// MARK: Choices

/// One of a few, on glass.
struct Segments<Value: Hashable>: View {
  let all: [(value: Value, words: String)]
  let value: Value
  /// In the page and not over it: quieter.
  let quiet: Bool
  /// Something new is in these.
  let marks: Set<Value>
  let choose: (Value) -> Void
  @Namespace private var glass

  init(
    _ all: [(Value, String)], _ value: Value, quiet: Bool = false, marks: Set<Value> = [],
    choose: @escaping (Value) -> Void
  ) {
    self.all = all.map { ($0.0, $0.1) }
    (self.value, self.quiet, self.marks, self.choose) = (value, quiet, marks, choose)
  }

  var body: some View {
    HStack(spacing: 0) {
      ForEach(all, id: \.value) { one in
        let on = one.value == value
        Button {
          guard !on else { return }
          Feel.play(.tick, .latch)
          withAnimation(Move.lens) { choose(one.value) }
        } label: {
          Text(one.words).face(14, .semibold, most: 1.25).lineLimit(1)
            .foregroundStyle(on ? (quiet ? Ink.text : Ink.onKey) : Ink.quiet)
            .padding(.horizontal, 13)
            .frame(height: 36)
            .background {
              if on {
                Capsule().fill(quiet ? Ink.high : Ink.key)
                  .matchedGeometryEffect(id: "thumb", in: glass)
              }
            }
            .overlay(alignment: .topTrailing) {
              if marks.contains(one.value), !on {
                Light(Ink.lilac, glows: true).padding(5)
              }
            }
            .contentShape(.capsule)
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(on ? .isSelected : [])
      }
    }
    .padding(3)
    .modifier(Back(quiet: quiet))
  }
  private struct Back: ViewModifier {
    let quiet: Bool
    func body(content: Content) -> some View {
      if quiet {
        content.background(Ink.card, in: .capsule)
      } else {
        content.glassEffect(.regular, in: .capsule)
      }
    }
  }
}

/// Filters in a row that scrolls to the edges of the screen.
struct Filters: View {
  let all: [String]
  let value: String
  let choose: (String) -> Void
  var body: some View {
    ScrollViewReader { row in
      ScrollView(.horizontal) {
        HStack(spacing: 8) {
          ForEach(all, id: \.self) { one in
            Button {
              guard one != value else { return }
              Feel.play(.tick)
              choose(one)
            } label: {
              Text(one).face(14, .semibold, most: 1.4)
                .foregroundStyle(one == value ? Ink.onKey : Ink.quiet)
                .padding(.horizontal, 16).frame(minHeight: 38)
                .background(one == value ? Ink.key : Ink.card, in: .capsule)
                .contentShape(.capsule)
            }
            .buttonStyle(.plain)
            .accessibilityAddTraits(one == value ? .isSelected : [])
          }
        }
        .padding(.horizontal, 16)
      }
      .scrollIndicators(.hidden)
      .onAppear { row.scrollTo(value, anchor: .center) }
      .onChange(of: value) { withAnimation(Move.touch) { row.scrollTo(value, anchor: .center) } }
    }
    .padding(.horizontal, -16).padding(.bottom, 14)
  }
}

/// A switch. It moves over at once; who uses it puts it back when it fails.
struct Switch: View {
  let words: String
  let on: Bool
  let turn: (Bool) -> Void
  init(_ words: String, _ on: Bool, turn: @escaping (Bool) -> Void) {
    (self.words, self.on, self.turn) = (words, on, turn)
  }
  var body: some View {
    Toggle(
      words,
      isOn: Binding(
        get: { on },
        set: {
          Feel.play(.tick, .latch)
          turn($0)
        })
    )
    .labelsHidden()
    .tint(Color(uiColor: .of(0x3FBF9D)))
    .fixedSize()
  }
}

/// One of several lines in a sheet.
struct Option: View {
  let title: String
  var line: String?
  let on: Bool
  /// Several can be chosen: a square in place of a circle.
  var many = false
  let action: () -> Void
  init(
    _ title: String, _ line: String? = nil, on: Bool, many: Bool = false,
    action: @escaping () -> Void
  ) {
    (self.title, self.line, self.on, self.many, self.action) = (title, line, on, many, action)
  }
  var body: some View {
    Button {
      Feel.play(.tick)
      action()
    } label: {
      HStack(spacing: 12) {
        let shape = RoundedRectangle(cornerRadius: many ? 8 : 12, style: .continuous)
        shape.fill(on ? Ink.mint : .clear)
          .overlay { if !on { shape.strokeBorder(Ink.gray, lineWidth: 2) } }
          .overlay { if on { Sign(.tick, 15, fixed: true).foregroundStyle(Ink.onKey) } }
          .frame(width: 24, height: 24)
        VStack(alignment: .leading, spacing: 1) {
          Text(title).face(15.5, .semibold)
          if let line, !line.isEmpty { Text(line).face(13.5).foregroundStyle(Ink.faint) }
        }
        .multilineTextAlignment(.leading)
        .frame(maxWidth: .infinity, alignment: .leading)
      }
      .padding(.horizontal, 14).padding(.vertical, 12)
      .foregroundStyle(Ink.text)
      .contentShape(.rect)
    }
    .buttonStyle(Gives(scale: 1))
    .accessibilityAddTraits(on ? .isSelected : [])
  }
}

/// How hard an agent thinks: steps that light from the left. Tapped, or pulled along.
struct Dial: View {
  let all: [String]
  let at: Int
  let choose: (Int) -> Void
  @State private var wide = 1.0
  var body: some View {
    HStack(alignment: .bottom, spacing: 7) {
      ForEach(Array(all.enumerated()), id: \.offset) { i, words in
        VStack(spacing: 8) {
          RoundedRectangle(cornerRadius: 11, style: .continuous)
            .fill(
              i <= at
                ? AnyShapeStyle(
                  LinearGradient(
                    colors: [Ink.glow, Color(uiColor: .of(0x4C9C89))], startPoint: .top,
                    endPoint: .bottom)) : AnyShapeStyle(Ink.high)
            )
            .frame(height: 24 + Double(i) * 15)
            .scaleEffect(i == at ? 1.06 : 1, anchor: .bottom)
          Text(words).face(13, .semibold, most: 1.2).lineLimit(1).minimumScaleFactor(0.6)
            .foregroundStyle(i == at ? Ink.text : Ink.quiet)
        }
        .frame(maxWidth: .infinity)
        .contentShape(.rect)
        .onTapGesture { to(i) }
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(i == at ? [.isButton, .isSelected] : .isButton)
      }
    }
    .animation(.easeOut(duration: 0.2), value: at)
    .onGeometryChange(for: Double.self) {
      $0.size.width
    } action: {
      wide = $0
    }
    .gesture(
      DragGesture(minimumDistance: 8).onChanged {
        to(min(all.count - 1, max(0, Int($0.location.x / wide * Double(all.count)))))
      })
  }
  private func to(_ i: Int) {
    guard i != at else { return }
    Feel.play(.tick, .notch)
    choose(i)
  }
}

/// The dial, as small as a letter.
struct Cells: View {
  let lit: Int
  let of: Int
  init(_ lit: Int, of: Int = 4) { (self.lit, self.of) = (lit, of) }
  var body: some View {
    HStack(alignment: .bottom, spacing: 2.5) {
      ForEach(0..<max(1, of), id: \.self) { i in
        RoundedRectangle(cornerRadius: 1.5).fill(i < lit ? Ink.mint : Ink.gray)
          .frame(width: 4, height: 5 + Double(i) * 2.6)
      }
    }
    .frame(height: 14, alignment: .bottom)
    .accessibilityHidden(true)
  }
}

// MARK: Fields

/// A name over what is typed or stands there.
struct Field<End: View>: View {
  let name: String
  let hint: String
  @Binding var text: String
  var secret = false
  var says: String?
  var keys = UIKeyboardType.default
  /// On the ground of a page and not in a card or a sheet.
  var onPage = false
  var done: () -> Void = {}
  let end: End

  init(
    _ name: String, _ hint: String, _ text: Binding<String>, secret: Bool = false,
    says: String? = nil, keys: UIKeyboardType = .default, onPage: Bool = false,
    done: @escaping () -> Void = {}, @ViewBuilder end: () -> End
  ) {
    self.onPage = onPage
    (self.name, self.hint, _text, self.secret) = (name, hint, text, secret)
    (self.says, self.keys, self.done, self.end) = (says, keys, done, end())
  }

  var body: some View {
    VStack(alignment: .leading, spacing: 5) {
      HStack(spacing: 10) {
        VStack(alignment: .leading, spacing: 0) {
          Text(name).face(12.5, most: 1.4).foregroundStyle(Ink.faint)
          Group {
            if secret {
              SecureField("", text: $text, prompt: prompt)
            } else {
              TextField("", text: $text, prompt: prompt)
            }
          }
          .face(16.5, .medium, most: 1.4)
          .foregroundStyle(Ink.text)
          .keyboardType(keys)
          .textInputAutocapitalization(keys == .default && !secret ? .sentences : .never)
          .autocorrectionDisabled(keys != .default || secret)
          .submitLabel(.done)
          .onSubmit(done)
          .accessibilityLabel(name)
        }
        end
      }
      .padding(.leading, 16).padding(.trailing, 8).padding(.vertical, 7)
      .frame(minHeight: 58)
      .background(onPage ? Ink.card : Ink.field, in: .rect(cornerRadius: 20, style: .continuous))
      .overlay {
        if says?.isEmpty == false {
          RoundedRectangle(cornerRadius: 20, style: .continuous)
            .strokeBorder(Ink.coral, lineWidth: 1.5)
        }
      }
      if let says, !says.isEmpty {
        Text(says).face(13.5).foregroundStyle(Ink.coral).padding(.leading, 16)
          .fixedSize(horizontal: false, vertical: true)
      }
    }
    .padding(.bottom, 9)
  }
  private var prompt: Text { Text(hint).foregroundStyle(Ink.faint) }
}
extension Field where End == EmptyView {
  init(
    _ name: String, _ hint: String, _ text: Binding<String>, secret: Bool = false,
    says: String? = nil, keys: UIKeyboardType = .default, onPage: Bool = false,
    done: @escaping () -> Void = {}
  ) {
    self.init(
      name, hint, text, secret: secret, says: says, keys: keys, onPage: onPage, done: done
    ) { EmptyView() }
  }
}

/// A name over something that only stands there, and can be copied.
struct Stands: View {
  let name: String
  let value: String
  var code = false
  let copy: () -> Void
  var body: some View {
    HStack(spacing: 10) {
      VStack(alignment: .leading, spacing: 0) {
        if !name.isEmpty { Text(name).face(12.5).foregroundStyle(Ink.faint) }
        Text(value).face(16, .medium, code ? .code : .text, most: 1.3).lineLimit(1)
          .truncationMode(.middle)
      }
      .frame(maxWidth: .infinity, alignment: .leading)
      Key("", .plain, .small, sign: .copy, action: copy)
        .accessibilityLabel("Copy \(name.isEmpty ? "it" : "the " + name.lowercased())")
    }
    .padding(.leading, 16).padding(.trailing, 8).padding(.vertical, 7)
    .frame(minHeight: 58)
    .foregroundStyle(Ink.text)
    .background(Ink.field, in: .rect(cornerRadius: 20, style: .continuous))
    .padding(.bottom, 9)
  }
}

/// To search with, on glass.
struct Search: View {
  let hint: String
  @Binding var text: String
  var looks = false
  init(_ hint: String, _ text: Binding<String>, looks: Bool = false) {
    (self.hint, _text, self.looks) = (hint, text, looks)
  }
  var body: some View {
    HStack(spacing: 10) {
      if looks { Eyes(.work) } else { Sign(.search).foregroundStyle(Ink.faint) }
      TextField("", text: $text, prompt: Text(hint).foregroundStyle(Ink.faint))
        .face(16, most: 1.4).foregroundStyle(Ink.text)
        .textInputAutocapitalization(.never).autocorrectionDisabled().submitLabel(.search)
        .accessibilityLabel(hint)
      if !text.isEmpty {
        Button {
          Feel.play(.tick)
          text = ""
        } label: {
          Sign(.cross, 16).foregroundStyle(Ink.faint).frame(width: 36, height: 44)
            .contentShape(.rect)
        }
        .buttonStyle(.plain).accessibilityLabel("Clear")
      }
    }
    .padding(.leading, 15).padding(.trailing, text.isEmpty ? 15 : 4)
    .frame(minHeight: 46)
    .glassEffect(.regular, in: .capsule)
    .padding(.bottom, 12)
  }
}

// MARK: Nothing there, and not there yet

/// A page or a part of it with nothing in it: he is there, at something that fits.
struct Empty<Keys: View>: View {
  let scene: RexState
  let title: String
  let line: String
  let small: Bool
  let keys: Keys
  @Environment(\.seen) private var seen

  init(
    _ scene: RexState, _ title: String, _ line: String, small: Bool = false,
    @ViewBuilder keys: () -> Keys
  ) {
    (self.scene, self.title, self.line, self.small, self.keys) = (scene, title, line, small, keys())
  }
  var body: some View {
    VStack(spacing: 0) {
      Rex(scene, cam: .scene).frame(height: small ? 220 : 300).padding(.horizontal, -6)
      Text(title).face(23, .bold, .title, most: 1.3).padding(.top, 4).padding(.bottom, 7)
        .accessibilityAddTraits(.isHeader)
      Text(line).face(15.5).foregroundStyle(Ink.quiet).frame(maxWidth: 310).padding(.bottom, 16)
      keys
    }
    .multilineTextAlignment(.center)
    .foregroundStyle(Ink.text)
    .frame(maxWidth: .infinity)
    .padding(.bottom, small ? 20 : 26)
  }
}
extension Empty where Keys == EmptyView {
  init(_ scene: RexState, _ title: String, _ line: String, small: Bool = false) {
    self.init(scene, title, line, small: small) { EmptyView() }
  }
}

/// A block of a page that is read: light goes through it.
struct Ghost: View {
  var width: Double?
  let height: Double
  var radius = 8.0
  init(_ width: Double? = nil, _ height: Double, radius: Double = 8) {
    (self.width, self.height, self.radius) = (width, height, radius)
  }
  var body: some View {
    RoundedRectangle(cornerRadius: radius, style: .continuous).fill(Ink.raised)
      .frame(maxWidth: width ?? .infinity).frame(height: height)
      .frame(maxWidth: .infinity, alignment: .leading)
  }
}

/// The shape of a page until it is there: nothing for 120 ms, then its blocks with light going through them, and after
/// four seconds he walks over them.
struct Reading<Content: View>: View {
  @ViewBuilder let content: Content
  @State private var seen = false
  @State private var long = false
  @State private var at = -1.0
  @Environment(\.accessibilityReduceMotion) private var calm
  init(@ViewBuilder content: () -> Content) { self.content = content() }
  var body: some View {
    VStack(alignment: .leading, spacing: 12) { content }
      .overlay {
        if !calm {
          LinearGradient(
            colors: [.clear, Ink.mint.opacity(0.2), .clear], startPoint: .leading,
            endPoint: .trailing
          )
          .rotationEffect(.degrees(12)).scaleEffect(1.6)
          .visualEffect { [at] view, g in view.offset(x: at * g.size.width * 1.6) }
          .mask { VStack(alignment: .leading, spacing: 12) { content } }
          .allowsHitTesting(false)
        }
      }
      .overlay(alignment: .top) {
        if long {
          VStack(spacing: 0) {
            Rex(.walk, cam: .walk).frame(width: 300, height: 240)
            Text("Fetching it from devbox").face(15, .semibold).foregroundStyle(Ink.quiet)
          }
          .padding(.top, 180).transition(.opacity)
        }
      }
      .opacity(seen ? 1 : 0)
      .task {
        try? await Task.sleep(for: .milliseconds(120))
        withAnimation(.easeOut(duration: 0.15)) { seen = true }
        withAnimation(.linear(duration: 1.6).repeatForever(autoreverses: false)) { at = 1 }
        try? await Task.sleep(for: .seconds(4))
        withAnimation(.easeOut(duration: 0.3)) { long = true }
      }
      .accessibilityElement().accessibilityLabel("It is being read")
  }
}
/// Rows that are read.
struct GhostRows: View {
  let count: Int
  init(_ count: Int) { self.count = count }
  var body: some View {
    VStack(spacing: 0) {
      ForEach(0..<count, id: \.self) { _ in
        HStack(spacing: 12) {
          RoundedRectangle(cornerRadius: 11).fill(Ink.raised).frame(width: 34, height: 34)
          VStack(alignment: .leading, spacing: 8) {
            Ghost(190, 13)
            Ghost(130, 10)
          }
        }
        .padding(.horizontal, 14).frame(height: 64)
      }
    }
    .card()
  }
}

extension View {
  /// A page comes over the shape it had.
  func comesIn() -> some View {
    transition(.opacity.animation(.timingCurve(0.22, 1, 0.3, 1, duration: 0.38)))
  }
}
