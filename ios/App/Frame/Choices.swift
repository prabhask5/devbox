import Foundation
import Observation
import SwiftUI

/// What is chosen on this iPhone, and kept on it alone.
@MainActor @Observable
final class Choices {
  @ObservationIgnored private let kept: UserDefaults?

  /// `kept` nil: nothing is written down, for the steps of a test.
  init(in kept: UserDefaults? = .standard) {
    self.kept = kept
    look = kept?.string(forKey: "look") ?? "system"
    rings = kept?.bool(forKey: "rings") ?? false
    wasAsked = kept?.bool(forKey: "rings.asked") ?? false
    agentsInIsland = kept?.object(forKey: "island.agents") as? Bool ?? true
    powerInIsland = kept?.object(forKey: "island.power") as? Bool ?? true
    showsQuestion = kept?.object(forKey: "lockscreen.question") as? Bool ?? true
    hasStick = kept?.object(forKey: "keys.stick") as? Bool ?? true
    letters = kept?.object(forKey: "terminal.size") as? Double ?? 13.2
    agent = kept?.string(forKey: "new.agent")
  }

  /// `system`, `night` or `day`: the server's own setting, kept here for the first frame.
  var look: String { didSet { kept?.set(look, forKey: "look") } }
  var rings: Bool { didSet { kept?.set(rings, forKey: "rings") } }
  /// *Let it knock* was shown once.
  var wasAsked: Bool { didSet { kept?.set(wasAsked, forKey: "rings.asked") } }
  var agentsInIsland: Bool { didSet { kept?.set(agentsInIsland, forKey: "island.agents") } }
  var powerInIsland: Bool { didSet { kept?.set(powerInIsland, forKey: "island.power") } }
  var showsQuestion: Bool { didSet { kept?.set(showsQuestion, forKey: "lockscreen.question") } }
  var hasStick: Bool { didSet { kept?.set(hasStick, forKey: "keys.stick") } }
  /// The terminal's letters, in points.
  var letters: Double { didSet { kept?.set(letters, forKey: "terminal.size") } }
  /// The last one a session was begun with.
  var agent: String? { didSet { kept?.set(agent, forKey: "new.agent") } }

  var sounds = Feel.sounds { didSet { Feel.sounds = sounds } }
  var haptics = Feel.haptics { didSet { Feel.haptics = haptics } }

  var scheme: ColorScheme? { look == "night" ? .dark : look == "day" ? .light : nil }

  /// What was typed and not sent yet, by where.
  func draft(_ key: String) -> String { drafts[key] ?? kept?.string(forKey: "draft." + key) ?? "" }
  func keep(_ draft: String, for key: String) {
    drafts[key] = draft
    kept?.set(draft.isEmpty ? nil : draft, forKey: "draft." + key)
  }
  @ObservationIgnored private var drafts: [String: String] = [:]

  /// With the server all of it goes but how the app looks.
  func forgets() {
    (rings, wasAsked, agent) = (false, false, nil)
    drafts = [:]
    for key in kept?.dictionaryRepresentation().keys ?? [:].keys where key.hasPrefix("draft.") {
      kept?.removeObject(forKey: key)
    }
  }
}
