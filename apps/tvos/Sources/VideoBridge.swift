import Foundation

@MainActor
@_cdecl("lab_video_new")
func makeVideo(_ id: UInt64) -> UnsafeMutableRawPointer {
    let view = LabVideoSurface { name, event in
        guard let bytes = try? JSONSerialization.data(withJSONObject: event) else { return }
        bytes.withUnsafeBytes { buffer in
            name.withCString {
                lab_video_event(id, $0, buffer.bindMemory(to: UInt8.self).baseAddress, buffer.count)
            }
        }
    }
    return Unmanaged.passRetained(view).toOpaque()
}

@MainActor
@_cdecl("lab_video_send")
func sendVideo(_ handle: UnsafeMutableRawPointer, _ bytes: UnsafePointer<UInt8>, _ count: Int) {
    let view = Unmanaged<LabVideoSurface>.fromOpaque(handle).takeUnretainedValue()
    guard let args = try? JSONSerialization.jsonObject(
        with: Data(bytes: bytes, count: count), options: []
    ) as? [Any], args.count == 3, let command = args[0] as? Bool,
          let name = args[1] as? String else { return }
    let value = args[2] is NSNull ? nil : args[2]
    if command { view.command(name, value: value) }
    else { view.setProp(name, value: value) }
}

@MainActor
@_cdecl("lab_video_release")
func releaseVideo(_ handle: UnsafeMutableRawPointer) {
    let view = Unmanaged<LabVideoSurface>.fromOpaque(handle).takeRetainedValue()
    view.dispose()
}
