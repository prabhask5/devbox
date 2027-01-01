import CoreText
import SwiftUI
import UIKit

/// DevRex's colours. Each is two, by night and by day.
nonisolated enum Ink {
  static let page = two(0x0E1225, 0xECEEF6)
  static let card = two(0x161B34, 0xFAFBFE)
  static let raised = two(0x1D2445, 0xE6E9F4)
  static let high = two(0x2B3460, 0xD5DAEB)
  static let text = two(0xF1F2FB, 0x1B2140)
  static let quiet = two(0xAAB1D0, 0x545C80)
  static let faint = two(0x8F99BD, 0x575F80)
  static let line = two(0x232A4C, 0xDFE3F0)
  static let mint = two(0x8FE8CF, 0x0F7A64)
  /// A main key, and what stands on it.
  static let key = two(0x8FE8CF, 0x1B2140)
  static let onKey = two(0x0B1A17, 0xF4F6FF)
  static let coral = two(0xF2B0A9, 0xB4424F)
  static let gray = two(0x59638E, 0xB9C0D8)
  static let shade = two(0x000000, 0x1B2140, 0, 0.1)
  static let pressed = two(0x7888CE, 0x1B2140, 0.22, 0.08)
  static let field = two(0x0E1225, 0xECEEF6, 0.55, 0.55)
  static let terminal = two(0x090C1A, 0x141A33)
  static let added = two(0x8FE8CF, 0x0F7A64, 0.15, 0.13)
  static let removed = two(0xF2B0A9, 0xC94F5F, 0.15, 0.13)
  /// The same by night and by day: an agent's colour, a light, what is drawn on them.
  static let dark = one(0x14182E)
  static let lilac = one(0xC0B2F4)
  static let peach = one(0xF4C4A3)
  static let amber = one(0xF3D596)
  static let blue = one(0xB1C3F8)
  static let rose = one(0xF2B0A9)
  static let glow = one(0x8FE8CF)
  static let asks = one(0xF7C65E)
  static let fault = one(0xFF9D94)
  static let visor = one(0x070A17)
  static let stage = one(0x0A0E1F)
  static let stageText = one(0xF1F2FB)
  static let stageQuiet = one(0xAAB1D0)
  static let onTerminal = one(0xDBE3F5)

  static func one(_ hex: UInt32, _ alpha: Double = 1) -> Color { Color(uiColor: .of(hex, alpha)) }
  static func two(_ night: UInt32, _ day: UInt32, _ a: Double = 1, _ b: Double = 1) -> Color {
    Color(
      uiColor: UIColor { @Sendable (traits: UITraitCollection) -> UIColor in
        traits.userInterfaceStyle == .dark ? .of(night, a) : .of(day, b)
      })
  }
}

extension UIColor {
  nonisolated static func of(_ hex: UInt32, _ alpha: Double = 1) -> UIColor {
    UIColor(
      red: Double(hex >> 16 & 255) / 255, green: Double(hex >> 8 & 255) / 255,
      blue: Double(hex & 255) / 255, alpha: alpha)
  }
}

/// The three faces: Inter for words, Space Grotesk for titles and numbers, JetBrains Mono for code. They lie beside the
/// code.
nonisolated enum Letters {
  enum Kind: Sendable { case text, title, code }

  static func name(_ kind: Kind, _ weight: Font.Weight) -> String {
    switch kind {
    case .text:
      switch weight {
      case .bold, .heavy, .black: "DevRexInter-Bold"
      case .semibold: "DevRexInter-SemiBold"
      case .medium: "DevRexInter-Medium"
      default: "DevRexInter-Regular"
      }
    case .title: weight == .semibold ? "DevRexSpaceGrotesk-SemiBold" : "DevRexSpaceGrotesk-Bold"
    case .code: weight == .bold ? "DevRexJetBrainsMono-Bold" : "DevRexJetBrainsMono-Medium"
    }
  }

  static func font(_ size: Double, _ weight: Font.Weight = .regular, _ kind: Kind = .text) -> Font {
    guard !isPart else { return .system(size: size, weight: weight, design: design(kind)) }
    register()
    return .custom(name(kind, weight), fixedSize: size)
  }
  /// A widget and an activity are drawn by iOS in a process of its own, which does not know these faces and leaves the
  /// words out: they have Apple's.
  private static let isPart = Bundle.main.bundlePath.hasSuffix(".appex")
  private static func design(_ kind: Kind) -> Font.Design {
    switch kind {
    case .text: .default
    case .title: .rounded
    case .code: .monospaced
    }
  }

  static func register() { _ = registered }
  private static let registered: Void = {
    for name in [
      "DevRexInter-Regular", "DevRexInter-Medium", "DevRexInter-SemiBold", "DevRexInter-Bold",
      "DevRexSpaceGrotesk-SemiBold", "DevRexSpaceGrotesk-Bold", "DevRexJetBrainsMono-Medium",
      "DevRexJetBrainsMono-Bold",
    ] {
      guard let file = Bundle.main.url(forResource: name, withExtension: "ttf") else { continue }
      CTFontManagerRegisterFontsForURL(file as CFURL, .process, nil)
    }
  }()
}

/// Sizes of the board, which grow with the phone's text size.
struct Face: ViewModifier {
  let size: Double
  let weight: Font.Weight
  let kind: Letters.Kind
  let most: Double
  @ScaledMetric(relativeTo: .body) private var unit = 1.0

  func body(content: Content) -> some View {
    content.font(Letters.font(size * min(unit, most), weight, kind))
  }
}

extension View {
  /// `.face(15.5)`, `.face(13.5, .semibold)`, `.face(33, .bold, .title, most: 1.3)`.
  func face(
    _ size: Double, _ weight: Font.Weight = .regular, _ kind: Letters.Kind = .text,
    most: Double = 1.7
  ) -> some View { modifier(Face(size: size, weight: weight, kind: kind, most: most)) }

  /// A matte sheet that holds words. What floats has real glass.
  func card(_ radius: Double = 24) -> some View {
    clipShape(.rect(cornerRadius: radius, style: .continuous))
      .background {
        // (by day a little shade under it, by night none)
        RoundedRectangle(cornerRadius: radius, style: .continuous).fill(Ink.card)
          .shadow(color: Ink.shade, radius: 7, y: 6)
      }
  }
}

/// The board's curves.
nonisolated enum Move {
  static let page = Animation.timingCurve(0.22, 1, 0.3, 1, duration: 0.56)
  static let tab = Animation.timingCurve(0.22, 1, 0.3, 1, duration: 0.46)
  static let lens = Animation.spring(response: 0.42, dampingFraction: 0.72)
  static let bar = Animation.spring(response: 0.42, dampingFraction: 0.78)
  static let sheet = Animation.spring(response: 0.45, dampingFraction: 0.82)
  static let sheetOut = Animation.timingCurve(0.5, 0, 0.8, 0.4, duration: 0.3)
  static let menu = Animation.spring(response: 0.35, dampingFraction: 0.75)
  static let touch = Animation.timingCurve(0.3, 1.5, 0.5, 1, duration: 0.35)
  static let fold = Animation.timingCurve(0.3, 1, 0.4, 1, duration: 0.42)
  static let opens = Animation.timingCurve(0.3, 1.2, 0.4, 1, duration: 0.52)
  static let said = Animation.spring(response: 0.4, dampingFraction: 0.7)
  static let saidOut = Animation.easeIn(duration: 0.26)
  static let island = Animation.timingCurve(0.25, 1.35, 0.4, 1, duration: 0.62)
  static let keypad = Animation.timingCurve(0.3, 1.15, 0.4, 1, duration: 0.62)
  static let eye = Animation.timingCurve(0.6, 0, 0.4, 1, duration: 0.76)
  static let quick = Animation.easeOut(duration: 0.15)
}
