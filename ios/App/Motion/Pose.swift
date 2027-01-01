import Foundation

/// His whole posture in numbers. What a state does not name is as he stands.
///
/// hips: place `hx hy hz`, lean, turn and tilt `hp hyaw hr`. Belly and chest: `bp byaw`, `cp cyaw cr`. Neck and head:
/// `np nyaw nr`, `p yaw r`, `jaw`. Hands, from the chest: `ax ay az`; `aw` is how much a hand goes to a place in the
/// world instead, `wx wy wz`; `ah at ag` bend, turn and grip. Fins: `o` out, `l` light, two for each. Reactor: `core`,
/// `iris`. Eyes: `eL eR` on, `ew eh es` width, height, slant, `ec` closed in sleep, `lx ly` where they look. The visor's
/// light: `beam bw bl`. Tail: `ty tc`. Feet: place `fx fy fz`, turn `fr`, tip `fp`.
nonisolated struct Pose {
  // (Nothing but numbers of four bytes without a gap: the change from one state to the next goes over all of them.)
  var o = SIMD16<Float>(repeating: 1)
  var l = SIMD16<Float>(repeating: 0.75)
  private var tinted = V4(mint, 0)
  var hx: Float = 0, hy: Float = -0.06, hz: Float = 0
  var hp: Float = 0.14, hyaw: Float = 0, hr: Float = 0
  var bp: Float = 0.04, byaw: Float = 0
  var cp: Float = 0.1, cyaw: Float = 0, cr: Float = 0
  var np: Float = 0.12, nyaw: Float = 0, nr: Float = 0
  var p: Float = -0.22, yaw: Float = 0, r: Float = 0, jaw: Float = 0.05
  var axL: Float = 0.6, axR: Float = 0.6, ayL: Float = -0.13, ayR: Float = -0.13
  var azL: Float = 0.5, azR: Float = 0.5, awL: Float = 0, awR: Float = 0
  var wxL: Float = 0, wxR: Float = 0, wyL: Float = 1, wyR: Float = 1, wzL: Float = 1, wzR: Float = 1
  var ahL: Float = 0.15, ahR: Float = 0.15, atL: Float = 0, atR: Float = 0
  var agL: Float = 0.3, agR: Float = 0.3
  var core: Float = 0.85, iris: Float = 0.62
  var eL: Float = 1, eR: Float = 1, ew: Float = 0.44, eh: Float = 0.115, es: Float = 0.07,
    ec: Float = 0
  var lx: Float = 0, ly: Float = 0, beam: Float = 0, bw: Float = 0.8, bl: Float = 3
  var ty: Float = 0, tc: Float = 0, turn: Float = 0
  // The feet come last: they are not blended, but lifted to where they have to go.
  var fxL: Float = 0.46, fxR: Float = -0.46, fyL: Float = 0, fyR: Float = 0
  var fzL: Float = 0.2, fzR: Float = -0.14, frL: Float = 0.2, frR: Float = -0.24
  var fpL: Float = 0, fpR: Float = 0

  /// His light: mint, amber where he asks, coral where something is wrong.
  var tint: V3 {
    get { V3(tinted.x, tinted.y, tinted.z) }
    set { tinted = V4(newValue, 0) }
  }

  static let count = MemoryLayout<Pose>.offset(of: \Pose.fpR)! / 4 + 1
  static let feet = MemoryLayout<Pose>.offset(of: \Pose.fxL)! / 4

  /// The mean of the two numbers of a fin.
  static func fin(_ v: SIMD16<Float>, _ i: Int) -> Float { (v[i * 2] + v[i * 2 + 1]) / 2 }

  subscript(i: Int) -> Float {
    get { withUnsafeBytes(of: self) { $0.load(fromByteOffset: i * 4, as: Float.self) } }
    set {
      withUnsafeMutableBytes(of: &self) {
        $0.storeBytes(of: newValue, toByteOffset: i * 4, as: Float.self)
      }
    }
  }
}

/// A foot, as the code that lifts it needs it.
nonisolated struct FootAt {
  var x: Float
  var y: Float
  var z: Float
  var r: Float
  var p: Float
}

nonisolated enum Side: Int { case left, right }

nonisolated extension Pose {
  func foot(_ side: Side) -> FootAt {
    side == .left
      ? FootAt(x: fxL, y: fyL, z: fzL, r: frL, p: fpL)
      : FootAt(x: fxR, y: fyR, z: fzR, r: frR, p: fpR)
  }
  mutating func set(_ side: Side, _ f: FootAt) {
    if side == .left {
      (fxL, fyL, fzL, frL, fpL) = (f.x, f.y, f.z, f.r, f.p)
    } else {
      (fxR, fyR, fzR, frR, fpR) = (f.x, f.y, f.z, f.r, f.p)
    }
  }
}

// The web's mint (`mech/draw.ts`), and what it turns to.
nonisolated let mint = linear(0x4CF2C8)
nonisolated let amber = linear(0xF7B23E)
nonisolated let coral = linear(0xFF7466)

/// A colour as light: what is mixed and lit is not what a screen is given.
nonisolated func linear(_ hex: UInt32) -> V3 {
  func one(_ v: UInt32) -> Float {
    let c = Float(v & 255) / 255
    return c <= 0.04045 ? c / 12.92 : pow((c + 0.055) / 1.055, 2.4)
  }
  return V3(one(hex >> 16), one(hex >> 8), one(hex))
}
