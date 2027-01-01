import Foundation
import Observation
import Synchronization
import Wire

#if canImport(FoundationNetworking)
  import FoundationNetworking
#endif

// The line to a shell on a server: bytes both ways over one WebSocket, which comes back by itself. What runs in the
// shell goes on meanwhile. Before its bytes each message has one that says which: 1, the whole screen anew; 0, more of it.

/// What goes over a WebSocket.
public enum Frame: Equatable, Sendable {
  case data(Data)
  case text(String)
}

/// One WebSocket, as the line needs it: a test stands in for it.
public protocol Socket: Sendable {
  func send(_ frame: Frame) async throws
  func next() async throws -> Frame
  /// `back` is called once the other side answered.
  func ping(_ back: @escaping @Sendable () -> Void)
  func close()
}
public protocol Sockets: Sendable {
  func open(_ request: URLRequest) -> any Socket
}

@MainActor @Observable
public final class Line {
  public struct Size: Equatable, Sendable {
    public var columns: Int
    public var rows: Int
    public init(columns: Int, rows: Int) {
      self.columns = columns
      self.rows = rows
    }
  }

  public enum State: Equatable, Sendable {
    case opening, open
    /// It was there, and comes back by itself.
    case lost
    /// It did not open. It is tried again all the same.
    case failed
    /// The shell ended, or the program in it. Nothing is tried again.
    case ended
    case closed
  }

  public struct Rules: Sendable {
    public var first = Duration.seconds(1)
    public var longest = Duration.seconds(30)
    public var ping = Duration.seconds(15)
    /// Nothing came for this long, no answer to a ping either: it is dead, whatever the phone thinks.
    public var silence = Duration.seconds(40)
    /// A phone that was put away for longer comes back to a line that is dead, and would hear of it minutes later.
    public var away = Duration.seconds(3)
    /// Fingers and keyboards change the size many times: the shell hears of the last.
    public var size = Duration.milliseconds(90)
    public init() {}
  }

  public private(set) var state = State.opening
  /// What the shell prints. `anew`: the session is drawn whole with it, and what stood there goes in the same turn.
  @ObservationIgnored public var prints: (@MainActor (_ bytes: Data, _ anew: Bool) -> Void)?

  /// Where it is, for a screen of that size; nil once there is no server.
  @ObservationIgnored private let request: @MainActor (Size) -> URLRequest?
  @ObservationIgnored private let rules: Rules
  @ObservationIgnored private let sockets: any Sockets
  @ObservationIgnored private var now: One?
  @ObservationIgnored private var size: Size?
  @ObservationIgnored private var told: Size?
  @ObservationIgnored private var tries = 0
  @ObservationIgnored private var wasThere = false
  @ObservationIgnored private var away: ContinuousClock.Instant?
  @ObservationIgnored private var retry: Task<Void, Never>?
  @ObservationIgnored private var resizing: Task<Void, Never>?

  public init(
    rules: Rules = Rules(), sockets: any Sockets = NetworkSockets(),
    to request: @escaping @MainActor (Size) -> URLRequest?
  ) {
    self.request = request
    self.rules = rules
    self.sockets = sockets
  }

  /// One connection, from its opening to its end.
  private final class One {
    let socket: any Socket
    /// What goes out, in the order it was typed.
    let out: AsyncStream<Frame>.Continuation
    let came: Came
    /// Nothing was printed yet; what is typed meanwhile goes out right after it.
    var isFresh = true
    var held: [Data] = []
    var work: [Task<Void, Never>] = []

    init(_ socket: any Socket, _ out: AsyncStream<Frame>.Continuation) {
      self.socket = socket
      self.out = out
      came = Came()
    }
  }
  /// What came and was not looked at yet: a flood of text is then printed in one go and not in a thousand.
  private final class Came: Sendable {
    let frames = Mutex<[Frame]>([])
    let last = Mutex(ContinuousClock.now)
    /// True when nobody is on the way to take it.
    func put(_ frame: Frame) -> Bool {
      heard()
      return frames.withLock {
        $0.append(frame)
        return $0.count == 1
      }
    }
    func heard() { last.withLock { $0 = .now } }
    func take() -> [Frame] {
      frames.withLock {
        defer { $0 = [] }
        return $0
      }
    }
  }

  // MARK: What the page does

  /// The first size opens the line: the server draws the session for it, once.
  public func resize(_ new: Size) {
    guard state != .closed, new.columns > 1, new.rows > 1, new != size else { return }
    let isFirst = size == nil
    size = new
    if isFirst { return open() }
    resizing?.cancel()
    resizing = Task { [weak self, rules] in
      try? await Task.sleep(for: rules.size)
      if !Task.isCancelled { self?.tellSize() }
    }
  }

  /// It goes out at once. False where there is no line: it is not kept, since it would be typed into who knows what.
  @discardableResult
  public func type(_ bytes: Data) -> Bool {
    guard state == .open, let now else { return false }
    // (a server takes a message of a megabyte at the most, and what is pasted may be more)
    var rest = bytes[...]
    while !rest.isEmpty {
      let part = Data(rest.prefix(65_536))
      // (coming back, a server that is not there yet with its shell would lose it)
      if now.isFresh { now.held.append(part) } else { now.out.yield(.data(part)) }
      rest = rest.dropFirst(65_536)
    }
    return true
  }

  /// Connects anew, at once: the signal is back, or somebody pressed *Try again*.
  public func again() {
    guard state != .closed, state != .ended, size != nil else { return }
    tries = 0
    open()
  }

  /// The app was put away, or is back.
  public func seen(_ inFront: Bool) {
    if !inFront {
      away = away ?? .now
    } else if let since = away {
      away = nil
      if .now - since > rules.away { again() }
    }
  }

  public func close() {
    guard state != .closed else { return }
    for it in [retry, resizing] { it?.cancel() }
    drop()
    state = .closed
  }

  // MARK: How it goes

  private func drop() {
    guard let it = now else { return }
    now = nil
    it.out.finish()
    for task in it.work { task.cancel() }
    it.socket.close()
  }

  private func open() {
    guard let size, state != .closed, let request = request(size) else { return }
    retry?.cancel()
    drop()
    if !wasThere { state = .opening }
    let socket = sockets.open(request)
    let (frames, out) = AsyncStream<Frame>.makeStream()
    let one = One(socket, out)
    now = one
    told = size
    one.work = [
      Task.detached {
        for await frame in frames {
          // (the end is heard where it is listened)
          do { try await socket.send(frame) } catch { return }
        }
      },
      Task.detached { [weak self, came = one.came] in
        do {
          while !Task.isCancelled {
            if came.put(try await socket.next()) { await self?.look(one: came) }
          }
        } catch {
          await self?.broke(came)
        }
      },
      Task.detached { [weak self, rules, came = one.came] in
        while !Task.isCancelled {
          try? await Task.sleep(for: rules.ping)
          guard !Task.isCancelled else { return }
          if .now - came.last.withLock({ $0 }) > rules.silence { await self?.broke(came) }
          socket.ping { came.heard() }
        }
      },
    ]
  }

  private func look(one came: Came) {
    guard let now, now.came === came else { return }
    var bytes = Data()
    for frame in came.take() {
      switch frame {
      case .data(let more):
        guard let first = more.first else { continue }
        // (a screen that is drawn whole takes the place of all before it)
        if first == 1 {
          bytes = Data()
          now.isFresh = true
          bytes.append(more.dropFirst())
          print(bytes, now)
          bytes = Data()
        } else {
          bytes.append(more.dropFirst())
        }
      case .text(let words):
        // in the order it came: what was printed before the end is printed first
        print(bytes, now)
        bytes = Data()
        if JSON(parsing: Data(words.utf8))?.flag("ended") == true { return ends() }
      }
    }
    print(bytes, now)
  }

  private func ends() {
    for it in [retry, resizing] { it?.cancel() }
    drop()
    state = .ended
  }

  private func print(_ bytes: Data, _ one: One) {
    // (a whole screen with nothing on it is one as well)
    guard !bytes.isEmpty || one.isFresh else { return }
    tries = 0
    if state != .open { state = .open }
    prints?(bytes, one.isFresh)
    one.isFresh = false
    wasThere = true
    for part in one.held { one.out.yield(.data(part)) }
    one.held = []
    tellSize()
  }

  private func tellSize() {
    guard let size, size != told, now != nil else { return }
    told = size
    say(["size": [.int(Int64(size.columns)), .int(Int64(size.rows))]])
  }

  private func say(_ it: JSON) { now?.out.yield(.text(Self.words(it))) }
  private static func words(_ it: JSON) -> String { String(decoding: it.data, as: UTF8.self) }

  private func broke(_ came: Came) {
    guard let now, now.came === came else { return }
    look(one: came)  // what came last is printed
    guard self.now != nil else { return }
    drop()
    state = wasThere ? .lost : .failed
    let pause = min(rules.first * (1 << min(tries, 8)), rules.longest)
    tries += 1
    retry = Task { [weak self] in
      try? await Task.sleep(for: pause)
      if !Task.isCancelled { self?.open() }
    }
  }
}

/// URLSession's, without cookies and a cache, and following no redirect.
public final class NetworkSockets: NSObject, Sockets, URLSessionTaskDelegate {
  private let session = Mutex<URLSession?>(nil)

  public func open(_ request: URLRequest) -> any Socket {
    let one = session.withLock { had in
      if let had { return had }
      let how = URLSessionConfiguration.ephemeral
      how.urlCache = nil
      how.httpCookieStorage = nil
      how.urlCredentialStorage = nil
      how.timeoutIntervalForRequest = 20
      let made = URLSession(configuration: how, delegate: self, delegateQueue: nil)
      had = made
      return made
    }
    var to = request
    if let url = to.url, var parts = URLComponents(url: url, resolvingAgainstBaseURL: false) {
      parts.scheme = parts.scheme == "http" ? "ws" : "wss"
      to.url = parts.url ?? url
    }
    let task = one.webSocketTask(with: to)
    task.maximumMessageSize = 32 << 20  // a whole history comes as one
    task.resume()
    return NetworkSocket(task)
  }

  public func urlSession(
    _ session: URLSession, task: URLSessionTask,
    willPerformHTTPRedirection response: HTTPURLResponse, newRequest request: URLRequest,
    completionHandler: @escaping @Sendable (URLRequest?) -> Void
  ) { completionHandler(nil) }
}

private final class NetworkSocket: Socket {
  private let task: URLSessionWebSocketTask

  init(_ task: URLSessionWebSocketTask) { self.task = task }

  func send(_ frame: Frame) async throws {
    switch frame {
    case .data(let it): try await task.send(.data(it))
    case .text(let it): try await task.send(.string(it))
    }
  }
  func next() async throws -> Frame {
    switch try await task.receive() {
    case .data(let it): return .data(it)
    case .string(let it): return .text(it)
    @unknown default: return .text("{}")
    }
  }
  func ping(_ back: @escaping @Sendable () -> Void) {
    task.sendPing { error in if error == nil { back() } }
  }
  func close() { task.cancel(with: .goingAway, reason: nil) }
}
