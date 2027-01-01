import Core
import SwiftUI

/// Who works in devbox: signed in with what, and what each starts with.
struct AgentsSettings: View {
  @Environment(Desk.self) private var desk
  var body: some View {
    let dev = desk.dev
    Page(back: "Agents", about: "What each one starts with, and who is signed in.") {
      Loaded(dev.agents, .agents) { all in
        VStack(spacing: 10) { ForEach(all) { AgentCard(info: $0) } }
      } form: {
        Ghost(nil, 250, radius: 24)
        Ghost(nil, 250, radius: 24)
      }
      Heading("New sessions start with")
      Rows {
        Leads(.sessions, "Agent", dev.settings?.start?.name ?? "The last one used") {
          desk.opens {
            Picking<Agent?>(
              "New sessions start with", nil,
              [(nil, "The last one used", nil)] + Agent.bots.map { ($0, $0.name, nil) },
              dev.settings?.start
            ) { new in Task { await desk.does(.startWith(new)) } }
          }
        }
      }
      Foot(
        "Agents may do anything inside devbox without asking. devbox itself is the wall around them."
      )
    }
    .task { await dev.look(.agents, .settings) }
  }
}

private struct AgentCard: View {
  let info: AgentInfo
  @Environment(Desk.self) private var desk
  /// Where the finger has the dial, until it rests.
  @State private var pulled: Int?

  var body: some View {
    let chosen = desk.dev.settings?.models[info.agent]
    let model =
      info.models.first { $0.id == chosen } ?? info.models.first(where: \.isDefault)
      ?? info.models.first
    Rows(inset: 0) {
      Row(
        info.agent.name, info.isSignedIn ? info.plan ?? "Signed in" : "Not signed in",
        lead: { Badge(info.agent) }
      ) {
        HStack(spacing: 9) {
          Light(info.isSignedIn ? Ink.mint : Ink.amber)
          Key(info.isSignedIn ? "Change" : "Sign in", info.isSignedIn ? .plain : .main, .small) {
            desk.signsIn(info.agent)
          }
        }
      }
      if info.isSignedIn, info.models.isEmpty {
        HStack(spacing: 10) {
          Eyes(.work)
          Text("Asking it for its models").face(15).foregroundStyle(Ink.quiet)
          Spacer()
        }
        .padding(16)
      }
      if let model {
        Leads("Model", chosen == nil || model.isDefault ? model.name + ", its default" : model.name)
        {
          chooses(model)
        }
        if !model.efforts.isEmpty { effort(model) }
      }
    }
  }

  private func effort(_ model: Model) -> some View {
    let now = desk.dev.settings?.efforts[info.agent] ?? model.effort ?? ""
    let at = pulled ?? model.efforts.firstIndex(of: now) ?? model.efforts.count / 2
    return VStack(alignment: .leading, spacing: 10) {
      Text("Effort").face(15.5, .semibold)
      Dial(all: model.efforts.map(ModelChips.name), at: at) { pulled = $0 }
    }
    .padding(.horizontal, 16).padding(.top, 12).padding(.bottom, 16)
    .task(id: pulled) {
      guard let pulled else { return }
      try? await Task.sleep(for: .milliseconds(450))
      guard !Task.isCancelled else { return }
      var all = desk.dev.settings?.efforts ?? [:]
      all[info.agent] = model.efforts[pulled]
      await desk.does(.efforts(all))
      self.pulled = nil
    }
  }
  private func chooses(_ model: Model) {
    desk.opens {
      Picking(
        "Model", nil,
        info.models.map { ($0.id, $0.isDefault ? $0.name + ", its default" : $0.name, $0.about) },
        model.id
      ) { id in
        var all = desk.dev.settings?.models ?? [:]
        let isDefault = info.models.first { $0.id == id }?.isDefault ?? false
        all[info.agent] = isDefault ? nil : id
        Task { await desk.does(.models(all)) }
      }
    }
  }
}

extension Desk {
  func signsIn(_ agent: Agent) {
    let off = { @MainActor () -> Void in Task { await self.dev.press(.endSignIn(agent)) } }
    opens(off: off) { SigningInSheet(agent: agent) }
  }
}

/// Signing in to an agent: what it asks for, step by step.
private struct SigningInSheet: View {
  let agent: Agent
  @Environment(Desk.self) private var desk
  @State private var typed = ""
  @State private var query = ""
  /// It did not even begin.
  @State private var wrong: String?

  var body: some View {
    let it = desk.dev.signingIn(agent)
    VStack(alignment: .leading, spacing: 0) {
      if let wrong {
        failed(wrong)
      } else if let it {
        switch it.step {
        case .starts: waiting("Asking it how")
        case .checks: waiting("Checking")
        case .choose: choose(it)
        case .type: type(it)
        case .page: page(it)
        case .done: done
        case .failed: failed(it.text ?? "It did not let DevRex in.")
        }
      } else {
        waiting("Asking it how")
      }
    }
    .animation(.easeOut(duration: 0.2), value: it?.step)
    .task { await begins() }
    .task { await desk.dev.look(.signingIn(agent)) }
    .onChange(of: it?.step) { _, step in
      typed = ""
      if step == .done { Feel.play(.success, .clang) }
      if step == .failed { Feel.play(.error, .refuse) }
    }
  }

  private func begins() async {
    wrong = nil
    let how = await desk.dev.press(.signIn(agent))
    if !how.isDone, let it = Say.sentence(how) { wrong = it.text ?? it.title }
  }
  private func says(_ text: String) {
    guard !text.isEmpty else { return }
    Task { if await desk.does(.signInSays(agent, text)) != nil { Feel.play(.tick, .latch) } }
  }

  @ViewBuilder private func waiting(_ words: String) -> some View {
    Rex(.keys, cam: .perch, floor: false).frame(height: 160)
    Titled("Sign in to \(agent.name)")
    HStack(spacing: 10) {
      Eyes(.work)
      Text(words).face(15).foregroundStyle(Ink.quiet)
    }
    .padding(.bottom, 18)
  }
  @ViewBuilder private func choose(_ it: SigningIn) -> some View {
    let all = it.options.filter {
      query.isEmpty || $0.label.localizedCaseInsensitiveContains(query)
    }
    Titled("Sign in to \(agent.name)", it.label ?? it.text)
    if it.options.count > 6 { Search("Find one", $query) }
    Rows(inset: 14) {
      ForEach(all.prefix(40)) { one in Leads(one.label, one.note) { says(one.value) } }
    }
    if all.isEmpty { Text("None is called that.").face(15).foregroundStyle(Ink.quiet).padding(14) }
  }
  @ViewBuilder private func type(_ it: SigningIn) -> some View {
    Titled("Sign in to \(agent.name)", it.label ?? it.text)
    Field(
      it.isSecret ? "Key" : "Answer", it.placeholder ?? "", $typed, secret: it.isSecret,
      keys: .asciiCapable, done: { says(typed) }, end: { paste })
    Key("Continue", .main, .wide, of: .signInSays(agent, typed), off: typed.isEmpty) { says(typed) }
  }
  private var paste: some View {
    Key("Paste", .plain, .small) {
      typed = UIPasteboard.general.string?.trimmingCharacters(in: .whitespacesAndNewlines) ?? typed
    }
  }
  private func step(_ n: Int, _ words: String) -> some View {
    HStack(alignment: .firstTextBaseline, spacing: 9) {
      Text("\(n).").foregroundStyle(Ink.faint)
      Text(words)
    }
    .face(15.5)
  }
  @ViewBuilder private func page(_ it: SigningIn) -> some View {
    let first = it.code == nil ? 1 : 2
    Titled("Sign in to \(agent.name)", it.text)
    VStack(alignment: .leading, spacing: 14) {
      if let code = it.code {
        step(1, "Copy this code")
        Stands(name: "", value: code, code: true) { desk.copy(code) }
      }
      step(
        first, it.takesCode ? "Sign in there, and copy the code it gives you" : "Sign in there")
      if let url = it.url {
        Key("Open its page", .main, .wide, sign: .link) { UIApplication.shared.open(url) }
      }
      if it.takesCode {
        step(first + 1, "Paste the code here")
        Field("Code", "Code", $typed, keys: .asciiCapable, done: { says(typed) }) { paste }
        Key("Go on", .plain, .wide, of: .signInSays(agent, typed), off: typed.isEmpty) {
          says(typed)
        }
      } else {
        HStack(spacing: 9) {
          Eyes(.work)
          Text("Then come back: this goes on by itself").face(15).foregroundStyle(Ink.quiet)
        }
      }
    }
  }
  @ViewBuilder private var done: some View {
    Rex(.handshake, cam: .scene).frame(height: 230)
    Titled("Signed in", "New sessions can use it now.", middle: true)
    Key("Done", .plain, .wide) { desk.finishes() }
  }
  @ViewBuilder private func failed(_ words: String) -> some View {
    Rex(.fault, cam: .hurt, floor: false).frame(height: 180)
    Titled("Sign in to \(agent.name)", words)
    Key("Try again", .main, .wide, of: .signIn(agent)) { Task { await begins() } }
  }
}
