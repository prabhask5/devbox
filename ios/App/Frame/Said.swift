import SwiftUI
import Wire

/// What you did, and what came of it: one capsule of glass over the bar, one at a time, with his eyes in its mood.
struct SaidView: View {
  let said: Messages
  /// How far over the lower edge.
  let over: Double
  @State private var pulled = 0.0
  @Environment(\.accessibilityReduceMotion) private var calm

  var body: some View {
    ZStack(alignment: .bottom) {
      if let it = said.shown {
        one(it)
          .id(it.key)
          .offset(y: pulled)
          .gesture(
            DragGesture(minimumDistance: 4)
              .onChanged {
                if pulled == 0 { said.hold() }
                pulled = max(-4, $0.translation.height)
                if pulled == 0 { pulled = 0.01 }
              }
              .onEnded { _ in
                let goes = pulled > 24
                said.letGo()
                if goes { said.putAway() }
                withAnimation(Move.said) { pulled = 0 }
              }
          )
          .transition(
            calm
              ? .opacity
              : .asymmetric(
                insertion: .scale(scale: 0.86).combined(with: .offset(y: 60))
                  .combined(with: .opacity),
                removal: .scale(scale: 0.9).combined(with: .offset(y: 50))
                  .combined(with: .opacity)))
      }
    }
    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottom)
    .padding(.horizontal, 16)
    .padding(.bottom, over)
    .animation(Move.said, value: said.shown?.key)
    .ignoresSafeArea()
    .onChange(of: said.shown?.key) {
      pulled = 0
      guard let it = said.shown else { return }
      AccessibilityNotification.Announcement(
        [it.text, it.about].compactMap { $0 }.joined(separator: " ")
      ).post()
    }
  }

  private func one(_ it: Messages.Message) -> some View {
    HStack(spacing: 12) {
      Eyes(it.key.hasPrefix("bad ") ? .bad : .good)
      VStack(alignment: .leading, spacing: 0) {
        Text(it.text).face(15, .semibold, most: 1.4)
        if let about = it.about {
          Text(about).face(13.5, most: 1.4).foregroundStyle(Ink.quiet)
        }
      }
      .frame(maxWidth: .infinity, alignment: .leading)
      if let button = it.button {
        Button {
          Feel.play(.tap)
          said.pressButton()
        } label: {
          Text(button.label).face(13.5, .semibold, most: 1.3)
            .opacity(said.isWorking ? 0 : 1)
            .overlay { if said.isWorking { Eyes(.work) } }
            .padding(.horizontal, 13).frame(minHeight: 36)
            .background(Ink.pressed, in: .capsule)
            .contentShape(.rect.inset(by: -6))
        }
        .buttonStyle(Gives(scale: 0.93)).clipShape(.capsule)
        .disabled(said.isWorking)
      }
      Button {
        Feel.play(.tick)
        said.putAway()
      } label: {
        Sign(.cross, 14).foregroundStyle(Ink.faint).frame(width: 30, height: 44)
          .contentShape(.rect)
      }
      .buttonStyle(.plain).accessibilityLabel("Put it away")
    }
    .foregroundStyle(Ink.text)
    .padding(.leading, 14).padding(.trailing, 6).padding(.vertical, 6)
    .frame(minHeight: 54)
    .overlay(alignment: .bottom) { if it.button?.label == "Undo" { Left(said: said) } }
    .clipShape(.rect(cornerRadius: 27, style: .continuous))
    .glassEffect(.regular.interactive(), in: .rect(cornerRadius: 27, style: .continuous))
  }

  /// The line of its time runs out. It is one movement handed over whole, and stands still while it is held.
  private struct Left: View {
    let said: Messages
    @State private var part = 1.0
    var body: some View {
      Capsule().fill(Ink.mint).frame(height: 3)
        .shadow(color: Ink.mint, radius: 4)
        .scaleEffect(x: part, anchor: .leading)
        .padding(.horizontal, 24).padding(.bottom, 4)
        .opacity(said.goesAt == nil ? 0 : 1)
        .onChange(of: said.goesAt, initial: true) {
          guard let end = said.goesAt else { return }
          let time = (end - .now).components
          let left = max(0, Double(time.seconds) + Double(time.attoseconds) / 1e18)
          part = min(1, left / 6)
          withAnimation(.linear(duration: left)) { part = 0 }
        }
        .accessibilityHidden(true)
    }
  }
}
