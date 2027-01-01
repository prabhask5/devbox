import Core
import SwiftUI

/// The sessions that ended, by day.
struct HistoryPage: View {
  @Environment(Desk.self) private var desk
  @State private var query = ""
  @State private var found: Set<String>?
  @State private var looks = false

  var body: some View {
    let dev = desk.dev
    let asleep = dev.power?.isAway ?? false
    Page("History") {
      if asleep { AsleepPill() }
    } content: {
      if asleep { AsleepBar(since: dev.asOf(.history) ?? dev.power?.since) }
      Loaded(dev.history, .history) { all in
        if all.isEmpty {
          Empty(
            .drawer, "The archive is empty",
            "A session that ends is filed here with what it did. For 7 days you can pick it up where it stopped."
          )
          .padding(.top, 24)
        } else {
          Search("Search prompts and transcripts", $query, looks: looks)
          let list = shown(all)
          if list.isEmpty, !looks {
            Empty(.search, "Nothing matches", "Try fewer words.")
          } else {
            days(list).grey(asleep)
          }
        }
      } form: {
        Ghost(nil, 46, radius: 23)
        ForEach(0..<4, id: \.self) { _ in Ghost(nil, 116, radius: 24) }
      }
    }
    .task { await dev.look(.history, .power) }
    .task(id: query) { await seeks() }
  }

  private func shown(_ all: [Ended]) -> [Ended] {
    guard !query.isEmpty else { return all }
    return all.filter {
      found?.contains($0.id) ?? false || $0.title.localizedCaseInsensitiveContains(query)
        || $0.summary.localizedCaseInsensitiveContains(query)
    }
  }
  private func seeks() async {
    guard !query.isEmpty else {
      (found, looks) = (nil, false)
      return
    }
    try? await Task.sleep(for: .milliseconds(300))
    guard !Task.isCancelled else { return }
    looks = true
    let ids = await desk.dev.search(query)
    guard !Task.isCancelled else { return }
    (found, looks) = (ids, false)
  }

  private func days(_ list: [Ended]) -> some View {
    LazyVStack(alignment: .leading, spacing: 8) {
      ForEach(Array(list.enumerated()), id: \.element.id) { i, one in
        let day = Say.day(one.ended, desk.now)
        VStack(alignment: .leading, spacing: 0) {
          if i == 0 || Say.day(list[i - 1].ended, desk.now) != day {
            Heading(day).padding(.top, -10)
          }
          EndedCard(one: one)
        }
      }
    }
  }
}

private struct EndedCard: View {
  let one: Ended
  @Environment(Desk.self) private var desk
  var body: some View {
    VStack(alignment: .leading, spacing: 6) {
      HStack(spacing: 12) {
        Badge(one.agent)
        Text(one.title).face(15.5, .semibold).lineLimit(2)
          .frame(maxWidth: .infinity, alignment: .leading)
        if one.isGone {
          Text("Transcript gone").face(13.5).foregroundStyle(Ink.faint)
        } else {
          Key("Resume", .plain, .small, of: .resume(session: one.id)) { desk.resume(one.id) }
        }
      }
      VStack(alignment: .leading, spacing: 6) {
        if !one.summary.isEmpty {
          Text(one.summary).face(14.5).foregroundStyle(Ink.quiet)
        }
        Text(facts).face(13.5).monospacedDigit().foregroundStyle(Ink.faint)
      }
      .padding(.leading, 46)
    }
    .padding(14)
    .frame(maxWidth: .infinity, alignment: .leading)
    .card()
  }
  private var facts: String {
    [
      Say.span(one.took), one.files > 0 ? Say.plural(one.files, "file") : nil,
      one.tokens > 0 ? Say.tokens(one.tokens) + " tokens" : nil,
    ].compactMap(\.self).joined(separator: " · ")
  }
}
