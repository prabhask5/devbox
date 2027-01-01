import Foundation

/// What is new in a text and what went, word by word: for an artifact that changed while one looks at it.
public struct Compared: Hashable, Sendable {
  public enum What: Sendable { case same, new, gone }
  public struct Part: Hashable, Sendable {
    public var what: What
    public var text: String
  }
  public let parts: [Part]
  public var isSame: Bool { parts.allSatisfy { $0.what == .same } }

  public init(_ old: String, _ new: String) {
    let (a, b) = (Self.words(old), Self.words(new))
    var out: [Part] = []
    func add(_ what: What, _ text: Substring) {
      if out.last?.what == what {
        out[out.count - 1].text += text
      } else {
        out.append(Part(what: what, text: String(text)))
      }
    }
    let head = zip(a, b).prefix { $0 == $1 }.count
    let tail = min(
      zip(a.reversed(), b.reversed()).prefix { $0 == $1 }.count, min(a.count, b.count) - head)
    let (left, right) = (Array(a[head..<(a.count - tail)]), Array(b[head..<(b.count - tail)]))
    for word in a[..<head] { add(.same, word) }
    if left.count * right.count > 1_000_000 {
      // (so much is another that no reader follows it word by word)
      for word in left { add(.gone, word) }
      for word in right { add(.new, word) }
    } else {
      // the longest row of words that both have
      let wide = right.count + 1
      var long = [Int32](repeating: 0, count: (left.count + 1) * wide)
      for i in stride(from: left.count - 1, through: 0, by: -1) {
        for j in stride(from: right.count - 1, through: 0, by: -1) {
          long[i * wide + j] =
            left[i] == right[j]
            ? long[(i + 1) * wide + j + 1] + 1
            : max(long[(i + 1) * wide + j], long[i * wide + j + 1])
        }
      }
      var (i, j) = (0, 0)
      while i < left.count || j < right.count {
        if i < left.count, j < right.count, left[i] == right[j] {
          add(.same, left[i])
          i += 1
          j += 1
        } else if i < left.count,
          j == right.count || long[(i + 1) * wide + j] >= long[i * wide + j + 1]
        {
          add(.gone, left[i])
          i += 1
        } else {
          add(.new, right[j])
          j += 1
        }
      }
    }
    for word in a[(a.count - tail)...] { add(.same, word) }
    parts = out
  }

  /// Words and what is between them, so that together they are the text.
  private static func words(_ text: String) -> [Substring] {
    var (out, from) = ([Substring](), text.startIndex)
    for at in text.indices where at > from {
      if text[at].isWhitespace != text[from].isWhitespace {
        out.append(text[from..<at])
        from = at
      }
    }
    if from < text.endIndex { out.append(text[from...]) }
    return out
  }
}

extension Artifact {
  /// What of it is another than it was: the elements that are new, by id, and those that changed, word by word.
  public func changes(since old: Artifact) -> (new: Set<String>, changed: [String: Compared]) {
    let before = Dictionary(old.elements.map { ($0.id, $0) }, uniquingKeysWith: { $1 })
    var (new, changed): (Set<String>, [String: Compared]) = ([], [:])
    for it in elements {
      guard let was = before[it.id] else {
        new.insert(it.id)
        continue
      }
      if was.words != it.words { changed[it.id] = Compared(was.words, it.words) }
    }
    return (new, changed)
  }
}
