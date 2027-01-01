import Foundation

// What is drawn: a tree of places, and on them shapes with a paint.

/// How a surface takes light, or gives it. It may change from picture to picture.
nonisolated final class Paint {
  enum Kind: Float {
    /// Takes light as steel or enamel does.
    case solid = 0
    /// His fins and his reactor: strong mint of their own, by night and by day.
    case gem = 1
    /// Gives its own colour and takes no light.
    case bare = 2
    /// A round shine that always faces who looks.
    case halo = 3
    /// The cone of light out of his visor.
    case beam = 4
    /// An eye: its width, height and slant stand in `glow`.
    case eye = 5
  }
  let kind: Kind
  var colour: V3
  var alpha: Float = 1
  var rough: Float
  var metal: Float
  /// The light it gives.
  var glow = V3()
  var power: Float = 0
  let casts: Bool

  init(
    _ hex: UInt32, _ rough: Float = 0.5, _ metal: Float = 0, kind: Kind = .solid, alpha: Float = 1,
    casts: Bool = true
  ) {
    (colour, self.rough, self.metal, self.kind, self.alpha) = (
      linear(hex), rough, metal, kind, alpha
    )
    self.casts = casts && (kind == .solid || kind == .gem)
  }
  /// Seen through: drawn after all that is solid.
  var isClear: Bool { kind == .halo || kind == .beam || kind == .eye || (kind == .bare && !isFull) }
  var isFull = false

  static func lamp(_ hex: UInt32 = 0x4CF2C8, _ power: Float = 0) -> Paint {
    let p = Paint(0x33406F, 0.35, 0)
    (p.glow, p.power) = (linear(hex), power)
    return p
  }
  static func line(_ hex: UInt32 = 0x8FE8CF, _ alpha: Float = 0.9) -> Paint {
    Paint(hex, kind: .bare, alpha: alpha)
  }
  static func halo() -> Paint { Paint(0x4CF2C8, kind: .halo, alpha: 0) }
}

/// A place in the tree.
nonisolated final class Bone {
  var at: V3
  var turn: Turn
  var size = V3(1, 1, 1)
  var isShown = true
  private(set) var world = Matrix()
  private(set) var isSeen = true
  private(set) var kids: [Bone] = []
  let shape: Shape3?
  let paint: Paint?

  init(_ at: V3 = V3(), _ r: V3 = V3(), _ kids: [Bone] = []) {
    (self.at, turn, shape, paint) = (at, Turn(x: r.x, y: r.y, z: r.z), nil, nil)
    self.kids = kids
  }
  init(_ shape: Shape3, _ paint: Paint, _ at: V3 = V3(), _ r: V3 = V3()) {
    (self.at, turn, self.shape, self.paint) = (at, Turn(x: r.x, y: r.y, z: r.z), shape, paint)
  }
  @discardableResult
  func add(_ kid: Bone) -> Bone {
    kids.append(kid)
    return kid
  }
  func face(x: Float, y: Float, z: Float = 0) { turn = Turn(x: x, y: y, z: z, first: .yxz) }

  func settle(_ above: Matrix = Matrix(), seen: Bool = true) {
    world = above * Matrix(at: at, turn: turn, size: size)
    isSeen = seen && isShown
    for kid in kids { kid.settle(world, seen: isSeen) }
  }
}

/// One corner, as the picture's program reads it. 32 bytes.
nonisolated struct Corner {
  var x: Float, y: Float, z: Float
  var slot: UInt32
  var nx: Float, ny: Float, nz: Float
  var colour: SIMD4<UInt8>
}

/// What stands for one shape in one picture. As in `Rex.metal`.
nonisolated struct Slot {
  var world = Matrix()
  /// Its colour, and how much of it is there.
  var colour = V4()
  /// The light it gives; the measures of an eye, and how far it is bent.
  var glow = V4()
  /// rough, metal, kind, -
  var look = V4()
}

/// A tree that is ready to be drawn. All of it goes in two calls: what is solid, and what is clear.
nonisolated class Tree {
  let root: Bone
  private(set) var corners: [Corner] = []
  private(set) var solid = 0
  private(set) var parts: [Bone] = []
  /// How many of the solid corners throw a shadow: they come first.
  private(set) var casting = 0

  init(root: Bone) { self.root = root }

  /// Once, when the tree is whole.
  final func bake() {
    var all: [Bone] = []
    func walk(_ n: Bone) {
      if n.shape != nil { all.append(n) }
      n.kids.forEach(walk)
    }
    walk(root)
    func order(_ n: Bone) -> Int { n.paint!.isClear ? 2 : n.paint!.casts ? 0 : 1 }
    parts = all.filter { order($0) == 0 } + all.filter { order($0) == 1 }
    parts += all.filter { order($0) == 2 }
    for (i, part) in parts.enumerated() {
      let s = part.shape!
      for (k, p) in s.places.enumerated() {
        let n = s.normals[k]
        let c = s.colours.isEmpty ? V3(1, 1, 1) : s.colours[k]
        corners.append(
          Corner(
            x: p.x, y: p.y, z: p.z, slot: UInt32(i), nx: n.x, ny: n.y, nz: n.z,
            colour: SIMD4<UInt8>(
              UInt8(clamp(c.x) * 255), UInt8(clamp(c.y) * 255), UInt8(clamp(c.z) * 255), 255)))
      }
      if order(part) == 0 { casting = corners.count }
      if order(part) < 2 { solid = corners.count }
    }
  }

  /// Writes how all of it stands now.
  final func write(to slots: UnsafeMutablePointer<Slot>) {
    for (i, part) in parts.enumerated() {
      let p = part.paint!
      var s = Slot()
      s.world = part.world
      if !part.isSeen || (p.isClear && p.alpha < 0.004) {
        // (nothing of it is left: its corners all lie in one place)
        s.world = Matrix(V4(), V4(), V4(), V4(0, -9, 0, 1))
      }
      s.colour = V4(p.colour, p.alpha)
      s.glow = p.kind == .eye ? V4(p.glow, p.power) : V4(p.glow * p.power, 0)
      s.look = V4(p.rough, p.metal, p.kind.rawValue, 0)
      slots[i] = s
    }
  }
}
