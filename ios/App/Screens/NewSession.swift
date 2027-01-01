import Core
import PhotosUI
import SwiftUI

/// What a new session begins with. What is typed stays until it is sent.
struct NewSession: View {
  @Environment(Desk.self) private var desk
  @State private var it: Start
  @State private var later = false
  @State private var pictures = Pictures()
  let artifact: ArtifactInfo?
  private let given: Bool

  init(agent: Agent?, text: String, artifact: ArtifactInfo?, repo: String?, later: Bool) {
    _it = State(
      initialValue: Start(agent: agent ?? .claude, text: text, repo: repo, artifact: artifact?.id))
    _later = State(initialValue: later)
    self.artifact = artifact
    given = agent != nil
  }

  var body: some View {
    if later {
      ScheduleSheet(
        Schedule(agent: it.agent == .terminal ? .claude : it.agent, text: it.text, repo: it.repo))
    } else {
      form
    }
  }

  @ViewBuilder private var form: some View {
    let dev = desk.dev
    let info = dev.agents?.first { $0.agent == it.agent }
    let isShell = it.agent == .terminal
    let isOut = !isShell && info?.isSignedIn == false
    let isFull = dev.load?.room == 0
    let asleep = dev.power?.isAway ?? false
    Titled("New session")
    HStack(spacing: 8) {
      ForEach(Agent.allCases) { one in
        Button {
          Feel.play(.tick)
          withAnimation(Move.touch) {
            it.agent = one
            (it.model, it.effort) = (nil, nil)
          }
        } label: {
          VStack(spacing: 7) {
            Badge(one)
            Text(one.name).face(12.5, .semibold, most: 1.15).lineLimit(1).minimumScaleFactor(0.7)
              .foregroundStyle(one == it.agent ? Ink.text : Ink.quiet)
          }
          .frame(maxWidth: .infinity).padding(.top, 12).padding(.bottom, 10)
          .background(
            one == it.agent ? Ink.raised : Ink.card.opacity(0.6),
            in: .rect(cornerRadius: 20, style: .continuous)
          )
          .overlay {
            if one == it.agent {
              RoundedRectangle(cornerRadius: 20, style: .continuous)
                .strokeBorder(Ink.mint, lineWidth: 2)
            }
          }
          .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(one == it.agent ? .isSelected : [])
      }
    }
    if isShell {
      Color.clear.frame(height: 12)
    } else {
      Area("What should it do?", $it.text)
      PictureStrip(pictures: pictures).padding(.bottom, pictures.all.isEmpty ? 0 : 12)
    }
    Flow {
      if let artifact {
        Chip(on: true) {
          Sign(.artifact, 15)
          Text(artifact.title)
        }
      }
      RepoChip(repo: $it.repo)
      if !isShell {
        if let repo = it.repo { BranchChip(repo: repo, branch: $it.branch) }
        if let models = info?.models, !models.isEmpty {
          ModelChips(models: models, model: $it.model, effort: $it.effort)
        }
        Chip(on: it.planFirst, action: { it.planFirst.toggle() }) {
          Sign(.plan, 15)
          Text("Plan")
        }
        PictureChip(pictures: pictures)
        Chip(action: { withAnimation(.easeOut(duration: 0.2)) { later = true } }) {
          Sign(.clock, 15)
          Text("Now")
        }
      }
    }
    Text(
      isOut
        ? "\(it.agent.name) isn’t signed in yet"
        : asleep
          ? "devbox is asleep. It powers up first"
          : isFull
            ? "devbox is nearly full. Everything there gets slower"
            : isShell ? "A shell on devbox" : Self.room(dev.load?.room)
    )
    .face(14).foregroundStyle(Ink.faint)
    .padding(.horizontal, 4).padding(.top, 16).padding(.bottom, 12)
    Key(
      isOut ? "Sign in" : isFull && !asleep ? "Start anyway" : asleep ? "Power up" : "Start", .main,
      .wide, of: isOut ? nil : asleep ? .wake : .start(made), off: pictures.isBusy
    ) {
      if isOut { return desk.signsIn(it.agent) }
      if asleep { return desk.wakes() }
      starts()
    }
    .onAppear {
      if !given {
        it.agent = dev.settings?.start ?? desk.choices.agent.flatMap(Agent.init) ?? .claude
      }
      if it.text.isEmpty { it.text = dev.drafts[Drafts.newSession] }
      if it.repo == nil { it.repo = (dev.sessions ?? []).first { $0.repo != nil }?.repo }
    }
    .onChange(of: it.text) { dev.drafts[Drafts.newSession] = it.text }
    .task { await dev.look(.agents, .load) }
  }

  private var made: Start {
    var new = it
    new.images = pictures.ids
    if new.repo == nil { new.branch = nil }
    return new
  }
  private func starts() {
    let new = made
    Task {
      guard let id = await desk.does(.start(new))?.id else { return }
      desk.choices.agent = new.agent.rawValue
      desk.dev.drafts[Drafts.newSession] = ""
      Feel.play(.success, .sent)
      desk.finishes()
      desk.go(.session(id))
    }
  }
  private static func room(_ n: Int?) -> String {
    guard let n else { return "Its own copy of the repo" }
    return "Its own copy of the repo. Room for \(n) more"
  }
}

// MARK: Pictures that go with words

/// Pictures and files on their way up, and those that are there.
@MainActor @Observable
final class Pictures {
  struct One: Identifiable {
    let id = UUID()
    let image: UIImage?
    let name: String
    /// What the server calls it, once it has it.
    var up: String?
  }
  private(set) var all: [One] = []
  var ids: [String] { all.compactMap(\.up) }
  var isBusy: Bool { all.contains { $0.up == nil } }

  func takes(_ out: One) { all.removeAll { $0.id == out.id } }
  func clear() { all = [] }

  func add(_ data: Data, name: String, by desk: Desk) {
    let one = One(image: UIImage(data: data)?.preparingThumbnail(of: Self.small(data)), name: name)
    withAnimation(Move.touch) { all.append(one) }
    Task {
      switch await desk.dev.upload(data, name: name) {
      case .taken(let id):
        if let i = all.firstIndex(where: { $0.id == one.id }) { all[i].up = id }
      case .not(let why):
        withAnimation(Move.fold) { all.removeAll { $0.id == one.id } }
        desk.refused("\(name) was not taken." + (why.map { " " + $0 } ?? ""))
      }
    }
  }
  private static func small(_ data: Data) -> CGSize {
    guard let size = UIImage(data: data)?.size, size.width > 0 else {
      return CGSize(width: 162, height: 162)
    }
    let k = 162 / min(size.width, size.height)
    return CGSize(width: size.width * k, height: size.height * k)
  }
  func add(_ items: [PhotosPickerItem], by desk: Desk) {
    for (i, item) in items.enumerated() {
      Task {
        guard let data = try? await item.loadTransferable(type: Data.self) else {
          return desk.refused("The picture was not taken.")
        }
        let kind = item.supportedContentTypes.first?.preferredFilenameExtension ?? "jpg"
        add(data, name: "picture-\(i + 1).\(kind)", by: desk)
      }
    }
  }
}

struct PictureStrip: View {
  let pictures: Pictures
  var body: some View {
    if !pictures.all.isEmpty {
      ScrollView(.horizontal) {
        HStack(spacing: 8) {
          ForEach(pictures.all) { one in
            ZStack {
              if let image = one.image {
                Image(uiImage: image).resizable().scaledToFill()
              } else {
                Ink.raised.overlay { Sign(.file).foregroundStyle(Ink.quiet) }
              }
              if one.up == nil { Color.black.opacity(0.4).overlay { Eyes(.work) } }
            }
            .frame(width: 54, height: 54)
            .clipShape(.rect(cornerRadius: 14, style: .continuous))
            .overlay(alignment: .topTrailing) {
              Button {
                Feel.play(.tick)
                withAnimation(Move.fold) { pictures.takes(one) }
              } label: {
                Sign(.cross, 11, fixed: true).foregroundStyle(.white)
                  .frame(width: 20, height: 20).background(.black.opacity(0.6), in: .circle)
                  .padding(2).contentShape(.rect.inset(by: -8))
              }
              .buttonStyle(.plain).accessibilityLabel("Take \(one.name) out")
            }
            .transition(.scale(scale: 0.6).combined(with: .opacity))
          }
        }
      }
      .scrollIndicators(.hidden)
    }
  }
}

private struct PictureChip: View {
  let pictures: Pictures
  @Environment(Desk.self) private var desk
  @State private var items: [PhotosPickerItem] = []
  var body: some View {
    PhotosPicker(selection: $items, maxSelectionCount: 8, matching: .images) {
      Chip {
        Sign(.image, 15)
        Text("Pictures")
      }
    }
    .onChange(of: items) {
      guard !items.isEmpty else { return }
      pictures.add(items, by: desk)
      items = []
    }
  }
}
