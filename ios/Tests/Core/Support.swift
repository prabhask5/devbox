import Foundation
import Synchronization
import Wire

@testable import Core

final class Pocket: Vault {
  private let all = Mutex<[String: Data]>([:])
  /// The iPhone refuses to keep anything.
  let isFull: Bool
  init(isFull: Bool = false) { self.isFull = isFull }
  func data(for key: String) -> Data? { all.withLock { $0[key] } }
  func set(_ data: Data?, for key: String) -> Bool {
    if isFull, data != nil { return false }
    all.withLock { $0[key] = data }
    return true
  }
}

/// Waits for what another task does, and gives up after ten seconds.
@MainActor func eventually(_ holds: @MainActor () async -> Bool) async -> Bool {
  for _ in 0..<1000 {
    if await holds() { return true }
    try? await Task.sleep(for: .milliseconds(10))
  }
  return false
}

struct NotSo: Error {}

/// The app's side of an invented server, with everything quicker.
@MainActor final class Hand {
  let world: World
  let devrex: DevRex
  let vault: Pocket
  let folder: URL
  var news: [DevRex.News] = []
  private var pages: [Task<Void, Never>] = []

  static func pace() -> DevRex.Pace {
    var it = DevRex.Pace()
    it.old = .milliseconds(150)
    it.nothing = .milliseconds(300)
    it.write = .milliseconds(20)
    it.load = .milliseconds(50)
    it.limits.read = .seconds(2)
    it.limits.act = .seconds(2)
    it.live.first = .milliseconds(20)
    it.live.longest = .milliseconds(100)
    it.live.lookWithout = .milliseconds(100)
    it.line.first = .milliseconds(20)
    it.line.longest = .milliseconds(100)
    it.line.size = .milliseconds(20)
    it.line.away = .milliseconds(50)
    return it
  }

  init(_ world: World, vault: Pocket = Pocket(), folder: URL? = nil) {
    self.world = world
    self.vault = vault
    self.folder =
      folder ?? FileManager.default.temporaryDirectory.appendingPathComponent("devrex-\(UUID())")
    devrex = DevRex(
      transport: world, sockets: world, vault: vault, folder: self.folder, pace: Self.pace())
    devrex.onNews = { [weak self] in self?.news.append($0) }
  }

  static func connected(_ scene: World.Scene = .home) async throws -> Hand {
    let it = Hand(World(scene, pace: 0.05))
    try await it.connect()
    return it
  }
  func connect() async throws {
    Account(address: try Address(typed: World.address), token: World.token).keep(in: vault)
    await devrex.start()
    guard
      await eventually({
        self.devrex.stage == .open && self.devrex.about != nil && self.devrex.sessions != nil
          && self.devrex.settings != nil && self.devrex.reach == .fine
      })
    else { throw NotSo() }
  }
  /// A page that is open until the test ends.
  func look(_ topic: Topic) { pages.append(Task { await devrex.look(topic) }) }
  func opens(_ chat: ChatLine) -> Task<Void, Never> {
    let it = Task { await chat.run() }
    pages.append(it)
    return it
  }
  func count(_ asked: String) async -> Int { await world.asked.count { $0 == asked } }
  deinit { for page in pages { page.cancel() } }
}
