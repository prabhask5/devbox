import CommonCrypto
import Foundation
import LocalAuthentication
import Observation
import Security
import Wire

/// The app's own lock: a passcode of this iPhone's, and Face ID before it. It knows nothing of the app and nothing of
/// the server; what it looks like is LockPage.swift's. Nothing here opens a connection or closes one.
///
/// The passcode is kept as a slow salted hash in the keychain, on this iPhone alone. It keeps other eyes out of an open
/// iPhone; it is not encryption.
@MainActor @Observable final class Lock {
  /// When it asks, in seconds away. Each cold start asks in any case.
  enum After: Int, CaseIterable, Codable, Sendable {
    case atOnce = 0
    case minute = 60
    case fiveMinutes = 300
    case hour = 3600
  }
  enum Looking: Equatable, Sendable {
    case no, looks, knew
    /// It did not know the face, was put away, or is not allowed: the keys are there.
    case failed
  }
  enum Answer: Equatable, Sendable { case right, wrong, rests }

  private struct Kept: Codable {
    var salt: Data
    var hash: Data
    var rounds: Int
    var digits: Int
    var face = false
    var after = After.fiveMinutes
    var tries = 0
    var rests: Date?
  }

  static let shortest = 6
  static let longest = 12
  /// Four wrong ones are free. The fifth costs 30 seconds, and each after it twice as long, an hour at most.
  nonisolated static let free = 4
  nonisolated static func rest(after tries: Int) -> TimeInterval {
    tries <= free ? 0 : min(30 * pow(2, Double(tries - free - 1)), 3600)
  }

  private(set) var isLocked: Bool
  private(set) var face = Looking.no
  /// A passcode is being looked at: a moment, for it is slow on purpose.
  private(set) var isLooking = false
  private var kept: Kept?

  @ObservationIgnored private let vault: any Vault
  @ObservationIgnored private let key: String
  @ObservationIgnored private let rounds: Int
  @ObservationIgnored private let biometry: any Biometry
  @ObservationIgnored private var left: ContinuousClock.Instant?

  /// That there is a lock, written down beside the keychain: where the keychain does not answer, the app stays shut.
  @ObservationIgnored private let marks: UserDefaults?

  init(
    in vault: any Vault, key: String = "lock", rounds: Int = 600_000,
    biometry: any Biometry = FaceID(), marks: UserDefaults? = nil
  ) {
    self.marks = marks
    self.vault = vault
    self.key = key
    self.rounds = rounds
    self.biometry = biometry
    let found = vault.data(for: key).flatMap { try? JSONDecoder().decode(Kept.self, from: $0) }
    kept = found
    isLocked = found != nil || marks?.bool(forKey: key) ?? false
  }
  /// The keychain did not answer as the app began: it is asked once more.
  private func readsAgain() {
    guard kept == nil, isLocked else { return }
    kept = vault.data(for: key).flatMap { try? JSONDecoder().decode(Kept.self, from: $0) }
  }

  var isOn: Bool { kept != nil }
  var usesFace: Bool { kept?.face ?? false }
  var after: After { kept?.after ?? .fiveMinutes }
  /// How many squares.
  var digits: Int { kept?.digits ?? Self.shortest }
  /// Until when no key is taken. Face ID goes on working.
  var rests: Date? { kept?.rests.flatMap { $0 > Date() ? $0 : nil } }
  /// Whether this iPhone has a face or a finger it knows.
  var hasFace: Bool { biometry.isThere }

  // MARK: Chosen and changed

  /// Switches the lock on, or changes its passcode. What was chosen beside it stays.
  func choose(_ code: String) async -> Bool {
    guard (Self.shortest...Self.longest).contains(code.count), code.allSatisfy(\.isNumber) else {
      return false
    }
    var salt = Data(count: 16)
    let made = salt.withUnsafeMutableBytes {
      SecRandomCopyBytes(kSecRandomDefault, $0.count, $0.baseAddress!)
    }
    guard made == errSecSuccess, let hash = await Self.hash(code, salt, rounds) else {
      return false
    }
    var new = Kept(salt: salt, hash: hash, rounds: rounds, digits: code.count)
    if let kept {
      new.face = kept.face
      new.after = kept.after
    }
    return keep(new)
  }
  /// iOS asks here for the first time. False when it was not allowed or did not know the face.
  func useFace(_ uses: Bool, why: String) async -> Bool {
    guard var new = kept else { return false }
    if uses {
      guard await looksOnce(why) else { return false }
    }
    new.face = uses
    return keep(new)
  }
  func ask(_ after: After) {
    guard var new = kept else { return }
    new.after = after
    keep(new)
  }
  /// For whoever has just shown who they are.
  func switchOff() {
    guard vault.set(nil, for: key) else { return }
    marks?.removeObject(forKey: key)
    kept = nil
    isLocked = false
    face = .no
  }

  // MARK: Away and back

  func goesAway() { if left == nil { left = .now } }
  /// Locked from the first frame that is seen, when it was long enough.
  func comesBack() {
    defer { left = nil }
    guard isOn, let left else { return }
    if ContinuousClock.now - left >= .seconds(after.rawValue) { close() }
  }
  func close() {
    guard isOn else { return }
    isLocked = true
    face = .no
  }
  /// The page is there: what was locked can be seen.
  func opened() {
    isLocked = false
    face = .no
  }

  // MARK: Who is it?

  /// Face ID, by itself as the lock comes and again with its key. It stays `knew` until `opened()`.
  func look(_ why: String) async {
    readsAgain()
    guard isOn, usesFace, face != .looks, face != .knew else { return }
    face = .looks
    let knew = await biometry.knows(why)
    guard face == .looks else { return }
    face = knew ? .knew : .failed
    if knew { forgive() }
  }
  /// The keys instead.
  func useKeys() { if face == .looks { face = .failed } }

  /// Whether it is the right one. It does not open by itself: the picture has its ending first.
  func enter(_ code: String) async -> Answer {
    readsAgain()
    guard let now = kept else { return isLocked ? .wrong : .right }
    guard rests == nil, !isLooking else { return .rests }
    isLooking = true
    defer { isLooking = false }
    let hash = await Self.hash(code, now.salt, now.rounds)
    guard var new = kept else { return .right }
    if let hash, Self.same(hash, new.hash) {
      forgive()
      return .right
    }
    new.tries += 1
    let rest = Self.rest(after: new.tries)
    new.rests = rest > 0 ? Date().addingTimeInterval(rest) : nil
    keep(new)
    return rest > 0 ? .rests : .wrong
  }

  /// Before the lock is switched off or its passcode changed, in Settings: Face ID alone, if it is used.
  func knows(_ why: String) async -> Bool {
    guard usesFace else { return false }
    return await looksOnce(why)
  }

  private func looksOnce(_ why: String) async -> Bool {
    // (`looks` keeps the cover away that the app wears in the switcher: iOS takes the front while it asks)
    face = .looks
    defer { face = .no }
    return await biometry.knows(why)
  }
  private func forgive() {
    guard var new = kept, new.tries > 0 || new.rests != nil else { return }
    new.tries = 0
    new.rests = nil
    keep(new)
  }
  @discardableResult private func keep(_ new: Kept) -> Bool {
    guard let data = try? JSONEncoder().encode(new), vault.set(data, for: key) else { return false }
    marks?.set(true, forKey: key)
    kept = new
    return true
  }

  // MARK: The hash

  @concurrent nonisolated private static func hash(_ code: String, _ salt: Data, _ rounds: Int)
    async
    -> Data?
  {
    var out = [UInt8](repeating: 0, count: 32)
    let salt = [UInt8](salt)
    let done = CCKeyDerivationPBKDF(
      CCPBKDFAlgorithm(kCCPBKDF2), code, code.utf8.count, salt, salt.count,
      CCPseudoRandomAlgorithm(kCCPRFHmacAlgSHA256), UInt32(rounds), &out, out.count)
    return done == kCCSuccess ? Data(out) : nil
  }
  nonisolated private static func same(_ a: Data, _ b: Data) -> Bool {
    a.count == b.count && zip(a, b).reduce(UInt8(0)) { $0 | ($1.0 ^ $1.1) } == 0
  }
}

/// A face or a finger, or what a test puts in its place.
protocol Biometry: Sendable {
  @MainActor var isThere: Bool { get }
  @MainActor func knows(_ why: String) async -> Bool
}

struct FaceID: Biometry {
  nonisolated init() {}
  var isThere: Bool {
    LAContext().canEvaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, error: nil)
  }
  func knows(_ why: String) async -> Bool {
    let context = LAContext()
    // (no "Enter Password" of iOS: the app has keys of its own)
    context.localizedFallbackTitle = ""
    return
      (try? await context.evaluatePolicy(
        .deviceOwnerAuthenticationWithBiometrics, localizedReason: why)) ?? false
  }
}
