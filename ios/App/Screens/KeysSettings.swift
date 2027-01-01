import Core
import SwiftUI

/// The eight over the keyboard: dragged to another place, held to become another one.
struct KeysSettings: View {
  @Environment(Desk.self) private var desk
  @State private var keys: [String] = []
  @State private var picks: Int?
  /// Which one is dragged, and how far.
  @State private var drags: Int?
  @State private var by = CGSize.zero
  @State private var size = CGSize(width: 80, height: 52)
  private static let more = ["←", "→", "-", "_", ":", "$", "*", "&"]

  var body: some View {
    Page(back: "Terminal keys") {
      VStack(alignment: .leading, spacing: 13) {
        Text("Keys over the keyboard").face(15.5, .semibold)
        LazyVGrid(columns: Array(repeating: GridItem(spacing: 9), count: 4), spacing: 9) {
          ForEach(Array(keys.enumerated()), id: \.element) { i, key in cap(i, key) }
        }
        if let picks { others(for: picks) }
      }
      .padding(16)
      .card()
      Foot("Drag to reorder. Hold one to change it.")
      Heading("The stick")
      Rows(inset: 14) {
        Row(
          "Pull it to move the cursor", "The further, the faster. It ticks for every letter.",
          wraps: true
        ) {
          Switch("The stick", desk.choices.hasStick) { desk.choices.hasStick = $0 }
        }
      }
      Heading("Letters")
      Rows(inset: 14) {
        Leads("Their size", "\(desk.choices.letters.formatted()) points") {
          desk.opens { LettersSheet() }
        }
      }
    }
    .onAppear { keys = desk.dev.settings?.keys ?? TerminalPane.usual }
    .onChange(of: desk.dev.settings?.keys) {
      if drags == nil, let new = desk.dev.settings?.keys { withAnimation(Move.fold) { keys = new } }
    }
  }

  private func cap(_ i: Int, _ key: String) -> some View {
    Text(key).face(15.5, .medium, .code, most: 1.3)
      .frame(maxWidth: .infinity, minHeight: 52)
      .background(Ink.raised, in: .rect(cornerRadius: 17, style: .continuous))
      .overlay {
        if picks == i {
          RoundedRectangle(cornerRadius: 17, style: .continuous)
            .strokeBorder(Ink.mint, lineWidth: 2)
        }
      }
      .onGeometryChange(for: CGSize.self) {
        $0.size
      } action: {
        size = $0
      }
      .scaleEffect(drags == i ? 1.1 : picks == i ? 1.06 : 1)
      .offset(drags == i ? by : .zero)
      .zIndex(drags == i ? 1 : 0)
      .gesture(drag(i))
      .onLongPressGesture(minimumDuration: 0.43) {
        Feel.play(.thud, .servo)
        withAnimation(Move.menu) { picks = picks == i ? nil : i }
      }
      .accessibilityLabel(TerminalPane.name(key))
      .accessibilityHint("Held, it can be changed")
      .accessibilityAction(named: "Change it") { picks = i }
  }

  private func others(for i: Int) -> some View {
    Flow {
      ForEach((TerminalPane.usual + Self.more).filter { !keys.contains($0) }, id: \.self) { key in
        Chip(action: {
          keys[i] = key
          withAnimation(Move.fold) { picks = nil }
          saves()
        }) { Text(key).face(14, .medium, .code).frame(minWidth: 18) }
      }
    }
    .transition(.scale(scale: 0.6, anchor: .top).combined(with: .opacity))
  }

  private func drag(_ i: Int) -> some Gesture {
    DragGesture(minimumDistance: 8)
      .onChanged {
        if drags == nil { Feel.play(.tap) }
        (drags, by) = (i, $0.translation)
      }
      .onEnded {
        let column = i % 4 + Int(($0.translation.width / (size.width + 9)).rounded())
        let row = i / 4 + Int(($0.translation.height / (size.height + 9)).rounded())
        let to = min(keys.count - 1, max(0, min(3, max(0, column)) + 4 * max(0, row)))
        withAnimation(Move.fold) {
          (drags, by) = (nil, .zero)
          keys.insert(keys.remove(at: i), at: to)
        }
        guard to != i else { return }
        Feel.play(.tick, .latch)
        saves()
      }
  }
  private func saves() {
    let new = keys
    Task {
      if await desk.does(.keys(new)) == nil, let old = desk.dev.settings?.keys {
        withAnimation(Move.fold) { keys = old }
      }
    }
  }
}
