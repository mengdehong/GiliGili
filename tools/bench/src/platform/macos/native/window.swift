import AppKit
import ApplicationServices
import CoreMedia
import ScreenCaptureKit

struct ProbeError: Error, CustomStringConvertible {
    let description: String
    init(_ description: String) { self.description = description }
}

func timeNS() -> UInt64 { clock_gettime_nsec_np(CLOCK_UPTIME_RAW) }

func cpuNS() -> UInt64 {
    var usage = rusage()
    guard getrusage(RUSAGE_SELF, &usage) == 0 else { return 0 }
    return UInt64(usage.ru_utime.tv_sec + usage.ru_stime.tv_sec) * 1_000_000_000
        + UInt64(usage.ru_utime.tv_usec + usage.ru_stime.tv_usec) * 1000
}

func send(_ line: String) {
    FileHandle.standardOutput.write(Data((line + "\n").utf8))
}

final class FrameOutput: NSObject, SCStreamOutput, SCStreamDelegate, @unchecked Sendable {
    private var bytes: Data
    private let width: Int
    private let height: Int

    init(width: Int, height: Int) {
        self.width = width
        self.height = height
        self.bytes = Data(count: width * height)
    }

    func stream(_ stream: SCStream, didStopWithError error: Error) {
        FileHandle.standardError.write(Data("SCStream stopped: \(error)\n".utf8))
        exit(4)
    }

    func stream(_ stream: SCStream, didOutputSampleBuffer buffer: CMSampleBuffer, of type: SCStreamOutputType) {
        let callback = timeNS()
        let pts = CMTimeConvertScale(buffer.presentationTimeStamp, timescale: 1_000_000_000, method: .default)
        guard pts.isNumeric, pts.value > 0 else { return }
        let status = (CMSampleBufferGetSampleAttachmentsArray(buffer, createIfNecessary: false)
            as? [[SCStreamFrameInfo: Any]])?.first?[.status] as? Int ?? -1
        guard status == SCFrameStatus.complete.rawValue, let image = buffer.imageBuffer,
            CVPixelBufferGetPlaneCount(image) >= 1,
            CVPixelBufferGetWidthOfPlane(image, 0) == width,
            CVPixelBufferGetHeightOfPlane(image, 0) == height,
            CVPixelBufferLockBaseAddress(image, .readOnly) == kCVReturnSuccess
        else {
            send("I \(pts.value) \(callback) \(cpuNS()) \(status)")
            return
        }
        if let base = CVPixelBufferGetBaseAddressOfPlane(image, 0) {
            let stride = CVPixelBufferGetBytesPerRowOfPlane(image, 0)
            bytes.withUnsafeMutableBytes { dest in
                guard let dst = dest.baseAddress else { return }
                for y in 0..<height {
                    memcpy(dst.advanced(by: y * width), base.advanced(by: y * stride), width)
                }
            }
            CVPixelBufferUnlockBaseAddress(image, .readOnly)
            send("F \(pts.value) \(callback) \(cpuNS()) \(status)")
            FileHandle.standardOutput.write(bytes)
        } else {
            CVPixelBufferUnlockBaseAddress(image, .readOnly)
        }
    }
}

func value(_ el: AXUIElement, _ key: String) -> CFTypeRef? {
    var out: CFTypeRef?
    return AXUIElementCopyAttributeValue(el, key as CFString, &out) == .success ? out : nil
}

func children(_ el: AXUIElement) -> [AXUIElement] {
    value(el, kAXChildrenAttribute) as? [AXUIElement] ?? []
}

func attr(_ el: AXUIElement, _ key: String) -> String? {
    value(el, key) as? String
}

func find(_ roots: [AXUIElement], depth: Int, _ matches: (AXUIElement) -> Bool) -> AXUIElement? {
    for root in roots {
        if matches(root) { return root }
        if depth > 0, let match = find(children(root), depth: depth - 1, matches) { return match }
    }
    return nil
}

func waitFor<T>(_ action: () -> T?) -> T? {
    let deadline = timeNS() + 5_000_000_000
    repeat {
        if let result = action() { return result }
        Thread.sleep(forTimeInterval: 0.045)
    } while timeNS() < deadline
    return nil
}

func cgWindows(_ pid: pid_t) -> [(CGWindowID, CGRect)] {
    let rows = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID)
        as? [[String: Any]] ?? []
    return rows.compactMap { row in
        guard row[kCGWindowOwnerPID as String] as? pid_t == pid,
            row[kCGWindowLayer as String] as? Int == 0,
            let id = row[kCGWindowNumber as String] as? CGWindowID,
            let dictionary = row[kCGWindowBounds as String] as? [String: Any],
            let bounds = CGRect(dictionaryRepresentation: dictionary as CFDictionary),
            bounds.width >= 320, bounds.height >= 200
        else { return nil }
        return (id, bounds)
    }
}

func axBounds(_ window: AXUIElement) -> CGRect? {
    guard let position = value(window, kAXPositionAttribute), CFGetTypeID(position) == AXValueGetTypeID(),
        let size = value(window, kAXSizeAttribute), CFGetTypeID(size) == AXValueGetTypeID()
    else { return nil }
    var point = CGPoint.zero
    var extent = CGSize.zero
    guard AXValueGetValue(unsafeDowncast(position, to: AXValue.self), .cgPoint, &point),
        AXValueGetValue(unsafeDowncast(size, to: AXValue.self), .cgSize, &extent)
    else { return nil }
    return CGRect(origin: point, size: extent)
}

func resize(_ pid: pid_t, _ origin: CGPoint, _ size: CGSize, moveFirst: Bool) throws -> CGWindowID {
    guard AXIsProcessTrusted() else { throw ProbeError("Accessibility permission is required") }
    let app = AXUIElementCreateApplication(pid)
    guard let window = waitFor({
        value(app, kAXMainWindowAttribute).flatMap { CFGetTypeID($0) == AXUIElementGetTypeID()
            ? unsafeDowncast($0, to: AXUIElement.self) : nil }
            ?? (value(app, kAXWindowsAttribute) as? [AXUIElement])?.first {
                attr($0, kAXSubroleAttribute) == kAXStandardWindowSubrole
            }
    }) else { throw ProbeError("no AX main window for PID \(pid)") }
    guard let id = waitFor({
        let candidates = cgWindows(pid)
        if candidates.count == 1 { return candidates.first?.0 }
        guard let ax = axBounds(window) else { return nil }
        return candidates.first {
            let cg = $0.1
            return abs(cg.minX - ax.minX) <= 1 && abs(cg.minY - ax.minY) <= 1
                && abs(cg.width - ax.width) <= 1 && abs(cg.height - ax.height) <= 1
        }?.0
    }) else { throw ProbeError("AX main window could not be matched to CGWindowList for PID \(pid)") }
    var position = origin
    var extent = size
    guard let axPosition = AXValueCreate(.cgPoint, &position), let axSize = AXValueCreate(.cgSize, &extent)
    else { throw ProbeError("could not encode requested window geometry") }
    func settled(_ matches: (CGRect) -> Bool) throws {
        var previous: CGRect?
        var stableReads = 0
        guard waitFor({
            guard let bounds = cgWindows(pid).first(where: { $0.0 == id })?.1 else { return nil as CGRect? }
            stableReads = previous == bounds ? stableReads + 1 : 0
            previous = bounds
            return matches(bounds) || stableReads >= 8 ? bounds : nil
        }) != nil else { throw ProbeError("AX window geometry did not settle in CGWindowList") }
    }
    func move() throws {
        let moved = AXUIElementSetAttributeValue(window, kAXPositionAttribute as CFString, axPosition)
        guard moved == .success else { throw ProbeError("AXPosition failed (\(moved.rawValue))") }
        try settled { $0.origin == origin }
    }
    if moveFirst, let current = cgWindows(pid).first(where: { $0.0 == id })?.1 {
        let source = CGPoint(x: current.midX, y: current.midY)
        let destination = CGPoint(x: origin.x + size.width / 2, y: origin.y + size.height / 2)
        let crossesDisplays = NSScreen.screens.contains { screen in
            guard let display = (screen.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber)?.uint32Value
            else { return false }
            let frame = CGDisplayBounds(display)
            return frame.contains(destination) && !frame.contains(source)
        }
        if crossesDisplays { try move() }
    }
    let resized = AXUIElementSetAttributeValue(window, kAXSizeAttribute as CFString, axSize)
    guard resized == .success else { throw ProbeError("AXSize failed (\(resized.rawValue))") }
    try settled { $0.size == size }
    try move()
    return id
}

func geometry(_ pid: pid_t, _ id: CGWindowID) throws -> CGRect {
    guard let bounds = cgWindows(pid).first(where: { $0.0 == id })?.1
    else { throw ProbeError("window \(id) for PID \(pid) is no longer onscreen") }
    return bounds
}

func coordinates(_ bounds: CGRect) -> String {
    "\(bounds.minX) \(bounds.minY) \(bounds.width) \(bounds.height)"
}

func press(_ element: AXUIElement) -> AXError {
    AXUIElementPerformAction(element, kAXPressAction as CFString)
}

func key(_ code: CGKeyCode, to pid: pid_t, flags: CGEventFlags = [], text: String? = nil) {
    for down in [true, false] {
        guard let event = CGEvent(keyboardEventSource: nil, virtualKey: code, keyDown: down) else { continue }
        event.flags = flags
        if let text {
            let units = Array(text.utf16)
            units.withUnsafeBufferPointer { event.keyboardSetUnicodeString(stringLength: $0.count, unicodeString: $0.baseAddress) }
        }
        let target = AXUIElementCreateApplication(pid)
        if value(target, kAXFrontmostAttribute) as? Bool == true {
            event.post(tap: .cghidEventTap)
        } else {
            event.postToPid(pid)
        }
    }
}

func selectPath(_ pid: pid_t, _ path: String) throws {
    guard AXIsProcessTrusted() else { throw ProbeError("Accessibility permission is required") }
    let app = AXUIElementCreateApplication(pid)
    guard kill(pid, 0) == 0 else { throw ProbeError("target process no longer exists") }
    _ = AXUIElementSetAttributeValue(app, kAXFrontmostAttribute as CFString, kCFBooleanTrue)
    var menu: CFTypeRef?
    guard AXUIElementCopyAttributeValue(app, kAXMenuBarAttribute as CFString, &menu) == .success, let menu else {
        throw ProbeError("could not read target menu bar")
    }
    let bar = unsafeDowncast(menu, to: AXUIElement.self)
    guard let file = children(bar).first(where: { ["文件", "File"].contains(attr($0, kAXTitleAttribute) ?? "") }),
        let open = find(children(file), depth: 2, { ["打开本地视频", "Open Local Video"].contains(
            (attr($0, kAXTitleAttribute) ?? "").trimmingCharacters(in: CharacterSet(charactersIn: ".…"))
        ) })
    else { throw ProbeError("could not locate File → Open Local Video") }
    let result = press(open)
    guard result == .success || result == .cannotComplete else {
        throw ProbeError("AXPress Open Local Video failed (\(result.rawValue))")
    }

    func windows() -> [AXUIElement] { value(app, kAXWindowsAttribute) as? [AXUIElement] ?? [] }
    func openButton() -> AXUIElement? {
        find(windows(), depth: 4) {
            attr($0, kAXRoleAttribute) == kAXButtonRole &&
                ["打开", "Open", "打开本地视频"].contains(attr($0, kAXTitleAttribute) ?? "")
        }
    }
    guard waitFor(openButton) != nil else { throw ProbeError("file chooser did not appear") }
    key(5, to: pid, flags: [.maskCommand, .maskShift])
    func focusedEditor() -> AXUIElement? {
        find(windows(), depth: 8) {
            let role = attr($0, kAXRoleAttribute)
            return (role == kAXTextFieldRole || role == kAXComboBoxRole)
                && (value($0, kAXFocusedAttribute) as? Bool == true)
        }
    }
    guard let editor = waitFor(focusedEditor) else {
        throw ProbeError("Go to Folder did not expose a focused path field")
    }
    key(0, to: pid, flags: .maskCommand)
    for char in path { key(0, to: pid, text: String(char)) }
    guard waitFor({
        attr(editor, kAXValueAttribute).flatMap { $0 == path ? true : nil }
    }) == true else {
        throw ProbeError("Go to Folder did not accept the exact media path")
    }
    key(36, to: pid)
    let filename = URL(fileURLWithPath: path).lastPathComponent
    func matchesFilename(_ node: AXUIElement) -> Bool {
        attr(node, kAXTitleAttribute) == filename
            || attr(node, kAXValueAttribute) == filename
            || (value(node, kAXURLAttribute) as? URL)?.lastPathComponent == filename
    }
    func fileSelected() -> Bool {
        let panels = windows().filter { attr($0, kAXIdentifierAttribute) == "open-panel" }
        return find(panels, depth: 10) { node in
            if value(node, kAXSelectedAttribute) as? Bool == true,
               find([node], depth: 5, matchesFilename) != nil { return true }
            for attribute in [kAXSelectedRowsAttribute, kAXSelectedChildrenAttribute] {
                if let selected = value(node, attribute) as? [AXUIElement],
                   find(selected, depth: 5, matchesFilename) != nil { return true }
            }
            return false
        } != nil
    }
    guard let button = waitFor({
        guard fileSelected() else { return nil as AXUIElement? }
        return openButton().flatMap { value($0, kAXEnabledAttribute) as? Bool == true ? $0 : nil }
    }) else { throw ProbeError("file chooser did not select and enable Open for the requested media") }
    let started = timeNS()
    let submitted = press(button)
    guard submitted == .success || submitted == .cannotComplete else {
        throw ProbeError("AXPress Open failed (\(submitted.rawValue))")
    }
    send(String(started))
}

@main struct Probe {
    @MainActor static func main() async {
        _ = NSApplication.shared
        do {
            let args = CommandLine.arguments
            guard args.count >= 3, let pid = pid_t(args[2]) else { throw ProbeError("invalid probe arguments") }
            if args[1] == "public-video", args.count == 5, let part = Int(args[4]) {
                let video = try await publicVideo(args[3], part: part)
                send(String(decoding: try JSONEncoder().encode(video), as: UTF8.self))
                return
            }
            if args[1] == "open-bvid", args.count == 4 {
                try await openBvid(pid, bvid: args[3])
                return
            }
            if args[1] == "playback-position", args.count == 4, let id = CGWindowID(args[3]) {
                if let position = try playbackPosition(pid, reveal: true) { send("ax \(position)") }
                else if let position = await visualPosition(pid, id: id) { send("video \(position)") }
                return
            }
            if args[1] == "danmaku-evidence", args.count == 5, let id = CGWindowID(args[3]) {
                try await captureDanmakuEvidence(pid, id: id, destination: args[4])
                return
            }
            if args[1] == "danmaku-giligili-state", args.count == 3 {
                if let enabled = try danmakuToggleState(pid) { send(String(enabled)) }
                return
            }
            if args[1] == "danmaku-giligili-playing", args.count == 4, let playing = Bool(args[3]) {
                try setDanmakuPlayback(pid, playing: playing)
                return
            }
            if args[1] == "danmaku-giligili-seek", args.count == 4, let fraction = Double(args[3]) {
                try seekDanmakuPlayback(pid, fraction: fraction)
                return
            }
            if args[1] == "giligili-motion", args.count == 4, let id = CGWindowID(args[3]) {
                send(await giligiliMotion(pid, id: id) ? "true" : "false")
                return
            }
            if args[1] == "giligili-progress", args.count == 3 {
                if let progress = try giligiliProgress(pid) { send(String(progress)) }
                return
            }
            if args[1] == "giligili-decode", args.count == 4, let id = CGWindowID(args[3]) {
                let info = try await giligiliDecode(pid, id: id)
                send(String(decoding: try JSONEncoder().encode(info), as: UTF8.self))
                return
            }
            if args[1] == "giligili-video-size", args.count == 4, let id = CGWindowID(args[3]) {
                if let size = try await giligiliVideoSize(pid, id: id) {
                    send("\(size.width) \(size.height)")
                }
                return
            }
            if args[1] == "chrome-page", args.count == 3 {
                let snapshot = try chromePageSnapshot(pid)
                send(String(decoding: try JSONEncoder().encode(snapshot), as: UTF8.self))
                return
            }
            if args[1] == "chrome-open-tab", args.count == 4 {
                send(String(try openChromeTab(pid, url: args[3])))
                return
            }
            if args[1] == "piliplus-offline-prepare", args.count == 5 {
                try preparePiliPlusOffline(pid, title: args[3], part: args[4])
                return
            }
            if args[1] == "piliplus-offline-play", args.count == 4 {
                send(String(try playPiliPlusOffline(pid, part: args[3])))
                return
            }
            if args[1] == "piliplus-offline", args.count == 5 {
                send(String(try openPiliPlusOffline(pid, title: args[3], part: args[4])))
                return
            }
            if args[1] == "piliplus-open", args.count == 4 {
                try await openPiliPlusVideo(pid, address: args[3])
                return
            }
            if args[1] == "piliplus-position", args.count == 4, let id = CGWindowID(args[3]) {
                let ax = try await piliPlusPosition(pid)
                if let position = ax { send(String(position)) }
                else if let position = await visualPosition(pid, id: id) { send(String(position)) }
                return
            }
            if args[1] == "piliplus-video-info", args.count == 4, let id = CGWindowID(args[3]) {
                let info = try await piliPlusVideoInfo(pid, id: id)
                send(String(decoding: try JSONEncoder().encode(info), as: UTF8.self))
                return
            }
            if args[1] == "native-session", args.count == 4 {
                let session = args[3] == "piliplus"
                    ? piliPlusSession(pid)
                    : nativeSession(pid, giligili: args[3] == "giligili")
                if let session { send(session) }
                return
            }
            if args[1] == "start-playback", args.count == 4 {
                let started = try args[3] == "piliplus"
                    ? startPiliPlusPlayback(pid)
                    : startPlayback(pid, giligili: args[3] == "giligili")
                send(started ? "true" : "false")
                return
            }
            if args[1] == "open", args.count == 4 {
                try selectPath(pid, args[3])
                return
            }
            if ["resize", "place"].contains(args[1]), args.count == 7,
                let x = Double(args[3]), let y = Double(args[4]),
                let width = Double(args[5]), let height = Double(args[6])
            {
                send(String(try resize(pid, CGPoint(x: x, y: y), CGSize(width: width, height: height), moveFirst: args[1] == "place")))
                return
            }
            if args[1] == "geometry", args.count == 4, let id = CGWindowID(args[3]) {
                send(coordinates(try geometry(pid, id)))
                return
            }
            if args[1] == "fullscreen-enter", args.count == 6,
               let original = CGWindowID(args[3]), let display = CGDirectDisplayID(args[4]) {
                send(String(try await enterPlayerFullscreen(pid, original: original, display: display, target: args[5])))
                return
            }
            if args[1] == "fullscreen-leave", args.count == 5, let display = CGDirectDisplayID(args[3]) {
                try await leavePlayerFullscreen(pid, display: display, target: args[4])
                return
            }
            if args[1] == "window-scale", args.count == 4, let id = CGWindowID(args[3]) {
                let window = try await shareableWindow(pid, id, fullscreen: true)
                send(String(SCContentFilter(desktopIndependentWindow: window).pointPixelScale))
                return
            }
            guard ["capture", "capture-fullscreen"].contains(args[1]), args.count == 6,
                let width = Int(args[3]), let hz = Int32(args[4]), let id = CGWindowID(args[5])
            else { throw ProbeError("invalid capture arguments") }
            guard CGPreflightScreenCaptureAccess() else { throw ProbeError("Screen Recording permission is required") }
            let window = if args[1] == "capture-fullscreen" {
                try await shareableFullscreenWindow(pid, id)
            } else {
                try await shareableWindow(pid, id, fullscreen: false)
            }
            let filter = SCContentFilter(desktopIndependentWindow: window)
            let scale = CGFloat(filter.pointPixelScale)
            let bounds = try geometry(pid, window.windowID)
            let nativeWidth = Int((bounds.width * scale).rounded())
            let nativeHeight = Int((bounds.height * scale).rounded())
            guard nativeWidth > 0, nativeHeight > 0, scale > 0,
                filter.contentRect.size == bounds.size
            else { throw ProbeError("ScreenCaptureKit content dimensions differ from CGWindowList") }
            let height = max(2, Int((Double(width) * Double(nativeHeight) / Double(nativeWidth) / 2).rounded()) * 2)
            let configuration = SCStreamConfiguration()
            configuration.width = width
            configuration.height = height
            configuration.pixelFormat = kCVPixelFormatType_420YpCbCr8BiPlanarFullRange
            configuration.minimumFrameInterval = CMTime(value: 1, timescale: hz)
            configuration.showsCursor = false
            configuration.ignoreShadowsSingleWindow = true
            configuration.queueDepth = 5
            let output = FrameOutput(width: width, height: height)
            let stream = SCStream(filter: filter, configuration: configuration, delegate: output)
            send("W \(window.windowID) \(nativeWidth) \(nativeHeight) \(width) \(height) \(coordinates(bounds)) \(scale)")
            try stream.addStreamOutput(output, type: .screen, sampleHandlerQueue: DispatchQueue(label: "bench.capture"))
            try await stream.startCapture()
            try await Task.sleep(nanoseconds: 7_200_000_000_000)
            try await stream.stopCapture()
        } catch {
            FileHandle.standardError.write(Data("\(error)\n".utf8))
            exit(3)
        }
    }
}
