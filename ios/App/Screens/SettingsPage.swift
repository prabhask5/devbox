import Core
import Standards
import SwiftUI

/// What this phone does, who may open DevRex, and what it works with.
struct SettingsPage: View {
  @Environment(Desk.self) private var desk

  var body: some View {
    Page("Settings") {
      Newer()
      phone
      feel.padding(.top, 12)
      Heading("Who may open DevRex")
      who
      Heading("What it works with")
      work
    }
    .task { await desk.dev.look(.settings, .agents, .connections, .repos, .devices, .tokens) }
  }

  @Environment(\.colorScheme) private var scheme
  private var phone: some View {
    Rows {
      Leads(
        .link, "Connection",
        "\(desk.dev.address?.name ?? ""), \(desk.dev.canAsk ? "live" : "not answering")"
      ) { desk.go(.connection) }
      Row(
        .moon, "Night",
        desk.choices.look == "system"
          ? "Follows your phone unless you change it."
          : "Chosen here. Hold the switch to follow your phone."
      ) {
        Switch("Night", scheme == .dark) { desk.looks($0 ? .night : .day) }
          .contextMenu { Button("Follow the phone") { desk.looks(.system) } }
      }
      Leads(.bell, "Notifications", ringing) { desk.go(.notifications) }
      Leads(.lock, "Lock", LockSettings.words(desk.lock)) { desk.go(.lock) }
    }
  }
  private var feel: some View {
    Rows {
      Row(.play, "Sound", "Short effects. Follows the silent switch.") {
        Switch("Sound", desk.choices.sounds) { desk.choices.sounds = $0 }
      }
      Row(.bolt, "Haptics", "He is heavy, and you feel it.") {
        Switch("Haptics", desk.choices.haptics) { desk.choices.haptics = $0 }
      }
      Leads(
        .slash, "Terminal keys",
        (desk.dev.settings?.keys ?? TerminalPane.usual).joined(separator: " ")
      ) { desk.go(.keys) }
    }
  }
  private var who: some View {
    let others = desk.dev.devices.map {
      $0.isEmpty ? "Only this one" : "This one and \(Say.plural($0.count, "other"))"
    }
    return Rows {
      Leads(.key, "Passcode", "The web app’s: change it, and its passkeys") { desk.go(.passcode) }
      Leads(.phone, "Devices", others) { desk.go(.devices) }
      Leads(.ticket, "API tokens", desk.dev.tokens.map { "\($0.count) in use" }) {
        desk.go(.tokens)
      }
    }
  }
  private var work: some View {
    let dev = desk.dev
    let agents = dev.agents.map { all in
      "\(all.filter(\.isSignedIn).count) of \(all.count) signed in"
    }
    let links = dev.connections.map { $0.isEmpty ? "None" : "\($0.count)" }
    let repos = dev.repos.map { it -> String in
      let kept = it.list.filter(\.isKept).count
      return "\(it.list.count)" + (kept > 0 ? ", \(kept) with work not on GitHub" : "")
    }
    return Rows {
      Leads(.sessions, "Agents", agents) { desk.go(.agents) }
      Leads(.plug, "Connections", links) { desk.go(.connections) }
      Leads(.branch, "Repositories", repos) { desk.go(.repositories) }
      Leads(.power, "devbox", dev.about?.version) { desk.go(.box) }
      Leads(.about, "About", "Version, API, source") { desk.go(.about) }
    }
  }
  private var ringing: String {
    switch desk.ringer.stand {
    case .denied: return "Off in iOS Settings"
    case .off: return "Off on this phone"
    case .on:
      let ring = desk.dev.settings?.ring(.needs) ?? .now
      return "Needs you, \(NotificationsSettings.words(ring).lowercased())"
    }
  }
}

/// A newer version of the app is there, or its signature ends.
private struct Newer: View {
  var body: some View {
    let updates = Updates.shared
    if let newer = updates.newer {
      note("DevRex \(newer.version) is ready", "Two presses, and it is on this phone.", "Install")
    } else if let end = updates.runsOut {
      note(
        "This app’s signature ends \(end.formatted(.dateTime.day().month(.wide)))",
        "Renew it, and everything stays.", "Renew")
    }
  }
  private func note(_ title: String, _ line: String, _ verb: String) -> some View {
    HStack(spacing: 12) {
      Eyes(.good)
      VStack(alignment: .leading, spacing: 0) {
        Text(title).face(15.5, .semibold)
        Text(line).face(13.5).foregroundStyle(Ink.faint)
      }
      .frame(maxWidth: .infinity, alignment: .leading)
      Key(verb, .main, .small) { Updates.shared.install() }
    }
    .padding(14).card().padding(.bottom, 12)
  }
}

struct ConnectionSettings: View {
  @Environment(Desk.self) private var desk
  var body: some View {
    let dev = desk.dev
    Page(back: "Connection") {
      Rows {
        Row(.link, "Address", dev.address?.origin.absoluteString ?? "") { EmptyView() }
        Row(
          .ticket, "Token",
          (dev.ownToken.map { $0.start + "…, in" } ?? "In") + " this phone’s Keychain"
        ) { EmptyView() }
        Row(.bolt, dev.canAsk ? "Live" : "Not live", live) {
          if dev.canAsk { Pulse() } else { Light(Ink.coral) }
        }
      }
      VStack(spacing: 9) {
        if !dev.canAsk { Key("Try now", .plain, .wide) { dev.tryNow() } }
        Key("Use another token", .plain, .wide) { desk.disconnects() }
        Key("Disconnect", .plain, .wide) { desk.disconnects() }
      }
      .padding(.top, 14)
      Foot("One address and one token: that is all this phone knows of your server.")
    }
    .task { await dev.look(.tokens) }
  }
  private var live: String {
    guard !desk.dev.canAsk else { return "What changes there is here at once" }
    let since = desk.dev.oldSince.map { ", for \(Say.short(desk.now.timeIntervalSince($0)))" } ?? ""
    return (desk.dev.reach == .noSignal ? "No signal" : "Your server isn’t answering") + since
  }
}

struct NotificationsSettings: View {
  @Environment(Desk.self) private var desk
  @State private var turns = false

  static func words(_ ring: Ring) -> String {
    switch ring {
    case .now: "At once"
    case .batched: "Batched"
    case .off: "Off"
    }
  }
  private static let kinds: [(kind: RingKind, title: String, line: String)] = [
    (.needs, "Needs you", "An agent asks, or stops for you"),
    (.power, "Sleep and wake", "It is about to sleep, or something else woke it"),
    (.system, "System", "devbox full, usage limits, new sign-ins"),
  ]

  var body: some View {
    Page(back: "Notifications") {
      phone
      Heading("What rings")
      Rows(inset: 14) {
        ForEach(Self.kinds, id: \.kind) { one in
          let now = desk.dev.settings?.ring(one.kind) ?? .now
          Row(one.title, one.line, wraps: true, action: { choose(one, now) }) {
            Chosen(words: Self.words(now))
          }
        }
      }
      Foot("On every device that has notifications on.")
      island
    }
    .task {
      await desk.ringer.looks()
      await desk.dev.look(.settings)
    }
  }

  private var phone: some View {
    let ringer = desk.ringer
    let line =
      switch ringer.stand {
      case .denied: "Off in iOS Settings. They are switched on there."
      case .on: "They come with DevRex closed, too."
      case .off: "Off. Nothing rings here."
      }
    return Rows {
      Row(.bell, "On this phone", line) {
        if turns {
          Eyes(.work)
        } else if ringer.stand == .denied {
          Key("Open", .plain, .small) {
            if let url = URL(string: UIApplication.openNotificationSettingsURLString) {
              UIApplication.shared.open(url)
            }
          }
        } else {
          Switch("On this phone", ringer.stand == .on) { on in
            turns = true
            Task {
              await desk.turnsRinging(on: on)
              turns = false
            }
          }
        }
      }
      if ringer.stand == .on {
        Row("Send a test", "One comes at once, whatever is chosen below.", wraps: true) {
          Key("Send", .plain, .small, waits: ringer.isTesting) { tests() }
        }
      }
    }
  }
  private func tests() {
    Task {
      do throws(Ringer.Silent) { try await desk.ringer.test() } catch { desk.refused(error.why) }
    }
  }

  @ViewBuilder private var island: some View {
    let choices = desk.choices
    Heading("In the Dynamic Island")
    Rows(inset: 14) {
      Row("Agents at work", "While one runs, also when DevRex is closed", wraps: true) {
        Switch("Agents at work", choices.agentsInIsland) {
          choices.agentsInIsland = $0
          desk.ringer.activitiesChanged()
        }
      }
      Row("A wake or a sleep", "From the first phase to the last", wraps: true) {
        Switch("A wake or a sleep", choices.powerInIsland) { choices.powerInIsland = $0 }
      }
    }
    Heading("On the Lock Screen")
    Rows(inset: 14) {
      Row("Show the question", "Or only that an agent asks", wraps: true) {
        Switch("Show the question", choices.showsQuestion) { choices.showsQuestion = $0 }
      }
    }
  }

  private func choose(_ one: (kind: RingKind, title: String, line: String), _ now: Ring) {
    desk.opens {
      Picking(one.title, one.line, Ring.allCases.map { ($0, Self.words($0), nil) }, now) { new in
        var all = desk.dev.settings?.rings ?? [:]
        for kind in RingKind.allCases where all[kind] == nil { all[kind] = .now }
        all[one.kind] = new
        Task { await desk.does(.rings(all)) }
      }
    }
  }
}

/// What is chosen, and that it leads to the choice.
struct Chosen: View {
  let words: String
  var body: some View {
    HStack(spacing: 6) {
      Text(words).face(13.5, .semibold)
      Sign(.forward, 18)
    }
    .foregroundStyle(Ink.mint)
  }
}

struct LockSettings: View {
  @Environment(Desk.self) private var desk

  static func words(_ lock: Lock) -> String {
    guard lock.isOn else { return "Off" }
    return (lock.usesFace ? "Face ID, " : "A passcode, ")
      + (lock.after == .atOnce ? "at once" : "after \(name(lock.after).lowercased()) away")
  }
  static func name(_ after: Lock.After) -> String {
    switch after {
    case .atOnce: "At once"
    case .minute: "One minute"
    case .fiveMinutes: "Five minutes"
    case .hour: "One hour"
    }
  }

  var body: some View {
    let lock = desk.lock
    Page(back: "Lock") {
      Rows(inset: 14) {
        Row("Lock", "With a passcode of this phone’s own", wraps: true) {
          Switch("Lock", lock.isOn) { chooses($0 ? .lock : .lockOff) }
        }
        if lock.isOn {
          if lock.hasFace {
            Row("Face ID", "It looks first. The passcode always works too.", wraps: true) {
              Switch("Face ID", lock.usesFace) { face($0) }
            }
          }
          Row("Ask for it", "When you come back after", wraps: true, action: asks) {
            Chosen(words: Self.name(lock.after))
          }
          Leads("Change the passcode", "6 to 12 digits. It asks for the one you have first.") {
            chooses(.lockAgain)
          }
        }
      }
      Foot(
        lock.isOn
          ? "Only this phone has this passcode. Forgotten? The lock shows a way to start over after a wrong one, with your token."
          : "Off until you want it.")
    }
  }
  private func chooses(_ what: Desk.Chooses) {
    withAnimation(.easeOut(duration: 0.25)) { desk.choosing = what }
  }
  private func face(_ on: Bool) {
    Task {
      if await !desk.lock.useFace(on, why: "It opens DevRex when it sees you.") {
        desk.refused("Face ID was not allowed, or did not know you.")
      }
    }
  }
  private func asks() {
    desk.opens {
      Picking(
        "Ask for it", "When you come back after",
        Lock.After.allCases.map { ($0, Self.name($0), nil) }, desk.lock.after
      ) { desk.lock.ask($0) }
    }
  }
}

struct BoxSettings: View {
  @Environment(Desk.self) private var desk
  var body: some View {
    let dev = desk.dev
    let size =
      dev.load.map {
        "\($0.cpus) CPUs, \(Say.wholeSize($0.memory)), \(Say.wholeSize($0.disk)). "
      } ?? ""
    Page(back: "devbox") {
      Rows(inset: 14) {
        Row("Size", size + "devbox up on the server changes it", wraps: true) { EmptyView() }
        Row("Sleeps after", "Nothing runs, with a warning a minute before", wraps: true) {
          Text(dev.power?.after.map(Say.span) ?? "never")
        }
        Row("Version", "Installs updates at night, while nothing runs", wraps: true) {
          Text(dev.about?.version ?? "")
        }
      }
      Foot(
        dev.power?.after == nil
          ? "It sleeps only when it is put to sleep. That is chosen on the server, with `devbox up`."
          : "How long it waits is chosen on the server, with `devbox up`.")
    }
    .task { await dev.look(.load, .power) }
  }
}

struct AboutSettings: View {
  @Environment(Desk.self) private var desk
  var body: some View {
    Page(back: nil) {
      Empty(
        .done, "DevRex",
        "Version \(Standards.version), with devbox \(desk.dev.about?.version ?? "")", small: true
      )
      .padding(.top, 10)
      Rows {
        Leads(.raw, "The API’s description", "Every address an app or a script can use") {
          desk.safari(path: "api/v1/openapi.json")
        }
        Leads(.branch, "The source", "Every line of DevRex") {
          if let url = URL(string: "https://github.com/prabhask5/devbox") { desk.safari(url) }
        }
        Leads(.play, "Play the opening again", nil) { desk.film += 1 }
      }
    }
  }
}
