import Metal
import QuartzCore
import UIKit

/// What all pictures of him share: the phone's graphics, his body, and the things he uses. Made once, away from the main
/// thread.
@MainActor
final class RexStage {
  static let shared = RexStage()

  let device: any MTLDevice
  let queue: any MTLCommandQueue
  private let solid: any MTLRenderPipelineState
  private let clear: any MTLRenderPipelineState
  private let ground: any MTLRenderPipelineState
  private let specks: any MTLRenderPipelineState
  private let shadow: any MTLRenderPipelineState
  private let writes: any MTLDepthStencilState
  private let reads: any MTLDepthStencilState
  private let edge: any MTLSamplerState
  private let map: any MTLTexture

  /// A tree that is on the graphics' side.
  final class Ready {
    let model: Tree
    let corners: any MTLBuffer
    init(_ model: Tree, _ corners: any MTLBuffer) { (self.model, self.corners) = (model, corners) }
  }
  private(set) var body: Ready?
  private var things: [Thing: Ready] = [:]
  private var asked: Set<Thing> = []
  private var loading: Task<Void, Never>?

  static let format = MTLPixelFormat.bgra8Unorm
  static let depth = MTLPixelFormat.depth32Float
  static let samples = 4
  /// Slots for him and one thing.
  static let slots = 320

  private init?() {
    guard let device = MTLCreateSystemDefaultDevice(), let queue = device.makeCommandQueue(),
      let library = device.makeDefaultLibrary()
    else { return nil }
    (self.device, self.queue) = (device, queue)

    func pipe(_ vertex: String, _ fragment: String?, clear: Bool) -> (any MTLRenderPipelineState)? {
      let d = MTLRenderPipelineDescriptor()
      d.vertexFunction = library.makeFunction(name: vertex)
      d.fragmentFunction = fragment.flatMap { library.makeFunction(name: $0) }
      d.depthAttachmentPixelFormat = RexStage.depth
      if fragment != nil {
        d.rasterSampleCount = RexStage.samples
        let c = d.colorAttachments[0]
        c?.pixelFormat = RexStage.format
        c?.isBlendingEnabled = clear
        c?.sourceRGBBlendFactor = .one
        c?.sourceAlphaBlendFactor = .one
        c?.destinationRGBBlendFactor = .oneMinusSourceAlpha
        c?.destinationAlphaBlendFactor = .oneMinusSourceAlpha
      }
      return try? device.makeRenderPipelineState(descriptor: d)
    }
    func depth(_ writes: Bool) -> (any MTLDepthStencilState)? {
      let d = MTLDepthStencilDescriptor()
      d.depthCompareFunction = .less
      d.isDepthWriteEnabled = writes
      return device.makeDepthStencilState(descriptor: d)
    }
    let s = MTLSamplerDescriptor()
    (s.minFilter, s.magFilter, s.compareFunction) = (.linear, .linear, .lessEqual)
    let t = MTLTextureDescriptor.texture2DDescriptor(
      pixelFormat: RexStage.depth, width: 1024, height: 1024, mipmapped: false)
    (t.usage, t.storageMode) = ([.renderTarget, .shaderRead], .private)
    guard let solid = pipe("rexCorner", "rexSolid", clear: false),
      let clear = pipe("rexCorner", "rexClear", clear: true),
      let ground = pipe("rexGround", "rexFloor", clear: true),
      let specks = pipe("rexSpeck", "rexSpeckLight", clear: true),
      let shadow = pipe("rexShadow", nil, clear: false), let writes = depth(true),
      let reads = depth(false), let edge = device.makeSamplerState(descriptor: s),
      let map = device.makeTexture(descriptor: t)
    else { return nil }
    (self.solid, self.clear, self.ground, self.specks) = (solid, clear, ground, specks)
    (self.shadow, self.writes, self.reads, self.edge, self.map) = (shadow, writes, reads, edge, map)
  }

  /// Makes him. Asked for by the opening, and by every picture of him.
  func warm() async {
    if loading == nil {
      loading = Task {
        let made = await Task.detached(priority: .userInitiated) { Made(RexBody()) }.value
        body = ready(made.model)
      }
    }
    await loading?.value
  }
  /// A tree that only its maker knew goes over to the main thread.
  private nonisolated struct Made: @unchecked Sendable {
    let model: Tree
    init(_ model: Tree) { self.model = model }
  }

  private func ready(_ model: Tree) -> Ready? {
    let corners = model.corners.withUnsafeBytes { all in
      all.baseAddress.flatMap { device.makeBuffer(bytes: $0, length: all.count) }
    }
    return corners.map { Ready(model, $0) }
  }

  /// The thing of a scene, when it is made. Until then he stands there alone.
  func thing(_ thing: Thing) -> Ready? {
    if let there = things[thing] { return there }
    if asked.insert(thing).inserted {
      Task {
        let made = await Task.detached(priority: .userInitiated) { Made(Prop.make(thing)) }.value
        things[thing] = ready(made.model)
      }
    }
    return nil
  }
  func bring(_ thing: Thing) async {
    while self.thing(thing) == nil { try? await Task.sleep(for: .milliseconds(20)) }
  }

  /// Draws him as `life` is now. `slots` and `flying` belong to the picture alone until it is drawn.
  func draw(
    _ life: Life, _ look: Air.Look, film: Bool, into pass: MTLRenderPassDescriptor,
    with buffer: any MTLCommandBuffer, slots: any MTLBuffer, flying: any MTLBuffer
  ) {
    guard let him = body, let body = him.model as? RexBody else { return }
    var look = look
    if film {
      life.stand(seen: 0)
      FilmPath.look(&look, life.t, body)
    }
    life.stand(seen: atan2(look.from.x, look.from.z - RexBody.back - 0.3))
    let all = slots.contents().bindMemory(to: Slot.self, capacity: RexStage.slots)
    him.model.write(to: all)
    var thing: Ready?
    if let needs = RexState.habits[life.state]?.thing, let there = self.thing(needs),
      him.model.parts.count + there.model.parts.count <= RexStage.slots
    {
      (there.model as? Prop)?.stand(life, body)
      look.flash = (there.model as? Prop)?.flash ?? 0
      there.model.write(to: all + him.model.parts.count)
      thing = there
    }
    let n = Speck.write(
      life, body, to: flying.contents().bindMemory(to: Speck.self, capacity: Speck.most))
    var air = Air(look, life, body.lights)
    let second = him.model.parts.count * MemoryLayout<Slot>.stride

    let cast = MTLRenderPassDescriptor()
    cast.depthAttachment.texture = map
    (cast.depthAttachment.loadAction, cast.depthAttachment.storeAction) = (.clear, .store)
    cast.depthAttachment.clearDepth = 1
    if let to = buffer.makeRenderCommandEncoder(descriptor: cast) {
      to.setRenderPipelineState(shadow)
      to.setDepthStencilState(writes)
      to.setDepthBias(0.5, slopeScale: 1.5, clamp: 0.01)
      to.setVertexBytes(&air, length: MemoryLayout<Air>.stride, index: 2)
      to.setVertexBuffer(slots, offset: 0, index: 1)
      to.setVertexBuffer(him.corners, offset: 0, index: 0)
      to.drawPrimitives(type: .triangle, vertexStart: 0, vertexCount: him.model.casting)
      if let thing, thing.model.casting > 0 {
        to.setVertexBufferOffset(second, index: 1)
        to.setVertexBuffer(thing.corners, offset: 0, index: 0)
        to.drawPrimitives(type: .triangle, vertexStart: 0, vertexCount: thing.model.casting)
      }
      to.endEncoding()
    }

    guard let to = buffer.makeRenderCommandEncoder(descriptor: pass) else { return }
    to.setVertexBytes(&air, length: MemoryLayout<Air>.stride, index: 2)
    to.setFragmentBytes(&air, length: MemoryLayout<Air>.stride, index: 2)
    to.setFragmentTexture(map, index: 0)
    to.setFragmentSamplerState(edge, index: 0)
    if look.floor > 0 {
      to.setDepthStencilState(reads)
      to.setRenderPipelineState(ground)
      to.drawPrimitives(type: .triangle, vertexStart: 0, vertexCount: 6)
    }
    func draw(_ part: Ready, _ offset: Int, clear: Bool) {
      let from = clear ? part.model.solid : 0
      let count = clear ? part.model.corners.count - from : part.model.solid
      guard count > 0 else { return }
      to.setVertexBuffer(part.corners, offset: 0, index: 0)
      to.setVertexBuffer(slots, offset: offset, index: 1)
      to.drawPrimitives(type: .triangle, vertexStart: from, vertexCount: count)
    }
    to.setDepthStencilState(writes)
    to.setRenderPipelineState(solid)
    draw(him, 0, clear: false)
    if let thing { draw(thing, second, clear: false) }
    to.setDepthStencilState(reads)
    to.setRenderPipelineState(clear)
    draw(him, 0, clear: true)
    if let thing { draw(thing, second, clear: true) }
    if n > 0 {
      to.setRenderPipelineState(specks)
      to.setVertexBuffer(flying, offset: 0, index: 0)
      to.drawPrimitives(type: .triangle, vertexStart: 0, vertexCount: 6, instanceCount: n)
    }
    to.endEncoding()
  }

  /// A place to draw to that only lives while it is drawn.
  func sheet(_ format: MTLPixelFormat, _ w: Int, _ h: Int) -> (any MTLTexture)? {
    let d = MTLTextureDescriptor.texture2DDescriptor(
      pixelFormat: format, width: w, height: h, mipmapped: false)
    (d.textureType, d.sampleCount, d.usage) = (.type2DMultisample, RexStage.samples, .renderTarget)
    #if targetEnvironment(simulator)
      d.storageMode = .private
    #else
      d.storageMode = .memoryless
    #endif
    return device.makeTexture(descriptor: d)
  }
  func pass(
    _ colour: any MTLTexture, _ depth: any MTLTexture, onto: any MTLTexture
  ) -> MTLRenderPassDescriptor {
    let p = MTLRenderPassDescriptor()
    p.colorAttachments[0].texture = colour
    p.colorAttachments[0].resolveTexture = onto
    p.colorAttachments[0].loadAction = .clear
    p.colorAttachments[0].storeAction = .multisampleResolve
    p.colorAttachments[0].clearColor = MTLClearColor(red: 0, green: 0, blue: 0, alpha: 0)
    p.depthAttachment.texture = depth
    (p.depthAttachment.loadAction, p.depthAttachment.storeAction) = (.clear, .dontCare)
    p.depthAttachment.clearDepth = 1
    return p
  }
}
