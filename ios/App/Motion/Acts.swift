import Foundation

// What he does, each as a function of its own time. The numbers are the board's.

nonisolated enum Acts {
  /// When a hand comes down on the keys, left and right in turn.
  private static let blows: [Float] = [
    0.2, 0.55, 0.8, 1.2, 1.55, 1.8, 2.3, 2.55, 2.8, 3.2, 3.5, 3.75,
  ]

  /// What comes from outside, and not from the time.
  struct Given {
    /// How far a wake or a sleep is, 0 to 1.
    var u: Float?
    /// Where the finger was.
    var x: Float?
    var y: Float?
    /// 1 when a key is pressed, 0 a moment later.
    var tap: Float = 0
    /// How long he has been there at all.
    var age: Float = 0
  }

  static func pose(_ state: RexState, _ t: Float, _ c: Given) -> Pose {
    var p = Pose()
    switch state {
    case .stand: stand(&p, t, c)
    case .off: off(&p, t, c)
    case .boot: boot(&p, t, c)
    case .ready: ready(&p, t, c)
    case .watch: watch(&p, t, c)
    case .work: work(&p, t, c)
    case .alert: alert(&p, t, c)
    case .confirm: confirm(&p, t, c)
    case .no: no(&p, t, c)
    case .fault: fault(&p, t, c)
    case .down: down(&p, t, c)
    case .keys: keys(&p, t, c)
    case .scan: scan(&p, t, c)
    case .walk: walk(&p, t, c)
    case .land: land(&p, t, c)
    case .bays: bays(&p, t, c)
    case .nut: nut(&p, t, c)
    case .lamps: lamps(&p, t, c)
    case .pads: pads(&p, t, c)
    case .prompt: prompt(&p, t, c)
    case .clock: clock(&p, t, c)
    case .drawer: drawer(&p, t, c)
    case .search: search(&p, t, c)
    case .press: press(&p, t, c)
    case .belt: belt(&p, t, c)
    case .plug: plug(&p, t, c)
    case .signal: signal(&p, t, c)
    case .moon: moon(&p, t, c)
    case .key: key(&p, t, c)
    case .ticket: ticket(&p, t, c)
    case .devices: devices(&p, t, c)
    case .camera: camera(&p, t, c)
    case .sweep: sweep(&p, t, c)
    case .done: done(&p, t, c)
    case .handshake: handshake(&p, t, c)
    case .lost: lost(&p, t, c)
    case .way: way(&p, t, c)
    case .film: film(&p, t, c)
    }
    return near(p, state)
  }

  static func stand(_ p: inout Pose, _ t: Float, _ _: Given) {
    p.hp = 0.14
    p.lx = 0
    p.ly = 0
  }

  static func off(_ p: inout Pose, _ t: Float, _ _: Given) {
    // asleep: his chin on his chest, his tail round him, his eyes two closed lines. He breathes.
    dead(&p)
    let breath: Float = 0.5 - 0.5 * cos(t / 3 * tau)
    p.hy += 0.03 * breath
    p.cp -= 0.03 * breath
    p.yaw = 0.24
    p.core = 0.12 + 0.2 * breath
  }

  static func boot(_ p: inout Pose, _ t: Float, _ c: Given) {
    // `u` is the real wake: 0 to 1 over its five phases
    let u: Float = clamp(c.u ?? t / 5) * 5
    let a = c.age
    func part(_ i: Float) -> Float { smooth((u - i) / 0.55) }
    func jolt(_ i: Float) -> Float { bump(u, i, i + 0.35) }
    func fin(_ i: Float) -> Float { clamp((u - 0.35 - i * 0.4) / 0.24) }
    let rise: Float = 0.28 * part(1.05) + 0.36 * part(2.05) + 0.36 * part(3.1)
    p = mixed(asleep, p, rise)
    p.o = ten { i in lerp(0.12, 1, Way.back(fin(i))) }
    p.l = ten { i in fin(i) * (0.62 + 0.38 * sin(a * 5 - i * 0.8)) }
    p.core = 0.1 + u * 0.19 + 0.14 * sin(a * (3 + u * 1.6))
    p.iris = 0.05 + 0.13 * u
    p.hy -= 0.05 * (jolt(1) + jolt(2) + jolt(3))
    p.cp += -0.12 * jolt(1) + 0.015 * sin(a * 2)
    p.hr = 0.05 * jolt(2) - 0.05 * jolt(3)
    p.ty = lerp(0.5, 0, part(1.2)) + 0.12 * sin(a * 1.7) * part(1)
    p.tc = 0.25 * jolt(1.2)
    p.agL = Keys(u, 3, 0.75).to(3.3, -0.2).to(3.55, 1).to(3.9, 0.3).now
    p.agR = Keys(u, 3.2, 0.75).to(3.5, -0.2).to(3.75, 1).to(4.1, 0.3).now
    p.p += Keys(u, 3.9, 0.1).to(4.05, 0.2).to(4.4, -0.05, .slow).to(4.8, 0).now
    p.np += Keys(u, 3.9, 0.16).to(4.4, 0, .slow).now
    let e: Float = u < 4.15 ? 0 : [0, 1, 0, 0.3, 1, 0.6, 1][Int(min(6, floor((u - 4.15) / 0.05)))]
    // (until they light up they are closed, as in his sleep)
    p.eL = u < 4.15 ? asleep.eL : e
    p.eR = u < 4.24 ? asleep.eR : e
    p.ec = Keys(u, 4.1, 1).to(4.4, 0).now
    p.eh = Keys(u, 4.4, 0.022).to(4.75, 0.115, .slow).now
    p.lx = u > 4.4 ? 0.9 * sin((u - 4.4) * 10) * (1 - part(4.55)) : 0
  }

  static func ready(_ p: inout Pose, _ t: Float, _ _: Given) {
    p.hy =
      Keys(t, 0, -0.06).to(0.24, -0.2).to(0.5, 0, .slow).to(0.66, -0.3, .fall).to(1, -0.1, .slow)
      .to(2.5, -0.06).now
    p.hx = Keys(t, 0, 0).to(0.24, 0.15).to(0.55, 0.16).to(0.7, -0.05, .fall).to(1.3, 0).now
    p.hr = Keys(t, 0, 0).to(0.4, -0.09).to(0.7, 0.05, .fall).to(1.1, 0).now
    p.fyR = Keys(t, 0.18, 0).to(0.46, 0.44, .slow).to(0.52, 0.45).to(0.66, 0, .fall).now
    p.fzR = Keys(t, 0.18, -0.14).to(0.5, 0.26).to(0.66, 0.34, .fall).now
    p.fpR = Keys(t, 0.18, 0).to(0.4, 0.3).to(0.55, -0.3).to(0.66, 0, .fall).now
    p.fxR = -0.52
    p.cp =
      Keys(t, 0, 0.1).to(0.5, 0.02).to(0.68, 0.36, .fall).to(1.1, 0, .slow).to(2.1, 0.1).now
    p.p = Keys(t, 0, -0.22).to(0.68, 0, .fall).to(1.12, -0.24, .slow).to(2.1, -0.22).now
    p.np = Keys(t, 0.6, 0.12).to(0.72, 0.3).to(1.1, 0.08, .slow).to(2.1, 0.12).now
    p.axL = Keys(t, 0.6, 0.6).to(1.1, 0.86, .slow).to(2.1, 0.6).now
    p.axR = Keys(t, 0.6, 0.6).to(1.1, 0.86, .slow).to(2.1, 0.6).now
    p.ayL = Keys(t, 0.6, -0.13).to(1.1, -0.3, .slow).to(2.1, -0.13).now
    p.ayR = Keys(t, 0.6, -0.13).to(1.1, -0.3, .slow).to(2.1, -0.13).now
    p.azL = Keys(t, 0.6, 0.5).to(1.1, 0.22, .slow).to(2.1, 0.5).now
    p.azR = Keys(t, 0.6, 0.5).to(1.1, 0.22, .slow).to(2.1, 0.5).now
    p.agL = Keys(t, 0.7, 0.3).to(1, 1).to(1.9, 1).to(2.3, 0.3).now
    p.agR = Keys(t, 0.7, 0.3).to(1, 1).to(1.9, 1).to(2.3, 0.3).now
    p.es = Keys(t, 0.7, 0.07).to(0.95, 0.14).to(2, 0.14).to(2.4, 0.07).now
    p.core = Keys(t, 0.6, 0.85).to(0.8, 2, .slow).to(2, 0.9).now
    p.l = ten { i in
      Keys(t, 0.68 + i * 0.045, 0.75).to(0.76 + i * 0.045, 1.7, .slow).to(1.7 + i * 0.03, 0.75).now
    }
    p.tc = Keys(t, 0.6, 0).to(1, 0.5).to(2, 0).now
  }

  static func watch(_ p: inout Pose, _ t: Float, _ _: Given) {
    let eye: Float = Keys(t, 0, 0).to(1.2, 0).to(1.3, 0.9).to(2, 0.35).to(3.9, 0.35).to(4, -0.95)
      .to(4.8, -0.3).to(7.4, -0.3).to(7.5, 0.6).to(8.2, 0).to(12, 0).now
    let hd: Float = Keys(t, 0, 0).to(1.38, 0).to(2, 0.42).to(4.08, 0.42).to(4.9, -0.5).to(7.6, -0.5)
      .to(8.4, 0).to(12, 0).now
    let sh: Float = Keys(t, 1.5, 0).to(2.4, 0.12).to(4.2, 0.12).to(5.2, -0.16).to(7.7, -0.16).to(
      8.7, 0
    ).now
    let w: Float = Keys(t, 0, 0).to(2.4, 0).to(3.1, 0.15).to(5.4, 0.15).to(6.3, -0.15).to(
      9.6, -0.15
    ).to(10.8, 0).to(12, 0).now
    let re: Float = bump(t, 6.5, 6.95)
    let rf: Float = bump(t, 3.2, 3.6)
    p.lx = eye
    p.yaw = hd
    p.nyaw = hd * 0.35
    p.cyaw = sh
    p.r = -hd * 0.12
    p.hx = w
    p.hr = -w * 0.4
    p.cr = w * 0.25
    p.hy = -0.06 - abs(w) * 0.16
    p.fyL = re * 0.13 + bump(t, 11, 11.45) * 0.1
    p.fpL = re * (-0.25)
    p.fzL = Keys(t, 6.5, 0.2).to(6.95, 0.3).to(11, 0.3).to(11.45, 0.2).now
    p.fyR = rf * 0.11 + bump(t, 9.9, 10.35) * 0.1
    p.fpR = rf * (-0.2)
    p.fzR = Keys(t, 3.2, -0.14).to(3.6, -0.22).to(9.9, -0.22).to(10.35, -0.14).now
    p.p = -0.22 - 0.05 * bump(t, 4.3, 7) + 0.07 * bump(t, 8.4, 11)
    p.eh = t > 2.9 && t < 3.02 || t > 9.1 && t < 9.22 || t > 9.36 && t < 9.46 ? 0.012 : 0.115
    p.agL = 0.3 + 0.35 * bump(t, 5.2, 6)
    p.agR = 0.3 + 0.35 * bump(t, 2.2, 2.9)
    p.ayL = -0.13 + 0.02 * sin(t * 1.05)
    p.ayR = -0.13 + 0.02 * sin(t * 1.05 + 1.4)
    p.ty = 0.3 * sin(t / 12 * tau * 2 + 0.6)
    p.tc = 0.08 * sin(t / 12 * tau * 3)
    p.core = 0.82 + 0.12 * sin(t / 12 * tau * 4)
    p.l = ten { i in 0.62 + 0.4 * max(0, 1 - abs(mod(t * 4.2, 25) - 4 - i) * 0.3) }
    p.jaw = 0.03 + 0.05 * bump(t, 5.3, 5.6)
  }

  static func work(_ p: inout Pose, _ t: Float, _ _: Given) {
    func hit(_ hand: Int) -> Float {
      var sum: Float = 0
      for (i, at) in blows.enumerated() where i % 2 == hand { sum += bump(t, at - 0.15, at + 0.12) }
      return sum
    }
    let l: Float = hit(0)
    let r: Float = hit(1)
    let sw: Float = sin(t / 4 * tau)
    p.hp = 0.24
    p.cp = 0.2
    p.np = 0.1
    p.p = -0.1 + 0.03 * (l + r)
    p.hy = -0.14 - 0.012 * (l + r)
    p.hx = 0.06 * sw
    p.hr = -0.03 * sw
    p.cyaw = 0.05 * sw + 0.05 * (l - r)
    p.cr = 0.05 * (r - l)
    p.yaw = 0.28 * sin(t / 4 * tau * 2)
    p.lx = 0.55 * sin(t / 4 * tau * 2 + 0.5)
    p.ly = -0.3
    p.eh = 0.09
    p.es = 0.05
    p.axL = 0.34 + 0.1 * sw
    p.axR = 0.34 - 0.1 * sw
    p.ayL = -0.1 + 0.16 * l
    p.ayR = -0.1 + 0.16 * r
    p.azL = 0.82
    p.azR = 0.82
    p.agL = 0.5
    p.agR = 0.5
    p.ahL = -0.2 - 0.4 * l
    p.ahR = -0.2 - 0.4 * r
    p.beam = 0.34
    p.bw = 0.55
    p.bl = 1.6
    p.l = ten { i in wave(t, 5.5, i) }
    p.core = 0.9 + 0.3 * bump(mod(t, 2), 1.2, 1.9)
    p.iris = 0.8
    p.turn = t * 1.6
    p.ty = 0.25 * sin(t / 4 * tau + 1)
  }

  static func alert(_ p: inout Pose, _ t: Float, _ _: Given) {
    let go: Float = Keys(t, 0, 0).to(0.16, -0.12).to(0.55, 1, .slow).to(4.3, 1).to(5, 0).now
    let knock: Float =
      bump(t, 0.85, 1.05) + bump(t, 1.12, 1.32) + bump(t, 2.9, 3.1) + bump(t, 3.17, 3.37)
    let rd: Float = Keys(t, 0.35, 0).to(0.7, 1).to(3.6, 1).to(4.4, 0).now
    p.tint = amber
    p.hz = 0.24 * go
    p.hy = Keys(t, 0, -0.06).to(0.18, -0.2).to(0.5, -0.04, .slow).to(4.4, -0.04).to(5, -0.06).now
    p.hp = lerp(0.14, 0.26, go)
    p.cp = lerp(0.1, 0.22, go)
    p.np = lerp(0.12, 0.02, go)
    p.p = lerp(-0.22, -0.4, go) + 0.03 * knock
    p.r = Keys(t, 1.5, 0).to(1.9, 0.17).to(2.7, 0.17).to(3, 0).now
    p.fzL = Keys(t, 0.1, 0.2).to(0.44, 0.62).to(4.3, 0.62).to(4.8, 0.2).now
    p.fyL = bump(t, 0.1, 0.46) * 0.26 + bump(t, 4.3, 4.8) * 0.12
    p.fpL = -0.3 * bump(t, 0.12, 0.46)
    p.awR = rd
    p.wxR = -1.02
    p.wyR = 1.7
    p.wzR = 0.95 + 0.2 * knock
    p.agR = 0.96
    p.ahR = -0.3
    p.azL = 0.4
    p.ayL = -0.22
    p.cyaw = 0.2 * rd
    p.eh =
      Keys(t, 0.05, 0.115).to(0.16, 0.17, .slow).to(4.5, 0.17).to(5, 0.115).now
      * (t > 2.3 && t < 2.42 ? 0.1 : 1)
    p.ew = 0.5
    p.es = 0
    p.lx = 0
    p.ly = 0.1
    p.l = ten { i in 0.5 + 0.9 * max(0, sin(t * 4.5 - i * 0.55)) }
    p.core = 1.1
    p.ty = 0.4 * sin(t * 2.5)
    p.tc = 0.2
  }

  static func confirm(_ p: inout Pose, _ t: Float, _ _: Given) {
    let a: Float = Keys(t, 0, 0).to(0.2, -0.35).to(0.42, 1, .fall).to(1.05, 1).to(1.7, 0).now
    p.awR = max(0, a)
    p.wxR = -0.06
    p.wyR = 0.78
    p.wzR = 0.52
    p.axR = lerp(0.6, 0.04, max(0, a)) + min(0, a) * (-0.7)
    p.ayR = lerp(-0.13, 0.12, max(0, a))
    p.azR = lerp(0.5, 0.74, max(0, a))
    p.agR = Keys(t, 0, 0.3).to(0.2, 1).to(1.2, 1).to(1.7, 0.3).now
    p.cyaw = Keys(t, 0, 0).to(0.2, -0.16).to(0.44, 0.16, .fall).to(1.1, 0.1).to(1.7, 0).now
    p.cp = Keys(t, 0, 0.1).to(0.42, 0.06).to(0.5, 0.18, .fall).to(0.9, 0.08).now
    p.p = Keys(t, 0.35, -0.22).to(0.58, 0.06).to(0.95, -0.28, .slow).to(1.5, -0.22).now
    p.np = Keys(t, 0.35, 0.12).to(0.6, 0.26).to(1, 0.1).now
    p.eh = Keys(t, 0.35, 0.115).to(0.5, 0.035).to(0.72, 0.035).to(0.9, 0.115).now
    p.core = Keys(t, 0.42, 0.85).to(0.46, 2.4, .now).to(1.3, 0.9, .slow).now
    p.l = ten { i in
      Keys(t, 0.44 + abs(i - 5) * 0.05, 0.75).to(0.48 + abs(i - 5) * 0.05, 1.8, .now).to(
        1.2 + i * 0.02, 0.75
      ).now
    }
    p.hy = Keys(t, 0.4, -0.06).to(0.5, -0.11).to(0.9, -0.06).now
  }

  static func no(_ p: inout Pose, _ t: Float, _ _: Given) {
    let a: Float = Keys(t, 0, 0).to(0.12, -0.2).to(0.34, 1, .fall).to(1.15, 1).to(1.6, 0).now
    let q: Float = Keys(t, 0.3, 0).to(0.42, 0.42).to(0.6, -0.42).to(0.78, 0.36).to(0.96, -0.2).to(
      1.12, 0
    ).now
    let bad: Float = Keys(t, 0, 0).to(0.1, 1).to(1.2, 1).to(1.55, 0).now
    p.tint = mix(mint, coral, bad)
    p.axL = lerp(0.6, -0.16, a)
    p.axR = lerp(0.6, -0.16, a)
    p.ayL = lerp(-0.13, 0.34, a)
    p.ayR = lerp(-0.13, 0.28, a)
    p.azL = lerp(0.5, 0.74, a)
    p.azR = lerp(0.5, 0.84, a)
    p.agL = 1
    p.agR = 1
    p.yaw = q
    p.nyaw = q * 0.4
    p.cyaw = -q * 0.3
    p.lx = q * 1.1
    p.p = Keys(t, 0, -0.22).to(0.3, 0).to(1.2, 0).to(1.6, -0.22).now
    p.hy = Keys(t, 0, -0.06).to(0.3, -0.13).to(1.2, -0.13).to(1.6, -0.06).now
    p.eh = lerp(0.115, 0.09, bad)
    p.es = 0.07 + 0.13 * bad
    p.core = lerp(0.85, 0.5, bad)
    p.l = all(lerp(0.75, 0.45 + 0.4 * mod(floor(t * 9), 2), bad))
    p.ty = -q * 0.9
  }

  static func fault(_ p: inout Pose, _ t: Float, _ _: Given) {
    let down: Float = Keys(t, 0, 1).to(1.3, 1).to(2.5, 0.34).to(2.9, 0.3).to(3.08, 1.06, .fall).to(
      3.4, 0.96
    ).to(5.2, 1).now
    let s: Float =
      t > 2.86 && t < 3.3 ? 0.03 * sin(t * 90) : 0.006 * sin(t * 60) * bump(t, 1.3, 2.9)
    let f: Float = hash(floor(t * 13))
    let cy: Float = Keys(t, 0, 0).to(3.1, 0).to(3.4, 0.05).to(5.2, 0).now
    p.tint = coral
    p.hy = -0.06 - 0.5 * down
    p.hx = -0.12 * down
    p.hr = 0.2 * down + s
    p.hp = 0.2 + 0.16 * down
    p.bp = 0.1
    p.cp = 0.14 + 0.18 * down + s
    p.cr = -0.12 * down
    p.cyaw = -0.1
    p.np = 0.16 + 0.06 * down
    p.p = -0.34 + 0.06 * (1 - down) + s
    p.r = -0.14 * down
    p.yaw = 0.12
    p.fxR = -0.62
    p.fzR = -0.5 * down - 0.1
    p.fpR = 0.5 * down
    p.fyR = 0.08 * down
    p.fzL = 0.42
    p.awL = 1
    p.wxL = 0.42
    p.wyL = 0.86 + 0.24 * (1 - down)
    p.wzL = 0.72
    p.agL = 0.7
    p.axR = 0.72
    p.ayR = -0.62
    p.azR = 0.24
    p.agR = 0.1
    p.eL = f > 0.22 ? 0.9 : 0.12
    p.eR = mod(t, 2.6) < 0.7 && f > 0.5 ? 0.7 : 0.3
    p.eh = 0.09
    p.es = -0.08
    p.ly = -0.3
    p.core = 0.3 + 0.5 * (f > 0.45 ? 1 : 0.3)
    p.iris = 0.25
    p.l = ten { i in
      (i == 1 || i == 4 || i == 8) ? 0.75 * (hash(floor(t * 11) + i) > 0.4 ? 1 : 0.2) : 0.03
    }
    p.o = ten { i in [1, 0.8, 1, 0.45, 1, 0.9, 0.5, 1, 0.8, 0.4][Int(i)] }
    p.jaw = 0.08 + 0.14 * bump(t, 3.05, 3.6)
    p.ty = 0.5 + cy
    p.tc = -0.2
  }

  static func down(_ p: inout Pose, _ t: Float, _ c: Given) {
    let u: Float = clamp(c.u ?? t / 4.2)
    func part(_ a: Float, _ b: Float) -> Float { smooth((u - a) / (b - a)) }
    let low: Float =
      0.3 * part(0.18, 0.34) + 0.32 * part(0.4, 0.55) + 0.38 * square(part(0.62, 0.74))
    p = mixed(p, asleep, low)
    p.l = ten { i in 0.75 * (1 - part(0.08 + (9 - i) * 0.062, 0.12 + (9 - i) * 0.062)) }
    p.o = ten { i in lerp(1, 0.12, part(0.1 + (9 - i) * 0.062, 0.17 + (9 - i) * 0.062)) }
    // he is only drowsy until the end: his lids sink, come up once more, and his head stays up. Asleep he is in `off`
    p.eh =
      Keys(u, 0.02, 0.115).to(0.2, 0.05).to(0.5, 0.05).to(0.58, 0.085).to(0.72, 0.045).to(1, 0.03)
      .now
    (p.eL, p.eR, p.ec) = (lerp(1, 0.75, low), lerp(1, 0.75, low), 0)
    p.es = lerp(0.07, 0, part(0.02, 0.2))
    p.core = lerp(0.9, 0.35, part(0.4, 0.9))
    p.iris = lerp(0.62, 0.2, part(0.55, 0.8))
    p.p = lerp(-0.22, -0.52, low) + 0.16 * bump(u, 0.7, 0.92)
    p.np = lerp(0.12, 0.1, low)
    p.jaw = 0.05 + 0.1 * bump(u, 0.73, 0.86)
  }

  static func keys(_ p: inout Pose, _ t: Float, _ c: Given) {
    let x: Float = c.x ?? 0.6 * sin(t * 0.785)
    let y: Float = c.y ?? (-0.4)
    let tap = c.tap
    p.hp = 0.18
    p.cp = 0.2 - 0.05 * y
    p.np = 0.16
    p.p = -0.42 - y * 0.2 + 0.06 * tap
    p.yaw = x * 0.36
    p.nyaw = x * 0.16
    p.cyaw = x * 0.12
    p.r = -x * 0.08
    p.lx = x * 1.1
    p.ly = y * 1.2
    p.hx = x * 0.05
    p.eh = (t > 4 && t < 4.11 ? 0.012 : 0.115) * (1 + 0.25 * tap)
    p.core = 0.85 + 0.7 * tap
    p.ty = -x * 0.5
    p.axL = 0.52
    p.axR = 0.52
    p.azL = 0.6
    p.azR = 0.6
  }

  static func scan(_ p: inout Pose, _ t: Float, _ c: Given) {
    let s: Float = sin(t / 2.4 * tau)
    let c: Float = cos(t / 2.4 * tau)
    p.hy = -0.12
    p.hp = 0.24
    p.cp = 0.24
    p.np = 0.16
    p.p = -0.5 + 0.06 * s
    p.yaw = 0.07 + 0.03 * c
    p.nyaw = 0.04
    p.cyaw = 0.02
    p.lx = 0.12
    p.ly = -0.1 + 0.5 * s
    p.eh = 0.1
    p.es = 0.05
    p.beam = 0.6
    p.bw = 0.62
    p.bl = 2.4
    p.core = 0.9 + 0.2 * c
    p.agL = 0.4
    p.agR = 0.4
    p.ty = 0.24 * s
    p.l = ten { i in 0.45 + 0.7 * max(0, 1 - abs(4.5 + 4.5 * s - i) * 0.5) }
  }

  static func walk(_ p: inout Pose, _ t: Float, _ _: Given) {
    gait(&p, t)
    p.l = ten { i in wave(t, 7, i) }
    p.core = 0.9 + 0.35 * bump(mod(t / Gait.step, 1), 0, 0.4)
    p.turn = t * 1.2
  }

  static func land(_ p: inout Pose, _ t: Float, _ _: Given) {
    let y: Float = Keys(t, 0.42, 0).to(0.82, 1.2, .slow).to(1.2, 0, .fall).now
    let g: Float = Keys(t, 0, 0).to(0.34, 1).to(0.48, 0, .slow).now
    let air: Float = clamp(y / 0.7)
    let dn: Float = Keys(t, 1.18, 0).to(1.27, 1, .slow).to(1.75, 0.95).to(2.5, 0).now
    let lift: Float = bump(t, 2.5, 2.75)
    let lf2: Float = bump(t, 2.72, 2.95)
    p.hy = y - 0.06 - 0.36 * g - 0.62 * dn
    p.fyL = max(0, y - 0.06 * air) + 0.22 * bump(t, 0.6, 1.1) + lift * 0.12
    p.fyR = max(0, y - 0.02 * air) + 0.3 * bump(t, 0.58, 1.05) + lf2 * 0.12
    p.fxL = lerp(0.46, 0.6, Keys(t, 0.45, 0).to(1.1, 1).to(2.5, 1).to(2.75, 0).now)
    p.fxR = lerp(-0.46, -0.6, Keys(t, 0.45, 0).to(1.1, 1).to(2.72, 1).to(2.95, 0).now)
    p.fzL = lerp(0.2, 0.42, Keys(t, 0.45, 0).to(1.1, 1).to(2.5, 1).to(2.75, 0).now)
    p.fzR = lerp(-0.14, -0.3, Keys(t, 0.45, 0).to(1.1, 1).to(2.72, 1).to(2.95, 0).now)
    p.fpL = 0.5 * bump(t, 0.44, 1.1)
    p.fpR = 0.55 * bump(t, 0.44, 1.1)
    p.hp = 0.14 + 0.24 * g + 0.34 * dn
    p.cp = 0.1 + 0.2 * g + 0.26 * dn - 0.14 * air
    p.np = 0.12 + 0.05 * dn
    p.p = -0.22 - 0.2 * g - 0.5 * dn
    p.awR = Keys(t, 1.05, 0).to(1.24, 1).to(1.75, 1).to(2.3, 0).now
    p.wxR = -0.3
    p.wyR = 0.16
    p.wzR = 0.72
    p.agR = Keys(t, 0.9, 0.3).to(1.15, 0.95).to(2, 0.95).to(2.5, 0.3).now
    p.axL = lerp(0.6, 1, max(air, dn))
    p.ayL = lerp(-0.13, 0.34, max(air, dn)) - 0.25 * g
    p.azL = lerp(0.5, -0.2, max(g, dn))
    p.axR = lerp(0.6, 0.95, air)
    p.ayR = lerp(-0.13, 0.3, air) - 0.25 * g
    p.azR = lerp(0.5, -0.1, g)
    p.es = 0.07 + 0.08 * dn
    p.tc = Keys(t, 0.3, 0).to(0.7, -0.4).to(1.15, 1).to(1.3, 0.6).to(2, 0).now
    p.core = Keys(t, 0, 0.85).to(0.34, 1.2).to(1.18, 0.9).to(1.23, 2.2, .now).to(2.3, 0.85).now
    p.l = ten { i in
      Keys(t, 0.1 + i * 0.025, 0.75).to(0.16 + i * 0.025, 1.3, .now).to(1.18, 0.8).to(
        1.21 + i * 0.05, 0.8
      ).to(1.27 + i * 0.05, 1.8, .now).to(2.3, 0.75).now
    }
  }

  static func bays(_ p: inout Pose, _ t: Float, _ _: Given) {
    let u: Float = mod(t, 2.4)
    let x: Float = Keys(t, 0, -1.3).to(2.1, -1.3).to(2.5, -0.85).to(4.5, -0.85).to(4.9, -0.6).to(
      6.7, -0.6
    ).to(7.2, -1.3).now
    base(&p)
    p.yaw = x * 0.62
    p.lx = x * 0.7
    p.ly = -0.3
    p.cyaw = x * 0.12
    p.hx = 0.16
    p.hr = -0.07 * bump(u, 0.2, 0.7)
    p.fyR =
      0.34 * Keys(u, 0.1, 0).to(0.45, 1, .slow).to(0.62, 0, .fall).now + 0.12 * bump(u, 1.6, 2.1)
    p.fpR = -0.3 * bump(u, 0.15, 0.62)
    p.fzR = Keys(u, 0.1, -0.05).to(0.45, 0.2).to(0.62, 0.24, .fall).to(1.6, 0.24).to(2.1, -0.05).now
    p.p = -0.12 + 0.05 * bump(u, 0.62, 1)
    p.core = 0.85 + 0.6 * bump(u, 0.6, 1.4)
  }

  static func nut(_ p: inout Pose, _ t: Float, _ _: Given) {
    let z: Float = nutPlace(t)
    base(&p)
    p.hx = 0.17
    p.hr = -0.08
    p.hy = -0.09
    p.fxR = -0.36
    p.fyR = 0.37 / 0.62
    p.fzR = (z - 0.06 - RexBody.back) / 0.72
    p.fpR = 0.1 + (z - 0.75) * 0.5
    p.frR = 0
    p.p = 0
    p.yaw = -0.2
    p.lx = -0.4
    p.ly = -0.9
    p.cyaw = -0.08
    p.axL = 0.9
    p.axR = 0.88
    p.azL = 0.34
    p.azR = 0.3
    p.ayL = 0.02
    p.ty = 0.35 * sin(t * 1.05)
    p.hz = (z - 0.75) * 0.1
  }

  static func lamps(_ p: inout Pose, _ t: Float, _ _: Given) {
    let i: Float = min(4, floor(t / 0.9))
    let u: Float = t - i * 0.9
    let on = t < 4.5
    let to = place(1.6, lamp(Int(i)), 0.24)
    let h: Float =
      on ? Keys(u, 0, 0).to(0.26, 0.75).to(0.42, 1, .fall).to(0.62, 0.4).to(0.9, 0).now : 0
    let before = i > 0 && on ? place(1.6, lamp(Int(i) - 1), 0.24).x : to.x
    let x: Float = lerp(before, to.x, smooth(u / 0.24)) * (on ? 1 : 1 - smooth((t - 4.5) / 0.5))
    base(&p)
    p.hp = 0.24
    p.cp = 0.24
    p.yaw = x * 0.5
    p.lx = x * 0.9
    p.ly = -0.5
    p.cyaw = -0.12 * h - 0.12
    p.hz = 0.1
    reach(
      &p, .left, V3(to.x * h + 0.24 * (1 - h), lerp(1.75, to.y, h), lerp(1, to.z, h)),
      Keys(t, 0.05, 0).to(0.4, 1).to(4.4, 1).to(5, 0).now)
    p.agL = 0.85
    p.p = Keys(t, 4.5, -0.1).to(4.9, -0.32).to(5.8, -0.3).to(6.4, -0.1).now
    p.eh = on ? 0.1 : 0.115
  }

  static func pads(_ p: inout Pose, _ t: Float, _ _: Given) {
    let x: Float = Keys(t, 0, -1).to(0.3, -1).to(2.2, -1).to(2.6, 0).to(4.4, 0).to(4.8, 1).to(
      6.2, 1
    ).to(6.6, -1).now
    base(&p)
    p.lx = x * 1
    p.yaw = x * 0.42
    p.cyaw = x * 0.14
    p.hx = x * 0.09
    p.ly = -0.7
    p.p = -0.06
    p.beam = 0.35
    p.bw = 0.45
    p.bl = 2.2
    p.ty = -x * 0.6
  }

  static func prompt(_ p: inout Pose, _ t: Float, _ _: Given) {
    let ty = t > 0.5 && t < 2.3
    let l: Float = ty ? max(0, sin(t * 16)) : 0
    let r: Float = ty ? max(0, -sin(t * 16)) : t > 3.6 && t < 4.4 ? max(0, sin(t * 26)) : 0
    base(&p)
    p.cp = 0.2
    p.p = Keys(t, 2.6, -0.1).to(2.8, 0.06).to(3.5, 0.02).to(4.6, -0.12).now
    p.yaw = Keys(t, 2.7, 0).to(2.9, 0.16).to(3.1, -0.14).to(3.3, 0).now
    p.ly = -0.2
    p.lx = 0.4 * clamp(typed(t) / 9) - 0.2
    p.eh = t > 2.7 && t < 3.5 ? 0.07 : 0.1
    reach(&p, .left, V3(0.24, 1.66 + 0.12 * (1 - l), 0.95))
    reach(&p, .right, V3(-0.24, 1.66 + 0.12 * (1 - r), 0.95))
    p.agL = 0.4
    p.agR = 0.4
    p.ahL = -0.5
    p.ahR = -0.5
    p.l = ten { i in wave(t, 6, i) }
  }

  static func clock(_ p: inout Pose, _ t: Float, _ _: Given) {
    let s: Float = floor(t)
    base(&p)
    p.p = Keys(t, 0, -0.2).to(3.8, -0.2).to(4.2, -0.04).to(5.6, -0.04).to(6, -0.2).now
    p.r = Keys(t, 1, 0).to(1.4, 0.14).to(3.4, 0.14).to(3.8, -0.1).to(6.8, -0.1).to(7.4, 0).now
    p.ly = 0
    p.fpL = t > 4.6 && t < 7.6 ? -0.3 * bump(mod(t, 1), 0, 0.42) : 0
    p.ty = (mod(s, 2) != 0 ? 1 : -1) * lerp(-0.75, 0.75, smooth(mod(t, 1) / 0.3))
    p.awL = 0
    p.axL = 0.42
    p.axR = 0.3
    p.azL = 0.62
    p.azR = 0.66
    p.ayL = 0.02
    p.ayR = -0.06
    p.agL = 1
    p.agR = 0.8
    p.core = 0.7 + 0.5 * bump(mod(t, 1), 0, 0.35)
    p.l = ten { i in i == s ? 1.3 : 0.45 }
  }

  static func drawer(_ p: inout Pose, _ t: Float, _ _: Given) {
    let s: Float = Keys(t, 1.66, 0).to(1.78, 1, .slow).to(2.7, 1).to(3.4, 0).now
    base(&p)
    p.tint = mix(mint, amber, s)
    p.hp = 0.2
    p.cp = lerp(0.22, -0.1, s)
    p.hz = -0.16 * s
    p.np = lerp(0.2, -0.1, s)
    p.p = lerp(0.02, -0.3, s)
    p.ly = lerp(-0.7, 0.3, s)
    p.eh = lerp(0.1, 0.18, s)
    p.es = 0.07 * (1 - s)
    p.jaw = 0.03 + 0.2 * bump(t, 1.68, 2.3)
    let out = Keys(t, 0.5, 0).to(0.68, 0.4).to(0.8, 0.4).to(1, 1, .slow).to(4.4, 1).to(
      4.62, 0, .fall
    ).now
    reach(&p, .left, place(1.8, (0, 1.54), 0.5 + 0.46 * out))
    p.awL =
      Keys(t, 0.1, 0).to(0.45, 1).to(1.2, 1).to(1.7, 0, .slow).to(3.9, 0).to(4.35, 1).to(4.7, 1).to(
        5.2, 0
      ).now
    p.axR = lerp(0.6, 0.86, s)
    p.ayR = lerp(-0.13, 0.12, s)
    p.agL = lerp(0.8, 0, s)
    p.agR = lerp(0.3, 0, s)
    p.fzR = Keys(t, 1.7, -0.14).to(2, -0.4).to(2.8, -0.4).to(3.2, -0.14).now
    p.fyR = 0.18 * bump(t, 1.68, 2.02) + 0.12 * bump(t, 2.78, 3.22)
  }

  static func search(_ p: inout Pose, _ t: Float, _ _: Given) {
    let on = t < 4.5
    let a: Float = t / 4.5 * tau
    base(&p)
    p.cp = 0.16
    p.lx = on ? 1.1 * sin(a * 1.5) : 0
    p.yaw =
      on ? 0.36 * sin(a * 1.5 - 0.35) : Keys(t, 4.6, 0).to(4.8, 0.2).to(5.05, -0.2).to(5.3, 0).now
    p.ly = on ? -0.55 - 0.55 * sin(a * 0.75) : -0.4
    p.p = -0.12
    p.beam = on ? 1.1 * smooth(t / 0.4) : 0
    p.bw = 0.42
    p.bl = 2.6
    p.eh = on ? 0.085 : 0.115
    let h = Keys(t, 4.75, 0).to(5.2, 1).to(6.2, 1).to(6.8, 0).now
    p.axL = 0.6 + 0.3 * h
    p.axR = p.axL
    p.ayL = -0.13 + 0.24 * h
    p.ayR = p.ayL
    p.atL = 1.2 * h
    p.atR = p.atL
    p.agL = 0.3 - 0.4 * h
    p.agR = p.agL
    p.ty = 0.4 * sin(t * 1.3)
  }

  static func press(_ p: inout Pose, _ t: Float, _ _: Given) {
    let h: Float = Keys(t, 3, 0).to(3.5, 1).to(5.9, 1).to(6.4, 0).now
    let up: Float = smooth((t - 3.6) / 0.6)
    let y: Float = lerp(1.25, 1.7, up)
    let z: Float = lerp(1.45, 1.12, up)
    base(&p)
    p.hp = lerp(0.32, 0.12, up)
    p.cp = lerp(0.3, 0.08, up)
    p.p = lerp(0.05, -0.05, up)
    p.ly = -0.6
    reach(&p, .left, V3(0.27, y, z), h)
    reach(&p, .right, V3(-0.27, y, z), h)
    p.agL = 0.8
    p.agR = 0.8
    p.yaw = 0.12 * sin(t * 2) * up
    p.core = t < 3.4 ? 0.8 + 0.4 * abs(sin(t * 9)) : 1
    p.l = ten { i in clamp((t - 0.6) / 0.28 - i, 0.1, 1) * (t > 6 ? 0.4 : 1) }
  }

  static func belt(_ p: inout Pose, _ t: Float, _ _: Given) {
    let u: Float = mod(t, 2.2)
    let look: Float = smooth((u - 0.6) / 0.3) * (1 - smooth((u - 1.6) / 0.3))
    base(&p)
    p.hp = 0.14 + 0.16 * look
    p.cp = 0.1 + 0.22 * look
    p.np = 0.12 + 0.2 * look
    p.p = lerp(-0.16, -0.14, look)
    p.ly = -0.6 * look
    p.yaw = Keys(u, 0, -0.3).to(0.4, 0.3).to(0.9, 0).to(1.75, 0).to(2.2, -0.3).now
    p.beam = 0.7 * look
    p.bw = 0.5
    p.bl = 1.7
    p.eh = lerp(0.115, 0.07, look)
    reach(&p, .left, V3(0.42, 1.3, 1.42), look * 0.9)
    p.axR = 0.6
  }

  static func plug(_ p: inout Pose, _ t: Float, _ _: Given) {
    let d: Float = Keys(t, 0, 0).to(1.2, 0).to(2, 0.8).to(2.36, 1, .fall).to(2.44, 0.4, .slow).to(
      3.4, 0
    ).to(6.4, 0).now
    let j: Float = t > 2.36 && t < 2.95 ? 0.03 * sin(t * 95) : 0
    let a: Float = Keys(t, 2.36, 0).to(2.42, 1).to(2.95, 1).to(3.35, 0).now
    base(&p)
    p.tint = mix(mint, amber, a)
    p.hp = 0.2
    p.cp = 0.18 + 0.1 * d + j
    p.cyaw = 0.1
    p.p = lerp(-0.05, 0.05, d) - 0.3 * a
    p.r = Keys(t, 3.4, 0).to(3.9, 0.2).to(5.4, 0.2).to(6, 0).now + j
    p.lx = 0.5
    p.ly = -0.8 * (1 - a)
    p.yaw = 0.2
    reach(&p, .left, V3(0.3 + j, lerp(2, 1.64, d) + 0.03 * sin(t * 2), 1.2))
    p.agL = 1
    p.ahL = -0.2
    p.eh = 0.1 + 0.07 * a
    p.l = ten { i in a > 0.5 ? hash(floor(t * 20) + i) > 0.5 ? 1.5 : 0 : 0.5 }
    p.core = 0.8 + 0.6 * a
  }

  static func signal(_ p: inout Pose, _ t: Float, _ _: Given) {
    p.tint = amber
    p.hy = 0
    p.hp = 0.02
    p.bp = -0.02
    p.cp = -0.04
    p.np = -0.04
    p.p = -0.08 - 0.05 * sin(t / 6.4 * tau)
    p.yaw = 0.5 * sin(t / 6.4 * tau)
    p.lx = 0.6 * sin(t / 6.4 * tau + 0.4)
    p.ly = 0.3
    reach(&p, .right, V3(-0.62, 3.25, 0.1), 0)
    p.axR = 0.6
    p.l = ten { i in 0.25 + 1.3 * max(0, 1 - abs(mod(t * 5, 16) - 1 - i) * 0.45) }
    p.o = all(1.12)
    p.tc = 0.2
    p.core = 0.7
  }

  static func moon(_ p: inout Pose, _ t: Float, _ _: Given) {
    dead(&p)
    p.core = 0.1 + 0.16 * bump(mod(t, 4), 0, 2.6)
    p.hy = -0.5 + 0.004 * sin(t / 4 * tau)
    p.yaw = -0.1
  }

  static func key(_ p: inout Pose, _ t: Float, _ _: Given) {
    base(&p)
    p.beam = Keys(t, 0.1, 0).to(0.4, 0.95).to(3.2, 0.95).to(3.5, 0).now
    p.bw = 0.5
    p.bl = 1.9
    p.ly = 0 - 0.25 + 0.3 * sin(t * 2.6) * (t < 3.2 ? 1 : 0)
    p.p = Keys(t, 3.2, -0.08).to(3.5, 0.06).to(3.9, -0.24).to(5.4, -0.12).now
    p.eh = t < 3.2 ? 0.085 : 0.115
    p.core = Keys(t, 3.3, 0.85).to(3.5, 1.7).to(5, 0.85).now
    reach(
      &p, .left, place(1.78, (-0.5, 1.9), 0.16),
      Keys(t, 2.9, 0).to(3.3, 1).to(4.2, 1).to(4.8, 0).now)
    p.agL = 0.7
    p.cyaw = Keys(t, 3, 0).to(3.35, -0.2).to(3.7, -0.05).to(4.6, 0).now
  }

  static func ticket(_ p: inout Pose, _ t: Float, _ _: Given) {
    base(&p)
    p.hp = 0.22
    p.cp = 0.2
    p.p = Keys(t, 2.6, -0.02).to(3.2, 0.08).to(4.8, 0.08).to(5.4, -0.04).now
    p.ly = -0.6
    let q = Keys(t, 0.3, 0).to(0.66, 1, .fall).to(0.95, 0).now
    let w = Keys(t, 0.9, 0).to(2.2, 1).to(2.8, 1).to(3.3, 2).now
    let knob = place(1.66, (0.28, 1.14), 0.36 + 0.2 * (1 - q))
    let slit = place(1.66, (0, 1.42), 0.5)
    reach(&p, .left, mix(mix(knob, slit, smooth(w)), V3(0.3, 1.75, 1), smooth(w - 1)))
    p.awL = Keys(t, 0, 0).to(0.4, 1).to(4.9, 1).to(5.5, 0).now
    p.agL = Keys(t, 0.5, 0.9).to(2.2, 0.2).to(2.75, 0.9).to(4.9, 0.9).to(5.3, 0.2).now
    p.cyaw = -0.12
  }

  static func devices(_ p: inout Pose, _ t: Float, _ _: Given) {
    let x: Float = Keys(t, 0, -0.5).to(0.4, 0.55).to(2.8, 0.55).to(3.2, -0.75).to(5.2, -0.75).to(
      5.8, -0.5
    ).now
    base(&p)
    p.lx = x * 1.2
    p.yaw = x * 0.55
    p.cyaw = x * 0.16
    p.ly = x > 0 ? -0.8 : -0.2
    p.p = x > 0 ? 0 : -0.1
    p.hx = x * 0.12
    p.jaw = 0.03 + 0.05 * max(0, sin(t * 13)) * (t > 0.7 && t < 2.6 || t > 3.4 && t < 5 ? 1 : 0)
    p.l = ten { i in wave(t, 6, i) }
    p.agL = 0.3 + 0.4 * bump(t, 1, 2)
    p.ayL = -0.13 + 0.14 * bump(t, 0.9, 2.3)
    p.ayR = -0.13 + 0.2 * bump(t, 3.5, 4.8)
  }

  static func camera(_ p: inout Pose, _ t: Float, _ _: Given) {
    let a: Float = Keys(t, 0.3, 0).to(0.9, 1, .back).to(3.5, 1).to(4.4, 0).now
    base(&p)
    p.hy = -0.06 - 0.03 * a
    p.hyaw = 0.3 * a
    p.cyaw = 0.1 * a
    p.yaw = -0.42 * a
    p.cp = lerp(0.12, -0.02, a)
    p.p = lerp(-0.18, -0.3, a)
    p.axL = lerp(0.6, 0.5, a)
    p.ayL = lerp(-0.13, -0.42, a)
    p.azL = lerp(0.5, 0.12, a)
    p.agL = a
    p.axR = lerp(0.6, 1, a)
    p.ayR = lerp(-0.13, 0.42, a)
    p.azR = lerp(0.5, 0.42, a)
    p.agR = a
    p.fzL = Keys(t, 0.35, 0.2).to(0.8, 0.45).to(3.6, 0.45).to(4.1, 0.2).now
    p.fyL = 0.16 * bump(t, 0.33, 0.82) + 0.12 * bump(t, 3.58, 4.12)
    p.es = 0.07 + 0.05 * a
    p.ty = 0.7 * a
    p.eh = t > 2.44 && t < 2.62 ? 0.02 : 0.115
    p.core = 0.85 + 0.6 * a
  }

  static func sweep(_ p: inout Pose, _ t: Float, _ _: Given) {
    let s: Float = Keys(t, 0, 0).to(0.7, -0.8).to(1.5, 1, .soft).to(2.4, 1).to(3.6, -1).to(4.6, -1)
      .to(5.4, 0.5).to(6, 0).now
    base(&p)
    p.hyaw = -s * 0.34
    p.byaw = s * 0.1
    p.cyaw = s * 0.2
    p.yaw = -s * 0.75
    p.nyaw = -s * 0.3
    p.lx = -s
    p.ly = -0.7
    p.hx = s * 0.12
    p.ty = -s * 2.1
    p.tc = -0.12
    p.p = 0
    p.axL = 0.8
    p.axR = 0.8
    p.ayL = 0
    p.ayR = 0
    p.hy = -0.12
  }

  static func done(_ p: inout Pose, _ t: Float, _ c: Given) {
    ready(&p, min(t, 2.5), c)
    if t > 1 && t < 3.6 {
      reach(&p, .left, V3(1.3, 2.5, 0.1), Keys(t, 1, 0).to(1.5, 1, .slow).to(3, 1).to(3.6, 0).now)
      p.agL = Keys(t, 1, 1).to(3.1, 1).to(3.6, 0.3).now
    }
  }

  static func handshake(_ p: inout Pose, _ t: Float, _ _: Given) {
    let n: Float = Keys(t, 0.3, 0).to(1.2, 1).to(3.4, 1).to(4.2, 0).now
    let s: Float = 0.09 * sin((t - 1.4) * 9) * (t > 1.4 && t < 2.8 ? 1 : 0)
    base(&p)
    p.hp = 0.2
    p.cp = 0.16
    p.cyaw = -0.24 * n
    p.p = -0.1 + s * 0.5
    p.ly = -0.1
    reach(&p, .left, V3(0.34, 1.62 + s, 1.2), n)
    p.agL = Keys(t, 0.4, 0.1).to(1.2, 0.1).to(1.4, 0.95).to(3.2, 0.95).to(3.5, 0.1).now
    p.ahL = -0.5
    p.core = 0.85 + 0.6 * bump(t, 1.3, 3.2)
    p.yaw = 0.05 * n
  }

  static func lost(_ p: inout Pose, _ t: Float, _ _: Given) {
    base(&p)
    p.beam = Keys(t, 0.1, 0).to(0.5, 0.9).to(3, 0.9).to(3.2, 0).now
    p.bw = 0.5
    p.bl = 2
    p.ly = -0.8 + 0.4 * sin(t * 2.4) * (t < 3 ? 1 : 0)
    p.yaw =
      Keys(t, 3, 0).to(3.3, 0.24).to(3.6, -0.1).to(4, 0).to(4.8, 0).to(5.4, -0.4).to(6.6, 0).now
    p.p = Keys(t, 3, -0.02).to(3.4, 0).to(4, 0.24).to(5, 0.18).to(6, -0.1).now
    p.eh = Keys(t, 3, 0.07).to(3.2, 0.16).to(4.4, 0.115).now
    reach(&p, .left, V3(0.2, 1.6, 1.5), bump(t, 2.5, 3.6))
    p.r = Keys(t, 4.2, 0).to(4.8, 0.16).to(6, 0.16).to(6.6, 0).now
  }

  static func way(_ p: inout Pose, _ t: Float, _ c: Given) {
    walk(&p, t, c)
  }

  static func film(_ p: inout Pose, _ t: Float, _ _: Given) {
    let e: Float = t < 0.1 ? 0 : [0.4, 0, 1, 0.3, 1, 1][Int(min(5, floor((t - 0.1) / 0.035)))]
    func fin(_ i: Float) -> Float {
      Keys(t, 0.34 + i * 0.05, 0).to(0.38 + i * 0.05, 1.9, .now).to(0.85 + i * 0.05, 0.9).to(
        1.17, 0.9
      ).to(1.2, 2, .now).to(1.7, 0.95).now
    }
    p.eL = e
    p.eR = t < 0.16 ? 0 : e
    p.eh = Keys(t, 0.1, 0.02).to(0.3, 0.115, .slow).to(1.5, 0.115).to(1.8, 0.15).now
    p.l = ten(fin)
    p.o = ten { i in Keys(t, 0.32 + i * 0.05, 0.1).to(0.42 + i * 0.05, 1, .back).now }
    p.core = Keys(t, 0.7, 0.05).to(0.9, 0.7).to(1.18, 0.8).to(1.21, 2.4, .now).to(1.7, 1.1).now
    p.iris = Keys(t, 0.7, 0).to(1, 0.7).now
    p.hy = Keys(t, 0.7, -0.24).to(1, 0, .slow).to(1.18, -0.3, .fall).to(1.5, -0.06, .slow).now
    p.fyR = Keys(t, 0.74, 0).to(1, 0.5, .slow).to(1.18, 0, .fall).now
    p.fzR = Keys(t, 0.74, -0.14).to(1.02, 0.3).to(1.18, 0.36, .fall).now
    p.fpR = Keys(t, 0.8, 0).to(1, -0.25).to(1.18, 0, .fall).now
    p.hx = Keys(t, 0.7, 0).to(0.95, 0.15).to(1.2, -0.02, .fall).now
    p.cp = Keys(t, 0, 0.24).to(0.9, 0).to(1.2, 0.34, .fall).to(1.55, 0.12, .slow).now
    p.np = Keys(t, 0, 0.24).to(0.9, 0.08).to(1.2, 0.2, .fall).to(1.6, 0.08, .slow).now
    p.p = Keys(t, 0, -0.42).to(0.9, -0.24).to(1.2, -0.3, .fall).to(1.6, -0.24, .slow).now
    p.yaw = Keys(t, 0, -0.1).to(1.3, 0).to(1.7, 0.04).now
    p.jaw = Keys(t, 1.18, 0.04).to(1.24, 0.16, .slow).to(1.7, 0.05).now
    p.axL = Keys(t, 0.9, 0.6).to(1.3, 0.92, .slow).now
    p.axR = Keys(t, 0.9, 0.6).to(1.3, 0.92, .slow).now
    p.azL = 0.3
    p.azR = 0.3
    p.agL = 0.8
    p.agR = 0.8
    p.tc = Keys(t, 0.9, 0).to(1.2, 0.5).to(1.8, 0).now
  }
}
