import Foundation

// Markdown as agents write it: headings, lists in lists, things to do, quotes, tables, code, rules and pictures; and in
// a line code, bold, italic, struck, links and `[[an artifact]]`. What is half written yet (the end of a fence that is
// still to come) is drawn as what it is going to be.

extension Written {
  public init(markdown: String) {
    var reader = Markdown()
    let lines = markdown.replacing("\r\n", with: "\n").split(
      separator: "\n", omittingEmptySubsequences: false
    ).map(String.init)
    let blocks = reader.blocks(lines[...], depth: 0)
    self.init(
      blocks: blocks, footnotes: [], places: [:], pictures: reader.pictures,
      words: blocks.reduce(0) { $0 + $1.text.split(whereSeparator: \.isWhitespace).count })
  }
  /// One line of it, for a heading, a row or a cell that is drawn on its own.
  public static func line(markdown: String) -> Words { Words(Markdown.runs(markdown)) }
}

struct Markdown {
  private(set) var pictures: [String] = []
  private var count = 0

  private mutating func block(_ what: Block.What) -> Block {
    count += 1
    return Block(id: count, what: what)
  }

  /// A line without its indent, and how wide that is.
  private static func bare(_ line: String) -> (indent: Int, text: Substring) {
    var (wide, at) = (0, line.startIndex)
    while at < line.endIndex, line[at] == " " || line[at] == "\t" {
      wide += line[at] == "\t" ? 4 - wide % 4 : 1
      at = line.index(after: at)
    }
    return (wide, line[at...])
  }
  private static func cut(_ line: String, _ indent: Int) -> String {
    let (wide, text) = bare(line)
    return String(repeating: " ", count: max(0, wide - indent)) + text
  }

  private static func fence(_ text: Substring) -> (mark: Character, count: Int)? {
    guard let mark = text.first, mark == "`" || mark == "~" else { return nil }
    let count = text.prefix { $0 == mark }.count
    guard count >= 3, mark == "~" || !text.dropFirst(count).contains("`") else { return nil }
    return (mark, count)
  }
  private static func heading(_ text: Substring) -> (Int, Substring)? {
    let level = text.prefix { $0 == "#" }.count
    let rest = text.dropFirst(level)
    guard (1...6).contains(level), rest.isEmpty || rest.first == " " else { return nil }
    return (level, rest)
  }
  private static func isRule(_ text: Substring) -> Bool {
    let marks = text.filter { !$0.isWhitespace }
    guard marks.count >= 3, let first = marks.first, "-*_".contains(first) else { return false }
    return marks.allSatisfy { $0 == first }
  }
  /// The mark of an item: its number, and how many letters it has with the space after it.
  private static func item(_ text: Substring) -> (number: Int?, width: Int)? {
    guard let first = text.first else { return nil }
    if "-*+".contains(first) {
      let rest = text.dropFirst()
      return rest.isEmpty || rest.first == " " ? (nil, 2) : nil
    }
    let digits = text.prefix { $0.isASCII && $0.isNumber }
    guard (1...9).contains(digits.count), let number = Int(digits) else { return nil }
    let rest = text.dropFirst(digits.count)
    guard let mark = rest.first, mark == "." || mark == ")" else { return nil }
    let after = rest.dropFirst()
    return after.isEmpty || after.first == " " ? (number, digits.count + 2) : nil
  }
  private static func cells(_ text: Substring) -> [String] {
    var (out, cell, isCode, isEscaped) = ([String](), "", false, false)
    var row = text.trimmingCharacters(in: .whitespaces)[...]
    if row.first == "|" { row = row.dropFirst() }
    for letter in row {
      if letter == "|", !isEscaped, !isCode {
        out.append(cell.trimmingCharacters(in: .whitespaces))
        cell = ""
        continue
      }
      if letter == "|", isEscaped { cell.removeLast() }
      if letter == "`" { isCode.toggle() }
      isEscaped = letter == "\\" && !isEscaped
      cell.append(letter)
    }
    if !cell.allSatisfy(\.isWhitespace) { out.append(cell.trimmingCharacters(in: .whitespaces)) }
    return out
  }
  /// The line under a table's head: for each column the side its words are on.
  private static func sides(_ text: Substring) -> [Words.Side]? {
    guard text.contains("-"), text.contains("|") || text.contains(":") else { return nil }
    var out: [Words.Side] = []
    for cell in cells(text) {
      let middle = cell.drop { $0 == ":" }
      let marks = middle.prefix { $0 == "-" }
      guard !marks.isEmpty, middle.dropFirst(marks.count).allSatisfy({ $0 == ":" }) else {
        return nil
      }
      out.append(cell.hasSuffix(":") ? (cell.hasPrefix(":") ? .centre : .far) : .natural)
    }
    return out.isEmpty ? nil : out
  }

  mutating func blocks(_ lines: ArraySlice<String>, depth: Int) -> [Block] {
    // (nobody reads lists in lists in lists for ever, and a stack has an end)
    guard depth < 12 else {
      return [block(.paragraph(Words(Self.runs(lines.joined(separator: "\n"))), .plain))]
    }
    var out: [Block] = []
    var words: [String] = []
    var at = lines.startIndex
    func flush(_ it: inout Markdown) {
      guard !words.isEmpty else { return }
      out.append(contentsOf: it.paragraph(words))
      words = []
    }
    while at < lines.endIndex {
      let (indent, text) = Self.bare(lines[at])
      if text.isEmpty {
        flush(&self)
        at += 1
      } else if let (mark, count) = Self.fence(text) {
        flush(&self)
        var code: [String] = []
        at += 1
        while at < lines.endIndex {
          let line = Self.bare(lines[at]).text
          if line.prefix(while: { $0 == mark }).count >= count,
            line.allSatisfy({ $0 == mark || $0.isWhitespace })
          {
            break
          }
          code.append(Self.cut(lines[at], indent))
          at += 1
        }
        at = min(at + 1, lines.endIndex)
        out.append(block(.code(code.joined(separator: "\n"))))
      } else if let (level, rest) = Self.heading(text) {
        flush(&self)
        var title = rest.trimmingCharacters(in: .whitespaces)
        if let end = title.range(of: "(^| )#+$", options: .regularExpression) {
          title.removeSubrange(end)
        }
        out.append(block(.heading(level, Words(Self.runs(title)))))
        at += 1
      } else if Self.isRule(text) {
        flush(&self)
        out.append(block(.rule))
        at += 1
      } else if text.first == ">" {
        flush(&self)
        var inner: [String] = []
        while at < lines.endIndex {
          let line = Self.bare(lines[at]).text
          guard line.first == ">" else { break }
          let rest = line.dropFirst()
          inner.append(String(rest.first == " " ? rest.dropFirst() : rest))
          at += 1
        }
        out.append(block(.quote(blocks(inner[...], depth: depth + 1))))
      } else if Self.item(text) != nil, words.isEmpty || Self.item(text)?.number ?? 1 == 1 {
        flush(&self)
        out.append(list(lines, &at, depth))
      } else if words.isEmpty, text.contains("|"), at + 1 < lines.endIndex,
        let sides = Self.sides(Self.bare(lines[at + 1]).text), Self.cells(text).count == sides.count
      {
        out.append(table(lines, &at, sides))
      } else {
        words.append(String(text))
        at += 1
      }
    }
    flush(&self)
    return out
  }

  private mutating func list(_ lines: ArraySlice<String>, _ at: inout Int, _ depth: Int) -> Block {
    let first = Self.item(Self.bare(lines[at]).text)
    let isNumbered = first?.number != nil
    let edge = Self.bare(lines[at]).indent
    count += 1
    let id = count
    var items: [Block.List.Item] = []
    while at < lines.endIndex {
      let (indent, text) = Self.bare(lines[at])
      guard let mark = Self.item(text), (mark.number != nil) == isNumbered, indent < edge + 2,
        !Self.isRule(text)
      else { break }
      let inside = indent + mark.width
      var inner = [String(text.dropFirst(mark.width))]
      at += 1
      while at < lines.endIndex {
        let (wide, line) = Self.bare(lines[at])
        if line.isEmpty {
          // it goes on after an empty line only where what follows is further in, or the next item
          guard at + 1 < lines.endIndex else { break }
          let next = Self.bare(lines[at + 1])
          guard next.indent >= min(inside, edge + 2), !next.text.isEmpty else { break }
          inner.append("")
        } else if wide >= min(inside, indent + 2) {
          inner.append(Self.cut(lines[at], min(inside, wide)))
        } else if inner.last?.isEmpty == false, Self.item(line) == nil, Self.fence(line) == nil,
          Self.heading(line) == nil, line.first != ">", !Self.isRule(line)
        {
          inner.append(String(line))  // (a long line that was broken)
        } else {
          break
        }
        at += 1
      }
      var isDone: Bool?
      let head = inner[0].trimmingCharacters(in: .whitespaces)
      if head.hasPrefix("[ ] ") || head == "[ ]" { isDone = false }
      if head.lowercased().hasPrefix("[x] ") || head.lowercased() == "[x]" { isDone = true }
      if isDone != nil { inner[0] = String(head.dropFirst(4)) }
      count += 1
      let its = count
      items.append(.init(id: its, blocks: blocks(inner[...], depth: depth + 1), isDone: isDone))
      // an empty line between two items
      if at + 1 < lines.endIndex, Self.bare(lines[at]).text.isEmpty,
        Self.item(Self.bare(lines[at + 1]).text) != nil
      {
        at += 1
      }
    }
    return Block(id: id, what: .list(.init(start: first?.number, items: items)))
  }

  private mutating func table(
    _ lines: ArraySlice<String>, _ at: inout Int, _ sides: [Words.Side]
  ) -> Block {
    count += 1
    let id = count
    var rows: [Block.Table.Row] = []
    func add(_ text: Substring, isHead: Bool, _ it: inout Markdown) {
      var cells = Array(Self.cells(text).prefix(sides.count))
      while cells.count < sides.count { cells.append("") }
      var out: [Block.Table.Cell] = []
      for (n, cell) in cells.enumerated() {
        let words = Words(Self.runs(cell), side: sides[n])
        let inner = words.isEmpty ? [] : [it.block(.paragraph(words, .plain))]
        it.count += 1
        out.append(.init(id: it.count, blocks: inner, isHead: isHead, columns: 1, rows: 1))
      }
      it.count += 1
      rows.append(.init(id: it.count, cells: out))
    }
    add(Self.bare(lines[at]).text, isHead: true, &self)
    at += 2
    while at < lines.endIndex {
      let text = Self.bare(lines[at]).text
      guard text.contains("|") else { break }
      add(text, isHead: false, &self)
      at += 1
    }
    return Block(id: id, what: .table(.init(caption: nil, rows: rows, columns: sides.count)))
  }

  /// A paragraph; a picture in it stands by itself.
  private mutating func paragraph(_ lines: [String]) -> [Block] {
    var out: [Block] = []
    var words: [Run] = []
    for run in Self.runs(lines.joined(separator: "\n")) {
      guard let image = run.image else {
        words.append(run)
        continue
      }
      if words.contains(where: { !$0.text.allSatisfy(\.isWhitespace) }) {
        out.append(block(.paragraph(Words(words), .plain)))
      }
      words = []
      if !pictures.contains(image.source) { pictures.append(image.source) }
      out.append(block(.picture(image)))
    }
    if words.contains(where: { !$0.text.allSatisfy(\.isWhitespace) }) {
      out.append(block(.paragraph(Words(words), .plain)))
    }
    return out
  }

  // MARK: In a line

  static func runs(_ text: String) -> [Run] {
    var out: [Run] = []
    read(Array(text), [], nil, &out, 0)
    return out
  }

  private static func put(_ text: String, _ style: Run.Style, _ link: Run.Link?, _ out: inout [Run])
  {
    guard !text.isEmpty else { return }
    if let last = out.last, last.style == style, last.link == link, last.image == nil {
      out[out.count - 1].text += text
    } else {
      out.append(Run(text, style, link: link))
    }
  }
  private static func find(_ mark: [Character], in all: [Character], from: Int) -> Int? {
    guard from <= all.count - mark.count else { return nil }
    return (from...(all.count - mark.count)).first { at in
      zip(mark.indices, mark).allSatisfy { all[at + $0] == $1 }
    }
  }
  private static func isWord(_ it: Character?) -> Bool {
    it.map { $0.isLetter || $0.isNumber } ?? false
  }

  private static func read(
    _ all: [Character], _ style: Run.Style, _ link: Run.Link?, _ out: inout [Run], _ depth: Int
  ) {
    var plain = ""
    var at = 0
    // (for a mark that has no end: it is not looked for again and again)
    var without: Set<String> = []
    func flush() {
      put(plain, style, link, &out)
      plain = ""
    }
    func inside(_ range: Range<Int>, _ more: Run.Style, _ to: Run.Link? = nil) {
      read(Array(all[range]), style.union(more), to ?? link, &out, depth + 1)
    }
    func end(_ mark: String, _ from: Int) -> Int? {
      guard !without.contains(mark) else { return nil }
      let it = find(Array(mark), in: all, from: from)
      if it == nil { without.insert(mark) }
      return it
    }
    while at < all.count {
      let letter = all[at]
      let next = at + 1 < all.count ? all[at + 1] : nil
      if letter == "\\", let next, "\\`*_{}[]()#+-.!|~<>\"".contains(next) {
        plain.append(next)
        at += 2
        continue
      }
      if letter == "`" {
        let count = all[at...].prefix { $0 == "`" }.count
        var close = at + count
        while close < all.count {
          guard all[close] == "`" else {
            close += 1
            continue
          }
          let its = all[close...].prefix { $0 == "`" }.count
          if its == count { break }
          close += its
        }
        if close < all.count {
          flush()
          var code = String(all[(at + count)..<close]).replacing("\n", with: " ")
          if count > 1 { code = code.trimmingCharacters(in: .whitespaces) }
          put(code, style.union(.code), link, &out)
          at = close + count
        } else {
          plain += String(repeating: "`", count: count)
          at += count
        }
        continue
      }
      if depth < 8 {
        if letter == "*" || letter == "_" || letter == "~" {
          let count = all[at...].prefix { $0 == letter }.count
          let before = at > 0 ? all[at - 1] : nil
          let after = at + count < all.count ? all[at + count] : nil
          let opens =
            after?.isWhitespace == false && (letter == "*" || !isWord(before) || letter == "~")
          let wanted = letter == "~" ? (count == 2 ? 2 : 0) : count <= 3 ? count : 0
          if opens, wanted > 0 {
            let mark = String(repeating: letter, count: wanted)
            var close = end(mark, at + wanted + 1)
            // (the end of it stands at a word; a longer row of marks is another's)
            while let it = close {
              let row = all[it...].prefix { $0 == letter }.count
              let after = it + row
              let isInWord = letter == "_" && isWord(after < all.count ? all[after] : nil)
              // (three at once end one within another: `**a *b***`)
              if row == wanted || row == 3, !all[it - 1].isWhitespace, !isInWord {
                close = after - wanted
                break
              }
              close = find(Array(mark), in: all, from: after)
            }
            if let close {
              flush()
              let more: Run.Style =
                letter == "~"
                ? .struck : wanted == 1 ? .italic : wanted == 2 ? .bold : [.bold, .italic]
              inside((at + wanted)..<close, more)
              at = close + wanted
              continue
            }
          }
          plain += String(repeating: letter, count: count)
          at += count
          continue
        }
        if letter == "[", next == "[", link == nil, let close = end("]]", at + 2), close > at + 2 {
          let name = String(all[(at + 2)..<close])
          if !name.contains("\n"), !name.contains("[") {
            flush()
            put(name, style, .artifact(name), &out)
            at = close + 2
            continue
          }
        }
        let isImage = letter == "!" && next == "["
        if letter == "[" && link == nil || isImage,
          let found = address(all, from: isImage ? at + 1 : at)
        {
          flush()
          let words = (isImage ? at + 2 : at + 1)..<found.words
          if isImage {
            out.append(
              Run(
                "", style, link: link,
                image: Block.Image(
                  source: found.to, says: String(all[words]), width: nil, height: nil,
                  isFormula: false, caption: nil, link: link)))
          } else if let to = away(found.to) {
            inside(words, [], .away(to))
          } else {
            inside(words, [])  // (an address this app opens nothing of is the words alone)
          }
          at = found.end
          continue
        }
      }
      if letter == "<" || letter == "h", link == nil,
        letter == "<" || !isWord(at > 0 ? all[at - 1] : nil)
      {
        let from = letter == "<" ? at + 1 : at
        if all[from...].starts(with: Array("https://"))
          || all[from...].starts(with: Array("http://"))
        {
          var to = from
          while to < all.count, !all[to].isWhitespace, !"<>\"`".contains(all[to]) { to += 1 }
          let isClosed = letter == "<" && to < all.count && all[to] == ">"
          if letter == "h" {
            while to > from,
              ".,;:!?'*_".contains(all[to - 1])
                || all[to - 1] == ")" && !all[from..<to].contains("(")
            { to -= 1 }
          }
          let address = String(all[from..<to])
          if letter == "h" || isClosed, let url = away(address) {
            flush()
            put(address, style, .away(url), &out)
            at = isClosed ? to + 1 : to
            continue
          }
        }
      }
      if letter == "\n" {
        // two spaces, or nothing: agents mean the lines they write
        while plain.last == " " { plain.removeLast() }
        if plain.last == "\\" { plain.removeLast() }
      }
      plain.append(letter)
      at += 1
    }
    flush()
  }

  /// `[words](address "title")`: where the words end, the address, and where all of it ends.
  private static func address(_ all: [Character], from: Int) -> (words: Int, to: String, end: Int)?
  {
    var (at, depth) = (from, 0)
    while at < all.count {
      if all[at] == "\\" {
        at += 2
        continue
      }
      if all[at] == "[" { depth += 1 }
      if all[at] == "]" {
        depth -= 1
        if depth == 0 { break }
      }
      // (a link's words are never a page long)
      if at - from > 2000 { return nil }
      at += 1
    }
    guard at + 1 < all.count, all[at + 1] == "(" else { return nil }
    var (end, open) = (at + 2, 1)
    while end < all.count {
      if all[end] == "(" { open += 1 }
      if all[end] == ")" { open -= 1 }
      if open == 0 { break }
      if all[end] == "\n" || end - at > 4000 { return nil }
      end += 1
    }
    guard end < all.count else { return nil }
    var to = String(all[(at + 2)..<end]).trimmingCharacters(in: .whitespaces)
    if let title = to.range(of: #"\s+"[^"]*"$"#, options: .regularExpression) {
      to.removeSubrange(title)
    }
    if to.hasPrefix("<"), to.hasSuffix(">") { to = String(to.dropFirst().dropLast()) }
    return (at, to, end + 1)
  }
  private static func away(_ text: String) -> URL? {
    guard let url = URL(string: text), let scheme = url.scheme?.lowercased(),
      ["https", "http", "mailto"].contains(scheme)
    else { return nil }
    return url
  }
}
