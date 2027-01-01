import Core
import SwiftUI

/// What a session changed, file by file, line by line.
struct ChangesPage: View {
  let session: String
  @Environment(Desk.self) private var desk
  @State private var closed: Set<String> = []
  @State private var opened: Set<String> = []
  var body: some View {
    let changes = desk.dev.changes(session)
    let isNone = changes?.files.isEmpty ?? false
    Page(
      back: isNone || changes == nil ? nil : "Changes",
      about: changes.map {
        "\(Say.plural($0.files.count, "file")), \($0.isOnGitHub ? "all on GitHub" : "not on GitHub yet")"
      }
    ) {
      Loaded(changes, .changes(session: session)) { it in
        if it.files.isEmpty {
          Empty(
            .search, "Nothing is changed yet",
            "Every file its agent touches shows here, line by line."
          )
          .padding(.top, 50)
        } else {
          VStack(spacing: 9) {
            ForEach(it.files) { file in
              let isOpen =
                opened.contains(file.path)
                || file.id == it.files.first?.id && !closed.contains(file.path)
              VStack(spacing: 0) {
                Row(
                  .file, file.path, wraps: false,
                  action: {
                    Feel.play(.tick)
                    withAnimation(Move.fold) {
                      if isOpen {
                        opened.remove(file.path)
                        closed.insert(file.path)
                      } else {
                        opened.insert(file.path)
                      }
                    }
                  }
                ) {
                  Text(
                    "+\(file.added)" + (file.removed > 0 ? " −\(file.removed)" : "")
                  ).monospacedDigit()
                }
                if isOpen {
                  DiffView(lines: file.lines).padding(.bottom, 10).transition(.opacity)
                }
              }
              .card()
            }
          }
        }
      } form: {
        Ghost(nil, 220, radius: 24)
        GhostRows(1)
        GhostRows(1)
      }
    }
    .task { await desk.dev.look(.changes(session: session)) }
  }
}

/// The screens its agent photographed.
struct ShotsPage: View {
  let session: String
  @Environment(Desk.self) private var desk
  @Environment(\.colorScheme) private var scheme
  @State private var kind = "All"
  @State private var night: Bool?
  var body: some View {
    let shots = desk.dev.screens(session)
    let all = shots?.list ?? []
    let hasBoth = Set(all.map(\.isNight)).count > 1
    let isNight = night ?? (scheme == .dark)
    let list = all.filter {
      (kind == "All" || $0.isPhone == (kind == "Phone")) && (!hasBoth || $0.isNight == isNight)
    }
    Page(back: all.isEmpty ? nil : "Screens") {
      Loaded(shots, .screens(session: session)) { it in
        if it.list.isEmpty {
          Empty(
            .camera, "No such picture", "Its agent takes them when a change shows on a screen."
          )
          .padding(.top, 50)
        } else {
          Flow(spacing: 8) {
            Segments(["All", "Phone", "Computer"].map { ($0, $0) }, kind, quiet: true) { kind = $0 }
            if hasBoth {
              Segments([(false, "Day"), (true, "Night")], isNight, quiet: true) { night = $0 }
            }
          }
          .padding(.bottom, 14)
          if list.isEmpty {
            Empty(.camera, "No such picture", "There is none of that kind.", small: true)
          }
          LazyVGrid(
            columns: [GridItem(spacing: 12, alignment: .top), GridItem(alignment: .top)],
            spacing: 14
          ) {
            ForEach(list) { one in
              Button {
                desk.go(.shot(session: session, shot: one.id))
              } label: {
                VStack(alignment: .leading, spacing: 6) {
                  Color.clear.aspectRatio(one.isPhone ? 0.66 : 1.35, contentMode: .fit)
                    .overlay(alignment: .top) {
                      Picture(source: one.source, says: one.name, fills: true, most: 420)
                    }
                    .clipShape(.rect(cornerRadius: 18, style: .continuous))
                  HStack(spacing: 6) {
                    Text(one.name).face(14, .semibold).lineLimit(1)
                    Spacer(minLength: 0)
                    if one.before != nil {
                      Text("changed").face(12, .semibold).foregroundStyle(Ink.dark)
                        .padding(.horizontal, 7).padding(.vertical, 2)
                        .background(Ink.lilac, in: .capsule)
                    }
                  }
                }
                .contentShape(.rect)
              }
              .buttonStyle(Gives())
            }
          }
          Text("Taken \(Say.when(it.taken, desk.now))").face(13.5).foregroundStyle(Ink.faint)
            .padding(.top, 14).padding(.leading, 4)
          Key("Take them again", .plain, .wide, of: .takeScreens(session: session)) {
            Task {
              if await desk.does(.takeScreens(session: session)) != nil {
                desk.done("Its agent takes them again")
              }
            }
          }
          .padding(.top, 10)
        }
      } form: {
        Ghost(300, 42, radius: 21)
        HStack(spacing: 12) {
          Ghost(nil, 230, radius: 18)
          Ghost(nil, 230, radius: 18)
        }
        HStack(spacing: 12) {
          Ghost(nil, 230, radius: 18)
          Ghost(nil, 230, radius: 18)
        }
      }
    }
    .task { await desk.dev.look(.screens(session: session)) }
  }
}

/// One picture: as it was and as it is under a line that one pulls, and what should change on it.
struct ShotPage: View {
  let session: String
  let id: String
  @Environment(Desk.self) private var desk
  @State private var at = 0.5
  @State private var compares = true
  /// Where one touched, and what one writes about it.
  @State private var spot: CGPoint?
  @State private var words = ""
  @FocusState private var writes: Bool

  var body: some View {
    let shots = desk.dev.screens(session)
    let shot = shots?.list.first { $0.id == id }
    let open = (shots?.list ?? []).flatMap(\.notes).filter { !$0.isSent }.count
    Page(back: shot.map { "\($0.name), \($0.isPhone ? "phone" : "computer")" }) {
      if let shot {
        if shot.before != nil {
          Segments([(true, "Compare"), (false, "After")], compares, quiet: true) { compares = $0 }
            .padding(.bottom, 12)
        }
        picture(shot).frame(maxWidth: .infinity)
        ForEach(Array(shot.notes.enumerated()), id: \.element.id) { i, note in
          VStack(alignment: .leading, spacing: 3) {
            Text("\(i + 1), on \(shot.name)" + (note.isSent ? ", sent" : "")).face(13.5)
              .foregroundStyle(Ink.faint)
            Text(note.text).face(16)
          }
          .noted()
        }
        if spot != nil { writing(shot) }
        Foot("Touch a place to comment on it. Comments go to the session together.")
      } else if shots != nil {
        Empty(
          .camera, "That picture is gone",
          "Its agent took newer ones, or it was kept for as long as they are."
        )
        .padding(.top, 50)
      } else {
        Loaded(shots, .screens(session: session)) { _ in
          EmptyView()
        } form: {
          Ghost(nil, 440, radius: 26)
        }
      }
    }
    .modifier(
      Sending(
        count: open, agent: desk.dev.session(session)?.agent.name ?? "its agent", session: session)
    )
    .task { await desk.dev.look(.screens(session: session)) }
  }

  private struct Sending: ViewModifier {
    let count: Int
    let agent: String
    let session: String
    @Environment(Desk.self) private var desk
    func body(content: Content) -> some View {
      if count > 0 {
        content.foot {
          Text(Say.plural(count, "comment")).lineLimit(1).frame(
            maxWidth: .infinity, alignment: .leading)
          Key("Send to \(agent)", .main, of: .sendNotes(session: session)) {
            Task {
              if await desk.does(.sendNotes(session: session)) != nil {
                Feel.play(.success, .sent)
                desk.done("Sent", "\(agent) has \(count == 1 ? "it" : "them").")
              }
            }
          }
          .layoutPriority(1)
        }
      } else {
        content
      }
    }
  }

  private func picture(_ shot: Shot) -> some View {
    let both = compares && shot.before != nil
    return Picture(source: shot.source, says: shot.name, most: 1000)
      .overlay {
        GeometryReader { g in
          ZStack(alignment: .topLeading) {
            if both, let before = shot.before {
              Picture(source: before, says: "Before", fills: true, most: 1000)
                .frame(width: g.size.width, height: g.size.height, alignment: .top)
                .clipped()
                .mask(alignment: .leading) { Rectangle().frame(width: g.size.width * at) }
            }
            Color.clear.contentShape(.rect).gesture(
              SpatialTapGesture().onEnded { tap in
                Feel.play(.tap)
                withAnimation(Move.touch) {
                  spot = CGPoint(
                    x: tap.location.x / g.size.width, y: tap.location.y / g.size.height)
                }
                writes = true
              })
            ForEach(Array(shot.notes.enumerated()), id: \.element.id) { i, note in
              pin("\(i + 1)").position(x: note.x * g.size.width, y: note.y * g.size.height)
            }
            if let spot {
              pin("•").position(x: spot.x * g.size.width, y: spot.y * g.size.height)
                .transition(.scale(scale: 0.3))
            }
            if both { handle(g.size) }
          }
        }
      }
      .clipShape(.rect(cornerRadius: 26, style: .continuous))
      .frame(maxHeight: 560)
      .padding(.bottom, 14)
  }
  private func handle(_ size: CGSize) -> some View {
    ZStack {
      Rectangle().fill(Ink.glow).frame(width: 3).shadow(color: Ink.glow, radius: 7)
      Sign(.sides, 20, fixed: true).foregroundStyle(.white).frame(width: 44, height: 44)
        .glassEffect(.regular.tint(.black.opacity(0.4)), in: .circle)
    }
    .frame(width: 44)
    .contentShape(.rect)
    .position(x: size.width * at, y: size.height / 2)
    .gesture(
      DragGesture(minimumDistance: 0, coordinateSpace: .global).onChanged {
        at = min(0.98, max(0.02, at + ($0.translation.width - pulled) / size.width))
        pulled = $0.translation.width
      }
      .onEnded { _ in pulled = 0 }
    )
    .accessibilityLabel("Before and after")
    .accessibilityAdjustableAction { at = min(1, max(0, at + ($0 == .increment ? 0.25 : -0.25))) }
  }
  @State private var pulled = 0.0

  private func pin(_ words: String) -> some View {
    Text(words).font(Letters.font(14, .bold)).foregroundStyle(Ink.dark)
      .frame(width: 28, height: 28)
      .background(
        Ink.lilac,
        in: UnevenRoundedRectangle(
          topLeadingRadius: 14, bottomLeadingRadius: 3, bottomTrailingRadius: 14,
          topTrailingRadius: 14)
      )
      .allowsHitTesting(false)
  }

  private func writing(_ shot: Shot) -> some View {
    VStack(alignment: .trailing, spacing: 8) {
      TextField(
        "", text: $words, prompt: Text("What should change here?").foregroundStyle(Ink.faint),
        axis: .vertical
      )
      .face(16, most: 1.4).lineLimit(2...6).focused($writes)
      .accessibilityLabel("What should change here?")
      HStack(spacing: 8) {
        Key("Cancel", .plain, .small) {
          withAnimation(Move.fold) { spot = nil }
          writes = false
        }
        Key("Add", .main, .small, waits: adds, off: words.isEmpty) { add(shot) }
      }
    }
    .noted()
  }
  @State private var adds = false
  private func add(_ shot: Shot) {
    guard let spot, !adds else { return }
    adds = true
    Task {
      let done = await desk.does(
        .noteOnScreen(
          session: session, shot: shot.id, id: UUID().uuidString.lowercased(), x: spot.x,
          y: spot.y, words))
      adds = false
      guard done != nil else { return }
      words = ""
      writes = false
      withAnimation(Move.fold) { self.spot = nil }
    }
  }
}

extension View {
  /// A comment: lilac at its side.
  func noted() -> some View {
    frame(maxWidth: .infinity, alignment: .leading)
      .padding(12)
      .background {
        let shape = RoundedRectangle(cornerRadius: 18, style: .continuous)
        shape.fill(Ink.card)
        shape.fill(Ink.lilac.opacity(0.16))
        shape.strokeBorder(Ink.lilac.opacity(0.4), lineWidth: 1.5)
      }
      .padding(.bottom, 8)
  }
}
