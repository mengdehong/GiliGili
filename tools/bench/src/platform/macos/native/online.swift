import AppKit
import ApplicationServices
import ScreenCaptureKit
import Vision

func appWindow(_ app: AXUIElement) -> AXUIElement? {
    if let raw = value(app, kAXMainWindowAttribute), CFGetTypeID(raw) == AXUIElementGetTypeID() {
        return unsafeDowncast(raw, to: AXUIElement.self)
    }
    return (value(app, kAXWindowsAttribute) as? [AXUIElement])?.first
}

func axName(_ node: AXUIElement) -> [String] {
    [kAXTitleAttribute, kAXDescriptionAttribute, kAXValueAttribute, kAXHelpAttribute].compactMap { attr(node, $0) }
}

func visit(_ roots: [AXUIElement], limit: Int = 1800) -> [AXUIElement] {
    var pending = Array(roots.reversed())
    var result: [AXUIElement] = []
    while let node = pending.popLast(), result.count < limit {
        result.append(node)
        pending.append(contentsOf: children(node).reversed())
    }
    return result
}

func focusApp(_ pid: pid_t) throws -> AXUIElement {
    guard AXIsProcessTrusted() else { throw ProbeError("Accessibility permission is required") }
    let app = AXUIElementCreateApplication(pid)
    AXUIElementSetMessagingTimeout(app, 0.4)
    let _ = NSRunningApplication(processIdentifier: pid)?.activate()
    _ = AXUIElementSetAttributeValue(app, kAXFrontmostAttribute as CFString, kCFBooleanTrue)
    return app
}

func postPointer(_ event: CGEvent?, pid: pid_t) {
    guard let event else { return }
    if NSRunningApplication(processIdentifier: pid)?.isActive == true {
        event.post(tap: .cghidEventTap)
    } else {
        event.postToPid(pid)
    }
}

func movePointer(_ whereTo: CGPoint, pid: pid_t) {
    postPointer(CGEvent(mouseEventSource: nil, mouseType: .mouseMoved, mouseCursorPosition: whereTo, mouseButton: .left), pid: pid)
}

func clickPoint(_ point: CGPoint, pid: pid_t) {
    movePointer(point, pid: pid)
    for type in [CGEventType.leftMouseDown, .leftMouseUp] {
        postPointer(CGEvent(mouseEventSource: nil, mouseType: type, mouseCursorPosition: point, mouseButton: .left), pid: pid)
    }
}

func click(_ element: AXUIElement, pid: pid_t) -> Bool {
    if press(element) == .success { return true }
    guard let bounds = axBounds(element), bounds.width > 0, bounds.height > 0 else { return false }
    clickPoint(CGPoint(x: bounds.midX, y: bounds.midY), pid: pid)
    return true
}

func publicTitle(_ bvid: String) async throws -> String {
    struct Reply: Decodable {
        struct Video: Decodable { let title: String }
        let data: Video?
    }
    guard bvid.range(of: "^BV[0-9A-Za-z]{10}$", options: .regularExpression) != nil,
        let url = URL(string: "https://api.bilibili.com/x/web-interface/view?bvid=\(bvid)")
    else { throw ProbeError("invalid BV identifier") }
    let configuration = URLSessionConfiguration.ephemeral
    configuration.timeoutIntervalForRequest = 7
    configuration.httpShouldSetCookies = false
    let session = URLSession(configuration: configuration)
    defer { session.invalidateAndCancel() }
    do {
        let (data, _) = try await session.data(from: url)
        guard let title = try JSONDecoder().decode(Reply.self, from: data).data?.title, !title.isEmpty else {
            throw ProbeError("public BV title is unavailable")
        }
        return title
    } catch { throw ProbeError("public BV title is unavailable") }
}

func openBvid(_ pid: pid_t, bvid: String) async throws {
    let title = try await publicTitle(bvid)
    let app = try focusApp(pid)
    guard let box = waitFor({
        guard let window = appWindow(app), let bounds = axBounds(window) else { return nil as AXUIElement? }
        let fields = visit([window]).filter {
            let role = attr($0, kAXRoleAttribute)
            return role == kAXTextFieldRole || role == kAXComboBoxRole
        }
        return fields.first { axName($0).contains { $0.contains("搜索") || $0.lowercased().contains("search") } }
            ?? fields.first { (axBounds($0)?.minY ?? CGFloat.infinity) < bounds.minY + 135 }
    }) else { throw ProbeError("Bilibili search field is not accessible") }
    if let bounds = axBounds(box) { clickPoint(CGPoint(x: bounds.midX, y: bounds.midY), pid: pid) }
    try await Task.sleep(nanoseconds: 200_000_000)
    let _ = AXUIElementSetAttributeValue(box, kAXFocusedAttribute as CFString, kCFBooleanTrue)
    let editor = value(app, kAXFocusedUIElementAttribute).flatMap { raw in
        CFGetTypeID(raw) == AXUIElementGetTypeID() ? unsafeDowncast(raw, to: AXUIElement.self) : nil
    } ?? box
    let _ = AXUIElementSetAttributeValue(editor, kAXValueAttribute as CFString, bvid as CFString)
    func accepted() -> Bool {
        if attr(editor, kAXValueAttribute) == bvid || attr(box, kAXValueAttribute) == bvid { return true }
        guard let active = appWindow(app) else { return false }
        return find([active], depth: 16) { node in
            attr(node, kAXRoleAttribute) == kAXTextFieldRole && attr(node, kAXValueAttribute) == bvid
        } != nil
    }
    if !accepted() {
        key(0, to: pid, flags: .maskCommand)
        for character in bvid { key(0, to: pid, text: String(character)) }
    }
    guard waitFor({ accepted() ? true : nil }) == true else { throw ProbeError("Bilibili search field did not accept the requested BV") }
    key(36, to: pid)
    guard let result = waitFor({
        let windows = (value(app, kAXWindowsAttribute) as? [AXUIElement]) ?? []
        let nodes = visit(windows)
        return nodes.first {
            guard let address = (value($0, kAXURLAttribute) as? URL) else { return false }
            return address.pathComponents.contains(bvid) && (axBounds($0)?.width ?? 0) > 0
        } ?? nodes.first {
            let names = axName($0)
            return names.contains { $0 == title } && (axBounds($0)?.width ?? 0) > 0
        }
    }) else { throw ProbeError("Bilibili search did not expose the exact video result") }
    guard click(result, pid: pid) else { throw ProbeError("could not select Bilibili search result") }
}

func seconds(_ value: Substring) -> Double? {
    let parts = value.trimmingCharacters(in: .whitespacesAndNewlines).split(separator: ":", omittingEmptySubsequences: false)
    guard (2...3).contains(parts.count) else { return nil }
    var total = 0
    for (index, part) in parts.enumerated() {
        guard (1...3).contains(part.count), part.utf8.allSatisfy({ 48...57 ~= $0 }),
            let value = Int(part), index == 0 || (part.count == 2 && value < 60)
        else { return nil }
        total = total * 60 + value
    }
    return Double(total)
}

func playbackPosition(_ pid: pid_t, reveal: Bool) throws -> Double? {
    guard AXIsProcessTrusted() else { throw ProbeError("Accessibility permission is required") }
    let app = AXUIElementCreateApplication(pid)
    AXUIElementSetMessagingTimeout(app, 0.3)
    guard let window = appWindow(app), let bounds = axBounds(window) else { return nil }
    if reveal {
        movePointer(CGPoint(x: bounds.minX + bounds.width * 0.32, y: bounds.minY + bounds.height * 0.40), pid: pid)
        Thread.sleep(forTimeInterval: 0.04)
        movePointer(CGPoint(x: bounds.minX + bounds.width * 0.35, y: bounds.minY + bounds.height * 0.42), pid: pid)
        Thread.sleep(forTimeInterval: 0.20)
    }
    let nodes = visit([window])
    var single: [(CGRect, Double)] = []
    for node in nodes {
        guard let rect = axBounds(node), rect.width > 0, rect.height > 0 else { continue }
        for label in axName(node) {
            guard label.count < 28 else { continue }
            let parts = label.split(separator: "/")
            if parts.count == 2, let time = seconds(parts[0]), let duration = seconds(parts[1]), duration > 0, time <= duration {
                return time
            }
            if let time = seconds(label[...]) { single.append((rect, time)); break }
        }
    }
    for (rect, time) in single {
        if single.contains(where: { next, duration in
            abs(rect.midY - next.midY) <= 6 && next.minX >= rect.maxX - 3 && next.minX <= rect.maxX + 40
                && duration > 0 && time <= duration
        }) { return time }
    }
    return nil
}

@MainActor
func visualPosition(_ pid: pid_t, id: CGWindowID) async -> Double? {
    guard CGPreflightScreenCaptureAccess(), #available(macOS 14.0, *) else { return nil }
    do {
        let content = try await SCShareableContent.excludingDesktopWindows(true, onScreenWindowsOnly: true)
        guard let window = content.windows.first(where: { $0.windowID == id && $0.owningApplication?.processID == pid }) else { return nil }
        let filter = SCContentFilter(desktopIndependentWindow: window)
        let config = SCStreamConfiguration()
        config.width = Int(window.frame.width * 2)
        config.height = Int(window.frame.height * 2)
        config.showsCursor = false
        config.ignoreShadowsSingleWindow = true
        let image = try await SCScreenshotManager.captureImage(contentFilter: filter, configuration: config)
        let request = VNRecognizeTextRequest()
        request.recognitionLevel = .fast
        request.usesLanguageCorrection = false
        request.recognitionLanguages = ["en-US"]
        request.regionOfInterest = CGRect(x: 0, y: 0.02, width: 0.75, height: 0.68)
        try VNImageRequestHandler(cgImage: image).perform([request])
        let clock = try NSRegularExpression(pattern: "([0-9]{1,3}(?::[0-9]{2}){1,2})\\s*/\\s*([0-9]{1,3}(?::[0-9]{2}){1,2})")
        var single: [(CGRect, Double)] = []
        for observation in request.results ?? [] {
            guard let text = observation.topCandidates(1).first?.string else { continue }
            if let time = seconds(text[...]) { single.append((observation.boundingBox, time)) }
            guard let match = clock.firstMatch(in: text, range: NSRange(text.startIndex..., in: text)),
                let position = Range(match.range(at: 1), in: text), let end = Range(match.range(at: 2), in: text),
                let now = seconds(text[position]), let duration = seconds(text[end]), duration > 0, now <= duration
            else { continue }
            return now
        }
        for (rect, time) in single where rect.minX < 0.45 {
            if single.contains(where: { next, duration in
                abs(rect.midY - next.midY) <= 0.008 && next.minX >= rect.maxX - 0.004
                    && next.minX <= rect.maxX + 0.035 && duration > 0 && time <= duration
            }) { return time }
        }
    } catch {}
    return nil
}

@MainActor
func giligiliMotion(_ pid: pid_t, id: CGWindowID) async -> Bool {
    guard CGPreflightScreenCaptureAccess(), #available(macOS 14.0, *) else { return false }
    let app = AXUIElementCreateApplication(pid)
    AXUIElementSetMessagingTimeout(app, 0.3)
    guard let main = appWindow(app), let bounds = axBounds(main) else { return false }
    movePointer(CGPoint(x: bounds.minX + bounds.width * 0.38, y: bounds.minY + bounds.height * 0.40), pid: pid)
    do {
        try await Task.sleep(nanoseconds: 240_000_000)
        let controls = visit([main]).flatMap(axName)
        guard controls.contains("暂停"), controls.contains("播放进度") else { return false }
        let content = try await SCShareableContent.excludingDesktopWindows(true, onScreenWindowsOnly: true)
        guard let window = content.windows.first(where: { $0.windowID == id && $0.owningApplication?.processID == pid }) else { return false }
        let filter = SCContentFilter(desktopIndependentWindow: window)
        let config = SCStreamConfiguration()
        config.width = 320
        config.height = max(1, Int(window.frame.height / window.frame.width * 320))
        config.showsCursor = false
        config.ignoreShadowsSingleWindow = true
        var previous: [UInt8] = []
        var changes = 0
        for index in 0..<4 {
            if index > 0 { try await Task.sleep(nanoseconds: 230_000_000) }
            let image = try await SCScreenshotManager.captureImage(contentFilter: filter, configuration: config)
            let crop = CGRect(x: image.width * 24 / 100, y: image.height * 24 / 100,
                width: image.width * 31 / 100, height: image.height * 24 / 100)
            guard let video = image.cropping(to: crop),
                let context = CGContext(data: nil, width: 48, height: 32, bitsPerComponent: 8, bytesPerRow: 48,
                    space: CGColorSpaceCreateDeviceGray(), bitmapInfo: CGImageAlphaInfo.none.rawValue),
                let data = context.data else { return false }
            context.draw(video, in: CGRect(x: 0, y: 0, width: 48, height: 32))
            let pixels = Array(UnsafeBufferPointer(start: data.assumingMemoryBound(to: UInt8.self), count: 48 * 32))
            if !previous.isEmpty {
                let different = zip(previous, pixels).filter { abs(Int($0.0) - Int($0.1)) > 10 }.count
                if different * 100 > pixels.count * 10 { changes += 1 }
            }
            previous = pixels
        }
        return changes >= 2
    } catch { return false }
}

func startPlayback(_ pid: pid_t, giligili: Bool) throws -> Bool {
    let app = try focusApp(pid)
    guard let window = appWindow(app) else { return false }
    if let control = find([window], depth: 18, { node in
        attr(node, kAXRoleAttribute) == kAXButtonRole && axName(node).contains {
            ["播放", "播放视频", "Play", "Play video"].contains($0) || $0.hasPrefix("继续播放")
        }
    }) { return click(control, pid: pid) }
    if giligili, let bounds = axBounds(window),
        find([window], depth: 18, { axName($0).contains { $0 == "暂停" || $0 == "无法播放" || $0 == "需要登录" || $0 == "游客不可播放" } }) == nil
    {
        clickPoint(CGPoint(x: bounds.minX + bounds.width * 0.43, y: bounds.minY + bounds.height * 0.43), pid: pid)
        return true
    }
    return false
}
