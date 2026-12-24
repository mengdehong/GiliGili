import Foundation

@MainActor
@_cdecl("giligili_video_new")
func makeVideo(_ id: UInt64) -> UnsafeMutableRawPointer {
    let view = GiliGiliVideoSurface { name, event in
        guard let bytes = try? JSONSerialization.data(withJSONObject: event) else { return }
        bytes.withUnsafeBytes { buffer in
            name.withCString {
                giligili_video_event(id, $0, buffer.bindMemory(to: UInt8.self).baseAddress, buffer.count)
            }
        }
    }
    return Unmanaged.passRetained(view).toOpaque()
}

@MainActor
@_cdecl("giligili_video_send")
func sendVideo(_ handle: UnsafeMutableRawPointer, _ bytes: UnsafePointer<UInt8>, _ count: Int) {
    let view = Unmanaged<GiliGiliVideoSurface>.fromOpaque(handle).takeUnretainedValue()
    guard let args = try? JSONSerialization.jsonObject(
        with: Data(bytes: bytes, count: count), options: []
    ) as? [Any], args.count == 3, let command = args[0] as? Bool,
          let name = args[1] as? String else { return }
    let value = args[2] is NSNull ? nil : args[2]
    if command { view.command(name, value: value) }
    else { view.setProp(name, value: value) }
}

@MainActor
@_cdecl("giligili_video_release")
func releaseVideo(_ handle: UnsafeMutableRawPointer) {
    let view = Unmanaged<GiliGiliVideoSurface>.fromOpaque(handle).takeRetainedValue()
    view.dispose()
}
