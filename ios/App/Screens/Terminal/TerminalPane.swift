import Core
import SwiftUI

/// A shell, or an agent's own terminal, from edge to edge. The keys a phone has not float over the keyboard, with a stick
/// that moves the cursor.
struct TerminalPane: View {
  let session: Session
  let line: Line
  /// The search is open.
  @Binding var finds: Bool
  @Environment(Desk.self) private var desk
  @Environment(\.screen) private var screen
  @Environment(\.openURL) private var openURL
  @State private var box = Box2()
  @State private var missed: Int?
  @State private var ctrl = false
  @State private var query = ""
  @State private var found: [Hit] = []
  @State private var at = 0
  @FocusState private var types: Bool

  struct Hit: Equatable {
    let line: Int
    let from: Int
  }

  static let look = TerminalLook(
    ground: 0x090C1A, words: 0xDBE3F5, cursor: 0x8FE8CF,
    colours: [
      0x1D2445, 0xF2B0A9, 0x8FE8CF, 0xF3D596, 0xB1C3F8, 0xC0B2F4, 0x9ADCF0, 0xDBE3F5, 0x7C87A8,
      0xFF9D94, 0xB4F5E3, 0xF7C65E, 0xC9D6FF, 0xD7CDFB, 0xBDEBFA, 0xFFFFFF,
    ])

  var body: some View {
    let keyboard = desk.keyboard
    VStack(spacing: 0) {
      Holder(box: box, line: line, size: desk.choices.letters, tells: tells)
        .padding(.horizontal, 12)
        .saturation(line.state == .lost || line.state == .failed ? 0 : 1)
        .opacity(line.state == .lost || line.state == .failed ? 0.45 : 1)
        .overlay(alignment: .bottomTrailing) { newest }
        .overlay {
          if line.state == .opening { Eyes(.work, wide: 46).transition(.opacity) }
        }
      if line.state == .ended {
        HStack(spacing: 12) {
          Text("This terminal has ended.").face(15, .semibold)
            .frame(maxWidth: .infinity, alignment: .leading)
          Key("Close it", .glass, .small) { desk.asksToClose(session) }
        }
        .foregroundStyle(Ink.stageQuiet).padding(.horizontal, 20).padding(.vertical, 10)
      }
      Group {
        if finds { search } else if line.state != .ended { keys }
      }
      .padding(.horizontal, 10).padding(.top, 8)
      .padding(.bottom, keyboard > 0 ? keyboard + 8 : 26)
    }
    .padding(.top, screen.top + 50)
    .background(Color(uiColor: .of(Self.look.ground)).ignoresSafeArea())
    .environment(\.colorScheme, .dark)
    .ignoresSafeArea()
    .onChange(of: line.state, initial: true) { _, now in
      if now == .lost || now == .failed {
        desk.isle.say(
          Isle.News(
            key: "line", mark: .eyes(.work), title: "The terminal is out of reach.",
            words: "What runs goes on. It comes back by itself.", stays: nil))
      } else {
        desk.isle.take(back: "line")
      }
    }
    .onDisappear { desk.isle.take(back: "line") }
    .onChange(of: finds) {
      if finds { types = true } else { box.screen?.forgetsSelection() }
    }
    .onChange(of: query) { looks() }
  }

  private var keys: some View {
    HStack(spacing: 2) {
      ForEach(Array((desk.dev.settings?.keys ?? Self.usual).enumerated()), id: \.offset) { _, key in
        Button {
          Feel.play(.tap, .notch)
          box.screen?.presses(key)
          ctrl = box.screen?.controlModifier ?? false
        } label: {
          Text(key).font(Letters.font(14, .medium, .code)).lineLimit(1).minimumScaleFactor(0.6)
            .foregroundStyle(key == "ctrl" && ctrl ? Ink.onKey : Ink.stageText)
            .frame(maxWidth: .infinity, minHeight: 40)
            .background(key == "ctrl" && ctrl ? Ink.glow : .clear, in: .capsule)
            .contentShape(.rect)
        }
        .buttonStyle(Gives(scale: 0.88)).clipShape(.capsule)
        .buttonRepeatBehavior(["↑", "↓", "←", "→"].contains(key) ? .enabled : .disabled)
        .accessibilityLabel(Self.name(key))
        .accessibilityAddTraits(key == "ctrl" && ctrl ? .isSelected : [])
      }
      if desk.choices.hasStick { Stick { box.screen?.presses($0) } }
    }
    .padding(.horizontal, 5)
    .frame(height: 50)
    .glassEffect(.regular, in: .capsule)
    .disabled(line.state != .open)
  }
  static let usual = ["esc", "tab", "ctrl", "↑", "↓", "|", "~", "/"]
  static func name(_ key: String) -> String {
    [
      "esc": "Escape", "tab": "Tab", "ctrl": "Control, for the next key", "↑": "Up", "↓": "Down",
      "←": "Left", "→": "Right", "|": "Pipe", "~": "Tilde", "/": "Slash",
    ][key] ?? key
  }

  private var newest: some View {
    ZStack {
      if let missed {
        Button {
          Feel.play(.tap)
          box.screen?.toNewest()
        } label: {
          HStack(spacing: 6) {
            if missed > 0 { Text("+\(missed.formatted())").monospacedDigit() }
            Sign(.up, 15, fixed: true).rotationEffect(.degrees(180))
          }
          .font(Letters.font(14, .semibold)).foregroundStyle(Ink.stageText)
          .padding(.horizontal, 13).frame(minWidth: 44, minHeight: 44).contentShape(.capsule)
        }
        .buttonStyle(.plain)
        .glassEffect(.regular.interactive(), in: .capsule)
        .accessibilityLabel(
          missed > 0 ? "To the newest line, \(missed) came" : "To the newest line"
        )
        .transition(.scale(scale: 0.5).combined(with: .opacity))
      }
    }
    .animation(Move.menu, value: missed == nil)
    .padding(.trailing, 14).padding(.bottom, 10)
  }

  // MARK: The search

  private var search: some View {
    HStack(spacing: 8) {
      Sign(.search).foregroundStyle(Ink.faint)
      TextField(
        "", text: $query, prompt: Text("Find in what scrolled by").foregroundStyle(Ink.faint)
      )
      .face(16, .medium, most: 1.2).foregroundStyle(Ink.stageText)
      .textInputAutocapitalization(.never).autocorrectionDisabled()
      .focused($types).submitLabel(.search).onSubmit { goes(-1) }
      .accessibilityLabel("Find")
      if !query.isEmpty {
        Text(found.isEmpty ? "none" : "\(at + 1) of \(found.count)").face(13.5, most: 1.2)
          .monospacedDigit().foregroundStyle(Ink.faint)
      }
      Round(.up, "The one before", size: 38) { goes(-1) }
      Round(.cross, "Close the search", size: 38) {
        finds = false
        query = ""
      }
    }
    .padding(.leading, 18).padding(.trailing, 7)
    .frame(height: 54)
    .glassEffect(.regular, in: .capsule)
  }
  private func looks() {
    guard !query.isEmpty, let lines = box.screen?.lines else {
      found = []
      box.screen?.forgetsSelection()
      return
    }
    found = lines.enumerated().flatMap { i, text in
      text.ranges(of: query, ignoringCase: true).map { Hit(line: i, from: $0) }
    }
    at = max(0, found.count - 1)
    shows()
  }
  private func goes(_ by: Int) {
    guard !found.isEmpty else { return Feel.play(.warning) }
    at = (at + by + found.count) % found.count
    shows()
  }
  private func shows() {
    guard found.indices.contains(at) else { return }
    box.screen?.shows(line: found[at].line, from: found[at].from, count: query.count)
  }

  private var tells: Tells {
    Tells(
      missed: { missed = $0 }, copied: { desk.done("Copied") }, ticks: { Feel.play(.tick) },
      size: { desk.choices.letters = $0 }, released: { ctrl = false }, opens: { openURL($0) })
  }

  struct Tells {
    var missed: (Int?) -> Void
    var copied: () -> Void
    var ticks: () -> Void
    var size: (Double) -> Void
    var released: () -> Void
    var opens: (URL) -> Void
  }

  /// Who holds the screen for the row of keys.
  final class Box2 { weak var screen: TerminalScreen? }

  private struct Holder: UIViewRepresentable {
    let box: Box2
    let line: Line
    let size: Double
    let tells: Tells

    func makeUIView(context: Context) -> TerminalScreen {
      let screen = TerminalScreen(size: size, look: TerminalPane.look)
      box.screen = screen
      screen.told = tells.missed
      screen.copied = tells.copied
      screen.ticks = tells.ticks
      screen.zoomed = tells.size
      screen.released = tells.released
      screen.opens = tells.opens
      screen.types = { [line] in line.type($0) }
      screen.sized = { [line] in line.resize($0) }
      line.prints = { [weak screen] bytes, anew in screen?.takes(bytes, whole: anew) }
      return screen
    }
    func updateUIView(_ screen: TerminalScreen, context: Context) { screen.resize(to: size) }
    static func dismantleUIView(_ screen: TerminalScreen, coordinator: ()) { screen.closes() }
  }
}

extension String {
  /// At which letter each place begins where that stands.
  fileprivate func ranges(of words: String, ignoringCase: Bool) -> [Int] {
    let (all, one) = (Array(ignoringCase ? lowercased() : self), Array(words.lowercased()))
    guard !one.isEmpty, all.count >= one.count else { return [] }
    return (0...(all.count - one.count)).filter { all[$0..<($0 + one.count)].elementsEqual(one) }
  }
}

/// It is pulled, and the cursor goes: the further, the faster. It ticks for each letter.
private struct Stick: View {
  let press: (String) -> Void
  @State private var pulled = CGSize.zero
  @State private var repeats: Task<Void, Never>?
  var body: some View {
    Sign(.stick, 20, fixed: true).foregroundStyle(Ink.onKey)
      .frame(width: 44, height: 40)
      .background {
        Capsule().fill(
          RadialGradient(
            colors: [
              Color(uiColor: .of(0xC9FFF0)), Color(uiColor: .of(0x5FDCBC)),
              Color(uiColor: .of(0x2B8A72)),
            ],
            center: UnitPoint(x: 0.4, y: 0.3), startRadius: 0, endRadius: 32))
      }
      .offset(x: Self.near(pulled.width), y: Self.near(pulled.height))
      .contentShape(.rect)
      .gesture(
        DragGesture(minimumDistance: 2)
          .onChanged {
            pulled = $0.translation
            if repeats == nil { repeats = Task { await goes() } }
          }
          .onEnded { _ in
            repeats?.cancel()
            repeats = nil
            withAnimation(Move.touch) { pulled = .zero }
          }
      )
      .accessibilityLabel("The cursor")
      .accessibilityHint("Pulled, it moves the cursor")
      .accessibilityAdjustableAction { press($0 == .increment ? "→" : "←") }
  }
  private static func near(_ by: Double) -> Double { max(-12, min(12, by * 0.3)) }
  private func goes() async {
    while !Task.isCancelled {
      let (x, y) = (pulled.width, pulled.height)
      let far = max(abs(x), abs(y))
      if far > 8 {
        press(abs(x) > abs(y) ? (x > 0 ? "→" : "←") : (y > 0 ? "↓" : "↑"))
        Feel.play(.tick)
      }
      try? await Task.sleep(for: .milliseconds(Int(max(35, 260 - far * 2.6))))
    }
  }
}
