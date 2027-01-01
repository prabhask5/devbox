import Core
import SwiftUI

/// The five places on glass, with his visor as its lens: it stretches to the next place with its eyes on it. Beside it
/// the round key for a new session, which is *Power up* while devbox sleeps.
struct Bar: View {
  @Environment(Desk.self) private var desk
  @Environment(\.accessibilityReduceMotion) private var calm
  @Namespace private var glass
  @State private var looks = 0.0
  @State private var shut = false
  @State private var iconIn = true

  var body: some View {
    let small = desk.isSmall
    let needs = desk.dev.needs.count
    HStack(spacing: 0) {
      HStack(spacing: 0) {
        ForEach(Place.tabs, id: \.self) { place in
          let on = place == desk.tab
          if !small || on {
            Button {
              if small { withAnimation(Move.bar) { desk.toTop += 1 } } else { desk.turn(to: place) }
            } label: {
              VStack(spacing: 3) {
                ZStack {
                  if on { lens.matchedGeometryEffect(id: "lens", in: glass) }
                  Sign(place.sign, 21, fixed: true)
                    .foregroundStyle(on ? Ink.glow : Ink.quiet)
                    .opacity(on && !iconIn ? 0 : 1)
                    .scaleEffect(on && !iconIn ? 0.4 : 1)
                }
                .frame(height: small ? 46 : 35)
                if !small {
                  Text(place.name).font(Letters.font(10.5, .semibold)).lineLimit(1)
                    .foregroundStyle(on ? Ink.text : Ink.quiet)
                }
              }
              .frame(maxWidth: .infinity, maxHeight: .infinity)
              .overlay(alignment: .topTrailing) {
                if place == .home, needs > 0 {
                  Text("\(needs)").font(Letters.font(11, .bold)).monospacedDigit()
                    .contentTransition(.numericText())
                    .foregroundStyle(Ink.dark)
                    .padding(.horizontal, 5).frame(minWidth: 18, minHeight: 18)
                    .background(Ink.amber, in: .capsule)
                    .padding(.top, 3).padding(.trailing, small ? 1 : 7)
                }
              }
              .contentShape(.rect)
            }
            .buttonStyle(.plain)
            .accessibilityLabel(place.name)
            .accessibilityValue(place == .home && needs > 0 ? "\(needs) need you" : "")
            .accessibilityAddTraits(on ? [.isSelected, .isTabBar] : .isTabBar)
          }
        }
      }
      .padding(.horizontal, 5)
      .frame(height: 62)
      .frame(maxWidth: small ? 62 : 298)
      .glassEffect(.regular.interactive(), in: .capsule)
      .gesture(slide, isEnabled: !small)
      Spacer(minLength: 10)
      Fab()
    }
    .onChange(of: desk.turns) { glances() }
  }

  private var lens: some View {
    RoundedRectangle(cornerRadius: 18, style: .continuous)
      .fill(
        RadialGradient(
          colors: [Color(uiColor: .of(0x2B3A63)), Ink.visor], center: .top, startRadius: 0,
          endRadius: 40)
      )
      .overlay {
        RoundedRectangle(cornerRadius: 18, style: .continuous)
          .strokeBorder(Ink.glow.opacity(0.33), lineWidth: 1)
      }
      .overlay {
        HStack(spacing: 7) {
          RoundedRectangle(cornerRadius: 2).fill(Ink.glow).frame(width: 9, height: 8)
          RoundedRectangle(cornerRadius: 2).fill(Ink.glow).frame(width: 9, height: 8)
        }
        .scaleEffect(x: 1, y: shut ? 0.1 : 1)
        .offset(x: looks)
        .opacity(iconIn ? 0 : 1)
      }
      .shadow(color: Ink.glow.opacity(0.3), radius: 9)
      .padding(.horizontal, desk.isSmall ? 0 : 5)
  }

  /// It looks where it goes, blinks, and the sign is there.
  private func glances() {
    guard !calm else { return }
    (iconIn, shut, looks) = (false, false, desk.side * 3)
    Task {
      try? await Task.sleep(for: .milliseconds(330))
      withAnimation(.easeIn(duration: 0.08)) { shut = true }
      try? await Task.sleep(for: .milliseconds(85))
      withAnimation(.easeOut(duration: 0.14)) { iconIn = true }
      looks = 0
    }
  }

  private var slide: some Gesture {
    DragGesture(minimumDistance: 16).onEnded { it in
      let at = min(4, max(0, Int((it.location.x - 5) / 57.6)))
      if Place.tabs[at] != desk.tab { desk.turn(to: Place.tabs[at]) }
    }
  }
}

/// *New session*, or *Power up*.
private struct Fab: View {
  @Environment(Desk.self) private var desk
  var body: some View {
    let asleep = desk.dev.power?.isAway ?? false
    let works = desk.dev.showsWork(.wake)
    Button {
      guard !works else { return }
      if asleep { desk.wakes() } else { desk.begins() }
    } label: {
      ZStack {
        Circle().strokeBorder(
          Ink.onKey.opacity(0.4), style: StrokeStyle(lineWidth: 2.4, dash: [6, 6])
        )
        .padding(4)
        if works {
          Eyes(.work)
        } else {
          Sign(asleep ? .power : .plus, 25, fixed: true).foregroundStyle(Ink.onKey)
            .contentTransition(.opacity)
        }
      }
      .frame(width: 62, height: 62)
      .contentShape(.circle)
    }
    .buttonStyle(.plain)
    .glassEffect(.regular.tint(Ink.key).interactive(), in: .circle)
    .accessibilityLabel(asleep ? "Power up" : "New session")
  }
}
