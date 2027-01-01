import Core
import Foundation

/// Times, sizes and counts as the app says them.
nonisolated enum Told {
  /// A line with the little Markdown that the app's own words have.
  static func line(_ text: String) -> AttributedString {
    (try? AttributedString(
      markdown: text,
      options: .init(interpretedSyntax: .inlineOnlyPreservingWhitespace))) ?? AttributedString(text)
  }

  /// `12 min`, `1 h 36 min`
  static func span(_ seconds: TimeInterval) -> String {
    let m = Int(max(0, seconds) / 60)
    if m < 1 { return "\(Int(max(0, seconds))) s" }
    if m < 60 { return "\(m) min" }
    if m < 1440 { return m % 60 == 0 ? "\(m / 60) h" : "\(m / 60) h \(m % 60) min" }
    let days = m / 1440
    return days == 1 ? "a day" : "\(days) days"
  }
  /// `0.4 s`, `12 s`, `1 min 52 s`: how long a tool took.
  static func took(_ seconds: TimeInterval) -> String {
    if seconds < 10 { return seconds.formatted(.number.precision(.fractionLength(1))) + " s" }
    let s = Int(seconds.rounded())
    if s < 60 { return "\(s) s" }
    if s < 3600 { return s % 60 == 0 || s >= 600 ? "\(s / 60) min" : "\(s / 60) min \(s % 60) s" }
    return span(seconds)
  }
  /// `just now`, `2 min ago`, `yesterday`, `Tuesday`, `3 December`
  static func ago(_ date: Date, now: Date = .now) -> String {
    let s = now.timeIntervalSince(date)
    if s < 60 { return "just now" }
    let calendar = Calendar.current
    if calendar.isDate(date, inSameDayAs: now) || s < 6 * 3600 { return span(s) + " ago" }
    return day(date, now: now)
  }
  /// `today`, `yesterday`, `Tuesday`, `3 December`
  static func day(_ date: Date, now: Date = .now) -> String {
    let calendar = Calendar.current
    let days =
      calendar.dateComponents(
        [.day], from: calendar.startOfDay(for: date), to: calendar.startOfDay(for: now)
      ).day ?? 0
    switch days {
    case 0: return "today"
    case 1: return "yesterday"
    case -1: return "tomorrow"
    case 2...6, -6 ... -2: return date.formatted(.dateTime.weekday(.wide))
    default: return date.formatted(.dateTime.day().month(.wide))
    }
  }
  static func clock(_ date: Date) -> String {
    date.formatted(.dateTime.hour(.twoDigits(amPM: .abbreviated)).minute(.twoDigits))
  }

  /// `1.1 GiB`, `740 MiB`
  static func size(_ bytes: Int64) -> String {
    let m = Double(bytes) / 1_048_576
    if m < 1000 { return "\(Int(m.rounded())) MiB" }
    let g = m / 1024
    return g.formatted(.number.precision(.fractionLength(g < 10 ? 0...1 : 0...0))) + " GiB"
  }
  static func gib(_ bytes: Int64) -> String {
    (Double(bytes) / 1_073_741_824).formatted(.number.precision(.fractionLength(0...1)))
  }
  /// `212k`
  static func count(_ n: Int) -> String {
    n < 1000 ? "\(n)" : n < 1_000_000 ? "\(n / 1000)k" : "\(n / 1_000_000)M"
  }
  static func many(_ n: Int, _ one: String, _ more: String? = nil) -> String {
    "\(n) " + (n == 1 ? one : more ?? one + "s")
  }
  static func percent(_ part: Double) -> String { "\(Int((part * 100).rounded()))%" }
  /// `a dev server, Postgres and a machine`
  static func list(_ all: [String]) -> String { all.formatted(.list(type: .and)) }
}
