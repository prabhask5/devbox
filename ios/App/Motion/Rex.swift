import Metal
import SwiftUI

/// The mascot, alive. He fills the frame he is given, is clear around himself, and costs nothing while he is not seen.
///
///     Rex(.watch, cam: .perch)
///     Rex(.boot, cam: .ring, u: (phase + part) / 5)
///     Rex(.keys, cam: .perch, at: place, presses: digits.count)
struct Rex: View {
  let state: RexState
  let cam: RexCam
  /// 0 to 1: how far `boot` or `down` is. Without it they run by their own time.
  let u: Double?
  /// Where `keys` looks: x from -1 to 1 (right), y from -1 to 1 (up).
  let at: CGPoint?
  /// He nods at each new one.
  let presses: Int
  /// The ground under him, with his shadow.
  let floor: Bool
  /// A finger turns him round.
  let turns: Bool
  /// His feet, clangs and sparks are felt and heard.
  let feels: Bool
  /// What he went on to by himself: `ready` ends in `watch`.
  let onNext: ((RexState) -> Void)?

  init(
    _ state: RexState, cam: RexCam = .hero, u: Double? = nil, at: CGPoint? = nil, presses: Int = 0,
    floor: Bool = true, turns: Bool = false, feels: Bool = false,
    onNext: ((RexState) -> Void)? = nil
  ) {
    (self.state, self.cam, self.u, self.at) = (state, cam, u, at)
    (self.presses, self.floor, self.turns, self.feels) = (presses, floor, turns, feels)
    self.onNext = onNext
  }

  @Environment(\.colorScheme) private var scheme
  @Environment(\.accessibilityReduceMotion) private var still

  var body: some View {
    Window(rex: self, isDay: scheme == .light, isStill: still).accessibilityHidden(true)
  }

  private struct Window: UIViewRepresentable {
    let rex: Rex
    let isDay: Bool
    let isStill: Bool

    func makeUIView(context: Context) -> RexCanvas {
      let canvas = RexCanvas(rex.state)
      canvas.press(rex.presses)
      return canvas
    }
    func updateUIView(_ canvas: RexCanvas, context: Context) {
      canvas.cam = rex.cam
      canvas.hasFloor = rex.floor
      canvas.feels = rex.feels
      canvas.onNext = rex.onNext
      canvas.isDay = isDay
      canvas.isStill = isStill
      var given = Acts.Given()
      given.u = rex.u.map(Float.init)
      given.x = rex.at.map { Float($0.x) }
      given.y = rex.at.map { Float($0.y) }
      canvas.given = given
      canvas.press(rex.presses)
      canvas.turns(rex.turns)
      canvas.go(to: rex.state)
    }
    func sizeThatFits(_ size: ProposedViewSize, uiView: RexCanvas, context: Context) -> CGSize? {
      size.replacingUnspecifiedDimensions(by: CGSize(width: 200, height: 160))
    }
  }
}

/// A still picture of him, for a widget, the island or the Lock Screen: they have no time for the model.
enum RexPicture {
  static func image(
    _ state: RexState, cam: RexCam = .bust, size: CGSize, scale: CGFloat = 3, night: Bool = true,
    u: Double? = nil
  ) async -> UIImage? {
    guard let stage = RexStage.shared else { return nil }
    await stage.warm()
    if let thing = RexState.habits[state]?.thing { await stage.bring(thing) }
    guard let body = stage.body?.model as? RexBody else { return nil }
    let life = Life(state, body: body)
    life.given.u = u.map(Float.init)
    life.rest()
    let (w, h) = (Int(size.width * scale), Int(size.height * scale))
    let d = MTLTextureDescriptor.texture2DDescriptor(
      pixelFormat: RexStage.format, width: w, height: h, mipmapped: false)
    (d.usage, d.storageMode) = (.renderTarget, .shared)
    guard w > 0, h > 0, let picture = stage.device.makeTexture(descriptor: d),
      let colour = stage.sheet(RexStage.format, w, h),
      let depth = stage.sheet(RexStage.depth, w, h),
      let slots = stage.device.makeBuffer(length: RexStage.slots * MemoryLayout<Slot>.stride),
      let flying = stage.device.makeBuffer(length: Speck.most * MemoryLayout<Speck>.stride),
      let buffer = stage.queue.makeCommandBuffer()
    else { return nil }
    let view = cam.meant(for: state).view
    let look = Air.Look(
      from: view.from, at: view.at, angle: view.angle, aspect: Float(w) / Float(h), day: !night,
      floor: 0)
    stage.draw(
      life, look, film: false, into: stage.pass(colour, depth, onto: picture), with: buffer,
      slots: slots, flying: flying)
    await withCheckedContinuation { (go: CheckedContinuation<Void, Never>) in
      buffer.addCompletedHandler { @Sendable _ in go.resume() }
      buffer.commit()
    }
    var bytes = [UInt8](repeating: 0, count: w * h * 4)
    picture.getBytes(
      &bytes, bytesPerRow: w * 4, from: MTLRegionMake2D(0, 0, w, h), mipmapLevel: 0)
    let info =
      CGImageAlphaInfo.premultipliedFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue
    guard let data = CGDataProvider(data: Data(bytes) as CFData),
      let space = CGColorSpace(name: CGColorSpace.sRGB),
      let image = CGImage(
        width: w, height: h, bitsPerComponent: 8, bitsPerPixel: 32, bytesPerRow: w * 4,
        space: space, bitmapInfo: CGBitmapInfo(rawValue: info), provider: data, decode: nil,
        shouldInterpolate: true, intent: .defaultIntent)
    else { return nil }
    return UIImage(cgImage: image, scale: scale, orientation: .up)
  }
}
