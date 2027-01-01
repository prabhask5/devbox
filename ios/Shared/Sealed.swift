import CryptoKit
import Foundation
import Standards

/// What the app keeps for its notifications, in the keychain it shares with the notification service: a key of its own,
/// the addresses it was given, and for whom they are.
nonisolated struct Kept: Codable, Sendable {
  var key: Data
  var auth: Data
  var sender = ""
  var endpoints: [String: String] = [:]

  private static let name = "ringer"
  static var all: Kept? { Standards.shared.value(Kept.self, for: name) }
  @discardableResult func keeps() -> Bool { Standards.shared.set(self, for: Self.name) }
  static func forgets() { _ = Standards.shared.set(Data?.none, for: name) }
}

/// A sealed notification (RFC 8291), opened with the app's own key.
nonisolated enum Sealed {
  struct NotForUs: Error {}

  static func open(_ sealed: Data, key: Data, auth: Data) throws -> Data {
    let all = [UInt8](sealed)
    guard all.count > 16 + 4 + 1 + 65 + 16, all[20] == 65 else { throw NotForUs() }
    let salt = Data(all[0..<16])
    let sender = Data(all[21..<86])
    let body = Data(all[86...])
    let mine = try P256.KeyAgreement.PrivateKey(rawRepresentation: key)
    let its = try P256.KeyAgreement.PublicKey(x963Representation: sender)
    let secret = try mine.sharedSecretFromKeyAgreement(with: its)
    let first = secret.hkdfDerivedSymmetricKey(
      using: SHA256.self, salt: auth,
      sharedInfo: Data("WebPush: info\0".utf8) + mine.publicKey.x963Representation + sender,
      outputByteCount: 32)
    func made(_ info: String, _ count: Int) -> SymmetricKey {
      HKDF<SHA256>.deriveKey(
        inputKeyMaterial: first, salt: salt, info: Data(info.utf8), outputByteCount: count)
    }
    let nonce = made("Content-Encoding: nonce\0", 12).withUnsafeBytes { Data($0) }
    let box = try AES.GCM.SealedBox(
      nonce: AES.GCM.Nonce(data: nonce), ciphertext: body.dropLast(16), tag: body.suffix(16))
    var text = try AES.GCM.open(box, using: made("Content-Encoding: aes128gcm\0", 16))
    while text.last == 0 { text.removeLast() }
    guard text.popLast() == 2 else { throw NotForUs() }
    return text
  }
}

nonisolated extension Data {
  /// base64url, without its end.
  var url64: String {
    base64EncodedString().replacing("+", with: "-").replacing("/", with: "_").replacing(
      "=", with: "")
  }
  init?(url64 text: String) {
    var all = text.replacing("-", with: "+").replacing("_", with: "/")
    while all.count % 4 != 0 { all += "=" }
    self.init(base64Encoded: all)
  }
}
