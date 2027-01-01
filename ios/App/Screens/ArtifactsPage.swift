import Core
import SwiftUI

/// Everything that was written: pinned ones as cards, the rest as rows.
struct ArtifactsPage: View {
  @Environment(Desk.self) private var desk
  @State private var query = ""
  @State private var repo = "All"
  @State private var showsBin = false

  var body: some View {
    let dev = desk.dev
    let asleep = dev.power?.isAway ?? false
    Page("Artifacts") {
      if asleep {
        AsleepPill()
      } else {
        Round(.plus, "New artifact", of: .newArtifact(title: nil)) { desk.newArtifact() }
      }
    } content: {
      if asleep { AsleepBar(since: dev.asOf(.artifacts) ?? dev.power?.since) }
      Loaded(dev.artifacts, .artifacts) { it in
        if it.list.isEmpty, it.bin.isEmpty {
          Empty(
            .press, "Nothing printed yet",
            "Ask any agent for a plan, or start one yourself. Everything written lands here."
          ) { Key("New artifact", .main, sign: .plus) { desk.newArtifact() } }
          .padding(.top, 24)
        } else {
          list(it)
        }
      } form: {
        Ghost(nil, 46, radius: 23)
        HStack(spacing: 10) {
          Ghost(nil, 190, radius: 24)
          Ghost(nil, 190, radius: 24)
        }
        GhostRows(4)
      }
    }
    .task { await dev.look(.artifacts, .power) }
  }

  @ViewBuilder private func list(_ it: Artifacts) -> some View {
    let repos = Array(Set(it.list.map(\.repo).filter { !$0.isEmpty })).sorted()
    let found = it.list.filter(fits)
    let pinned = found.filter(\.isPinned)
    let rest = found.filter { !$0.isPinned }
    if it.waiting > 0 { Waiting(count: it.waiting) }
    Search("Search artifacts", $query)
    if repos.count > 1 {
      Filters(all: ["All"] + repos, value: repo) { it in
        withAnimation(.easeOut(duration: 0.2)) { repo = it }
      }
    }
    if found.isEmpty {
      if query.isEmpty {
        Empty(.press, "None of that repository", "Its agents have written no artifact yet.")
      } else {
        Empty(.search, "Nothing matches", "Try fewer words.")
      }
    }
    if !pinned.isEmpty {
      Heading("Pinned")
      LazyVGrid(columns: [GridItem(spacing: 10), GridItem()], spacing: 10) {
        ForEach(pinned) { PinnedCard(one: $0) }
      }
    }
    if !rest.isEmpty {
      if !pinned.isEmpty { Heading("Everything else") }
      LazyVStack(spacing: 0) {
        ForEach(rest) { one in
          VStack(spacing: 0) {
            if one.id != rest.first?.id {
              Rectangle().fill(Ink.line).frame(height: 1).padding(.leading, 60)
            }
            ArtifactRow(one: one)
          }
        }
      }
      .card()
    }
    if !it.bin.isEmpty { bin(it.bin) }
  }
  private func fits(_ one: ArtifactInfo) -> Bool {
    guard repo == "All" || one.repo == repo else { return false }
    return query.isEmpty || one.title.localizedCaseInsensitiveContains(query)
      || one.top.contains { $0.words.localizedCaseInsensitiveContains(query) }
  }

  @ViewBuilder private func bin(_ all: [ArtifactInfo]) -> some View {
    Button {
      Feel.play(.tick)
      withAnimation(Move.fold) { showsBin.toggle() }
    } label: {
      HStack(spacing: 6) {
        Sign(.forward, 16).rotationEffect(.degrees(showsBin ? 90 : 0))
        Text("Recently deleted").face(14, .semibold)
      }
      .foregroundStyle(Ink.quiet).frame(minHeight: 44).contentShape(.rect)
    }
    .buttonStyle(.plain).padding(.top, 10)
    if showsBin {
      Rows {
        ForEach(all) { one in
          Row(
            .bin, one.title,
            one.daysLeft(desk.now).map { "Gone for good in \(Say.plural($0, "day"))" }
          ) {
            Key("Put back", .plain, .small, of: .restoreArtifact(one.id)) { desk.putBack(one) }
          }
        }
      }
      .transition(.opacity)
    }
  }
}

private struct Waiting: View {
  let count: Int
  var body: some View {
    HStack(spacing: 12) {
      Sign(.offline)
      Text(
        "\(Say.plural(count, "change")) \(count == 1 ? "is" : "are") not on GitHub yet. \(count == 1 ? "It is" : "They are") safe on devbox, and DevRex tries again every minute."
      ).face(14.5)
    }
    .padding(.horizontal, 16).padding(.vertical, 13)
    .frame(maxWidth: .infinity, alignment: .leading).card(26).padding(.bottom, 12)
  }
}

private struct PinnedCard: View {
  let one: ArtifactInfo
  @Environment(Desk.self) private var desk
  var body: some View {
    Button {
      desk.go(.artifact(one.id))
    } label: {
      VStack(alignment: .leading, spacing: 0) {
        top
        VStack(alignment: .leading, spacing: 4) {
          Text(one.title).face(14.5, .semibold, most: 1.4).lineLimit(2, reservesSpace: true)
            .multilineTextAlignment(.leading)
          HStack(spacing: 6) {
            Tag(one.repo)
            WhenChanged(one: one)
          }
        }
        .padding(12)
        .frame(maxWidth: .infinity, alignment: .leading)
      }
      .foregroundStyle(Ink.text)
      .card()
      .overlay(alignment: .topTrailing) {
        Sign(.pin, 15, fixed: true).foregroundStyle(Ink.mint).frame(width: 30, height: 30)
          .background(Ink.card, in: .circle).padding(8)
      }
    }
    .buttonStyle(Gives())
    .contextMenu { ArtifactMenu(one: one) }
  }
  private var top: some View {
    VStack(alignment: .leading, spacing: 3) {
      ForEach(one.top.prefix(5)) { part in
        let isHead = part.isHeading
        Text(Written.line(markdown: part.words).text)
          .font(
            Letters.font(isHead ? 11 : 9.5, isHead ? .bold : .regular, isHead ? .title : .text)
          )
          .lineLimit(isHead ? 2 : 4)
      }
    }
    .foregroundStyle(Ink.quiet)
    .multilineTextAlignment(.leading)
    // (the pin stands at the right)
    .padding(12).padding(.trailing, 24)
    .frame(maxWidth: .infinity, minHeight: 112, maxHeight: 112, alignment: .topLeading)
    .clipped()
    .background(Ink.raised)
  }
}

extension Element {
  var isHeading: Bool { if case .heading = what { true } else { false } }
}

/// The name of a repository, small.
struct Tag: View {
  let words: String
  init(_ words: String) { self.words = words }
  var body: some View {
    if !words.isEmpty {
      Text(words).face(12, .semibold, most: 1.3).lineLimit(1).foregroundStyle(Ink.quiet)
        .padding(.horizontal, 7).padding(.vertical, 2).background(Ink.pressed, in: .capsule)
    }
  }
}

/// When it changed, or that it does now.
private struct WhenChanged: View {
  let one: ArtifactInfo
  @Environment(Desk.self) private var desk
  var body: some View {
    if let at = desk.dev.stirred[one.id], desk.now.timeIntervalSince(at) < 5 {
      HStack(spacing: 5) {
        Light(Ink.lilac, glows: true)
        Text("changing now")
      }
      .face(12.5).foregroundStyle(Ink.lilac)
    } else {
      Text(Say.ago(one.changed, desk.now)).face(12.5).foregroundStyle(Ink.faint)
    }
  }
}

private struct ArtifactRow: View {
  let one: ArtifactInfo
  @Environment(Desk.self) private var desk
  var body: some View {
    Row(
      one.title,
      one.by.name + (one.comments > 0 ? " · \(Say.plural(one.comments, "comment"))" : ""),
      action: { desk.go(.artifact(one.id)) }, lead: { badge }
    ) {
      HStack(spacing: 8) {
        Tag(one.repo)
        WhenChanged(one: one)
      }
    }
    .contextMenu { ArtifactMenu(one: one) }
  }
  private var badge: Badge {
    switch one.by {
    case .you: Badge(.artifact)
    case .agent(.claude): Badge(.artifact, back: Ink.peach, ink: Ink.dark)
    case .agent(.codex): Badge(.artifact, back: Ink.blue, ink: Ink.dark)
    case .agent(.opencode): Badge(.artifact, back: Ink.lilac, ink: Ink.dark)
    case .agent(.terminal): Badge(.artifact, back: Ink.high)
    }
  }
}

/// What can be done with one, held or from its own page.
struct ArtifactMenu: View {
  let one: ArtifactInfo
  @Environment(Desk.self) private var desk
  var body: some View {
    Button(one.isPinned ? "Unpin" : "Pin", systemImage: one.isPinned ? "pin.slash" : "pin") {
      desk.pin(one)
    }
    Button("New session with this", systemImage: "plus") { desk.begins(artifact: one) }
    Button("Delete", systemImage: "trash", role: .destructive) { desk.delete(one) }
  }
}
