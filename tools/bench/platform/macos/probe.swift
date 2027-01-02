import AppKit
import ApplicationServices
import Darwin
import Foundation
import ScreenCaptureKit
import Vision

typealias JSON = [String: Any]

struct Failure: LocalizedError {
    let message: String
    init(_ message: String) { self.message = message }
    var errorDescription: String? { message }
}

func optional<T>(_ value: T?) -> Any {
    if let value { return value }
    return NSNull()
}

func bounds(_ rect: CGRect) -> JSON {
    ["x_pt": rect.origin.x, "y_pt": rect.origin.y, "width_pt": rect.width, "height_pt": rect.height]
}

func point(_ data: JSON) throws -> CGPoint {
    guard let p = (data["point"] as? [NSNumber])?.map(\.doubleValue), p.count == 2 else { throw Failure("invalid point") }
    return CGPoint(x: p[0], y: p[1])
}

@MainActor
func displays() -> [JSON] {
    _ = NSApplication.shared
    let screens = NSScreen.screens.compactMap { screen -> (UInt32, NSScreen)? in
        guard let id = screen.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber,
              CGDisplayIsActive(id.uint32Value) != 0 else { return nil }
        return (id.uint32Value, screen)
    }.sorted { a, b in
        if a.0 == CGMainDisplayID() { return true }
        if b.0 == CGMainDisplayID() { return false }
        return a.0 < b.0
    }
    var result: [JSON] = []
    for (id, screen) in screens {
        guard let mode = CGDisplayCopyDisplayMode(id) else { continue }
        let frame = CGDisplayBounds(id)
        let visible = screen.visibleFrame
        let work = CGRect(x: frame.minX + visible.minX - screen.frame.minX,
                          y: frame.minY + screen.frame.maxY - visible.maxY,
                          width: visible.width, height: visible.height)
        var safe = frame
        var maxHz = 0
        if #available(macOS 12, *) {
            let inset = screen.safeAreaInsets
            safe = CGRect(x: frame.minX + inset.left, y: frame.minY + inset.top,
                          width: frame.width - inset.left - inset.right,
                          height: frame.height - inset.top - inset.bottom)
            maxHz = screen.maximumFramesPerSecond
        }
        var row: JSON = [
            "id": id, "index": result.count, "name": screen.localizedName, "main": id == CGMainDisplayID(),
            "physical_px": NSNull(), "backing_px": ["width": mode.pixelWidth, "height": mode.pixelHeight],
            "bounds_pt": bounds(frame), "work_area_pt": bounds(work), "scale": screen.backingScaleFactor,
            "refresh_hz": optional(mode.refreshRate > 0 ? mode.refreshRate : nil),
            "max_refresh_hz": optional(maxHz > 0 ? maxHz : nil)
        ]
        if safe != frame { row["fullscreen_safe_area_pt"] = bounds(safe) }
        result.append(row)
    }
    return result
}

func primary() -> Any {
    let id = CGMainDisplayID()
    guard let m = CGDisplayCopyDisplayMode(id), m.width > 0, m.height > 0 else { return NSNull() }
    return ["id": id, "width_px": m.pixelWidth, "height_px": m.pixelHeight,
            "logical_width": m.width, "logical_height": m.height,
            "scale": Double(m.pixelWidth) / Double(m.width),
            "refresh_hz": optional(m.refreshRate > 0 ? m.refreshRate : nil)] as JSON
}

func windows() throws -> [JSON] {
    guard let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], 0) as? [JSON]
    else { throw Failure("CoreGraphics window list unavailable; run from a logged-in macOS desktop session") }
    return list.compactMap { item -> JSON? in
        guard let pid = (item[kCGWindowOwnerPID as String] as? NSNumber)?.intValue,
              let id = (item[kCGWindowNumber as String] as? NSNumber)?.uint32Value,
              let level = (item[kCGWindowLayer as String] as? NSNumber)?.intValue,
              let raw = item[kCGWindowBounds as String] as? JSON,
              let rect = CGRect(dictionaryRepresentation: raw as CFDictionary) else { return nil }
        return ["pid": pid, "id": id, "level": level, "bounds": bounds(rect)]
    }
}

extension AXUIElement {
    func attribute(_ name: String) -> CFTypeRef? {
        var value: CFTypeRef?
        guard AXUIElementCopyAttributeValue(self, name as CFString, &value) == .success else { return nil }
        return value
    }

    func child(_ name: String) -> AXUIElement? {
        guard let value = attribute(name), CFGetTypeID(value) == AXUIElementGetTypeID() else { return nil }
        return (value as! AXUIElement)
    }

    func children(_ name: String) -> [AXUIElement] {
        attribute(name) as? [AXUIElement] ?? []
    }

    func set(_ name: String, _ value: CFTypeRef) -> Bool {
        AXUIElementSetAttributeValue(self, name as CFString, value) == .success
    }

    func rect() -> CGRect? {
        guard let pos = attribute("AXPosition"), let size = attribute("AXSize"),
              CFGetTypeID(pos) == AXValueGetTypeID(), CFGetTypeID(size) == AXValueGetTypeID() else { return nil }
        var frame = CGRect.zero
        guard AXValueGetValue(pos as! AXValue, .cgPoint, &frame.origin),
              AXValueGetValue(size as! AXValue, .cgSize, &frame.size) else { return nil }
        return frame
    }
}

@available(macOS 14, *)
final class Capture: @unchecked Sendable {
    let filter: SCContentFilter
    let size: CGSize
    let id: UInt32

    init?(_ pid: pid_t, _ id: UInt32) async throws {
        guard CGPreflightScreenCaptureAccess() else { return nil }
        let content = try await SCShareableContent.excludingDesktopWindows(true, onScreenWindowsOnly: true)
        guard let win = content.windows.first(where: { $0.windowID == id && $0.owningApplication?.processID == pid }) else { return nil }
        self.id = id
        filter = SCContentFilter(desktopIndependentWindow: win)
        size = win.frame.size
    }

    func snapshot(_ scale: CGFloat) async throws -> CGImage {
        let config = SCStreamConfiguration()
        config.width = Int(size.width * scale)
        config.height = Int(size.height * scale)
        config.showsCursor = false
        config.ignoreShadowsSingleWindow = true
        return try await SCScreenshotManager.captureImage(contentFilter: filter, configuration: config)
    }
}

func recognize(_ image: CGImage, _ clock: Bool) throws -> [JSON] {
    let request = VNRecognizeTextRequest()
    request.usesLanguageCorrection = false
    request.recognitionLanguages = clock ? ["en-US"] : ["zh-Hans", "en-US"]
    if clock {
        request.recognitionLevel = .fast
        request.regionOfInterest = CGRect(x: 0, y: 0.02, width: 0.75, height: 0.68)
    }
    try VNImageRequestHandler(cgImage: image, options: [:]).perform([request])
    return (request.results ?? []).compactMap { result -> JSON? in
        guard let text = result.topCandidates(1).first?.string else { return nil }
        return ["bounds": bounds(result.boundingBox), "text": text]
    }
}

func thumbnail(_ image: CGImage) -> [UInt8]? {
    let w = image.width, h = image.height
    let crop = CGRect(x: w * 24 / 100, y: h * 24 / 100, width: w * 31 / 100, height: h * 24 / 100)
    guard let video = image.cropping(to: crop),
          let ctx = CGContext(data: nil, width: 48, height: 32, bitsPerComponent: 8, bytesPerRow: 48,
                              space: CGColorSpaceCreateDeviceGray(), bitmapInfo: 0) else { return nil }
    ctx.draw(video, in: CGRect(x: 0, y: 0, width: 48, height: 32))
    guard let data = ctx.data else { return nil }
    return Array(UnsafeBufferPointer(start: data.assumingMemoryBound(to: UInt8.self), count: 48 * 32))
}

@available(macOS 14, *)
func motion(_ capture: Capture, _ scale: CGFloat) async throws -> Bool {
    let first = try await capture.snapshot(scale)
    guard var previous = thumbnail(first) else { return false }
    var changes = 0
    for _ in 0..<3 {
        try await Task.sleep(nanoseconds: 230_000_000)
        let image = try await capture.snapshot(scale)
        guard let pixels = thumbnail(image) else { return false }
        let count = zip(previous, pixels).filter { abs(Int($0.0) - Int($0.1)) > 10 }.count
        if count * 10 > pixels.count { changes += 1 }
        previous = pixels
    }
    return changes >= 2
}

@MainActor
final class WindowProbe {
    let pid: pid_t
    let root: AXUIElement
    var nodes: [AXUIElement] = []
    var capture: AnyObject?
    init(_ pid: pid_t) throws {
        guard pid > 0 else { throw Failure("invalid PID") }
        guard AXIsProcessTrusted() else { throw Failure("Accessibility permission is required") }
        _ = NSApplication.shared
        self.pid = pid
        root = AXUIElementCreateApplication(pid)
        AXUIElementSetMessagingTimeout(root, 0.4)
    }

    func mainWindow(_ standard: Bool = false) -> AXUIElement? {
        root.child("AXMainWindow") ?? root.children("AXWindows").first {
            !standard || ($0.attribute("AXSubrole") as? String) == "AXStandardWindow"
        }
    }

    func tree(_ data: JSON) -> JSON {
        let window = mainWindow(data["standard"] as? Bool == true)
        let full = window?.attribute("AXFullScreen") as? Bool ?? false
        let area = window?.rect()
        var result: JSON = ["fullscreen": full, "bounds": optional(area.map(bounds)), "exists": window != nil]
        nodes.removeAll()
        var rows: [JSON] = []
        if data["walk"] as? Bool == true {
            let roots = data["all"] as? Bool == true ? root.children("AXWindows") : [window].compactMap { $0 }
            let keys = ["AXRole", "AXSubrole", "AXTitle", "AXDescription", "AXValue", "AXHelp", "AXURL", "AXFocused"]
            for start in roots {
                var stack = [start]
                for _ in 0..<1800 {
                    guard let node = stack.popLast() else { break }
                    stack.append(contentsOf: node.children("AXChildren").reversed())
                    var values: CFArray?
                    guard AXUIElementCopyMultipleAttributeValues(node, keys as CFArray, [], &values) == .success,
                          let attrs = values as? [Any], attrs.count == keys.count else { continue }
                    var row: JSON = ["index": nodes.count, "bounds": optional(node.rect().map(bounds))]
                    for (key, value) in zip(keys, attrs) {
                        if let url = value as? URL { row[key] = url.path }
                        else if value is String || value is NSNumber { row[key] = value }
                    }
                    rows.append(row)
                    nodes.append(node)
                }
            }
        }
        result["nodes"] = rows
        return result
    }

    func post(_ event: CGEvent?) {
        guard let event else { return }
        if root.attribute("AXFrontmost") as? Bool == true { event.post(tap: .cghidEventTap) }
        else { event.postToPid(pid) }
    }

    func pointer(_ p: CGPoint, _ kind: CGEventType) {
        post(CGEvent(mouseEventSource: nil, mouseType: kind, mouseCursorPosition: p, mouseButton: .left))
    }

    func key(_ code: CGKeyCode, _ flags: CGEventFlags = [], _ text: [UniChar] = []) {
        for down in [true, false] {
            guard let event = CGEvent(keyboardEventSource: nil, virtualKey: code, keyDown: down) else { continue }
            event.flags = flags
            if !text.isEmpty { event.keyboardSetUnicodeString(stringLength: text.count, unicodeString: text) }
            post(event)
        }
    }

    func perform(_ data: JSON) async throws -> Any {
        let op = data["op"] as? String ?? ""
        let id = (data["window"] as? NSNumber)?.uint32Value ?? 0
        switch op {
        case "tree": return tree(data)
        case "focus":
            NSRunningApplication(processIdentifier: pid)?.activate(options: [])
            _ = root.set("AXFrontmost", kCFBooleanTrue)
            if data["enhanced"] as? Bool == true && root.attribute("AXEnhancedUserInterface") as? Bool != true {
                _ = root.set("AXEnhancedUserInterface", kCFBooleanTrue)
            }
        case "action", "edit", "focus-field":
            guard let i = data["index"] as? Int, nodes.indices.contains(i) else { throw Failure("invalid AX node") }
            let node = nodes[i]
            if op == "action" {
                let action = data["action"] as? String ?? "AXPress"
                return AXUIElementPerformAction(node, action as CFString) == .success
            }
            _ = node.set("AXFocused", kCFBooleanTrue)
            if op == "edit", let text = data["text"] as? String {
                let editor = root.child("AXFocusedUIElement") ?? node
                _ = editor.set("AXValue", text as CFString)
                return (editor.attribute("AXValue") as? String) == text || (node.attribute("AXValue") as? String) == text
            }
        case "resize", "reposition", "unfullscreen":
            guard let win = mainWindow(op != "unfullscreen") else { throw Failure("no AX main window") }
            if op == "unfullscreen" { return win.set("AXFullScreen", kCFBooleanFalse) }
            let p = try point(data)
            if op == "resize" {
                var size = CGSize(width: p.x, height: p.y)
                guard let value = AXValueCreate(.cgSize, &size) else { throw Failure("encode AXSize") }
                guard win.set("AXSize", value) else { throw Failure("AXSize failed") }
            } else {
                var origin = p
                guard let value = AXValueCreate(.cgPoint, &origin) else { throw Failure("encode AXPosition") }
                guard win.set("AXPosition", value) else { throw Failure("AXPosition failed") }
            }
        case "hover", "click", "scroll":
            let p = try point(data)
            if data["warp"] as? Bool == true && root.attribute("AXFrontmost") as? Bool == true { CGWarpMouseCursorPosition(p) }
            pointer(p, .mouseMoved)
            if op == "click" { pointer(p, .leftMouseDown); pointer(p, .leftMouseUp) }
            if op == "scroll" {
                let event = CGEvent(scrollWheelEvent2Source: nil, units: .pixel, wheelCount: 1, wheel1: -430, wheel2: 0, wheel3: 0)
                event?.location = p
                post(event)
            }
        case "replace":
            key(0, .maskCommand)
            for scalar in (data["text"] as? String ?? "").unicodeScalars { key(0, [], Array(String(scalar).utf16)) }
        case "enter": key(36)
        case "escape": key(53)
        case "toggle-info": key(34, .maskShift)
        case "vision-available":
            if #available(macOS 14, *) { return true }
            return false
        case "capture-info":
            guard #available(macOS 14, *), let source = try? await Capture(pid, id) else { return NSNull() }
            capture = source
            return ["width": source.size.width, "native": CGFloat(source.filter.pointPixelScale)]
        case "motion", "ocr":
            guard #available(macOS 14, *), let source = capture as? Capture, source.id == id,
                  let scale = (data["scale"] as? NSNumber)?.doubleValue, scale > 0 else { throw Failure("invalid capture") }
            if op == "motion" { return (try? await motion(source, CGFloat(scale))) ?? false }
            guard var image = try? await source.snapshot(CGFloat(scale)) else { return [] as [JSON] }
            if let crop = (data["crop"] as? [NSNumber])?.map(\.doubleValue), crop.count == 3 {
                let scale = Double(image.width) / crop[2]
                let area = CGRect(x: (crop[0] - 46) * scale, y: (crop[1] + 14) * scale, width: 92 * scale, height: 49 * scale)
                guard let tip = image.cropping(to: area) else { return [] as [JSON] }
                image = tip
            }
            return (try? recognize(image, data["clock"] as? Bool == true)) ?? []
        default: throw Failure("unknown window probe operation")
        }
        return NSNull()
    }
}

@main
struct Probe {
    @MainActor
    static func main() async {
        var app: WindowProbe?
        while let line = readLine() {
            do {
                guard let data = try JSONSerialization.jsonObject(with: Data(line.utf8)) as? JSON else { throw Failure("invalid request") }
                let pid = (data["pid"] as? NSNumber)?.int32Value ?? 0
                let result: Any
                switch data["command"] as? String {
                case "displays": result = displays()
                case "windows": result = try windows()
                case "primary-display": result = primary()
                case "screen-capture-access": result = CGPreflightScreenCaptureAccess()
                case "accessibility": result = AXIsProcessTrusted()
                case "cursor": result = optional(CGEvent(source: nil).map { [$0.location.x, $0.location.y] })
                case "move-cursor":
                    let p = try point(data)
                    let status = CGWarpMouseCursorPosition(p)
                    var posted = false
                    if status == .success && CGPreflightPostEventAccess(),
                       let e = CGEvent(mouseEventSource: nil, mouseType: .mouseMoved, mouseCursorPosition: p, mouseButton: .left) {
                        e.post(tap: .cghidEventTap)
                        posted = true
                    }
                    result = ["status": status.rawValue, "posted": posted] as JSON
                case "terminate": result = NSRunningApplication(processIdentifier: pid)?.terminate() ?? false
                case "check-background": result = NSRunningApplication(processIdentifier: pid)?.isActive != true
                case "host-clock-ns": result = clock_gettime_nsec_np(CLOCK_UPTIME_RAW)
                case "window-probe":
                    if app?.pid != pid { app = try WindowProbe(pid) }
                    guard let app else { throw Failure("invalid PID") }
                    result = try await app.perform(data)
                default: throw Failure("unknown probe command")
                }
                var output = try JSONSerialization.data(withJSONObject: result, options: [.fragmentsAllowed])
                output.append(10)
                FileHandle.standardOutput.write(output)
            } catch {
                FileHandle.standardError.write(Data((error.localizedDescription + "\n").utf8))
                exit(1)
            }
        }
    }
}
