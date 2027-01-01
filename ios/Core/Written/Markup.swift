import Foundation

/// HTML as a tree, as it is written: of a server that cleaned it, so what a browser does for broken pages is not done
/// here, but that nothing breaks it.
enum Markup {
  final class Element {
    let tag: String
    let attributes: [String: String]
    fileprivate(set) var kids: [Node] = []
    /// (Set once the tree is whole.)
    fileprivate(set) weak var parent: Element?

    init(_ tag: String, _ attributes: [String: String] = [:]) {
      self.tag = tag
      self.attributes = attributes
    }
    func has(_ name: String) -> Bool {
      attributes["class"]?.split(whereSeparator: \.isWhitespace).contains { $0 == name } ?? false
    }
    var text: String {
      kids.map {
        switch $0 {
        case .text(let text): text
        case .element(let one): one.text
        }
      }.joined()
    }
    var elements: [Element] {
      kids.compactMap { if case .element(let one) = $0 { one } else { nil } }
    }
    /// Itself and all in it, from the top.
    func each(_ act: (Element) -> Void) {
      act(self)
      for one in elements { one.each(act) }
    }
  }
  enum Node {
    case element(Element)
    case text(String)
  }

  /// Deeper than this nothing is nested: words go on, tags do not count.
  static let deepest = 120

  private static let bare: Set = [
    "br", "hr", "img", "input", "wbr", "meta", "link", "source", "col", "area", "base", "embed",
    "param", "track",
  ]
  private static let silent: Set = [
    "script", "style", "textarea", "title", "noscript", "template", "iframe", "object", "svg",
    "math", "select", "button", "video", "audio", "canvas", "head",
  ]
  /// A new one of these ends one that is still open, up to whatever holds them.
  private static let ends: [String: (also: Set<String>, within: Set<String>)] = [
    "p": (["p"], ["div", "li", "td", "th", "blockquote", "details", "dd", "figure"]),
    "li": (["li"], ["ul", "ol"]),
    "dt": (["dt", "dd"], ["dl"]),
    "dd": (["dt", "dd"], ["dl"]),
    "tr": (["tr", "td", "th"], ["table"]),
    "td": (["td", "th"], ["tr", "table"]),
    "th": (["td", "th"], ["tr", "table"]),
  ]

  static func parse(_ html: String) -> Element {
    var html = html
    let root = Element("body")
    html.withUTF8 { read($0, into: root) }
    return root
  }

  private static func read(_ all: UnsafeBufferPointer<UInt8>, into root: Element) {
    var open = [root]
    var at = 0
    var words = 0  // where the words began that were not put down yet

    func put(_ node: Node) {
      let top = open[open.count - 1]
      top.kids.append(node)
      if case .element(let one) = node { one.parent = top }
    }
    func putWords(to end: Int) {
      if end > words { put(.text(plain(all[words..<end]))) }
    }
    func begins(_ text: StaticString, at: Int) -> Bool {
      guard at + text.utf8CodeUnitCount <= all.count else { return false }
      for n in 0..<text.utf8CodeUnitCount where small(all[at + n]) != text.utf8Start[n] {
        return false
      }
      return true
    }

    while at < all.count {
      guard all[at] == 0x3C else {
        at += 1
        continue
      }
      if begins("<!--", at: at) {
        putWords(to: at)
        at += 4
        while at < all.count, !begins("-->", at: at) { at += 1 }
        at = min(at + 3, all.count)
        words = at
        continue
      }
      let isEnd = at + 1 < all.count && all[at + 1] == 0x2F
      let from = at + (isEnd ? 2 : 1)
      guard from < all.count, isLetter(all[from]) || all[from] == 0x21 || all[from] == 0x3F else {
        at += 1  // a sign of its own: 1 < 2
        continue
      }
      putWords(to: at)
      var tag = ""
      at = from
      while at < all.count, !isSpace(all[at]), all[at] != 0x3E, all[at] != 0x2F {
        tag.unicodeScalars.append(Unicode.Scalar(small(all[at])))
        at += 1
      }
      let attributes = attributes(all, &at)
      words = at
      if tag.hasPrefix("!") || tag.hasPrefix("?") { continue }
      if isEnd {
        if let which = open.lastIndex(where: { $0.tag == tag }), which > 0 {
          open.removeSubrange(which...)
        } else if tag == "br" {
          put(.element(Element("br")))
        }
        continue
      }
      if silent.contains(tag) {
        // All of it is passed over, whatever is in it; one in another of its kind, too.
        var deep = 1
        while at < all.count, deep > 0 {
          if all[at] == 0x3C {
            let isEnd = at + 1 < all.count && all[at + 1] == 0x2F
            let name = at + (isEnd ? 2 : 1)
            let after = name + tag.utf8.count
            if after <= all.count, zip(tag.utf8, all[name..<after]).allSatisfy({ $0 == small($1) }),
              after == all.count || !isLetter(all[after])
            {
              deep += isEnd ? -1 : 1
              at = after
              while at < all.count, all[at] != 0x3E { at += 1 }
            }
          }
          at += 1
        }
        at = min(at, all.count)
        words = at
        continue
      }
      if let rule = ends[tag] {
        var n = open.count - 1
        while n > 0, !rule.within.contains(open[n].tag) {
          if rule.also.contains(open[n].tag) { open.removeSubrange(n...) }
          n -= 1
        }
      }
      let new = Element(tag, attributes)
      put(.element(new))
      if !bare.contains(tag), open.count < deepest { open.append(new) }
    }
    putWords(to: all.count)
  }

  /// What stands between the name of a tag and its `>`, which is passed over.
  private static func attributes(_ all: UnsafeBufferPointer<UInt8>, _ at: inout Int)
    -> [String: String]
  {
    var out: [String: String] = [:]
    while at < all.count, all[at] != 0x3E {
      if isSpace(all[at]) || all[at] == 0x2F {
        at += 1
        continue
      }
      let from = at
      while at < all.count, !isSpace(all[at]), all[at] != 0x3D, all[at] != 0x3E, all[at] != 0x2F {
        at += 1
      }
      let name = String(decoding: all[from..<at].map(small), as: UTF8.self)
      while at < all.count, isSpace(all[at]) { at += 1 }
      var value = ""
      if at < all.count, all[at] == 0x3D {
        at += 1
        while at < all.count, isSpace(all[at]) { at += 1 }
        if at < all.count, all[at] == 0x22 || all[at] == 0x27 {
          let mark = all[at]
          at += 1
          let from = at
          while at < all.count, all[at] != mark { at += 1 }
          value = plain(all[from..<at])
          at = min(at + 1, all.count)
        } else {
          let from = at
          while at < all.count, !isSpace(all[at]), all[at] != 0x3E { at += 1 }
          value = plain(all[from..<at])
        }
      } else if at == from {
        at += 1  // a sign that belongs to nothing
        continue
      }
      if out[name] == nil { out[name] = value }
    }
    at = min(at + 1, all.count)
    return out
  }

  private static func small(_ byte: UInt8) -> UInt8 { byte >= 65 && byte <= 90 ? byte + 32 : byte }
  private static func isLetter(_ byte: UInt8) -> Bool { (97...122).contains(small(byte)) }
  private static func isSpace(_ byte: UInt8) -> Bool { byte == 32 || (9...13).contains(byte) }

  // MARK: &amp;

  private static func plain(_ bytes: Slice<UnsafeBufferPointer<UInt8>>) -> String {
    guard bytes.contains(0x26) else { return String(decoding: bytes, as: UTF8.self) }
    var out: [UInt8] = []
    out.reserveCapacity(bytes.count)
    var at = bytes.startIndex
    while at < bytes.endIndex {
      if bytes[at] == 0x26, let end = bytes[at...].prefix(34).firstIndex(of: 0x3B),
        let sign = sign(String(decoding: bytes[(at + 1)..<end], as: UTF8.self))
      {
        out += sign.utf8
        at = end + 1
      } else {
        out.append(bytes[at])
        at += 1
      }
    }
    return String(decoding: out, as: UTF8.self)
  }

  private static func sign(_ name: String) -> String? {
    if name.hasPrefix("#") {
      let isHex = name.dropFirst().first?.lowercased() == "x"
      let code = isHex ? UInt32(name.dropFirst(2), radix: 16) : UInt32(name.dropFirst())
      return code.flatMap { $0 == 0 ? nil : Unicode.Scalar($0) }.map { String($0) }
    }
    return signs[name]
  }
  private static let signs: [String: String] = [
    "amp": "&", "lt": "<", "gt": ">", "quot": "\"", "apos": "'", "nbsp": "\u{A0}",
    "ndash": "\u{2013}", "mdash": "\u{2014}", "hellip": "\u{2026}", "lsquo": "\u{2018}",
    "rsquo": "\u{2019}", "sbquo": "\u{201A}", "ldquo": "\u{201C}", "rdquo": "\u{201D}",
    "bdquo": "\u{201E}", "laquo": "\u{AB}", "raquo": "\u{BB}", "lsaquo": "\u{2039}",
    "rsaquo": "\u{203A}", "bull": "\u{2022}", "middot": "\u{B7}", "deg": "\u{B0}",
    "times": "\u{D7}", "divide": "\u{F7}", "plusmn": "\u{B1}", "minus": "\u{2212}",
    "frac12": "\u{BD}", "frac14": "\u{BC}", "frac34": "\u{BE}", "sup1": "\u{B9}", "sup2": "\u{B2}",
    "sup3": "\u{B3}", "micro": "\u{B5}", "para": "\u{B6}", "sect": "\u{A7}", "copy": "\u{A9}",
    "reg": "\u{AE}", "trade": "\u{2122}", "euro": "\u{20AC}", "pound": "\u{A3}", "yen": "\u{A5}",
    "cent": "\u{A2}", "iexcl": "\u{A1}", "iquest": "\u{BF}", "szlig": "\u{DF}", "auml": "\u{E4}",
    "ouml": "\u{F6}", "uuml": "\u{FC}", "Auml": "\u{C4}", "Ouml": "\u{D6}", "Uuml": "\u{DC}",
    "eacute": "\u{E9}", "egrave": "\u{E8}", "ecirc": "\u{EA}", "agrave": "\u{E0}",
    "aacute": "\u{E1}", "acirc": "\u{E2}", "aring": "\u{E5}", "aelig": "\u{E6}",
    "ccedil": "\u{E7}", "iacute": "\u{ED}", "icirc": "\u{EE}", "iuml": "\u{EF}",
    "ntilde": "\u{F1}", "oacute": "\u{F3}", "ocirc": "\u{F4}", "oslash": "\u{F8}",
    "uacute": "\u{FA}", "ugrave": "\u{F9}", "ucirc": "\u{FB}", "larr": "\u{2190}",
    "uarr": "\u{2191}", "rarr": "\u{2192}", "darr": "\u{2193}", "harr": "\u{2194}",
    "infin": "\u{221E}", "asymp": "\u{2248}", "ne": "\u{2260}", "le": "\u{2264}", "ge": "\u{2265}",
    "dagger": "\u{2020}", "Dagger": "\u{2021}", "prime": "\u{2032}", "Prime": "\u{2033}",
    "ensp": "\u{2002}", "emsp": "\u{2003}", "thinsp": "\u{2009}", "zwnj": "\u{200C}",
    "zwj": "\u{200D}", "shy": "\u{AD}", "alpha": "\u{3B1}", "beta": "\u{3B2}", "gamma": "\u{3B3}",
    "delta": "\u{3B4}", "lambda": "\u{3BB}", "mu": "\u{3BC}", "pi": "\u{3C0}", "sigma": "\u{3C3}",
    "omega": "\u{3C9}", "Delta": "\u{394}", "Omega": "\u{3A9}", "check": "\u{2713}",
  ]
}
