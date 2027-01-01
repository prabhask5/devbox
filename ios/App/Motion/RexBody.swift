import Foundation

// DevRex himself: today's drawing of the web app, in the round. He faces +z. One unit of the drawing is `one` here, and
// every number is measured on it. The picture is turned over left to right when it is shown, so that he looks to the
// right as he does there.

nonisolated final class RexBody: Tree {
  static let one: Float = 0.0125
  /// He stands a step back: what he uses has room before his big head.
  static let back: Float = -0.55
  static let links = 10
  static let link: Float = 0.172
  static func thick(_ i: Int) -> Float { 0.262 * (1 - Float(i) / (Float(links) + 0.9)) + 0.012 }

  private static let reach: Float = 0.92
  private static let hipsUp: Float = 0.86
  private static let skull: Float = 0.32

  let hips = Bone()
  let chest = Bone(V3(0, 0.09, 0))
  let head = Bone(V3(0, 1.08, 0.36))
  let hub: Bone
  private let jaw = Bone(V3(0, 0.02, 0.03))
  private var shells: [Bone] = []
  private let core = Paint(0xFFFFFF, kind: .gem, casts: false)
  private let coreShine = Paint.halo()
  private var blades: [Bone] = []
  private var fins: [(node: Bone, paint: Paint, shine: Paint)] = []
  private var eyes: [(node: Bone, paint: Paint, halo: Bone, shine: Paint)] = []
  private let beam: Bone
  private let beamLight = Paint(0x4CF2C8, kind: .beam, alpha: 0)
  private var legs: [(side: Float, leg: Bone, foot: Bone)] = []
  private var arms: [(side: Float, sleeve: Bone, rod: Bone, hand: Bone, claws: [Bone])] = []
  private var tail: [Bone] = []
  private var rods: [(a: Bone, pa: V3, b: Bone, pb: V3, sleeve: Bone, rod: Bone, length: Float)] =
    []
  private let dome: Skin

  /// What shines out of him, for the picture's program.
  struct Lights {
    var tint = mint
    var heart = V4()
    var nape = V4()
    var gaze = V4()
    var gazeWay = V3(0, 0, 1)
  }
  private(set) var lights = Lights()

  init() {
    // what he is made of
    let armour = Paint(0xEEF2FB, 0.22, 0.32)
    let second = Paint(0xC9D3E4, 0.24, 0.35)
    let slate = Paint(0x8A99B3, 0.45, 0.12)
    let seam = Paint(0x7C8CA8, 0.5, 0.1)
    let bone = Paint(0xEEF2F9, 0.35, 0)
    let ink = Paint(0x0C1022, 0.4, 0.2)
    let glass = Paint(0x0A0F20, 0.07, 0.55, casts: false)
    let u = RexBody.one

    func put(_ n: Bone, _ paint: Paint, _ shapes: Shape3...) {
      n.add(Bone(shapes.reduce(Shape3(), +), paint))
    }
    func egg(_ rings: [(Float, Float, Float)], _ low: Float) -> Skin {
      Skin(
        rings: rings.map { y, x, p in
          [(296 - y) * u - low, (x - 181) / 0.743 * u, p * u * 0.93, p * u * 1.05, p * u * 1.05]
        }, power: 2.05)
    }

    // the bowl he sits in, and the egg above it
    let bowl = egg(
      [
        (289.5, 181, 6), (287, 181, 34), (281, 180.5, 51), (270, 180, 61), (256, 181, 67),
        (236, 181, 70), (217, 181, 69.5),
      ], RexBody.hipsUp)
    let trunk = egg(
      [
        (240, 181, 64), (222, 181, 67), (214, 181, 67.5), (200, 181, 66.5), (180, 183, 60),
        (156, 184, 53), (140, 184, 46), (124, 184, 38), (114, 184, 30), (110, 184, 8),
      ], RexBody.hipsUp + 0.09)
    // (Two nodes of their own: a squash is theirs, and not that of what hangs on them.)
    let hipShell = Bone()
    let chestShell = Bone()
    put(hipShell, armour, bowl.solid(44, 16))
    put(chestShell, armour, trunk.solid(44, 20))
    var hipSeams = bowl.plate(0, tau, 0.085, 0.125, 0.006, across: 40, up: 3, cut: 0)
    var chestSeams = Shape3()
    var chestSecond = Shape3()
    for y: Float in [1.0, 0.8] {
      chestSecond =
        chestSecond + trunk.plate(0, tau, y - 0.09, y - 0.05, 0.012, across: 40, up: 3, cut: 0)
    }
    var hipSecond = bowl.plate(-0.47, 0.47, -0.62, 0.1, 0.035, across: 14, up: 9, cut: 0.2)
    chestSecond =
      chestSecond + trunk.plate(-0.47, 0.47, 0.06, 0.4, 0.035, across: 14, up: 6, cut: 0.2)
    var hipSlate = Shape3()
    var chestSlate = Shape3.rod(0.3, 0.34, 0.5, 26).placed(V3(0, 1.0, 0.1), V3(0.35, 0, 0))
    for s: Float in [1, -1] {
      chestSeams =
        chestSeams
        + trunk.plate(
          s * 1.45 - 0.008, s * 1.45 + 0.008, 0.06, 0.7, 0.004, across: 3, up: 14, cut: 0)
      hipSeams =
        hipSeams
        + bowl.plate(
          s * 1.72 - 0.008, s * 1.72 + 0.008, -0.55, 0.08, 0.004, across: 3, up: 14, cut: 0)
      let dot = Shape3.ball(0.03, 0.03, 0.015, 10)
      chestSlate = chestSlate + dot.placed(trunk.off(s * 0.36, 0.33, 0.036), V3(0, s * 0.36, 0))
      hipSlate = hipSlate + dot.placed(bowl.off(s * 0.36, -0.5, 0.036), V3(0, s * 0.36, 0))
      // the vents at his sides
      let (a, b): (Float, Float) = s > 0 ? (0.72, 1.14) : (-1.14, -0.72)
      for i in 0..<3 {
        let y = -0.22 + Float(i) * 0.105
        hipSlate = hipSlate + bowl.plate(a, b, y, y + 0.065, 0.03, across: 6, up: 3, cut: 0.3)
      }
      hipSecond =
        hipSecond + bowl.plate(a - 0.06, b + 0.06, -0.26, 0.095, 0.016, across: 8, up: 6, cut: 0.14)
    }
    put(hipShell, seam, hipSeams)
    put(hipShell, second, hipSecond)
    put(hipShell, slate, hipSlate)
    put(chestShell, seam, chestSeams)
    put(chestShell, second, chestSecond)
    put(chestShell, slate, chestSlate)
    hips.add(hipShell)
    chest.add(chestShell)
    shells = [hipShell, chestShell]

    // the reactor
    let place = bowl.off(0, -0.13, 0.03)
    hub = Bone(V3(0, place.y, place.z), V3(0.03, 0, 0))
    put(hub, slate, Shape3.ring(0.225, 0.034, 36, 10).placed(V3(0, 0, 0.015)))
    put(hub, ink, Shape3.rod(0.225, 0.225, 0.05, 36).placed(V3(), V3(.pi / 2, 0, 0)))
    hub.add(Bone(.lamp(0.15), core, V3(0, 0, 0.06)))
    for i in 0..<6 {
      let blade = Bone(.rod(0, 0.056, 0.09, 3), second, V3(0, 0.152, 0.04), V3(0, 0, .pi))
      blades.append(hub.add(Bone(V3(), V3(0, 0, Float(i) / 6 * tau), [blade])))
    }
    hub.add(Bone(.pane(1.45, 1.45), coreShine, V3(0, 0, 0.14)))

    // the head: a high round dome, the visor round it, and a snout that goes on in front
    let heights: [Float] = [
      -0.05, 0.02, 0.12, 0.28, 0.45, 0.62, 0.78, 0.92, 1.04, 1.13, 1.19, 1.225, 1.235,
    ]
    dome = Skin(
      rings: heights.map { y in
        let q = y > 0.42 ? (y - 0.42) / 0.82 : (0.42 - y) / 0.9
        let r = 0.9 * pow(max(0, 1 - pow(min(1, q), 2.25)), 1 / 2.25)
        return [y, RexBody.skull - 0.05 * max(0, y - 0.5), r * 0.98, r * 0.98, r * 1.02]
      }, power: 2.05)
    let skin = dome
    let snout = Skin(
      rings: [
        [0.0, 0.84, 0.42, 0.52, 0.57], [0.03, 0.86, 0.49, 0.61, 0.64],
        [0.12, 0.86, 0.53, 0.68, 0.7],
        [0.24, 0.85, 0.53, 0.71, 0.7], [0.33, 0.82, 0.48, 0.69, 0.68],
        [0.39, 0.77, 0.4, 0.6, 0.62], [0.44, 0.69, 0.28, 0.45, 0.54],
        [0.475, 0.6, 0.12, 0.22, 0.44], [0.48, 0.58, 0.03, 0.04, 0.3],
      ], power: 2.3)
    put(head, armour, skin.solid(56, 30) + snout.solid(44, 20))
    var headSecond = skin.plate(
      -0.8, 0.8, 0.8, 1.03, 0.03, across: 20, up: 6, cut: 0.2,
      low: { 0.79 - 0.02 * abs($0 * 2 - 1) }, high: { 1.03 - 0.06 * abs($0 * 2 - 1) })
    var headSeam = skin.plate(1.5, tau - 1.5, 0.2, 0.225, 0.004, across: 40, up: 3, cut: 0)
    var headSlate = Shape3()
    var headInk = Shape3()
    for s: Float in [1, -1] {
      headSeam =
        headSeam
        + skin.plate(
          s * 1.62 - 0.012, s * 1.62 + 0.012, 0.24, 1.0, 0.004, across: 3, up: 16, cut: 0)
      headSlate =
        headSlate + Shape3.ball(0.03, 0.03, 0.02, 10).placed(skin.off(s * 0.66, 0.9, 0.032))
      for y: Float in [0.3, 0.225] {
        headInk =
          headInk
          + Shape3.ball(0.05, 0.02, 0.02, 12).placed(
            snout.off(s * 0.5, y + 0.06, -0.01), V3(0, s * 0.5, 0))
      }
      headSecond =
        headSecond + Shape3.disc(0.115, 0.08).placed(V3(s * 0.8, 0, RexBody.skull + 0.12))
      headSlate =
        headSlate + Shape3.disc(0.045, 0.11).placed(V3(s * 0.805, 0, RexBody.skull + 0.12))
    }
    // the visor, and its frame
    var panes: [[V3]] = []
    var frame: [[V3]] = []
    for j in 0...12 {
      let v = Float(j) / 6 - 1
      var a: [V3] = []
      var b: [V3] = []
      for i in 0...52 {
        let th = lerp(-RexBody.visorWide, RexBody.visorWide, Float(i) / 52)
        let h = RexBody.visorHigh(th)
        let bulge = 0.016 * (1 - v * v) * (1 - pow(abs(th / RexBody.visorWide), 6))
        a.append(skin.off(th, RexBody.visorUp(th) + h * v, 0.012 + bulge))
        b.append(skin.off(th, RexBody.visorUp(th) + (h + 0.026) * v, 0.01))
      }
      panes.append(a)
      frame.append(b)
    }
    put(head, glass, .grid(panes, 60))
    put(head, slate, headSlate + .grid(frame, 60))
    put(head, second, headSecond)
    put(head, seam, headSeam)
    put(head, ink, headInk)
    // the row of teeth: small, even, white, over the lip
    var teeth = Shape3()
    for t: Float in [-1.05, -0.64, -0.22, 0.22, 0.64, 1.05] {
      let q = snout.at(t, 0.05)
      teeth =
        teeth
        + Shape3.spike(0.052, 0.105).placed(
          V3(q.x * 0.985, 0.055, 0.86 + (q.z - 0.86) * 0.985), V3(0, t, 0))
    }
    put(head, bone, teeth)

    // the cone of light out of the visor
    beam = Bone(
      .grid(
        (0...8).map { j in
          let z = Float(j) / 8
          return (0...28).map {
            let a = Float($0) / 28 * tau
            return V3(cos(a), sin(a), 0) * lerp(0.12, 1, z) + V3(0, 0, z)
          }
        }, 60), beamLight, V3(0, 0.54, RexBody.skull + 0.9))
    head.add(beam)

    // the jaw
    let chin = Skin(
      rings: [
        [-0.32, 0.78, 0.1, 0.1, 0.3], [-0.3, 0.76, 0.34, 0.34, 0.5],
        [-0.22, 0.74, 0.47, 0.52, 0.62], [-0.1, 0.72, 0.52, 0.63, 0.68],
        [-0.01, 0.72, 0.51, 0.645, 0.68], [0.03, 0.72, 0.47, 0.6, 0.62],
      ], power: 2.15)
    put(jaw, second, chin.solid(40, 12))
    put(jaw, seam, chin.plate(-1.5, 1.5, -0.1, -0.075, 0.006, across: 24, up: 3, cut: 0))
    var low = Shape3()
    for t: Float in [-0.8, -0.38, 0.38, 0.8] {
      let q = chin.at(t, 0.02)
      low =
        low
        + Shape3.spike(0.05, 0.11).placed(
          V3(q.x * 0.84, 0.03, 0.72 + (q.z - 0.72) * 0.84), V3(.pi, -t, 0))
    }
    put(jaw, bone, low)
    let throat = Paint(0x161E30, kind: .bare)
    throat.isFull = true
    jaw.add(Bone(.ball(0.46, 0.03, 0.5), throat, V3(0, 0.05, 0.74)))
    head.add(jaw)

    let root = Bone(V3(0, 0, RexBody.back))
    root.add(hips)
    hips.add(chest)
    hips.add(hub)
    chest.add(head)

    // two thick stumps, and big feet with three toes
    let shoe = Skin(
      rings: [
        [0, 0.06, 0.28, 0.4, 0.3], [0.06, 0.06, 0.3, 0.42, 0.32], [0.17, 0.03, 0.27, 0.33, 0.29],
        [0.27, -0.01, 0.2, 0.22, 0.22], [0.31, -0.02, 0.1, 0.1, 0.1],
      ], power: 2.5)
    for s: Float in [1, -1] {
      let (leg, foot) = (root.add(Bone()), root.add(Bone()))
      put(leg, slate, .rod(0.24, 0.26, 1, 24))
      put(foot, slate, shoe.solid(30, 10))
      put(foot, seam, shoe.plate(0, tau, 0, 0.035, 0.01, across: 26, up: 3, cut: 0))
      var toes = Shape3()
      for k: Float in [-1, 0, 1] {
        toes =
          toes
          + Shape3.spike(0.088, 0.25, 0.8).placed(
            V3(k * 0.168, 0.105, 0.385 - abs(k) * 0.05), V3(-1.28, k * -0.12, 0))
      }
      put(foot, bone, toes)
      legs.append((s, leg, foot))
    }
    // a round shoulder, a short sleeve, a rod in it that comes out as far as it has to, a mitten
    for s: Float in [1, -1] {
      let (sleeve, rod, hand) = (root.add(Bone()), root.add(Bone()), root.add(Bone()))
      put(sleeve, armour, Shape3.ball(0.17, 0.27, 0.19, 24).placed(V3(0, -0.13, 0)))
      put(
        sleeve, slate, Shape3.disc(0.085, 0.06).placed(V3(s * 0.15, -0.03, 0)),
        Shape3.rod(0.09, 0.09, 0.05, 20).placed(V3(0, -0.38, 0)))
      put(sleeve, bone, Shape3.disc(0.028, 0.075).placed(V3(s * 0.15, -0.03, 0)))
      put(rod, second, .rod(0.085, 0.1, 1, 18))
      put(hand, second, Shape3.ball(0.125, 0.12, 0.125, 20).placed(V3(0, -0.05, 0)))
      let claws = [-1, 0, 1].map { (k: Float) in
        hand.add(
          Bone(V3(k * 0.072, -0.13, 0.02), V3(), [Bone(.spike(0.046, 0.15), bone, V3(0, 0.03, 0))]))
      }
      arms.append((s, sleeve, rod, hand, claws))
    }
    // the tail: one smooth horn in ten links, three bands round it
    for i in 0..<RexBody.links {
      let (a, c, l) = (RexBody.thick(i), RexBody.thick(i + 1), RexBody.link)
      let n = root.add(Bone())
      func ring(_ y: Float, _ r: Float) -> [Float] { [y, 0, r, r, r] }
      put(
        n, armour,
        Skin(
          rings: [
            ring(-l - c * 0.55, c * 0.5), ring(-l - 0.01, c * 0.99), ring(-l / 2, (a + c) / 2),
            ring(0.02, a), ring(a * 0.5, a * 0.6),
          ], power: 2
        ).solid(22, 8))
      if [2, 5, 7].contains(i) {
        put(n, seam, Shape3.ring(a * 0.97, 0.016, 26, 6).placed(V3(), V3(.pi / 2, 0, 0)))
      }
      tail.append(n)
    }
    super.init(root: root)

    let lean = -Float.pi / 2 - 0.55
    fin(on: tail[5], 1.05, V3(0, -RexBody.link * 0.3, -RexBody.thick(5) * 0.92), lean)
    fin(on: tail[2], 1.25, V3(0, -RexBody.link * 0.3, -RexBody.thick(2) * 0.92), lean)
    fin(on: chest, 1.85, V3(0, 0.98, -0.36), -1.3)
    fin(on: head, 2.0, V3(0, 0.52, RexBody.skull - 0.86), -1.05)
    fin(on: head, 1.75, V3(0, 1.0, RexBody.skull - 0.58), -0.6)
    for _ in 0..<2 {
      let (paint, shine) = (Paint(0x8DFFE6, kind: .eye), Paint.halo())
      let eye = head.add(Bone(RexBody.eye, paint))
      eyes.append((eye, paint, head.add(Bone(.pane(1, 1), shine)), shine))
      eyes[eyes.count - 1].halo.size = V3(0.85, 0.7, 1)
    }
    for s: Float in [1, -1] {
      rod(chest, V3(s * 0.6, 0.5, 0.42), head, V3(s * 0.52, 0.04, 0.34), seam, bone)
      rod(chest, V3(s * 0.68, 0.5, 0), head, V3(s * 0.66, 0.08, -0.12), seam, bone)
    }
    bake()
  }

  private func fin(on n: Bone, _ k: Float, _ at: V3, _ lean: Float) {
    let (paint, shine) = (Paint(0xFFFFFF, kind: .gem), Paint.halo())
    let high = 37 * RexBody.one * k
    let leaf = Bone(.fin(k), paint)
    n.add(
      Bone(
        at, V3(lean, 0, 0),
        [leaf, Bone(.pane(high * 2.3, high * 2.3), shine, V3(0, high * 0.5, 0))]))
    fins.append((leaf, paint, shine))
  }
  private func rod(_ a: Bone, _ pa: V3, _ b: Bone, _ pb: V3, _ outer: Paint, _ inner: Paint) {
    let (r, l): (Float, Float) = (0.055, 0.3)
    rods.append(
      (
        a, pa, b, pb, root.add(Bone(.rod(r, r, l, 14), outer)),
        root.add(Bone(.rod(r * 0.55, r * 0.55, l * 1.3, 12), inner)), l
      ))
  }

  // the visor
  private static let visorWide: Float = 1.17
  private static func visorUp(_ th: Float) -> Float { 0.548 - 0.03 * min(1, abs(th)) }
  private static func visorHigh(_ th: Float) -> Float {
    0.222 * max(0, 1 - pow(abs(th / visorWide), 4)).squareRoot()
  }
  /// A flat square with round corners, one wide and one high to each side. The picture's program gives it its measures.
  private static let eye: Shape3 = {
    var s = Shape3()
    // (in upright strips, so that it can be bent when it is closed)
    let half: [Float] = [0, 0.2, 0.4, 0.6, 0.75, 0.86, 0.93, 0.97, 0.99, 1]
    let all = half.dropFirst().reversed().map { -$0 } + half
    func at(_ x: Float, _ s: Float) -> V3 { V3(x, s * pow(1 - pow(abs(x), 6.7), 0.15), 0) }
    for (a, b) in zip(all, all.dropFirst()) {
      s.places += [at(a, -1), at(b, -1), at(b, 1), at(a, -1), at(b, 1), at(a, 1)]
    }
    s.normals = [V3](repeating: V3(0, 0, 1), count: s.places.count)
    return s
  }()

  // MARK: - how he stands

  private static let origin = V3(0, 0, RexBody.back)
  private func local(_ p: V3, _ n: Bone) -> V3 { n.world.point(p) - RexBody.origin }

  /// So much and no more, without an edge.
  private func soft(_ x: Float, _ most: Float) -> Float { most * tanh(x / most) }

  private func aim(_ n: Bone, _ from: V3, _ to: V3, _ pole: V3) {
    let y = unit(from - to)
    let x = unit(cross(y, pole))
    n.at = from
    n.turn = Turn(x, y, cross(x, y))
  }

  /// Hips, chest and head. What hangs on them needs them first.
  func spine(_ p: Pose) {
    let d = p.hy + 0.06
    let squash = d < 0 ? 1 + soft(d * 0.34, 0.16) : 1
    hips.at = V3(p.hx * 0.8, RexBody.hipsUp + (d < 0 ? soft(d * 0.36, 0.2) : d), p.hz)
    hips.face(
      x: soft((p.hp - 0.14) * 0.95 + (p.bp - 0.04) * 0.7, 0.34), y: p.hyaw + p.byaw * 0.5,
      z: p.hr * 1.15)
    chest.face(x: soft((p.cp - 0.1) * 1.05, 0.32), y: p.cyaw * 0.7, z: p.cr)
    let wide = 1 / squash.squareRoot()
    for s in shells { s.size = V3(wide, squash, wide) }
    head.at.y = 1.08 - (1 - squash) * 0.9
    // He looks at whoever is there, a little from above. However far his back leans, his chin never goes up so far that
    // one looks down his throat.
    var nod = soft((p.p + 0.22) * 0.9 + (p.np - 0.12) * 0.55, 0.5) + 0.08
    let lean =
      soft((p.hp - 0.14) * 0.95 + (p.bp - 0.04) * 0.7, 0.34) + soft((p.cp - 0.1) * 1.05, 0.32)
    let up = 0.08 - lean - nod
    if up > 0 { nod += up - soft(up, 0.1) }
    head.face(
      x: nod, y: soft(p.yaw + p.nyaw * 0.6, 0.85),
      z: p.r + p.nr * 0.5)
    // (at rest it is shut: only what is more than that opens it)
    jaw.face(x: max(0, p.jaw - 0.05) * 1.15, y: 0)
    root.settle()
  }

  /// All of him. `tail`: its eleven joints. `seen`: from which side he is looked at, as an angle round him.
  func pose(_ p: Pose, tail joints: [V3], seen: Float) {
    spine(p)
    limb(legs[0], p.foot(.left))
    limb(legs[1], p.foot(.right))
    arm(
      arms[0], V3(p.axL, p.ayL, p.azL), p.awL, V3(p.wxL, p.wyL, p.wzL), p.ahL, p.atL, p.agL)
    arm(
      arms[1], V3(p.axR, p.ayR, p.azR), p.awR, V3(p.wxR, p.wyR, p.wzR), p.ahR, p.atR, p.agR)
    let up = V3(0, 1, 0)
    for (i, n) in tail.enumerated() {
      let (a, b) = (joints[i] - RexBody.origin, joints[i + 1] - RexBody.origin)
      let d = unit(a - b)
      aim(n, a, b, -unit(up - d * dot(up, d)))
    }
    for (i, b) in blades.enumerated() {
      b.turn = Turn(Float(i) / 6 * tau + p.turn, about: V3(0, 0, 1))
    }
    for r in rods {
      let (a, b) = (local(r.pa, r.a), local(r.pb, r.b))
      let d = unit(b - a)
      let turn = Turn(from: up, to: d)
      (r.sleeve.turn, r.rod.turn) = (turn, turn)
      r.sleeve.at = a + d * (r.length / 2)
      r.rod.at = b - d * (r.length / 2)
    }
    light(p, seen)
    root.settle()
  }

  private func limb(_ l: (side: Float, leg: Bone, foot: Bone), _ f: FootAt) {
    let at = V3(
      l.side * 0.4 + (f.x - l.side * 0.46) * 0.7, f.y > 0.8 ? f.y : f.y * 0.62, f.z * 0.72)
    l.foot.at = at
    l.foot.face(x: f.p * 0.8, y: f.r)
    let ankle = l.foot.turn * V3(0, 0.2, -0.04) + at
    var hip = local(V3(l.side * 0.36, -0.42, 0.02), hips)
    hip.y = max(hip.y, ankle.y + 0.06)
    aim(l.leg, hip, ankle, V3(0, 0, 1))
    l.leg.at = (hip + ankle) / 2
    l.leg.size = V3(1, length(hip - ankle) + 0.12, 1)
  }

  private func arm(
    _ a: (side: Float, sleeve: Bone, rod: Bone, hand: Bone, claws: [Bone]), _ near: V3,
    _ out: Float,
    _ world: V3, _ bend: Float, _ turn: Float, _ grip: Float
  ) {
    let shoulder = local(V3(a.side * 0.64, 0.42, 0.46), chest)
    var hand = local(
      V3(
        a.side * (0.7 + (near.x - 0.6) * 0.95), 0.2 + (near.y + 0.13) * 0.75,
        0.82 + (near.z - 0.5) * 0.75), chest)
    if out > 0 { hand = mix(hand, world - RexBody.origin, clamp(out)) }
    let far = length(shoulder - hand)
    if far > RexBody.reach { hand = shoulder + (hand - shoulder) * (RexBody.reach / far) }
    let l = length(shoulder - hand)
    let pole = V3(0, 0.4, 1)
    aim(a.sleeve, shoulder, hand, pole)
    a.rod.turn = a.sleeve.turn
    a.rod.at = (shoulder + hand) / 2
    a.rod.size = V3(1, max(0.05, l - 0.06), 1)
    a.sleeve.size = V3(repeating: min(1, 0.55 + l * 1.1))
    a.hand.at = hand
    a.hand.turn =
      a.sleeve.turn * Turn(bend - 0.15, about: V3(1, 0, 0))
      * Turn(a.side * turn, about: V3(0, 1, 0))
    for (n, claw) in a.claws.enumerated() {
      claw.turn = Turn(x: lerp(-0.5, 0.9, grip), y: 0, z: Float(n - 1) * lerp(0.5, 0.1, grip))
    }
  }

  private func light(_ p: Pose, _ seen: Float) {
    let tint = p.tint
    // (how far the light has left his own mint)
    let own = clamp(1 - (abs(tint.x - mint.x) + abs(tint.z - mint.z)) * 2.2)
    for (i, f) in fins.enumerated() {
      let (o, l) = (Pose.fin(p.o, i), clamp(Pose.fin(p.l, i), 0, 2.2))
      f.node.size = V3(1, lerp(0.35, 1, o), lerp(0.75, 1, o))
      (f.paint.glow, f.paint.power, f.paint.rough, f.paint.metal) = (tint, 1, clamp(l * 2.4), own)
      f.paint.alpha = 0.82 + 0.18 * min(1, l) + max(0, l - 1) * 0.25
      f.shine.colour = tint
      f.shine.alpha = clamp(l) * 0.3 + max(0, l - 1) * 0.3
    }
    let e = p.core
    (core.glow, core.power, core.rough, core.metal) = (tint, 1, clamp(e * 1.1), own)
    core.alpha = 1 + max(0, e - 1) * 0.4
    coreShine.colour = tint
    // (what shines to the front is not seen from behind)
    let turned = seen - atan2(hips.world.z.x, hips.world.z.z)
    coreShine.alpha = clamp(e * 0.6) * smooth(cos(turned) * 1.5)
    for b in blades { b.kids[0].size = V3(lerp(1.25, 0.8, p.iris), lerp(1.3, 0.85, p.iris), 0.25) }

    lights.tint = tint
    lights.heart = V4(hub.world.point(V3(0, 0, 0.42)), e * 1.1)
    let nape = (p.l[6] + p.l[7] + p.l[8] + p.l[9]) / 4
    lights.nape = V4(head.world.point(V3(0, 0.75, RexBody.skull - 1.25)), clamp(nape, 0, 1.6) * 0.8)

    // his eyes find whoever looks
    var side = seen - atan2(head.world.z.x, head.world.z.z)
    side = atan2(sin(side), cos(side))
    let seek = abs(side) > 2 ? 0 : clamp(side * 0.55, -0.45, 0.45)
    // (and both stay on the side of the glass that is seen, wherever he looks)
    let middle = clamp(clamp(seek + p.lx * 0.15, side - 0.4, side + 0.4), -0.47, 0.47)
    let wide = p.ew * 0.3
    let tilted = (p.es - 0.07) * 1.3 * wide
    let bend = p.ec * 0.045
    // They lie in the glass, and dark glass is left all round them: no state makes them larger than that.
    let edge = min(abs(middle) + 0.35 + wide * 1.1, RexBody.visorWide)
    let room = max(0.008, RexBody.visorHigh(edge) - 0.055 - abs(tilted) - bend)
    let high = min(p.eh * 0.92, room)
    let up = clamp(0.03 + p.ly * 0.035, high - room, room - high)
    for (k, eye) in eyes.enumerated() {
      let s: Float = k == 0 ? 1 : -1
      let th = s * 0.35 + middle
      // (what is round the corner of the glass is not seen, and does not stand out over it)
      let far = abs(atan2(sin(side - th), cos(side - th))) + wide
      let on = clamp(k == 0 ? p.eL : p.eR) * (1 - smooth((far - 1) / 0.12))
      let y = RexBody.visorUp(th) + up
      let c = dome.off(th, y, 0.04)
      let front = V3(sin(th), 0, cos(th))
      eye.node.at = c
      eye.node.turn = Turn(th, about: V3(0, 1, 0))
      eye.paint.glow = V3(wide, high, tilted * s)
      eye.paint.power = bend
      // (the web's eyes are a little lighter than its light)
      eye.paint.colour = mix(mix(tint, V3(1, 1, 1), 0.3), linear(0x8DFFE6), own)
      eye.paint.alpha = on > 0.02 ? on : 0
      eye.halo.at = c + front * 0.06
      eye.shine.colour = tint
      eye.shine.alpha = on * 0.42 * smooth(cos(side - th) * 1.4)
    }
    beamLight.alpha = p.beam > 0.01 ? p.beam * 0.7 : 0
    beamLight.colour = tint
    beam.size = V3(p.bw, p.bw * 0.7, p.bl)
    beam.turn = Turn(x: -p.ly * 0.35, y: p.lx * 0.4, z: 0)
    let eyesAt = head.world.point(V3(0, 0.54, RexBody.skull + 0.9))
    lights.gaze = V4(eyesAt, (p.eL + p.eR) * 0.4 + p.beam * 10)
    lights.gazeWay = unit(head.world.point(V3(p.lx * 0.9, 0.5 + p.ly, 4)) - eyesAt)
  }

  var tailRoot: V3 { hips.world.point(V3(0, -0.2, -0.66)) }
  /// Where a hand is, in the world.
  func hand(_ side: Side) -> V3 { arms[side.rawValue].hand.world.point(V3(0, -0.1, 0)) }
}
