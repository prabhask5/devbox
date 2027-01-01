import SwiftUI

/// The keys and dots of a passcode, for the phone's own lock and for the web app's. What is typed stays in here, and is
/// gone as soon as it was looked at.
@MainActor @Observable
final class Typing {
  var digits = 6
  fileprivate(set) var typed = ""
  /// Under the dots.
  var says = ""
  fileprivate(set) var checking = false
  /// The keys rest until then.
  var rests: Date?
  /// Counts the wrong ones: each shakes the dots.
  fileprivate(set) var wrong = 0
  /// Where the last key is, for him to look at: -1 to 1, right and up.
  fileprivate(set) var at = CGPoint.zero
  fileprivate(set) var presses = 0

  init(digits: Int = 6) { self.digits = digits }

  var count: Int { typed.count }

  func fail(_ words: String = "Not that one.") {
    Feel.play(.error, .refuse)
    wrong += 1
    typed = ""
    checking = false
    says = words
  }
  func clear(_ words: String = "") {
    typed = ""
    checking = false
    says = words
  }
}

struct Keypad: View {
  let typing: Typing
  /// In a sheet the keys are a little smaller.
  var small = false
  /// At the left of the 0: words, or Face ID.
  var spare: String?
  var onSpare: () -> Void = {}
  /// All digits are there. It looks at them, and calls `fail` or goes away.
  let done: (String) -> Void

  @State private var shake = 0.0
  @Environment(\.accessibilityReduceMotion) private var calm

  private var side: Double { small ? 66 : 76 }

  var body: some View {
    VStack(spacing: 0) {
      dots
      Text(typing.says).face(14.5, most: 1.2).foregroundStyle(Ink.fault)
        .lineLimit(1).minimumScaleFactor(0.6).monospacedDigit()
        .contentTransition(.numericText(countsDown: true))
        .frame(height: 22).padding(.top, 10).padding(.bottom, 8)
        .accessibilityIdentifier("tells")
      GlassEffectContainer(spacing: 4) {
        Grid(horizontalSpacing: 26, verticalSpacing: 13) {
          ForEach(0..<3, id: \.self) { line in
            GridRow { ForEach(1..<4, id: \.self) { key(line * 3 + $0) } }
          }
          GridRow {
            if spare == "Face ID" {
              Button {
                Feel.play(.tap)
                onSpare()
              } label: {
                Sign(.face, 30, fixed: true).frame(width: side, height: side).contentShape(.circle)
              }
              .buttonStyle(.plain).glassEffect(.regular.interactive(), in: .circle)
              .accessibilityLabel("Face ID")
            } else if let spare {
              word(spare, action: onSpare)
            } else {
              Color.clear.frame(width: 1, height: 1)
            }
            key(0)
            word("Delete") {
              guard !typing.typed.isEmpty, !typing.checking else { return }
              Feel.play(.tick)
              typing.typed.removeLast()
            }
          }
        }
      }
    }
    .frame(maxWidth: .infinity)
    .task(id: typing.rests) { await rest() }
    .onChange(of: typing.wrong) {
      guard !calm else { return }
      shake = 1
      withAnimation(.linear(duration: 0.5)) { shake = 0 }
    }
  }

  private var dots: some View {
    HStack(spacing: typing.digits > 8 ? 9 : 16) {
      ForEach(0..<typing.digits, id: \.self) { i in
        let on = i < typing.count
        Circle().fill(on ? Ink.glow : .clear)
          .overlay { if !on { Circle().strokeBorder(Ink.gray, lineWidth: 2) } }
          .frame(width: 14, height: 14)
          .shadow(color: on ? Ink.glow : .clear, radius: 7)
          .scaleEffect(on ? 1.15 : 1)
          .animation(.timingCurve(0.3, 1.6, 0.5, 1, duration: 0.25), value: on)
      }
    }
    .frame(height: 16)
    .modifier(Shaken(t: shake))
    .accessibilityElement()
    .accessibilityLabel("\(typing.count) of \(typing.digits) typed")
  }

  private func key(_ digit: Int) -> some View {
    Text("\(digit)").font(Letters.font(31, .semibold, .title))
      .frame(width: side, height: side)
      .contentShape(.circle)
      .glassEffect(.regular.interactive(), in: .circle)
      // (a digit counts at touch down)
      .modifier(AtTouch { press(digit) })
      .opacity(typing.rests != nil ? 0.36 : 1)
      .accessibilityElement()
      .accessibilityLabel("\(digit)")
      .accessibilityIdentifier("key \(digit)")
      .accessibilityAddTraits([.isButton, .isKeyboardKey])
      .accessibilityAction { press(digit) }
  }

  private func press(_ digit: Int) {
    guard typing.rests == nil, !typing.checking, typing.typed.count < typing.digits else { return }
    typing.says = ""
    Feel.play(.tap, .notch)
    let (column, row) = digit == 0 ? (1, 3) : ((digit - 1) % 3, (digit - 1) / 3)
    typing.at = CGPoint(x: Double(column) - 1, y: -0.2 - Double(row) * 0.26)
    typing.presses += 1
    typing.typed += "\(digit)"
    guard typing.typed.count == typing.digits else { return }
    typing.checking = true
    let all = typing.typed
    Task {
      // the last dot is seen to light before anything else happens
      try? await Task.sleep(for: .milliseconds(200))
      done(all)
    }
  }

  private func word(_ words: String, action: @escaping () -> Void) -> some View {
    Button(action: action) {
      Text(words).face(15, .semibold, most: 1.1).lineLimit(1).minimumScaleFactor(0.7)
        .foregroundStyle(Ink.quiet)
        .frame(width: side, height: side).contentShape(.rect)
    }
    .buttonStyle(.plain)
  }

  /// *Again in 0:24*, counting down.
  private func rest() async {
    guard let until = typing.rests else { return }
    while !Task.isCancelled {
      let left = Int(until.timeIntervalSinceNow.rounded(.up))
      guard left > 0 else {
        typing.rests = nil
        typing.says = ""
        return
      }
      withAnimation { typing.says = "Again in \(left / 60):" + String(format: "%02d", left % 60) }
      try? await Task.sleep(for: .seconds(1))
    }
  }

  private struct AtTouch: ViewModifier {
    let act: () -> Void
    @State private var down = false
    func body(content: Content) -> some View {
      content.simultaneousGesture(
        DragGesture(minimumDistance: 0)
          .onChanged { _ in
            guard !down else { return }
            down = true
            act()
          }
          .onEnded { _ in down = false })
    }
  }
}

/// −13, 12, −8, 5, 0
nonisolated struct Shaken: ViewModifier, Animatable {
  var t: Double
  var animatableData: Double {
    get { t }
    set { t = newValue }
  }
  func body(content: Content) -> some View {
    let u = (1 - t) * 5
    let all: [Double] = [0, -13, 12, -8, 5, 0]
    let i = min(4, max(0, Int(u)))
    return content.offset(x: t == 0 ? 0 : all[i] + (all[i + 1] - all[i]) * (u - Double(i)))
  }
}
