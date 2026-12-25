import XCTest

final class RemoteTests: XCTestCase {
    override func setUpWithError() throws {
        continueAfterFailure = false
    }

    @MainActor
    func testRemoteGridAndSidebarFocus() {
        let app = launchApp()
        defer { app.terminate() }

        press(.right, in: app)
        expectSelected("video-card-1", in: app)
        press(.left, in: app)
        expectSelected("video-card-0", in: app)
        press(.left, in: app)
        expectSelected("rail-home", in: app)
        press(.down, in: app)
        expectSelected("rail-social", in: app)
        press(.up, in: app)
        expectSelected("rail-home", in: app)
        press(.right, in: app)
        expectSelected("video-card-0", in: app)
    }

    @MainActor
    func testSettingsNavigationAndMenuRestoresSidebarFocus() {
        let app = launchApp()
        defer { app.terminate() }
        openSettings(in: app)

        press(.down, in: app)
        expectSelected("settings-muted", in: app)
        press(.up, in: app)
        expectSelected("settings-autoplay", in: app)
        press(.up, in: app)
        expectSelected("settings-cat-0", in: app)
        press(.up, in: app)
        expectSelected("settings-viewing", in: app)
        press(.left, in: app)
        expectSelected("settings-cat-1", in: app)
        press(.left, in: app)
        if element("settings-account", in: app).exists {
            expectSelected("settings-account", in: app)
            press(.left, in: app)
        }
        expectSelected("settings-back", in: app)
        press(.menu, in: app)
        expectAbsent("settings", in: app)
        expectSelected("rail-settings", in: app)
        press(.right, in: app)
        expectSelected("video-card-0", in: app)
    }

    @MainActor
    func testSettingsPickerMenuClosesOneLayerAtATime() {
        let app = launchApp()
        defer { app.terminate() }
        openSettings(in: app)

        press(.down, in: app)
        expectSelected("settings-muted", in: app)
        press(.down, in: app)
        expectSelected("settings-quality", in: app)
        press(.down, in: app)
        expectSelected("settings-rate", in: app)
        press(.select, in: app)
        expectPresent("settings-picker", in: app)
        press(.menu, in: app)
        expectAbsent("settings-picker", in: app)
        expectPresent("settings", in: app)
        expectSelected("settings-rate", in: app)
        press(.menu, in: app)
        expectAbsent("settings", in: app)
        expectSelected("rail-settings", in: app)
    }

    @MainActor
    func testMovingHomeTabsKeepsRemoteFocusAndRestoresTheOrder() {
        let app = launchApp()
        defer { app.terminate() }
        openSettings(in: app)
        press(.left, in: app)
        expectSelected("settings-viewing", in: app)
        press(.left, in: app)
        expectSelected("settings-cat-1", in: app)
        press(.down, in: app)
        expectSelected("settings-navigation", in: app)
        press(.select, in: app)
        expectPresent("settings-parent", in: app)
        press(.down, in: app)
        expectSelected("settings-home-tabs", in: app)
        press(.select, in: app)
        expectPresent("navigation-order", in: app)
        expectSelected("nav-tab-0", in: app)
        press(.down, in: app)
        expectSelected("nav-tab-1", in: app)
        press(.left, in: app)
        press(.down, in: app)
        expectSelected("nav-tab-0", in: app)
        press(.left, in: app)
        press(.down, in: app)
        expectSelected("nav-tab-1", in: app)
        press(.menu, in: app)
        expectAbsent("navigation-order", in: app)
        expectSelected("settings-home-tabs", in: app)
        press(.menu, in: app)
        expectAbsent("settings-parent", in: app)
        expectSelected("settings-navigation", in: app)
    }

    @MainActor
    func testHistoryMenuRestoresHome() {
        let app = launchApp()
        defer { app.terminate() }

        focusSettings(in: app)
        press(.down, in: app)
        expectSelected("rail-account", in: app)
        press(.select, in: app)
        expectPresent("media-library", in: app)
        expectSelected("mine-media", in: app)
        press(.down, in: app)
        if element("mine-account", in: app).exists {
            expectSelected("mine-account", in: app)
            press(.down, in: app)
        }
        expectSelected("mine-history", in: app)
        press(.select, in: app)
        expectPresent("history-heading", in: app)
        press(.menu, in: app)
        expectAbsent("history-heading", in: app)
        expectPresent("media-library", in: app)
        expectSelected("mine-history", in: app)
        press(.menu, in: app)
        expectAbsent("media-library", in: app)
        expectSelected("video-card-0", in: app, timeout: 45)
    }

    @MainActor
    func testHeldSelectOpensActionsWithoutStartingPlayback() {
        let app = launchApp()
        defer { app.terminate() }

        XCUIRemote.shared.press(.select, forDuration: 0.85)
        expectPresent("card-actions", in: app)
        expectAbsent("player", in: app)
        press(.menu, in: app)
        expectAbsent("card-actions", in: app)
        expectSelected("video-card-0", in: app)
    }

    @MainActor
    func testDetailFullscreenAndMenuRestoresOriginalCard() {
        let app = launchApp()
        defer { app.terminate() }

        press(.select, in: app)
        expectPresent("detail", in: app, timeout: 45)
        expectPresent("player", in: app, timeout: 45)
        let player = element("player", in: app)
        expectFrame(app.frame, of: player)
        press(.menu, in: app)
        let screen = app.frame
        let embedded = NSPredicate { _, _ in
            guard player.exists else { return false }
            let bounds = player.frame
            return !bounds.isEmpty && screen.contains(bounds) &&
                bounds.width < screen.width && bounds.height < screen.height
        }
        let wait = XCTNSPredicateExpectation(predicate: embedded, object: nil)
        XCTAssertTrue(XCTWaiter.wait(for: [wait], timeout: 8) == .completed,
                      "Menu did not restore the inline player")
        let inline = player.frame
        press(.select, in: app)
        expectFrame(app.frame, of: player)
        press(.menu, in: app)
        expectFrame(inline, of: player)
        expectPresent("detail", in: app)
        expectPresent("player", in: app)
        press(.menu, in: app)
        expectAbsent("detail", in: app)
        expectAbsent("player", in: app)
        expectSelected("video-card-0", in: app)
    }

    @MainActor
    private func launchApp() -> XCUIApplication {
        let app = XCUIApplication(bundleIdentifier: "io.github.giligili.tv")
        app.launch()
        XCTAssertTrue(app.wait(for: .runningForeground, timeout: 15), "GiliGili did not enter the foreground")
        expectSelected("video-card-0", in: app, timeout: 45)
        return app
    }

    @MainActor
    private func focusSettings(in app: XCUIApplication) {
        press(.left, in: app)
        expectSelected("rail-home", in: app)
        for entry in ["rail-social", "rail-live", "rail-anime", "rail-film", "rail-notifications", "rail-settings"] {
            press(.down, in: app)
            expectSelected(entry, in: app)
        }
    }

    @MainActor
    private func openSettings(in app: XCUIApplication) {
        focusSettings(in: app)
        press(.select, in: app)
        expectPresent("settings", in: app)
        expectSelected("settings-autoplay", in: app)
    }

    @MainActor
    private func press(_ button: XCUIRemote.Button, in app: XCUIApplication) {
        XCTAssertTrue(app.state == .runningForeground, "GiliGili left the foreground before a remote press")
        XCUIRemote.shared.press(button)
    }

    @MainActor
    private func element(_ identifier: String, in app: XCUIApplication) -> XCUIElement {
        app.descendants(matching: .any).matching(identifier: identifier).firstMatch
    }

    @MainActor
    private func expectFrame(_ frame: CGRect, of target: XCUIElement,
                             file: StaticString = #filePath, line: UInt = #line) {
        let precision = CGFloat(Float(max(frame.width, frame.height)).ulp)
        let condition = NSPredicate { _, _ in
            guard target.exists else { return false }
            let actual = target.frame
            return abs(actual.minX - frame.minX) <= precision &&
                abs(actual.minY - frame.minY) <= precision &&
                abs(actual.maxX - frame.maxX) <= precision &&
                abs(actual.maxY - frame.maxY) <= precision
        }
        let wait = XCTNSPredicateExpectation(predicate: condition, object: nil)
        XCTAssertTrue(XCTWaiter.wait(for: [wait], timeout: 8) == .completed,
                      "Expected player frame \(frame), got \(target.frame)", file: file, line: line)
    }

    @MainActor
    private func expectSelected(_ identifier: String, in app: XCUIApplication, timeout: TimeInterval = 8,
                                file: StaticString = #filePath, line: UInt = #line) {
        let target = element(identifier, in: app)
        let condition = NSPredicate { _, _ in target.exists && target.isSelected }
        let wait = XCTNSPredicateExpectation(predicate: condition, object: nil)
        XCTAssertTrue(XCTWaiter.wait(for: [wait], timeout: timeout) == .completed,
                      "Remote focus did not select \(identifier)", file: file, line: line)
    }

    @MainActor
    private func expectPresent(_ identifier: String, in app: XCUIApplication, timeout: TimeInterval = 8,
                               file: StaticString = #filePath, line: UInt = #line) {
        XCTAssertTrue(element(identifier, in: app).waitForExistence(timeout: timeout),
                      "Expected interface element \(identifier)", file: file, line: line)
    }

    @MainActor
    private func expectAbsent(_ identifier: String, in app: XCUIApplication,
                              file: StaticString = #filePath, line: UInt = #line) {
        let target = element(identifier, in: app)
        let condition = NSPredicate { _, _ in !target.exists }
        let wait = XCTNSPredicateExpectation(predicate: condition, object: nil)
        XCTAssertTrue(XCTWaiter.wait(for: [wait], timeout: 8) == .completed,
                      "Back did not dismiss \(identifier)", file: file, line: line)
    }
}
