#if STEPS
  import Core
  import Standards
  import SwiftUI
  import Wire

  /// Every screen and state on an invented server. Demo/steps.json is the list: the tests, the pictures and the previews
  /// go through it, so a new screen or state gets a line there and a case here.
  struct Demo: View {
    let step: String
    let show: (String?) -> Void

    var body: some View {
      Scene2(step: step)
        .id(step)
        .overlay(alignment: .topTrailing) { if !Standards.still { menu } }
        .transaction { if Standards.still { $0.animation = nil } }
    }

    /// Those of the list that lead nowhere.
    static func missing(_ ids: [String]) -> [String] { ids.filter { Steps.all[$0] == nil } }

    private var menu: some View {
      Menu {
        ForEach(Standards.steps) { one in Button(one.name) { show(one.id) } }
        Divider()
        Button("Leave the demo") {
          Standards.leaveDemo()
          show(nil)
        }
      } label: {
        Color.clear.frame(width: 34, height: 44).contentShape(.rect)
      }
      .accessibilityLabel("Show…")
      .ignoresSafeArea()
    }
  }

  /// What is kept of a step: nothing, once it is left.
  nonisolated private final class Pocket: Vault, @unchecked Sendable {
    private let lock = NSLock()
    private var all: [String: Data] = [:]
    func data(for key: String) -> Data? { lock.withLock { all[key] } }
    func set(_ data: Data?, for key: String) -> Bool {
      lock.withLock { all[key] = data }
      return true
    }
  }

  private struct Scene2: View {
    let step: String
    @State private var desk: Desk?
    @Environment(\.scenePhase) private var phase

    var body: some View {
      ZStack {
        Ground()
        if let desk { Root(desk: desk, opens: step == "opening") }
      }
      .task { await begins() }
      .onChange(of: phase) {
        desk?.dev.sight(phase == .active)
        if phase == .active { desk?.lock.comesBack() }
        if phase == .background { desk?.lock.goesAway() }
      }
    }

    private func begins() async {
      let how = Steps.all[step] ?? Steps.Step()
      let world = World(how.scene)
      let pocket = Pocket()
      let folder = URL.temporaryDirectory.appending(path: "step-\(UUID().uuidString)")
      let dev = DevRex(
        transport: world, sockets: world, vault: pocket, folder: folder, pace: how.pace)
      let choices = Choices(in: nil)
      choices.wasAsked = !how.knocks
      let ringer = Ringer(choices)
      let lock = Lock(in: pocket, rounds: 1000, biometry: Faces(knows: how.face))
      let desk = Desk(dev, lock: lock, choices: choices, ringer: ringer)
      ringer.begins(with: dev)
      if let face = how.lock {
        _ = await lock.choose("123456")
        if face { _ = await lock.useFace(true, why: "") }
      }
      if how.connected, let address = try? Address(typed: World.address) {
        Account(address: address, token: World.token).keep(in: pocket)
        if how.manner != .well { await world.behave(how.manner) }
        await dev.start()
        // (while it sleeps nobody knows what its memory holds)
        for _ in 0..<300
        where how.waits
          && (dev.sessions == nil || dev.load == nil && dev.power?.state ?? .awake == .awake)
        {
          try? await Task.sleep(for: .milliseconds(10))
        }
      }
      if how.lock != nil { lock.close() }
      if let path = how.path { desk.replaces(Place(path: path)) }
      dev.onNews = { [weak desk] in desk?.tells($0) }
      dev.onForget = { [weak desk] in desk?.forgets() }
      self.desk = desk
      if let then = how.then {
        try? await Task.sleep(for: .milliseconds(80))
        await then(desk, world)
      }
    }
  }

  private struct Faces: Biometry {
    let knows: Bool?
    var isThere: Bool { knows != nil }
    func knows(_ why: String) async -> Bool {
      if why.isEmpty { return true }
      // (still: it looks for as long as the picture takes)
      try? await Task.sleep(
        for: Standards.still && knows == true ? .seconds(60) : .milliseconds(1100))
      return knows ?? false
    }
  }

  @MainActor private enum Steps {
    struct Step {
      var scene = World.Scene.home
      var path: String?
      var connected = true
      var waits = true
      var manner = World.Manner.well
      var pace = DevRex.Pace()
      var knocks = false
      /// Locked: with Face ID, or without.
      var lock: Bool?
      var face: Bool?
      var then: (@MainActor (Desk, World) async -> Void)?
    }
    private static func at(
      _ scene: World.Scene, _ path: String,
      then: (@MainActor (Desk, World) async -> Void)? = nil
    ) -> Step { Step(scene: scene, path: path, then: then) }

    private static var quick: DevRex.Pace {
      var it = DevRex.Pace()
      (it.old, it.nothing) = (.milliseconds(100), .milliseconds(200))
      return it
    }

    static let all: [String: Step] = pages.merging(states) { $1 }.merging(sheets) { $1 }

    private static let pages: [String: Step] = [
      "home": at(.home, "/"), "opening": at(.home, "/"), "home-calm": at(.calm, "/"),
      "home-still": at(.still, "/"), "home-stopped": at(.stopped, "/"),
      "home-asleep": at(.asleep, "/"), "devbox": at(.home, "/devbox"),
      "devbox-full": at(.full, "/devbox"), "devbox-clean": at(.clean, "/devbox"),
      "sessions": at(.home, "/sessions"), "sessions-asleep": at(.asleep, "/sessions"),
      "sessions-none": at(.empty, "/sessions"),
      "scheduled": at(.home, "/sessions") { desk, _ in desk.filter = "Scheduled" },
      "scheduled-none": at(.empty, "/sessions") { desk, _ in desk.filter = "Scheduled" },
      "chat": at(.home, "/sessions/list"), "chat-asks": at(.home, "/sessions/passkey"),
      "chat-choices": at(.choices, "/sessions/saved"),
      "chat-helpers": at(.helpers, "/sessions/saved"),
      "chat-screens": at(.screens, "/sessions/saved"),
      "chat-machine": at(.machine, "/sessions/saved"),
      "chat-queue": at(.queue, "/sessions/saved"), "chat-dead": at(.dead, "/sessions/saved"),
      "chat-interrupted": at(.interrupted, "/sessions/saved"),
      "chat-closed": at(.home, "/sessions/none"), "terminal": at(.home, "/sessions/code"),
      "terminal-log": at(.home, "/sessions/logs"), "changes": at(.home, "/sessions/list/changes"),
      "screens": at(.screens, "/sessions/saved/screens"),
      "screen": at(.screens, "/sessions/saved/screens/saved-phone-day"),
      "artifacts": at(.home, "/artifacts"), "artifacts-waiting": at(.waiting, "/artifacts"),
      "artifacts-none": at(.empty, "/artifacts"), "artifact": at(.home, "/artifacts/passkey"),
      "artifact-gone": at(.home, "/artifacts/none"), "history": at(.home, "/history"),
      "history-none": at(.empty, "/history"), "settings": at(.home, "/settings"),
      "settings-connection": at(.home, "/settings/connection"),
      "settings-notifications": at(.home, "/settings/notifications") { desk, _ in
        desk.ringer.stand = .on
      },
      "settings-lock": at(.home, "/settings/lock"), "settings-keys": at(.home, "/settings/keys"),
      "settings-passcode": at(.home, "/settings/passcode"),
      "settings-devices": at(.home, "/settings/devices"),
      "settings-tokens": at(.home, "/settings/tokens"),
      "settings-agents": at(.home, "/settings/agents"),
      "settings-connections": at(.home, "/settings/connections"),
      "settings-connections-none": at(.empty, "/settings/connections"),
      "settings-repositories": at(.home, "/settings/repositories"),
      "settings-devbox": at(.home, "/settings/devbox"),
      "settings-about": at(.home, "/settings/about"),
      "lost": at(.home, "/nowhere/at/all"),
    ]

    private static func stage(_ scene: World.Scene) -> Step {
      at(scene, "/") { desk, _ in desk.isAtStage = true }
    }
    private static let states: [String: Step] = [
      "connect": Step(connected: false), "knock": Step(path: "/", knocks: true),
      "lock-keys": Step(path: "/", lock: false),
      "lock-face": Step(path: "/", lock: true, face: true),
      "lock-not-recognised": Step(path: "/", lock: true, face: false),
      "lock-asleep": Step(scene: .asleep, path: "/", lock: false),
      "choose-passcode": at(.home, "/settings/lock") { desk, _ in desk.choosing = .lock },
      "offer-face": Step(path: "/settings/lock", face: true) { desk, _ in desk.offers = true },
      "reading": Step(waits: false, manner: .silent),
      "nothing-answers": Step(waits: false, manner: .gone, pace: quick),
      "no-signal": at(.home, "/") { desk, _ in desk.dev.signal(false) },
      "power-asleep": stage(.asleep), "power-waking": stage(.waking), "power-long": stage(.long),
      "power-repos": stage(.repos), "power-failed": stage(.failed),
      "power-sleeping": stage(.sleeping), "power-mismatch": at(.mismatch, "/"),
      "power-warns": at(.warns, "/"),
      "island-asks": at(.home, "/artifacts") { desk, _ in
        if let one = desk.dev.session("init") { desk.tells(.asks(one)) }
      },
      "island-back": at(.home, "/") { desk, _ in desk.tells(.back) },
      "said-undo": at(.home, "/artifacts") { desk, _ in desk.undo("Sign-in rules is deleted") {} },
      "said-not-done": at(.home, "/sessions") { desk, _ in
        desk.refused("devbox did not take it.") {}
      },
    ]

    private static func sheet(_ show: @escaping @MainActor (Desk) -> Void) -> Step {
      at(.home, "/sessions") { desk, _ in show(desk) }
    }
    private static let sheets: [String: Step] = [
      "new-session": sheet { $0.begins() },
      "new-terminal": sheet { $0.begins(agent: .terminal) },
      "new-full": at(.full, "/sessions") { desk, _ in desk.begins() },
      "new-schedule": sheet { $0.begins(later: true) },
      "change-schedule": sheet { desk in
        if let one = desk.dev.schedules?.first { desk.opens { ScheduleSheet(one) } }
      },
      "details": at(.home, "/sessions/list") { desk, _ in
        if let one = desk.dev.session("list") { desk.opens { DetailsSheet(session: one) } }
      },
      "details-terminal": at(.home, "/sessions/code") { desk, _ in
        if let one = desk.dev.session("code") { desk.opens { DetailsSheet(session: one) } }
      },
      "close-session": at(.home, "/sessions/list") { desk, _ in
        if let one = desk.dev.session("list") { desk.asksToClose(one) }
      },
      "letters": sheet { desk in desk.opens { LettersSheet() } },
      "to-sleep": at(.home, "/devbox") { desk, _ in desk.sleeps() },
      "web-passcode": at(.home, "/settings/devices") { desk, _ in
        desk.prove("Sign out MacBook Pro?", "It asks for the passcode again.", .signOutEverywhere) {
          _ in
        }
      },
      "sign-in": at(.home, "/settings/agents") { desk, _ in desk.signsIn(.opencode) },
    ]
  }
#endif
