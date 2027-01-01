import AVFoundation
import CoreHaptics
import UIKit

/// What is heard: steel, servo and steam. Everything is made here from noise and tones.
nonisolated enum Sound: String, CaseIterable, Sendable {
  case footfall, knock, latch, notch, servo, clang, steam, spark, refuse, charge, call, sent
  case winddown, gone
}

/// What is felt.
nonisolated enum Haptic: String, CaseIterable, Sendable {
  case tick, tap, thud, rise, success, warning, error
}

/// `Feel.play(.tap, .latch)`. Sounds follow the silent switch and go beside music.
enum Feel {
  /// The two switches of Settings.
  static var sounds: Bool {
    get { UserDefaults.standard.object(forKey: "feel.sounds") as? Bool ?? true }
    set { UserDefaults.standard.set(newValue, forKey: "feel.sounds") }
  }
  static var haptics: Bool {
    get { UserDefaults.standard.object(forKey: "feel.haptics") as? Bool ?? true }
    set { UserDefaults.standard.set(newValue, forKey: "feel.haptics") }
  }

  static func play(_ haptic: Haptic?, _ sound: Sound? = nil) {
    if let haptic, haptics { Hand.shared.play(haptic) }
    if let sound, sounds { Shop.shared.play(sound) }
  }
  static func play(_ sound: Sound) { play(nil, sound) }

  /// Makes the sounds ready, away from the main thread. Once, while the opening runs.
  static func ready() { Shop.shared.make() }
}

// MARK: - heard

nonisolated private enum Shape: Sendable { case sine, triangle, square, saw }
nonisolated private enum Filter: Sendable { case low, band, high }

/// One tone, or one breath of noise, of a sound. Times in seconds; it rises and falls by the same factor each moment.
nonisolated private struct Piece: Sendable {
  var at: Double
  var tone: Shape?
  var filter = Filter.band
  var width = 1.0
  var from: Double
  var to: Double
  var rise: Double
  var fall: Double
  var loud: Double
}

nonisolated private func osc(
  _ at: Double, _ shape: Shape, _ from: Double, _ to: Double, _ rise: Double, _ fall: Double,
  _ loud: Double
) -> Piece {
  Piece(at: at, tone: shape, from: from, to: to, rise: rise, fall: fall, loud: loud)
}
nonisolated private func air(
  _ at: Double, _ filter: Filter, _ hertz: Double, _ width: Double, _ rise: Double, _ fall: Double,
  _ loud: Double, _ to: Double? = nil
) -> Piece {
  Piece(
    at: at, filter: filter, width: width, from: hertz, to: to ?? hertz, rise: rise, fall: fall,
    loud: loud)
}
/// A piece of steel that is struck: four tones that are in no harmony.
nonisolated private func steel(
  _ at: Double, _ hertz: Double, _ loud: Double, _ fall: Double = 0.5
) -> [Piece] {
  [1, 2.76, 5.4, 8.93].enumerated().map { i, times in
    let n = Double(i)
    return osc(
      at, .sine, hertz * times, hertz * times * 0.995, 0.002, fall / (1 + n * 0.7),
      loud / (1 + n * 1.3))
  }
}

nonisolated extension Sound {
  private var pieces: [Piece] {
    switch self {
    case .footfall:
      return [
        osc(0, .sine, 118, 34, 0.004, 0.34, 0.9), air(0, .low, 520, 0.7, 0.003, 0.16, 0.5, 90),
      ] + steel(0.02, 172, 0.05, 0.3)
    case .knock:
      return [
        osc(0, .triangle, 420, 190, 0.002, 0.06, 0.4), air(0, .band, 2300, 3, 0.001, 0.03, 0.3),
      ]
    case .latch:
      return [
        air(0, .band, 3400, 5, 0.001, 0.022, 0.35), osc(0, .square, 1200, 700, 0.001, 0.016, 0.05),
      ]
    case .notch: return [air(0, .band, 5200, 8, 0.001, 0.012, 0.28)]
    case .servo:
      return [
        osc(0, .saw, 190, 460, 0.03, 0.2, 0.05), osc(0, .square, 380, 920, 0.03, 0.2, 0.018),
      ]
    case .clang: return steel(0, 392, 0.2, 0.75) + [osc(0, .sine, 90, 48, 0.003, 0.2, 0.5)]
    case .steam: return [air(0, .high, 2600, 0.6, 0.05, 0.5, 0.13, 6200)]
    case .spark:
      return [0, 0.9, 1.3, 0.7, 1.1, 1.5, 0.8].enumerated().map { i, late in
        air(Double(i) * 0.035 * late, .high, 4200, 1, 0.001, 0.02, 0.3)
      }
    case .refuse:
      return [
        osc(0, .square, 150, 118, 0.004, 0.11, 0.14),
        osc(0.15, .square, 132, 96, 0.004, 0.16, 0.14),
      ]
    case .charge:
      return [0, 3, 7, 10, 12, 15].enumerated().flatMap { i, step -> [Piece] in
        let at = Double(i) * 0.075
        let hertz = 392 * pow(2, Double(step) / 12)
        return [
          osc(at, .triangle, hertz, hertz, 0.004, 0.16, 0.16),
          air(at, .band, 3600, 6, 0.001, 0.015, 0.2),
        ]
      }
    case .call: return steel(0, 587, 0.13, 0.35) + steel(0.14, 880, 0.12, 0.5)
    case .sent:
      return [
        osc(0, .triangle, 330, 990, 0.004, 0.13, 0.2),
        air(0, .band, 1800, 2, 0.02, 0.14, 0.12, 5200),
      ]
    case .winddown:
      return [
        osc(0, .saw, 420, 60, 0.02, 0.8, 0.07), osc(0.6, .sine, 90, 34, 0.005, 0.35, 0.7),
      ]
    case .gone: return [osc(0, .triangle, 420, 160, 0.004, 0.18, 0.18)]
    }
  }

  /// The whole sound, one channel, at half loudness through a soft limit.
  func samples(rate: Double) -> [Float] {
    let pieces = self.pieces
    let length = (pieces.map { $0.at + $0.rise + $0.fall }.max() ?? 0) + 0.02
    var all = [Double](repeating: 0, count: Int(length * rate))
    var seed: UInt64 = 0x9E37_79B9_7F4A_7C15
    for piece in pieces {
      let n = Int((piece.rise + piece.fall) * rate)
      let start = Int(piece.at * rate)
      let rises = max(1, Int(piece.rise * rate))
      var phase = 0.0
      var x1 = 0.0
      var x2 = 0.0
      var y1 = 0.0
      var y2 = 0.0
      for i in 0..<n where start + i < all.count {
        let hertz = piece.from * pow(piece.to / piece.from, Double(i) / Double(n))
        let wave: Double
        if let tone = piece.tone {
          phase += hertz / rate
          let p = phase - phase.rounded(.down)
          switch tone {
          case .sine: wave = sin(2 * .pi * p)
          case .triangle:
            wave = 1 - 4 * abs((p + 0.25).truncatingRemainder(dividingBy: 1) - 0.5)
          case .square: wave = p < 0.5 ? 1 : -1
          case .saw: wave = 2 * p - 1
          }
        } else {
          seed ^= seed << 13
          seed ^= seed >> 7
          seed ^= seed << 17
          let x = Double(seed >> 11) / Double(UInt64(1) << 52) - 1
          let w = 2 * .pi * hertz / rate
          let alpha = sin(w) / (2 * piece.width)
          let c = cos(w)
          let b0: Double
          let b1: Double
          let b2: Double
          switch piece.filter {
          case .low: (b0, b1, b2) = ((1 - c) / 2, 1 - c, (1 - c) / 2)
          case .band: (b0, b1, b2) = (alpha, 0, -alpha)
          case .high: (b0, b1, b2) = ((1 + c) / 2, -(1 + c), (1 + c) / 2)
          }
          let sum = b0 * x + b1 * x1 + b2 * x2 + 2 * c * y1 - (1 - alpha) * y2
          wave = sum / (1 + alpha)
          (x2, x1, y2, y1) = (x1, x, y1, wave)
        }
        // from nearly nothing to `loud`, and down to nearly nothing
        let part = i < rises ? Double(i) / Double(rises) : 1 - Double(i - rises) / Double(n - rises)
        all[start + i] += wave * 0.0001 * pow(piece.loud / 0.0001, part)
      }
    }
    return all.map { Float(tanh($0 * 0.5)) }
  }
}

private final class Shop {
  static let shared = Shop()
  private let engine = AVAudioEngine()
  private var voices: [AVAudioPlayerNode] = []
  private var buffers: [Sound: AVAudioPCMBuffer] = [:]
  private var next = 0, asked = false
  private var last = (sound: Sound?.none, at: 0.0)
  private let format = AVAudioFormat(standardFormatWithSampleRate: 44_100, channels: 1)

  func make() {
    guard !asked else { return }
    asked = true
    Task {
      let made = await Task.detached(priority: .utility) {
        Sound.allCases.map { ($0, $0.samples(rate: 44_100)) }
      }.value
      for (sound, samples) in made { buffers[sound] = buffer(samples) }
      start()
    }
  }

  private func buffer(_ samples: [Float]) -> AVAudioPCMBuffer? {
    guard let format,
      let b = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: AVAudioFrameCount(samples.count)),
      let to = b.floatChannelData
    else { return nil }
    b.frameLength = AVAudioFrameCount(samples.count)
    for (i, v) in samples.enumerated() { to[0][i] = v }
    return b
  }

  private func start() {
    if voices.isEmpty {
      for _ in 0..<5 {
        let voice = AVAudioPlayerNode()
        engine.attach(voice)
        do { try engine.connectNode(voice, to: engine.mainMixerNode, format: format) } catch {
          continue
        }
        voices.append(voice)
      }
    }
    guard !engine.isRunning else { return }
    try? AVAudioSession.sharedInstance().setCategory(.ambient, options: .mixWithOthers)
    try? engine.start()
  }

  func play(_ sound: Sound) {
    let now = CACurrentMediaTime()
    // the same twice within 40 ms would only be louder
    guard last.sound != sound || now - last.at > 0.04 else { return }
    last = (sound, now)
    make()
    guard UIApplication.shared.applicationState == .active, let buffer = buffers[sound] else {
      return
    }
    // a call or another app may have stopped it
    start()
    guard engine.isRunning, !voices.isEmpty else { return }
    let voice = voices[next % voices.count]
    next += 1
    voice.stop()
    voice.scheduleBuffer(buffer)
    try? voice.playAudio()
  }
}

// MARK: - felt

nonisolated extension Haptic {
  /// When (ms), how hard (0 to 1), how long (ms; 0 is a tap).
  fileprivate var beats: [(Double, Double, Double)] {
    switch self {
    case .tick: [(0, 0.3, 0)]
    case .tap: [(0, 0.7, 0)]
    case .thud: [(0, 1, 0), (24, 0.45, 90)]
    case .rise: (0..<10).map { (Double($0) * 60, 0.2 + Double($0) * 0.078, 62) }
    case .success: [(0, 0.5, 0), (110, 0.9, 0)]
    case .warning: [(0, 0.8, 0), (150, 0.5, 0)]
    case .error: [(0, 0.8, 0), (80, 0.8, 0), (160, 0.6, 0)]
    }
  }
  fileprivate var sharp: Double {
    switch self {
    case .tick: 0.7
    case .thud: 0.25
    case .rise: 0.3
    default: 0.5
    }
  }
}

private final class Hand {
  static let shared = Hand()
  private var engine: CHHapticEngine?
  private let can = CHHapticEngine.capabilitiesForHardware().supportsHaptics

  func play(_ haptic: Haptic) {
    guard can else { return }
    do {
      if engine == nil {
        let made = try CHHapticEngine()
        made.playsHapticsOnly = true
        made.isAutoShutdownEnabled = true
        engine = made
      }
      try engine?.start()
      let events = haptic.beats.map { at, hard, long in
        let how = [
          CHHapticEventParameter(parameterID: .hapticIntensity, value: Float(hard)),
          CHHapticEventParameter(parameterID: .hapticSharpness, value: Float(haptic.sharp)),
        ]
        return long == 0
          ? CHHapticEvent(eventType: .hapticTransient, parameters: how, relativeTime: at / 1000)
          : CHHapticEvent(
            eventType: .hapticContinuous, parameters: how, relativeTime: at / 1000,
            duration: long / 1000)
      }
      let player = try engine?.makePlayer(with: CHHapticPattern(events: events, parameters: []))
      try player?.start(atTime: CHHapticTimeImmediate)
    } catch {
      // the engine was taken away: the next one makes another
      engine = nil
    }
  }
}
