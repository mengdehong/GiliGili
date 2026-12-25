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
        expectSelected("rail-search", in: app)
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
        expectSelected("settings-autoplay", in: app)
        press(.up, in: app)
        expectSelected("settings-muted", in: app)
        press(.up, in: app)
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
        expectSelected("settings-autoplay", in: app)
        press(.down, in: app)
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
        for _ in 0..<5 { press(.down, in: app) }
        expectSelected("settings-navigation", in: app)
        press(.select, in: app)
        expectPresent("navigation-settings", in: app)
        press(.down, in: app)
        press(.select, in: app)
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
        expectPresent("navigation-settings", in: app)
        press(.menu, in: app)
        expectAbsent("navigation-settings", in: app)
        expectSelected("settings-navigation", in: app)
    }

    @MainActor
    func testHistoryMenuRestoresHome() {
        let app = launchApp()
        defer { app.terminate() }

        press(.left, in: app)
        expectSelected("rail-home", in: app)
        press(.down, in: app)
        expectSelected("rail-search", in: app)
        press(.down, in: app)
        expectSelected("rail-history", in: app)
        press(.select, in: app)
        expectPresent("history-heading", in: app)
        press(.menu, in: app)
        expectAbsent("history-heading", in: app)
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
        press(.up, in: app)
        expectPresent("player-exit-fullscreen", in: app)
        press(.menu, in: app)
        expectAbsent("player-exit-fullscreen", in: app)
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
    private func openSettings(in app: XCUIApplication) {
        press(.left, in: app)
        expectSelected("rail-home", in: app)
        press(.down, in: app)
        expectSelected("rail-search", in: app)
        press(.down, in: app)
        expectSelected("rail-history", in: app)
        press(.down, in: app)
        expectSelected("rail-live", in: app)
        press(.down, in: app)
        expectSelected("rail-social", in: app)
        press(.down, in: app)
        expectSelected("rail-settings", in: app)
        press(.select, in: app)
        expectPresent("settings", in: app)
        expectSelected("settings-muted", in: app)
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
