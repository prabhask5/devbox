import Foundation

// What the states share, how long each lasts, and what is felt and heard in it.

nonisolated func ten(_ f: (Float) -> Float) -> SIMD16<Float> {
  var v = SIMD16<Float>()
  for i in 0..<10 { v[i] = f(Float(i)) }
  return v
}
nonisolated func all(_ x: Float) -> SIMD16<Float> { SIMD16(repeating: x) }
/// Light that runs over the fins.
nonisolated func wave(_ t: Float, _ speed: Float, _ i: Float) -> Float {
  0.32 + 1.1 * max(0, 1 - abs(mod(t * speed, 14) - 1 - i) * 0.42)
}
nonisolated func base(_ p: inout Pose) { (p.hp, p.cp, p.p) = (0.16, 0.12, -0.18) }
nonisolated func dead(_ p: inout Pose) { p = asleep }

nonisolated func reach(_ p: inout Pose, _ side: Side, _ to: V3, _ much: Float = 1) {
  if side == .left {
    (p.awL, p.wxL, p.wyL, p.wzL) = (much, to.x, to.y, to.z)
  } else {
    (p.awR, p.wxR, p.wyR, p.wzR) = (much, to.x, to.y, to.z)
  }
}

nonisolated let asleep: Pose = {
  var p = Pose()
  (p.hy, p.hz, p.hp, p.bp, p.cp, p.np, p.p, p.jaw) = (-0.5, -0.08, 0.34, 0.2, 0.3, 0.34, -0.14, 0)
  (p.axL, p.axR, p.ayL, p.ayR, p.azL, p.azR) = (0.46, 0.46, -0.4, -0.4, 0.52, 0.52)
  (p.agL, p.agR, p.ahL, p.ahR, p.ty, p.tc) = (0.75, 0.75, 0.5, 0.5, -1.3, -0.1)
  (p.o, p.l, p.eL, p.eR, p.core, p.iris) = (all(0.3), all(0), 0.5, 0.5, 0.1, 0.05)
  (p.eh, p.ec, p.es) = (0.016, 1, 0.07)
  return p
}()
nonisolated func mixed(_ a: Pose, _ b: Pose, _ t: Float) -> Pose {
  var p = a
  for i in 0..<Pose.count { p[i] = lerp(a[i], b[i], t) }
  return p
}

/// Things stand before him and turn their face half to us: a place on such a thing, in the world.
nonisolated let face = Float.pi - 1.15
nonisolated func place(_ z: Float, _ on: (x: Float, y: Float), _ d: Float) -> V3 {
  V3(cos(face) * on.x + sin(face) * d, on.y, z - sin(face) * on.x + cos(face) * d)
}
nonisolated func lamp(_ i: Int) -> (x: Float, y: Float) {
  i < 3 ? (0.5 - Float(i) * 0.5, 1.86) : (0.25 - Float(i - 3) * 0.5, 1.42)
}
nonisolated func typed(_ t: Float) -> Float {
  t < 0.5
    ? 0 : t < 3.6 ? min(9, floor((t - 0.5) * 5.2)) : max(0, 9 - floor((t - 3.6) * 12))
}
nonisolated func nutPlace(_ t: Float) -> Float {
  Keys(mod(t, 6), 0, 0.34).to(0.5, 0.34).to(1.7, 0.6).to(2.5, 0.2).to(3.4, 0.5).to(4.4, 0.34)
    .to(6, 0.34).now
}

/// One heavy step: plant, take the weight, push off, hang, fall.
nonisolated enum Gait {
  static let step: Float = 0.7
  static let stride: Float = 0.98
}
nonisolated func gait(_ p: inout Pose, _ t: Float) {
  let round = mod(t / Gait.step, 2)
  for side in [Side.left, .right] {
    let s: Float = side == .left ? 1 : -1
    let u = mod(round + (side == .left ? 0 : 1), 2) / 2
    let stands: Float = 0.62
    var f = FootAt(x: s * 0.36, y: 0, z: 0, r: s * 0.1, p: 0)
    if u < stands {
      let q = u / stands
      let up = smooth((q - 0.74) / 0.26)
      (f.z, f.p, f.y) = (lerp(0.62, -0.62, q) * Gait.stride, up * 0.55, sin(up * 0.55) * 0.17)
    } else {
      let q = (u - stands) / (1 - stands)
      f.z = lerp(-0.62, 0.62, smooth(q)) * Gait.stride
      f.y = 0.09 * (1 - q) + 0.36 * sin(.pi * pow(q, 0.82)) * (1 - q * 0.15)
      f.p = Keys(q, 0, 0.55).to(0.3, 0.5).to(0.72, -0.34).to(1, 0, .fall).now
    }
    p.set(side, f)
  }
  let ph = round / 2 * tau
  // just after a foot takes the weight
  let land = mod(t / Gait.step - 0.24 + 100, 1) * tau
  let over = sin(ph + 0.5)
  let way = cos(ph + 0.4)
  (p.hx, p.hr, p.hyaw, p.cyaw, p.cr) = (
    0.17 * over, -0.075 * over, 0.17 * way, -0.24 * way, 0.05 * over
  )
  (p.hy, p.hp, p.cp, p.np) = (-0.13 - 0.055 * cos(land), 0.2, 0.12, 0.1)
  (p.p, p.yaw, p.r) = (-0.26 + 0.04 * cos(land + 0.8), 0.06 * way, -0.03 * over)
  p.ty = -0.34 * cos(ph + 0.1)
  (p.azL, p.azR) = (0.42 - 0.2 * cos(ph), 0.42 + 0.2 * cos(ph))
  (p.ayL, p.ayR) = (-0.16 + 0.05 * cos(ph), -0.16 - 0.05 * cos(ph))
}

/// A moment in a state: a foot that lands, a clang, steam, a spark.
nonisolated struct Moment: Sendable {
  enum Kind: Sendable {
    case foot(Side)
    case knock, clang, spark, tick, steam
  }
  let at: Float
  let kind: Kind
  let hard: Float
  init(_ at: Float, _ kind: Kind, _ hard: Float = 1) {
    (self.at, self.kind, self.hard) = (at, kind, hard)
  }
}

nonisolated struct Habit: Sendable {
  /// How long it lasts.
  var long: Float
  /// What comes after it. Without one it begins again.
  var next: RexState?
  /// The thing he uses.
  var thing: Thing?
  /// How fast the ground goes by.
  var goes: Float = 0
  var moments: [Moment] = []
  /// The moment that stands for it where nothing may move.
  var still: Float?
}

nonisolated enum Thing: String, CaseIterable, Sendable {
  case console, bays, nut, lamps, pads, prompt, clock, drawer, search, press, belt, plug, signal
  case moon, key, ticket, devices, camera, sweep, handshake, slab, racks

  /// His arms are short and begin under his chin: what he uses is smaller than it is drawn, and stands close. Its size,
  /// how much nearer, how much higher. Hands and things go through the same change.
  var near: (size: Float, z: Float, y: Float) {
    switch self {
    case .lamps: (0.8, -0.22, 0)
    case .prompt: (0.8, 0.1, 0)
    case .clock: (0.74, -0.25, 0)
    case .drawer: (0.78, -0.2, 0)
    case .press: (0.8, -0.3, 0)
    case .belt: (0.85, -0.25, 0)
    case .plug: (0.8, -0.08, 0)
    case .key: (0.7, -0.15, 0)
    case .ticket: (0.78, -0.1, 0)
    case .devices: (0.85, -0.2, 0)
    case .handshake: (0.8, 0, 0)
    case .slab: (0.8, -0.2, 0)
    case .console: (0.8, -0.3, -0.24)
    case .search: (1, 0.55, 0)
    case .bays: (0.85, 0.35, 0)
    default: (1, 0, 0)
    }
  }
}

nonisolated extension RexState {
  static let habits: [RexState: Habit] = Dictionary(
    uniqueKeysWithValues: allCases.map { ($0, $0.made) })

  private var made: Habit {
    func m(_ at: Float, _ kind: Moment.Kind, _ hard: Float = 1) -> Moment { Moment(at, kind, hard) }
    let walks = (0..<8).map { i in
      m(mod(Float(i + 1) * Gait.step, Gait.step * 8), .foot(i % 2 == 1 ? .left : .right))
    }
    switch self {
    case .stand: return Habit(long: 9)
    case .off: return Habit(long: 6)
    case .boot:
      return Habit(
        long: 5, next: .ready,
        moments: [
          m(1.05, .foot(.left), 0.35), m(2.05, .steam), m(3.1, .foot(.right), 0.45), m(4.15, .tick),
        ])
    case .ready:
      return Habit(long: 2.5, next: .watch, moments: [m(0.66, .foot(.right), 1.7), m(1, .steam)])
    case .watch:
      return Habit(
        long: 12,
        moments: [
          m(3.6, .foot(.right), 0.35), m(6.95, .foot(.left), 0.4), m(10.35, .foot(.right), 0.3),
          m(11.45, .foot(.left), 0.3),
        ], still: 0.4)
    case .work: return Habit(long: 4, thing: .console, moments: [m(2.3, .steam, 0.7)])
    case .alert:
      return Habit(
        long: 5,
        moments: [
          m(0.46, .foot(.left), 1.1), m(0.95, .knock), m(1.22, .knock), m(3, .knock),
          m(3.27, .knock),
        ], still: 0.95)
    case .confirm: return Habit(long: 1.9, next: .watch, moments: [m(0.43, .clang)], still: 0.7)
    case .no: return Habit(long: 1.7, next: .keys, moments: [m(0.34, .clang)], still: 0.8)
    case .fault:
      return Habit(
        long: 5.2,
        moments: [
          m(0.7, .spark), m(2.88, .spark, 1.4), m(3.08, .foot(.right), 1.2), m(4.2, .spark, 0.6),
        ], still: 1)
    case .down:
      return Habit(
        long: 4.2, next: .off,
        moments: [m(1.45, .tick), m(3.05, .foot(.left), 1.1), m(3.3, .steam, 1.3)])
    case .keys: return Habit(long: 8)
    case .scan: return Habit(long: 2.4)
    case .walk: return Habit(long: Gait.step * 8, goes: Gait.stride / Gait.step, moments: walks)
    case .land:
      return Habit(
        long: 3.3, next: .watch,
        moments: [
          m(0.44, .foot(.left), 0.6), m(1.2, .foot(.left), 2.4), m(1.21, .foot(.right)),
          m(1.75, .steam), m(2.75, .foot(.left), 0.4), m(2.95, .foot(.right), 0.4),
        ])
    case .film:
      return Habit(
        long: 9,
        moments: (0..<10).map { m(0.35 + Float($0) * 0.05, .tick) } + [
          m(1.18, .foot(.right), 2.2), m(1.3, .steam, 1.2),
        ])
    case .bays:
      return Habit(
        long: 7.2, thing: .bays,
        moments: (0..<3).map { m(Float($0) * 2.4 + 0.62, .foot(.right), 1.2) }, still: 3.1)
    case .nut: return Habit(long: 6, thing: .nut)
    case .lamps:
      return Habit(
        long: 6.4, thing: .lamps, moments: (0..<5).map { m(Float($0) * 0.9 + 0.42, .tick) })
    case .pads: return Habit(long: 6.6, thing: .pads, still: 3.4)
    case .prompt: return Habit(long: 6.4, thing: .prompt, still: 2.2)
    case .clock:
      return Habit(long: 8, thing: .clock, moments: (0..<8).map { m(Float($0) + 0.08, .tick) })
    case .drawer:
      return Habit(
        long: 6.6, thing: .drawer, moments: [m(2, .foot(.right), 0.7), m(4.62, .clang, 0.4)])
    case .search: return Habit(long: 7, thing: .search)
    case .press: return Habit(long: 6.6, thing: .press, moments: [m(3.5, .steam, 0.8)], still: 4.6)
    case .belt: return Habit(long: 6.6, thing: .belt)
    case .plug:
      return Habit(
        long: 6.4, thing: .plug, moments: [m(2.38, .clang), m(2.4, .spark, 0.8)], still: 4.5)
    case .signal: return Habit(long: 6.4, thing: .signal)
    case .moon: return Habit(long: 8, thing: .moon, still: 1.3)
    case .key: return Habit(long: 6, thing: .key, moments: [m(3.36, .clang, 0.6)])
    case .ticket:
      return Habit(
        long: 6, thing: .ticket,
        moments: [m(0.67, .tick)] + (0..<6).map { m(0.92 + Float($0) * 0.26, .tick) }, still: 3.8)
    case .devices: return Habit(long: 5.8, thing: .devices, still: 1.6)
    case .camera:
      return Habit(
        long: 5.2, thing: .camera, moments: [m(0.8, .foot(.left), 0.9), m(2.4, .tick)], still: 1.6)
    case .sweep: return Habit(long: 6, thing: .sweep)
    case .done:
      return Habit(long: 5, moments: [m(0.66, .foot(.right), 1.7), m(1, .steam)], still: 0.2)
    case .handshake: return Habit(long: 5.6, thing: .handshake, moments: [m(1.38, .clang, 0.7)])
    case .lost:
      return Habit(long: 7, thing: .slab, moments: [m(3.98, .foot(.left), 0.9)], still: 1.6)
    case .way:
      return Habit(
        long: Gait.step * 8, thing: .racks, goes: Gait.stride / Gait.step, moments: walks)
    }
  }
}

/// Nobody stands the same way twice: the line of the back, the head and the tail for each thing he does. And his hands
/// go through the same change as what they hold.
nonisolated func near(_ p: Pose, _ state: RexState) -> Pose {
  var p = p
  if let n = RexState.habits[state]?.thing?.near {
    (p.wxL, p.wxR) = (p.wxL * n.size, p.wxR * n.size)
    (p.wyL, p.wyR) = (p.wyL * n.size + n.y, p.wyR * n.size + n.y)
    (p.wzL, p.wzR) = (p.wzL * n.size + n.z, p.wzR * n.size + n.z)
  }
  func add(hp: Float = 0, cp: Float = 0, p q: Float = 0, hr: Float = 0, r: Float = 0, tc: Float = 0)
  {
    p.hp += hp
    p.cp += cp
    p.p += q
    p.hr += hr
    p.r += r
    p.tc += tc
  }
  switch state {
  case .bays: add(hr: 0.05, r: -0.07, tc: 0.3)
  case .nut: add(hp: 0.08, p: 0.2, r: 0.12, tc: 0.5)
  case .lamps: add(hp: 0.02, p: -0.06, r: 0.1, tc: 0.35)
  case .pads: add(hp: 0.1, cp: 0.06, p: 0.12, tc: 0.4)
  case .prompt: add(hp: 0.02, r: -0.05, tc: 0.15)
  case .clock: add(hp: -0.1, p: 0.1, r: 0.1, tc: 0.25)
  case .drawer: add(p: -0.04, r: -0.06, tc: 0.3)
  case .search: add(hp: 0.06, tc: 0.5)
  case .press: add(hp: -0.04, p: 0.12, r: 0.1, tc: 0.2)
  case .belt: add(hp: -0.04, p: -0.06, r: 0.1, tc: 0.25)
  case .plug: add(hp: 0.02, r: -0.1, tc: 0.5)
  case .signal: add(hp: -0.06, cp: -0.06, p: 0.14, tc: 0.9)
  case .key: add(hp: 0.03, p: -0.06, r: 0.1, tc: 0.3)
  case .ticket: add(p: -0.06, r: -0.1, tc: 0.35)
  case .devices: add(r: 0.08, tc: 0.25)
  case .camera: add(hp: -0.08, p: 0.1, tc: 0.9)
  case .sweep: add(hp: 0.05, r: 0.1)
  case .handshake: add(hp: 0.06, p: 0.02, r: 0.12, tc: 0.45)
  case .lost: add(hp: 0.05, r: 0.06, tc: 0.1)
  default: break
  }
  return p
}

nonisolated extension RexCam {
  /// From where, at what, and how wide (degrees).
  var view: (from: V3, at: V3, angle: Float) {
    switch self {
    case .hero: (V3(4.6, 1.95, 3.3), V3(0, 1.58, -0.55), 46)
    case .stage: (V3(4.95, 1.9, 3.15), V3(0.02, 1.56, -0.55), 45)
    case .leap: (V3(4.6, 2.0, 5.4), V3(0, 1.85, -0.5), 44)
    case .front: (V3(0, 1.9, 6.0), V3(0, 1.6, -0.2), 40)
    case .side: (V3(6.2, 1.7, -0.6), V3(0, 1.5, -0.6), 42)
    case .back: (V3(-3.6, 2.9, -5.4), V3(0, 1.5, -0.5), 42)
    case .bust: (V3(2.3, 2.55, 3.6), V3(0, 2.25, 0.05), 36)
    case .perch: (V3(1.9, 2.7, 4.2), V3(0, 2.45, 0), 36)
    case .sill: (V3(1.9, 2.75, 4.2), V3(0, 2.62, 0), 31)
    case .look: (V3(1.0, 2.35, 4.9), V3(0, 1.95, 0), 40)
    case .ring: (V3(2.9, 1.95, 4.9), V3(0, 1.55, -0.35), 42)
    case .walk: (V3(4.7, 1.8, 3.4), V3(0, 1.5, -0.45), 43)
    case .desk: (V3(6.0, 2.15, 3.9), V3(0, 1.48, 0.34), 42)
    case .hall: (V3(1.5, 1.75, 6.2), V3(0, 1.6, -0.2), 42)
    case .scene: (V3(4.1, 2.05, 5.0), V3(0.1, 1.4, 0.12), 47)
    case .glass: (V3(0.9, 2.05, 5.2), V3(0, 1.7, 0), 44)
    case .island: (V3(1.4, 2.6, 4.6), V3(0, 2.45, 0.05), 33)
    case .hurt: (V3(2.2, 2.0, 4.4), V3(-0.1, 1.95, 0.1), 47)
    case .corner: (V3(2.2, 2.4, 4.7), V3(0.5, 2.05, 0), 46)
    }
  }
  /// `.scene` is another one where the thing stands before him.
  func meant(for state: RexState) -> RexCam {
    guard self == .scene else { return self }
    switch state {
    case .lamps, .prompt, .clock, .drawer, .search, .press, .key, .ticket, .camera, .lost,
      .handshake, .bays, .moon, .devices, .plug:
      return .desk
    case .way: return .hall
    default: return .scene
    }
  }
}
