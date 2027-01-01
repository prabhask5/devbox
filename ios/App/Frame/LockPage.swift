import SwiftUI

/// The locked app. He stands large in the middle while Face ID looks; when it does not know the face he goes up, and the
/// keys come. Nothing here tells what is behind it.
struct LockPage: View {
  let lock: Lock
  /// The opening still plays over it: Face ID looks once it is over.
  let waits: Bool
  /// devbox sleeps, as far as it is known: he sleeps here too, and comes up a notch with each digit.
  let sleeps: Bool
  /// The passcode is forgotten: what DevRex has here goes, and the lock with it. False when that could not be.
  let startsOver: () -> Bool
  /// The page behind may come.
  let opens: () -> Void
  @Environment(\.scenePhase) private var phase
  @Environment(\.screen) private var screen
  @Environment(\.accessibilityReduceMotion) private var calm
  @State private var typing = Typing()
  @State private var him = RexState.keys
  @State private var isOpening = false
  @State private var away = false
  @State private var asksToStartOver = false

  private var looks: Bool { lock.face == .looks || lock.face == .knew }

  var body: some View {
    let side = min(300, screen.height * 0.36)
    StageView {
      ZStack {
        Rex(
          looks && !isOpening ? .scan : him, cam: him == .off || him == .boot ? .ring : .look,
          u: him == .boot ? 0.12 + 0.6 * Double(typing.count) / Double(typing.digits) : nil,
          at: typing.at, presses: typing.presses, feels: isOpening)
        LightRing(
          typing.digits, isOpening ? 1 : Double(typing.count) / Double(typing.digits),
          color: him == .no ? Ink.fault : Ink.glow)
        if looks, !isOpening { Scan().padding(side * 0.22) }
      }
      .frame(width: side, height: side)
      .scaleEffect(looks && !calm ? 1.16 : 1)
      .offset(y: looks && !calm ? 190 : 0)
      .scaleEffect(away && !calm ? 7 : 1, anchor: UnitPoint(x: 0.5, y: 0.34))
      .contentShape(.rect)
      .onTapGesture { if looks { lock.useKeys() } }
      .accessibilityElement()
      .accessibilityLabel(looks ? "Face ID looks" : "DevRex")
      .accessibilityHint(looks ? "Shows the keys" : "")
      Keypad(
        typing: typing, spare: lock.usesFace && lock.hasFace ? "Face ID" : nil,
        onSpare: { Task { await look() } }
      ) { typed in Task { await enters(typed) } }
      .padding(.top, 22)
      .offset(y: looks ? 90 : 0)
      .opacity(looks || away ? 0 : 1)
      .allowsHitTesting(!looks && !isOpening)
      .accessibilityHidden(looks)
    }
    .overlay(alignment: .topTrailing) {
      if typing.wrong > 0, !looks, !isOpening {
        Key("Forgotten?", .plain, .small) { asksToStartOver = true }
          .padding(.trailing, 16).padding(.top, screen.top + 4).ignoresSafeArea()
          .transition(.opacity)
      }
    }
    .overlay { if asksToStartOver { startOver.transition(.opacity) } }
    .animation(Move.quick, value: asksToStartOver)
    .opacity(away ? 0 : 1)
    .animation(calm ? Move.quick : Move.keypad, value: looks)
    .task {
      typing.digits = lock.digits
      typing.rests = lock.rests
      him = sleeps ? .off : .keys
      await look()
    }
    .onChange(of: waits) { Task { await look() } }
    .onChange(of: phase) {
      if phase == .active, lock.face == .no { Task { await look() } }
    }
    .onChange(of: typing.count) {
      guard sleeps, !isOpening else { return }
      him = typing.count == 0 ? .off : .boot
    }
    .onChange(of: lock.face) { _, face in
      switch face {
      case .looks: Feel.play(.tick)
      case .knew: Task { await goes() }
      case .failed:
        typing.fail("Not recognised.")
        refuses()
        AccessibilityNotification.Announcement("Not recognised.").post()
      case .no: break
      }
    }
  }

  /// Nothing is opened by it: the phone forgets its DevRex, as if the app were taken off and put on again.
  private var startOver: some View {
    StagePage(
      him: .watch, title: "Start over?",
      line:
        "Without the passcode it can only be connected anew, with an address and a token. What DevRex keeps on this phone is deleted, also what you wrote and did not send. Nothing changes on your server."
    ) {
      Spacer(minLength: 10)
      Two {
        Key("Start over", .red, .wide) {
          guard !startsOver() else { return }
          asksToStartOver = false
          typing.fail("The iPhone could not do it. Try again.")
        }
        Key("Stay", .plain, .wide) { asksToStartOver = false }
      }
    }
  }

  private func enters(_ typed: String) async {
    switch await lock.enter(typed) {
    case .right: await goes()
    case .wrong:
      typing.fail()
      refuses()
    case .rests:
      typing.fail("")
      refuses()
      typing.rests = lock.rests
    }
  }
  private func refuses() {
    him = .no
    Task {
      try? await Task.sleep(for: .milliseconds(1100))
      if him == .no { him = sleeps ? .off : .keys }
    }
  }

  private func look() async {
    guard lock.usesFace, phase == .active, !isOpening, !waits else { return }
    typing.clear()
    await lock.look("It opens DevRex.")
  }

  private func goes() async {
    guard !isOpening else { return }
    isOpening = true
    him = .ready
    Feel.play(.success, .charge)
    try? await Task.sleep(for: .milliseconds(calm ? 200 : 1150))
    withAnimation(calm ? Move.quick : Move.eye) { away = true }
    opens()
    try? await Task.sleep(for: .milliseconds(calm ? 160 : 720))
    lock.opened()
  }

  /// Four corners round his face, which breathe.
  private struct Scan: View {
    @State private var near = false
    @Environment(\.accessibilityReduceMotion) private var calm
    var body: some View {
      Corners()
        .stroke(Ink.glow, style: StrokeStyle(lineWidth: 5, lineCap: .round))
        .scaleEffect(near && !calm ? 0.93 : 1.04)
        .animation(.easeInOut(duration: 0.55).repeatForever(), value: near)
        .onAppear { near = true }
        .transition(.opacity)
    }
  }
  private nonisolated struct Corners: Shape {
    func path(in r: CGRect) -> Path {
      let (q, l) = (r.width * 0.14, r.width * 0.08)
      let all: [(Double, Double, Double, Double)] = [
        (r.minX, r.minY, 1, 1), (r.maxX, r.minY, -1, 1), (r.maxX, r.maxY, -1, -1),
        (r.minX, r.maxY, 1, -1),
      ]
      return Path { p in
        for (x, y, dx, dy) in all {
          p.move(to: CGPoint(x: x, y: y + dy * (q + l)))
          p.addLine(to: CGPoint(x: x, y: y + dy * q))
          p.addQuadCurve(to: CGPoint(x: x + dx * q, y: y), control: CGPoint(x: x, y: y))
          p.addLine(to: CGPoint(x: x + dx * (q + l), y: y))
        }
      }
    }
  }
}

/// A passcode is chosen for the phone's lock: the one there is, where there is one; the new one; once more.
struct ChoosePage: View {
  struct Steps {
    /// Whether the one there is is right. Nil: there is none.
    var knows: ((String) async -> Lock.Answer)?
    var nowDigits = 6
    /// It ends once the one there is was right.
    var isOnlyNow = false
    /// Does it: nil when it is done, else what stands under the dots.
    let done: (String) async -> String?
  }
  let steps: Steps
  let leaves: () -> Void
  @Environment(\.screen) private var screen
  @State private var typing = Typing()
  @State private var him = RexState.keys
  @State private var at = 1
  @State private var first: String?

  var body: some View {
    let words =
      at == 0
      ? ("Your passcode now", steps.isOnlyNow ? "Then it opens without it." : "Then the new one.")
      : at == 1
        ? ("Choose a passcode", "6 to 12 digits. Only this phone has it.")
        : ("Once more", "So that it is the one you meant.")
    let side = min(250, screen.height * 0.29)
    StageView {
      ZStack {
        Rex(him, cam: .look, at: typing.at, presses: typing.presses)
        LightRing(
          typing.digits, Double(typing.count) / Double(typing.digits),
          color: him == .no ? Ink.fault : Ink.glow)
      }
      .frame(width: side, height: side)
      VStack(spacing: 3) {
        Text(words.0).face(23, .bold, .title, most: 1.2).accessibilityAddTraits(.isHeader)
        Text(words.1).face(15, most: 1.2).foregroundStyle(Ink.stageQuiet)
      }
      .padding(.bottom, 14)
      .id(at)
      .transition(.opacity)
      Keypad(typing: typing, spare: at == 1 && typing.digits < Lock.longest ? "Longer" : nil) {
        Feel.play(.tick)
        withAnimation(Move.touch) { typing.digits += 1 }
      } done: { typed in
        Task { await took(typed) }
      }
    }
    .overlay(alignment: .topLeading) {
      Round(.cross, "Close", action: leaves)
        .environment(\.colorScheme, .dark)
        .padding(.leading, 16).padding(.top, screen.top - 1).ignoresSafeArea()
    }
    .onAppear {
      at = steps.knows == nil ? 1 : 0
      if at == 0 { typing.digits = steps.nowDigits }
    }
  }

  private func to(_ step: Int, digits: Int, says: String = "") {
    typing.clear(says)
    withAnimation(.easeOut(duration: 0.2)) {
      typing.digits = digits
      at = step
    }
  }
  private func refuses(_ words: String) {
    typing.fail(words)
    him = .no
    Task {
      try? await Task.sleep(for: .milliseconds(1100))
      if him == .no { him = .keys }
    }
  }

  private func took(_ typed: String) async {
    switch at {
    case 0:
      switch await steps.knows?(typed) ?? .right {
      case .right: break
      case .wrong: return refuses("Not that one.")
      case .rests: return refuses("Too many tries. Wait a little.")
      }
      if steps.isOnlyNow { return leaves() }
      to(1, digits: 6)
    case 1:
      first = typed
      to(2, digits: typed.count)
    default:
      guard typed == first else {
        refuses("Those were two different ones.")
        first = nil
        return to(1, digits: typed.count, says: "Those were two different ones.")
      }
      if let wrong = await steps.done(typed) {
        refuses(wrong)
        first = nil
        return to(1, digits: 6, says: wrong)
      }
      him = .ready
      Feel.play(.success, .clang)
      try? await Task.sleep(for: .milliseconds(900))
      leaves()
    }
  }
}

/// *Open it with Face ID?*, once, after the passcode was chosen.
struct OfferPage: View {
  @Environment(Desk.self) private var desk
  @Environment(\.screen) private var screen
  @State private var asks = false
  let leaves: () -> Void
  var body: some View {
    StageView {
      Rex(.key, cam: .scene).frame(height: min(360, screen.height * 0.42))
      Text("Open it with Face ID?").face(30, .bold, .title, most: 1.2).padding(.bottom, 6)
        .accessibilityAddTraits(.isHeader)
      Text("Then DevRex looks at you, and opens. The passcode you chose always works too.")
        .face(15.5, most: 1.3).foregroundStyle(Ink.stageQuiet).frame(maxWidth: 320)
      Spacer(minLength: 10)
      VStack(spacing: 9) {
        Key("Use Face ID", .main, .wide, waits: asks, sign: .face) {
          asks = true
          Task {
            let took = await desk.lock.useFace(true, why: "It opens DevRex when it sees you.")
            asks = false
            leaves()
            if took { desk.done("Locked", "It looks for you when you come back.") }
          }
        }
        Key("Not now", .plain, .wide, action: leaves)
        Text("You find it later in Settings, under Lock.").face(13.5, most: 1.3)
          .foregroundStyle(Ink.stageQuiet)
      }
    }
    .multilineTextAlignment(.center)
  }
}
