import Foundation

/// Beside `Say` of Core: what only the pages need.
nonisolated enum Told {
  /// A line with the little Markdown that the app's own words have.
  static func line(_ text: String) -> AttributedString {
    (try? AttributedString(
      markdown: text,
      options: .init(interpretedSyntax: .inlineOnlyPreservingWhitespace))) ?? AttributedString(text)
  }
  /// `3.4`
  static func gib(_ bytes: Int64) -> String {
    (Double(bytes) / 1_073_741_824).formatted(.number.precision(.fractionLength(0...1)))
  }
  static func percent(_ part: Double) -> String { "\(Int((part * 100).rounded()))%" }
  /// `a dev server, Postgres and a machine`
  static func list(_ all: [String]) -> String { all.formatted(.list(type: .and)) }
}
