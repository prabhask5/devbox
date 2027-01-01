import Foundation

/// From the tree to the blocks.
struct Writer {
  static func write(_ root: Markup.Element, base: URL?) -> Written {
    var writer = Writer(base: base)
    writer.findFootnotes(in: root)
    let blocks = writer.blocks(of: root.kids, Manner())
    // (A note may name another one, and that one a third: each is written once, when its turn comes.)
    var footnotes: [Written.Footnote] = []
    for (n, note) in writer.notes.enumerated() {
      writer.inNote = true
      writer.noteLabel = note.label
      footnotes.append(.init(id: n + 1, blocks: writer.blocks(of: note.element.kids, Manner())))
    }
    for name in writer.unplaced { writer.places[name] = writer.count }
    let words = (blocks + footnotes.flatMap(\.blocks)).reduce(0) {
      $0 + $1.text.split(whereSeparator: \.isWhitespace).count
    }
    return Written(
      blocks: blocks, footnotes: footnotes, places: writer.places.filter { $0.value > 0 },
      pictures: writer.pictures, words: words)
  }

  /// What goes down from a tag to all in it.
  private struct Manner {
    var style: Run.Style = []
    var link: Run.Link?
    var side = Words.Side.natural
    var goesLeft: Bool?
    var language: String?
    var block = Block.Manner.plain
    var isPre = false
  }
  /// A paragraph as it is being written.
  private struct Wet {
    var runs: [Run] = []
    /// A space is owed, if more words come.
    var space: Run?
  }

  private let base: URL?
  private var count = 0
  private var places: [String: Int] = [:]
  private var unplaced: [String] = []
  private var pictures: [String] = []
  private var notes: [(element: Markup.Element, label: String)] = []
  private var noteOf: [ObjectIdentifier: Int] = [:]
  /// Parts that only hold the notes: they are not in the text.
  private var left: Set<ObjectIdentifier> = []
  private var backs: Set<ObjectIdentifier> = []
  private var inNote = false
  private var noteLabel = ""

  private init(base: URL?) { self.base = base }

  private mutating func id() -> Int {
    count += 1
    for name in unplaced where places[name] == nil { places[name] = count }
    unplaced = []
    return count
  }

  // MARK: Blocks

  private mutating func blocks(of kids: [Markup.Node], _ manner: Manner) -> [Block] {
    var out: [Block] = []
    var wet = Wet()
    add(kids, manner, &out, &wet)
    dry(&wet, manner, &out)
    return out
  }

  /// What was written so far is a paragraph.
  private mutating func dry(_ wet: inout Wet, _ manner: Manner, _ out: inout [Block]) {
    defer { wet = Wet() }
    guard let line = line(wet, manner) else { return }
    out.append(Block(id: id(), what: .paragraph(line, manner.block)))
  }
  private func line(_ wet: Wet, _ manner: Manner) -> Words? {
    var runs = wet.runs
    while let last = runs.last, last.image == nil {
      let text = last.text.trimmingEnd()
      if text.isEmpty {
        runs.removeLast()
      } else {
        runs[runs.count - 1].text = text
        break
      }
    }
    return runs.isEmpty ? nil : Words(runs, side: manner.side, isRightToLeft: manner.goesLeft)
  }
  /// The words of these alone, in one line.
  private mutating func line(of kids: [Markup.Node], _ manner: Manner) -> Words? {
    var wet = Wet()
    var aside: [Block] = []
    add(kids, manner, &aside, &wet)
    if aside.isEmpty { return line(wet, manner) }
    // (a block where there should be none: its words, one after the other)
    var runs: [Run] = []
    for block in aside {
      if case .heading(_, let line) = block.what { runs += line.runs + [Run(" ")] }
      if case .paragraph(let line, _) = block.what { runs += line.runs + [Run(" ")] }
    }
    wet.runs = runs + wet.runs
    return line(wet, manner)
  }

  private mutating func add(
    _ kids: [Markup.Node], _ manner: Manner, _ out: inout [Block], _ wet: inout Wet
  ) {
    for kid in kids {
      switch kid {
      case .text(let text): say(text, manner, &wet)
      case .element(let one): add(one, manner, &out, &wet)
      }
    }
  }

  private mutating func add(
    _ one: Markup.Element, _ outer: Manner, _ out: inout [Block], _ wet: inout Wet
  ) {
    let key = ObjectIdentifier(one)
    if left.contains(key) || backs.contains(key) { return }
    if let name = one.attributes["id"], !name.isEmpty { unplaced.append(name) }
    var manner = outer
    if let way = one.attributes["dir"]?.lowercased() {
      manner.goesLeft = way == "rtl" ? true : way == "ltr" ? false : nil
    }
    if let language = one.attributes["lang"], !language.isEmpty { manner.language = language }
    if let style = one.attributes["style"]?.lowercased() {
      if style.contains("line-through") { manner.style.insert(.struck) }
      if let at = style.range(of: "text-align:") {
        let side = style[at.upperBound...].drop { $0 == " " }
        manner.side = side.hasPrefix("center") ? .centre : side.hasPrefix("right") ? .far : .natural
      }
    }
    if let way = one.attributes["align"]?.lowercased() {
      manner.side = way == "center" ? .centre : way == "right" ? .far : manner.side
    }

    switch one.tag {
    // Words
    case "b", "strong": manner.style.insert(.bold)
    case "i", "em", "cite", "var", "dfn", "address": manner.style.insert(.italic)
    case "u", "ins": manner.style.insert(.underlined)
    case "s", "del", "strike": manner.style.insert(.struck)
    case "code", "kbd", "samp", "tt": manner.style.insert(.code)
    case "sub": manner.style.insert(.low)
    case "sup": manner.style.insert(.high)
    case "small": manner.style.insert(.small)
    case "mark": manner.style.insert(.marked)
    case "span": if one.has("redacted") { manner.style.insert(.blackened) }
    case "q":
      say("\u{201C}", manner, &wet)
      add(one.kids, manner, &out, &wet)
      say("\u{201D}", manner, &wet)
      return
    case "rt":
      // How it is read, after it. (Some write the brackets themselves, in `rp`.)
      let isBare = !(one.parent?.elements.contains { $0.tag == "rp" } ?? false)
      if isBare { say("(", manner, &wet) }
      add(one.kids, manner, &out, &wet)
      if isBare { say(")", manner, &wet) }
      return
    case "a":
      if let note = noteOf[key] {
        manner.link = .footnote(note)
      } else if let to = one.attributes["href"].flatMap(link) {
        manner.link = to
      }
    case "br":
      wet.space = nil
      if manner.isPre || !wet.runs.isEmpty { append("\n", manner, &wet) }
      return
    case "wbr":
      append("\u{200B}", manner, &wet)
      return
    case "img":
      picture(one, manner, caption: nil, &out, &wet)
      return
    case "input":
      return  // (a list of things to do looks for it itself)

    // Blocks
    case "h1", "h2", "h3", "h4", "h5", "h6":
      dry(&wet, outer, &out)
      if let line = line(of: one.kids, manner) {
        out.append(Block(id: id(), what: .heading(Int(one.tag.dropFirst()) ?? 2, line)))
      }
      return
    case "p":
      dry(&wet, outer, &out)
      if one.has("lead") { manner.block = .lead }
      out += blocks(of: one.kids, manner)
      return
    case "ul", "ol", "menu":
      dry(&wet, outer, &out)
      list(one, manner, &out)
      return
    case "dl":
      dry(&wet, outer, &out)
      terms(one, manner, &out)
      return
    case "blockquote":
      dry(&wet, outer, &out)
      let mine = id()
      let all = blocks(of: one.kids, manner)
      if !all.isEmpty { out.append(Block(id: mine, what: .quote(all))) }
      return
    case "pre":
      dry(&wet, outer, &out)
      let code = one.code.trimmingLines()
      if !code.isEmpty { out.append(Block(id: id(), what: .code(code))) }
      return
    case "hr":
      dry(&wet, outer, &out)
      out.append(Block(id: id(), what: .rule))
      return
    case "figure":
      dry(&wet, outer, &out)
      figure(one, manner, &out)
      return
    case "table":
      dry(&wet, outer, &out)
      table(one, manner, &out)
      return
    case "details":
      dry(&wet, outer, &out)
      let mine = id()
      let title = one.elements.first { $0.tag == "summary" }
      let line = title.flatMap { line(of: $0.kids, manner) } ?? Words([Run("Show more")])
      let rest = one.kids.filter {
        if case .element(let kid) = $0 { kid !== title } else { true }
      }
      let all = blocks(of: rest, manner)
      if !all.isEmpty {
        let isOpen = one.attributes["open"] != nil
        out.append(Block(id: mine, what: .fold(title: line, all, isOpen: isOpen)))
      }
      return
    case "div", "section", "article", "main", "header", "footer", "aside", "nav", "summary",
      "figcaption", "li", "dd", "dt", "tr", "td", "th", "center", "fieldset", "picture", "body":
      if one.tag == "center" { manner.side = .centre }
      if one.tag == "picture" { break }
      dry(&wet, outer, &out)
      if let name = ["containment", "facts"].first(where: one.has) {
        let mine = id()
        let all = blocks(of: one.kids, manner)
        if !all.isEmpty { out.append(Block(id: mine, what: .box(name, all))) }
      } else {
        out += blocks(of: one.kids, manner)
      }
      return
    default: break  // its words
    }
    // A paragraph that began outside of it goes on in it, and after it.
    add(one.kids, manner, &out, &wet)
  }

  private mutating func list(_ one: Markup.Element, _ manner: Manner, _ out: inout [Block]) {
    let mine = id()
    var items: [Block.List.Item] = []
    for item in one.elements {
      // (some put a list right into a list)
      guard item.tag == "li" else {
        var more: [Block] = []
        var wet = Wet()
        add(item, manner, &more, &wet)
        dry(&wet, manner, &more)
        if !more.isEmpty { items.append(.init(id: id(), blocks: more, isDone: nil)) }
        continue
      }
      if left.contains(ObjectIdentifier(item)) { continue }
      if let name = item.attributes["id"] { unplaced.append(name) }
      let number = id()
      var inner = manner
      if let way = item.attributes["dir"]?.lowercased() { inner.goesLeft = way == "rtl" }
      let all = blocks(of: item.kids, inner)
      guard !all.isEmpty else { continue }
      let box =
        item.elements.first { $0.tag == "input" && $0.attributes["type"] == "checkbox" }
        ?? item.elements.first { $0.tag == "p" }?.elements.first {
          $0.tag == "input" && $0.attributes["type"] == "checkbox"
        }
      items.append(
        .init(id: number, blocks: all, isDone: box.map { $0.attributes["checked"] != nil }))
    }
    guard !items.isEmpty else { return }
    let start = one.tag == "ol" ? one.attributes["start"].flatMap(Int.init) ?? 1 : nil
    out.append(Block(id: mine, what: .list(.init(start: start, items: items))))
  }

  private mutating func terms(_ one: Markup.Element, _ manner: Manner, _ out: inout [Block]) {
    let mine = id()
    var all: [Block.Term] = []
    var names: [Words] = []
    // (a pair may be in a `div` of its own)
    for part in one.elements.flatMap({ $0.tag == "div" ? $0.elements : [$0] }) {
      if let name = part.attributes["id"] { unplaced.append(name) }
      if part.tag == "dt" {
        if let line = line(of: part.kids, manner) { names.append(line) }
      } else {
        all.append(.init(id: id(), names: names, blocks: blocks(of: part.kids, manner)))
        names = []
      }
    }
    if !names.isEmpty { all.append(.init(id: id(), names: names, blocks: [])) }
    if !all.isEmpty { out.append(Block(id: mine, what: .terms(all))) }
  }

  private mutating func figure(_ one: Markup.Element, _ manner: Manner, _ out: inout [Block]) {
    let under = one.elements.first { $0.tag == "figcaption" }
    let caption = under.flatMap { line(of: $0.kids, manner) }
    let rest = one.kids.filter { if case .element(let kid) = $0 { kid !== under } else { true } }
    var all = blocks(of: rest, manner)
    guard let caption else {
      out += all
      return
    }
    // What a picture is of belongs to it, and what several are of to the last.
    if case .picture(let image)? = all.last?.what, let last = all.popLast() {
      out += all
      out.append(Block(id: last.id, what: .picture(image.with(caption))))
    } else {
      out += all
      out.append(Block(id: id(), what: .paragraph(caption, .caption)))
    }
  }

  private mutating func picture(
    _ one: Markup.Element, _ manner: Manner, caption: Words?, _ out: inout [Block],
    _ wet: inout Wet
  ) {
    guard let source = one.attributes["src"], !source.isEmpty else { return }
    let isFormula = one.has("math") || one.has("mwe-math-fallback-image-inline")
    func size(_ name: String) -> Double? {
      one.attributes[name].flatMap { Double($0.replacingOccurrences(of: "px", with: "")) }
        .flatMap { $0 > 0 && $0.isFinite ? $0 : nil }
    }
    let (width, height) = (size("width"), size("height"))
    let image = Block.Image(
      source: source, says: one.attributes["alt"]?.squashed ?? "", width: width, height: height,
      isFormula: isFormula, caption: caption, link: manner.link)
    if !pictures.contains(source) { pictures.append(source) }
    let isSmall = height.map { $0 <= 32 } ?? false
    if isFormula || isSmall || manner.isPre {
      if let space = wet.space { wet.runs.append(space) }
      wet.space = nil
      wet.runs.append(
        Run("", manner.style, link: manner.link, image: image, language: manner.language))
      return
    }
    dry(&wet, manner, &out)
    out.append(Block(id: id(), what: .picture(image)))
  }

  private mutating func table(_ one: Markup.Element, _ manner: Manner, _ out: inout [Block]) {
    let mine = id()
    let caption = one.elements.first { $0.tag == "caption" }.flatMap { line(of: $0.kids, manner) }
    var found: [Markup.Element] = []
    for part in one.elements {
      if part.tag == "tr" { found.append(part) }
      if ["thead", "tbody", "tfoot"].contains(part.tag) {
        found += part.elements.filter { $0.tag == "tr" }
      }
    }
    var rows: [Block.Table.Row] = []
    for row in found {
      if let name = row.attributes["id"] { unplaced.append(name) }
      let number = id()
      var cells: [Block.Table.Cell] = []
      for cell in row.elements where cell.tag == "td" || cell.tag == "th" {
        if let name = cell.attributes["id"] { unplaced.append(name) }
        func span(_ name: String) -> Int {
          min(max(cell.attributes[name].flatMap(Int.init) ?? 1, 1), 50)
        }
        var inner = manner
        if let style = cell.attributes["style"] {
          if style.contains("center") { inner.side = .centre }
          if style.contains("right") { inner.side = .far }
        }
        if let way = cell.attributes["align"] {
          inner.side = way == "center" ? .centre : way == "right" ? .far : inner.side
        }
        let at = id()
        cells.append(
          .init(
            id: at, blocks: blocks(of: cell.kids, inner), isHead: cell.tag == "th",
            columns: span("colspan"), rows: span("rowspan")))
      }
      if cells.contains(where: { !$0.blocks.isEmpty }) {
        rows.append(.init(id: number, cells: cells))
      }
    }
    // One cell alone is no table: somebody wanted a frame.
    if rows.count == 1, rows[0].cells.count == 1 {
      if let caption { out.append(Block(id: id(), what: .paragraph(caption, .caption))) }
      out += rows[0].cells[0].blocks
    } else if !rows.isEmpty {
      let wide = rows.map { $0.cells.reduce(0) { $0 + $1.columns } }.max() ?? 1
      out.append(Block(id: mine, what: .table(.init(caption: caption, rows: rows, columns: wide))))
    }
  }

  // MARK: Words

  private mutating func say(_ text: String, _ manner: Manner, _ wet: inout Wet) {
    if manner.isPre { return append(text, manner, &wet) }
    var text = Substring(text)
    if inNote, !noteLabel.isEmpty, wet.runs.isEmpty {
      // "1. " before a note: its number is said already.
      let trimmed = text.drop(while: \.isWhitespace)
      if trimmed.isEmpty { return }
      if trimmed.hasPrefix(noteLabel),
        trimmed.dropFirst(noteLabel.count).first.map({ ".:) ".contains($0) }) ?? true
      {
        text = trimmed.dropFirst(noteLabel.count)
      } else {
        text = trimmed
      }
      text = text.drop { ".:)^\u{2191} ".contains($0) || $0.isWhitespace }
      noteLabel = ""
    }
    var word = ""
    var space = false
    func isGap(_ one: Character) -> Bool {
      one.isWhitespace && one != "\u{A0}" && one != "\u{202F}"
    }
    for one in text {
      if isGap(one) {
        space = true
      } else {
        if space {
          if word.isEmpty { owe(manner, &wet) } else { word.append(" ") }
          space = false
        }
        word.append(one)
      }
    }
    if !word.isEmpty { append(word, manner, &wet) }
    if space { owe(manner, &wet) }
  }
  /// A space counts only between words, and once.
  private func owe(_ manner: Manner, _ wet: inout Wet) {
    guard wet.space == nil, let last = wet.runs.last, !last.text.hasSuffix("\n") else { return }
    // (It is the one before's where nothing is under a line that both are not: a link does not begin with a gap.)
    let both = last.link == manner.link ? manner.style.intersection(last.style) : []
    wet.space = Run(
      " ", both, link: last.link == manner.link ? manner.link : nil, language: manner.language)
  }
  private func append(_ text: String, _ manner: Manner, _ wet: inout Wet) {
    if let space = wet.space { Self.join(space, to: &wet.runs) }
    wet.space = nil
    Self.join(
      Run(text, manner.style, link: manner.link, language: manner.language), to: &wet.runs)
  }
  private static func join(_ run: Run, to runs: inout [Run]) {
    if let last = runs.last, last.image == nil, last.style == run.style, last.link == run.link,
      last.language == run.language
    {
      runs[runs.count - 1].text += run.text
    } else {
      runs.append(run)
    }
  }

  private func link(_ text: String) -> Run.Link? {
    let text = text.trimmingCharacters(in: .whitespacesAndNewlines)
    if text.hasPrefix("#") { return text.count > 1 ? .within(String(text.dropFirst())) : nil }
    guard let url = URL(string: text, relativeTo: base)?.absoluteURL,
      let scheme = url.scheme?.lowercased(), ["http", "https", "mailto"].contains(scheme)
    else { return nil }
    return .away(url)
  }

  // MARK: Footnotes

  /// A small number that leads to a place further down which leads back to it. Wikidot, GitHub, Markdown and WordPress
  /// write them in this way, each with other names.
  private mutating func findFootnotes(in root: Markup.Element) {
    var named: [String: Markup.Element] = [:]
    var links: [Markup.Element] = []
    root.each { one in
      if let name = one.attributes["id"], named[name] == nil { named[name] = one }
      if one.tag == "a", one.attributes["href"]?.hasPrefix("#") == true { links.append(one) }
    }
    func target(_ link: Markup.Element) -> Markup.Element? {
      link.attributes["href"].flatMap { named[String($0.dropFirst())] }
    }
    /// Its own name, or that of the `sup` round it.
    func names(_ link: Markup.Element) -> Set<String> {
      var all: Set<String> = []
      var at: Markup.Element? = link
      for _ in 0..<3 {
        guard let one = at, ["a", "sup", "span"].contains(one.tag) else { break }
        if let name = one.attributes["id"] { all.insert(name) }
        at = one.parent
      }
      return all
    }
    func isHigh(_ link: Markup.Element) -> Bool {
      link.parent?.tag == "sup" || link.parent?.parent?.tag == "sup"
        || link.elements.contains { $0.tag == "sup" }
    }
    func holds(_ outer: Markup.Element, _ inner: Markup.Element) -> Bool {
      var at: Markup.Element? = inner
      while let one = at {
        if one === outer { return true }
        at = one.parent
      }
      return false
    }

    var number: [ObjectIdentifier: Int] = [:]
    for link in links {
      let label = link.text.trimmingCharacters(in: CharacterSet(charactersIn: " []()\n\t"))
      guard !label.isEmpty, label.count <= 4, var note = target(link) else { continue }
      // The name may be on something small at the note's beginning.
      if ["a", "sup", "span", "b", "strong"].contains(note.tag), let round = note.parent {
        note = round
      }
      guard ["li", "p", "div", "dd", "aside"].contains(note.tag), !holds(note, link), note !== root
      else { continue }
      let mine = names(link)
      var found: [Markup.Element] = []
      note.each { one in
        guard one.tag == "a", let to = one.attributes["href"], to.hasPrefix("#") else { return }
        let isBack =
          mine.contains(String(to.dropFirst()))
          || one.attributes["data-footnote-backref"] != nil || one.text.contains("\u{21A9}")
        if isBack { found.append(one) }
      }
      guard !found.isEmpty || isHigh(link) && note.tag == "li" else { continue }
      backs.formUnion(found.map(ObjectIdentifier.init))
      let key = ObjectIdentifier(note)
      if number[key] == nil {
        notes.append((note, label))
        number[key] = notes.count
        left.insert(key)
      }
      noteOf[ObjectIdentifier(link)] = number[key]
    }
    // What holds nothing but notes, with a heading over them or a rule, goes with them.
    func isOver(_ one: Markup.Element) -> Bool {
      if left.contains(ObjectIdentifier(one)) { return true }
      if ["hr", "br"].contains(one.tag) { return true }
      let isHead = ["h1", "h2", "h3", "h4", "h5", "h6"].contains(one.tag)
      return isHead
        && ["footnotes", "notes", "references"].contains(one.text.squashed.lowercased())
    }
    for (note, _) in notes {
      var at = note.parent
      while let one = at, one !== root {
        let isBare = one.kids.allSatisfy {
          switch $0 {
          case .text(let text): text.allSatisfy(\.isWhitespace)
          case .element(let kid): isOver(kid)
          }
        }
        guard isBare else { break }
        left.insert(ObjectIdentifier(one))
        at = one.parent
      }
    }
  }
}

extension Block.Image {
  fileprivate func with(_ caption: Words) -> Block.Image {
    .init(
      source: source, says: says, width: width, height: height, isFormula: isFormula,
      caption: caption, link: link)
  }
}

extension Markup.Element {
  /// As it is written, with its lines.
  fileprivate var code: String {
    kids.map {
      switch $0 {
      case .text(let text): text
      case .element(let one): one.tag == "br" ? "\n" : one.code + (one.tag == "div" ? "\n" : "")
      }
    }.joined()
  }
}

extension String {
  var squashed: String { split(whereSeparator: \.isWhitespace).joined(separator: " ") }
  fileprivate func trimmingEnd() -> String {
    var text = self[...]
    while let last = text.last, last.isWhitespace, last != "\u{A0}" { text.removeLast() }
    return String(text)
  }
  /// Without the empty lines before and after.
  fileprivate func trimmingLines() -> String {
    var lines = split(separator: "\n", omittingEmptySubsequences: false)
    while lines.first?.allSatisfy(\.isWhitespace) == true { lines.removeFirst() }
    while lines.last?.allSatisfy(\.isWhitespace) == true { lines.removeLast() }
    return lines.joined(separator: "\n")
  }
}
