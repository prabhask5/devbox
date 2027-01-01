import Core
import SwiftUI

/// A ring of light in so many parts, from the lower left round to the lower right.
struct LightRing: View {
  let parts: Int
  let done: Double
  var color = Ink.glow
  var width = 7.0
  @Environment(\.accessibilityReduceMotion) private var calm

  init(_ parts: Int, _ done: Double, color: Color = Ink.glow, width: Double = 7) {
    (self.parts, self.done, self.color, self.width) = (parts, done, color, width)
  }

  var body: some View {
    let span = 300.0 / Double(parts) - (parts > 1 ? 8 : 0)
    ZStack {
      ForEach(0..<parts, id: \.self) { i in
        let from = 120 + (parts > 1 ? 4 : 0) + Double(i) * 300 / Double(parts)
        let part = min(1, max(0, done * Double(parts) - Double(i)))
        Arc(from: from, span: span, part: 1)
          .stroke(
            Color(uiColor: .of(0x222B52)), style: StrokeStyle(lineWidth: width, lineCap: .round))
        Arc(from: from, span: span, part: part)
          .stroke(color, style: StrokeStyle(lineWidth: width, lineCap: .round))
          .shadow(color: color.opacity(0.5), radius: 7)
          .opacity(part > 0.01 ? 1 : 0)
      }
    }
    .padding(width)
    .animation(calm ? nil : .easeOut(duration: 0.45), value: done)
    .accessibilityHidden(true)
  }
}

nonisolated struct Arc: Shape {
  let from: Double
  let span: Double
  var part: Double
  var animatableData: Double {
    get { part }
    set { part = newValue }
  }
  func path(in r: CGRect) -> Path {
    Path {
      $0.addRelativeArc(
        center: CGPoint(x: r.midX, y: r.midY), radius: min(r.width, r.height) / 2,
        startAngle: .degrees(from), delta: .degrees(span * max(0.001, part)))
    }
  }
}

/// A whole screen with him large in a ring: the lock, a wake, a sleep, what has gone wrong. It is night there always.
struct StageView<Content: View>: View {
  let bad: Bool
  let content: Content
  @Environment(\.screen) private var screen
  init(bad: Bool = false, @ViewBuilder content: () -> Content) {
    (self.bad, self.content) = (bad, content())
  }
  var body: some View {
    VStack(spacing: 0) { content }
      .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
      .padding(.top, screen.top + 4).padding(.horizontal, 20).padding(.bottom, screen.bottom)
      .foregroundStyle(Ink.stageText)
      .background {
        RadialGradient(
          colors: [Color(uiColor: .of(bad ? 0x42242F : 0x1D2850)), Ink.stage],
          center: UnitPoint(x: 0.5, y: 0.38), startRadius: 0, endRadius: 380
        )
        .animation(.easeInOut(duration: 0.3), value: bad)
        .ignoresSafeArea()
      }
      .environment(\.colorScheme, .dark)
  }
}

/// Him in his ring, a title and a line, and what the page has under them.
struct StagePage<Content: View>: View {
  let him: RexState
  var cam = RexCam.ring
  var u: Double?
  var parts = 1
  var done = 0.0
  var bad = false
  let title: String
  let line: String
  @ViewBuilder let content: Content
  @Environment(\.screen) private var screen

  var body: some View {
    let side = min(340, screen.width - 40, screen.height * 0.4)
    StageView(bad: bad) {
      ZStack {
        Rex(him, cam: cam, u: u, feels: true).padding(-4)
        LightRing(parts, done, color: bad ? Ink.fault : Ink.glow)
      }
      .frame(width: side, height: side)
      Text(title).face(30, .bold, .title, most: 1.25).padding(.vertical, 6)
        .contentTransition(.opacity)
        .accessibilityAddTraits(.isHeader)
      Text(line).face(15.5, most: 1.3).foregroundStyle(Ink.stageQuiet).frame(maxWidth: 320)
        .contentTransition(.opacity)
      content
    }
    .multilineTextAlignment(.center)
  }
}
