import Core
import SwiftUI

/// Every open session, and what begins by itself.
struct SessionsPage: View {
  @Environment(Desk.self) private var desk
  private static let filters = [
    "All", "Running", "Needs you", "Agents", "Terminals", "Scheduled",
  ]

  var body: some View {
    let dev = desk.dev
    let asleep = dev.power?.isAway ?? false
    Page("Sessions") {
      if asleep { AsleepPill() }
    } content: {
      let limited = (dev.sessions ?? []).filter { $0.state == .paused }
      if let one = limited.first { Limit(one: one) }
      if asleep { AsleepBar(since: dev.asOf(.sessions) ?? dev.power?.since) }
      Filters(all: Self.filters, value: desk.filter) { it in
        withAnimation(.easeOut(duration: 0.2)) { desk.filter = it }
      }
      .grey(asleep)
      Group {
        if desk.filter == "Scheduled" {
          Loaded(dev.schedules, .schedules) {
            Scheduled(all: $0)
          } form: {
            GhostRows(3)
          }
        } else {
          Loaded(dev.sessions, .sessions) { all in
            let list = shown(all)
            if list.isEmpty {
              Nobody(filter: desk.filter).padding(.top, 24)
            } else {
              LazyVStack(spacing: 0) {
                ForEach(list) { one in
                  VStack(spacing: 0) {
                    if one.id != list.first?.id {
                      Rectangle().fill(Ink.line).frame(height: 1).padding(.leading, 60)
                    }
                    SessionRow(one: one)
                  }
                }
              }
              .card()
              .animation(Move.fold, value: list.map(\.id))
            }
          } form: {
            GhostRows(7)
          }
        }
      }
      .grey(asleep)
      .id(desk.filter)
      .transition(.opacity)
    }
    .task { await dev.look(.sessions, .schedules, .power) }
  }

  private func shown(_ all: [Session]) -> [Session] {
    switch desk.filter {
    case "Running": all.filter { $0.state == .working }
    case "Needs you": all.filter(\.needsYou)
    case "Agents": all.filter { $0.agent != .terminal }
    case "Terminals": all.filter { $0.agent == .terminal }
    default: all
    }
  }
}

private struct Limit: View {
  let one: Session
  var body: some View {
    HStack(spacing: 12) {
      Sign(.clock)
      Text(
        "\(one.agent.name) hit its usage limit. \(one.title) is paused"
          + (one.resumes.map { " and resumes at \(Say.clock($0)) by itself." } ?? ".")
      )
      .face(15).frame(maxWidth: .infinity, alignment: .leading)
    }
    .foregroundStyle(Ink.dark)
    .padding(.horizontal, 16).padding(.vertical, 13)
    .background(Ink.amber, in: .rect(cornerRadius: 26, style: .continuous))
    .padding(.bottom, 12)
  }
}

private struct Nobody: View {
  let filter: String
  @Environment(Desk.self) private var desk
  var body: some View {
    switch filter {
    case "Running":
      Empty(
        .nut, "Nothing is running",
        "Every session has done its part. This is what DevRex does with a quiet minute."
      ) { begin }
    case "Needs you":
      Empty(
        .lamps, "Nobody is waiting on you",
        "When an agent has a question, its lamp goes on here and on your phone.")
    case "Agents":
      Empty(
        .pads, "No agent is on its pad",
        "Claude Code, Codex and opencode start from here, each in its own copy."
      ) { begin }
    case "Terminals":
      Empty(
        .prompt, "No terminal is open", "A shell on devbox, which stays open while you are away."
      ) { Key("New terminal", .main, sign: .plus) { desk.begins(agent: .terminal) } }
    default:
      Empty(
        .bays, "Every bay is free",
        "Start a session, and an agent goes to work in a copy of your repository."
      ) { begin }
    }
  }
  private var begin: some View {
    Key("New session", .main, sign: .plus) { desk.begins() }
  }
}

private struct Scheduled: View {
  let all: [Schedule]
  @Environment(Desk.self) private var desk
  var body: some View {
    if all.isEmpty {
      Empty(
        .clock, "Nothing runs by itself yet",
        "Make one here, or ask an agent to. devbox wakes for it and sleeps again."
      ) { Key("New schedule", .main, sign: .clock) { desk.begins(later: true) } }
      .padding(.top, 24)
    } else {
      Rows {
        ForEach(all) { one in
          Row(
            one.title.isEmpty ? one.text : one.title, Self.when(one), wraps: true,
            action: { desk.opens { ScheduleSheet(one) } }, lead: { Badge(one.agent) }
          ) {
            Switch(one.title, one.isOn) { desk.turn(one, on: $0) }
          }
        }
      }
      Foot(
        "Each run is a session of its own. It wakes devbox, works, and lets it sleep again. Touch one to change it or run it now."
      )
      Key("New schedule", .plain, .wide, sign: .clock) { desk.begins(later: true) }
    }
  }
  static func when(_ one: Schedule) -> String {
    guard one.isOn else { return Say.repeats(one) + " · off" }
    guard let next = one.next else { return Say.repeats(one) }
    return Say.repeats(one) + " · next "
      + next.formatted(.dateTime.weekday(.abbreviated).hour().minute())
  }
}

/// A schedule that is made or changed.
struct ScheduleSheet: View {
  @State private var it: Schedule
  @State private var at: Date
  private let isNew: Bool
  private let was: Schedule
  @Environment(Desk.self) private var desk

  init(_ it: Schedule) {
    was = it
    isNew = it.id.isEmpty
    _it = State(initialValue: it)
    let parts = it.at.split(separator: ":").compactMap { Int($0) }
    _at = State(
      initialValue: Calendar.current.date(
        bySettingHour: parts.first ?? 7, minute: parts.count > 1 ? parts[1] : 0, second: 0, of: .now
      )
        ?? .now)
  }

  var body: some View {
    let info = desk.dev.agents?.first { $0.agent == it.agent }
    Titled(isNew ? "New session, later" : "Change the schedule")
    Area("What should it do?", $it.text)
    ScrollView(.horizontal) {
      Segments(
        [(.once, "Once"), (.daily, "Daily"), (.weekdays, "Weekdays"), (.weekly, "Weekly")],
        it.repeats, quiet: true
      ) { it.repeats = $0 }
    }
    .scrollIndicators(.hidden)
    .padding(.vertical, 9)
    if it.repeats == .weekly {
      Flow(spacing: 6) {
        ForEach([1, 2, 3, 4, 5, 6, 0], id: \.self) { day in
          Chip(on: (it.day ?? 1) == day, action: { it.day = day }) {
            Text(Say.weekday(day).prefix(3))
          }
        }
      }
      .padding(.bottom, 9)
    }
    HStack {
      Text("At").face(15).foregroundStyle(Ink.faint)
      Spacer()
      DatePicker("At", selection: $at, displayedComponents: .hourAndMinute).labelsHidden()
        .tint(Ink.mint)
    }
    .padding(.horizontal, 16).frame(minHeight: 58)
    .background(Ink.field, in: .rect(cornerRadius: 20, style: .continuous))
    .padding(.bottom, 9)
    Flow {
      ForEach(Agent.bots) { one in
        Chip(
          on: it.agent == one,
          action: {
            it.agent = one
            (it.model, it.effort) = (nil, nil)
          }
        ) { Text(one.name) }
      }
    }
    .padding(.bottom, 7)
    Flow {
      RepoChip(repo: $it.repo)
      if let models = info?.models, !models.isEmpty {
        ModelChips(models: models, model: $it.model, effort: $it.effort)
      }
    }
    .padding(.bottom, 14)
    Text("It wakes devbox by itself").face(14).foregroundStyle(Ink.faint).padding(.leading, 4)
      .padding(.bottom, 12)
    VStack(spacing: 9) {
      Key(
        isNew ? "Schedule" : "Save", .main, .wide, of: .schedule(made),
        off: it.text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
      ) {
        let new = made
        Task {
          guard await desk.does(.schedule(new)) != nil else { return }
          desk.finishes()
          desk.done(isNew ? "Scheduled" : "Saved", Say.repeats(new))
        }
      }
      if !isNew {
        Key("Run now", .plain, .wide, of: .runSchedule(it.id), sign: .play) {
          Task {
            guard await desk.does(.runSchedule(it.id)) != nil else { return }
            desk.finishes()
            desk.done("It begins now", "Its session stands in Sessions.")
          }
        }
        Key("Delete", .plain, .wide, of: .deleteSchedule(it.id), sign: .bin) {
          Task {
            guard await desk.does(.deleteSchedule(it.id)) != nil else { return }
            desk.finishes()
            var again = was
            again.id = ""
            desk.undo("The schedule is deleted") { [again] in await desk.does(.schedule(again)) }
          }
        }
      }
    }
  }
  private var made: Schedule {
    var new = it
    let parts = Calendar.current.dateComponents([.hour, .minute], from: at)
    new.at = String(format: "%02d:%02d", parts.hour ?? 7, parts.minute ?? 0)
    if new.repeats == .weekly { new.day = new.day ?? 1 } else { new.day = nil }
    if new.title.isEmpty {
      new.title = String(new.text.split(separator: "\n").first?.prefix(60) ?? "")
    }
    return new
  }
}

/// Several lines to write in.
struct Area: View {
  let hint: String
  @Binding var text: String
  init(_ hint: String, _ text: Binding<String>) { (self.hint, _text) = (hint, text) }
  var body: some View {
    TextField("", text: $text, prompt: Text(hint).foregroundStyle(Ink.faint), axis: .vertical)
      .face(16.5, most: 1.4).lineLimit(3...9)
      .foregroundStyle(Ink.text)
      .padding(.horizontal, 16).padding(.vertical, 14)
      .frame(minHeight: 104, alignment: .topLeading)
      .background(Ink.field, in: .rect(cornerRadius: 22, style: .continuous))
      .padding(.vertical, 12)
      .accessibilityLabel(hint)
  }
}

/// The repository, out of a menu that grows from it.
struct RepoChip: View {
  @Binding var repo: String?
  @Environment(Desk.self) private var desk
  var body: some View {
    Menu {
      Picker("Repository", selection: $repo) {
        ForEach(desk.dev.repos?.list ?? []) { Text($0.name).tag(String?.some($0.name)) }
        Text("No repo").tag(String?.none)
      }
    } label: {
      Chip {
        Sign(.branch, 15)
        Text(repo ?? "No repo")
      }
    }
    .task { await desk.dev.look(.repos) }
  }
}
struct BranchChip: View {
  let repo: String
  @Binding var branch: String?
  @Environment(Desk.self) private var desk
  var body: some View {
    Menu {
      Picker("Branch", selection: $branch) {
        Text("New branch").tag(String?.none)
        ForEach(desk.dev.branches(repo) ?? [], id: \.self) { Text($0).tag(String?.some($0)) }
      }
    } label: {
      Chip { Text(branch ?? "New branch") }
    }
    .task(id: repo) { await desk.dev.look(.branches(repo: repo)) }
  }
}
/// Which model, and how hard it thinks. Nil: what the agent takes by itself.
struct ModelChips: View {
  let models: [Model]
  @Binding var model: String?
  @Binding var effort: String?
  var body: some View {
    let now = models.first { $0.id == model } ?? models.first(where: \.isDefault) ?? models.first
    Menu {
      Picker("Model", selection: $model) {
        ForEach(models) { one in
          Button {
          } label: {
            Text(one.isDefault ? one.name + ", its default" : one.name)
            Text(one.about)
          }
          .tag(one.isDefault ? String?.none : one.id)
        }
      }
    } label: {
      Chip {
        Sign(.model, 15)
        Text(now?.name ?? "Model")
      }
    }
    if let efforts = now?.efforts, !efforts.isEmpty {
      let at = efforts.firstIndex(of: effort ?? now?.effort ?? "") ?? efforts.count / 2
      Menu {
        Picker("Effort", selection: $effort) {
          ForEach(efforts, id: \.self) { Text(Self.name($0)).tag(String?.some($0)) }
        }
      } label: {
        Chip {
          Cells(at + 1, of: efforts.count)
          Text(Self.name(efforts[at]))
        }
      }
      .accessibilityLabel("Effort: \(Self.name(efforts[at]))")
    }
  }
  static func name(_ effort: String) -> String {
    effort == "xhigh" ? "Extra high" : effort.prefix(1).uppercased() + effort.dropFirst()
  }
}
