import Core
import Standards
import SwiftUI

/// The whole window: the pages, and over them what floats, what is asked and what is said; over all of that devbox's own
/// wake and sleep, the lock, Connect and the opening.
struct Root: View {
  let desk: Desk
  /// The film of a cold start, over the page that loads under it.
  @State private var films: Bool
  @State private var through = false
  @State private var hasConnect = false
  @Environment(\.scenePhase) private var phase
  @Environment(\.accessibilityReduceMotion) private var calm

  init(desk: Desk, opens: Bool = false) {
    self.desk = desk
    _films = State(initialValue: opens)
  }

  var body: some View {
    GeometryReader { room in
      // (all of the glass is the app's: what the clock and the edge take is told to the pages)
      let edges = room.safeAreaInsets
      let size = ScreenSize(
        width: room.size.width, height: room.size.height + edges.top + edges.bottom,
        top: edges.top, bottom: edges.bottom)
      ZStack {
        Color.black.ignoresSafeArea()
        if let owner = Updates.shared.closed {
          Shut(by: owner)
        } else {
          inside(size)
        }
        // (what it says is no business of whoever holds a locked phone)
        if !desk.lock.isLocked, phase == .active || !desk.lock.isOn { IsleView(isle: desk.isle) }
      }
      .frame(width: size.width, height: size.height)
      .offset(y: -edges.top)
      .environment(\.screen, size)
    }
    .ignoresSafeArea(.keyboard)
    .environment(desk)
    .preferredColorScheme(desk.choices.scheme)
    .statusBarHidden(desk.isle.shown != nil)
    .onReceive(
      NotificationCenter.default.publisher(for: UIResponder.keyboardWillChangeFrameNotification)
    ) { note in
      guard let frame = note.userInfo?[UIResponder.keyboardFrameEndUserInfoKey] as? CGRect,
        let window = Window.key
      else { return }
      withAnimation(.smooth(duration: 0.25)) {
        desk.keyboard = max(0, window.bounds.maxY - frame.minY)
      }
    }
    .onChange(of: desk.dev.stage, initial: true) {
      if desk.dev.stage == .connect { hasConnect = true }
    }
    .onChange(of: desk.dev.settings?.look) { _, look in
      if let look { desk.choices.look = look.rawValue }
    }
    .onChange(of: desk.top.place, initial: true) { _, place in
      desk.dev.shows(page: place.path)
    }
    .onChange(of: desk.dev.power) { _, now in follows(now) }
    .onChange(of: desk.lock.isLocked, initial: true) { _, locked in
      // (a keyboard would go on typing into what is under the lock: a shell on devbox)
      if locked { Window.key?.endEditing(true) } else { desk.unlocked() }
    }
    .onChange(of: desk.film) { (films, through) = (true, false) }
    .task(id: phase) { if phase == .active { await desk.ticks() } }
  }

  /// A minute before it sleeps its seconds run out of the island, and any touch keeps it awake.
  private func follows(_ power: Power?) {
    if let at = power?.sleeps, at > .now {
      guard desk.isle.shown?.key != "sleeps" else { return }
      Feel.play(.warning, .winddown)
      desk.isle.say(
        Isle.News(
          key: "sleeps", mark: .sleeps(at), title: "devbox goes to sleep",
          words: "Nothing is running. Touch anywhere to keep it.", stays: nil, asks: true
        ) { desk.stays() })
    } else {
      desk.isle.take(back: "sleeps")
    }
  }

  @ViewBuilder private func inside(_ size: ScreenSize) -> some View {
    let recedes = desk.sheet != nil
    let locked = desk.lock.isLocked
    Group {
      stage(size)
        .overlay { if recedes { Color.black.opacity(0.18).allowsHitTesting(false) } }
        .clipShape(.rect(cornerRadius: recedes ? 50 : 0, style: .continuous))
        .scaleEffect(recedes && !calm ? 0.93 : 1)
        .offset(y: recedes && !calm ? 6 : 0)
        .scaleEffect(films && !through && !calm ? 1.16 : 1)
        .disabled(locked)
        .accessibilityHidden(recedes || locked || films)
      Sheets().disabled(locked).accessibilityHidden(locked)
      if desk.isAtStage || isMoving {
        PowerStage().transition(.opacity).zIndex(1)
      }
      SaidView(said: desk.said, over: saidOver)
      if desk.dev.stage == .open, !desk.choices.wasAsked, !hasConnect { KnockPage() }
      if let what = desk.choosing {
        ChoosePage(steps: desk.steps(what)) { desk.choosing = nil }
          .id(what).transition(.opacity)
      }
      if desk.offers { OfferPage { desk.offers = false } }
      if hasConnect {
        ConnectPage {
          desk.replaces(.home)
          desk.arrives()
          Task {
            try? await Task.sleep(for: .milliseconds(760))
            hasConnect = false
          }
        }
      }
      if locked {
        LockPage(lock: desk.lock, waits: films, sleeps: desk.dev.power?.isAway ?? false) {
          desk.dev.forget() && !desk.lock.isLocked
        } opens: {
          desk.arrives()
        }
      }
      if films {
        Opening {
          withAnimation(.timingCurve(0.22, 1, 0.3, 1, duration: 0.62)) { through = true }
          desk.arrives()
        } end: {
          films = false
        }
      }
      if phase != .active, desk.lock.isOn || desk.hidesInSwitcher, !desk.lock.isLocked,
        desk.lock.face == .no
      {
        Cover()
      }
      if desk.isle.shown?.key == "sleeps", !locked {
        // any touch keeps it awake, and presses nothing under it
        Color.clear.contentShape(.rect).ignoresSafeArea().onTapGesture { desk.stays() }
          .accessibilityLabel("Keep devbox awake").accessibilityAddTraits(.isButton)
      }
    }
  }

  /// A wake that this phone asked for is looked at until the end; one of somebody else's is not.
  private var isMoving: Bool { desk.dev.power?.mismatch != nil && desk.dev.stage == .open }

  private var saidOver: Double {
    if desk.keyboard > 60 {
      return desk.keyboard + max(16, (desk.feet[desk.top.id] ?? 0) - 6)
    }
    if let foot = desk.feet[desk.top.id] { return foot + 12 }
    return desk.top.place.hasBar ? 96 : 34
  }

  /// The pages with what floats over them. They step back together when something is asked.
  private func stage(_ size: ScreenSize) -> some View {
    ZStack(alignment: .bottom) {
      Ground()
      switch desk.dev.stage {
      case .reading, .connect: OnItsWay()
      case .nothing: NothingAnswers()
      case .open:
        Pages().saturation(desk.dev.isOld ? 0.1 : 1)
          .animation(.easeInOut(duration: 0.5), value: desk.dev.isOld)
        if desk.top.place.hasBar {
          Bar().padding(.horizontal, 16).padding(.bottom, 22)
            .transition(.offset(y: 130))
        }
      }
    }
    .animation(Move.bar, value: desk.top.place.hasBar)
    .ignoresSafeArea()
  }
}

enum Window {
  static var key: UIWindow? {
    UIApplication.shared.connectedScenes.compactMap { ($0 as? UIWindowScene)?.keyWindow }.first
  }
}

/// The pages of the place one is at, one over the other.
private struct Pages: View {
  @Environment(Desk.self) private var desk
  @Environment(\.screen) private var screen
  @Environment(\.accessibilityReduceMotion) private var calm
  /// How far a finger has pulled the page from the left edge.
  @State private var pulled = 0.0

  var body: some View {
    let leaves = desk.leaves
    ZStack {
      ForEach(leaves) { leaf in
        let depth = leaves.count - 1 - (leaves.firstIndex(of: leaf) ?? 0)
        let under = depth == 0 ? 0 : 1 - pulled / screen.width
        PageOf(place: leaf.place)
          .environment(\.leaf, leaf.id)
          .environment(\.seen, depth == 0 && desk.sheet == nil)
          .frame(maxWidth: .infinity, maxHeight: .infinity)
          .overlay { Color.black.opacity(0.45 * under).allowsHitTesting(false) }
          .background { if leaf.id != leaves.first?.id { edge } }
          .scaleEffect(calm ? 1 : 1 - 0.04 * under)
          .offset(x: depth == 0 ? pulled : calm ? 0 : -0.28 * screen.width * under)
          .opacity(depth > 1 ? 0 : 1)
          .allowsHitTesting(depth == 0)
          .accessibilityHidden(depth > 0)
          .zIndex(Double(leaf.id))
          .transition(
            calm || desk.isTurn
              ? .opacity
              : .asymmetric(insertion: .move(edge: .trailing), removal: .move(edge: .trailing)))
      }
    }
    .overlay(alignment: .leading) {
      if leaves.count > 1 || !Place.tabs.contains(desk.top.place) {
        Color.clear.frame(width: 22).contentShape(.rect).gesture(pull).accessibilityHidden(true)
      }
    }
  }

  private var edge: some View {
    LinearGradient(
      colors: [.clear, .black.opacity(0.3)], startPoint: .leading, endPoint: .trailing
    )
    .frame(width: 34).offset(x: -34).frame(maxWidth: .infinity, alignment: .leading)
  }

  private var pull: some Gesture {
    DragGesture(minimumDistance: 4, coordinateSpace: .global)
      .onChanged { pulled = max(0, $0.translation.width) }
      .onEnded {
        let goes = $0.translation.width > screen.width * 0.4 || $0.velocity.width > 500
        withAnimation(Move.page) { pulled = 0 }
        if goes { desk.back() }
      }
  }
}

private struct PageOf: View {
  let place: Place
  var body: some View {
    switch place {
    case .home: HomePage()
    case .sessions: SessionsPage()
    case .artifacts: ArtifactsPage()
    case .history: HistoryPage()
    case .settings: SettingsPage()
    case .devbox: DevboxPage()
    case .session(let id): SessionPage(id: id)
    case .sub(let session, let sub, let title): HelperPage(session: session, id: sub, title: title)
    case .changes(let id): ChangesPage(session: id)
    case .shots(let id): ShotsPage(session: id)
    case .shot(let session, let shot): ShotPage(session: session, id: shot)
    case .artifact(let id): ArtifactPage(id: id)
    case .unwritten(let title): UnwrittenPage(title: title)
    case .connection: ConnectionSettings()
    case .notifications: NotificationsSettings()
    case .lock: LockSettings()
    case .keys: KeysSettings()
    case .passcode: PasscodeSettings()
    case .devices: DevicesSettings()
    case .tokens: TokensSettings()
    case .agents: AgentsSettings()
    case .connections: ConnectionsSettings()
    case .repositories: RepositoriesSettings()
    case .box: BoxSettings()
    case .about: AboutSettings()
    case .missing: LostPage()
    }
  }
}

// MARK: When there is nothing to show

/// The first answer is long in coming: nothing for 350 ms, then he walks past racks that light up.
private struct OnItsWay: View {
  @State private var seen = false
  var body: some View {
    StageView {
      Spacer()
      if seen { Rex(.way, cam: .scene).frame(height: 440).padding(.horizontal, -20) }
      Spacer()
    }
    .task {
      try? await Task.sleep(for: .milliseconds(350))
      withAnimation(.easeOut(duration: 0.3)) { seen = true }
    }
    .accessibilityElement().accessibilityLabel("DevRex is being read")
  }
}

private struct NothingAnswers: View {
  @Environment(Desk.self) private var desk
  @State private var tries = false
  var body: some View {
    let off = desk.dev.reach == .noSignal
    StagePage(
      him: off ? .signal : .fault, cam: off ? .scene : .hurt, bad: !off,
      title: off ? "No signal" : "Your server isn’t answering",
      line: off
        ? "DevRex opens as soon as there is one."
        : "This phone has signal, but nothing replies at \(desk.dev.address?.name ?? "the address"). It keeps trying."
    ) {
      Spacer(minLength: 10)
      VStack(spacing: 9) {
        Key("Try now", .main, .wide, waits: tries) {
          tries = true
          desk.dev.tryNow()
          Task {
            try? await Task.sleep(for: .seconds(2))
            tries = false
          }
        }
        Key("Connect to another server", .plain, .wide) { desk.disconnects() }
      }
    }
  }
}

private struct LostPage: View {
  @Environment(Desk.self) private var desk
  var body: some View {
    Page(back: nil) {
      Empty(.lost, "Nothing is there", "What it led to may be gone.") {
        Key("To the first page", .main) { desk.turn(to: .home) }
      }
      .padding(.top, 50)
    }
  }
}

/// All there is once whoever owns the app shares it with somebody no longer.
private struct Shut: View {
  let by: String
  var body: some View {
    StagePage(
      him: .off, title: "This app is closed",
      line: by.isEmpty ? "It is not shared with you any more." : "\(by) no longer shares this app."
    ) { Spacer() }
    .accessibilityIdentifier("closed")
  }
}

/// All that is seen of DevRex in the app switcher when it has a lock.
private struct Cover: View {
  var body: some View {
    StageView {
      Spacer()
      Eyes(.calm, wide: 120)
      Spacer()
    }
    .accessibilityIdentifier("cover")
  }
}
