import Foundation

// The small mathematics of the model. Plain Swift, so that it can be run and looked at on any computer.

typealias V3 = SIMD3<Float>
typealias V4 = SIMD4<Float>

nonisolated let tau = Float.pi * 2

nonisolated func clamp(_ x: Float, _ low: Float = 0, _ high: Float = 1) -> Float {
  min(high, max(low, x))
}
nonisolated func lerp(_ a: Float, _ b: Float, _ t: Float) -> Float { a + (b - a) * t }
nonisolated func mix(_ a: V3, _ b: V3, _ t: Float) -> V3 { a + (b - a) * t }
nonisolated func smooth(_ t: Float) -> Float {
  let t = clamp(t)
  return t * t * (3 - 2 * t)
}
nonisolated func mod(_ a: Float, _ b: Float) -> Float { a.truncatingRemainder(dividingBy: b) }
nonisolated func square(_ x: Float) -> Float { x * x }
nonisolated func cube(_ x: Float) -> Float { x * x * x }
nonisolated func hash(_ n: Float) -> Float {
  let s = sin(Double(n) * 127.1 + 11.7) * 43758.5453
  return Float(s - s.rounded(.down))
}
/// Half a sine from `a` to `b`.
nonisolated func bump(_ t: Float, _ a: Float, _ b: Float) -> Float {
  t <= a || t >= b ? 0 : sin((t - a) / (b - a) * .pi)
}

nonisolated func dot(_ a: V3, _ b: V3) -> Float { (a * b).sum() }
nonisolated func cross(_ a: V3, _ b: V3) -> V3 {
  V3(a.y * b.z - a.z * b.y, a.z * b.x - a.x * b.z, a.x * b.y - a.y * b.x)
}
nonisolated func length(_ a: V3) -> Float { dot(a, a).squareRoot() }
nonisolated func unit(_ a: V3) -> V3 {
  let l = length(a)
  return l > 1e-12 ? a / l : a
}

/// How a key is reached: softly, falling into it, thrown and slowing, evenly, at once, or a little too far and back.
nonisolated enum Way {
  case soft, fall, slow, even, now, back

  static func back(_ t: Float) -> Float { 1 + 2.4 * cube(t - 1) + 1.4 * square(t - 1) }

  func callAsFunction(_ t: Float) -> Float {
    switch self {
    case .soft: smooth(t)
    case .fall: cube(t)
    case .slow: 1 - cube(1 - t)
    case .even: t
    case .now: 1
    case .back: Way.back(t)
    }
  }
}

/// Key frames without a list: `Keys(t, 0, 1).to(0.5, 2).to(1, 0, .fall).now`.
nonisolated struct Keys {
  private let t: Float
  private var at: Float
  private var value: Float
  private var found: Bool

  init(_ t: Float, _ at: Float, _ value: Float) {
    (self.t, self.at, self.value, found) = (t, at, value, t <= at)
  }
  @inline(__always)
  func to(_ next: Float, _ there: Float, _ way: Way = .soft) -> Keys {
    guard !found else { return self }
    var keys = self
    if t < next {
      keys.value = lerp(value, there, way((t - at) / (next - at)))
      keys.found = true
    } else {
      (keys.at, keys.value) = (next, there)
    }
    return keys
  }
  var now: Float { value }
}

/// A turn in space.
nonisolated struct Turn: Equatable {
  var v: V4 = V4(0, 0, 0, 1)

  init() {}
  init(_ v: V4) { self.v = v }
  init(_ angle: Float, about axis: V3) {
    let s = sin(angle / 2)
    v = V4(axis.x * s, axis.y * s, axis.z * s, cos(angle / 2))
  }
  /// First z, then y, then x (`.xyz`), or first z, then x, then y (`.yxz`), as the board's model is written.
  init(x: Float, y: Float, z: Float, first: Order = .xyz) {
    let a = Turn(x, about: V3(1, 0, 0))
    let b = Turn(y, about: V3(0, 1, 0))
    let c = Turn(z, about: V3(0, 0, 1))
    self = first == .xyz ? a * b * c : b * a * c
  }
  enum Order { case xyz, yxz }

  /// The shortest turn from one direction to another.
  init(from a: V3, to b: V3) {
    let w = dot(a, b) + 1
    if w < 1e-6 {
      self = Turn(.pi, about: abs(a.x) > abs(a.z) ? unit(V3(-a.y, a.x, 0)) : unit(V3(0, -a.z, a.y)))
      return
    }
    let c = cross(a, b)
    let q = V4(c.x, c.y, c.z, w)
    v = q / (q * q).sum().squareRoot()
  }
  /// The turn whose three axes these are.
  init(_ x: V3, _ y: V3, _ z: V3) {
    let trace = x.x + y.y + z.z
    if trace > 0 {
      let s = 0.5 / (trace + 1).squareRoot()
      v = V4((y.z - z.y) * s, (z.x - x.z) * s, (x.y - y.x) * s, 0.25 / s)
    } else if x.x > y.y && x.x > z.z {
      let s = 2 * (1 + x.x - y.y - z.z).squareRoot()
      v = V4(0.25 * s, (y.x + x.y) / s, (z.x + x.z) / s, (y.z - z.y) / s)
    } else if y.y > z.z {
      let s = 2 * (1 + y.y - x.x - z.z).squareRoot()
      v = V4((y.x + x.y) / s, 0.25 * s, (z.y + y.z) / s, (z.x - x.z) / s)
    } else {
      let s = 2 * (1 + z.z - x.x - y.y).squareRoot()
      v = V4((z.x + x.z) / s, (z.y + y.z) / s, 0.25 * s, (x.y - y.x) / s)
    }
  }

  static func * (a: Turn, b: Turn) -> Turn {
    let (p, q) = (a.v, b.v)
    return Turn(
      V4(
        p.x * q.w + p.w * q.x + p.y * q.z - p.z * q.y,
        p.y * q.w + p.w * q.y + p.z * q.x - p.x * q.z,
        p.z * q.w + p.w * q.z + p.x * q.y - p.y * q.x,
        p.w * q.w - p.x * q.x - p.y * q.y - p.z * q.z))
  }
  static func * (q: Turn, p: V3) -> V3 {
    let u = V3(q.v.x, q.v.y, q.v.z)
    let t = cross(u, p) * 2
    return p + t * q.v.w + cross(u, t)
  }
}

/// A place, a turn and a size: four columns, laid out as Metal's `float4x4`.
nonisolated struct Matrix {
  var x = V4(1, 0, 0, 0)
  var y = V4(0, 1, 0, 0)
  var z = V4(0, 0, 1, 0)
  var w = V4(0, 0, 0, 1)

  init() {}
  init(_ x: V4, _ y: V4, _ z: V4, _ w: V4) { (self.x, self.y, self.z, self.w) = (x, y, z, w) }
  init(at p: V3, turn: Turn = Turn(), size s: V3 = V3(1, 1, 1)) {
    let a = turn * V3(s.x, 0, 0)
    let b = turn * V3(0, s.y, 0)
    let c = turn * V3(0, 0, s.z)
    (x, y, z, w) = (V4(a, 0), V4(b, 0), V4(c, 0), V4(p, 1))
  }

  static func * (m: Matrix, v: V4) -> V4 { m.x * v.x + m.y * v.y + m.z * v.z + m.w * v.w }
  static func * (a: Matrix, b: Matrix) -> Matrix { Matrix(a * b.x, a * b.y, a * b.z, a * b.w) }
  func point(_ p: V3) -> V3 {
    let v = self * V4(p, 1)
    return V3(v.x, v.y, v.z)
  }
  func way(_ p: V3) -> V3 {
    let v = self * V4(p, 0)
    return V3(v.x, v.y, v.z)
  }
  var place: V3 { V3(w.x, w.y, w.z) }

  /// Of a camera at `eye` that looks at `at`.
  static func look(from eye: V3, at: V3, up: V3) -> Matrix {
    let z = unit(eye - at)
    let x = unit(cross(up, z))
    let y = cross(z, x)
    return Matrix(
      V4(x.x, y.x, z.x, 0), V4(x.y, y.y, z.y, 0), V4(x.z, y.z, z.z, 0),
      V4(-dot(x, eye), -dot(y, eye), -dot(z, eye), 1))
  }
  /// `angle`: how much is seen from bottom to top.
  static func lens(angle: Float, aspect: Float, near: Float, far: Float) -> Matrix {
    let f = 1 / tan(angle / 2)
    return Matrix(
      V4(f / aspect, 0, 0, 0), V4(0, f, 0, 0), V4(0, 0, far / (near - far), -1),
      V4(0, 0, near * far / (near - far), 0))
  }
  static func flat(
    left: Float, right: Float, bottom: Float, top: Float, near: Float, far: Float
  ) -> Matrix {
    Matrix(
      V4(2 / (right - left), 0, 0, 0), V4(0, 2 / (top - bottom), 0, 0),
      V4(0, 0, 1 / (near - far), 0),
      V4(
        (left + right) / (left - right), (top + bottom) / (bottom - top), near / (near - far), 1))
  }
}
