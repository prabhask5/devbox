import SwiftUI

/// The opening: 2.6 seconds from the icon into the app. Two eyes in the dark, his fins one after the other, a foot that
/// comes down, and in through his eye. It lies over the page that is already there. A tap ends it.
///
/// `begins` is called when the page shows through his eye, `end` when this can be taken away. Each is called once.
struct Opening: View {
  let begins: () -> Void
  let end: () -> Void
  @State private var film = Film()
  @Environment(\.accessibilityReduceMotion) private var still

  init(begins: @escaping () -> Void = {}, end: @escaping () -> Void) {
    (self.begins, self.end) = (begins, end)
  }

  var body: some View {
    ZStack {
      Color(red: 14 / 255, green: 18 / 255, blue: 37 / 255)
      Screen(film: film)
    }
    .mask { EyeHole(open: film.open).fill(style: FillStyle(eoFill: true)) }
    .ignoresSafeArea()
    .contentShape(Rectangle())
    .onTapGesture { film.stops() }
    .environment(\.colorScheme, .dark)
    .onAppear {
      (film.begins, film.end) = (begins, end)
      Feel.ready()
      if still || RexStage.shared == nil { film.stops() }
    }
    .task {
      // whatever happens to the picture, the app comes
      try? await Task.sleep(for: .seconds(5))
      film.stops()
    }
    .accessibilityElement()
    .accessibilityLabel("DevRex opens")
    .accessibilityAddTraits(.isButton)
    .accessibilityAction { film.stops() }
  }

  private struct Screen: UIViewRepresentable {
    let film: Film
    func makeUIView(context: Context) -> RexCanvas {
      let canvas = RexCanvas(.film, film: true)
      canvas.feels = true
      canvas.onTime = { film.is(at: $0) }
      return canvas
    }
    func updateUIView(_ canvas: RexCanvas, context: Context) {}
  }
}

@Observable
private final class Film {
  /// How far his eye is open onto the page.
  private(set) var open = 0.0
  @ObservationIgnored var begins: (() -> Void)?
  @ObservationIgnored var end: (() -> Void)?

  func `is`(at t: Float) {
    guard end != nil else { return }
    if t >= FilmPath.opens { starts() }
    let now = Double(FilmPath.open(t))
    if now != open { open = now }
    if t >= FilmPath.long { stops() }
  }
  private func starts() {
    begins?()
    begins = nil
  }
  func stops() {
    starts()
    end?()
    end = nil
  }
}

/// The shape of his eye, from nothing to larger than the screen.
private nonisolated struct EyeShape {
  static func path(_ open: Double, in r: CGRect) -> Path {
    guard open > 0.0005 else { return Path() }
    let c = CGPoint(x: r.midX, y: r.minY + r.height * 0.48)
    let (a, b) = (open * r.width * 3.73, open * r.height * 1.95)
    let corners = [
      CGPoint(x: c.x - a, y: c.y - b * 0.62), CGPoint(x: c.x + a, y: c.y - b * 0.34),
      CGPoint(x: c.x + a * 0.9, y: c.y + b * 0.5), CGPoint(x: c.x - a * 0.94, y: c.y + b * 0.56),
    ]
    var p = Path()
    let round = min(a, b) * 0.28
    p.move(to: CGPoint(x: (corners[3].x + corners[0].x) / 2, y: (corners[3].y + corners[0].y) / 2))
    for i in 0..<4 {
      p.addArc(tangent1End: corners[i], tangent2End: corners[(i + 1) % 4], radius: round)
    }
    p.closeSubpath()
    return p
  }
}

/// All but the eye: the page shows through it.
private nonisolated struct EyeHole: Shape {
  var open: Double
  func path(in rect: CGRect) -> Path {
    var p = Path(rect)
    p.addPath(EyeShape.path(open, in: rect))
    return p
  }
}
private nonisolated struct EyeDoor: Shape {
  var open: Double
  var animatableData: Double {
    get { open }
    set { open = newValue }
  }
  func path(in rect: CGRect) -> Path {
    open >= 0.999
      ? Path(rect.insetBy(dx: -200, dy: -200)) : EyeShape.path(pow(max(0, open), 2.2), in: rect)
  }
}

private struct Door: ViewModifier {
  let isOpen: Bool
  @Environment(\.accessibilityReduceMotion) private var still

  func body(content: Content) -> some View {
    if still {
      content.opacity(isOpen ? 1 : 0).animation(.easeInOut(duration: 0.2), value: isOpen)
    } else {
      content
        .scaleEffect(isOpen ? 1 : 1.16)
        .clipShape(EyeDoor(open: isOpen ? 1 : 0))
        .animation(.timingCurve(0.6, 0, 0.4, 1, duration: 0.76), value: isOpen)
        .allowsHitTesting(isOpen)
    }
  }
}

extension View {
  /// The page comes through the shape of his eye, over the one that is there: unlocked, Ready, connected.
  func door(_ isOpen: Bool) -> some View { modifier(Door(isOpen: isOpen)) }
}
