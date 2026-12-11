import AppKit
import ApplicationServices
import ScreenCaptureKit

@MainActor
private func safeDisplayBounds(_ display: CGDirectDisplayID) -> CGRect? {
    guard let screen = NSScreen.screens.first(where: {
        ($0.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber)?.uint32Value == display
    }) else { return nil }
    let bounds = CGDisplayBounds(display)
    let inset = screen.safeAreaInsets
    guard inset.top > 0 || inset.left > 0 || inset.right > 0 || inset.bottom > 0 else { return nil }
    return CGRect(x: bounds.minX + inset.left, y: bounds.minY + inset.top,
                  width: bounds.width - inset.left - inset.right,
                  height: bounds.height - inset.top - inset.bottom)
}

@MainActor
private func screenWindow(_ pid: pid_t, _ display: CGDirectDisplayID, _ app: AXUIElement? = nil) -> CGWindowID? {
    let bounds = CGDisplayBounds(display)
    let windows = cgWindows(pid)
    if let first = windows.first(where: { $0.1 == bounds })?.0 { return first }
    if let app, axFullscreen(app) != nil, let safe = safeDisplayBounds(display) {
        return windows.first {
            let frame = $0.1
            return abs(frame.minX - safe.minX) <= 1 && abs(frame.minY - safe.minY) <= 1 &&
                abs(frame.maxX - safe.maxX) <= 1 && abs(frame.maxY - safe.maxY) <= 1
        }?.0
    }
    return nil
}

private func axFullscreen(_ app: AXUIElement) -> AXUIElement? {
    if let main = appWindow(app), value(main, "AXFullScreen") as? Bool == true { return main }
    let windows = (value(app, kAXWindowsAttribute) as? [AXUIElement]) ?? []
    return windows.first { value($0, "AXFullScreen") as? Bool == true }
}

private func pause() async throws {
    try await Task.sleep(for: .milliseconds(60))
}

@MainActor
func enterPlayerFullscreen(_ pid: pid_t, original: CGWindowID, display: CGDirectDisplayID, target: String) async throws -> CGWindowID {
    let app = try focusApp(pid)
    if target != "chrome" {
        guard let bounds = cgWindows(pid).first(where: { $0.0 == original })?.1,
            CGDisplayBounds(display).contains(CGPoint(x: bounds.midX, y: bounds.midY))
        else { throw ProbeError("target player is not on selected display \(display)") }
        guard screenWindow(pid, display) == nil, axFullscreen(app) == nil else {
            throw ProbeError("player was fullscreen before the playback fullscreen action")
        }
        switch target {
        case "giligili", "bilibili":
            key(3, to: pid)
        case "piliplus":
            let button = waitFor {
                guard let window = appWindow(app) else { return nil as AXUIElement? }
                return visit([window]).first {
                    attr($0, kAXRoleAttribute) == kAXButtonRole &&
                        axName($0).contains { ["全屏", "进入全屏", "Fullscreen", "Enter Full Screen"].contains($0) }
                }
            }
            guard let button, click(button, pid: pid) else {
                throw ProbeError("could not activate the PiliPlus player fullscreen control")
            }
        default:
            throw ProbeError("no player fullscreen action for \(target)")
        }
    }
    let deadline = timeNS() + 6_000_000_000
    var stable: (CGWindowID, UInt64)?
    repeat {
        if let id = screenWindow(pid, display, app) {
            if stable?.0 != id {
                stable = (id, timeNS())
            } else if let (_, start) = stable, timeNS() - start >= 850_000_000 {
                let content = try await SCShareableContent.excludingDesktopWindows(true, onScreenWindowsOnly: false)
                if content.windows.contains(where: { $0.windowID == id && $0.owningApplication?.processID == pid }),
                   screenWindow(pid, display, app) == id {
                    return id
                }
            }
        } else {
            stable = nil
        }
        try await pause()
    } while timeNS() < deadline
    throw ProbeError("player action did not produce a stable ScreenCaptureKit window covering display \(display); CGWindowList: \(cgWindows(pid)); AXFullScreen: \(axFullscreen(app) != nil); display safe bounds: \(String(describing: safeDisplayBounds(display)))")
}

@MainActor
func leavePlayerFullscreen(_ pid: pid_t, display: CGDirectDisplayID, target: String) async throws {
    if kill(pid, 0) != 0 { return }
    let app = try focusApp(pid)
    func exited() -> Bool {
        screenWindow(pid, display) == nil && axFullscreen(app) == nil && !cgWindows(pid).isEmpty
    }
    if exited() { return }
    func waitForExit(seconds: UInt64) async throws -> Bool {
        let deadline = timeNS() + seconds * 1_000_000_000
        var stable: UInt64?
        repeat {
            if exited() {
                if stable == nil { stable = timeNS() }
                if let since = stable, timeNS() - since >= 420_000_000 { return true }
            } else {
                stable = nil
            }
            try await pause()
        } while timeNS() < deadline
        return false
    }
    if target == "giligili" || target == "bilibili" {
        key(3, to: pid)
    } else {
        key(53, to: pid)
    }
    if try await waitForExit(seconds: 3) { return }
    if let window = axFullscreen(app) {
        _ = AXUIElementSetAttributeValue(window, "AXFullScreen" as CFString, kCFBooleanFalse)
    } else if target == "giligili" || target == "bilibili" {
        key(53, to: pid)
    }
    guard try await waitForExit(seconds: 3) else {
        throw ProbeError("target did not restore an onscreen non-fullscreen window before quit")
    }
}

@MainActor
func shareableWindow(_ pid: pid_t, _ id: CGWindowID, fullscreen: Bool) async throws -> SCWindow {
    let deadline = timeNS() + (fullscreen ? 2_000_000_000 : 0)
    repeat {
        let content = try await SCShareableContent.excludingDesktopWindows(true, onScreenWindowsOnly: !fullscreen)
        if let window = content.windows.first(where: { $0.windowID == id && $0.owningApplication?.processID == pid }),
            !fullscreen || cgWindows(pid).contains(where: { $0.0 == id }) {
            return window
        }
        if !fullscreen { break }
        try await pause()
    } while timeNS() < deadline
    throw ProbeError("no shareable target window \(id) for PID \(pid)")
}

@MainActor
func shareablePlayerWindow(_ pid: pid_t, _ id: CGWindowID) async throws -> SCWindow {
    do {
        return try await shareableWindow(pid, id, fullscreen: false)
    } catch is ProbeError {
        return try await shareableWindow(pid, id, fullscreen: true)
    }
}

@MainActor
func shareableFullscreenWindow(_ pid: pid_t, _ display: CGDirectDisplayID) async throws -> SCWindow {
    let app = AXUIElementCreateApplication(pid)
    AXUIElementSetMessagingTimeout(app, 0.4)
    let deadline = timeNS() + 2_500_000_000
    var shareable: [CGWindowID] = []
    repeat {
        let content = try await SCShareableContent.excludingDesktopWindows(true, onScreenWindowsOnly: false)
        let candidates = content.windows.filter { $0.owningApplication?.processID == pid }
        shareable = candidates.map(\.windowID)
        if let id = screenWindow(pid, display, app),
           let window = candidates.first(where: { $0.windowID == id }) {
            return window
        }
        try await pause()
    } while timeNS() < deadline
    throw ProbeError("cannot rebind fullscreen capture on display \(display); CGWindowList: \(cgWindows(pid)); AXFullScreen: \(axFullscreen(app) != nil); ScreenCaptureKit IDs: \(shareable)")
}
