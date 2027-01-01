import Foundation

// A text, as it is drawn: what was Markdown or HTML is a list of blocks with lines of letters in them. Nothing in this
// folder knows of DevRex or of a screen.
//
//     let text = Written(markdown: words)
//     ForEach(text.blocks) { block in switch block.what { … } }
//
// It draws whatever it is given and never fails: what it does not know is the words in it, and what runs a program or
// looks different elsewhere (script, style, form) is nothing.

public struct Written: Hashable, Sendable {
  public let blocks: [Block]
  /// What small numbers in the text stand for, in the order they come. They are in no block.
  public let footnotes: [Footnote]
  /// Where a link within the text leads: a place's name, and the block it is in.
  public let places: [String: Int]
  /// What its pictures are asked for by, each once.
  public let pictures: [String]
  public let words: Int

  /// `base`: what an address without a beginning is of.
  public init(html: String, base: URL? = nil) {
    self = Writer.write(Markup.parse(html), base: base)
  }
  init(
    blocks: [Block], footnotes: [Footnote], places: [String: Int], pictures: [String], words: Int
  ) {
    self.blocks = blocks
    self.footnotes = footnotes
    self.places = places
    self.pictures = pictures
    self.words = words
  }
  public var isEmpty: Bool { blocks.isEmpty && footnotes.isEmpty }

  public struct Footnote: Hashable, Identifiable, Sendable {
    /// From 1, as the links name it.
    public let id: Int
    public let blocks: [Block]
  }
}

public struct Block: Hashable, Identifiable, Sendable {
  /// The same each time the same text is read, and in order from the top.
  public let id: Int
  public let what: What

  public indirect enum What: Hashable, Sendable {
    /// 1 to 6.
    case heading(Int, Words)
    case paragraph(Words, Manner)
    case list(List)
    /// Words, and what they mean.
    case terms([Term])
    case quote([Block])
    case code(String)
    case picture(Image)
    case table(Table)
    /// It opens at a touch.
    case fold(title: Words, [Block], isOpen: Bool)
    /// A frame of its own round these, by the name its class has: "containment", "facts".
    case box(String, [Block])
    case rule
  }

  public enum Manner: Hashable, Sendable {
    case plain
    /// The first words of a story, larger.
    case lead
    /// Under something: who said it, what a table is of.
    case caption
  }
  public struct List: Hashable, Sendable {
    public struct Item: Hashable, Identifiable, Sendable {
      public let id: Int
      public let blocks: [Block]
      /// For a list of things to do: whether it is done.
      public let isDone: Bool?
    }
    /// The number of the first; nil for dots.
    public let start: Int?
    public let items: [Item]
  }
  public struct Term: Hashable, Identifiable, Sendable {
    public let id: Int
    public let names: [Words]
    public let blocks: [Block]
  }
  public struct Image: Hashable, Sendable {
    /// As the text names it, for whoever fetches it.
    public let source: String
    /// What it shows, for VoiceOver.
    public let says: String
    /// As wide and high as the text says that it is, to keep its room.
    public let width: Double?
    public let height: Double?
    /// Black lines on nothing: made light by night.
    public let isFormula: Bool
    public let caption: Words?
    public let link: Run.Link?
  }
  public struct Table: Hashable, Sendable {
    public struct Cell: Hashable, Identifiable, Sendable {
      public let id: Int
      public let blocks: [Block]
      public let isHead: Bool
      public let columns: Int
      public let rows: Int
    }
    public struct Row: Hashable, Identifiable, Sendable {
      public let id: Int
      public let cells: [Cell]
    }
    public let caption: Words?
    public let rows: [Row]
    /// How many columns the widest row has.
    public let columns: Int
  }

  /// Its words alone.
  public var text: String {
    func all(_ blocks: [Block]) -> String { blocks.map(\.text).joined(separator: "\n") }
    return switch what {
    case .heading(_, let line), .paragraph(let line, _): line.text
    case .list(let list): list.items.map { all($0.blocks) }.joined(separator: "\n")
    case .terms(let terms):
      terms.map { ($0.names.map(\.text) + [all($0.blocks)]).joined(separator: "\n") }
        .joined(separator: "\n")
    case .quote(let blocks), .box(_, let blocks): all(blocks)
    case .code(let code): code
    case .picture(let image): image.caption?.text ?? ""
    case .table(let table):
      ((table.caption.map { [$0.text] } ?? [])
        + table.rows.map { $0.cells.map { all($0.blocks) }.joined(separator: "\t") })
        .joined(separator: "\n")
    case .fold(let title, let blocks, _): title.text + "\n" + all(blocks)
    case .rule: ""
    }
  }
}

/// Words in a row, which are set in lines where they are drawn.
public struct Words: Hashable, Sendable {
  public enum Side: Hashable, Sendable { case natural, centre, far }
  public let runs: [Run]
  public let side: Side
  /// Its words go from right to left.
  public let isRightToLeft: Bool

  public init(_ runs: [Run], side: Side = .natural, isRightToLeft: Bool? = nil) {
    self.runs = runs
    self.side = side
    self.isRightToLeft = isRightToLeft ?? Self.goesLeft(runs)
  }
  public var text: String { runs.map { $0.image?.says ?? $0.text }.joined() }
  public var isEmpty: Bool { runs.isEmpty }

  /// As the first letter that has a direction says.
  private static func goesLeft(_ runs: [Run]) -> Bool {
    for run in runs {
      for one in run.text.unicodeScalars {
        switch one.value {
        case 0x590...0x8FF, 0xFB1D...0xFDFF, 0xFE70...0xFEFE, 0x10800...0x10FFF, 0x1E800...0x1EFFF:
          return true
        default: if one.properties.isAlphabetic { return false }
        }
      }
    }
    return false
  }
}

public struct Run: Hashable, Sendable {
  public struct Style: OptionSet, Hashable, Sendable {
    public let rawValue: Int
    public init(rawValue: Int) { self.rawValue = rawValue }
    public static let bold = Style(rawValue: 1)
    public static let italic = Style(rawValue: 2)
    public static let underlined = Style(rawValue: 4)
    public static let struck = Style(rawValue: 8)
    public static let code = Style(rawValue: 16)
    public static let low = Style(rawValue: 32)
    public static let high = Style(rawValue: 64)
    public static let small = Style(rawValue: 128)
    public static let marked = Style(rawValue: 256)
    /// Under a black bar. Its letters are only as long as what was there.
    public static let blackened = Style(rawValue: 512)
  }
  public enum Link: Hashable, Sendable {
    case away(URL)
    /// A place of this text, in `Written.places`.
    case within(String)
    /// One of `Written.footnotes`, by its number.
    case footnote(Int)
    /// An artifact, by its title: `[[Sign-in rules]]`.
    case artifact(String)
  }
  /// With `\n` where a line ends.
  public var text: String
  public var style: Style
  public var link: Link?
  /// A small picture among the words, in place of `text`: a formula.
  public var image: Block.Image?
  /// "ja", where the text says so: for the right letters and the right voice.
  public var language: String?

  public init(
    _ text: String, _ style: Style = [], link: Link? = nil, image: Block.Image? = nil,
    language: String? = nil
  ) {
    self.text = text
    self.style = style
    self.link = link
    self.image = image
    self.language = language
  }
}
