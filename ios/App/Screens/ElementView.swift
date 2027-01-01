import Core
import SwiftUI

/// One element of an artifact, and what changed in it.
struct ElementView: View {
  let element: Element
  let changed: Compared?
  let tick: ((Bool) -> Void)?
  var body: some View {
    if let changed, !changed.isSame {
      Text(Self.told(changed)).face(16).lineSpacing(3)
        .fixedSize(horizontal: false, vertical: true)
    } else {
      switch element.what {
      case .heading(let level, let text):
        WordsView(
          line: text, size: level == 1 ? 30 : level == 2 ? 21 : 17.5, weight: .bold, kind: .title
        )
        .padding(.top, level == 1 ? 0 : 9)
        .accessibilityAddTraits(.isHeader)
      case .paragraph(let text): WrittenView(text)
      case .item(let text):
        HStack(alignment: .firstTextBaseline, spacing: 10) {
          Circle().fill(Ink.mint).frame(width: 5, height: 5).offset(y: -3)
          WordsView(line: text)
        }
      case .quote(let text):
        WordsView(line: text).foregroundStyle(Ink.quiet).padding(.leading, 14)
          .overlay(alignment: .leading) { Capsule().fill(Ink.lilac).frame(width: 3) }
      case .task(let text, let isDone): task(text, isDone)
      case .table(let rows): TableView(rows: rows)
      case .drawing(let nodes, let code): Diagram(nodes: nodes, code: code)
      case .code(let text, _): CodeBlock(text)
      case .image(let source, let says):
        Picture(source: source, says: says).clipShape(.rect(cornerRadius: 18, style: .continuous))
      case .html(let text): WrittenView(Written(html: text))
      case .rule: Rectangle().fill(Ink.line).frame(height: 1).padding(.vertical, 6)
      }
    }
  }
  private func task(_ text: String, _ isDone: Bool) -> some View {
    HStack(alignment: .firstTextBaseline, spacing: 11) {
      Button {
        Feel.play(isDone ? .tick : .success, .latch)
        tick?(!isDone)
      } label: {
        Box(isDone: isDone).contentShape(.rect.inset(by: -11))
      }
      .buttonStyle(.plain).disabled(tick == nil)
      .accessibilityLabel(isDone ? "Done" : "To do")
      WordsView(line: text).foregroundStyle(isDone ? Ink.faint : Ink.text)
    }
  }
  /// New words in mint, those that went struck through.
  private static func told(_ it: Compared) -> AttributedString {
    var all = AttributedString()
    for part in it.parts {
      var one = AttributedString(part.text)
      if part.what == .new { one.backgroundColor = Ink.glow.opacity(0.25) }
      if part.what == .gone {
        one.strikethroughStyle = .single
        one.foregroundColor = Ink.faint
      }
      all += one
    }
    return all
  }
}

extension Element {
  /// As it is written down, for whoever edits it.
  var markdown: String {
    switch what {
    case .heading(let level, let it): String(repeating: "#", count: level) + " " + it
    case .item(let it): "- " + it
    case .quote(let it): "> " + it
    case .task(let it, let isDone): "- [\(isDone ? "x" : " ")] " + it
    case .table(let rows):
      rows.enumerated().map { i, row in
        "| " + row.joined(separator: " | ") + " |"
          + (i == 0 ? "\n|" + String(repeating: " --- |", count: row.count) : "")
      }.joined(separator: "\n")
    case .drawing(_, let code): "```mermaid\n\(code)\n```"
    case .code(let it, let language): "```\(language)\n\(it)\n```"
    case .image(let source, let says): "![\(says)](\(source))"
    case .rule: "---"
    case .paragraph(let it), .html(let it): it
    }
  }
}

/// Boxes with a line between them.
private struct Diagram: View {
  let nodes: [Element.Node]
  let code: String
  var body: some View {
    if nodes.isEmpty {
      CodeBlock(code)
    } else {
      ScrollView(.horizontal) {
        HStack(spacing: 0) {
          ForEach(Array(nodes.enumerated()), id: \.offset) { i, node in
            if i > 0 {
              Rectangle().fill(Ink.gray).frame(width: 18, height: 2)
              Sign(.forward, 12, fixed: true).foregroundStyle(Ink.gray).padding(.leading, -7)
            }
            Text(node.name).face(14, .semibold)
              .foregroundStyle(node.tone == .plain ? Ink.text : Ink.dark)
              .padding(.horizontal, 14).frame(minHeight: 40)
              .background(ink(node.tone), in: .rect(cornerRadius: 13, style: .continuous))
          }
        }
        .padding(14)
      }
      .scrollIndicators(.hidden)
      .card(20)
      .accessibilityElement(children: .ignore)
      .accessibilityLabel("A diagram: " + nodes.map(\.name).joined(separator: ", then "))
    }
  }
  private func ink(_ tone: Element.Node.Tone) -> Color {
    switch tone {
    case .plain: Ink.raised
    case .green: Ink.glow
    case .lilac: Ink.lilac
    case .amber: Ink.amber
    }
  }
}
