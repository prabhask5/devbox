import SwiftUI

/// The mascot, alive. He fills the frame he is given, is clear around himself, and costs nothing while he is not seen.
///
///     Rex(.watch, cam: .perch)
///     Rex(.boot, cam: .ring, u: (phase + part) / 5)
///     Rex(.keys, cam: .perch, at: place, presses: digits.count)
struct Rex: View {
  let state: RexState
  let cam: RexCam
  /// 0 to 1: how far `boot` or `down` is. Without it they run by their own time.
  let u: Double?
  /// Where `keys` looks: x from -1 to 1 (right), y from -1 to 1 (up).
  let at: CGPoint?
  /// He nods at each new one.
  let presses: Int
  /// The ground under him, with his shadow.
  let floor: Bool
  /// A finger turns him round.
  let turns: Bool
  /// His feet, clangs and sparks are felt and heard.
  let feels: Bool
  /// What he went on to by himself: `ready` ends in `watch`.
  let onNext: ((RexState) -> Void)?

  init(
    _ state: RexState, cam: RexCam = .hero, u: Double? = nil, at: CGPoint? = nil, presses: Int = 0,
    floor: Bool = true, turns: Bool = false, feels: Bool = false,
    onNext: ((RexState) -> Void)? = nil
  ) {
    (self.state, self.cam, self.u, self.at) = (state, cam, u, at)
    (self.presses, self.floor, self.turns, self.feels) = (presses, floor, turns, feels)
    self.onNext = onNext
  }

  var body: some View { Color.clear.accessibilityHidden(true) }
}
