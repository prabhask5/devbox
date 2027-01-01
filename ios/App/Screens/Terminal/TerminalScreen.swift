import Core
import SwiftTerm
import UIKit

/// How a terminal looks: its ground, its words, its cursor and its sixteen colours.
struct TerminalLook: Equatable {
  var ground: UInt32
  var words: UInt32
  var cursor: UInt32
  /// Black, red, green, yellow, blue, pink, cyan, white; then the same again, bright.
  var colours: [UInt32]
}

/// The screen of a shell: SwiftTerm's, with the fingers of a phone. One finger scrolls with iOS's own momentum, one that
/// stays takes a word, two change the size of the text. What comes in a flood is taken in once a frame.
final class TerminalScreen: TerminalView {
  static let sizes = 9.0...24.0
  /// Lines that came while somebody reads further up, or nil at the newest.
  var told: (Int?) -> Void = { _ in }
  var types: (Data) -> Void = { _ in }
  var sized: (Line.Size) -> Void = { _ in }
  var opens: (URL) -> Void = { _ in }
  var copied: () -> Void = {}
  /// A small thing happened under the finger: a letter more, a size.
  var ticks: () -> Void = {}
  var zoomed: (Double) -> Void = { _ in }
  /// Ctrl was held for one key, and that one was pressed.
  var released: () -> Void = {}

  private let hand = Hand()
  private var coming: [Data] = []
  private var frames: CADisplayLink?
  private var size = 13.2
  private var look: TerminalLook?
  private var missed = 0
  private var atEnd = true
  private var menu: UIEditMenuInteraction?
  private var pull: UIPanGestureRecognizer?
  private var swipe: UIPanGestureRecognizer?
  private var edge: CADisplayLink?
  private var finger = CGPoint.zero
  private var apart = 0.0
  private var swiped = 0.0
  private var caret: NSKeyValueObservation?

  init(size: Double, look: TerminalLook) {
    self.size = size
    super.init(
      frame: .zero, font: Self.letters(size),
      options: TerminalOptions(
        termName: "xterm-256color", cursorStyle: .steadyBlock, scrollback: 10_000))
    hand.screen = self
    terminalDelegate = hand
    inputAccessoryView = nil  // the row of keys is the app's own
    // (it would drop what is selected at each new line; a tap is told below)
    allowMouseReporting = false
    linkReporting = .none
    caretViewTracksFocus = false  // (whole, also while the keyboard is away)
    keyboardAppearance = .dark
    keyboardDismissMode = .interactive
    contentInsetAdjustmentBehavior = .never
    showsHorizontalScrollIndicator = false
    alwaysBounceVertical = true
    lineSpacing = Self.spacing(size)
    wears(look)
    fingers()
    accessibilityLabel = "Terminal"
    NotificationCenter.default.addObserver(
      self, selector: #selector(letsGo), name: .terminalViewControlModifierReset, object: self)
  }

  required init?(coder: NSCoder) { nil }

  private static func letters(_ size: Double) -> UIFont {
    Letters.register()
    return UIFont(name: Letters.name(.code, .medium), size: size)
      ?? .monospacedSystemFont(ofSize: size, weight: .medium)
  }
  /// A line is one and a half times as high as its letters.
  private static func spacing(_ size: Double) -> CGFloat {
    let font = letters(size)
    return size * 1.5 / max(1, font.ascender - font.descender + font.leading)
  }

  func wears(_ new: TerminalLook) {
    guard new != look else { return }
    look = new
    let colour = { (hex: UInt32) in
      UIColor(
        red: CGFloat(hex >> 16 & 255) / 255, green: CGFloat(hex >> 8 & 255) / 255,
        blue: CGFloat(hex & 255) / 255, alpha: 1)
    }
    nativeBackgroundColor = colour(new.ground)
    nativeForegroundColor = colour(new.words)
    backgroundColor = colour(new.ground)
    caretColor = colour(new.cursor)
    caretTextColor = colour(new.ground)
    selectedTextBackgroundColor = colour(new.cursor).withAlphaComponent(0.42)
    selectionHandleColor = colour(new.cursor)
    installColors(
      new.colours.map {
        SwiftTerm.Color(
          red: UInt16($0 >> 16 & 255) * 257, green: UInt16($0 >> 8 & 255) * 257,
          blue: UInt16($0 & 255) * 257)
      })
    setNeedsDisplay()
  }

  // MARK: what comes

  /// A whole session replaces what stands there in one frame: nothing flickers, and whoever read further up still does.
  func takes(_ bytes: Data, whole: Bool) {
    if whole {
      let far = contentSize.height - contentOffset.y
      let reading = !atEnd
      coming = []
      feed(byteArray: ArraySlice(Self.anew + bytes))
      if reading, cell.height > 0 {
        let row = Int((contentSize.height - far) / cell.height)
        if row > 0 { scrollTo(row: row) }
      }
      return
    }
    coming.append(bytes)
    if !atEnd {
      missed += bytes.reduce(0) { $0 + ($1 == 10 ? 1 : 0) }
      told(missed)
    }
    if frames == nil {
      let link = CADisplayLink(target: Weak(self), selector: #selector(Weak.draws))
      link.add(to: .main, forMode: .common)
      frames = link
    }
    frames?.isPaused = false
  }

  private static let clear = "\u{1B}[H\u{1B}[J\u{1B}[3J"  // words-ok: a terminal's "clear"
  /// As before any program changed it, and empty.
  private static let anew = Data(
    ("\u{1B}[?1049l\u{1B}[r\u{1B}[?6l\u{1B}[?7h\u{1B}[?1l\u{1B}>\u{1B}[?1000l\u{1B}[?1002l\u{1B}[?1003l"
      + "\u{1B}[?1006l\u{1B}[?2004l\u{1B}[?25h\u{1B}[0m" + clear).utf8)

  fileprivate func takesIn() {
    guard !coming.isEmpty else {
      frames?.isPaused = true
      return
    }
    // as much as fits into half a frame; the rest is the next one's
    let until = CACurrentMediaTime() + 0.005
    var done = 0
    while done < coming.count, CACurrentMediaTime() < until {
      var piece = coming[done]
      if piece.count > 32_768 {
        coming[done] = Data(piece.dropFirst(32_768))
        piece = Data(piece.prefix(32_768))
      } else {
        done += 1
      }
      feed(byteArray: ArraySlice(piece))
    }
    coming.removeFirst(done)
  }

  func closes() {
    frames?.invalidate()
    edge?.invalidate()
    frames = nil
    edge = nil
    caret = nil
    updateUiClosed()
  }

  // MARK: where it stands

  override var contentOffset: CGPoint {
    didSet {
      let far = contentSize.height - bounds.height - contentOffset.y
      // somebody has to have taken it away from there: a screen that gets smaller is no reason
      if atEnd, far > 60, isTracking || isDecelerating {
        atEnd = false
        missed = 0
        told(0)
      } else if !atEnd, far < 24 {
        atEnd = true
        told(nil)
      }
    }
  }

  func toNewest() {
    setContentOffset(CGPoint(x: 0, y: max(0, contentSize.height - bounds.height)), animated: true)
  }

  private var cell: CGSize {
    let t = getTerminal()
    let all = getOptimalFrameSize().size
    return CGSize(
      width: all.width / CGFloat(max(1, t.cols)), height: all.height / CGFloat(max(1, t.rows)))
  }

  private func place(_ at: CGPoint) -> Position {
    let t = getTerminal()
    let c = cell
    return Position(
      col: max(0, min(t.cols - 1, Int(at.x / c.width))), row: max(0, Int(at.y / c.height)))
  }

  /// What stands on the screen, for VoiceOver and for a test.
  override var accessibilityValue: String? {
    get {
      guard cell.height > 0, contentSize.height > 0 else { return nil }
      let last = max(0, Int(contentSize.height / cell.height) - 1)
      let first = min(last, max(0, Int(contentOffset.y / cell.height)))
      let end = min(last, first + getTerminal().rows - 1)
      return getTerminal().getText(
        start: Position(col: 0, row: first), end: Position(col: getTerminal().cols, row: end))
    }
    set {}
  }

  // MARK: the keys

  /// A key of the row over the keyboard, by the name that the settings have for it.
  func presses(_ key: String) {
    let arrow = { (letter: String) in
      (self.getTerminal().applicationCursor ? "\u{1B}O" : "\u{1B}[") + letter
    }
    switch key {
    case "esc": out("\u{1B}")
    case "tab": out("\t")
    case "↑": out(arrow("A"))
    case "↓": out(arrow("B"))
    case "→": out(arrow("C"))
    case "←": out(arrow("D"))
    case "ctrl": controlModifier.toggle()
    default: out(controlModifier && key == "/" ? "\u{1F}" : key)
    }
    if key != "ctrl", controlModifier { controlModifier = false }
  }

  private func out(_ words: String) {
    types(Data(words.utf8))
    if !atEnd { toNewest() }
  }

  @objc private func letsGo() { released() }

  /// Every line of what there is, the oldest first, for the search.
  var lines: [String] {
    let t = getTerminal()
    let count = cell.height > 0 ? Int(contentSize.height / cell.height) : t.rows
    return (0..<max(0, count)).map {
      t.getText(start: Position(col: 0, row: $0), end: Position(col: t.cols, row: $0))
    }
  }
  /// Shows a line in the middle, and marks what was found there.
  func shows(line: Int, from: Int, count: Int) {
    let y = Double(line) * cell.height - bounds.height / 2
    setContentOffset(
      CGPoint(x: 0, y: max(0, min(y, contentSize.height - bounds.height))), animated: true)
    selection.setSelection(
      start: Position(col: from, row: line), end: Position(col: from + count, row: line))
    setNeedsDisplay()
  }
  func forgetsSelection() {
    clearSelection()
    setNeedsDisplay()
  }

  // MARK: fingers

  private func fingers() {
    // SwiftTerm's own taps and its menu go: a phone's are below
    for g in gestureRecognizers ?? []
    where g is UITapGestureRecognizer || g is UILongPressGestureRecognizer {
      removeGestureRecognizer(g)
    }
    let tap = UITapGestureRecognizer(target: self, action: #selector(tapped))
    addGestureRecognizer(tap)
    let hold = UILongPressGestureRecognizer(target: self, action: #selector(held))
    hold.minimumPressDuration = 0.42
    addGestureRecognizer(hold)
    addGestureRecognizer(UIPinchGestureRecognizer(target: self, action: #selector(pinched)))
    let pull = UIPanGestureRecognizer(target: self, action: #selector(pulled))
    pull.maximumNumberOfTouches = 1
    pull.delegate = hand
    addGestureRecognizer(pull)
    panGestureRecognizer.require(toFail: pull)
    self.pull = pull
    let swipe = UIPanGestureRecognizer(target: self, action: #selector(swept))
    swipe.maximumNumberOfTouches = 1
    swipe.delegate = hand
    addGestureRecognizer(swipe)
    self.swipe = swipe
    let menu = UIEditMenuInteraction(delegate: hand)
    addInteraction(menu)
    self.menu = menu
  }

  /// SwiftTerm would take every drag for the program's as soon as one asks for the mouse: here a finger scrolls.
  override func mouseModeChanged(source: Terminal) {}

  @objc private func tapped(_ g: UITapGestureRecognizer) {
    if hasActiveSelection {
      clearSelection()
      menu?.dismissMenu()
      setNeedsDisplay()
      return
    }
    let at = place(g.location(in: self))
    let t = getTerminal()
    if let words = t.link(at: .buffer(at), mode: .explicitAndImplicit),
      let url = URL(string: words),
      ["http", "https"].contains(url.scheme?.lowercased())
    {
      return opens(url)
    }
    if t.mouseMode != .off, isFirstResponder { return clicks(at, [0]) }
    if !isFirstResponder { _ = becomeFirstResponder() }
  }

  /// Tells the program in front of a press of the mouse, or of its wheel (4 up, 5 down).
  private func clicks(_ at: Position, _ buttons: [Int]) {
    let t = getTerminal()
    let row = max(0, min(t.rows - 1, at.row - t.buffer.yDisp))
    for b in buttons {
      let flags = t.encodeButton(
        button: b, release: false, shift: false, meta: false, control: false)
      t.sendEvent(buttonFlags: flags, x: at.col, y: row)
      if b == 0 {
        let up = t.encodeButton(button: 0, release: true, shift: false, meta: false, control: false)
        t.sendEvent(buttonFlags: up, x: at.col, y: row)
      }
    }
  }

  @objc private func pinched(_ g: UIPinchGestureRecognizer) {
    if g.state == .began { apart = size }
    guard g.state == .changed || g.state == .ended else { return }
    resize(to: apart * g.scale)
    if g.state == .ended { zoomed(size) }
  }

  func resize(to new: Double) {
    let half = (min(Self.sizes.upperBound, max(Self.sizes.lowerBound, new)) * 2).rounded() / 2
    guard half != size else { return }
    size = half
    // SwiftTerm puts a program's modes back with each new size; the program doesn't know, and would hear wrong keys
    let t = getTerminal()
    let cursor = t.applicationCursor
    let marks = t.bracketedPasteMode
    let mouse = t.mouseMode
    font = Self.letters(half)
    lineSpacing = Self.spacing(half)
    var back = ""
    if cursor { back += "\u{1B}[?1h" }
    if marks { back += "\u{1B}[?2004h" }
    switch mouse {
    case .vt200: back += "\u{1B}[?1000h"
    case .buttonEventTracking: back += "\u{1B}[?1002h"
    case .anyEvent: back += "\u{1B}[?1003h"
    default: break
    }
    if !back.isEmpty { feed(text: back) }
    ticks()
  }

  /// A program that has the whole screen has no history: there a finger turns its wheel, or its arrows.
  @objc private func swept(_ g: UIPanGestureRecognizer) {
    if g.state == .began { swiped = 0 }
    guard g.state == .changed, cell.height > 0 else { return }
    swiped += g.translation(in: self).y
    g.setTranslation(.zero, in: self)
    let lines = Int(swiped / cell.height)
    guard lines != 0 else { return }
    swiped -= Double(lines) * cell.height
    let n = min(12, abs(lines))
    if getTerminal().mouseMode != .off {
      clicks(place(g.location(in: self)), Array(repeating: lines > 0 ? 4 : 5, count: n))
    } else {
      let start = getTerminal().applicationCursor ? "\u{1B}O" : "\u{1B}["
      types(Data(String(repeating: start + (lines > 0 ? "A" : "B"), count: n).utf8))
    }
  }

  // MARK: what is selected

  @objc private func held(_ g: UILongPressGestureRecognizer) {
    let at = g.location(in: self)
    switch g.state {
    case .began:
      menu?.dismissMenu()
      selection.selectWordOrExpression(at: place(at), in: getTerminal().buffer)
      selection.selectionMode = .character
      selection.pivot = selection.start
      setNeedsDisplay()
      ticks()
    case .changed: extends(to: at)
    case .ended, .cancelled:
      stopsRolling()
      shows()
    default: break
    }
  }

  /// One of the two ends is pulled over the text.
  @objc private func pulled(_ g: UIPanGestureRecognizer) {
    let at = g.location(in: self)
    switch g.state {
    case .began:
      menu?.dismissMenu()
      selection.pivot =
        nearer(at, selection.start, selection.end) ? selection.end : selection.start
      extends(to: at)
    case .changed: extends(to: at)
    case .ended, .cancelled:
      stopsRolling()
      shows()
    default: break
    }
  }

  private func middle(_ p: Position) -> CGPoint {
    CGPoint(x: CGFloat(p.col) * cell.width, y: (CGFloat(p.row) + 0.5) * cell.height)
  }

  private func nearer(_ at: CGPoint, _ a: Position, _ b: Position) -> Bool {
    let one = middle(a)
    let two = middle(b)
    return hypot(at.x - one.x, at.y - one.y) < hypot(at.x - two.x, at.y - two.y)
  }

  fileprivate func takesEnd(_ at: CGPoint) -> Bool {
    guard hasActiveSelection else { return false }
    return [selection.start, selection.end].contains {
      let m = middle($0)
      return abs(at.x - m.x) < 26 && abs(at.y - m.y) < max(26, cell.height)
    }
  }

  private func extends(to at: CGPoint) {
    finger = CGPoint(x: at.x, y: at.y - contentOffset.y)
    let start = selection.start
    let end = selection.end
    selection.pivotExtend(bufferPosition: place(at))
    if start != selection.start || end != selection.end { ticks() }
    setNeedsDisplay()
    // at the upper or lower edge the text goes on by itself
    guard finger.y < 36 || finger.y > bounds.height - 36 else { return stopsRolling() }
    guard edge == nil else { return }
    let link = CADisplayLink(target: Weak(self), selector: #selector(Weak.rolls))
    link.add(to: .main, forMode: .common)
    edge = link
  }

  fileprivate func rolls() {
    let by = finger.y < 36 ? (finger.y - 36) / 6 : (finger.y - bounds.height + 36) / 6
    let y = max(0, min(contentSize.height - bounds.height, contentOffset.y + by))
    guard y != contentOffset.y else { return stopsRolling() }
    contentOffset.y = y
    selection.pivotExtend(
      bufferPosition: place(CGPoint(x: finger.x, y: finger.y + contentOffset.y)))
    setNeedsDisplay()
  }

  private func stopsRolling() {
    edge?.invalidate()
    edge = nil
  }

  private func shows() {
    guard hasActiveSelection else { return }
    let a = middle(selection.start)
    let y = max(contentOffset.y + 50, a.y - cell.height / 2)
    menu?.presentEditMenu(
      with: UIEditMenuConfiguration(identifier: nil, sourcePoint: CGPoint(x: a.x + 20, y: y)))
  }

  fileprivate func offers() -> UIMenu {
    UIMenu(children: [
      UIAction(title: "Copy") { [weak self] _ in
        guard let self else { return }
        UIPasteboard.general.string = selection.getSelectedText()
        clearSelection()
        setNeedsDisplay()
        copied()
      },
      UIAction(title: "Paste") { [weak self] _ in
        guard let self else { return }
        clearSelection()
        paste(nil)
      },
      UIAction(title: "Select all") { [weak self] _ in
        guard let self else { return }
        selection.selectAll()
        setNeedsDisplay()
        Task { self.shows() }
      },
    ])
  }

  // MARK: the cursor

  /// Within its line it glides to where it goes.
  override func didMoveToWindow() {
    super.didMoveToWindow()
    guard window != nil, caret == nil, !UIAccessibility.isReduceMotionEnabled,
      let view = subviews.first(where: { String(describing: type(of: $0)).contains("Caret") })
    else { return }
    caret = view.layer.observe(\.position, options: [.old, .new]) { layer, change in
      guard let old = change.oldValue, let new = change.newValue, old.y == new.y, old.x != new.x,
        abs(old.x - new.x) < 110
      else { return }
      let glide = CABasicAnimation(keyPath: "position.x")
      glide.isAdditive = true
      glide.fromValue = old.x - new.x
      glide.toValue = 0
      glide.duration = 0.07
      glide.timingFunction = CAMediaTimingFunction(controlPoints: 0.2, 0.9, 0.3, 1)
      layer.add(glide, forKey: "glide")
    }
  }

  /// A display link holds its target; this one doesn't hold the screen.
  private final class Weak: NSObject {
    weak var screen: TerminalScreen?
    init(_ screen: TerminalScreen) { self.screen = screen }
    @objc func draws() { screen?.takesIn() }
    @objc func rolls() { screen?.rolls() }
  }

  /// Whoever the screen is asked by: SwiftTerm, its gestures and the menu.
  private final class Hand: NSObject, @MainActor TerminalViewDelegate, UIGestureRecognizerDelegate,
    UIEditMenuInteractionDelegate
  {
    weak var screen: TerminalScreen?

    func send(source: TerminalView, data: ArraySlice<UInt8>) { screen?.types(Data(data)) }
    func sizeChanged(source: TerminalView, newCols: Int, newRows: Int) {
      screen?.sized(Line.Size(columns: newCols, rows: newRows))
    }
    func setTerminalTitle(source: TerminalView, title: String) {}
    func hostCurrentDirectoryUpdate(source: TerminalView, directory: String?) {}
    func scrolled(source: TerminalView, position: Double) {}
    func requestOpenLink(source: TerminalView, link: String, params: [String: String]) {}
    func rangeChanged(source: TerminalView, startY: Int, endY: Int) {}
    func bell(source: TerminalView) { screen?.ticks() }
    /// A program in the shell may put something on the clipboard, never read it.
    func clipboardCopy(source: TerminalView, content: Data) {
      guard let words = String(data: content, encoding: .utf8) else { return }
      UIPasteboard.general.string = words
      screen?.copied()
    }

    func gestureRecognizer(_ g: UIGestureRecognizer, shouldReceive touch: UITouch) -> Bool {
      guard let screen else { return false }
      if g === screen.pull { return screen.takesEnd(touch.location(in: screen)) }
      if g === screen.swipe { return screen.getTerminal().isCurrentBufferAlternate }
      return true
    }

    func editMenuInteraction(
      _ interaction: UIEditMenuInteraction, menuFor configuration: UIEditMenuConfiguration,
      suggestedActions: [UIMenuElement]
    ) -> UIMenu? { screen?.offers() }
  }
}
