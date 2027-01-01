/// What he does. Each is a function of its own time; a change from one to another never cuts.
nonisolated enum RexState: String, CaseIterable, Sendable {
  case stand, off, boot, ready, watch, work, alert, confirm, no, fault, down, keys, scan, walk, land
  /// The opening.
  case film
  // With a thing of his own, for the pages that are empty, wait or have failed.
  case bays, nut, lamps, pads, prompt, clock, drawer, search, press, belt, plug, signal, moon, key
  case ticket, devices, camera, sweep, done, handshake, lost, way
}

/// Where he is looked at from.
nonisolated enum RexCam: String, CaseIterable, Sendable {
  case hero, stage, leap, front, side, back, bust, perch, sill, look, ring, walk, desk, hall, glass
  case island, hurt, corner
  /// The right one for each of his scenes.
  case scene
}
