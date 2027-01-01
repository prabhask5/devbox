import Core
import SwiftUI

/// One artifact: read, ticked, commented, written in; and how it was before.
struct ArtifactPage: View {
  let id: String
  @Environment(Desk.self) private var desk
  @State private var isRaw = false
  /// The version that is looked at; nil: as it is.
  @State private var version: Int?
  @State private var showsVersions = false

  var body: some View {
    let whole = desk.dev.artifact(id)
    ArtifactBody(id: id, session: nil, isRaw: isRaw, version: version) { EmptyView() }
      .overlay(alignment: .top) {
        Tops(title: nil) {
          if let whole {
            Round(.pin, "Pin", on: whole.info.isPinned, of: .pin(id, !whole.info.isPinned)) {
              desk.pin(whole.info)
            }
            Round(.clock, "Versions", on: showsVersions) {
              withAnimation(Move.sheet) {
                showsVersions.toggle()
                version = nil
              }
            }
            Round(.raw, "Markdown", on: isRaw) {
              withAnimation(.easeOut(duration: 0.2)) { isRaw.toggle() }
            }
            more(whole)
          }
        }
      }
      .modifier(Versions(whole: showsVersions ? whole : nil, at: $version, shown: $showsVersions))
  }

  private func more(_ whole: Artifact) -> some View {
    Menu {
      Button("Copy as markdown", systemImage: "doc.on.doc") { desk.copy(whole.markdown) }
      ShareLink(
        item: MarkdownFile(title: whole.info.title, text: whole.markdown),
        preview: SharePreview(whole.info.title)
      ) { Label("Share as a file", systemImage: "square.and.arrow.up") }
      Button("Rename", systemImage: "pencil") { desk.opens { RenameArtifact(one: whole.info) } }
      ArtifactMenu(one: whole.info)
    } label: {
      Sign(.more, 20, fixed: true).foregroundStyle(Ink.text).frame(width: 44, height: 44)
        .contentShape(.circle)
    }
    .glassEffect(.regular.interactive(), in: .circle)
    .accessibilityLabel("More")
  }
}

private struct RenameArtifact: View {
  let one: ArtifactInfo
  @Environment(Desk.self) private var desk
  @State private var title = ""
  var body: some View {
    Titled("Rename it")
    Field("Name", one.title, $title, done: saves)
    Key("Save", .main, .wide, of: .renameArtifact(one.id, title), off: title.isEmpty) { saves() }
      .onAppear { title = one.title }
  }
  private func saves() {
    guard !title.isEmpty else { return }
    Task { if await desk.does(.renameArtifact(one.id, title)) != nil { desk.finishes() } }
  }
}

/// An artifact as a file that leaves the app.
private nonisolated struct MarkdownFile: Transferable {
  let title: String
  let text: String
  static var transferRepresentation: some TransferRepresentation {
    FileRepresentation(exportedContentType: .plainText) { it in
      let name = it.title.replacing("/", with: "-").prefix(80)
      let at = URL.temporaryDirectory.appending(path: "\(name).md")
      try it.text.write(to: at, atomically: true, encoding: .utf8)
      return SentTransferredFile(at)
    }
  }
}

/// How it was: one pulls along its versions.
private struct Versions: ViewModifier {
  let whole: Artifact?
  @Binding var at: Int?
  @Binding var shown: Bool
  @Environment(Desk.self) private var desk
  @State private var wide = 1.0

  func body(content: Content) -> some View {
    if let whole, !whole.versions.isEmpty {
      content.stands { panel(whole, whole.versions.sorted { $0.number < $1.number }) }
    } else {
      content
    }
  }

  private func panel(_ whole: Artifact, _ all: [Version]) -> some View {
    let now = all.first { $0.number == at } ?? all[all.count - 1]
    let i = all.firstIndex(of: now) ?? 0
    return VStack(spacing: 8) {
      HStack(spacing: 9) {
        VStack(alignment: .leading, spacing: 0) {
          Text("Version \(i + 1) of \(all.count)").face(15.5, .semibold)
          Text("\(now.note.isEmpty ? now.by.name : now.note), \(Say.when(now.at, desk.now))")
            .face(13.5).foregroundStyle(Ink.faint).lineLimit(1)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        Key(
          "Restore", .main, .small, of: .restoreVersion(artifact: whole.id, now.number),
          off: i == all.count - 1
        ) { restore(whole.id, now.number) }
      }
      track(all, i)
    }
    .foregroundStyle(Ink.text)
    .padding(.horizontal, 18).padding(.top, 12).padding(.bottom, 16)
    .background(Ink.card.opacity(0.6), in: .rect(cornerRadius: 30, style: .continuous))
    .glassEffect(.regular, in: .rect(cornerRadius: 30, style: .continuous))
    .padding(.horizontal, 16)
  }
  private func restore(_ id: String, _ number: Int) {
    Task {
      guard await desk.does(.restoreVersion(artifact: id, number)) != nil else { return }
      at = nil
      shown = false
      desk.done("It is as it was then", "As a new version.")
    }
  }

  private func track(_ all: [Version], _ i: Int) -> some View {
    ZStack(alignment: .leading) {
      Capsule().fill(Ink.high).frame(height: 3)
      ForEach(Array(all.enumerated()), id: \.offset) { k, one in
        Circle().fill(one.by == .you ? Ink.text : Ink.peach).frame(width: 11, height: 11)
          .position(x: x(k, all.count), y: 15)
      }
      Color.clear.frame(width: 44, height: 30)
        .glassEffect(.regular.interactive(), in: .capsule)
        .position(x: x(i, all.count), y: 15)
    }
    .frame(height: 30)
    .onGeometryChange(for: Double.self) {
      $0.size.width
    } action: {
      wide = $0
    }
    .contentShape(.rect)
    .gesture(
      DragGesture(minimumDistance: 0).onChanged {
        goes(to: Int(($0.location.x / wide * Double(max(1, all.count - 1))).rounded()), all, i)
      }
    )
    .accessibilityElement()
    .accessibilityLabel("Versions")
    .accessibilityValue("\(i + 1) of \(all.count)")
    .accessibilityAdjustableAction { goes(to: i + ($0 == .increment ? 1 : -1), all, i) }
  }
  private func goes(to k: Int, _ all: [Version], _ i: Int) {
    let to = min(all.count - 1, max(0, k))
    guard to != i else { return }
    Feel.play(.tick, .notch)
    withAnimation(Move.touch) { at = to == all.count - 1 ? nil : all[to].number }
  }
  private func x(_ i: Int, _ n: Int) -> Double {
    22 + (wide - 44) * (n < 2 ? 1 : Double(i) / Double(n - 1))
  }
}

/// What an artifact says, on its own page or beside its session.
struct ArtifactBody<Top: View>: View {
  let id: String
  /// The session it stands beside: what is written to it goes there.
  let session: Session?
  var isRaw = false
  var version: Int?
  @ViewBuilder let top: Top
  @Environment(Desk.self) private var desk
  /// The element that is touched, written in, or commented.
  @State private var touched: String?
  @State private var edits: String?
  @State private var comments: String?
  @State private var words = ""
  /// As it was when one began to look, and what is new since then.
  @State private var before: Artifact?
  @State private var new: Set<String> = []
  @State private var changed: [String: Compared] = [:]

  var body: some View {
    let dev = desk.dev
    let now = dev.artifact(id)
    let drafts = (now?.comments ?? []).count { $0.state == .draft }
    page(now)
      .modifier(
        SendBar(id: id, session: session, whole: now, count: version == nil && !isRaw ? drafts : 0)
      )
      .task(id: version) {
        if let version {
          await dev.look(.version(artifact: id, version))
        } else {
          await dev.look(.artifact(id), .artifacts)
        }
      }
      .onChange(of: now, initial: true) { if let now { compares(now) } }
      .onDisappear { letGo() }
  }
  private var isInBin: Bool { desk.dev.artifacts?.bin.contains { $0.id == id } ?? false }

  /// What is new is lit for as long as one needs to see it.
  private func compares(_ now: Artifact) {
    defer { before = now }
    guard let before, before != now else { return }
    let it = now.changes(since: before)
    withAnimation(.easeOut(duration: 0.3)) { (new, changed) = (it.new, it.changed) }
    Task {
      try? await Task.sleep(for: .seconds(8))
      withAnimation(.easeOut(duration: 0.6)) { (new, changed) = ([], [:]) }
    }
  }

  private func page(_ now: Artifact?) -> some View {
    let shown = version == nil ? now : desk.dev.version(version ?? 0, of: id) ?? now
    return ArtifactScroll {
      top
      if desk.dev.missing(.artifact(id)) == .gone || now == nil && isInBin {
        gone.padding(.top, 50)
      } else {
        Loaded(shown, .artifact(id)) { it in
          if isRaw {
            Text(it.markdown).face(13, .medium, .code).lineSpacing(6).textSelection(.enabled)
              .frame(maxWidth: .infinity, alignment: .leading)
          } else {
            elements(it)
          }
        } form: {
          Ghost(260, 28, radius: 10)
          Ghost(nil, 13)
          Ghost(280, 13)
          Ghost(nil, 74, radius: 18)
          Ghost(130, 18)
          Ghost(nil, 13)
          Ghost(300, 13)
        }
      }
    }
  }

  private var gone: some View {
    Empty(
      .drawer, "That artifact is not here",
      "It was deleted. Look in Recently deleted, where it stays for 30 days."
    ) {
      if isInBin {
        Key("Put it back", .main, of: .restoreArtifact(id)) {
          Task {
            if await desk.does(.restoreArtifact(id)) != nil { await desk.dev.read(.artifact(id)) }
          }
        }
      } else {
        Key("See all artifacts", .main) { desk.turn(to: .artifacts) }
      }
    }
  }

  private func elements(_ it: Artifact) -> some View {
    let isOld = version != nil
    return VStack(alignment: .leading, spacing: 13) {
      ForEach(it.elements) { element in
        VStack(alignment: .leading, spacing: 9) {
          if edits == element.id { editor(element) } else { line(element, isOld) }
          if comments == element.id { writing(element) }
          ForEach(it.comments.filter { $0.element == element.id }) {
            CommentView(comment: $0, artifact: id, by: it.sessions.first?.agent)
          }
        }
      }
      // (those of an element that is not there any more)
      ForEach(it.comments.filter { one in !it.elements.contains { $0.id == one.element } }) {
        CommentView(comment: $0, artifact: id, by: it.sessions.first?.agent)
      }
      if let writing = it.writing, !isOld {
        HStack(spacing: 10) {
          Eyes(.work)
          Text("\(writing.name) is writing").face(15, .semibold).foregroundStyle(Ink.quiet)
        }
      }
      Text("\(it.info.by.name), \(Say.when(it.info.changed, desk.now))").face(13.5)
        .foregroundStyle(Ink.faint).padding(.top, 8)
    }
    .modifier(OpensArtifacts())
  }

  @ViewBuilder private func line(_ element: Element, _ isOld: Bool) -> some View {
    ElementView(
      element: element, changed: changed[element.id],
      tick: isOld
        ? nil
        : { on in Task { await desk.does(.tick(artifact: id, element: element.id, on)) } }
    )
    .frame(maxWidth: .infinity, alignment: .leading)
    .background {
      if touched == element.id || new.contains(element.id) {
        RoundedRectangle(cornerRadius: 12, style: .continuous).fill(Ink.lilac.opacity(0.2))
          .padding(.horizontal, -8).padding(.vertical, -4)
      }
    }
    .contentShape(.rect)
    .onTapGesture {
      guard !isOld else { return }
      Feel.play(.tap)
      withAnimation(.easeOut(duration: 0.15)) {
        touched = touched == element.id ? nil : element.id
      }
    }
    if touched == element.id {
      HStack(spacing: 6) {
        Key("Comment", .glass, .small, sign: .comment) {
          words = desk.dev.drafts[Drafts.comment(id, element.id)]
          withAnimation(Move.menu) { (touched, comments) = (nil, element.id) }
        }
        Key("Edit", .glass, .small, sign: .raw) { edit(element) }
      }
      .transition(.scale(scale: 0.3, anchor: .topLeading).combined(with: .opacity))
    }
  }

  // MARK: Writing in it

  private func edit(_ element: Element) {
    letGo()
    words = element.markdown
    withAnimation(.easeOut(duration: 0.2)) { (touched, comments, edits) = (nil, nil, element.id) }
    // an agent leaves it alone meanwhile
    Task { await desk.dev.press(.hold(artifact: id, element: element.id, true)) }
  }
  private func letGo() {
    guard let old = edits else { return }
    edits = nil
    Task { await desk.dev.press(.hold(artifact: id, element: old, false)) }
  }
  private func editor(_ element: Element) -> some View {
    Writing(hint: "Write, or begin a line with # or - [ ].", words: $words, verb: "Save") {
      letGo()
    } done: {
      let (new, old) = (words, element.markdown)
      guard new != old else { return letGo() }
      guard await desk.does(.edit(artifact: id, element: element.id, markdown: new)) != nil
      else { return }
      letGo()
      desk.undo("Saved") {
        await desk.does(.edit(artifact: id, element: element.id, markdown: old))
      }
    }
  }
  private func writing(_ element: Element) -> some View {
    Writing(hint: "What should change?", words: $words, verb: "Add") {
      withAnimation(Move.fold) { comments = nil }
    } done: {
      let done = await desk.does(
        .comment(
          artifact: id, element: element.id, id: UUID().uuidString.lowercased(), words: nil, words))
      guard done != nil else { return }
      withAnimation(Move.fold) { comments = nil }
      words = ""
      desk.dev.drafts[Drafts.comment(id, element.id)] = ""
    }
    .onChange(of: words) {
      if comments == element.id { desk.dev.drafts[Drafts.comment(id, element.id)] = words }
    }
  }
}

/// Comments that wait go to the session it stands beside, or to one that is chosen.
private struct SendBar: ViewModifier {
  let id: String
  let session: Session?
  let whole: Artifact?
  let count: Int
  @Environment(Desk.self) private var desk
  func body(content: Content) -> some View {
    if count > 0 {
      content.foot {
        Text(session != nil ? "To this session" : "Who should do it?")
          .frame(maxWidth: .infinity, alignment: .leading)
        button
      }
    } else {
      content
    }
  }
  @ViewBuilder private var button: some View {
    let verb = "Send \(Say.plural(count, "comment"))"
    if let session {
      Key(verb, .main, of: .sendComments(artifact: id, to: session.id), sign: .up) {
        sends(to: session.id)
      }
    } else {
      Menu {
        ForEach(whole?.sessions ?? []) { one in
          Button {
            sends(to: one.id)
          } label: {
            Text(one.title)
            Text(one.about)
          }
        }
        Button("A new session", systemImage: "plus") { sends(to: Deed.newSession) }
      } label: {
        HStack(spacing: 7) {
          Sign(.up, 16)
          Text(verb).face(15, .semibold)
        }
        .foregroundStyle(Ink.onKey).padding(.horizontal, 18).frame(minHeight: 42)
        .background(Ink.key, in: .capsule)
      }
    }
  }
  private func sends(to: String) {
    let one = count == 1
    Task {
      guard let answer = await desk.does(.sendComments(artifact: id, to: to)) else { return }
      Feel.play(.success, .sent)
      desk.done("Sent", one ? "It is on it." : "It is on them.")
      if to == Deed.newSession, let new = answer.id { desk.go(.session(new)) }
    }
  }
}

/// Words in place, with what ends them.
private struct Writing: View {
  let hint: String
  @Binding var words: String
  let verb: String
  let off: () -> Void
  let done: () async -> Void
  @State private var works = false
  @FocusState private var writes: Bool
  init(
    hint: String, words: Binding<String>, verb: String, off: @escaping () -> Void,
    done: @escaping () async -> Void
  ) { (self.hint, _words, self.verb, self.off, self.done) = (hint, words, verb, off, done) }
  var body: some View {
    VStack(alignment: .trailing, spacing: 8) {
      TextField("", text: $words, prompt: Text(hint).foregroundStyle(Ink.faint), axis: .vertical)
        .face(16, most: 1.5).lineLimit(2...14).focused($writes).accessibilityLabel(hint)
      HStack(spacing: 8) {
        Key("Cancel", .plain, .small, action: off)
        Key(verb, .main, .small, waits: works, off: words.isEmpty) {
          works = true
          Task {
            await done()
            works = false
          }
        }
      }
    }
    .noted()
    .onAppear { writes = true }
  }
}

private struct ArtifactScroll<Content: View>: View {
  @ViewBuilder let content: Content
  @Environment(\.screen) private var screen
  @Environment(\.leaf) private var leaf
  @Environment(Desk.self) private var desk
  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: 0) { content }
        .foregroundStyle(Ink.text)
        .padding(.top, screen.top + 62).padding(.horizontal, 18)
        .padding(.bottom, max(44, desk.feet[leaf] ?? 0) + 24 + desk.keyboard)
        .frame(maxWidth: .infinity, minHeight: screen.height, alignment: .topLeading)
    }
    .scrollIndicators(.hidden)
    .scrollDismissesKeyboard(.interactively)
    .dissolves(keys: true, foot: (desk.feet[leaf] ?? 0) > 0 ? (desk.feet[leaf] ?? 0) + 30 : 0)
    .ignoresSafeArea()
    .background { Ground() }
  }
}

/// A comment: waiting, being done, or done and folded.
private struct CommentView: View {
  let comment: Comment
  let artifact: String
  let by: Agent?
  @Environment(Desk.self) private var desk
  @State private var isOpen = false
  @State private var reply = ""
  var body: some View {
    Group {
      if comment.state == .done, !isOpen {
        HStack(spacing: 9) {
          Sign(.tick, 17).foregroundStyle(Ink.mint)
          Text(comment.answer ?? comment.text).face(15).foregroundStyle(Ink.quiet)
            .frame(maxWidth: .infinity, alignment: .leading)
          Key("Reopen", .plain, .small) { withAnimation(Move.fold) { isOpen = true } }
        }
      } else {
        VStack(alignment: .leading, spacing: 9) {
          Text(comment.text).face(16)
          if let answer = comment.answer, !answer.isEmpty {
            Text(answer).face(14.5).foregroundStyle(Ink.quiet)
          }
          if let said = comment.reply, !said.isEmpty { Text(said).face(15) }
          if comment.state == .sent {
            HStack(spacing: 8) {
              Eyes(.work, wide: 26)
              Text("\(by?.name ?? "Its agent") is on it").face(13.5).foregroundStyle(Ink.faint)
            }
          } else {
            answers
          }
        }
      }
    }
    .noted()
  }
  private var answers: some View {
    HStack(spacing: 8) {
      TextField("", text: $reply, prompt: Text("Reply").foregroundStyle(Ink.faint), axis: .vertical)
        .face(15, most: 1.4).lineLimit(1...4).accessibilityLabel("Reply")
      if !reply.isEmpty {
        Key("Send", .main, .small, of: .reply(artifact: artifact, comment: comment.id, reply)) {
          sends()
        }
      }
      if comment.state == .draft {
        Key("", .plain, .small, of: .dropComment(artifact: artifact, comment.id), sign: .bin) {
          Task { await desk.does(.dropComment(artifact: artifact, comment.id)) }
        }
        .accessibilityLabel("Take the comment out")
      }
    }
    .padding(.leading, 14).padding(.trailing, 6).frame(minHeight: 44)
    .background(Ink.field, in: .rect(cornerRadius: 16, style: .continuous))
  }
  private func sends() {
    let words = reply
    Task {
      guard await desk.does(.reply(artifact: artifact, comment: comment.id, words)) != nil
      else { return }
      reply = ""
      isOpen = false
    }
  }
}

/// A link names it, and nobody has written it yet.
struct UnwrittenPage: View {
  let title: String
  @Environment(Desk.self) private var desk
  var body: some View {
    Page(back: nil) {
      Empty(
        .press, "No artifact is called \(title)",
        "A link names it, but nobody has written it yet."
      ) {
        Key("Start it", .main, of: .newArtifact(title: title)) { desk.newArtifact(title) }
      }
      .padding(.top, 50)
    }
  }
}
