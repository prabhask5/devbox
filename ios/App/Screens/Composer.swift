import Core
import PhotosUI
import SwiftUI
import UniformTypeIdentifiers

/// Where one writes to an agent: it grows, keeps what was typed, and finds files and commands as one types.
struct Composer: View {
  let session: Session
  @Environment(Desk.self) private var desk
  @State private var text = ""
  @State private var pictures = Pictures()
  @State private var plans = false
  @State private var found: [Found]?
  @State private var picks: [PhotosPickerItem] = []
  @State private var isPicking = false
  @State private var isFiling = false
  @State private var isShooting = false
  @FocusState private var writes: Bool

  private var isEmpty: Bool {
    text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && pictures.all.isEmpty
  }

  var body: some View {
    let dev = desk.dev
    let chat = dev.chat(session.id)
    VStack(spacing: 8) {
      offers(chat)
      VStack(alignment: .leading, spacing: 9) {
        PictureStrip(pictures: pictures)
        TextField(
          "", text: $text,
          prompt: Text(
            session.state == .ended ? "Resume it to go on" : "Message \(session.agent.name)"
          ).foregroundStyle(Ink.faint), axis: .vertical
        )
        .face(16.5, most: 1.4).lineLimit(1...7)
        .focused($writes)
        .padding(.trailing, 12)
        .accessibilityLabel("Message")
        keys(chat).padding(.leading, -8)
      }
      .foregroundStyle(Ink.text)
      .padding(.leading, 18).padding(.trailing, 10).padding(.top, 13).padding(.bottom, 10)
      .background(Ink.card.opacity(0.5), in: .rect(cornerRadius: 32, style: .continuous))
      .glassEffect(.regular, in: .rect(cornerRadius: 32, style: .continuous))
    }
    .padding(.horizontal, 12)
    .onAppear {
      text = dev.drafts[Drafts.message(session.id)]
      guard desk.writesAtOnce else { return }
      desk.writesAtOnce = false
      Task {
        // (the keyboard comes once the page is there)
        try? await Task.sleep(for: .milliseconds(560))
        writes = true
      }
    }
    .onChange(of: text) {
      dev.drafts[Drafts.message(session.id)] = text
      Task { await looks() }
    }
    .onChange(of: desk.tookBack) { text = dev.drafts[Drafts.message(session.id)] }
    .photosPicker(
      isPresented: $isPicking, selection: $picks, maxSelectionCount: 8, matching: .images
    )
    .onChange(of: picks) {
      guard !picks.isEmpty else { return }
      pictures.add(picks, by: desk)
      picks = []
    }
    .fileImporter(
      isPresented: $isFiling, allowedContentTypes: [.item], allowsMultipleSelection: true
    ) { result in
      for url in (try? result.get()) ?? [] { takes(url) }
    }
    .fullScreenCover(isPresented: $isShooting) {
      Camera { data in
        isShooting = false
        if let data { pictures.add(data, name: "picture.jpg", by: desk) }
      }
      .ignoresSafeArea()
    }
  }

  private func keys(_ chat: ChatLine) -> some View {
    HStack(spacing: 7) {
      plus
      ScrollView(.horizontal) {
        HStack(spacing: 7) {
          if !chat.models.isEmpty { ChosenModel(chat: chat) }
          Chip(on: plans, action: { plans.toggle() }) {
            Sign(.plan, 15)
            Text("Plan")
          }
        }
        .padding(.trailing, 14)
      }
      .scrollIndicators(.hidden)
      .mask {
        LinearGradient(
          stops: [.init(color: .black, location: 0.92), .init(color: .clear, location: 1)],
          startPoint: .leading, endPoint: .trailing)
      }
      if session.state == .working, isEmpty {
        Round(.stop, "Stop", size: 38, of: .stop(session: session.id)) {
          Task { await desk.does(.stop(session: session.id)) }
        }
      } else {
        let off = isEmpty || pictures.isBusy || session.state == .ended
        Round(.up, "Send", tint: Ink.key, size: 38) { sends(chat) }
          .disabled(off).opacity(off ? 0.5 : 1)
      }
    }
  }

  private func takes(_ url: URL) {
    let may = url.startAccessingSecurityScopedResource()
    defer { if may { url.stopAccessingSecurityScopedResource() } }
    guard let data = try? Data(contentsOf: url) else {
      return desk.refused("\(url.lastPathComponent) was not taken.")
    }
    pictures.add(data, name: url.lastPathComponent, by: desk)
  }

  private var plus: some View {
    Menu {
      Button("Photos and screenshots", systemImage: "photo") { isPicking = true }
      if UIImagePickerController.isSourceTypeAvailable(.camera) {
        Button("Take a picture", systemImage: "camera") { isShooting = true }
      }
      Button("A file of this iPhone", systemImage: "folder") { isFiling = true }
      Button("A file, folder or artifact of devbox", systemImage: "at") { begins("@") }
      Button("A command", systemImage: "command") { begins("/") }
    } label: {
      Sign(.plus, 20, fixed: true).foregroundStyle(Ink.text).frame(width: 38, height: 38)
        .contentShape(.circle)
    }
    .glassEffect(.regular.interactive(), in: .circle)
    .accessibilityLabel("Add")
  }
  private func begins(_ sign: String) {
    text = sign == "/" ? "/" : text + (text.isEmpty || text.hasSuffix(" ") ? "@" : " @")
    writes = true
  }

  // MARK: What is found while one types

  /// The `@word` or the `/word` at the end of what is typed.
  private var asked: (sign: Character, word: String)? {
    if text.hasPrefix("/"), !text.contains(where: \.isWhitespace) {
      return ("/", String(text.dropFirst()))
    }
    guard
      let last = text.split(omittingEmptySubsequences: false, whereSeparator: \.isWhitespace).last,
      last.hasPrefix("@")
    else { return nil }
    return ("@", String(last.dropFirst()))
  }

  private func looks() async {
    guard let it = asked, it.sign == "@" else {
      found = nil
      return
    }
    try? await Task.sleep(for: .milliseconds(140))
    guard asked?.word == it.word else { return }
    let all = await desk.dev.find(it.word, in: session.id)
    if asked?.word == it.word { withAnimation(.easeOut(duration: 0.15)) { found = all ?? [] } }
  }

  @ViewBuilder private func offers(_ chat: ChatLine) -> some View {
    if let it = asked, writes, it.sign == "/" || found != nil {
      let commands =
        it.sign == "/"
        ? chat.commands.filter {
          it.word.isEmpty || $0.name.localizedCaseInsensitiveContains(it.word)
        } : []
      let files = it.sign == "@" ? found ?? [] : []
      ScrollView {
        VStack(spacing: 0) {
          ForEach(files.prefix(20)) { one in
            Offer(
              sign: one.kind == .artifact ? .artifact : .file, name: one.name, about: one.place,
              lit: it.word
            ) { puts("@" + one.value + " ") }
          }
          ForEach(commands.prefix(30)) { one in
            Offer(sign: .slash, name: "/" + one.name, about: one.about, lit: it.word) {
              puts("/" + one.name + " ")
            }
          }
          if files.isEmpty, commands.isEmpty {
            Text("None is called that.").face(15.5).foregroundStyle(Ink.quiet)
              .frame(maxWidth: .infinity, alignment: .leading).padding(13)
          }
        }
        .padding(7)
      }
      .scrollIndicators(.hidden)
      .frame(maxHeight: 230).fixedSize(horizontal: false, vertical: true)
      .background(Ink.card.opacity(0.7), in: .rect(cornerRadius: 28, style: .continuous))
      .glassEffect(.regular, in: .rect(cornerRadius: 28, style: .continuous))
      .transition(.scale(scale: 0.5, anchor: .bottomLeading).combined(with: .opacity))
    }
  }

  private struct Offer: View {
    let sign: Glyph
    let name: String
    let about: String
    let lit: String
    let action: () -> Void
    var body: some View {
      Button {
        Feel.play(.tick)
        action()
      } label: {
        HStack(spacing: 12) {
          Sign(sign)
          Text(words).face(15.5).lineLimit(1).layoutPriority(1)
          Spacer(minLength: 8)
          Text(about).face(13.5).foregroundStyle(Ink.faint).lineLimit(1)
        }
        .foregroundStyle(Ink.text)
        .padding(.horizontal, 14).frame(minHeight: 46)
        .contentShape(.rect)
      }
      .buttonStyle(Gives(scale: 1)).clipShape(.capsule)
    }
    /// The letters that were typed are lit.
    private var words: AttributedString {
      var all = AttributedString(name)
      if !lit.isEmpty, let at = all.range(of: lit, options: .caseInsensitive) {
        all[at].foregroundColor = Ink.mint
      }
      return all
    }
  }
  private func puts(_ value: String) {
    guard let it = asked else { return }
    text = String(text.dropLast(it.word.count + 1)) + value
    found = nil
  }

  private func sends(_ chat: ChatLine) {
    let words = text.trimmingCharacters(in: .whitespacesAndNewlines)
    let (images, plan) = (pictures.ids, plans)
    guard !words.isEmpty || !images.isEmpty, !pictures.isBusy else { return }
    Feel.play(.tap, .sent)
    text = ""
    pictures.clear()
    Task {
      let how = await chat.send(words, images: images, planFirst: plan)
      if !how.isDone { desk.says(how) }
    }
  }
}

/// Its model and its effort, as they are now.
private struct ChosenModel: View {
  let chat: ChatLine
  @Environment(Desk.self) private var desk
  var body: some View {
    let model = Binding<String?>(
      get: { chat.model }, set: { chooses(model: $0 ?? "", effort: chat.effort) })
    let effort = Binding<String?>(
      get: { chat.effort }, set: { chooses(model: chat.model, effort: $0 ?? "") })
    ModelChips(models: chat.models, model: model, effort: effort)
  }
  private func chooses(model: String, effort: String) {
    Feel.play(.tick, .notch)
    Task {
      let how = await chat.choose(model: model, effort: effort)
      if !how.isDone { desk.says(how) }
    }
  }
}

/// iOS's own camera.
private struct Camera: UIViewControllerRepresentable {
  let took: (Data?) -> Void
  func makeUIViewController(context: Context) -> UIImagePickerController {
    let it = UIImagePickerController()
    it.sourceType = .camera
    it.delegate = context.coordinator
    return it
  }
  func updateUIViewController(_ it: UIImagePickerController, context: Context) {}
  func makeCoordinator() -> Hand { Hand(took) }
  final class Hand: NSObject, UIImagePickerControllerDelegate, UINavigationControllerDelegate {
    let took: (Data?) -> Void
    init(_ took: @escaping (Data?) -> Void) { self.took = took }
    func imagePickerController(
      _ picker: UIImagePickerController,
      didFinishPickingMediaWithInfo info: [UIImagePickerController.InfoKey: Any]
    ) { took((info[.originalImage] as? UIImage)?.jpegData(compressionQuality: 0.86)) }
    func imagePickerControllerDidCancel(_ picker: UIImagePickerController) { took(nil) }
  }
}
