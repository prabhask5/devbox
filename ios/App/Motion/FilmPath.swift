import Foundation

/// The camera of the opening: eyes in the dark, round him, and in through his eye.
nonisolated enum FilmPath {
  /// When the page shows through his eye, and when it is there.
  static let opens: Float = 1.98
  static let long: Float = 2.62

  private struct Stop {
    let t: Float
    let from: V3
    let at: V3
    let angle: Float
  }
  private static let stops = [
    Stop(t: 0, from: V3(2.4, 2.55, 3.0), at: V3(0, 2.35, 0.1), angle: 30),
    Stop(t: 0.32, from: V3(2.5, 2.55, 3.0), at: V3(0, 2.35, 0.1), angle: 30),
    Stop(t: 0.72, from: V3(4.9, 2.1, -0.6), at: V3(0, 1.7, -0.5), angle: 44),
    Stop(t: 1.02, from: V3(3.6, 1.5, 4.2), at: V3(0, 1.6, -0.3), angle: 48),
    Stop(t: 1.32, from: V3(2.1, 1.5, 5.0), at: V3(0, 1.62, -0.3), angle: 46),
    Stop(t: 1.7, from: V3(0.6, 2.2, 4.3), at: V3(0, 2.1, 0), angle: 42),
    Stop(t: 2.12, from: V3(0.1, 2.42, 2.6), at: V3(0.2, 2.4, 0.5), angle: 36),
    Stop(t: 2.45, from: V3(0.3, 2.42, 1.5), at: V3(0.33, 2.42, 0.6), angle: 32),
    Stop(t: 9, from: V3(0.3, 2.42, 1.5), at: V3(0.33, 2.42, 0.6), angle: 32),
  ]

  /// Call it when his body stands as it is at `t`.
  static func look(_ look: inout Air.Look, _ t: Float, _ body: RexBody) {
    var i = 0
    while i < stops.count - 2 && t > stops[i + 1].t { i += 1 }
    let a = stops[max(0, i - 1)]
    let b = stops[i]
    let c = stops[i + 1]
    let d = stops[min(stops.count - 1, i + 2)]
    let long = c.t - b.t
    let u = clamp((t - b.t) / long)
    func smoothly(_ way: KeyPath<Stop, V3>) -> V3 {
      func speed(_ from: V3, _ to: V3, _ time: Float) -> V3 {
        (to - from) * (long / max(0.05, time))
      }
      let m1 = i == 0 ? V3() : speed(a[keyPath: way], c[keyPath: way], c.t - a.t)
      let m2 = i > 5 ? V3() : speed(b[keyPath: way], d[keyPath: way], d.t - b.t)
      let u2 = u * u
      let u3 = u2 * u
      let start = b[keyPath: way] * (2 * u3 - 3 * u2 + 1) + m1 * (u3 - 2 * u2 + u)
      return start + c[keyPath: way] * (3 * u2 - 2 * u3) + m2 * (u3 - u2)
    }
    look.from = smoothly(\.from)
    look.at = smoothly(\.at)
    // at its beginning and at its end it holds on to his head
    let holds = Keys(t, 0.3, 1).to(0.7, 0).to(1.66, 0).to(2.08, 1).now
    if holds > 0 {
      let eye = body.head.world.point(V3(t < 1 ? 0 : 0.35, 0.46, t < 1 ? 0.5 : 1.3))
      look.at = mix(look.at, eye, holds)
      let near = lerp(1.7, 0.3, smooth((t - 1.8) / 0.65))
      look.from = mix(look.from, eye + (t > 1.6 ? V3(0.02, 0.02, near) : V3(2.3, 0.15, 2.7)), holds)
    }
    look.angle = lerp(b.angle, c.angle, smooth(u))
    look.dark = Keys(t, 0.1, 0.12).to(0.8, 0.6).to(1.16, 0.75).to(1.22, 1.45, .now).to(1.6, 1).now
    look.floor = Keys(t, 0.4, 0).to(1, 0.7).now
    look.shakes = 1.6
  }

  /// How far his eye is open over the page, 0 to 1.
  static func open(_ t: Float) -> Float { pow(Keys(t, opens, 0).to(2.6, 1).now, 2.2) }
}
