import Foundation

// The solid shapes of the model, made once. A shape is a list of corners, three for each triangle.

nonisolated struct Shape3 {
  var places: [V3] = []
  var normals: [V3] = []
  /// Only where a shape has colours of its own.
  var colours: [V3] = []

  static func + (a: Shape3, b: Shape3) -> Shape3 {
    Shape3(
      places: a.places + b.places, normals: a.normals + b.normals, colours: a.colours + b.colours)
  }

  /// Moved, turned and sized.
  func placed(
    _ p: V3 = V3(), _ r: V3 = V3(), size: V3 = V3(1, 1, 1)
  ) -> Shape3 {
    let turn = Turn(x: r.x, y: r.y, z: r.z)
    var s = self
    s.places = places.map { turn * ($0 * size) + p }
    s.normals = normals.map { unit(turn * ($0 / size)) }
    return s
  }

  /// Normals: corners that meet are smooth, unless the sides that meet there stand at more than `degrees`.
  static func creased(_ places: [V3], _ degrees: Float = 34) -> Shape3 {
    var sides: [V3] = []
    sides.reserveCapacity(places.count / 3)
    var at: [SIMD3<Int32>: [Int32]] = [:]
    at.reserveCapacity(places.count / 4)
    func key(_ p: V3) -> SIMD3<Int32> { SIMD3<Int32>((p * 2000).rounded(.toNearestOrEven)) }
    for i in stride(from: 0, to: places.count, by: 3) {
      sides.append(cross(places[i + 1] - places[i], places[i + 2] - places[i]))
      for k in 0..<3 { at[key(places[i + k]), default: []].append(Int32(i / 3)) }
    }
    let most = cos(degrees * .pi / 180)
    let units = sides.map(unit)
    var normals: [V3] = []
    normals.reserveCapacity(places.count)
    for i in places.indices {
      var sum = V3()
      for j in at[key(places[i])] ?? [] where dot(units[Int(j)], units[i / 3]) > most {
        sum += sides[Int(j)]
      }
      normals.append(unit(sum))
    }
    return Shape3(places: places, normals: normals)
  }

  static func grid(_ rows: [[V3]], _ degrees: Float) -> Shape3 {
    var places: [V3] = []
    func side(_ a: V3, _ b: V3, _ c: V3) {
      func apart(_ p: V3, _ q: V3) -> Bool { dot(p - q, p - q) > 1e-10 }
      if apart(a, b) && apart(b, c) && apart(a, c) { places += [a, b, c] }
    }
    for j in 0..<rows.count - 1 {
      for i in 0..<rows[j].count - 1 {
        side(rows[j][i], rows[j][i + 1], rows[j + 1][i + 1])
        side(rows[j][i], rows[j + 1][i + 1], rows[j + 1][i])
      }
    }
    return creased(places, degrees)
  }
}

/// A body is a stack of rounded rings `[height, middle, half width, half depth in front, half depth behind]`.
nonisolated struct Skin {
  let rings: [[Float]]
  var power: Float = 2.35
  var low: Float { rings[0][0] }
  var high: Float { rings[rings.count - 1][0] }

  private func ring(_ y: Float) -> V4 {
    var i = 0
    while i < rings.count - 2 && y > rings[i + 1][0] { i += 1 }
    let a = rings[max(0, i - 1)]
    let b = rings[i]
    let c = rings[i + 1]
    let d = rings[min(rings.count - 1, i + 2)]
    let t = clamp((y - b[0]) / (c[0] - b[0]))
    let t2 = t * t
    let t3 = t2 * t
    var r = V4()
    for k in 0..<4 {
      let m1 = (c[k + 1] - a[k + 1]) / 2
      let m2 = (d[k + 1] - b[k + 1]) / 2
      let from = (2 * t3 - 3 * t2 + 1) * b[k + 1] + (t3 - 2 * t2 + t) * m1
      r[k] = from + (3 * t2 - 2 * t3) * c[k + 1] + (t3 - t2) * m2
    }
    return r
  }
  /// The place at an angle (0 is in front) and a height.
  func at(_ angle: Float, _ y: Float) -> V3 {
    let r = ring(y)
    let s = sin(angle)
    let c = cos(angle)
    func bent(_ v: Float) -> Float { (v < 0 ? -1 : 1) * pow(abs(v), 2 / power) }
    return V3(
      bent(s) * max(0.001, r.y), y, r.x + bent(c) * max(0.001, c > 0 ? r.z : r.w))
  }
  /// The same, `d` outside of the skin.
  func off(_ angle: Float, _ y: Float, _ d: Float) -> V3 {
    let e: Float = 0.02
    let a = at(angle + e, y) - at(angle - e, y)
    let b = at(angle, y + e) - at(angle, y - e)
    return at(angle, y) + unit(cross(a, b)) * d
  }

  func solid(_ around: Int = 30, _ up: Int = 14) -> Shape3 {
    var rows = (0...up).map { j in
      (0...around).map {
        at(Float($0) / Float(around) * tau, lerp(low, high, Float(j) / Float(up)))
      }
    }
    func middle(_ r: [V3]) -> V3 { r.dropLast().reduce(V3(), +) / Float(r.count - 1) }
    let (a, b) = (middle(rows[0]), middle(rows[up]))
    rows.insert([V3](repeating: a, count: around + 1), at: 0)
    rows.append([V3](repeating: b, count: around + 1))
    return .grid(rows, 40)
  }

  /// One plate of armour: a piece of the skin, lifted off it, with a slanted edge and cut corners.
  func plate(
    _ from: Float, _ to: Float, _ bottom: Float, _ top: Float, _ d: Float = 0.045, across: Int = 12,
    up: Int = 8, cut: Float = 0.16, low: ((Float) -> Float)? = nil,
    high: ((Float) -> Float)? = nil
  ) -> Shape3 {
    let edge: Float = 0.05
    func steps(_ n: Int) -> [Float] {
      [0, 0.0001, edge] + (1..<n).map { edge + (1 - 2 * edge) * Float($0) / Float(n) } + [
        1 - edge, 0.9999, 1,
      ]
    }
    let (us, vs) = (steps(across), steps(up))
    func lift(_ i: Int, _ n: Int) -> Int { min(2, min(i, n - 1 - i)) }
    return .grid(
      vs.enumerated().map { j, v in
        let e = min(v, 1 - v)
        let c = e < cut ? (cut - e) * 0.55 : 0
        return us.enumerated().map { i, u in
          let uu = c + u * (1 - 2 * c)
          let l = min(lift(i, us.count), lift(j, vs.count))
          return off(
            lerp(from, to, uu), lerp(low?(uu) ?? bottom, high?(uu) ?? top, v),
            l == 0 ? 0.004 : l == 1 ? d * 0.62 : d)
        }
      }, 28)
  }
}

nonisolated extension Shape3 {
  /// A block with slanted edges and cut corners.
  static func block(_ w: Float, _ h: Float, _ d: Float, _ edge: Float = 0.02) -> Shape3 {
    let cut = min(w / 2 - edge, h / 2 - edge) * 0.28
    func outline(_ x: Float, _ y: Float, _ c: Float, _ z: Float) -> [V3] {
      [
        V3(-x + c, -y, z), V3(x - c, -y, z), V3(x, -y + c, z), V3(x, y - c, z), V3(x - c, y, z),
        V3(-x + c, y, z), V3(-x, y - c, z), V3(-x, -y + c, z), V3(-x + c, -y, z),
      ]
    }
    let z = d / 2
    let (small, wide) = ((w / 2 - edge, h / 2 - edge, cut), (w / 2, h / 2, cut + 0.586 * edge))
    let rings = [
      [V3](repeating: V3(0, 0, -z), count: 9), outline(small.0, small.1, small.2, -z),
      outline(wide.0, wide.1, wide.2, -z + edge), outline(wide.0, wide.1, wide.2, z - edge),
      outline(small.0, small.1, small.2, z), [V3](repeating: V3(0, 0, z), count: 9),
    ]
    return .grid(rings, 25)
  }

  /// A round rod along y. `top` and `bottom` are its radii.
  static func rod(_ top: Float, _ bottom: Float, _ h: Float, _ around: Int = 18) -> Shape3 {
    func ring(_ r: Float, _ y: Float) -> [V3] {
      (0...around).map {
        let a = Float($0) / Float(around) * tau
        return V3(sin(a) * r, y, cos(a) * r)
      }
    }
    return .grid([ring(0, -h / 2), ring(bottom, -h / 2), ring(top, h / 2), ring(0, h / 2)], 40)
  }
  /// A rod that lies across.
  static func disc(_ r: Float, _ h: Float, _ around: Int = 22) -> Shape3 {
    rod(r, r, h, around).placed(V3(), V3(0, 0, .pi / 2))
  }
  /// A tube without its ends.
  static func sleeve(_ top: Float, _ bottom: Float, _ h: Float, _ around: Int = 24) -> Shape3 {
    .grid(
      [(bottom, -h / 2), (top, h / 2)].map { r, y in
        (0...around).map {
          let a = Float($0) / Float(around) * tau
          return V3(sin(a) * r, y, cos(a) * r)
        }
      }, 60)
  }

  /// A ring that faces z.
  static func ring(
    _ r: Float, _ thick: Float, _ around: Int = 36, _ about: Int = 8, arc: Float = tau
  ) -> Shape3 {
    .grid(
      (0...about).map { j in
        let b = Float(j) / Float(about) * tau
        return (0...around).map {
          let a = Float($0) / Float(around) * arc
          return V3(
            (r + thick * cos(b)) * cos(a), (r + thick * cos(b)) * sin(a), thick * sin(b))
        }
      }, 60)
  }

  static func ball(_ x: Float, _ y: Float, _ z: Float, _ n: Int = 20) -> Shape3 {
    let up = Int((Float(n) * 0.7).rounded())
    return .grid(
      (0...up).map { j in
        let b = -Float.pi / 2 + Float(j) / Float(up) * .pi
        return (0...n).map {
          let a = Float($0) / Float(n) * tau
          return V3(sin(a) * cos(b) * x, sin(b) * y, cos(a) * cos(b) * z)
        }
      }, 60)
  }

  /// A tooth or a claw: short, thick, with a point. It points down.
  static func spike(_ r: Float, _ l: Float, _ flat: Float = 0.75) -> Shape3 {
    func ring(_ r: Float, _ y: Float) -> [V3] {
      (0...5).map {
        let a = Float($0) / 5 * tau - 0.3
        return V3(sin(a) * r, y, cos(a) * r * flat)
      }
    }
    return .grid([ring(0, -l), ring(r, 0), ring(0, 0)], 30)
  }

  /// A nut with its hole, whose axis is x.
  static func nut(_ r: Float, _ h: Float) -> Shape3 {
    let n = 24
    func six(_ r: Float, _ z: Float) -> [V3] {
      (0...n).map {
        let a = Float($0) / Float(n) * tau
        let side = mod(a, tau / 6) - tau / 12
        let d = r * cos(tau / 12) / cos(side)
        return V3(z, cos(a) * d, sin(a) * d)
      }
    }
    func hole(_ z: Float) -> [V3] {
      (0...n).map {
        let a = Float($0) / Float(n) * tau
        return V3(z, cos(a) * r * 0.5, sin(a) * r * 0.5)
      }
    }
    let z = h / 2
    return .grid(
      [
        hole(-z), six(r, -z), six(r + 0.03, -z + 0.03), six(r + 0.03, z - 0.03), six(r, z), hole(z),
        hole(-z),
      ], 30)
  }

  /// A flat piece that faces z, white where nothing else is said.
  static func pane(_ w: Float, _ h: Float) -> Shape3 {
    let (x, y) = (w / 2, h / 2)
    let p = [V3(-x, -y, 0), V3(x, -y, 0), V3(x, y, 0), V3(-x, -y, 0), V3(x, y, 0), V3(-x, y, 0)]
    return Shape3(places: p, normals: [V3](repeating: V3(0, 0, 1), count: 6))
  }

  /// A flat round light: white in the middle, then bright, then deep mint at the edge, as the web's reactor.
  static func lamp(_ r: Float, _ around: Int = 32) -> Shape3 {
    var s = Shape3()
    let rings: [(Float, V3)] = [
      (0, V3(1, 1, 1)), (0.22, V3(1, 1, 1)), (0.5, linear(0x9DFFE8)), (0.78, linear(0x4CF2C8)),
      (1, linear(0x1FC9A0)),
    ]
    for (a, b) in zip(rings, rings.dropFirst()) {
      for i in 0..<around {
        func at(_ i: Int, _ q: Float) -> V3 {
          let w = Float(i) / Float(around) * tau
          return V3(cos(w) * r * q, sin(w) * r * q, 0)
        }
        s.places += [
          at(i, a.0), at(i, b.0), at(i + 1, b.0), at(i, a.0), at(i + 1, b.0), at(i + 1, a.0),
        ]
        s.colours += [a.1, b.1, b.1, a.1, b.1, a.1]
      }
    }
    s.normals = [V3](repeating: V3(0, 0, 1), count: s.places.count)
    return s
  }

  /// One fin of the drawing, 23 wide and 42 high: a cut stone with a ridge down its middle, bright at its point.
  static func fin(_ k: Float) -> Shape3 {
    let u = RexBody.one
    let line: [(Float, Float)] = [(0, -5), (-12, 7), (-8, 24), (1, 37), (10, 22), (11, 5)]
    let foot = linear(0x1FC9A0)
    let point = linear(0x7DFFDE)
    var s = Shape3()
    func at(_ p: (Float, Float), _ x: Float) -> V3 { V3(x, p.1 * u * k, -p.0 * u * k * 1.3) }
    func side(_ a: V3, _ b: V3, _ c: V3) {
      s.places += [a, b, c]
      let n = unit(cross(b - a, c - a))
      s.normals += [n, n, n]
      for v in [a, b, c] { s.colours.append(mix(foot, point, pow(clamp(v.y / (37 * u * k)), 1.3))) }
    }
    for x: Float in [1, -1] {
      let h = 0.15 * k * x
      let (low, high) = (at((0.5, 9), h), at((1, 24), h * 0.8))
      func fan(_ i: Int, _ j: Int, _ m: V3) {
        let (a, b) = (at(line[i], 0), at(line[j], 0))
        if x > 0 { side(a, b, m) } else { side(b, a, m) }
      }
      fan(0, 1, low)
      fan(1, 2, low)
      fan(2, 3, high)
      fan(3, 4, high)
      fan(4, 5, low)
      fan(5, 0, low)
      let (left, right) = (at(line[2], 0), at(line[4], 0))
      if x > 0 {
        side(left, high, low)
        side(right, low, high)
      } else {
        side(left, low, high)
        side(right, high, low)
      }
    }
    return s
  }
}
