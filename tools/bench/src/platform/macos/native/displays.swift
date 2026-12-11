import AppKit
import CoreGraphics

struct Bounds: Encodable {
    let x_pt: CGFloat
    let y_pt: CGFloat
    let width_pt: CGFloat
    let height_pt: CGFloat

    init(_ rect: CGRect) {
        x_pt = rect.minX
        y_pt = rect.minY
        width_pt = rect.width
        height_pt = rect.height
    }
}

struct Pixels: Encodable {
    let width: Int
    let height: Int
}

struct Display: Encodable {
    let id: CGDirectDisplayID
    var index: Int = 0
    let name: String
    let main: Bool
    let backing_px: Pixels
    let bounds_pt: Bounds
    let work_area_pt: Bounds
    let fullscreen_safe_area_pt: Bounds?
    let scale: CGFloat
    let refresh_hz: Double?
    let max_refresh_hz: Int?
}

@main struct Probe {
    @MainActor static func main() throws {
        _ = NSApplication.shared
        let displays = NSScreen.screens.compactMap { screen -> Display? in
            guard let id = (screen.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber)?.uint32Value,
                CGDisplayIsActive(id) != 0, let mode = CGDisplayCopyDisplayMode(id)
            else { return nil }
            let frame = CGDisplayBounds(id)
            let usable = screen.visibleFrame
            let work = CGRect(x: frame.minX + usable.minX - screen.frame.minX,
                              y: frame.minY + screen.frame.maxY - usable.maxY,
                              width: usable.width, height: usable.height)
            let inset = screen.safeAreaInsets
            let safe = CGRect(x: frame.minX + inset.left, y: frame.minY + inset.top,
                              width: frame.width - inset.left - inset.right,
                              height: frame.height - inset.top - inset.bottom)
            return Display(id: id, name: screen.localizedName, main: id == CGMainDisplayID(),
                           backing_px: Pixels(width: mode.pixelWidth, height: mode.pixelHeight),
                           bounds_pt: Bounds(frame), work_area_pt: Bounds(work),
                           fullscreen_safe_area_pt: safe == frame ? nil : Bounds(safe),
                           scale: screen.backingScaleFactor,
                           refresh_hz: mode.refreshRate > 0 ? mode.refreshRate : nil,
                           max_refresh_hz: screen.maximumFramesPerSecond > 0 ? screen.maximumFramesPerSecond : nil)
        }.sorted { $0.main != $1.main ? $0.main : $0.id < $1.id }
        let indexed = displays.enumerated().map { index, display in
            var item = display
            item.index = index
            return item
        }
        print(String(decoding: try JSONEncoder().encode(indexed), as: UTF8.self))
    }
}
