import Foundation
import Observation

/// What is being written and was not sent: in a message, a new session, a comment. It stays on the phone, outlasts the
/// app, and goes with the server. By where it is written: `Drafts.message(session)`.
@MainActor @Observable
public final class Drafts {
  private var all: [String: String]
  @ObservationIgnored private let file: URL
  @ObservationIgnored private var writing: Task<Void, Never>?

  public static let newSession = "new"
  public static func message(_ session: String) -> String { "message " + session }
  public static func comment(_ artifact: String, _ element: String) -> String {
    "comment \(artifact) \(element)"
  }

  init(in folder: URL) {
    file = folder.appendingPathComponent("drafts.json")
    all =
      (try? Data(contentsOf: file)).flatMap {
        try? JSONDecoder().decode([String: String].self, from: $0)
      } ?? [:]
  }

  public subscript(_ place: String) -> String {
    get { all[place] ?? "" }
    set {
      let new = newValue.isEmpty ? nil : newValue
      guard all[place] != new else { return }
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
    try? FileManager.default.createDirectory(
      at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
    if let data = try? JSONEncoder().encode(all) { try? data.write(to: file, options: .atomic) }
  }
  func forgetAll() {
    writing?.cancel()
    all = [:]
    try? FileManager.default.removeItem(at: file)
  }
}
