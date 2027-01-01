import Metal
import QuartzCore
import UIKit

/// The picture he is drawn into. It stands still while nobody sees it: out of the window, scrolled away, or the app in
/// the background.
final class RexCanvas: UIView {
  override static var layerClass: AnyClass { CAMetalLayer.self }
  private var metal: CAMetalLayer? { layer as? CAMetalLayer }

  private(set) var life: Life?
  private var link: CADisplayLink?
  private var last: CFTimeInterval = 0
  private var asked: RexState
  private var presses = 0
  private var tapped: CFTimeInterval = -1
  private var orbit = (x: Float(0), y: Float(0))
  private var held = (x: Float(0), y: Float(0))
  private var frames: [(slots: any MTLBuffer, flying: any MTLBuffer)] = []
  private var turn = 0
  /// Pictures that are still being drawn.
  private var open = 0
  private var sheets: (colour: any MTLTexture, depth: any MTLTexture)?
  private var drawn: CGSize = .zero
  private var isStale = true

  var cam = RexCam.hero { didSet { if cam != oldValue { isStale = true } } }
  var hasFloor = true
  var feels = false
  var given = Acts.Given() { didSet { isStale = true } }
  var isDay = false { didSet { if isDay != oldValue { isStale = true } } }
  /// Reduce Motion: one posture for each state.
  var isStill = false { didSet { if isStill != oldValue { isStale = true } } }
  var onNext: ((RexState) -> Void)?
  /// The opening: its own camera, and its time after each picture.
  var onTime: ((Float) -> Void)?
  let isFilm: Bool

  init(_ state: RexState, film: Bool = false) {
    (asked, isFilm) = (state, film)
    super.init(frame: .zero)
    isOpaque = false
    backgroundColor = .clear
    isUserInteractionEnabled = false
    isAccessibilityElement = false
    guard let stage = Stage.shared, let metal else { return }
    metal.device = stage.device
    metal.pixelFormat = Stage.format
    metal.isOpaque = false
    metal.colorspace = CGColorSpace(name: CGColorSpace.sRGB)
    metal.maximumDrawableCount = 3
    metal.allowsNextDrawableTimeout = true
    for _ in 0..<3 {
      guard
        let slots = stage.device.makeBuffer(length: Stage.slots * MemoryLayout<Slot>.stride),
        let flying = stage.device.makeBuffer(length: Speck.most * MemoryLayout<Speck>.stride)
      else { return }
      frames.append((slots, flying))
    }
    Task { [weak self] in
      await stage.warm()
      self?.begin()
    }
  }
  @available(*, unavailable)
  required init?(coder: NSCoder) { nil }

  private func begin() {
    guard life == nil, let body = Stage.shared?.body?.model as? Body else { return }
    let life = Life(asked, body: body, age: isFilm ? 0 : Float.random(in: 0..<3))
    life.onMoment = { [weak self] in self?.felt($0) }
    life.onNext = { [weak self] in self?.onNext?($0) }
    self.life = life
    isStale = true
    look()
  }

  func go(to state: RexState) {
    guard state != asked else { return }
    asked = state
    isStale = true
    life?.go(to: state)
  }
  func press(_ count: Int) {
    if count > presses { tapped = CACurrentMediaTime() }
    presses = count
  }

  // MARK: - when it is seen

  override func didMoveToWindow() {
    super.didMoveToWindow()
    look()
  }
  override func layoutSubviews() {
    super.layoutSubviews()
    guard let metal else { return }
    // (A small one is not drawn finer than the eye sees on a thing that moves.)
    let scale = min(traitCollection.displayScale, max(bounds.width, bounds.height) < 120 ? 2 : 2.5)
    let size = CGSize(
      width: max(1, (bounds.width * scale).rounded()), height: max(1, (bounds.height * scale).rounded()))
    guard size != drawn, bounds.width > 0, bounds.height > 0 else { return }
    drawn = size
    metal.contentsScale = scale
    metal.drawableSize = size
    sheets = nil
    isStale = true
  }

  private func look() {
    guard window != nil, life != nil else {
      link?.invalidate()
      link = nil
      return
    }
    guard link == nil else { return }
    let link = CADisplayLink(target: Ticker(self), selector: #selector(Ticker.tick(_:)))
    link.add(to: .main, forMode: .common)
    (self.link, last) = (link, 0)
  }
  /// (The link holds on to what it calls: this one holds on to nothing.)
  private final class Ticker: NSObject {
    weak var canvas: RexCanvas?
    init(_ canvas: RexCanvas) { self.canvas = canvas }
    @objc func tick(_ link: CADisplayLink) {
      guard let canvas else { return link.invalidate() }
      canvas.tick(link)
    }
  }

  private var isSeen: Bool {
    guard let window, !isHidden, UIApplication.shared.applicationState != .background else {
      return false
    }
    return convert(bounds, to: nil).insetBy(dx: -20, dy: -20).intersects(window.bounds)
  }

  private func tick(_ link: CADisplayLink) {
    let low = ProcessInfo.processInfo.isLowPowerModeEnabled
    let most: Float = low && !isFilm ? 30 : isFilm ? 120 : 60
    let rate = CAFrameRateRange(minimum: min(30, most), maximum: most, preferred: most)
    if link.preferredFrameRateRange != rate { link.preferredFrameRateRange = rate }
    guard let life, isSeen else {
      last = 0
      return
    }
    guard open < 3 else { return }
    if isStill && !isFilm {
      guard isStale else { return }
      // (His thing may still be on its way: then once more when it is there.)
      let waits = RexState.habits[life.state]?.thing.map { Stage.shared?.thing($0) == nil } ?? false
      life.given = given
      life.rest()
      draw(life)
      isStale = waits
      return
    }
    // A phone that is busy drops a picture: he waits for it, and does not leap.
    var dt = last == 0 ? 1 / 60 : Float(min(0.05, link.timestamp - last))
    last = link.timestamp
    given.tap = Float(max(0, 1 - (CACurrentMediaTime() - tapped) / 0.22))
    life.given = given
    while dt > 0 {
      life.step(min(dt, 1 / 30))
      dt -= 1 / 30
    }
    draw(life)
    onTime?(life.t)
  }

  private func draw(_ life: Life) {
    guard let stage = Stage.shared, let metal, drawn.width > 1, !frames.isEmpty else { return }
    if sheets == nil {
      guard let c = stage.sheet(Stage.format, Int(drawn.width), Int(drawn.height)),
        let d = stage.sheet(Stage.depth, Int(drawn.width), Int(drawn.height))
      else { return }
      sheets = (c, d)
    }
    guard let sheets, let drawable = metal.nextDrawable(),
      let buffer = stage.queue.makeCommandBuffer()
    else { return }
    let view = cam.meant(for: life.state).view
    var look = Air.Look(
      from: view.from, at: view.at, angle: view.angle,
      aspect: Float(drawn.width / drawn.height), day: isDay, floor: hasFloor ? 1 : 0)
    if orbit.x != 0 || orbit.y != 0 {
      let d = Turn(orbit.x, about: V3(0, 1, 0)) * (look.from - look.at)
      look.from = look.at + d + V3(0, orbit.y * 6, 0)
    }
    let frame = frames[turn]
    turn = (turn + 1) % frames.count
    stage.draw(
      life, look, film: isFilm, into: stage.pass(sheets.colour, sheets.depth, onto: drawable.texture),
      with: buffer, slots: frame.slots, flying: frame.flying)
    open += 1
    buffer.addCompletedHandler { [weak self] _ in
      Task { @MainActor in self?.open -= 1 }
    }
    buffer.present(drawable)
    buffer.commit()
  }

  private func felt(_ m: Moment) {
    guard feels else { return }
    switch m.kind {
    case .foot: m.hard >= 0.6 ? Feel.play(.thud, .footfall) : Feel.play(.tap)
    case .knock: Feel.play(.tap, .knock)
    case .clang: Feel.play(.success, .clang)
    case .spark: Feel.play(.error, .spark)
    case .tick: Feel.play(.tick, .notch)
    case .steam: Feel.play(.steam)
    }
  }

  // MARK: - turned by a finger

  func turns(_ on: Bool) {
    guard on != isUserInteractionEnabled else { return }
    isUserInteractionEnabled = on
    if on && (gestureRecognizers ?? []).isEmpty {
      let pan = UIPanGestureRecognizer(target: self, action: #selector(pan(_:)))
      pan.delegate = self
      addGestureRecognizer(pan)
    }
  }
  @objc private func pan(_ pan: UIPanGestureRecognizer) {
    if pan.state == .began { held = orbit }
    let way = pan.translation(in: self)
    orbit = (held.x + Float(way.x) * 0.009, clamp(held.y + Float(way.y) * 0.004, -0.25, 0.7))
    isStale = true
  }
}

extension RexCanvas: UIGestureRecognizerDelegate {
  /// Up and down is the page's own.
  override func gestureRecognizerShouldBegin(_ g: UIGestureRecognizer) -> Bool {
    guard let pan = g as? UIPanGestureRecognizer else { return true }
    let speed = pan.velocity(in: self)
    return abs(speed.x) > abs(speed.y)
  }
}
