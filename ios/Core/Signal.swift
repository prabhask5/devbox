#if canImport(Network)
  import Foundation
  import Network

  /// Whether the phone has signal, told to `DevRex.signal` for as long as this is kept.
  @MainActor
  public final class Signal {
    private let monitor = NWPathMonitor()

    public init(_ tell: @escaping @MainActor (Bool) -> Void) {
      monitor.pathUpdateHandler = { path in
        let has = path.status != .unsatisfied
        Task { @MainActor in tell(has) }
      }
      monitor.start(queue: DispatchQueue(label: "signal"))
    }
    deinit { monitor.cancel() }
  }
#endif
