import ApplicationServices
import AppKit
import ImageIO
import ScreenCaptureKit
import UniformTypeIdentifiers

func danmakuPlayer(_ pid: pid_t) throws -> (AXUIElement, CGRect)? {
    let app = try focusApp(pid)
    guard let window = appWindow(app), let bounds = axBounds(window) else { return nil }
    movePointer(CGPoint(x: bounds.midX, y: bounds.minY + bounds.height * 0.45), pid: pid)
    Thread.sleep(forTimeInterval: 0.12)
    return (window, bounds)
}

func danmakuToggleState(_ pid: pid_t) throws -> Bool? {
    guard let (window, _) = try danmakuPlayer(pid) else { return nil }
    for node in visit([window]) {
        let names = axName(node)
        if names.contains("关闭弹幕") { return true }
        if names.contains("开启弹幕") { return false }
    }
    return nil
}

func setDanmakuPlayback(_ pid: pid_t, playing: Bool) throws {
    guard let (window, _) = try danmakuPlayer(pid) else { throw ProbeError("player window not found") }
    let expected = playing ? "播放" : "暂停"
    let already = playing ? "暂停" : "播放"
    let nodes = visit([window]).filter { attr($0, kAXRoleAttribute) == kAXButtonRole }
    if let control = nodes.first(where: { axName($0).contains(expected) }), click(control, pid: pid) {
        return
    }
    if nodes.contains(where: { axName($0).contains(already) }) { return }
    throw ProbeError("GiliGili play/pause control not found")
}

func seekDanmakuPlayback(_ pid: pid_t, fraction: Double) throws {
    guard (0...1).contains(fraction), let (window, _) = try danmakuPlayer(pid),
          let slider = find([window], depth: 25, { node in
              attr(node, kAXRoleAttribute) == kAXSliderRole && axName(node).contains("播放进度")
          }), let bounds = axBounds(slider), bounds.width > 0
    else { throw ProbeError("GiliGili seek slider not found") }
    clickPoint(CGPoint(x: bounds.minX + bounds.width * fraction, y: bounds.midY), pid: pid)
}

@MainActor
func captureDanmakuEvidence(_ pid: pid_t, id: CGWindowID, destination: String) async throws {
    guard CGPreflightScreenCaptureAccess(), #available(macOS 14.0, *)
    else { throw ProbeError("window screenshot requires Screen Recording permission and macOS 14+") }
    let content = try await SCShareableContent.excludingDesktopWindows(true, onScreenWindowsOnly: true)
    guard let window = content.windows.first(where: { $0.windowID == id && $0.owningApplication?.processID == pid })
    else { throw ProbeError("target window is not shareable for the midpoint screenshot") }
    let filter = SCContentFilter(desktopIndependentWindow: window)
    let config = SCStreamConfiguration()
    config.width = Int(window.frame.width * CGFloat(filter.pointPixelScale))
    config.height = Int(window.frame.height * CGFloat(filter.pointPixelScale))
    config.ignoreShadowsSingleWindow = true
    config.showsCursor = false
    let image = try await SCScreenshotManager.captureImage(contentFilter: filter, configuration: config)
    guard let output = CGImageDestinationCreateWithURL(URL(fileURLWithPath: destination) as CFURL,
        UTType.png.identifier as CFString, 1, nil) else { throw ProbeError("create midpoint PNG") }
    CGImageDestinationAddImage(output, image, nil)
    guard CGImageDestinationFinalize(output) else { throw ProbeError("write midpoint PNG") }
}
