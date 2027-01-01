import Foundation

/// He, over time: his posture with its weight, his tail, the dust and the sparks. It goes on in small steps, the same
/// for the same steps, and makes nothing new while it does.
nonisolated final class Life {
  private(set) var state: RexState
  /// Where in the state he is, and how long he is there at all, in seconds.
  private(set) var t: Float = 0
  private(set) var age: Float
  private(set) var pose = Pose()
  /// The joints of his tail, in the world.
  private(set) var joints = [V3](repeating: V3(), count: RexBody.links + 1)
  private(set) var joined = [V3](repeating: V3(), count: RexBody.links + 1)
  /// How far he has walked.
  private(set) var walked: Float = 0
  private(set) var shake: Float = 0
  /// The ring on the glass after a knock, from 1 to 0.
  private(set) var glass: Float = 0
  /// Dust, steam, sparks.
  private(set) var bits = [Bit](repeating: Bit(), count: Life.most)
  private(set) var rings = [Ring](repeating: Ring(), count: 6)

  var given = Acts.Given()
  /// A foot, a clang: to be felt and heard.
  var onMoment: ((Moment) -> Void)?
  var onNext: ((RexState) -> Void)?

  static let most = 120
  struct Bit {
    enum Kind { case dust, steam, spark }
    var isThere = false
    var wait: Float = 0
    var at = V3()
    var speed = V3()
    var t: Float = 0
    var long: Float = 0
    var size: Float = 0
    var grows: Float = 0
    var falls: Float = 0
    var kind = Kind.dust
    var alpha: Float = 0
  }
  struct Ring {
    var isThere = false
    var x: Float = 0
    var z: Float = 0
    var t: Float = 0
    var hard: Float = 0
  }

  private let body: RexBody
  private var habit: Habit
  private var plain = Pose()
  private var before = Pose()
  private var off = [Float](repeating: 0, count: Pose.count)
  private var speed = [Float](repeating: 0, count: Pose.count)
  private var lifts: (Lift?, Lift?) = (nil, nil)
  private var bounce = (x: Float(0), v: Float(0))
  private var nod = (x: Float(0), v: Float(0))
  private var chin = (x: Float(0), v: Float(0))
  private var nextBit = 0
  private var nextRing = 0
  private var lastGiven: Float?
  private var seed: UInt64

  /// A foot on its way to where it has to be.
  private struct Lift {
    var from: FootAt
    var far: Float
    var waits: Float
    var long: Float
    var t: Float = 0
  }

  init(_ state: RexState, body: RexBody, age: Float = 0) {
    (self.state, self.body, self.age) = (state, body, age)
    habit = RexState.habits[state]!
    seed = UInt64(age * 1000) &+ 0x9E37_79B9
    plain = wanted()
    (before, pose) = (plain, plain)
    body.spine(pose)
    let root = body.tailRoot
    for i in joints.indices { joints[i] = root + V3(0, -0.06, -RexBody.link) * Float(i) }
    joined = joints
    for _ in 0..<40 { swing(1 / 60) }
  }

  var goes: Bool { habit.goes > 0 }

  func go(to next: RexState) {
    guard next != state else { return }
    (state, habit, t, lastGiven) = (next, RexState.habits[next]!, 0, nil)
    carry()
  }
  /// The state from its beginning, also when he is in it.
  func again() {
    (t, lastGiven) = (0, nil)
    carry()
  }

  /// The one posture that stands for the state where nothing may move.
  func rest() {
    (off, speed) = (off.map { _ in 0 }, speed.map { _ in 0 })
    (lifts, bounce, nod, chin, shake, glass) = ((nil, nil), (0, 0), (0, 0), (0, 0), 0, 0)
    t = habit.still ?? habit.long * 0.45
    var p = wanted()
    hold(&p)
    (plain, before, pose) = (p, p, p)
    for i in bits.indices { bits[i].isThere = false }
    for i in rings.indices { rings[i].isThere = false }
    body.spine(pose)
    for _ in 0..<30 { swing(1 / 30) }
  }

  private func wanted(_ later: Float = 0) -> Pose {
    given.age = age
    return Acts.pose(state, t + later, given)
  }

  /// Whatever comes next takes over his pose and his speed. A foot that has to go somewhere else is lifted there, one
  /// after the other.
  private func carry() {
    let to = wanted()
    let soon = wanted(1 / 60)
    for i in 0..<Pose.feet {
      off[i] = plain[i] - to[i]
      let was = (plain[i] - before[i]) * 60
      speed[i] = clamp(was - (soon[i] - to[i]) * 60, -6, 6)
    }
    lifts = (nil, nil)
    var later: Float = 0
    for side in to.hx > plain.hx ? [Side.right, .left] : [.left, .right] {
      let (a, b) = (plain.foot(side), to.foot(side))
      let far = hypot(a.x - b.x, a.z - b.z)
      if far < 0.012 && abs(a.y - b.y) < 0.012 { continue }
      let lift = Lift(
        from: a, far: far, waits: a.y > 0.03 ? 0 : later, long: far > 0.05 ? 0.3 + far * 0.16 : 0.24
      )
      if side == .left { lifts.0 = lift } else { lifts.1 = lift }
      if far > 0.05 { later += habit.goes > 0 ? 0.1 : 0.24 }
    }
  }

  func step(_ dt: Float) {
    age += dt
    let was = t
    t += dt
    if state == .boot || state == .down, let u = given.u {
      let at = clamp(u) * habit.long
      fire(lastGiven ?? at, at)
      lastGiven = at
    } else if t >= habit.long {
      fire(was, habit.long)
      let over = t - habit.long
      if let next = habit.next {
        (state, habit, t, lastGiven) = (next, RexState.habits[next]!, over, nil)
        carry()
        onNext?(next)
      } else {
        t = over
        fire(-1e-6, t)
        carry()
      }
    } else {
      fire(was, t)
    }

    var p = wanted()
    let w: Float = 8.5
    let e = exp(-w * dt)
    for i in 0..<Pose.feet where off[i] != 0 {
      let c = speed[i] + w * off[i]
      off[i] = (off[i] + c * dt) * e
      speed[i] = (speed[i] - w * c * dt) * e
      if abs(off[i]) < 1e-5 { off[i] = 0 }
      p[i] += off[i]
    }
    lift(.left, &lifts.0, &p, dt)
    lift(.right, &lifts.1, &p, dt)
    hold(&p)
    // (His speed is counted for a sixtieth of a second, however long this step was.)
    let scale = 1 / (60 * max(dt, 1e-3))
    for i in 0..<Pose.feet { before[i] = p[i] - (p[i] - plain[i]) * scale }
    plain = p

    spring(&bounce, 260, 17, dt)
    spring(&nod, 130, 11, dt)
    spring(&chin, 300, 13, dt)
    p.hy += clamp(bounce.x, -0.16, 0.1)
    p.cp += nod.x * 0.35
    p.np += nod.x * 0.5
    p.p += nod.x * 0.4
    p.jaw = max(0, p.jaw + chin.x * 0.8)
    p.ayL -= nod.x * 0.5
    p.ayR -= nod.x * 0.5
    pose = p

    shake *= exp(-7.5 * dt)
    glass = max(0, glass - dt * 2.4)
    walked += habit.goes * 0.72 * dt
    fly(dt)
    body.spine(pose)
    let n = max(1, min(6, Int((dt * 120).rounded())))
    for _ in 0..<n { swing(dt / Float(n)) }
  }

  private func spring(_ s: inout (x: Float, v: Float), _ k: Float, _ c: Float, _ dt: Float) {
    let n = max(1, (dt * 240).rounded(.up))
    for _ in 0..<Int(n) {
      s.v += (-k * s.x - c * s.v) * (dt / n)
      s.x += s.v * (dt / n)
    }
  }

  private func lift(_ side: Side, _ lift: inout Lift?, _ p: inout Pose, _ dt: Float) {
    guard var q = lift else { return }
    q.t += dt
    let u = clamp((q.t - q.waits) / q.long)
    let w = smooth(u)
    lift = u >= 1 ? nil : q
    var f = p.foot(side)
    if u >= 1 {
      if q.far > 0.12 && f.y < 0.02 { say(Moment(0, .foot(side), min(0.7, q.far))) }
      return
    }
    f.x = lerp(q.from.x, f.x, w)
    f.z = lerp(q.from.z - habit.goes * q.t, f.z, w)
    f.r = lerp(q.from.r, f.r, w)
    f.p = lerp(q.from.p, f.p, w) - sin(.pi * u) * min(0.3, q.far * 0.6)
    f.y = lerp(q.from.y, f.y, w)
    if q.far > 0.05 { f.y += sin(.pi * pow(u, 0.85)) * clamp(q.far * 0.5, 0.05, 0.26) }
    p.set(side, f)
  }

  /// A foot is never farther from him than his leg is long, and his hips never leave the reach of his legs.
  private func hold(_ p: inout Pose) {
    var top: Float = 9
    for side in [Side.left, .right] {
      let s: Float = side == .left ? 0.36 : -0.36
      var f = p.foot(side)
      let (x, z) = (p.hx + s - f.x, p.hz - f.z + 0.2)
      let d = hypot(x, z)
      if d > 1 {
        f.x += x * (1 - 1 / d)
        f.z += z * (1 - 1 / d)
        f.y = max(f.y, min(0.12, d - 1))
        p.set(side, f)
      }
      let e = hypot(p.hx + s - f.x, p.hz - f.z + 0.2)
      top = min(top, f.y + 0.46 - 0.12 * max(0, f.p) + max(0.09, 1.44 - e * e).squareRoot())
    }
    p.hy -= max(0, 1.3 + p.hy - top)
  }

  /// The tail has weight of its own: it is dragged by the hips, swings past, and lies on the floor.
  private func swing(_ dt: Float) {
    let n = RexBody.links
    let world = body.hips.world
    let root = body.tailRoot
    (joints[0], joined[0]) = (root, root)
    var way = unit(world.way(V3(0, -0.2, -1)))
    way.y -= 0.04
    way = unit(way)
    let keep = pow(0.9, dt * 60)
    for i in 1...n {
      let v = (joints[i] - joined[i]) * keep
      joined[i] = joints[i]
      joints[i] += v
      joints[i].y -= 3.2 * dt * dt
    }
    var flat = unit(V3(way.x, 0, way.z))
    for i in 1...n {
      let q = Float(i) / Float(n)
      flat = Turn(pose.ty * (0.14 + q * 0.2) * 0.55, about: V3(0, 1, 0)) * flat
      let y = lerp(way.y, -0.12 + 0.42 * q, smooth(q * 1.35)) + pose.tc * q
      var to = unit(V3(flat.x, y, flat.z)) * RexBody.link + joints[i - 1]
      to.y = max(to.y, RexBody.thick(i) * 0.95)
      let pull = 1 - pow(1 - lerp(0.34, 0.085, q.squareRoot()), dt * 60)
      joints[i] = mix(joints[i], to, pull)
    }
    for _ in 0..<3 {
      for i in 1...n {
        let d = joints[i] - joints[i - 1]
        let l = max(length(d), 1e-4)
        let x = (l - RexBody.link) / l
        if i == 1 {
          joints[i] -= d * x
        } else {
          joints[i] -= d * (x * 0.6)
          joints[i - 1] += d * (x * 0.4)
        }
        joints[i].y = max(joints[i].y, RexBody.thick(i) * 0.9)
      }
    }
    joints[0] = root
  }

  // MARK: - what flies

  private func chance() -> Float {
    seed ^= seed << 13
    seed ^= seed >> 7
    seed ^= seed << 17
    return Float(seed >> 40) / Float(1 << 24)
  }
  private func throwBit(_ b: Bit) {
    bits[nextBit] = b
    bits[nextBit].isThere = true
    nextBit = (nextBit + 1) % Life.most
  }

  private func fire(_ a: Float, _ b: Float) {
    for m in habit.moments where m.at > a && m.at <= b { say(m) }
  }
  private func say(_ m: Moment) {
    let k = m.hard
    switch m.kind {
    case .foot(let side):
      bounce.v -= 1.1 * k
      nod.v += 1.5 * k
      chin.v += 1.6 * k
      shake = max(shake, 0.55 * k)
      let f = plain.foot(side)
      let (x, z) = (f.x * 0.86, f.z * 0.72 + RexBody.back)
      rings[nextRing] = Ring(isThere: true, x: x, z: z, t: 0, hard: k)
      nextRing = (nextRing + 1) % rings.count
      for _ in 0..<Int(7 * k + 4) {
        let a = chance() * tau
        let v = 0.7 + chance() * 1.5 * k
        throwBit(
          Bit(
            at: V3(x + cos(a) * 0.24, 0.04, z + sin(a) * 0.3),
            speed: V3(cos(a) * v, 0.5 + chance() * 1.3 * k, sin(a) * v),
            long: 0.45 + chance() * 0.45,
            size: 0.05 + chance() * 0.12, grows: 0.1, falls: 4, alpha: 0.5))
      }
    case .steam:
      for s: Float in [1, -1] {
        for i in 0..<Int(14 * k) {
          throwBit(
            Bit(
              wait: Float(i) * 0.022, at: V3(s * 0.4, 2.05, -0.3),
              speed: V3(s * (0.7 + chance() * 0.8), 0.5 + chance() * 0.5, -0.8 - chance() * 0.6),
              long: 0.8 + chance() * 0.5, size: 0.12, grows: 0.6, falls: -0.5, kind: .steam,
              alpha: 0.32))
        }
      }
    case .spark:
      for _ in 0..<Int(24 * k) {
        let a = chance() * tau
        throwBit(
          Bit(
            at: V3(-0.32, 2.2, 0.32),
            speed: V3(cos(a) * 1.6 - 0.6, 1 + chance() * 2, sin(a) * 1.4 + 0.6),
            long: 0.3 + chance() * 0.4, size: 0.06, grows: 0.1, falls: 8, kind: .spark, alpha: 1))
      }
    case .clang:
      bounce.v -= 0.5
      shake = max(shake, 0.3)
      for i in 0..<12 {
        let a = Float(i) / 12 * tau
        throwBit(
          Bit(
            at: V3(0, 2.05, 0.75), speed: V3(cos(a) * 2.2, sin(a) * 2.2, 0.8), long: 0.3,
            size: 0.07,
            grows: 0.1, falls: 1, kind: .spark, alpha: 1))
      }
    case .knock: glass = 1
    case .tick: break
    }
    onMoment?(m)
  }

  private func fly(_ dt: Float) {
    for i in rings.indices where rings[i].isThere {
      rings[i].t += dt
      rings[i].z -= habit.goes * 0.72 * dt
      if rings[i].t >= 0.9 { rings[i].isThere = false }
    }
    let slow = exp(-2.2 * dt)
    for i in bits.indices where bits[i].isThere {
      if bits[i].wait > 0 {
        bits[i].wait -= dt
        continue
      }
      var b = bits[i]
      b.t += dt
      b.speed.y -= b.falls * dt
      b.speed.x *= slow
      b.speed.z *= slow
      b.at += b.speed * dt
      if b.at.y < 0.02 {
        b.at.y = 0.02
        b.speed.y *= -0.3
      }
      if b.kind == .dust { b.at.z -= habit.goes * 0.72 * dt }
      b.isThere = b.t < b.long
      bits[i] = b
    }
  }

  /// Where his hands are and what his tail did, for what he uses.
  func stand(seen: Float) { body.pose(pose, tail: joints, seen: seen) }
}
