import Foundation
import Synchronization

@testable import Core

#if canImport(FoundationNetworking)
  import FoundationNetworking
#endif
#if canImport(Glibc)
  import Glibc
#endif

#if os(Linux)
  /// A WebSocket of the barest kind, to this computer alone: the curl that Foundation has on Linux knows none, and the
  /// line is tried against DevRex's own gateway all the same.
  struct PlainSockets: Sockets {
    func open(_ request: URLRequest) -> any Socket {
      PlainSocket(request.url!, request.value(forHTTPHeaderField: "Authorization") ?? "")
    }
  }

  private final class PlainSocket: Socket {
    private let handle: Int32
    private let frames: AsyncThrowingStream<Frame, any Error>
    private let code = Mutex<Int?>(nil)
    private let sending = Mutex(())
    /// What is to go out once the server said 101: sent before it, it would be taken for the rest of the request.
    private let early = Mutex<[Data]?>([])

    init(_ url: URL, _ proof: String) {
      handle = socket(AF_INET, Int32(SOCK_STREAM.rawValue), 0)
      var to = sockaddr_in()
      to.sin_family = sa_family_t(AF_INET)
      to.sin_port = in_port_t(url.port ?? 80).bigEndian
      to.sin_addr.s_addr = inet_addr("127.0.0.1")
      let (stream, tap) = AsyncThrowingStream<Frame, any Error>.makeStream()
      frames = stream
      let size = socklen_t(MemoryLayout<sockaddr_in>.size)
      let here = handle
      let isThere = withUnsafePointer(to: &to) {
        $0.withMemoryRebound(to: sockaddr.self, capacity: 1) { connect(here, $0, size) == 0 }
      }
      guard isThere else {
        tap.finish(throwing: URLError(.cannotConnectToHost))
        return
      }
      let key = Data((0..<16).map { _ in UInt8.random(in: 0...255) }).base64EncodedString()
      write(
        Data(
          """
          GET \(url.path)\(url.query.map { "?" + $0 } ?? "") HTTP/1.1\r
          Authorization: \(proof)\r
          Host: localhost:\(url.port ?? 80)\r
          Upgrade: websocket\r
          Connection: Upgrade\r
          Sec-WebSocket-Version: 13\r
          Sec-WebSocket-Key: \(key)\r
          \r

          """.utf8))
      Thread.detachNewThread { [self] in listen(tap) }
    }

    private func write(_ data: Data) {
      sending.withLock { _ in
        data.withUnsafeBytes { bytes in
          var at = 0
          while at < bytes.count {
            let n = Glibc.send(
              handle, bytes.baseAddress! + at, bytes.count - at, Int32(MSG_NOSIGNAL))
            if n <= 0 { return }
            at += n
          }
        }
      }
    }
    private func read(_ count: Int) -> [UInt8]? {
      var out = [UInt8](repeating: 0, count: count)
      var at = 0
      while at < count {
        let n = out.withUnsafeMutableBytes { recv(handle, $0.baseAddress! + at, count - at, 0) }
        if n <= 0 { return nil }
        at += n
      }
      return out
    }

    private func listen(_ tap: AsyncThrowingStream<Frame, any Error>.Continuation) {
      var head: [UInt8] = []
      while !head.suffix(4).elementsEqual([13, 10, 13, 10]) {
        guard let byte = read(1) else { return tap.finish(throwing: URLError(.badServerResponse)) }
        head += byte
      }
      guard String(decoding: head, as: UTF8.self).contains(" 101 ") else {
        return tap.finish(throwing: URLError(.badServerResponse))
      }
      early.withLock {
        for data in $0 ?? [] { write(data) }
        $0 = nil
      }
      var (whole, kind): ([UInt8], UInt8) = ([], 0)
      while let first = read(2) {
        var count = Int(first[1] & 0x7F)
        if count > 125 {
          guard let more = read(count == 126 ? 2 : 8) else { break }
          count = more.reduce(0) { $0 << 8 | Int($1) }
        }
        guard let body = count == 0 ? [] : read(count) else { break }
        switch first[0] & 0x0F {
        case 8:
          if body.count >= 2 { code.withLock { $0 = Int(body[0]) << 8 | Int(body[1]) } }
          return tap.finish(throwing: URLError(.networkConnectionLost))
        case 9: put(10, Data(body))
        case 10: break
        case let it:
          if it != 0 { (whole, kind) = ([], it) }
          whole += body
          guard first[0] & 0x80 != 0 else { continue }
          let data = Data(whole)
          tap.yield(kind == 1 ? .text(String(decoding: data, as: UTF8.self)) : .data(data))
        }
      }
      tap.finish(throwing: URLError(.networkConnectionLost))
    }

    private func put(_ kind: UInt8, _ body: Data) {
      var out = Data([0x80 | kind])
      if body.count < 126 {
        out.append(0x80 | UInt8(body.count))
      } else if body.count < 65_536 {
        out += [0x80 | 126, UInt8(body.count >> 8), UInt8(body.count & 0xFF)]
      } else {
        out.append(0x80 | 127)
        out += (0..<8).reversed().map { UInt8(body.count >> ($0 * 8) & 0xFF) }
      }
      let mask = (0..<4).map { _ in UInt8.random(in: 0...255) }
      out += mask
      out += body.enumerated().map { $1 ^ mask[$0 % 4] }
      let data = out
      early.withLock { if $0 == nil { write(data) } else { $0?.append(data) } }
    }

    func send(_ frame: Frame) async throws {
      switch frame {
      case .text(let it): put(1, Data(it.utf8))
      case .data(let it): put(2, it)
      }
    }
    func next() async throws -> Frame {
      for try await frame in frames { return frame }
      throw URLError(.networkConnectionLost)
    }
    func ping(_ back: @escaping @Sendable () -> Void) {
      put(9, Data())
      back()
    }
    func close() { shutdown(handle, Int32(SHUT_RDWR)) }
    deinit { Glibc.close(handle) }
  }
#endif
