import Foundation
import Observation

/// What is being written and was not sent: in a message, a new session, a comment. It stays on the phone, outlasts the
/// app, and goes with the server. By where it is written: `Drafts.message(session)`.
@MainActor @Observable
public final class Drafts {
  private var all: [String: String] = [:]
  @ObservationIgnored private let file: URL
  @ObservationIgnored private var writing: Task<Void, Never>?
  /// There is a server they are for. Without one nothing is taken: a page that closes after *Disconnect* would put its
  /// words back.
  @ObservationIgnored private var isOpen = false

  public static let newSession = "new"
  public static func message(_ session: String) -> String { "message " + session }
  public static func comment(_ artifact: String, _ element: String) -> String {
    "comment \(artifact) \(element)"
  }

  init(in folder: URL) {
    file = folder.appendingPathComponent("drafts.json")
  }
  func open() {
    isOpen = true
    all =
      (try? Data(contentsOf: file)).flatMap {
        try? JSONDecoder().decode([String: String].self, from: $0)
      } ?? [:]
  }

  public subscript(_ place: String) -> String {
    get { all[place] ?? "" }
    set {
      let new = newValue.isEmpty ? nil : newValue
      guard isOpen, all[place] != new else { return }
      all[place] = new
      writing?.cancel()
      writing = Task {
        try? await Task.sleep(for: .milliseconds(400))
        if !Task.isCancelled { write() }
      }
    }
  }
  /// At once: the app is put away.
  public func write() {
    writing?.cancel()
    guard isOpen, let data = try? JSONEncoder().encode(all) else { return }
    Self.write(data, to: file)
  }
  func close() {
    writing?.cancel()
    isOpen = false
    all = [:]
    try? FileManager.default.removeItem(at: file)
  }

  /// In no backup, and not to be read while the phone is locked.
  static func write(_ data: Data, to file: URL) {
    let folder = file.deletingLastPathComponent()
    try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    #if canImport(Darwin)
      var here = folder
      var about = URLResourceValues()
      about.isExcludedFromBackup = true
      try? here.setResourceValues(about)
    #endif
    #if os(iOS)
      try? data.write(to: file, options: [.atomic, .completeFileProtection])
    #else
      try? data.write(to: file, options: .atomic)
    #endif
  }
}
