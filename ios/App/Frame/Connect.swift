import Core
import SwiftUI
import Wire

/// The first screen: where, and with what. He is dark; the address and the token each light half of his ring, and then
/// he stands up.
struct ConnectPage: View {
  /// It is connected, and the page behind may come.
  let opens: () -> Void
  @Environment(Desk.self) private var desk
  @Environment(\.screen) private var screen
  @Environment(\.accessibilityReduceMotion) private var calm
  @State private var address = ""
  @State private var token = ""
  @State private var saysAddress: String?
  @State private var saysToken: String?
  @State private var looksAt: Which?
  @State private var found: Door.Found?
  @State private var isIn = false
  @State private var away = false
  @FocusState private var at: Which?
  private enum Which { case address, token }

  private let door = Door()
  private var fits: Bool { Account.token(typed: token, begins: "dr_") != nil }

  var body: some View {
    let side = min(340, screen.height * (desk.keyboard > 0 ? 0.24 : 0.4))
    StageView {
      ZStack {
        Rex(
          isIn ? .ready : found != nil ? .boot : .off, cam: .ring,
          u: isIn || found == nil ? nil : looksAt == .token ? 0.7 : 0.45, feels: isIn)
        LightRing(2, isIn ? 1 : found != nil ? 0.5 : 0)
      }
      .frame(width: side, height: side)
      .scaleEffect(away && !calm ? 7 : 1, anchor: UnitPoint(x: 0.5, y: 0.34))
      .padding(.top, desk.keyboard > 0 ? 0 : 34)
      Spacer(minLength: 8)
      card.opacity(away ? 0 : 1)
        .padding(.bottom, desk.keyboard > 0 ? desk.keyboard - screen.bottom + 8 : 0)
    }
    .opacity(away ? 0 : 1)
    .animation(Move.sheet, value: desk.keyboard)
    .contentShape(.rect)
    .onTapGesture { at = nil }
    .onAppear { if address.isEmpty { address = desk.dev.address?.name ?? "" } }
    .onChange(of: address) {
      if let found, (try? Address(typed: address)) == found.address { return }
      (found, saysAddress) = (nil, nil)
    }
    .onChange(of: token) { saysToken = Door.wrong(token: token) }
    .onChange(of: at) { was, _ in
      if was == .address, !address.isEmpty { Task { await looksAtAddress() } }
    }
  }

  private var card: some View {
    VStack(alignment: .leading, spacing: 0) {
      Text("Connect DevRex").face(23, .bold, .title, most: 1.25).padding(.leading, 4)
        .padding(.bottom, 12).accessibilityAddTraits(.isHeader)
      Field(
        "Address", "devrex.example.com", $address, says: saysAddress, keys: .URL,
        done: { at = .token }
      ) { side(.address) }
      .focused($at, equals: .address)
      Field(
        "Token", "dr_…", $token, secret: true, says: saysToken, keys: .asciiCapable,
        done: { Task { await connects() } }
      ) { side(.token) }
      .focused($at, equals: .token)
      Key("Connect", .main, .wide, waits: looksAt != nil, off: address.isEmpty || !fits) {
        Task { await connects() }
      }
      Text("Both are in DevRex on the web: Settings, API tokens.").face(13.5, most: 1.3)
        .foregroundStyle(Ink.faint).padding(.horizontal, 6).padding(.top, 12)
    }
    .foregroundStyle(Ink.text)
    .padding(18)
    .glassEffect(.regular, in: .rect(cornerRadius: 32, style: .continuous))
  }

  @ViewBuilder private func side(_ which: Which) -> some View {
    if looksAt == which {
      Eyes(.work).padding(.trailing, 6)
    } else if which == .address ? found != nil : isIn {
      Sign(.tick).foregroundStyle(Ink.mint).padding(.horizontal, 10)
        .accessibilityLabel("It is right")
    } else {
      Key("Paste", .plain, .small) {
        guard
          let text = UIPasteboard.general.string?.trimmingCharacters(in: .whitespacesAndNewlines)
        else { return }
        if which == .address {
          address = text
          Task { if await looksAtAddress() != nil { await connects() } }
        } else {
          token = text
          Task { await connects() }
        }
      }
      .accessibilityLabel("Paste the \(which == .address ? "address" : "token")")
    }
  }

  @discardableResult private func looksAtAddress() async -> Door.Found? {
    if let found { return found }
    let typed = address
    guard !typed.isEmpty, looksAt == nil else { return nil }
    looksAt = .address
    defer { looksAt = nil }
    do {
      let it = try await door.look(at: typed)
      guard typed == address else { return nil }
      (found, saysAddress) = (it, nil)
      Feel.play(.tap, .notch)
      return it
    } catch {
      if typed == address { refuses(address: error.words) }
      return nil
    }
  }

  private func connects() async {
    guard fits, !isIn, looksAt == nil, let found = await looksAtAddress() else { return }
    at = nil
    looksAt = .token
    defer { looksAt = nil }
    do {
      let account = try await door.ask(found, token: token)
      guard await desk.dev.enter(account, found.about) else {
        return refuses(address: "This iPhone could not keep it. Press Connect again.")
      }
    } catch {
      return error.isToken ? refuses(token: error.words) : refuses(address: error.words)
    }
    token = ""
    isIn = true
    Feel.play(.success, .charge)
    try? await Task.sleep(for: .milliseconds(calm ? 200 : 1100))
    withAnimation(calm ? Move.quick : Move.eye) { away = true }
    opens()
  }
  private func refuses(address: String? = nil, token: String? = nil) {
    Feel.play(.error, .refuse)
    if let address { saysAddress = address }
    if let token { saysToken = token }
    AccessibilityNotification.Announcement([address, token].compactMap { $0 }.joined()).post()
  }
}

/// *Let it knock*, once after the first connection.
struct KnockPage: View {
  @Environment(Desk.self) private var desk
  @State private var asks = false
  var body: some View {
    StagePage(
      him: .alert, cam: .glass, parts: 3, done: 0.9, title: "Let it knock",
      line: "DevRex sends a notification when an agent needs you, and when devbox sleeps or wakes."
    ) {
      Spacer(minLength: 10)
      VStack(spacing: 9) {
        Key("Allow notifications", .main, .wide, waits: asks) {
          asks = true
          Task {
            await desk.turnsRinging(on: true)
            asks = false
            desk.choices.wasAsked = true
          }
        }
        Key("Not now", .plain, .wide) { desk.choices.wasAsked = true }
      }
    }
  }
}
