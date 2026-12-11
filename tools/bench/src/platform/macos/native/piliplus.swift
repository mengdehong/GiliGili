import AppKit
import ApplicationServices

private func lines(_ node: AXUIElement) -> [Substring] {
    axName(node).flatMap { $0.split(whereSeparator: \.isNewline) }
        .map { $0.trimmingCharacters(in: .whitespaces)[...] }
}

private func nodes(_ app: AXUIElement) -> [AXUIElement] {
    guard let window = appWindow(app), let bounds = axBounds(window) else { return [] }
    return visit([window]).filter {
        guard let rect = axBounds($0) else { return false }
        return rect.width > 1 && rect.height > 1 && bounds.intersects(rect)
    }
}

private func named(_ app: AXUIElement, _ name: String) -> AXUIElement? {
    nodes(app).first { lines($0).contains(name[...]) }
}

private func enablePiliPlusSemantics(_ app: AXUIElement) {
    let key = "AXEnhancedUserInterface"
    if value(app, key) as? Bool != true {
        _ = AXUIElementSetAttributeValue(app, key as CFString, kCFBooleanTrue)
    }
}

private func focusPiliPlus(_ pid: pid_t) throws -> AXUIElement {
    let app = try focusApp(pid)
    enablePiliPlusSemantics(app)
    return app
}

@MainActor
func openPiliPlusVideo(_ pid: pid_t, address: String) async throws {
    let app = try focusPiliPlus(pid)
    func editor() -> AXUIElement? {
        nodes(app).first { attr($0, kAXRoleAttribute) == kAXTextFieldRole }
    }
    if editor() == nil {
        guard let search = waitFor({
            nodes(app).first { node in
                lines(node).contains("搜索") && attr(node, kAXRoleAttribute) == kAXButtonRole
            } ?? named(app, "搜索")
        }) else {
            throw ProbeError("PiliPlus search control is not visible in AX; use --guided")
        }
        _ = click(search, pid: pid)
    }
    guard let field = waitFor(editor) else {
        throw ProbeError("PiliPlus search field did not open; use --guided")
    }
    if value(field, kAXFocusedAttribute) as? Bool != true {
        _ = click(field, pid: pid)
        _ = AXUIElementSetAttributeValue(field, kAXFocusedAttribute as CFString, kCFBooleanTrue)
    }
    key(0, to: pid, flags: .maskCommand)
    for character in address { key(0, to: pid, text: String(character)) }
    guard waitFor({
        editor().flatMap { attr($0, kAXValueAttribute) == address ? true : nil }
    }) == true else {
        throw ProbeError("PiliPlus search did not accept the exact video URL; use --guided")
    }
    key(36, to: pid)
}

func piliPlusSession(_ pid: pid_t) -> String? {
    guard AXIsProcessTrusted() else { return nil }
    let app = AXUIElementCreateApplication(pid)
    AXUIElementSetMessagingTimeout(app, 0.3)
    enablePiliPlusSemantics(app)
    guard let visible = waitFor({
        let current = nodes(app)
        return current.contains { lines($0).contains("我的") || lines($0).contains("点击登录") } ? current : nil
    }) else { return nil }
    if visible.contains(where: { lines($0).contains("点击登录") }) { return "guest" }
    let avatar = visible.first { node in
        guard lines(node).contains("我的"), let rect = axBounds(node) else { return false }
        return (24...56).contains(rect.width) && (24...56).contains(rect.height)
    }
    switch avatar.flatMap({ attr($0, kAXRoleAttribute) }) {
    case kAXImageRole: return "signed_in"
    case kAXButtonRole: return "guest"
    default: return nil
    }
}

private func revealControls(_ app: AXUIElement, pid: pid_t, warp: Bool = false) -> Bool {
    guard let window = appWindow(app), let bounds = axBounds(window) else { return false }
    for (x, y) in [(0.31, 0.28), (0.36, 0.31)] {
        let point = CGPoint(x: bounds.minX + bounds.width * x, y: bounds.minY + bounds.height * y)
        if warp, NSRunningApplication(processIdentifier: pid)?.isActive == true {
            _ = CGWarpMouseCursorPosition(point)
        }
        movePointer(point, pid: pid)
        Thread.sleep(forTimeInterval: 0.05)
    }
    return true
}

func startPiliPlusPlayback(_ pid: pid_t) throws -> Bool {
    let app = try focusPiliPlus(pid)
    guard let window = appWindow(app), let bounds = axBounds(window) else { return false }
    let visible = nodes(app)
    let playLabels: [Substring] = ["播放", "立即播放", "继续播放"]
    if let button = visible.first(where: {
        attr($0, kAXRoleAttribute) == kAXButtonRole && lines($0).contains(where: playLabels.contains)
    }) { return click(button, pid: pid) }
    guard let cover = visible.first(where: { node in
        guard attr(node, kAXRoleAttribute) == kAXImageRole, lines(node).contains("播放"),
            let rect = axBounds(node) else { return false }
        return rect.minX < bounds.minX + bounds.width * 0.2
            && rect.minY < bounds.minY + bounds.height * 0.2
            && rect.width >= bounds.width * 0.5 && rect.height >= bounds.height * 0.3
    }) else { return false }
    if press(cover) == .success { return true }
    clickPoint(CGPoint(x: bounds.minX + bounds.width * 0.33, y: bounds.minY + bounds.height * 0.29), pid: pid)
    return true
}

@MainActor
func piliPlusPosition(_ pid: pid_t) async throws -> Double? {
    let app = try focusPiliPlus(pid)
    guard revealControls(app, pid: pid, warp: true) else { return nil }
    try await Task.sleep(for: .milliseconds(180))
    for node in nodes(app) {
        let labels = lines(node)
        guard let position = labels.first(where: { $0.hasPrefix("position:") }),
            let duration = labels.first(where: { $0.hasPrefix("duration:") }),
            let now = seconds(position.dropFirst("position:".count)),
            let end = seconds(duration.dropFirst("duration:".count)), end > 0, now <= end
        else { continue }
        return now
    }
    return nil
}

struct PiliPlusVideoInfo: Encodable {
    let width: Int
    let height: Int
    let quality: Int?
    let codec: String?
    let hardware_decoder: String?
}

private func qualityCode(_ labels: [Substring]) -> Int? {
    let formats = [
        ("HDRVIVID", 129), ("8K", 127), ("杜比", 126), ("HDR", 125), ("4K", 120),
        ("1080P60", 116), ("1080P高码率", 112), ("1080P+", 112), ("智能修复", 100), ("1080P", 80),
        ("720P60", 74), ("720P", 64), ("480P", 32), ("360P", 16), ("240P", 6),
    ]
    for label in labels {
        let text = label.replacingOccurrences(of: "当前画质", with: "")
            .filter { !$0.isWhitespace }.uppercased()
        if let format = formats.first(where: { text.hasPrefix($0.0) }) { return format.1 }
    }
    return nil
}

private func playerSettings(_ app: AXUIElement) -> AXUIElement? {
    if let button = named(app, "更多设置") { return button }
    guard let window = appWindow(app), let bounds = axBounds(window) else { return nil }
    let header = nodes(app).compactMap { node -> (AXUIElement, CGRect)? in
        guard attr(node, kAXRoleAttribute) == kAXButtonRole,
            let rect = axBounds(node), (39...45).contains(rect.width), (31...37).contains(rect.height),
            rect.midY < bounds.minY + 100 else { return nil }
        return (node, rect)
    }
    guard let leading = header.min(by: { $0.1.minX < $1.1.minX }),
        leading.1.minX < bounds.minX + 60 else { return nil }
    let row = header.filter { abs($0.1.midY - leading.1.midY) <= 6 }
    guard row.count >= 4 else { return nil }
    return row.max(by: { $0.1.maxX < $1.1.maxX })?.0
}

@MainActor
func piliPlusVideoInfo(_ pid: pid_t, id: CGWindowID) async throws -> PiliPlusVideoInfo {
    let app = try focusPiliPlus(pid)
    var settings: AXUIElement?
    for attempt in 0..<4 {
        guard revealControls(app, pid: pid, warp: attempt > 0) else { throw ProbeError("PiliPlus player window is not visible") }
        try await Task.sleep(for: .milliseconds(350))
        settings = playerSettings(app)
        if settings != nil { break }
    }
    guard let settings else { throw ProbeError("PiliPlus player settings button is not visible in AX") }
    let qualityLabel = named(app, "画质") ?? nodes(app).first { node in
        let role = attr(node, kAXRoleAttribute)
        return (role == kAXButtonRole || role == kAXPopUpButtonRole) && qualityCode(lines(node)) != nil
    }
    var quality = qualityLabel.flatMap { qualityCode(lines($0)) }
    _ = click(settings, pid: pid)
    var panelOpen = false
    defer { if panelOpen { key(53, to: pid) } }
    try await Task.sleep(for: .milliseconds(420))
    let entries: Set<Substring> = ["选择画质", "播放顺序", "加载字幕", "CDN 设置", "播放信息"]
    guard waitFor({ nodes(app).contains { !entries.isDisjoint(with: lines($0)) } ? true : nil }) == true else {
        throw ProbeError("PiliPlus player settings did not open")
    }
    panelOpen = true
    var detailsOpen = false
    for _ in 0..<5 {
        let visible = nodes(app)
        if quality == nil {
            quality = qualityCode(visible.flatMap(lines).filter { $0.hasPrefix("当前画质 ") })
        }
        guard let window = appWindow(app), let bounds = axBounds(window) else { break }
        if let info = visit([window]).first(where: {
            attr($0, kAXRoleAttribute) == kAXButtonRole && lines($0).contains("播放信息")
        }) {
            if (axBounds(info)?.height ?? 0) > 1 {
                _ = click(info, pid: pid)
            } else {
                _ = press(info)
            }
            try await Task.sleep(for: .milliseconds(420))
            if named(app, "Resolution") != nil || named(app, "确定") != nil {
                detailsOpen = true
                break
            }
        }
        let pane = visible.first { node in
            guard let rect = axBounds(node), rect.minX >= bounds.midX, rect.height > bounds.height / 2 else { return false }
            let role = attr(node, kAXRoleAttribute)
            return role == kAXScrollAreaRole || role == kAXListRole
        }
        if pane.map({ AXUIElementPerformAction($0, "AXScrollDownByPage" as CFString) }) != .success {
            let point = CGPoint(x: bounds.minX + bounds.width * 0.81, y: bounds.midY)
            if NSRunningApplication(processIdentifier: pid)?.isActive == true {
                _ = CGWarpMouseCursorPosition(point)
            }
            let event = CGEvent(scrollWheelEvent2Source: nil, units: .pixel, wheelCount: 1, wheel1: -430, wheel2: 0, wheel3: 0)
            event?.location = point
            postPointer(event, pid: pid)
        }
        try await Task.sleep(for: .milliseconds(240))
    }
    guard detailsOpen else {
        throw ProbeError("PiliPlus playback information is not accessible")
    }
    let visible = nodes(app)
    let resolution = visible.first { lines($0).contains("Resolution") }
        .flatMap { node in lines(node).compactMap { NativeVideoSize(String($0)) }.first }
    let rows = visible.flatMap { node -> [(CGRect, String)] in
        guard let bounds = axBounds(node), bounds.height < 100 else { return [] }
        return axName(node).map { (bounds, $0) }
    }
    let visual = await visualTextRows(pid, id: id)
    let size = resolution ?? videoSize(rows, labels: ["Resolution"]) ?? videoSize(visual, labels: ["Resolution"])
    let (codec, hardware) = decoderLabels((rows + visual).map(\.1))
    guard let close = named(app, "确定"), click(close, pid: pid) else {
        throw ProbeError("PiliPlus playback information could not be dismissed")
    }
    panelOpen = false
    guard let size else { throw ProbeError("PiliPlus player did not expose decoded dimensions") }
    return PiliPlusVideoInfo(width: size.width, height: size.height, quality: quality, codec: codec, hardware_decoder: hardware)
}

private func offlineEpisode(_ app: AXUIElement, part: String, excluding: AXUIElement? = nil) -> AXUIElement? {
    guard let window = appWindow(app), let bounds = axBounds(window) else { return nil }
    return nodes(app).first { node in
        (excluding.map { !CFEqual(node, $0) } ?? true) && lines(node).contains(part[...])
            && (axBounds(node)?.midY ?? 0) > bounds.minY + 75
    }
}

func preparePiliPlusOffline(_ pid: pid_t, title: String, part: String) throws {
    let app = try focusPiliPlus(pid)
    func offline() -> AXUIElement? { named(app, "离线缓存") }
    func libraryEntry() -> AXUIElement? { offline() ?? named(app, "我的") }
    let firstEntry = waitFor(libraryEntry)
    if firstEntry == nil { _ = try focusPiliPlus(pid) }
    guard let entry = firstEntry ?? waitFor(libraryEntry) else {
        throw ProbeError("PiliPlus offline library entry is not visible in AX")
    }
    if !lines(entry).contains("离线缓存") {
        guard click(entry, pid: pid) else { throw ProbeError("could not open PiliPlus account menu") }
    }
    guard let library = waitFor(offline), click(library, pid: pid) else {
        throw ProbeError("could not open PiliPlus offline library")
    }
    guard let item = waitFor({
        nodes(app).first { lines($0).contains(title[...]) }
    }) else {
        throw ProbeError("verified media title is not visible in PiliPlus offline library")
    }
    guard click(item, pid: pid) else { throw ProbeError("could not open PiliPlus cache entry") }
    guard waitFor({ offlineEpisode(app, part: part, excluding: item) }) != nil else {
        throw ProbeError("verified episode is not visible in PiliPlus cache entry")
    }
}

func playPiliPlusOffline(_ pid: pid_t, part: String) throws -> UInt64 {
    let app = try focusPiliPlus(pid)
    guard let episode = waitFor({ offlineEpisode(app, part: part) }) else {
        throw ProbeError("verified episode is not visible in the prepared PiliPlus cache entry")
    }
    let t0 = timeNS()
    guard click(episode, pid: pid) else { throw ProbeError("could not play PiliPlus offline episode") }
    return t0
}

func openPiliPlusOffline(_ pid: pid_t, title: String, part: String) throws -> UInt64 {
    try preparePiliPlusOffline(pid, title: title, part: part)
    return try playPiliPlusOffline(pid, part: part)
}
