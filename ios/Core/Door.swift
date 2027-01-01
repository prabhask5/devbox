import Foundation
import Wire

#if canImport(FoundationNetworking)
  import FoundationNetworking
#endif

/// *Connect*: whether an address is a DevRex's, and whether it knows the token. What is wrong is said in a sentence for
/// under the field. Nothing is kept until `DevRex.enter`.
public struct Door: Sendable {
  /// A DevRex that answered.
  public struct Found: Sendable, Equatable {
    public let address: Address
    public let about: About
  }
  /// Why it does not go on, as it is shown.
  public struct No: Error, Equatable, Sendable {
    public let words: String
    /// It is the token's field that it stands under.
    public var isToken = false
  }

  private let transport: any Transport
  private let limits: Connection.Limits

  public init(
    transport: any Transport = Network(), limits: Connection.Limits = DevRex.Pace().limits
  ) {
    self.transport = transport
    self.limits = limits
  }

  /// As the address' field is left. The token is not asked for yet, so a wrong address never sees it.
  public func look(at typed: String) async throws(No) -> Found {
    let address: Address
    do throws(Address.Wrong) { address = try Address(typed: typed) } catch {
      throw No(
        words: error == .notSafe ? "It has to begin with https." : "That is no address.")
    }
    // (whether a page, a redirect or another app answers is told apart, which no `Trouble` does)
    var request = URLRequest(url: address.url("instance"))
    request.setValue("application/json", forHTTPHeaderField: "Accept")
    let reply: Reply
    do {
      reply = try await first(within: limits.read) { [request] in
        try await transport.answer(request)
      }
    } catch {
      throw Self.gone(error)
    }
    let it = JSON(parsing: reply.body)
    if let it, it.object != nil {
      guard reply.status == 200, it.text("name")?.lowercased() == "devrex", let about = About(it)
      else { throw No(words: Self.none) }
      guard (it.whole("api_version") ?? 1) <= 1 else {
        throw No(words: "This DevRex is newer than the app. Update the app.")
      }
      // (without a passcode there can't be a token: the page for it says what to do)
      return Found(address: address, about: about)
    }
    switch reply.status {
    case 200, 300..<400, 401, 403:
      throw No(words: Self.gate)
    case 500...: throw No(words: Self.none)
    default: throw No(words: Self.none)
    }
  }

  /// As the token is typed or pasted: what is wrong with it already, or nil.
  public static func wrong(token typed: String) -> String? {
    let text = typed.trimmingCharacters(in: .whitespacesAndNewlines)
    if text.isEmpty || "dr_".hasPrefix(text) || "bearer ".hasPrefix(text.lowercased()) {
      return nil
    }
    return Account.token(typed: text, begins: "dr_") == nil ? beginning : nil
  }
  private static let beginning = "That is not a token of DevRex. They begin with dr_."
  private static let none = "No DevRex answers there."
  private static let gate = "Something in front of DevRex answers instead. Leave /api open there."

  /// *Connect*. What comes back goes to `DevRex.enter`.
  public func ask(_ found: Found, token typed: String) async throws(No) -> Account {
    guard let token = Account.token(typed: typed, begins: "dr_") else {
      throw No(words: Self.beginning, isToken: true)
    }
    let one = Connection(
      address: found.address, token: token, transport: transport, limits: limits)
    do throws(Trouble) {
      let body = try await one.read("settings", etag: nil)?.body
      guard body.flatMap({ JSON(parsing: $0) }).flatMap(ServerSettings.init) != nil else {
        throw .notUnderstood
      }
      return Account(address: found.address, token: token)
    } catch {
      switch error {
      case .signedOut: throw No(words: "DevRex doesn’t know this token.", isToken: true)
      case .noSignal: throw No(words: "No signal.")
      case .gate:
        throw No(words: Self.gate)
      case .wait(_, let no), .refused(let no):
        throw No(words: no.message.isEmpty ? Self.none : no.message)
      case .notUnderstood: throw No(words: Self.none)
      case .notAnswering, .unanswered, .notKept: throw No(words: Self.none)
      }
    }
  }

  private static func gone(_ error: any Error) -> No {
    let codes: [URLError.Code] = [
      .notConnectedToInternet, .dataNotAllowed, .internationalRoamingOff,
    ]
    let isHere = (error as? URLError).map { codes.contains($0.code) } == true
    return No(words: isHere ? "No signal." : Self.none)
  }
}

struct TooLong: Error {}

/// What comes first, or `TooLong` once the time is over.
func first<Value: Sendable>(
  within limit: Duration, _ work: @escaping @Sendable () async throws -> Value
) async throws -> Value {
  try await withThrowingTaskGroup(of: Value.self) { group in
    defer { group.cancelAll() }
    group.addTask { try await work() }
    group.addTask {
      try await Task.sleep(for: limit)
      throw TooLong()
    }
    guard let it = try await group.next() else { throw TooLong() }
    return it
  }
}
