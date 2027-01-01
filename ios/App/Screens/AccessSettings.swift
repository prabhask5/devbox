import Core
import CoreImage.CIFilterBuiltins
import SwiftUI

// Who may open DevRex: everything here goes with the web app's passcode, typed each time.

struct PasscodeSettings: View {
  @Environment(Desk.self) private var desk
  var body: some View {
    let dev = desk.dev
    let has = dev.settings?.hasPasscode ?? true
    Page(back: "Passcode", about: "It opens DevRex on the web, on every device.") {
      Rows(inset: 14) {
        if has {
          Leads("Change it", "6 to 12 digits. It asks for the one you have first.") {
            desk.opens { ChangingPasscode() }
          }
        } else {
          Leads("Choose one", "In the web app: this opens it in Safari.") {
            desk.safari(path: "settings/passcode")
          }
        }
      }
      Heading("Passkeys")
      Loaded(dev.passkeys, .passkeys) { all in
        if all.isEmpty {
          Empty(
            .key, "No passkey yet", "Your face or finger opens DevRex on the web then.", small: true
          )
          .card()
        } else {
          Rows { ForEach(all) { one in row(one) } }
        }
      } form: {
        GhostRows(2)
      }
      Key("Add a passkey in the web app", .plain, .wide, sign: .plus) {
        desk.safari(path: "settings/passcode")
      }
      .padding(.top, 12)
      Foot(
        "A passkey belongs to the web app’s address, so it is made there: this opens it in Safari. Forgotten the passcode? Run `devbox passcode` on the server for a new link."
      )
    }
    .task { await dev.look(.passkeys, .settings) }
  }
  private func row(_ one: Passkey) -> some View {
    let used = one.seen.map { "used \(Say.when($0, desk.now))" } ?? "never used"
    return Row(
      .passkey, one.name, "Added \(one.made.formatted(.dateTime.day().month(.wide))), \(used)"
    ) {
      Key("Remove", .plain, .small, of: .removePasskey(one.id)) {
        desk.prove(
          "Remove \(one.name)?", "It no longer opens DevRex on the web.", .removePasskey(one.id)
        ) { _ in desk.done("\(one.name) is removed") }
      }
    }
  }
}

/// The web app's passcode: the one there is, the new one, and once more. Nothing is kept of any.
private struct ChangingPasscode: View {
  @Environment(Desk.self) private var desk
  @State private var typing = Typing()
  @State private var him = RexState.keys
  @State private var step = 0
  @State private var was = ""
  @State private var first = ""
  var body: some View {
    let words =
      step == 0
      ? ("The web app’s passcode", "The one it has now. This phone does not keep it.")
      : step == 1
        ? ("The new one", "6 to 12 digits. It opens DevRex in every browser.")
        : ("Once more", "So that it is the one you meant.")
    VStack(spacing: 0) {
      Rex(him, cam: .perch, at: typing.at, presses: typing.presses, floor: false)
        .frame(width: 210, height: 150).padding(.vertical, -6)
      Titled(words.0, words.1, middle: true).id(step).transition(.opacity)
      Keypad(
        typing: typing, small: true, spare: step == 1 && typing.digits < 12 ? "Longer" : nil,
        onSpare: {
          Feel.play(.tick)
          withAnimation(Move.touch) { typing.digits += 1 }
        }
      ) { typed in Task { await took(typed) } }
    }
    .onAppear { typing.digits = desk.dev.settings?.digits ?? 6 }
  }
  private func to(_ new: Int, digits: Int, says: String = "") {
    typing.clear(says)
    withAnimation(.easeOut(duration: 0.2)) {
      step = new
      typing.digits = digits
    }
  }
  private func refuses(_ words: String) {
    typing.fail(words)
    him = .no
    Task {
      try? await Task.sleep(for: .milliseconds(1100))
      him = .keys
    }
  }
  private func took(_ typed: String) async {
    guard desk.sheet != nil, !desk.isAsking else { return }
    switch step {
    case 0:
      // (said at the first step that it is the wrong one, and not after the third)
      desk.isAsking = true
      let how = await desk.dev.press(.checkPasscode, passcode: typed)
      desk.isAsking = false
      if isWrong(how) { return }
      guard how.isDone else { return ends(how) }
      was = typed
      to(1, digits: 6)
    case 1:
      first = typed
      to(2, digits: typed.count)
    default:
      guard typed == first else {
        refuses("Those were two different ones.")
        return to(1, digits: first.count, says: "Those were two different ones.")
      }
      desk.isAsking = true
      let how = await desk.dev.press(.changePasscode(to: typed), passcode: was)
      desk.isAsking = false
      if isWrong(how) { return to(0, digits: desk.dev.settings?.digits ?? 6, says: typing.says) }
      ends(how)
      if how.isDone { desk.done("The new passcode works now") }
    }
  }
  private func isWrong(_ how: Outcome) -> Bool {
    switch how {
    case .wrongPasscode: refuses("Not that one.")
    case .wait(let until):
      refuses("")
      typing.rests = until
    default: return false
    }
    return true
  }
  private func ends(_ how: Outcome) {
    (was, first) = ("", "")
    desk.finishes()
    if !how.isDone { desk.says(how) }
  }
}

struct DevicesSettings: View {
  @Environment(Desk.self) private var desk
  var body: some View {
    let dev = desk.dev
    Page(back: "Devices") {
      Rows {
        Row(.phone, "This iPhone", "Here now, with its token") {
          Text("This one").face(13.5, .semibold).foregroundStyle(Ink.mint)
        }
        ForEach(dev.devices ?? []) { one in row(one) }
      }
      if dev.devices == nil {
        Loaded(dev.devices, .devices) { _ in
          EmptyView()
        } form: {
          GhostRows(2)
        }
      }
      Two {
        Key("Sign out here", .plain, .wide, of: .signOutHere) { desk.signsOutHere() }
        Key("Everywhere", .plain, .wide, of: .signOutEverywhere) {
          desk.prove(
            "Sign out everywhere?",
            "Every browser asks for the passcode again. Tokens go on working, this phone’s too.",
            .signOutEverywhere
          ) { _ in desk.done("Every browser is signed out") }
        }
      }
      .padding(.top, 12)
      Foot("Tokens go on working. Stop them under API tokens.")
      Key("Add a device", .plain, .wide, of: .addDevice, sign: .plus) { adds() }
    }
    .task { await dev.look(.devices) }
  }
  private func row(_ one: Device) -> some View {
    Row(
      one.kind == .computer ? .mac : .phone, one.name, "Last seen \(Say.when(one.seen, desk.now))"
    ) {
      Key("Sign out", .plain, .small, of: .signOutDevice(one.id)) {
        desk.prove(
          "Sign out \(one.name)?", "It asks for the passcode again.", .signOutDevice(one.id)
        ) { _ in desk.done("\(one.name) is signed out") }
      }
    }
  }
  private func adds() {
    desk.prove("Add a device?", "You get a link that lets one more in.", .addDevice) { answer in
      guard let url = answer.url else { return }
      desk.hidesInSwitcher = true
      desk.opens(off: { desk.hidesInSwitcher = false }) { AddingDevice(url: url) }
    }
  }
}

private struct AddingDevice: View {
  let url: String
  @Environment(Desk.self) private var desk
  @State private var until = Date.now.addingTimeInterval(600)
  @State private var code: UIImage?
  var body: some View {
    let left = until.timeIntervalSince(desk.now)
    VStack(spacing: 0) {
      Rex(.devices, cam: .scene).frame(height: 190)
      Titled(
        "Add a device",
        "Point its camera at this code, or open the link on it. It works once, for ten minutes.",
        middle: true)
      if let code {
        Image(uiImage: code).interpolation(.none).resizable().scaledToFit()
          .frame(width: 200, height: 200).padding(16)
          .background(.white, in: .rect(cornerRadius: 26, style: .continuous))
          .accessibilityLabel("A code for its camera")
      }
      Text(left > 0 ? "Good for \(Say.countdown(left))" : "It has run out.")
        .face(14).monospacedDigit().foregroundStyle(Ink.faint).padding(.vertical, 12)
      Stands(name: "Link", value: url) { desk.copySecret(url) }
      Key("Done", .plain, .wide) { desk.closes() }
    }
    .onAppear { code = Self.code(url) }
  }
  private static func code(_ text: String) -> UIImage? {
    let filter = CIFilter.qrCodeGenerator()
    filter.message = Data(text.utf8)
    filter.correctionLevel = "M"
    guard let image = filter.outputImage?.transformed(by: CGAffineTransform(scaleX: 8, y: 8)),
      let made = CIContext().createCGImage(image, from: image.extent)
    else { return nil }
    return UIImage(cgImage: made)
  }
}

struct TokensSettings: View {
  @Environment(Desk.self) private var desk
  @State private var name = ""
  @State private var made: Made2?
  private struct Made2 {
    let name: String
    let token: String
    let url: String
  }

  var body: some View {
    let dev = desk.dev
    Page(
      back: "API tokens",
      about: "For an app or a script. Whoever has one can start sessions and use the terminal."
    ) {
      if let made { shown(made) }
      Loaded(dev.tokens, .tokens) { all in
        if all.isEmpty {
          Empty(
            .ticket, "No token yet", "Make one, and an app or a script can talk to your devbox.",
            small: true
          )
          .card()
        } else {
          Rows { ForEach(all) { one in row(one) } }
        }
      } form: {
        GhostRows(3)
      }
      Field("What is the new one for?", "iPhone app", $name, onPage: true, done: makes).padding(
        .top, 14)
      Key("Make a token", .main, .wide, of: .makeToken(words), off: words.isEmpty) { makes() }
    }
    .task { await dev.look(.tokens) }
    .onDisappear { forgets() }
  }

  private func shown(_ it: Made2) -> some View {
    VStack(alignment: .leading, spacing: 0) {
      Rex(.ticket, cam: .scene).frame(height: 190).frame(maxWidth: .infinity)
      Text("For \(it.name)").face(19, .semibold)
      Text("Type both into the app once. The token is shown only now.").face(15)
        .foregroundStyle(Ink.quiet).padding(.top, 2).padding(.bottom, 12)
      Stands(name: "Address", value: it.url) { desk.copy(it.url) }
      Stands(name: "Token", value: it.token, code: true) { desk.copySecret(it.token) }
      Key("Done", .plain, .wide) { withAnimation(Move.fold) { forgets() } }
    }
    .padding(16).card().padding(.bottom, 12)
    .transition(.scale(scale: 0.9).combined(with: .opacity))
  }
  private func row(_ one: Token) -> some View {
    let used = one.seen.map { "used \(Say.when($0, desk.now))" } ?? "never used"
    return Row(.ticket, one.name, "\(one.start)…, \(used)") {
      if one.isThis {
        Text("This phone").face(13.5, .semibold).foregroundStyle(Ink.mint)
      } else {
        Key("Stop it", .plain, .small, of: .stopToken(one.id)) {
          desk.prove(
            "Stop \(one.name)?",
            "Whatever uses it is shut out at once. This can’t be undone.", .stopToken(one.id)
          ) { _ in desk.done("\(one.name) is stopped") }
        }
      }
    }
  }

  private var words: String {
    String(name.trimmingCharacters(in: .whitespacesAndNewlines).prefix(60))
  }
  private func makes() {
    let new = words
    guard !new.isEmpty else { return }
    desk.prove("A token for \(new)?", "Whoever has it can use your devbox.", .makeToken(new)) {
      answer in
      guard let token = answer.token else { return }
      Feel.play(.success, .clang)
      name = ""
      desk.hidesInSwitcher = true
      withAnimation(Move.opens) {
        made = Made2(
          name: new, token: token,
          url: answer.url ?? desk.dev.address?.origin.absoluteString ?? "")
      }
    }
  }
  private func forgets() {
    guard made != nil else { return }
    made = nil
    desk.hidesInSwitcher = false
  }
}
