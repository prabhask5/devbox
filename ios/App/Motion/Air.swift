import Foundation

/// All that one picture needs besides the shapes: where it is seen from and how it is lit. As in `Rex.metal`.
nonisolated struct Air {
  var sight = Matrix()
  var key = Matrix()
  var eye = V4()
  var right = V4()
  var up = V4()
  var keyWay = V4()
  var tint = V4()
  var heart = V4()
  var nape = V4()
  var gaze = V4()
  var gazeWay = V4()
  var ground = V4()
  var tone = V4()
  var sky = Air.soft

  typealias Nine = (V4, V4, V4, V4, V4, V4, V4, V4, V4)

  static let keyAt = V3(3.2, 6.2, 5)

  /// What a picture is asked for.
  struct Look {
    var from: V3
    var at: V3
    var angle: Float
    var aspect: Float = 1
    var day = false
    var floor: Float = 1
    /// How far the lights of the room are up: the opening begins in the dark.
    var dark: Float = 1
    /// A flash of the camera in his scene.
    var flash: Float = 0
    /// How much of a shake the camera takes.
    var shakes: Float = 1
  }

  init(_ look: Look, _ life: Life, _ lights: RexBody.Lights, shadow: Bool = true) {
    let k = life.shake * look.shakes * 0.07
    let t = life.age
    let eyeAt = look.from + V3(sin(t * 71) * k, cos(t * 83) * k, 0)
    let at = look.at + V3(0, sin(t * 97) * k * 0.6, 0)
    let view = Matrix.look(from: eyeAt, at: at, up: V3(sin(t * 61) * k * 0.4, 1, 0))
    // a narrow picture is as wide as it is high elsewhere
    var angle = look.angle * .pi / 180
    if look.aspect < 1 { angle = min(80 * .pi / 180, 2 * atan(tan(angle / 2) / look.aspect)) }
    var lens = Matrix.lens(angle: angle, aspect: look.aspect, near: 0.1, far: 60)
    // turned over: he looks to the right, as in the drawing
    lens.x.x = -lens.x.x
    sight = lens * view
    eye = V4(eyeAt, look.day ? 1 : 0)
    up = V4(view.x.y, view.y.y, view.z.y, 0)

    let p = life.pose
    // (in the air he throws no shadow close to him)
    right = V4(view.x.x, view.y.x, view.z.x, look.floor * clamp(1 - min(p.fyL, p.fyR) * 1.4))
    key =
      Matrix.flat(left: -3.6, right: 3.6, bottom: -2.6, top: 4.2, near: 1, far: 16)
      * Matrix.look(from: Air.keyAt, at: V3(), up: V3(0, 1, 0))
    keyWay = V4(unit(Air.keyAt), look.dark * 1.9 + look.flash)
    tint = V4(
      lights.tint,
      (look.day ? 0.4 : 0.55) * (0.35 + 0.65 * min(1, p.core)) * min(1, look.dark * 1.3))
    (heart, nape, gaze) = (lights.heart, lights.nape, lights.gaze)
    gazeWay = V4(lights.gazeWay, 0.8 * min(1, look.dark * 1.3))
    ground = V4(look.floor, life.walked, life.goes ? 1 : 0, p.core * (look.day ? 0.3 : 1))
    tone = V4(
      look.day ? 1 : 1.12, (look.day ? 0.95 : 1.0) * look.dark, look.day ? 0.3 : 0.55,
      shadow ? 1 : 0)
  }

  /// The soft boxes of the room, as the light that comes from around each side. Counted once.
  static let soft: Nine = {
    struct Box {
      let w: Float
      let h: Float
      let at: V3
      let colour: V3
    }
    let boxes = [
      Box(w: 6, h: 2.2, at: V3(3, 6, 3), colour: V3(11, 11, 11)),
      Box(w: 1.2, h: 5, at: V3(6.5, 2.5, 1), colour: V3(7, 7, 7)),
      Box(w: 1.6, h: 5, at: V3(-6, 2, 3.5), colour: linear(0xDFE6FF) * 5),
      Box(w: 2.4, h: 6, at: V3(-6, 1, -3), colour: linear(0x8FE8CF) * 1.8),
      Box(w: 5, h: 1.6, at: V3(2, 2, -7), colour: linear(0xC0B2F4) * 2.4),
      Box(w: 12, h: 12, at: V3(0, -5, 0), colour: linear(0x27305A) * 0.9),
    ]
    func basis(_ n: V3) -> [Float] {
      [
        0.282095, 0.488603 * n.y, 0.488603 * n.z, 0.488603 * n.x, 1.092548 * n.x * n.y,
        1.092548 * n.y * n.z, 0.315392 * (3 * n.z * n.z - 1), 1.092548 * n.x * n.z,
        0.546274 * (n.x * n.x - n.y * n.y),
      ]
    }
    var sums = [V3](repeating: V3(), count: 9)
    for box in boxes {
      let n = unit(box.at)
      let x = abs(n.y) > 0.99 ? V3(1, 0, 0) : unit(cross(V3(0, 1, 0), n))
      let y = cross(n, x)
      let steps = 24
      for i in 0..<steps {
        for j in 0..<steps {
          let a = ((Float(i) + 0.5) / Float(steps) - 0.5) * box.w
          let b = ((Float(j) + 0.5) / Float(steps) - 0.5) * box.h
          let p = box.at + x * a + y * b
          let far = length(p)
          let part = box.w * box.h / Float(steps * steps) * dot(p, n) / (far * far * far)
          for (k, v) in basis(p / far).enumerated() { sums[k] += box.colour * (part * v) }
        }
      }
    }
    // (from the light that comes in to what a matte surface gives back of it)
    let give: [Float] = [1, 2 / 3, 2 / 3, 2 / 3, 1 / 4, 1 / 4, 1 / 4, 1 / 4, 1 / 4]
    let scale: [Float] = [
      0.282095, 0.488603, 0.488603, 0.488603, 1.092548, 1.092548, 0.315392, 1.092548, 0.546274,
    ]
    func c(_ i: Int) -> V4 { V4(sums[i] * (give[i] * scale[i]), 0) }
    var all = (c(0), c(1), c(2), c(3), c(4), c(5), c(6), c(7), c(8))
    all.0 += V4(linear(0x10162E), 0)
    return all
  }()
}

/// Dust, steam, sparks and rings, as in `Rex.metal`.
nonisolated struct Speck {
  var place = V4()
  var colour = V4()
  var look = V4()
  static let most = Life.most + 8

  /// Writes what flies now, and says how many there are.
  static func write(_ life: Life, _ body: RexBody, to all: UnsafeMutablePointer<Speck>) -> Int {
    var n = 0
    let t = life.pose.tint
    // (as a screen is given it)
    let tint = V3(sqrtf(t.x), sqrtf(t.y), sqrtf(t.z))
    for r in life.rings where r.isThere {
      let q = r.t / 0.9
      let size = 0.3 + (1 - cube(1 - q)) * 1.5 * r.hard.squareRoot()
      all[n] = Speck(
        place: V4(r.x, 0.012, r.z, size), colour: V4(tint, square(1 - q) * 0.75),
        look: V4(1, 0.065, 0, 0))
      n += 1
    }
    for b in life.bits where b.isThere && b.wait <= 0 {
      let q = b.t / b.long
      let colour =
        switch b.kind {
        case .spark: V4(1, 0.86, 0.55, b.alpha * (1 - q * q))
        case .steam: V4(0.86, 0.92, 1, b.alpha * (1 - q))
        case .dust: V4(0.62, 0.68, 0.86, b.alpha * (1 - q))
        }
      all[n] = Speck(place: V4(b.at, (b.size + b.grows * b.t) / 2), colour: colour)
      n += 1
    }
    if life.glass > 0 {
      let hand = body.hand(.right)
      for (i, part) in [Float(0.5), 1].enumerated() {
        let size = 0.1 + (1 - life.glass) * 1.1 * part
        all[n + i] = Speck(
          place: V4(hand, size), colour: V4(1, 0.91, 0.7, life.glass * 0.8),
          look: V4(2, 0.03 / size * life.glass, 0, 0))
      }
      n += 2
    }
    return n
  }
}
