import Metal
import QuartzCore
import Foundation

@MainActor
final class MpvPlayback {
    let layer = CAMetalLayer()
    private var handle: Int64 = 0
    private var polling: Task<Void, Never>?
    private var revision: Int64 = 0
    private var sampledAt = CACurrentMediaTime()
    private var anchor: Int64 = 0
    private var paused = true
    private var rate = 100
    private var volume = 0
    private(set) var speed: Float = 1
    private(set) var phase = "buffering"
    private(set) var size = CGSize.zero
    private(set) var duration: Int64 = 0
    private(set) var firstFrame = false
    private(set) var resized = false
    private(set) var seeking = false
    private(set) var facts: [String: Any] = [:]
    var playing: Bool { phase == "playing" && !paused && !seeking }
    var position: Int64 {
        guard playing else { return anchor }
        let elapsed = min(0.25, max(0, CACurrentMediaTime() - sampledAt))
        return anchor + Int64(elapsed * Double(speed) * 1000)
    }

    init?() {
        guard let device = MTLCreateSystemDefaultDevice() else { return nil }
        layer.device = device
        layer.isOpaque = true
    }

    func start(source: GiliGiliVideoSource, server: GiliGiliMediaRelay, base: URL, candidate: Int,
               position: Int64, speed: Float, volume: Float, update: @escaping () -> Void) -> Bool {
        let count = max(1, source.audio.count)
        anchor = position
        self.speed = speed
        rate = Int((speed * 100).rounded())
        self.volume = Int((volume * 100).rounded())
        var request: [String: Any] = [
            "primary": server.localURL(base: base, track: "video", index: candidate / count).absoluteString,
            "live": source.live, "agent": "GiliGili", "referer": "", "audioOnly": false,
            "paused": true, "position": position, "rate": rate, "volume": self.volume,
            "volumeGainDb": source.volumeGainDb
        ]
        if let buffer = source.buffer { request["buffer"] = buffer }
        if !source.audio.isEmpty {
            request["audio"] = server.localURL(base: base, track: "audio", index: candidate % count).absoluteString
        }
        guard let data = try? JSONSerialization.data(withJSONObject: request) else { return false }
        let pointer = Unmanaged.passUnretained(layer).toOpaque()
        handle = String(decoding: data, as: UTF8.self).withCString { giligili_mpv_open(Int64(Int(bitPattern: pointer)), $0) }
        guard handle != 0 else { return false }
        polling = Task { @MainActor [weak self] in
            while !Task.isCancelled {
                guard let self, self.handle != 0 else { break }
                if self.read() { update() }
                try? await Task.sleep(nanoseconds: self.seeking || !self.firstFrame ? 16_000_000 :
                    self.playing ? 50_000_000 : 150_000_000)
            }
        }
        return true
    }

    private func read() -> Bool {
        guard let raw = giligili_mpv_poll(handle) else { return false }
        defer { giligili_mpv_free(raw) }
        let data = Data(bytes: raw, count: strlen(raw))
        guard let value = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              let next = value["phase"] as? String, next != "failed" else {
            phase = "failed"
            return true
        }
        firstFrame = firstFrame || value["frame"] as? Bool == true
        guard (value["revision"] as? NSNumber)?.int64Value == revision else { return false }
        seeking = false
        phase = next
        sampledAt = CACurrentMediaTime()
        anchor = (value["position"] as? NSNumber)?.int64Value ?? anchor
        duration = (value["duration"] as? NSNumber)?.int64Value ?? duration
        resized = false
        if let dimensions = value["size"] as? [Int], dimensions.count == 2 {
            let nextSize = CGSize(width: dimensions[0], height: dimensions[1])
            resized = nextSize != size
            size = nextSize
        }
        facts = value.filter { !($0.value is NSNull) }
        return true
    }

    func apply(play: Bool, speed: Float, volume: Float) {
        let percent = Int((volume * 100).rounded())
        if percent != self.volume {
            self.volume = percent
            giligili_mpv_control(handle, 4, Int64(percent))
        }
        let rate = Int((speed * 100).rounded())
        if rate != self.rate || paused == play {
            anchor = position
            sampledAt = CACurrentMediaTime()
        }
        if rate != self.rate {
            self.speed = speed
            self.rate = rate
            giligili_mpv_control(handle, 3, Int64(rate))
        }
        if paused == play {
            paused = !play
            giligili_mpv_control(handle, 1, paused ? 1 : 0)
        }
    }

    func seek(_ target: Int64) {
        anchor = target
        seeking = true
        revision += 1
        giligili_mpv_control(handle, 2, target)
    }

    func close() {
        polling?.cancel()
        polling = nil
        layer.removeFromSuperlayer()
        let id = handle
        handle = 0
        guard id != 0 else { return }
        Task { @MainActor [layer] in
            await Task.detached(priority: .userInitiated) { giligili_mpv_control(id, 0, 0) }.value
            withExtendedLifetime(layer) {}
        }
    }
}
