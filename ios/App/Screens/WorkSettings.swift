import Core
import SwiftUI

// What DevRex reaches: connections and repositories.

struct ConnectionsSettings: View {
  @Environment(Desk.self) private var desk
  var body: some View {
    let dev = desk.dev
    Page(back: "Connections") {
      Loaded(dev.connections, .connections) { all in
        if all.isEmpty {
          Empty(
            .plug, "Nothing plugged in",
            "A connection gives every agent a tool of yours: your issues, your documents, your logs.",
            small: true)
        } else {
          Rows { ForEach(all) { one in row(one) } }
          Foot("Every agent gets the same connections, in every new session.")
        }
      } form: {
        GhostRows(3)
      }
      Key("Add a connection", .plain, .wide, sign: .plus) { desk.opens { AddingConnection() } }
        .padding(.top, 6)
    }
    .task { await dev.look(.connections) }
  }
  private func row(_ one: Core.Link) -> some View {
    Row(
      one.builtIn != nil ? .branch : .plug, one.name,
      one.builtIn ?? (one.isIn ? "Signed in as you" : "Its sign-in ran out")
    ) {
      HStack(spacing: 9) {
        Light(one.isIn ? Ink.mint : Ink.amber)
        if one.builtIn != nil {
          Text("All agents")
        } else if one.isIn {
          Key("Remove", .plain, .small, of: .removeLink(one.id)) { remove(one) }
        } else {
          Key("Sign in", .main, .small, of: .signInTo(link: one.id)) { signs(one.id) }
        }
      }
    }
    .contextMenu {
      if one.builtIn == nil {
        Button("Remove", systemImage: "trash", role: .destructive) { remove(one) }
      }
    }
  }
  private func remove(_ one: Core.Link) {
    desk.sure(
      "Remove \(one.name)?", "No agent reaches it any more, from the next session on.", "Remove it",
      .removeLink(one.id)
    ) { desk.done("\(one.name) is removed") }
  }
  private func signs(_ id: String) {
    Task {
      if let url = await desk.does(.signInTo(link: id))?.url.flatMap(URL.init(string:)) {
        desk.safari(url)
      }
    }
  }
}

private struct AddingConnection: View {
  @Environment(Desk.self) private var desk
  @State private var address = ""
  var body: some View {
    Titled(
      "Add a connection", "Claude Code, Codex and opencode all get it, in every new session.")
    Field("Address", "https://mcp.example.com", $address, keys: .URL, done: adds) {
      Key("Paste", .plain, .small) { address = UIPasteboard.general.string ?? address }
    }
    Text("You sign in on its own page").face(14).foregroundStyle(Ink.faint)
      .padding(.leading, 4).padding(.bottom, 12)
    Key("Continue", .main, .wide, of: .connect(address: address), off: address.isEmpty) { adds() }
  }
  private func adds() {
    guard !address.isEmpty else { return }
    Task {
      guard let answer = await desk.does(.connect(address: address)) else { return }
      desk.finishes()
      var page = answer.url
      if page == nil, let id = answer.id { page = await desk.does(.signInTo(link: id))?.url }
      if let url = page.flatMap(URL.init(string:)) {
        desk.safari(url)
      } else {
        desk.done("It is added")
      }
    }
  }
}

struct RepositoriesSettings: View {
  @Environment(Desk.self) private var desk
  @State private var query = ""
  @State private var most = 12
  var body: some View {
    let dev = desk.dev
    Page(back: "Repositories") {
      Loaded(dev.repos, .repos) { it in
        if it.list.isEmpty {
          Empty(
            .belt, "No repository yet",
            "Every repository of yours on GitHub comes here by itself, and stays current."
          ) { Key("Sync now", of: .syncRepos, sign: .turn) { syncs() } }
        } else {
          list(it)
        }
      } form: {
        Ghost(300, 40, radius: 10)
        GhostRows(6)
      }
      if let it = dev.repos, let to = it.artifacts {
        Heading("Artifacts")
        Rows {
          Row(.artifact, "Backed up to", to) {
            Text(it.waiting > 0 ? "\(it.waiting) waiting" : "Current")
          }
        }
      }
    }
    .task { await dev.look(.repos) }
  }

  @ViewBuilder private func list(_ it: Repos) -> some View {
    // (those with something to see come first)
    let all = it.list.filter(\.isKept) + it.list.filter { !$0.isKept }
    let found = all.filter { query.isEmpty || $0.name.localizedCaseInsensitiveContains(query) }
    let kept = it.list.filter(\.isKept).count
    Flow(spacing: 5) {
      ForEach(all) { one in
        RoundedRectangle(cornerRadius: 5).fill(one.isKept ? Ink.amber : Ink.mint)
          .frame(width: 15, height: 15)
      }
    }
    .padding(.horizontal, 2).padding(.bottom, 10)
    .accessibilityHidden(true)
    Text(
      Say.plural(it.list.count, "repository", "repositories")
        + (kept > 0 ? ", \(kept) with work that is not on GitHub" : "")
    )
    .face(15).foregroundStyle(Ink.quiet).padding(.horizontal, 2).padding(.bottom, 12)
    Search("Find a repository", $query)
    if found.isEmpty {
      Empty(.search, "No such repository", "Try fewer letters.", small: true)
    } else {
      Rows(inset: 32) {
        ForEach(found.prefix(most)) { one in row(one) }
        if found.count > most {
          Button {
            withAnimation(Move.fold) { most = found.count }
          } label: {
            Text("Show \(found.count - most) more").face(15.5, .semibold).foregroundStyle(Ink.mint)
              .frame(maxWidth: .infinity, minHeight: 54).contentShape(.rect)
          }
          .buttonStyle(Gives(scale: 1))
        }
      }
    }
    Key("Sync now", .plain, .wide, of: .syncRepos, sign: .turn) { syncs() }.padding(.top, 12)
  }
  private func row(_ one: Repo) -> some View {
    let light = Light(one.isKept ? Ink.amber : Ink.mint)
    return Row(
      one.name, one.state, lead: { light },
      end: {
        if one.isKept {
          Key("See", .plain, .small) {
            desk.begins(
              text:
                "Look at what is uncommitted or unpushed in \(one.name), and tell me what it is.",
              repo: one.name)
          }
        }
      })
  }
  private func syncs() {
    Task { if await desk.does(.syncRepos) != nil { desk.done("Every repository is current") } }
  }
}
