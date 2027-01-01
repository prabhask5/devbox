import SwiftUI

/// DevRex's own signs: lines on 20 by 20.
nonisolated enum Glyph: String, CaseIterable {
  case home = "M3.5 8.8L10 3.5l6.5 5.3V16a1 1 0 0 1-1 1h-11a1 1 0 0 1-1-1zM8 17v-4.5h4V17"
  case sessions =
    "M5.5 3.8h9a3 3 0 0 1 3 3v6.4a3 3 0 0 1-3 3h-9a3 3 0 0 1-3-3V6.8a3 3 0 0 1 3-3zM6 8l2.4 2L6 12M10.8 12.3H14"
  case history = "M3.2 10a6.8 6.8 0 1 0 2-4.8L3.2 7M3.2 3.4V7h3.6M10 6.4V10l2.6 1.7"
  case settings =
    "M3 6h7M14.5 6H17M3 14h2.5M10 14h7M14.4 6a2.2 2.2 0 1 1-4.4 0 2.2 2.2 0 0 1 4.4 0zM10 14a2.2 2.2 0 1 1-4.4 0 2.2 2.2 0 0 1 4.4 0z"
  case search = "M14.5 9a5.5 5.5 0 1 1-11 0 5.5 5.5 0 0 1 11 0zM13.2 13.2L17 17"
  case plus = "M10 4v12M4 10h12"
  case tick = "M4.5 10.5l3.8 3.8 7.2-8.3"
  case up = "M10 16V4.5M5 9.2l5-4.9 5 4.9"
  case stop = "M7.5 5.5h5a2 2 0 0 1 2 2v5a2 2 0 0 1-2 2h-5a2 2 0 0 1-2-2v-5a2 2 0 0 1 2-2z"
  case back = "M12.5 4L6.5 10l6 6"
  case forward = "M8 5l5 5-5 5"
  case offline =
    "M3 3l14 14M5 9a8 8 0 0 1 3-1.8M2.5 6.5A12 12 0 0 1 6 4.4M15 9a8 8 0 0 0-2-1.4M17.5 6.5A12 12 0 0 0 9 3.6M7.5 12a4 4 0 0 1 3-1M10 15.5h.01"
  case warn = "M10 3.2l7.3 12.9H2.7zM10 8.2v3.6M10 14h.01"
  case clock = "M17 10a7 7 0 1 1-14 0 7 7 0 0 1 14 0zM10 6v4.2l2.7 1.6"
  case artifact =
    "M5 3h6.5L15.5 7v9a1.3 1.3 0 0 1-1.3 1.3H5A1.3 1.3 0 0 1 3.7 16V4.3A1.3 1.3 0 0 1 5 3zM6.8 9.5h5.6M6.8 12.8h3.8"
  case all =
    "M4.6 3h2.6a1.6 1.6 0 0 1 1.6 1.6v2.6a1.6 1.6 0 0 1-1.6 1.6H4.6A1.6 1.6 0 0 1 3 7.2V4.6A1.6 1.6 0 0 1 4.6 3zM12.8 3h2.6A1.6 1.6 0 0 1 17 4.6v2.6a1.6 1.6 0 0 1-1.6 1.6h-2.6a1.6 1.6 0 0 1-1.6-1.6V4.6A1.6 1.6 0 0 1 12.8 3zM4.6 11.2h2.6a1.6 1.6 0 0 1 1.6 1.6v2.6A1.6 1.6 0 0 1 7.2 17H4.6A1.6 1.6 0 0 1 3 15.4v-2.6a1.6 1.6 0 0 1 1.6-1.6zM12.8 11.2h2.6a1.6 1.6 0 0 1 1.6 1.6v2.6a1.6 1.6 0 0 1-1.6 1.6h-2.6a1.6 1.6 0 0 1-1.6-1.6v-2.6a1.6 1.6 0 0 1 1.6-1.6z"
  case raw = "M6.5 5.5L2.5 10l4 4.5M13.5 5.5l4 4.5-4 4.5"
  case more = "M4.5 10h.01M10 10h.01M15.5 10h.01"
  case pin = "M7 3h6l-.7 5.2 2.7 3H5l2.7-3zM10 11.2V17"
  case comment =
    "M4 4h12a1.3 1.3 0 0 1 1.3 1.3v7.4A1.3 1.3 0 0 1 16 14H9l-4 3v-3H4a1.3 1.3 0 0 1-1.3-1.3V5.3A1.3 1.3 0 0 1 4 4z"
  case bin = "M3.5 5.5h13M8 5.5V3.5h4v2M5.2 5.5l.7 11h8.2l.7-11"
  case download = "M10 3.5v9M6.2 9l3.8 3.8L13.8 9M4 16.5h12"
  case copy =
    "M9 7h5.5a2 2 0 0 1 2 2v5.5a2 2 0 0 1-2 2H9a2 2 0 0 1-2-2V9a2 2 0 0 1 2-2zM13 7V5a1.5 1.5 0 0 0-1.5-1.5H5A1.5 1.5 0 0 0 3.5 5v6.5A1.5 1.5 0 0 0 5 13h2"
  case moon = "M16 11.8A6.8 6.8 0 1 1 8.2 4a5.4 5.4 0 0 0 7.8 7.8z"
  case power = "M10 3v6.5M6 5.7a6 6 0 1 0 8 0"
  case plan = "M6 4.5h8.5M6 10h8.5M6 15.5h5M3 4.5h.01M3 10h.01M3 15.5h.01"
  case model = "M10 2.8l1.9 5.3 5.3 1.9-5.3 1.9L10 17.2l-1.9-5.3L2.8 10l5.3-1.9z"
  case image =
    "M5.8 4h8.4a3 3 0 0 1 3 3v6a3 3 0 0 1 -3 3h-8.4a3 3 0 0 1 -3 -3v-6a3 3 0 0 1 3 -3zM4 14l3.6-3.6 2.6 2.4 2.6-3 3.6 3.8M7 7.6h.01"
  case file = "M5 2.8h6l4 4V17.2H5zM11 2.8v4h4"
  case slash = "M12.5 3.5l-5 13"
  case cloud = "M6 15.5a3.7 3.7 0 0 1-.4-7.4 5 5 0 0 1 9.6 1.2 3.2 3.2 0 0 1-.7 6.2z"
  case mac =
    "M5.3 4h9.4a1.8 1.8 0 0 1 1.8 1.8v5.4a1.8 1.8 0 0 1 -1.8 1.8h-9.4a1.8 1.8 0 0 1 -1.8 -1.8v-5.4a1.8 1.8 0 0 1 1.8 -1.8zM1.8 16h16.4"
  case branch =
    "M4 4.5a2 2 0 1 0 4 0 2 2 0 1 0 -4 0zM4 15.5a2 2 0 1 0 4 0 2 2 0 1 0 -4 0zM12 6.5a2 2 0 1 0 4 0 2 2 0 1 0 -4 0zM6 6.5v7M14 8.5c0 3-4 3-7 4.5"
  case bolt = "M11 2.8L4.5 11.5H10l-1 5.7 6.5-8.7H10z"
  case plug = "M7 3v4M13 3v4M5 7h10v2.5a5 5 0 0 1-10 0zM10 14.5V17.5"
  case key = "M3.3 13a3.2 3.2 0 1 0 6.4 0 3.2 3.2 0 1 0 -6.4 0zM8.9 10.7L16 3.6M13 6.6l2.4 2.4"
  case link =
    "M10 3.2a6.8 6.8 0 1 0 0 13.6 6.8 6.8 0 0 0 0-13.6zM3.2 10h13.6M10 3.2c2.4 2.2 3 4.5 3 6.8s-.6 4.6-3 6.8c-2.4-2.2-3-4.5-3-6.8s.6-4.6 3-6.8z"
  case passkey =
    "M11 6.4a3.2 3.2 0 1 1-6.4 0 3.2 3.2 0 0 1 6.4 0zM2 17v-1.2a4.6 4.6 0 0 1 7.2-3.8M17.6 10.8a2.5 2.5 0 1 0-3.5 2.3V17l1.1 1 1.3-1.3-.8-.9.9-.9-1-.9v-.9a2.5 2.5 0 0 0 2-2.3z"
  case lock =
    "M5.5 9h9A1.5 1.5 0 0 1 16 10.5v5a1.5 1.5 0 0 1-1.5 1.5h-9A1.5 1.5 0 0 1 4 15.5v-5A1.5 1.5 0 0 1 5.5 9zM6.5 9V6.5a3.5 3.5 0 0 1 7 0V9M10 12.3v1.6"
  case bell =
    "M4 14h12c-1.2-1.2-1.7-2.4-1.7-5.2a4.3 4.3 0 0 0-8.6 0c0 2.8-.5 4-1.7 5.2zM8.3 16.7a1.9 1.9 0 0 0 3.4 0"
  case phone =
    "M7 2.5h6A1.5 1.5 0 0 1 14.5 4v12a1.5 1.5 0 0 1-1.5 1.5H7A1.5 1.5 0 0 1 5.5 16V4A1.5 1.5 0 0 1 7 2.5zM9 15h2"
  case ticket =
    "M3 7a1.5 1.5 0 0 1 1.5-1.5h11A1.5 1.5 0 0 1 17 7v1.3a1.7 1.7 0 0 0 0 3.4V13a1.5 1.5 0 0 1-1.5 1.5h-11A1.5 1.5 0 0 1 3 13v-1.3a1.7 1.7 0 0 0 0-3.4zM11.8 7.8v.1M11.8 10v.1M11.8 12.1v.1"
  case play = "M6.5 4.2v11.6l9-5.8z"
  case turn =
    "M16.5 9A6.7 6.7 0 0 0 4.7 5.7L3 7.5M3 3.8v3.7h3.7M3.5 11a6.7 6.7 0 0 0 11.8 3.3l1.7-1.8M17 16.2v-3.7h-3.7"
  case door =
    "M8.5 3.5H5A1.5 1.5 0 0 0 3.5 5v10A1.5 1.5 0 0 0 5 16.5h3.5M12.5 6.5L16 10l-3.5 3.5M16 10H8"
  case about = "M17 10a7 7 0 1 1-14 0 7 7 0 0 1 14 0zM10 9.2v4M10 6.6h.01"
  case sun =
    "M13.2 10a3.2 3.2 0 1 1-6.4 0 3.2 3.2 0 0 1 6.4 0zM10 2.8v1.4M10 15.8v1.4M2.8 10h1.4M15.8 10h1.4M4.9 4.9l1 1M14.1 14.1l1 1M4.9 15.1l1-1M14.1 5.9l1-1"
  case cross = "M5.5 5.5l9 9M14.5 5.5l-9 9"
  case cc = "M4.5 13.5a5.5 5.5 0 0 1 11 0M2.5 16.5h15M10 3v2.2M3.9 6l1.5 1.5M16.1 6l-1.5 1.5"
  case cx =
    "M7.5 3.5C5 3.5 6 8.5 3.5 10 6 11.5 5 16.5 7.5 16.5M12.5 3.5c2.5 0 1.5 5 4 6.5-2.5 1.5-1.5 6.5-4 6.5"
  case oc = "M8 4H4.5v12H8M12 4h3.5v12H12"
  case shell = "M4 5.5L8.5 10 4 14.5M11 15h5"
  case containers =
    "M4.5 4h11A1.5 1.5 0 0 1 17 5.5V7a1.5 1.5 0 0 1-1.5 1.5h-11A1.5 1.5 0 0 1 3 7V5.5A1.5 1.5 0 0 1 4.5 4zM4.5 11.5h11A1.5 1.5 0 0 1 17 13v1.5a1.5 1.5 0 0 1-1.5 1.5h-11A1.5 1.5 0 0 1 3 14.5V13a1.5 1.5 0 0 1 1.5-1.5zM6 6.25h.01M6 13.75h.01"
  case face =
    "M2.5 7V5A2.5 2.5 0 0 1 5 2.5H7M13 2.5h2A2.5 2.5 0 0 1 17.5 5v2M17.5 13v2a2.5 2.5 0 0 1-2.5 2.5h-2M7 17.5H5A2.5 2.5 0 0 1 2.5 15v-2M7 7.5v1.5M13 7.5v1.5M10 7.5v3.1h-1M7.2 12.8c1.6 1.4 4 1.4 5.6 0"
  case stick = "M10 3.5v13M3.5 10h13M8 5l2-2 2 2M8 15l2 2 2-2M5 8l-2 2 2 2M15 8l2 2-2 2"
  case sides = "M7 5l-4 5 4 5M13 5l4 5-4 5"

  /// How thick its line is.
  var line: Double {
    switch self {
    case .tick: 2.4
    case .plus, .up, .back, .cross, .power, .slash: 2.1
    case .forward, .raw, .cc, .cx, .oc, .shell, .stick: 1.9
    case .more: 3.2
    default: 1.7
    }
  }
}

/// A sign, `size` points large. It grows with the letters beside it.
struct Sign: View {
  let sign: Glyph
  let size: Double
  let fixed: Bool
  @ScaledMetric(relativeTo: .body) private var unit = 1.0

  init(_ sign: Glyph, _ size: Double = 20, fixed: Bool = false) {
    self.sign = sign
    self.size = size
    self.fixed = fixed
  }

  var body: some View {
    let side = fixed ? size : size * min(unit, 1.5)
    Lines(sign: sign)
      .stroke(
        style: StrokeStyle(lineWidth: sign.line * side / 20, lineCap: .round, lineJoin: .round)
      )
      .background { if sign == .stop { Lines(sign: sign).fill() } }
      .frame(width: side, height: side)
      .accessibilityHidden(true)
  }

  private nonisolated struct Lines: Shape {
    let sign: Glyph
    func path(in r: CGRect) -> Path {
      SVG.path(sign.rawValue).applying(CGAffineTransform(scaleX: r.width / 20, y: r.width / 20))
    }
  }
}

/// The little of SVG's paths that the signs need: M L H V C S Q T A Z, small and large.
nonisolated enum SVG {
  static func path(_ text: String) -> Path {
    var made = Making()
    var word = ""
    func close() {
      if let v = Double(word) { made.numbers.append(v) }
      word = ""
    }
    for c in text {
      if c.isLetter {
        close()
        made.run()
        made.command = c
      } else if c == " " || c == "," {
        close()
      } else if c == "-" || (c == "." && word.contains(".")) {
        close()
        word = String(c)
      } else {
        word.append(c)
      }
    }
    close()
    made.run()
    return made.path
  }

  private struct Making {
    var path = Path()
    var numbers: [Double] = []
    var command: Character?
    var at = CGPoint.zero
    var start = CGPoint.zero
    var bend: CGPoint?

    mutating func run() {
      guard let command else { return }
      let small = command.isLowercase
      var left = numbers[...]
      numbers = []
      func next() -> Double { left.popFirst() ?? 0 }
      func point() -> CGPoint {
        let (x, y) = (next(), next())
        return small ? CGPoint(x: at.x + x, y: at.y + y) : CGPoint(x: x, y: y)
      }
      var first = true
      repeat {
        var new: CGPoint?
        switch command {
        case "m", "M":
          at = point()
          if first {
            path.move(to: at)
            start = at
          } else {
            path.addLine(to: at)
          }
        case "l", "L":
          at = point()
          path.addLine(to: at)
        case "h", "H":
          at.x = small ? at.x + next() : next()
          path.addLine(to: at)
        case "v", "V":
          at.y = small ? at.y + next() : next()
          path.addLine(to: at)
        case "c", "C":
          let (a, b) = (point(), point())
          at = point()
          path.addCurve(to: at, control1: a, control2: b)
          new = b
        case "s", "S":
          let a = bend.map { CGPoint(x: 2 * at.x - $0.x, y: 2 * at.y - $0.y) } ?? at
          let b = point()
          at = point()
          path.addCurve(to: at, control1: a, control2: b)
          new = b
        case "q", "Q":
          let c = point()
          at = point()
          path.addQuadCurve(to: at, control: c)
          new = c
        case "t", "T":
          let c = bend.map { CGPoint(x: 2 * at.x - $0.x, y: 2 * at.y - $0.y) } ?? at
          at = point()
          path.addQuadCurve(to: at, control: c)
          new = c
        case "a", "A":
          let radius = next()
          _ = (next(), next())
          let (large, sweep) = (next() != 0, next() != 0)
          let end = point()
          arc(to: end, radius, large, sweep)
          at = end
        default:
          path.closeSubpath()
          at = start
        }
        bend = new
        first = false
      } while !left.isEmpty
    }

    /// A part of a circle, as SVG says it: y goes down, `sweep` is clockwise on the screen.
    private mutating func arc(to b: CGPoint, _ radius: Double, _ large: Bool, _ sweep: Bool) {
      let (dx, dy) = (b.x - at.x, b.y - at.y)
      let d = hypot(dx, dy)
      guard d > 0 else { return }
      let r = max(radius, d / 2)
      let h = sqrt(max(0, r * r - d * d / 4)) * (large == sweep ? -1 : 1)
      let middle = CGPoint(x: (at.x + b.x) / 2 - dy / d * h, y: (at.y + b.y) / 2 + dx / d * h)
      let from = atan2(at.y - middle.y, at.x - middle.x)
      var turn = atan2(b.y - middle.y, b.x - middle.x) - from
      if sweep, turn < 0 { turn += 2 * .pi }
      if !sweep, turn > 0 { turn -= 2 * .pi }
      path.addRelativeArc(
        center: middle, radius: r, startAngle: .radians(from), delta: .radians(turn))
    }
  }
}
