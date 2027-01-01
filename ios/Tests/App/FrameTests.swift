import Core
import Foundation
import Standards
import SwiftUI
import Testing
import Wire

@testable import App

@MainActor @Suite struct FrameTests {
  @Test func everySignIsDrawnWithinItsPlace() {
    for glyph in Glyph.allCases {
      let box = SVG.path(glyph.rawValue).boundingRect
      #expect(box.width + box.height > 3, "\(glyph)")
      #expect(CGRect(x: 0, y: 0, width: 20, height: 20).contains(box), "\(glyph) \(box)")
    }
  }

  @Test func anAddressLeadsToItsPageAndBack() {
    for path in [
      "/", "/devbox", "/sessions", "/sessions/list", "/sessions/list/changes",
      "/sessions/list/screens", "/sessions/list/screens/one", "/artifacts", "/artifacts/passkey",
      "/history", "/settings", "/settings/tokens",
    ] {
      #expect(Place(path: path).path == path)
    }
    #expect(Place(path: "/scheduled") == .sessions)
    #expect(Place(path: "/what/is/this") == .missing("/what/is/this"))
  }

  @Test func aPageGoesOverTheOneBeforeAndBack() {
    let desk = Some.desk()
    desk.go(.devbox)
    #expect(desk.leaves.map(\.place) == [.home, .devbox])
    desk.back()
    #expect(desk.leaves.map(\.place) == [.home])
  }

  @Test func whatIsOpenedFromOutsideLeadsBackToWhereItBelongs() {
    let desk = Some.desk()
    desk.open(path: "/sessions/list")
    #expect(desk.leaves.map(\.place) == [.sessions, .session("list")])
    desk.back()
    #expect(desk.top.place == .sessions)
  }

  @Test func aLinkWaitsBehindTheLock() async {
    let desk = Some.desk()
    _ = await desk.lock.choose("123456")
    desk.lock.close()
    desk.open(path: "/sessions/list")
    #expect(desk.top.place == .home)
    desk.lock.opened()
    desk.unlocked()
    #expect(desk.top.place == .session("list"))
  }

  @Test func aSheetWhoseRequestIsOnItsWayCannotBeCalledOff() {
    let desk = Some.desk()
    var off = 0
    desk.opens(off: { off += 1 }, { EmptyView() })
    desk.isAsking = true
    desk.closes()
    #expect(desk.sheet != nil)
    #expect(off == 0)
    desk.isAsking = false
    desk.closes()
    desk.closes()
    #expect(desk.sheet == nil)
    #expect(off == 1)
  }

  @Test func everyStepIsThere() {
    let ids = Standards.steps.map(\.id)
    #expect(Set(ids).count == ids.count)
    #expect(Demo.missing(ids).isEmpty)
  }
}

@MainActor enum Some {
  static func desk() -> Desk {
    let choices = Choices(in: nil)
    let dev = DevRex(
      transport: World(), vault: Nowhere(),
      folder: URL.temporaryDirectory.appending(path: UUID().uuidString))
    return Desk(
      dev, lock: Lock(in: Nowhere(), rounds: 10), choices: choices, ringer: Ringer(choices))
  }
}
nonisolated struct Nowhere: Vault {
  func data(for key: String) -> Data? { nil }
  func set(_ data: Data?, for key: String) -> Bool { true }
}

/// The example of RFC 8291, section 5.
@Suite struct SealedTests {
  private let key = Data(url64: "q1dXpw3UpT5VOmu_cf_v6ih07Aems3njxI-JWgLcM94")!
  private let auth = Data(url64: "BTBZMqHH6r4Tts7J_aSIgg")!
  private let sealed = Data(
    url64:
      "DGv6ra1nlYgDCS1FRnbzlwAAEABBBP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A_yl95bQpu6cVPTpK4Mqgkf1CXztLVBSt2Ks3oZwbuwXPXLWyouBWLVWGNWQexSgSxsj_Qulcy4a-fN"
  )!

  @Test func whatIsSealedForThisPhoneOpens() throws {
    let text = try Sealed.open(sealed, key: key, auth: auth)
    #expect(String(decoding: text, as: UTF8.self) == "When I grow up, I want to be a watermelon")
  }
  @Test func whatIsNotOpensNothing() {
    var other = sealed
    other[other.count - 1] ^= 1
    #expect(throws: (any Error).self) { try Sealed.open(other, key: key, auth: auth) }
  }
}

@MainActor @Suite struct LockTests {
  private final class Pocket: Vault, @unchecked Sendable {
    var all: [String: Data] = [:]
    func data(for key: String) -> Data? { all[key] }
    func set(_ data: Data?, for key: String) -> Bool {
      all[key] = data
      return true
    }
  }
  @Test func theRightOneOpensAndTheFifthWrongOneRests() async {
    let pocket = Pocket()
    let lock = Lock(in: pocket, rounds: 10)
    #expect(await lock.choose("123456"))
    lock.close()
    for _ in 0..<4 { #expect(await lock.enter("000000") == .wrong) }
    #expect(await lock.enter("000000") == .rests)
    #expect(await lock.enter("123456") == .rests)
    // it is kept through another start of the app
    #expect(Lock(in: pocket, rounds: 10).rests != nil)
  }
  @Test func withoutTheKeychainItStaysShut() async throws {
    let marks = try #require(UserDefaults(suiteName: "lock-test"))
    marks.removePersistentDomain(forName: "lock-test")
    let pocket = Pocket()
    _ = await Lock(in: pocket, rounds: 10, marks: marks).choose("123456")
    let all = pocket.all
    pocket.all = [:]
    let lock = Lock(in: pocket, rounds: 10, marks: marks)
    #expect(lock.isLocked)
    #expect(await lock.enter("123456") == .wrong)
    pocket.all = all
    #expect(await lock.enter("123456") == .right)
  }
  @Test func thePasscodeItselfIsNowhere() async {
    let pocket = Pocket()
    _ = await Lock(in: pocket, rounds: 10).choose("824651")
    #expect(!pocket.all.values.contains { String(decoding: $0, as: UTF8.self).contains("824651") })
  }
}
