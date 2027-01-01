import Core
import SwiftUI

/// What is asked over a page: a sheet of glass that is pulled down to say no. The page behind it steps back.
struct Sheets: View {
  @Environment(Desk.self) private var desk
  @Environment(\.screen) private var screen
  @Environment(\.accessibilityReduceMotion) private var calm
  @Environment(\.accessibilityReduceTransparency) private var solid
  @State private var pulled = 0.0
  @State private var high = 0.0

  var body: some View {
    ZStack(alignment: .bottom) {
      if let sheet = desk.sheet {
        Color(uiColor: .of(0x02040D)).opacity(0.5 * (1 - max(0, pulled) / 800))
          .ignoresSafeArea()
          .onTapGesture { desk.closes() }
          .accessibilityHidden(true)
          .transition(.opacity)
        VStack(spacing: 0) {
          if let peek = sheet.peek {
            Rex(peek, cam: .perch, floor: false).frame(width: 170, height: 150)
              .padding(.bottom, -14).allowsHitTesting(false)
          }
          inside(sheet)
        }
        .padding(8)
        .padding(.bottom, max(0, desk.keyboard - 4))
        .offset(y: pulled > 0 ? pulled : pulled * 0.12)
        .ignoresSafeArea(.container)
        .id(sheet.id)
        .transition(calm ? .opacity : .move(edge: .bottom).combined(with: .offset(y: 60)))
        .zIndex(1)
      }
    }
    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottom)
    .onChange(of: desk.sheet?.id) { pulled = 0 }
  }

  private func inside(_ sheet: Desk.Sheet) -> some View {
    let most = screen.height - screen.top - 24 - max(0, desk.keyboard)
    return VStack(spacing: 0) {
      Capsule().fill(Ink.quiet.opacity(0.5)).frame(width: 38, height: 5)
        .padding(.top, 12).padding(.bottom, 14)
        .frame(maxWidth: .infinity).contentShape(.rect)
      ScrollView {
        VStack(alignment: .leading, spacing: 0) { sheet.content }
          .frame(maxWidth: .infinity, alignment: .leading)
          .padding(.horizontal, 20).padding(.bottom, 26)
          .onGeometryChange(for: Double.self) {
            $0.size.height
          } action: {
            high = $0
          }
      }
      .scrollIndicators(.hidden)
      .scrollBounceBehavior(.basedOnSize)
      .scrollDismissesKeyboard(.interactively)
      .frame(height: high == 0 ? nil : min(high, most - 31))
    }
    .foregroundStyle(Ink.text)
    .clipShape(.rect(cornerRadius: 46, style: .continuous))
    .contentShape(.rect)
    .background(
      Ink.card.opacity(solid ? 1 : 0.78), in: .rect(cornerRadius: 46, style: .continuous)
    )
    .glassEffect(.regular, in: .rect(cornerRadius: 46, style: .continuous))
    .gesture(pull)
    .accessibilityElement(children: .contain)
    .accessibilityAddTraits(.isModal)
    .accessibilityAction(.escape) { desk.closes() }
  }

  private var pull: some Gesture {
    DragGesture(minimumDistance: 8, coordinateSpace: .global)
      .onChanged { pulled = $0.translation.height }
      .onEnded {
        if $0.translation.height > 110 || $0.velocity.height > 700 {
          Feel.play(.tick)
          desk.closes()
        } else {
          withAnimation(Move.sheet) { pulled = 0 }
        }
      }
  }
}

/// The title of a sheet, and a line under it.
struct Titled: View {
  let title: String
  var line: String?
  var middle = false
  init(_ title: String, _ line: String? = nil, middle: Bool = false) {
    (self.title, self.line, self.middle) = (title, line, middle)
  }
  var body: some View {
    VStack(alignment: middle ? .center : .leading, spacing: 6) {
      Text(title).face(22, .bold, .title, most: 1.35).accessibilityAddTraits(.isHeader)
      if let line { Text(Told.line(line)).face(15).foregroundStyle(Ink.quiet) }
    }
    .multilineTextAlignment(middle ? .center : .leading)
    .frame(maxWidth: .infinity, alignment: middle ? .center : .leading)
    .fixedSize(horizontal: false, vertical: true)
    .padding(.bottom, line == nil ? 10 : 16)
  }
}

/// The question before something that is final. It stays until there is an answer, and its key waits for it.
struct Sure: View {
  let title: String
  let line: String
  let verb: String
  /// Nothing is lost by it: in mint and not in coral.
  let mild: Bool
  let of: Deed?
  let yes: () async -> Void
  @Environment(Desk.self) private var desk
  @State private var works = false
  var body: some View {
    Titled(title, line)
    Two {
      Key(verb, mild ? .main : .red, .wide, of: of, waits: works && of == nil) {
        guard !works else { return }
        works = true
        Task {
          await yes()
          works = false
        }
      }
      Key("Stay", .plain, .wide) { desk.closes() }
    }
  }
}

/// Two keys beside each other; one under the other where the letters are large.
struct Two<Content: View>: View {
  @ViewBuilder let content: Content
  @Environment(\.dynamicTypeSize) private var type
  var body: some View {
    let way =
      type.isAccessibilitySize
      ? AnyLayout(VStackLayout(spacing: 9)) : AnyLayout(HStackLayout(spacing: 9))
    way { content }
  }
}

/// One of a few, in a sheet that goes once it is chosen.
struct Picking<Value: Hashable>: View {
  let title: String
  var line: String?
  let all: [(value: Value, words: String, about: String?)]
  @State var value: Value
  let choose: (Value) -> Void
  @Environment(Desk.self) private var desk
  init(
    _ title: String, _ line: String? = nil, _ all: [(Value, String, String?)], _ value: Value,
    choose: @escaping (Value) -> Void
  ) {
    (self.title, self.line) = (title, line)
    self.all = all.map { ($0.0, $0.1, $0.2) }
    _value = State(initialValue: value)
    self.choose = choose
  }
  var body: some View {
    Titled(title, line)
    Rows(inset: 14) {
      ForEach(all, id: \.value) { one in
        Option(one.words, one.about, on: one.value == value) {
          value = one.value
          choose(one.value)
          let asked = desk.sheet?.id
          Task {
            try? await Task.sleep(for: .milliseconds(180))
            desk.finishes(asked)
          }
        }
      }
    }
  }
}
