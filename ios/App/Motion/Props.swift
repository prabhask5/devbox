import Foundation

// The things he uses where a page is empty, waits or has failed. They share his light, his floor and his weight. The
// numbers are the board's.

/// Where his hands are, as the thing sees it.
nonisolated struct Hands {
  var left = V3()
  var right = V3()
}

nonisolated final class Prop: Tree {
  typealias Move = (_ t: Float, _ life: Life, _ hands: Hands, _ body: RexBody) -> Void
  private let move: Move
  private let near: (size: Float, z: Float, y: Float)
  /// The flash of the camera.
  var flash: Float { spark.value }
  private let spark: Spark
  fileprivate final class Spark { var value: Float = 0 }

  fileprivate init(_ thing: Thing, _ nodes: [Bone], spark: Spark = Spark(), move: @escaping Move) {
    (self.move, self.spark, near) = (move, spark, thing.near)
    let place = Bone(V3(0, near.y, near.z), V3(), nodes)
    place.size = V3(repeating: near.size)
    super.init(root: place)
    bake()
  }

  /// As it stands at his time, once his hands are where they are.
  func stand(_ life: Life, _ body: RexBody) {
    let away = V3(0, near.y, near.z)
    let hands = Hands(
      left: (body.hand(.left) - away) / near.size, right: (body.hand(.right) - away) / near.size)
    move(life.t, life, hands, body)
    root.settle()
  }

  static func make(_ thing: Thing) -> Prop {
    switch thing {
    case .console: console()
    case .bays: bays()
    case .nut: nut()
    case .lamps: lamps()
    case .pads: pads()
    case .prompt: prompt()
    case .clock: clock()
    case .drawer: drawer()
    case .search: search()
    case .press: press()
    case .belt: belt()
    case .plug: plug()
    case .signal: signal()
    case .moon: moon()
    case .key: key()
    case .ticket: ticket()
    case .devices: devices()
    case .camera: camera()
    case .sweep: sweep()
    case .handshake: handshake()
    case .slab: slab()
    case .racks: racks()
    }
  }
}

/// What the things are made of.
nonisolated private enum Made {
  static var dark: Paint { Paint(0x525D86, 0.55, 0.2) }
  static var light: Paint { Paint(0x7F8BB2, 0.5, 0.2) }
  static var ink: Paint { Paint(0x0C1022, 0.4, 0.2) }
  static var paper: Paint { Paint(0xF3F1EA, 0.85, 0) }
  static var steel: Paint { Paint(0x8694B4, 0.28, 0.85) }
  static var chrome: Paint { Paint(0xE8EEFB, 0.14, 0.95) }
  static var glass: Paint { Paint(0x0A0F20, 0.07, 0.55) }
  static var mint: Paint { Paint(0x8FE8CF, 0.4, 0.1) }
  static var peach: Paint { Paint(0xF4C4A3, 0.5, 0.05) }
  static var blue: Paint { Paint(0xB1C3F8, 0.5, 0.05) }
  static var lilac: Paint { Paint(0xC0B2F4, 0.5, 0.05) }
  static var amber: Paint { Paint(0xF3D596, 0.5, 0.05) }
  static var rose: Paint { Paint(0xF2B0A9, 0.5, 0.05) }
}
nonisolated private let quarter = Float.pi / 2
nonisolated private func block(
  _ w: Float, _ h: Float, _ d: Float, _ edge: Float, _ paint: Paint, _ at: V3 = V3(), _ r: V3 = V3()
) -> Bone { Bone(.block(w, h, d, edge), paint, at, r) }
nonisolated private func rod(
  _ top: Float, _ bottom: Float, _ h: Float, _ paint: Paint, _ at: V3 = V3(), _ r: V3 = V3(),
  _ around: Int = 24
) -> Bone { Bone(.rod(top, bottom, h, around), paint, at, r) }
nonisolated private func ball(_ r: Float, _ paint: Paint, _ at: V3 = V3(), _ n: Int = 16) -> Bone {
  Bone(.ball(r, r, r, n), paint, at)
}
/// Now on, now off.
nonisolated private func flickers(_ t: Float, _ speed: Float) -> Bool {
  Int(floor(t * speed)) % 2 != 0
}

nonisolated extension Prop {
  private static func console() -> Prop {
    let pane = Bone(.pane(0.95, 0.42), .line(0x0F3A3A, 0.55))
    let desk = Bone(V3(0, 1.78, 1.1), V3(-1.12, 0, 0), [pane])
    var keys: [(node: Bone, paint: Paint)] = []
    for j in 0..<3 {
      for i in 0..<9 {
        let paint = Paint.line(0x4CF2C8, 0.35)
        keys.append(
          (
            desk.add(
              Bone(
                .pane(0.085, 0.09), paint, V3(-0.4 + Float(i) * 0.1, 0.13 - Float(j) * 0.13, 0.004))
            ),
            paint
          ))
      }
    }
    return Prop(.console, [desk]) { _, _, hands, _ in
      for key in keys {
        let at = desk.turn * key.node.at + desk.at
        let d = min(length(at - hands.left), length(at - hands.right))
        key.paint.alpha = 0.34 + 0.66 * max(0, 1 - d / 0.24)
      }
    }
  }

  private static func bays() -> Prop {
    let (dark, light, ink) = (Made.dark, Made.light, Made.ink)
    var lamps: [(Paint, Paint)] = []
    let nodes = [Float(0.55), 1.75, 2.95].map { z in
      let (foot, cross) = (Paint.lamp(), Paint.lamp())
      lamps.append((foot, cross))
      return Bone(
        V3(-1.75, 0, z), V3(0, quarter, 0),
        [
          block(1, 1.9, 0.12, 0.03, dark, V3(0, 0.98, -0.1)),
          block(0.82, 1.68, 0.04, 0.015, ink, V3(0, 0.98, -0.03)),
          block(1.08, 0.12, 0.5, 0.03, light, V3(0, 0.06, 0.02)),
          block(0.5, 0.035, 0.03, 0.01, foot, V3(0, 0.1, 0.27)),
          block(0.06, 0.36, 0.03, 0.01, cross, V3(0, 0.98, 0)),
          block(0.36, 0.06, 0.03, 0.01, cross, V3(0, 0.98, 0)),
        ])
    }
    return Prop(.bays, nodes) { t, _, _, _ in
      for (i, lamp) in lamps.enumerated() {
        let u = t - Float(i) * 2.4
        lamp.0.power = 1.7 * clamp((u - 0.62) * 9) * (1 - smooth((u - 1.7) / 0.5))
        lamp.1.power = 0.25 + lamp.0.power * 0.8
      }
    }
  }

  private static func nut() -> Prop {
    let nut = Bone(.nut(0.19, 0.2), Made.peach)
    return Prop(.nut, [nut]) { t, _, _, _ in
      let z = nutPlace(t)
      nut.at = V3(-0.36, 0.185, z)
      nut.turn = Turn((z - 0.8) / 0.185, about: V3(1, 0, 0))
    }
  }

  private static func lamps() -> Prop {
    let (light, steel) = (Made.light, Made.steel)
    let board = Bone(
      V3(0, 0, 1.6), V3(0, face, 0),
      [
        block(1.7, 1, 0.16, 0.04, Made.dark, V3(0, 1.64, 0)),
        rod(0.06, 0.09, 1.2, light, V3(0, 0.6, -0.02)),
        rod(0.36, 0.4, 0.07, light, V3(0, 0.035, 0)),
      ])
    let all = (0..<5).map { i in
      let paint = Paint.lamp()
      let at = lamp(i)
      board.add(Bone(.ring(0.17, 0.025, 24, 6), steel, V3(at.x, at.y, 0.08)))
      board.add(Bone(.ball(0.15, 0.15, 0.075, 18), paint, V3(at.x, at.y, 0.08)))
      return paint
    }
    return Prop(.lamps, [board]) { t, _, _, _ in
      for (i, paint) in all.enumerated() {
        paint.power =
          t > 5.6 ? 0.15 : 0.12 + 1.5 * smooth((t - (Float(i) * 0.9 + 0.42)) / 0.12)
      }
    }
  }

  private static func pads() -> Prop {
    let (light, ink) = (Made.light, Made.ink)
    let colours: [UInt32] = [0xF4C4A3, 0xB1C3F8, 0xC0B2F4]
    let solids = [Made.peach, Made.blue, Made.lilac]
    var all: [(lamp: Paint, block: Bone, beam: Paint)] = []
    let nodes = (0..<3).map { i in
      let x = Float(i - 1) * 1.25
      let (lamp, beam) = (Paint.lamp(colours[i]), Paint.line(colours[i], 0.1))
      let body = block(0.46, 0.46, 0.2, 0.05, solids[i])
      let marks: [(Float, Float, Float)] =
        i == 0
        ? [(0.24, 0.05, 0), (0.05, 0.24, 0)]
        : i == 1 ? [(0.24, 0.05, 0)] : [(0.24, 0.05, 0), (0.05, 0.24, 0), (0.24, 0.05, -0.1)]
      for m in marks { body.add(block(m.0, m.1, 0.03, 0.008, ink, V3(0, m.2, 0.1))) }
      all.append((lamp, body, beam))
      return Bone(
        V3(x, 0, 1.9 - abs(x) * 0.4), V3(),
        [
          rod(0.46, 0.52, 0.12, light, V3(0, 0.06, 0)),
          Bone(.ring(0.38, 0.03, 30, 6), lamp, V3(0, 0.125, 0), V3(quarter, 0, 0)), body,
          Bone(.sleeve(0.3, 0.36, 0.9), beam, V3(0, 0.52, 0)),
        ])
    }
    return Prop(.pads, nodes) { t, _, _, _ in
      for (i, pad) in all.enumerated() {
        let u = t - Float(i) * 2.2
        let k = smooth((u - 0.4) / 0.4) * (1 - smooth((u - 1.9) / 0.4))
        pad.lamp.power = 0.15 + 1.5 * k
        pad.block.at.y = 0.4 + 0.28 * k + 0.03 * sin(t * 2.6) * k
        pad.block.turn = Turn(.pi + 0.5 * sin(t * 1.1 + Float(i)), about: V3(0, 1, 0))
        pad.block.size = V3(repeating: 0.55 + 0.45 * k)
        pad.beam.alpha = 0.16 * k
      }
    }
  }

  private static func prompt() -> Prop {
    let (dark, light, paper) = (Made.dark, Made.light, Made.paper)
    let letters = (0..<9).map {
      block(0.075, 0.06, 0.02, 0.006, paper, V3(-0.36 + Float($0) * 0.1, 0.12, 0.05))
    }
    let cursor = block(0.05, 0.13, 0.02, 0.006, .lamp(0x8FE8CF, 1.6), V3(0, 0.12, 0.05))
    let wrong = (0..<2).map {
      let i = Float($0)
      return block(
        0.7 - i * 0.25, 0.05, 0.02, 0.006, .lamp(0xFF8A7C, 1),
        V3(-0.1 - i * 0.12, -0.1 - i * 0.12, 0.05))
    }
    let dots = [Made.rose, Made.amber, Made.mint].enumerated().map { i, paint in
      ball(0.025, paint, V3(-0.54 + Float(i) * 0.08, 0.31, 0.065), 10)
    }
    let screen = Bone(
      V3(-0.1, 1.95, 2.05), V3(0, face, 0),
      [
        block(1.36, 0.9, 0.1, 0.03, dark),
        block(1.24, 0.78, 0.03, 0.01, Made.ink, V3(0, 0, 0.045)), cursor,
      ] + dots + letters + wrong)
    let board = Bone(V3(0, 1.46, 0.98), V3(), [block(1.1, 0.06, 0.4, 0.02, light)])
    let keys = (0..<20).map { i in
      board.add(
        block(
          0.085, 0.05, 0.085, 0.012, dark,
          V3(-0.45 + Float(i % 10) * 0.1, 0.045, -0.07 + Float(i / 10) * 0.13)))
    }
    return Prop(
      .prompt,
      [
        screen, board, rod(0.05, 0.08, 1.6, light, V3(-0.1, 0.8, 2.1)),
        rod(0.3, 0.34, 0.06, light, V3(-0.1, 0.03, 2.1)),
        rod(0.04, 0.05, 1.45, light, V3(0, 0.72, 1)),
      ]
    ) { t, _, hands, _ in
      let n = typed(t)
      for (i, letter) in letters.enumerated() { letter.isShown = Float(i) < n }
      cursor.at.x = -0.36 + n * 0.1
      cursor.isShown = (n > 0 && t < 4.4) || !flickers(t, 2)
      for line in wrong { line.isShown = t > 2.7 && t < 3.7 }
      for key in keys {
        let at = key.at + board.at
        func far(_ h: V3) -> Float { hypot(at.x - h.x, at.z - h.z) + max(0, h.y - 1.6) * 3 }
        let d = min(far(hands.left), far(hands.right))
        key.at.y = 0.045 - 0.03 * max(0, 1 - d / 0.13)
      }
    }
  }

  private static func clock() -> Prop {
    let (dark, light, steel, paper) = (Made.dark, Made.light, Made.steel, Made.paper)
    let hours = Bone(V3(), V3(), [block(0.06, 0.4, 0.04, 0.012, paper, V3(0, 0.14, 0.12))])
    let minutes = Bone(V3(), V3(), [block(0.045, 0.62, 0.04, 0.012, paper, V3(0, 0.24, 0.16))])
    let seconds = Bone(
      V3(), V3(), [block(0.02, 0.76, 0.03, 0.006, .lamp(0x8FE8CF, 1.4), V3(0, 0.22, 0.2))])
    let marks = (0..<12).map { i in
      let a = Float(i) / 12 * tau
      return block(
        0.04, i % 3 == 0 ? 0.14 : 0.07, 0.03, 0.008, i % 3 == 0 ? paper : light,
        V3(sin(a) * 0.68, cos(a) * 0.68, 0.09), V3(0, 0, -a))
    }
    let dial = Bone(
      V3(0, 1.62, 2.15), V3(0, face, 0),
      [
        rod(0.86, 0.86, 0.16, dark, V3(), V3(quarter, 0, 0), 48),
        Bone(.ring(0.84, 0.06, 48), steel, V3(0, 0, 0.06)), hours, minutes, seconds,
        rod(0.07, 0.07, 0.12, steel, V3(0, 0, 0.18), V3(quarter, 0, 0)),
      ] + marks)
    let z = V3(0, 0, 1)
    return Prop(
      .clock,
      [
        dial, rod(0.07, 0.1, 0.9, light, V3(0, 0.45, 2.15)),
        rod(0.42, 0.46, 0.08, light, V3(0, 0.04, 2.15)),
      ]
    ) { t, _, _, _ in
      seconds.turn = Turn((floor(t) + Way.back(clamp(mod(t, 1) / 0.16))) * tau / 8, about: z)
      minutes.turn = Turn(2 + t * 0.05, about: z)
      hours.turn = Turn(-1 + t * 0.01, about: z)
    }
  }

  private static func drawer() -> Prop {
    let (light, steel, ink) = (Made.light, Made.steel, Made.ink)
    let drawers = (0..<3).map { i in
      Bone(
        V3(0, 0.36 + Float(i) * 0.58, 0.04), V3(),
        [
          block(0.92, 0.42, 0.7, 0.03, light),
          block(0.3, 0.05, 0.08, 0.015, steel, V3(0, 0.02, 0.38)),
          block(0.8, 0.32, 0.56, 0.01, ink, V3(0, 0.07, -0.01)),
        ])
    }
    let chest = Bone(
      V3(0, 0, 1.8), V3(0, face, 0),
      [block(1.06, 1.9, 0.74, 0.04, Made.dark, V3(0, 0.95, -0.04))] + drawers)
    // the spring that jumps out of it
    var rows: [[V3]] = []
    for i in 0...90 {
      let q = Float(i) / 90
      let a = q * tau * 5
      let way = V3(cos(a), 0, sin(a))
      rows.append(
        (0...6).map {
          let b = Float($0) / 6 * tau
          return way * (0.09 + 0.018 * cos(b)) + V3(0, (q - 0.5) * 0.4 + 0.018 * sin(b), 0)
        })
    }
    let spring = Bone(.grid(rows, 60), Made.lilac)
    return Prop(.drawer, [chest, spring]) { t, _, _, _ in
      drawers[2].at.z =
        0.04 + 0.46
        * Keys(t, 0.5, 0).to(0.68, 0.4).to(0.8, 0.4).to(1, 1, .slow).to(4.4, 1).to(4.62, 0, .fall)
        .now
      let u = clamp((t - 1.7) / 1.5)
      spring.isShown = t > 1.7 && t < 4.2
      let y = u < 1 ? 1.75 + sin(u * .pi) * 1.35 - 1.6 * u : 0.15
      let from = place(1.8, (0, 0), 0.45)
      spring.at = V3(from.x + u * 0.45, max(0.15, y), from.z - u * 0.1)
      spring.turn = Turn(x: u * 9, y: 0, z: u < 1 ? u * 4 : quarter)
      spring.size.y = 1 + 0.4 * sin(t * 34) * exp(-3 * max(0, t - 1.7))
    }
  }

  private static func search() -> Prop {
    let dark = Made.dark
    let cards = (0..<6).map { i in
      let paint = Paint.lamp()
      let card = Bone(
        place(2.15, (0.76 - Float(i % 3) * 0.76, 2.05 - Float(i / 3) * 0.56), 0), V3(0, face, 0),
        [
          block(0.62, 0.42, 0.05, 0.02, dark),
          block(0.36, 0.045, 0.02, 0.006, paint, V3(-0.07, 0.08, 0.035)),
          block(0.22, 0.045, 0.02, 0.006, paint, V3(-0.14, -0.04, 0.035)),
        ])
      return (card, paint)
    }
    let near = Thing.search.near.z
    return Prop(.search, cards.map(\.0)) { t, _, _, body in
      // where the light of his visor meets them
      let light = body.lights
      let from = V3(light.gaze.x, light.gaze.y, light.gaze.z - near)
      let n = V3(sin(face), 0, cos(face))
      let far = dot(V3(0, 0, 2.15) - from, n) / min(-0.15, dot(light.gazeWay, n))
      let spot = from + light.gazeWay * far
      for (i, card) in cards.enumerated() {
        card.1.power = t < 4.6 ? 1.8 * max(0, 1 - length(card.0.at - spot) / 0.52) : 0
        let turned =
          t > 4.6
          ? Keys(t - Float(i) * 0.05, 4.6, 0).to(5, .pi).to(6.3, .pi).to(6.7, tau).now : 0
        card.0.turn = Turn(face + turned, about: V3(0, 1, 0))
      }
    }
  }

  private static func press() -> Prop {
    let (dark, light) = (Made.dark, Made.light)
    let wide: [Float] = [0.3, 0.46, 0.38, 0.48, 0.26]
    let lines = wide.enumerated().map { i, w in
      block(
        w, i == 0 ? 0.06 : 0.035, 0.012, 0.004, i == 0 ? Made.mint : light,
        V3(i == 0 ? -0.1 : -0.03, 0.28 - Float(i) * 0.12, 0.016))
    }
    let sheet = Bone(V3(), V3(), [block(0.62, 0.84, 0.02, 0.006, Made.paper)] + lines)
    let lamps = (0..<3).map { _ in Paint.lamp() }
    let machine = Bone(
      V3(0, 0, 1.75), V3(0, face, 0),
      [
        block(1.1, 0.56, 0.76, 0.05, dark, V3(0, 0.3, 0)),
        block(0.76, 0.05, 0.12, 0.015, Made.ink, V3(0, 0.575, 0)),
        block(1.16, 0.1, 0.82, 0.03, light, V3(0, 0.06, 0)),
      ] + lamps.enumerated().map { ball(0.035, $1, V3(-0.36 + Float($0) * 0.12, 0.2, 0.41), 10) })
    return Prop(.press, [machine, sheet]) { t, _, hands, _ in
      let p = clamp((t - 0.6) / 2.8)
      let take = smooth((t - 3.6) / 0.5)
      let go = smooth((t - 5.6) / 0.5)
      let held = (hands.left + hands.right) / 2 + V3(0, 0.18, 0.08)
      sheet.at = mix(V3(0, 0.2 + p * 0.82, 1.75), held, take)
      sheet.face(x: -0.35 * take, y: face + 0.3 * take)
      sheet.size = V3(repeating: 1 - go)
      sheet.isShown = t > 0.55 && go < 0.98
      for (i, line) in lines.enumerated() { line.isShown = p * 5.2 > Float(i) + 0.4 }
      for (i, lamp) in lamps.enumerated() {
        lamp.power = t > 0.6 && t < 3.4 && Int(floor(t * 6)) % 3 == i ? 1.6 : 0.1
      }
    }
  }

  private static func belt() -> Prop {
    let (dark, light, steel) = (Made.dark, Made.light, Made.steel)
    let rollers = (0..<12).map {
      rod(0.085, 0.085, 0.72, steel, V3(-2.2 + Float($0) * 0.4, 0.56, 1.75), V3(quarter, 0, 0), 14)
    }
    var nodes = rollers
    for z: Float in [1.36, 2.14] {
      nodes.append(block(4.8, 0.1, 0.06, 0.02, light, V3(0, 0.56, z)))
      for x: Float in [-1.6, 0, 1.6] {
        nodes.append(block(0.08, 0.5, 0.08, 0.02, dark, V3(x, 0.26, z)))
      }
    }
    let crates = (0..<4).map { _ in
      Bone(
        V3(), V3(),
        [
          block(0.6, 0.06, 0.6, 0.02, dark, V3(0, 0.03, 0)),
          block(0.6, 0.44, 0.06, 0.02, light, V3(0, 0.25, 0.27)),
          block(0.6, 0.44, 0.06, 0.02, light, V3(0, 0.25, -0.27)),
          block(0.06, 0.44, 0.6, 0.02, light, V3(0.27, 0.25, 0)),
          block(0.06, 0.44, 0.6, 0.02, light, V3(-0.27, 0.25, 0)),
        ])
    }
    return Prop(.belt, nodes + crates) { t, _, _, _ in
      let u = t / 2.2
      let far = (floor(u) + smooth(mod(u, 1) / 0.3)) * 1.5
      for (i, crate) in crates.enumerated() {
        let x = mod(mod(Float(i) * 1.5 - far, 6) + 6, 6) - 3
        crate.at = V3(x, 0.64, 1.75)
        crate.size = V3(repeating: max(0.001, clamp((2.6 - abs(x)) * 3)))
      }
      for roller in rollers { roller.turn = Turn(x: quarter, y: -far / 0.085, z: 0) }
    }
  }

  private static func plug() -> Prop {
    let (lilac, chrome, ink) = (Made.lilac, Made.chrome, Made.ink)
    let plug = Bone(
      V3(), V3(),
      [
        block(0.26, 0.3, 0.2, 0.04, lilac),
        block(0.035, 0.15, 0.05, 0.01, chrome, V3(-0.065, -0.21, 0)),
        block(0.035, 0.15, 0.05, 0.01, chrome, V3(0.065, -0.21, 0)),
      ])
    let lamp = Paint.lamp(0xFF8A7C, 1)
    let socket = Bone(
      V3(0.3, 0, 1.2), V3(),
      [
        block(0.62, 1.2, 0.56, 0.05, Made.dark, V3(0, 0.6, 0)),
        block(0.42, 0.06, 0.34, 0.02, Made.light, V3(0, 1.22, 0)),
        block(0.05, 0.02, 0.07, 0.004, ink, V3(-0.065, 1.256, 0)),
        block(0.05, 0.02, 0.07, 0.004, ink, V3(0.065, 1.256, 0)),
        ball(0.04, lamp, V3(0.32, 0.95, 0)),
      ])
    // the cable: short pieces along a curve, round where they meet
    let n = 30
    let pieces = (0..<n).map { _ in
      Bone(V3(), V3(), [rod(0.032, 0.032, 1, lilac, V3(0, 0.5, 0), V3(), 8)])
    }
    var knots = [V3](repeating: V3(), count: 8)
    return Prop(.plug, [plug, socket] + pieces) { t, _, hands, _ in
      plug.at = hands.left + V3(0, -0.12, 0.02)
      let sparks = t > 2.36 && t < 3
      lamp.glow = linear(sparks && flickers(t, 22) ? 0x8FE8CF : 0xFF8A7C)
      lamp.power = sparks ? 2 : 0.9
      knots[1] = plug.at + V3(0, 0.13, 0)
      knots[2] = plug.at + V3(0.12, 0.3, 0.1)
      knots[3] = V3(0.85, 0.7 + 0.06 * sin(t * 3), 1.6)
      knots[4] = V3(1.1, 0.04, 1.2)
      knots[5] = V3(1.25, 0.035, 0)
      knots[6] = V3(1, 0.035, -1.6)
      knots[0] = knots[1] * 2 - knots[2]
      knots[7] = knots[6] * 2 - knots[5]
      func at(_ q: Float) -> V3 {
        let i = min(4, Int(q * 5))
        let u = q * 5 - Float(i)
        let (a, b, c, d) = (knots[i], knots[i + 1], knots[i + 2], knots[i + 3])
        let m1 = (c - a) / 2
        let m2 = (d - b) / 2
        let (u2, u3) = (u * u, u * u * u)
        let start = b * (2 * u3 - 3 * u2 + 1) + m1 * (u3 - 2 * u2 + u)
        var p = start + c * (3 * u2 - 2 * u3) + m2 * (u3 - u2)
        p.y = max(p.y, 0.032)
        return p
      }
      for (i, piece) in pieces.enumerated() {
        let (a, b) = (at(Float(i) / Float(n)), at(Float(i + 1) / Float(n)))
        piece.at = a
        piece.turn = Turn(from: V3(0, 1, 0), to: unit(b - a))
        piece.size = V3(1, length(b - a) * 1.08, 1)
      }
    }
  }

  private static func signal() -> Prop {
    let waves = (0..<4).map { _ in
      let paint = Paint.line(0xF7C65E, 0.8)
      return (Bone(.ring(1, 0.012, 60, 5), paint, V3(), V3(quarter, 0, 0)), paint)
    }
    return Prop(.signal, waves.map(\.0)) { t, _, _, _ in
      for (i, wave) in waves.enumerated() {
        let p = mod(t + Float(i) * 0.8, 3.2) / 3.2
        wave.0.at = V3(0, 3.35 + p * 0.25, -0.45)
        wave.0.size = V3(repeating: 0.12 + p * 1.7)
        wave.1.alpha = pow(1 - p, 1.6) * 0.85 * clamp(p * 12)
      }
    }
  }

  private static func moon() -> Prop {
    let gold = Paint(0xF3D596, 0.9, 0, casts: false)
    (gold.glow, gold.power) = (linear(0xF3D596), 0.32)
    let moon = ball(0.62, gold, V3(-3.2, 3, 2), 32)
    let stars = (0..<26).map { i in
      let n = Float(i)
      let paint = Paint.line(0xD6CCFF, 0.8)
      let at = V3(-3.4 - hash(n + 9), 1.2 + 2.9 * hash(n + 40), -3.4 + 7.4 * hash(n + 3))
      let r = 0.022 + 0.02 * hash(n)
      return (Bone(.ball(r, r, r, 4), paint, at), paint, n)
    }
    return Prop(.moon, [moon] + stars.map(\.0)) { _, life, _, _ in
      for star in stars {
        star.1.alpha = 0.35 + 0.55 * max(0, sin(life.age * (0.5 + hash(star.2)) + star.2 * 2))
      }
    }
  }

  private static func key() -> Prop {
    let light = Made.light
    let arcs = [Float(0.12), 0.22, 0.32, 0.42].map { r in
      let paint = Paint.lamp(0x4CF2C8, 0.1)
      return (
        Bone(.ring(r, 0.03, 30, 6, arc: .pi * 1.25), paint, V3(0, 0, 0.09), V3(0, 0, -.pi * 0.125)),
        paint
      )
    }
    let edge = Paint.lamp(0x4CF2C8, 0.1)
    let dial = Bone(
      V3(0, 1.95, 1.78), V3(0, face, 0),
      [
        rod(0.72, 0.72, 0.14, Made.dark, V3(), V3(quarter, 0, 0), 40),
        Bone(.ring(0.66, 0.035, 48), edge, V3(0, 0, 0.08)),
      ] + arcs.map(\.0))
    return Prop(
      .key,
      [
        dial, rod(0.05, 0.08, 1.25, light, V3(0, 0.62, 1.83)),
        rod(0.34, 0.38, 0.06, light, V3(0, 0.03, 1.83)),
      ]
    ) { t, _, _, _ in
      for (i, arc) in arcs.enumerated() {
        arc.1.power = 0.08 + 1.5 * smooth((t - 0.5 - Float(i) * 0.7) / 0.35) * (t > 5.6 ? 0 : 1)
      }
      edge.power = t > 3.35 && t < 5.6 ? 2 : 0.1
      let turned =
        t > 3.35 ? -Keys(t, 3.35, 0).to(3.7, tau / 4, .back).to(5.6, tau / 4).to(5.9, 0).now : 0
      dial.turn = Turn(x: 0, y: face, z: turned)
    }
  }

  private static func ticket() -> Prop {
    let (dark, ink) = (Made.dark, Made.ink)
    let knob = Paint.lamp()
    let ticket = Bone(
      V3(), V3(),
      [
        block(0.56, 0.26, 0.02, 0.006, Made.mint),
        block(0.3, 0.04, 0.012, 0.004, ink, V3(0.06, 0, 0.016)),
        block(0.06, 0.04, 0.012, 0.004, ink, V3(-0.18, 0, 0.016)),
      ])
    let shows = Paint.lamp(0x4CF2C8, 1)
    let machine = Bone(
      V3(0, 0, 1.66), V3(0, face, 0),
      [
        block(1, 2.1, 0.6, 0.06, dark, V3(0, 1.05, 0)),
        block(0.74, 0.34, 0.05, 0.02, ink, V3(0, 1.8, 0.3)),
        block(0.7, 0.07, 0.06, 0.015, ink, V3(0, 1.42, 0.3)),
        ball(0.09, knob, V3(0.28, 1.14, 0.29)),
      ]
        + (0..<4).map {
          block(0.1, 0.05, 0.02, 0.006, shows, V3(-0.21 + Float($0) * 0.14, 1.8, 0.335))
        })
    return Prop(.ticket, [machine, ticket]) { t, _, hands, _ in
      // (it comes out of the slit in six steps)
      var out: Float = 0
      let step = (t - 0.8) / 0.13
      if step >= 12 {
        out = 1
      } else if step > 0 {
        let i = floor(step)
        out = lerp((i / 2).rounded(.up), ((i + 1) / 2).rounded(.up), smooth(step - i)) / 6
      }
      let take = smooth((t - 2.75) / 0.4)
      ticket.at = mix(
        place(1.66, (0, 1.42), 0.12 + out * 0.32), hands.left + V3(0, 0.05, 0.1), take)
      ticket.face(x: -quarter * (1 - take), y: face)
      ticket.isShown = t > 0.8 && t < 5.3
      ticket.size = V3(repeating: 1 - smooth((t - 4.9) / 0.35))
      knob.power = t > 0.6 && t < 1 ? 1.8 : 0.2
    }
  }

  private static func devices() -> Prop {
    let (dark, steel) = (Made.dark, Made.steel)
    let (wide, small) = (Paint.lamp(), Paint.lamp())
    let laptop = Bone(
      V3(0.65, 0.7, 1.9), V3(0, -0.9, 0),
      [
        block(1.1, 0.06, 0.74, 0.02, steel, V3(0, 0.03, 0)),
        block(1.1, 0.74, 0.05, 0.02, dark, V3(0, 0.42, 0.36), V3(0.2, 0, 0)),
        block(0.98, 0.62, 0.02, 0.006, wide, V3(0, 0.42, 0.325), V3(0.2, 0, 0)),
      ])
    let phone = Bone(
      V3(-0.75, 1.48, 1.75), V3(0, -0.9, 0),
      [
        block(0.42, 0.86, 0.07, 0.03, steel),
        block(0.36, 0.78, 0.02, 0.008, small, V3(0, 0, -0.035)),
      ])
    return Prop(
      .devices,
      [
        laptop, phone, block(1.4, 0.7, 0.9, 0.05, dark, V3(0.65, 0.35, 1.9)),
        rod(0.3, 0.34, 1, dark, V3(-0.75, 0.5, 1.75)),
      ]
    ) { t, _, _, _ in
      let talks = 0.6 + 0.4 * sin(t * 9)
      wide.power = 0.12 + 0.7 * (t > 0.5 && t < 2.8 ? talks : 0)
      small.power = 0.12 + 0.7 * (t > 3.1 && t < 5.2 ? talks : 0)
    }
  }

  private static func camera() -> Prop {
    let (dark, light) = (Made.dark, Made.light)
    let (red, white) = (Paint.lamp(0xFF8A7C), Paint.lamp(0xFFFFFF))
    let camera = Bone(
      V3(0, 1.5, 2.2), V3(),
      [
        block(0.72, 0.5, 0.36, 0.05, dark), block(0.26, 0.12, 0.2, 0.02, light, V3(0, 0.3, 0)),
        rod(0.2, 0.22, 0.2, Made.steel, V3(0, 0, 0.24), V3(quarter, 0, 0), 28),
        ball(0.16, Made.glass, V3(0, 0, 0.3), 20), ball(0.03, red, V3(0.28, 0.17, 0.18), 10),
        block(0.2, 0.08, 0.04, 0.01, white, V3(0, 0.3, 0.1)),
      ])
    camera.face(x: -0.12, y: .pi - 0.25)
    let legs = (0..<3).map { i in
      let a = Float(i) / 3 * tau
      return rod(
        0.025, 0.03, 1.42, light, V3(sin(a) * 0.24, 0.68, 2.2 + cos(a) * 0.24),
        V3(-cos(a) * 0.34, 0, sin(a) * 0.34), 12)
    }
    let spark = Spark()
    return Prop(.camera, [camera] + legs, spark: spark) { t, _, _, _ in
      red.power = t > 1 && t < 2.4 && flickers(t, 4) ? 2 : 0
      let flash = t > 2.4 ? exp(-(t - 2.4) * 9) : 0
      white.power = 6 * flash
      spark.value = 9 * flash
    }
  }

  private static func sweep() -> Prop {
    struct Bit {
      var x: Float = 0
      var z: Float = 0
      var vx: Float = 0
      var vz: Float = 0
      var r: Float
    }
    let paints = [Made.peach, Made.lilac, Made.steel, Made.blue]
    let nodes = (0..<14).map { i in
      Bone(i % 3 != 0 ? .nut(0.07, 0.05) : .rod(0.03, 0.03, 0.16, 8), paints[i % 4])
    }
    var bits = (0..<14).map { Bit(r: hash(Float($0)) * 6) }
    func put() {
      for i in bits.indices {
        bits[i].x = -1.5 + 3 * hash(Float(i) + 2)
        bits[i].z = -1.1 - 1.5 * hash(Float(i) + 21)
        (bits[i].vx, bits[i].vz) = (0, 0)
      }
    }
    put()
    var was: Float = 0
    return Prop(.sweep, nodes) { t, life, _, _ in
      let dt = min(0.05, abs(t - was))
      if t < was { put() }
      was = t
      for i in bits.indices {
        var b = bits[i]
        for j in 4...RexBody.links {
          let (a, o) = (life.joints[j], life.joined[j])
          if a.y < 0.4 && hypot(a.x - b.x, a.z - b.z) < 0.2 {
            b.vx += clamp((a.x - o.x) * 110, -3, 3) * 0.5 + (b.x - a.x) * 2
            b.vz += clamp((a.z - o.z) * 110, -2, 2) * 0.4 + (b.z - a.z) * 2
          }
        }
        b.x += b.vx * dt
        b.z += b.vz * dt
        b.vx *= exp(-2.4 * dt)
        b.vz *= exp(-2.4 * dt)
        b.r += hypot(b.vx, b.vz) * dt * 5
        bits[i] = b
        nodes[i].at = V3(b.x, 0.04, b.z)
        nodes[i].turn =
          i % 3 != 0 ? Turn(x: 0, y: b.r, z: quarter) : Turn(x: quarter, y: b.r, z: b.r)
        nodes[i].size = V3(repeating: max(0.001, clamp((2.6 - hypot(b.x, b.z)) * 3)))
      }
    }
  }

  private static func handshake() -> Prop {
    let (dark, light, steel, lilac) = (Made.dark, Made.light, Made.steel, Made.lilac)
    let (eyes, heart) = (Paint.lamp(0x8FE8CF, 1.6), Paint.lamp(0x8FE8CF, 0.4))
    let arm = rod(0.1, 0.11, 1, light, V3(), V3(), 14)
    let palm = block(0.24, 0.2, 0.2, 0.03, lilac)
    let fingers = (0..<2).map { _ in block(0.07, 0.24, 0.07, 0.015, steel) }
    let head = Bone(
      V3(0, 1.78, 0), V3(),
      [
        block(0.66, 0.5, 0.5, 0.07, lilac), block(0.5, 0.2, 0.05, 0.02, Made.glass, V3(0, 0, 0.24)),
        block(0.11, 0.08, 0.02, 0.01, eyes, V3(-0.11, 0, 0.275)),
        block(0.11, 0.08, 0.02, 0.01, eyes, V3(0.11, 0, 0.275)),
      ])
    let friend = Bone(
      V3(-0.1, 0, 2.3), V3(0, .pi - 0.55, 0),
      [
        block(0.86, 0.86, 0.6, 0.08, dark, V3(0, 0.98, 0)), ball(0.12, heart, V3(0, 1.02, 0.28)),
        rod(0.12, 0.14, 0.2, steel, V3(0, 1.48, 0)), head,
      ])
    for s: Float in [-1, 1] {
      friend.add(block(0.24, 0.5, 0.26, 0.04, light, V3(s * 0.26, 0.32, 0)))
      friend.add(block(0.34, 0.14, 0.5, 0.04, dark, V3(s * 0.26, 0.07, 0.06)))
    }
    return Prop(.handshake, [friend, arm, palm] + fingers) { t, _, hands, _ in
      let from = V3(0.36, 1.26, 2.05)
      let near = Keys(t, 0.5, 0).to(1.2, 1).to(3.4, 1).to(4.2, 0).now
      let at = mix(V3(0.5, 0.72, 1.9), hands.left + V3(0, -0.02, 0.17), near)
      let d = at - from
      arm.size.y = length(d)
      arm.at = from + d / 2
      arm.turn = Turn(from: V3(0, 1, 0), to: unit(d))
      (palm.at, palm.turn) = (at, arm.turn)
      for (i, finger) in fingers.enumerated() {
        let s: Float = i == 0 ? -1 : 1
        finger.at = at + V3(s * 0.1, 0.03, -0.14 * near)
        finger.turn = Turn(x: quarter - 0.2, y: 0, z: -s * 0.5 * near)
      }
      head.turn = Turn(x: 0.12 * sin(t * 7) * bump(t, 1.4, 3), y: 0, z: 0.08 * sin(t * 1.4))
      heart.power = 0.4 + 1.6 * bump(t, 1.4, 3.2)
      eyes.power = t > 3.8 && t < 3.92 ? 0 : 1.6
    }
  }

  private static func slab() -> Prop {
    let lines = Paint.lamp()
    let slab = Bone(
      V3(-0.05, 0.83, 2), V3(0, face, 0),
      [
        block(1.1, 1.5, 0.1, 0.04, Made.dark),
        block(0.94, 1.34, 0.03, 0.01, Made.ink, V3(0, 0, 0.045)),
      ]
        + [Float(0.6), 0.44, 0.52, 0.3].enumerated().map { i, w in
          block(w, 0.06, 0.02, 0.006, lines, V3(-0.38 + w / 2, 0.42 - Float(i) * 0.2, 0.065))
        })
    return Prop(.slab, [slab]) { t, _, _, _ in
      let k = t < 3 ? 1 : 1 - smooth((t - 3) / 0.6)
      lines.power = 1.2 * k * (0.5 + 0.5 * sin(t * 7))
      slab.face(x: Keys(t, 3.2, 0).to(4, 1.5, .fall).to(6, 1.5).to(6.6, 0).now, y: face)
      slab.at.y = Keys(t, 3.2, 0.83).to(4, 0.09, .fall).to(6, 0.09).to(6.6, 0.83).now
    }
  }

  private static func racks() -> Prop {
    let dark = Made.dark
    var all: [(node: Bone, lamp: Paint, place: Float)] = []
    for x: Float in [-1.9, 1.9] {
      for i in 0..<6 {
        let paint = Paint.lamp(0x4CF2C8, 0.2)
        let lights = (0..<4).map {
          block(0.04, 0.05, 0.5, 0.01, paint, V3(x > 0 ? -0.26 : 0.26, 0.5 + Float($0) * 0.34, 0))
        }
        let rack = Bone(
          V3(x, 0, 0), V3(), [block(0.5, 2, 0.9, 0.05, dark, V3(0, 1, 0))] + lights)
        all.append((rack, paint, Float(i) * 1.2))
      }
    }
    return Prop(.racks, all.map(\.node)) { _, life, _, _ in
      for rack in all {
        let z = mod(mod(rack.place - life.walked, 7.2) + 7.2, 7.2) - 3.6
        rack.node.at.z = z
        rack.lamp.power = z < 0.3 ? 1.5 : 0.1
        rack.node.size = V3(repeating: max(0.001, clamp((3.6 - abs(z)) * 2.4)))
      }
    }
  }
}
