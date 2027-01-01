import Core
import SwiftUI

/// One session: its chat, its terminal and its artifacts, beside each other.
struct SessionPage: View {
  let id: String
  @Environment(Desk.self) private var desk
  @Environment(\.screen) private var screen
  @Environment(\.accessibilityReduceMotion) private var calm
  @Environment(\.colorScheme) private var scheme
  @State private var side = Part.chat
  @State private var finds = false
  /// Its terminal was looked at: it stays open beside the chat.
  @State private var hasTerminal = false
  /// How far the line of light has come that uncovers the terminal.
  @State private var line = 1.0
  /// The session as it was last, so that the page stands while the list is read anew.
  @State private var was: Session?

  enum Part: Hashable { case chat, terminal, artifact }

  var body: some View {
    let dev = desk.dev
    let session = dev.session(id) ?? was
    Group {
      if dev.sessions != nil, dev.session(id) == nil {
        Closed()
      } else if let session {
        inside(session)
      } else {
        Page(back: nil) {
          Loaded(dev.sessions, .sessions) { _ in
            EmptyView()
          } form: {
            ChatShape()
          }
        }
      }
    }
    .onChange(of: dev.session(id), initial: true) { if let it = dev.session(id) { was = it } }
    .task { await dev.look(.sessions) }
    .onDisappear { dev.leaveTerminal(id) }
  }

  @ViewBuilder private func inside(_ session: Session) -> some View {
    let isShell = session.agent == .terminal
    let parts = parts(session)
    let showsTerminal = isShell || side == .terminal
    ZStack(alignment: .top) {
      Ground()
      if !isShell {
        ChatView(session: session)
          .opacity(side == .chat ? 1 : 0).allowsHitTesting(side == .chat)
          .accessibilityHidden(side != .chat)
      }
      if side == .artifact { SessionArtifacts(session: session).transition(.opacity) }
      if hasTerminal || isShell {
        TerminalPane(session: session, line: desk.dev.terminal(id), finds: $finds)
          .mask {
            // (the light goes from the bottom to the top, and the terminal is under it)
            Rectangle().scaleEffect(y: showsTerminal ? line : 0, anchor: .bottom)
          }
          .overlay(alignment: .bottom) {
            if line < 1 {
              Capsule().fill(Ink.glow).frame(height: 3).shadow(color: Ink.glow, radius: 8)
                .offset(y: -line * screen.height)
            }
          }
          .allowsHitTesting(showsTerminal)
          .accessibilityHidden(!showsTerminal)
      }
      Tops(title: nil) {
        if isShell {
          HStack(spacing: 8) {
            Light(session.state)
            Text(session.note ?? session.title).face(14, .semibold, most: 1.2).lineLimit(1)
          }
          .padding(.horizontal, 15).frame(height: 44).glassEffect(.regular, in: .capsule)
        } else {
          Segments(parts, side, marks: stirs(session) ? [.artifact] : []) { to($0) }
        }
        if showsTerminal { Round(.search, "Find", on: finds) { finds.toggle() } }
        Round(.more, "Details") { desk.opens { DetailsSheet(session: session) } }
      }
      .environment(\.colorScheme, showsTerminal ? .dark : scheme)
    }
    .simultaneousGesture(swipe(parts), isEnabled: !showsTerminal)
  }

  private func stirs(_ session: Session) -> Bool {
    session.artifacts.contains {
      desk.dev.stirred[$0].map { desk.now.timeIntervalSince($0) < 5 } ?? false
    }
  }
  private func parts(_ session: Session) -> [(Part, String)] {
    [(.chat, "Chat"), (.terminal, "Terminal")]
      + (session.artifacts.isEmpty ? [] : [(.artifact, "Artifact")])
  }

  private func to(_ new: Part) {
    guard new != side else { return }
    Window.key?.endEditing(true)
    finds = false
    if new == .terminal {
      hasTerminal = true
      side = .terminal
      guard !calm else { return }
      line = 0
      withAnimation(.timingCurve(0.2, 0.9, 0.3, 1, duration: 0.46)) { line = 1 }
    } else {
      withAnimation(.easeOut(duration: 0.24)) { side = new }
    }
  }

  /// Over 60 points, and more than twice as far across as along.
  private func swipe(_ parts: [(Part, String)]) -> some Gesture {
    DragGesture(minimumDistance: 24).onEnded { it in
      let (x, y) = (it.translation.width, it.translation.height)
      guard abs(x) > 60, abs(x) > 2 * abs(y), it.startLocation.x > 30,
        let at = parts.firstIndex(where: { $0.0 == side })
      else { return }
      let next = at + (x < 0 ? 1 : -1)
      guard parts.indices.contains(next) else { return }
      Feel.play(.tick, .latch)
      to(parts[next].0)
    }
  }

  private struct Closed: View {
    @Environment(Desk.self) private var desk
    var body: some View {
      Page(back: nil) {
        Empty(
          .drawer, "That session is closed",
          "Look for it in History: for 7 days it can be picked up where it stopped."
        ) { Key("Open History", .main) { desk.turn(to: .history) } }
        .padding(.top, 50)
      }
    }
  }
}

struct ChatShape: View {
  var body: some View {
    Color.clear.frame(height: 90)
    Ghost(240, 48, radius: 18)
    Ghost(270, 13)
    Ghost(210, 13)
    Ghost(nil, 120, radius: 20)
    Ghost(240, 13)
    Ghost(nil, 90, radius: 20)
  }
}

/// The artifacts its agent worked on, one after the other.
private struct SessionArtifacts: View {
  let session: Session
  @Environment(Desk.self) private var desk
  @State private var chosen: String?
  var body: some View {
    let dev = desk.dev
    let id = chosen ?? session.artifact ?? session.artifacts.first ?? ""
    ArtifactBody(id: id, session: session) {
      Flow {
        ForEach(session.artifacts, id: \.self) { one in
          Chip(on: one == id, action: { chosen = one }) {
            Text(dev.artifacts?.list.first { $0.id == one }?.title ?? "Deleted")
            if let at = dev.stirred[one], desk.now.timeIntervalSince(at) < 5 {
              Light(Ink.lilac, glows: true)
            }
          }
        }
        Chip(action: { desk.turn(to: .artifacts) }) {
          Sign(.all, 15)
          Text("All")
        }
      }
      .padding(.bottom, 14)
    }
    .id(id)
  }
}

/// What an agent that its agent started says and does.
struct HelperPage: View {
  let session: String
  let id: String
  let title: String
  @Environment(Desk.self) private var desk
  var body: some View {
    let dev = desk.dev
    let helper = helper
    Page(back: title, size: 23) {
      EmptyView()
    } tools: {
      if let helper {
        Text(Say.span((helper.ended ?? desk.now).timeIntervalSince(helper.since))).monospacedDigit()
          .face(14, .semibold, most: 1.2).padding(.horizontal, 15).frame(height: 44)
          .glassEffect(.regular, in: .capsule)
      }
    } content: {
      Loaded(dev.helper(id, of: session), .helper(session: session, id)) { items in
        VStack(alignment: .leading, spacing: 14) {
          ForEach(items) { ItemView(item: $0, session: session, sending: nil) }
        }
      } form: {
        ChatShape()
      }
    }
    .foot {
      Text(helper?.ended == nil ? "It reports back to its agent" : "It has reported back")
        .frame(maxWidth: .infinity, alignment: .leading)
      if helper?.ended == nil { Eyes(.work).padding(.trailing, 8) }
    }
    .task { await dev.look(.helper(session: session, id)) }
  }
  private var helper: Helper? {
    for item in desk.dev.chat(session).items ?? [] {
      if case .helpers(let all) = item.what, let it = all.first(where: { $0.id == id }) {
        return it
      }
    }
    return nil
  }
}
