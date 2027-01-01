import XCTest

/// A finger goes through DevRex on its invented devbox.
final class FingerTests: XCTestCase {
  override func setUp() { continueAfterFailure = false }

  @MainActor private func opens(_ step: String) -> XCUIApplication {
    let app = XCUIApplication()
    app.launchArguments = ["-demo", step]
    app.launch()
    return app
  }
  @MainActor private func find(_ app: XCUIApplication, _ words: String) -> XCUIElement {
    app.descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS %@", words))
      .firstMatch
  }
  @MainActor private func sees(_ app: XCUIApplication, _ words: String, _ seconds: Double = 12) {
    XCTAssertTrue(find(app, words).waitForExistence(timeout: seconds), "\(words) is not there")
  }
  @MainActor private func types(_ app: XCUIApplication, _ code: String) {
    for digit in code { app.buttons["key \(digit)"].firstMatch.tap() }
  }

  @MainActor func testThePlacesAndTheWayBack() {
    let app = opens("home")
    sees(app, "3 things need you")
    app.buttons["Sessions"].firstMatch.tap()
    sees(app, "moi init tests")
    app.buttons["Artifacts"].firstMatch.tap()
    sees(app, "Passkey sign-in plan")
    app.buttons["History"].firstMatch.tap()
    sees(app, "Boot screen")
    app.buttons["Settings"].firstMatch.tap()
    find(app, "Connection").tap()
    sees(app, "One address and one token")
    app.buttons["Back"].firstMatch.tap()
    sees(app, "Who may open DevRex")
  }

  /// VoiceOver reads the page on top, and nothing of the one under it.
  @MainActor func testAPageThatIsCoveredIsNotRead() {
    let app = opens("home")
    sees(app, "3 things need you")
    find(app, "Session list").tap()
    XCTAssertTrue(app.buttons["Details"].waitForExistence(timeout: 15))
    Thread.sleep(forTimeInterval: 1)
    XCTAssertFalse(find(app, "3 things need you").exists)
  }

  @MainActor func testAQuestionIsAnsweredWhereItStands() {
    let app = opens("home")
    sees(app, "A real btrfs pool in the test, or the fake one?")
    app.buttons["Fake pool"].firstMatch.tap()
    sees(app, "2 things need you", 20)
  }

  @MainActor func testSomethingIsSaidToAnAgent() {
    let app = opens("chat")
    let box =
      app.textViews["Message"].firstMatch.exists
      ? app.textViews["Message"].firstMatch : app.textFields["Message"].firstMatch
    XCTAssertTrue(box.waitForExistence(timeout: 12))
    box.tap()
    box.typeText("And measure it on a phone")
    app.buttons["Send"].firstMatch.tap()
    sees(app, "And measure it on a phone")
  }

  @MainActor func testATerminalTakesWhatIsTyped() {
    let app = opens("terminal")
    XCTAssertTrue(app.buttons["Escape"].waitForExistence(timeout: 15))
    app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.4)).tap()
    app.typeText("ls\n")
    app.buttons["Control, for the next key"].tap()
    XCTAssertTrue(app.buttons["Control, for the next key"].isSelected)
  }

  @MainActor func testTheLockOpensWithItsPasscodeAlone() {
    let app = opens("lock-keys")
    XCTAssertFalse(find(app, "3 things need you").isHittable)
    types(app, "111111")
    sees(app, "Not that one.")
    types(app, "123456")
    sees(app, "3 things need you")
  }

  @MainActor func testAForgottenPasscodeStartsOverAndOpensNothing() {
    let app = opens("lock-keys")
    XCTAssertFalse(app.buttons["Forgotten?"].exists)
    types(app, "111111")
    XCTAssertTrue(app.buttons["Forgotten?"].waitForExistence(timeout: 12))
    app.buttons["Forgotten?"].tap()
    app.buttons["Stay"].firstMatch.tap()
    XCTAssertFalse(find(app, "3 things need you").isHittable)
    app.buttons["Forgotten?"].tap()
    app.buttons["Start over"].firstMatch.tap()
    sees(app, "Connect DevRex")
    XCTAssertFalse(find(app, "3 things need you").exists)
  }

  @MainActor func testAWebPasscodeThatIsWrongStays() {
    let app = opens("web-passcode")
    sees(app, "Sign out MacBook Pro?")
    types(app, "111111")
    sees(app, "Not that one.")
    types(app, "246810")
    XCTAssertTrue(app.staticTexts["Sign out MacBook Pro?"].waitForNonExistence(timeout: 12))
  }

  @MainActor func testASheetIsPulledDown() {
    let app = opens("to-sleep")
    sees(app, "Put devbox to sleep?")
    let title = app.staticTexts["Put devbox to sleep?"].firstMatch
    let from = title.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5))
    from.press(
      forDuration: 0.05, thenDragTo: from.withOffset(CGVector(dx: 0, dy: 320)), withVelocity: .fast,
      thenHoldForDuration: 0)
    XCTAssertTrue(title.waitForNonExistence(timeout: 6))
  }

  @MainActor func testASessionBegins() {
    let app = opens("new-terminal")
    sees(app, "A shell on devbox")
    app.buttons["Start"].firstMatch.tap()
    XCTAssertTrue(app.buttons["Details"].waitForExistence(timeout: 15))
  }

  /// Every step is opened once, and stands.
  @MainActor func testEveryStepStands() {
    for step in [
      "devbox", "scheduled", "chat-choices", "chat-dead", "changes", "screen", "artifact",
      "settings-agents", "settings-tokens", "power-waking", "power-failed", "connect",
    ] {
      let app = opens(step)
      XCTAssertEqual(app.state, .runningForeground, step)
      Thread.sleep(forTimeInterval: 1.5)
      XCTAssertEqual(app.state, .runningForeground, step)
    }
  }
}
