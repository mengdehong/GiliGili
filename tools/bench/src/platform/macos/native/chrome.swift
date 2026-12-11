import AppKit
import ApplicationServices

struct ChromePageSnapshot: Encodable {
    let windowCount: Int
    let tabCount: Int
    let blank: Bool
    let home: Bool
    let signedIn: Bool?
    let observedNS: UInt64
}

private func chromeApp(_ pid: pid_t) throws -> AXUIElement {
    guard AXIsProcessTrusted() else { throw ProbeError("Accessibility permission is required") }
    let app = AXUIElementCreateApplication(pid)
    AXUIElementSetMessagingTimeout(app, 0.15)
    return app
}

private func chromeWebArea(_ window: AXUIElement) -> AXUIElement? {
    find([window], depth: 9) { attr($0, kAXRoleAttribute) == "AXWebArea" }
}

private func elementURL(_ node: AXUIElement) -> URL? {
    if let url = value(node, kAXURLAttribute) as? URL { return url }
    return attr(node, kAXURLAttribute).flatMap(URL.init(string:))
}

func chromePageSnapshot(_ pid: pid_t) throws -> ChromePageSnapshot {
    let app = try chromeApp(pid)
    let windows = (value(app, kAXWindowsAttribute) as? [AXUIElement] ?? [])
        .filter { attr($0, kAXSubroleAttribute) == kAXStandardWindowSubrole }
    guard let window = appWindow(app) else {
        return ChromePageSnapshot(windowCount: windows.count, tabCount: 0, blank: false, home: false, signedIn: nil, observedNS: timeNS())
    }
    func browserTabGroup(_ node: AXUIElement, depth: Int) -> AXUIElement? {
        let role = attr(node, kAXRoleAttribute)
        if role == kAXTabGroupRole { return node }
        if depth == 0 || role == "AXWebArea" { return nil }
        return children(node).lazy.compactMap { browserTabGroup($0, depth: depth - 1) }.first
    }
    let tabCount = browserTabGroup(window, depth: 10).map { group in
        let direct = value(group, kAXTabsAttribute) as? [AXUIElement] ?? []
        let tabs = direct.isEmpty ? visit([group], limit: 320) : direct
        return tabs.filter {
            let role = attr($0, kAXRoleAttribute)
            return role == kAXRadioButtonRole || role == "AXTab"
        }.count
    } ?? 0
    let web = chromeWebArea(window)
    let url = web.flatMap(elementURL)
    let blank = url?.absoluteString == "about:blank"
    guard let web, url?.scheme == "https", url?.host == "www.bilibili.com",
        (url?.path ?? "").isEmpty || url?.path == "/",
        let viewport = axBounds(web) ?? axBounds(window) else {
        return ChromePageSnapshot(windowCount: windows.count, tabCount: tabCount, blank: blank, home: false, signedIn: nil, observedNS: timeNS())
    }
    var video = false
    var signedIn: Bool?
    var observed = timeNS()
    var pending = [web]
    var index = 0
    while index < pending.count && index < 900 {
        let node = pending[index]
        index += 1
        if attr(node, kAXRoleAttribute) == "AXLink",
            let link = elementURL(node), let bounds = axBounds(node),
            !bounds.isEmpty, viewport.intersects(bounds) {
            if !video && link.host == "www.bilibili.com" && link.path.hasPrefix("/video/") {
                video = true
                observed = timeNS()
            }
            if link.host == "space.bilibili.com", bounds.midY < viewport.minY + 100,
                !link.path.trimmingCharacters(in: CharacterSet(charactersIn: "/")).isEmpty {
                signedIn = true
            }
        } else if signedIn == nil && attr(node, kAXRoleAttribute) == kAXButtonRole,
            let bounds = axBounds(node), bounds.midY < viewport.minY + 100,
            axName(node).contains("登录") {
            signedIn = false
        }
        if video && signedIn != nil { break }
        pending.append(contentsOf: children(node))
    }
    return ChromePageSnapshot(windowCount: windows.count, tabCount: tabCount, blank: false, home: video, signedIn: signedIn, observedNS: observed)
}

func openChromeTab(_ pid: pid_t, url: String) throws -> UInt64 {
    let app = try focusApp(pid)
    guard waitFor({ value(app, kAXFrontmostAttribute) as? Bool == true ? true : nil }) == true else {
        throw ProbeError("Chrome did not become active")
    }
    let before = try chromePageSnapshot(pid)
    guard before.windowCount == 1, before.tabCount == 1, before.blank else {
        throw ProbeError("resident Chrome baseline requires exactly one window with a single about:blank tab")
    }
    let t0 = timeNS()
    key(17, to: pid, flags: .maskCommand)
    guard waitFor({ (try? chromePageSnapshot(pid).tabCount) == 2 ? true : nil }) == true else {
        throw ProbeError("Chrome did not open a second tab")
    }
    key(37, to: pid, flags: .maskCommand)
    key(0, to: pid, text: url)
    key(36, to: pid)
    return t0
}
