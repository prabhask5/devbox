import Core
import SwiftUI

/// What an agent wrote: paragraphs, lists, code, tables, pictures. Links open in Safari, those of artifacts in DevRex.
struct WrittenView: View {
  let it: Written
  var size = 16.0
  init(_ markdown: String, size: Double = 16) {
    (it, self.size) = (Written(markdown: markdown), size)
  }
  init(_ it: Written, size: Double = 16) { (self.it, self.size) = (it, size) }
  var body: some View {
    VStack(alignment: .leading, spacing: 11) {
      ForEach(it.blocks) { BlockView(it: $0, size: size) }
    }
    .modifier(OpensArtifacts())
  }
}

/// A link to an artifact leads to it, and not out of the app.
struct OpensArtifacts: ViewModifier {
  @Environment(Desk.self) private var desk
  func body(content: Content) -> some View {
    content.environment(
      \.openURL,
      OpenURLAction { url in
        guard url.scheme == "devrex-artifact" else { return .systemAction }
        let name = URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems?.first?.value
        desk.open(artifact: name ?? "")
        return .handled
      })
  }
}

/// Words with their bold, their code and their links.
struct WordsView: View {
  let words: Words
  var size = 16.0
  var weight = Font.Weight.regular
  var kind = Letters.Kind.text
  @ScaledMetric(relativeTo: .body) private var unit = 1.0
  init(
    _ words: Words, size: Double = 16, weight: Font.Weight = .regular,
    kind: Letters.Kind = .text
  ) { (self.words, self.size, self.weight, self.kind) = (words, size, weight, kind) }
  init(line: String, size: Double = 16, weight: Font.Weight = .regular, kind: Letters.Kind = .text)
  {
    self.init(Written.line(markdown: line), size: size, weight: weight, kind: kind)
  }
  var body: some View {
    Text(Self.made(words, size: size * min(unit, 1.7), weight: weight, kind: kind))
      .lineSpacing(size * 0.2)
      .fixedSize(horizontal: false, vertical: true)
      .tint(Ink.mint)
  }

  static func made(
    _ words: Words, size: Double, weight: Font.Weight, kind: Letters.Kind
  ) -> AttributedString {
    var all = AttributedString()
    for run in words.runs {
      var one = AttributedString(run.image?.says ?? run.text)
      let code = run.style.contains(.code)
      let bold = run.style.contains(.bold)
      var font = Letters.font(
        code ? size * 0.88 : size, bold ? .semibold : weight, code ? .code : kind)
      if run.style.contains(.italic) { font = font.italic() }
      one.font = font
      if code { one.foregroundColor = Ink.mint }
      if run.style.contains(.struck) { one.strikethroughStyle = .single }
      if run.style.contains(.underlined) { one.underlineStyle = .single }
      if run.style.contains(.marked) { one.backgroundColor = Ink.lilac.opacity(0.33) }
      switch run.link {
      case .away(let url):
        one.link = url
        one.underlineStyle = .single
      case .artifact(let name):
        var parts = URLComponents()
        (parts.scheme, parts.host) = ("devrex-artifact", "open")
        parts.queryItems = [URLQueryItem(name: "title", value: name)]
        one.link = parts.url
      case .within, .footnote, nil: break
      }
      all += one
    }
    return all
  }
}

private struct BlockView: View {
  let it: Block
  let size: Double
  var body: some View {
    switch it.what {
    case .heading(let level, let words):
      WordsView(
        words, size: level <= 1 ? 24 : level == 2 ? 20 : 17.5, weight: .bold, kind: .title
      )
      .padding(.top, 5)
      .accessibilityAddTraits(.isHeader)
    case .paragraph(let words, _): WordsView(words, size: size)
    case .list(let list):
      VStack(alignment: .leading, spacing: 6) {
        ForEach(Array(list.items.enumerated()), id: \.element.id) { i, item in
          HStack(alignment: .firstTextBaseline, spacing: 9) {
            if let done = item.isDone {
              Sign(done ? .tick : .stop, 15).foregroundStyle(done ? Ink.mint : Ink.gray)
            } else if let start = list.start {
              Text("\(start + i).").face(size).monospacedDigit().foregroundStyle(Ink.faint)
            } else {
              Circle().fill(Ink.mint).frame(width: 5, height: 5).offset(y: -3)
            }
            VStack(alignment: .leading, spacing: 6) {
              ForEach(item.blocks) { BlockView(it: $0, size: size) }
            }
          }
        }
      }
    case .terms(let all):
      ForEach(all) { one in
        VStack(alignment: .leading, spacing: 3) {
          ForEach(Array(one.names.enumerated()), id: \.offset) {
            WordsView($0.element, size: size, weight: .semibold)
          }
          ForEach(one.blocks) { BlockView(it: $0, size: size) }
        }
      }
    case .quote(let blocks), .box(_, let blocks):
      VStack(alignment: .leading, spacing: 8) {
        ForEach(blocks) { BlockView(it: $0, size: size) }
      }
      .foregroundStyle(Ink.quiet)
      .padding(.leading, 14)
      .overlay(alignment: .leading) { Capsule().fill(Ink.lilac).frame(width: 3) }
    case .code(let text): CodeBlock(text)
    case .picture(let image): Picture(source: image.source, says: image.says).frame(maxHeight: 320)
    case .table(let table):
      TableView(rows: table.rows.map { $0.cells.map { Self.text($0.blocks) } })
    case .fold(let title, let blocks, let isOpen): Fold(title: title, blocks: blocks, open: isOpen)
    case .rule: Rectangle().fill(Ink.line).frame(height: 1).padding(.vertical, 4)
    }
  }
  private static func text(_ blocks: [Block]) -> String {
    blocks.map(\.text).joined(separator: " ")
  }

  private struct Fold: View {
    let title: Words
    let blocks: [Block]
    @State var open: Bool
    var body: some View {
      DisclosureGroup(isExpanded: $open) {
        VStack(alignment: .leading, spacing: 8) {
          ForEach(blocks) { BlockView(it: $0, size: 15) }
        }
        .frame(maxWidth: .infinity, alignment: .leading).padding(.top, 8)
      } label: {
        WordsView(title, weight: .semibold)
      }
      .tint(Ink.mint)
    }
  }
}

/// Code, which is pulled to the side where it is long. Held, it can be copied.
struct CodeBlock: View {
  let text: String
  @Environment(Desk.self) private var desk
  init(_ text: String) { self.text = text }
  var body: some View {
    ScrollView(.horizontal) {
      Text(text).face(13, .medium, .code).lineSpacing(5).padding(14)
        .fixedSize(horizontal: true, vertical: false)
    }
    .scrollIndicators(.hidden)
    .foregroundStyle(Ink.onTerminal)
    .background(Ink.terminal, in: .rect(cornerRadius: 18, style: .continuous))
    .contextMenu { Button("Copy", systemImage: "doc.on.doc") { desk.copy(text) } }
  }
}

/// A table whose columns find their own width: they share the card where there is room, and else it is moved sideways.
struct TableView: View {
  let rows: [[String]]
  var body: some View {
    ViewThatFits(in: .horizontal) {
      grid(most: .infinity)
      ScrollView(.horizontal) { grid(most: 260) }.scrollIndicators(.hidden)
    }
    .card(18)
  }
  private func grid(most: Double) -> some View {
    Grid(alignment: .topLeading, horizontalSpacing: 18, verticalSpacing: 0) {
      ForEach(Array(rows.enumerated()), id: \.offset) { i, row in
        GridRow {
          ForEach(Array(row.enumerated()), id: \.offset) { _, cell in
            WordsView(line: cell, size: 14.5, weight: i == 0 ? .semibold : .regular)
              .frame(maxWidth: most, alignment: .leading).padding(.vertical, 9)
          }
        }
        if i < rows.count - 1 {
          Rectangle().fill(Ink.line).frame(height: 1).gridCellUnsizedAxes(.horizontal)
        }
      }
    }
    .padding(.horizontal, 14)
  }
}

/// A picture of this server's. It is made as large as it is shown, away from the main thread.
struct Picture: View {
  let source: String
  var says = ""
  var fills = false
  /// Points on its longer side.
  var most = 800.0
  @Environment(Desk.self) private var desk
  @State private var image: UIImage?
  @State private var isGone = false

  var body: some View {
    Group {
      if let image {
        Image(uiImage: image).resizable()
          .aspectRatio(contentMode: fills ? .fill : .fit)
          .transition(.opacity)
      } else {
        RoundedRectangle(cornerRadius: 12).fill(Ink.raised)
          .overlay {
            if isGone { Sign(.image, 26).foregroundStyle(Ink.gray) }
          }
          .frame(minHeight: fills ? nil : 120)
      }
    }
    .task(id: source) {
      if let kept = Self.kept.object(forKey: source as NSString) {
        image = kept
        return
      }
      guard let data = await desk.dev.picture(source) else {
        isGone = true
        return
      }
      guard let made = await Self.make(data, most: most) else {
        isGone = true
        return
      }
      Self.kept.setObject(made, forKey: source as NSString)
      withAnimation(.easeOut(duration: 0.2)) { image = made }
    }
    .accessibilityElement()
    .accessibilityLabel(says.isEmpty ? "A picture" : says)
  }
  private static let kept: NSCache<NSString, UIImage> = {
    let it = NSCache<NSString, UIImage>()
    it.countLimit = 60
    return it
  }()
  @concurrent nonisolated static func make(_ data: Data, most: Double) async -> UIImage? {
    guard let image = UIImage(data: data) else { return nil }
    let k = min(
      1, most * 3 / max(image.size.width * image.scale, image.size.height * image.scale, 1))
    let size = CGSize(
      width: image.size.width * image.scale * k, height: image.size.height * image.scale * k)
    return await image.byPreparingThumbnail(ofSize: size) ?? image
  }
}

/// Lines that came and went.
struct DiffView: View {
  let lines: [DiffLine]
  @State private var room = 340.0
  /// (lines that are made as they are seen can't say how wide the longest is: each letter is as wide as the next)
  private let letter = 7.6
  var body: some View {
    let longest = lines.reduce(0) { max($0, $1.text.count) }
    ScrollView(.horizontal) {
      LazyVStack(alignment: .leading, spacing: 0) {
        ForEach(Array(lines.enumerated()), id: \.offset) { _, line in
          Text(line.what.rawValue + " " + line.text)
            .font(Letters.font(12.5, .medium, .code)).lineLimit(1)
            .foregroundStyle(line.what == .place ? Ink.faint : Ink.text)
            .padding(.horizontal, 12).frame(height: 21)
            .frame(width: max(room, Double(longest + 2) * letter + 24), alignment: .leading)
            .background(
              line.what == .added ? Ink.added : line.what == .removed ? Ink.removed : .clear)
        }
      }
    }
    .scrollIndicators(.hidden)
    .onGeometryChange(for: Double.self) {
      $0.size.width
    } action: {
      room = $0
    }
    .accessibilityElement(children: .combine)
  }
}
