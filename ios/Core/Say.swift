import Foundation

/// Times, sizes and sentences, in the words of the web app. Each is a function of what it is given, for pages, widgets
/// and tests alike.
public enum Say {
  // MARK: Times

  /// How long something took or runs: "12 min", "1 h 36 min".
  public static func span(_ seconds: TimeInterval) -> String {
    if seconds < 60 { return "\(Int(max(0, seconds).rounded())) s" }
    let min = whole(seconds / 60)
    return min < 60 ? "\(min) min" : "\(min / 60) h" + (min % 60 == 0 ? "" : " \(min % 60) min")
  }
  /// A tool's time: "0.4 s", "38 s", "2 min".
  public static func took(_ seconds: TimeInterval) -> String {
    seconds < 10 ? String(format: "%.1f s", max(0, seconds)) : span(seconds)
  }
  /// In the one largest unit: "2 min", "1 h", "3 days"; "now" under a minute.
  public static func short(_ seconds: TimeInterval) -> String {
    if seconds < 60 { return "now" }
    if seconds < 3600 { return "\(whole(seconds / 60)) min" }
    if seconds < 86_400 { return "\(whole(seconds / 3600)) h" }
    let days = whole(seconds / 86_400)
    return days == 1 ? "1 day" : "\(days) days"
  }
  private static func whole(_ n: Double) -> Int { Int(max(0, min(n, 1e9))) }

  /// "Today", "Yesterday", "Tuesday", "20 Dec", seen from `now`.
  public static func day(_ at: Date, _ now: Date = Date(), zone: TimeZone = .current) -> String {
    var calendar = Calendar(identifier: .gregorian)
    calendar.timeZone = zone
    let days =
      calendar.dateComponents(
        [.day], from: calendar.startOfDay(for: at), to: calendar.startOfDay(for: now)
      ).day ?? 0
    if days <= 0 { return "Today" }
    if days == 1 { return "Yesterday" }
    let its = calendar.dateComponents([.weekday, .day, .month], from: at)
    if days < 7 { return weekday((its.weekday ?? 1) - 1) }
    return "\(its.day ?? 1) \(months[((its.month ?? 1) - 1) % 12])"
  }
  private static let months = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
  ]
  /// 0 is Sunday.
  public static func weekday(_ n: Int) -> String {
    let all = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"]
    return all[((n % 7) + 7) % 7]
  }
  /// As a list says it: "2 min", "1 h", "yesterday", "Tuesday", "20 Dec".
  public static func ago(_ at: Date, _ now: Date = Date(), zone: TimeZone = .current) -> String {
    let seconds = now.timeIntervalSince(at)
    if seconds < 60 { return "now" }
    let it = day(at, now, zone: zone)
    return it == "Today" ? short(seconds) : it == "Yesterday" ? "yesterday" : it
  }
  /// In a sentence: "2 min ago", "just now", "yesterday", "on Tuesday".
  public static func when(_ at: Date, _ now: Date = Date(), zone: TimeZone = .current) -> String {
    let it = ago(at, now, zone: zone)
    if it == "now" { return "just now" }
    if it.hasSuffix(" min") || it.hasSuffix(" h") { return it + " ago" }
    return it == "yesterday" ? it : "on " + it
  }
  /// "14:06"
  public static func clock(_ at: Date, zone: TimeZone = .current) -> String {
    var calendar = Calendar(identifier: .gregorian)
    calendar.timeZone = zone
    let its = calendar.dateComponents([.hour, .minute], from: at)
    return String(format: "%02d:%02d", its.hour ?? 0, its.minute ?? 0)
  }
  /// What is left: "0:24".
  public static func countdown(_ seconds: TimeInterval) -> String {
    let s = whole(seconds.rounded(.up))
    return s < 3600
      ? String(format: "%d:%02d", s / 60, s % 60)
      : String(format: "%d:%02d:%02d", s / 3600, s / 60 % 60, s % 60)
  }

  // MARK: Numbers

  /// "1.1 GiB", "740 MiB"
  public static func size(_ bytes: Int64) -> String {
    let gib = Double(bytes) / 1_073_741_824
    return gib >= 1
      ? String(format: "%.1f GiB", gib)
      : "\(Int((Double(bytes) / 1_048_576 / 10).rounded()) * 10) MiB"
  }
  /// "60 GiB"
  public static func wholeSize(_ bytes: Int64) -> String {
    "\(Int((Double(bytes) / 1_073_741_824).rounded())) GiB"
  }
  /// "212k"
  public static func tokens(_ n: Int) -> String {
    n >= 1000 ? "\(Int((Double(n) / 1000).rounded()))k" : "\(n)"
  }
  public static func plural(_ n: Int, _ one: String, _ many: String? = nil) -> String {
    "\(n) " + (n == 1 ? one : many ?? one + "s")
  }

  // MARK: Sentences

  /// "3 things need you"
  public static func needs(_ n: Int) -> String {
    n == 0 ? "Nothing needs you" : n == 1 ? "1 thing needs you" : "\(n) things need you"
  }
  /// "Weekdays at 07:00", "Mondays at 03:00"
  public static func repeats(_ it: Schedule) -> String {
    switch it.repeats {
    case .once: "Once at " + it.at
    case .daily: "Every day at " + it.at
    case .weekdays: "Weekdays at " + it.at
    case .weekly: weekday(it.day ?? 1) + "s at " + it.at
    }
  }
  /// The five of a wake.
  public static let phases = [
    "Starting the VM", "Restoring its memory", "Starting Rex", "Starting DevRex",
    "Syncing your repositories",
  ]
  public static func phase(_ it: Wake) -> String {
    it.phase < phases.count ? phases[max(0, it.phase)] : "Ready"
  }
  public static func phase(_ it: Down) -> String {
    switch it.phase {
    case ..<1: "Upkeep first"
    case 1: it.total > 0 ? "Saving \(size(it.saved)) of \(size(it.total))" : "Saving its memory"
    default: "Stopping"
    }
  }
  /// "18 repos synced, 5 new commits"
  public static func synced(_ it: Wake) -> String {
    let (done, new) = (it.repos.count { $0.state == .done }, it.repos.reduce(0) { $0 + $1.commits })
    let failed = it.repos.count { $0.state == .failed }
    return plural(done, "repo") + " synced" + (new > 0 ? ", " + plural(new, "new commit") : "")
      + (failed > 0 ? ", \(failed) failed" : "")
  }

  /// Said of an outcome that is not done. Nil where a sheet, and no sentence, answers it: the passcode is asked for, or
  /// it was pressed twice.
  public static func sentence(_ it: Outcome, _ now: Date = Date()) -> (
    title: String, text: String?
  )? {
    switch it {
    case .done, .busy, .needsPasscode: nil
    case .unsure: ("No answer yet.", "It may be done all the same. Look before you try again.")
    case .refused(let words): (words.isEmpty ? notDone : words, nil)
    case .gone: ("It is not there any more.", nil)
    case .asleep: ("devbox is asleep.", "Power it up first.")
    case .wrongPasscode: ("Not that one.", nil)
    case .wait(let until): ("Again in " + countdown(until.timeIntervalSince(now)), nil)
    case .noPasscode: ("There is no passcode yet.", "Choose one in the web app first.")
    case .older:
      ("This server has to be updated first.", "It does not know the passcode of an app yet.")
    case .noSignal: ("You’re offline. Nothing was changed.", nil)
    case .notAnswering: (notDone, "Your server isn’t answering.")
    case .signedOut: ("This token was stopped.", nil)
    }
  }
  static let notDone = "That was not done. Nothing was changed."
}
