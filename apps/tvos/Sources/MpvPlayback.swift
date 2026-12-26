import Metal
import QuartzCore
import Foundation

@MainActor
final class MpvPlayback {
    enum Phase: String, Equatable {
        case buffering
        case playing
        case paused
        case ended
        case failed
    }

    struct PollEvent: Equatable {
        let resized: Bool
    }

    private enum Lifecycle {
        case idle
        case running(handle: Int64, poll: Task<Void, Never>, seekRevision: Int64, inFlightSeek: Bool, paused: Bool)
        case closed
    }

    let layer = CAMetalLayer()
    private var lifecycle: Lifecycle = .idle
    private var sampledAt = CACurrentMediaTime()
    private var anchor: Int64 = 0
    private var rate = 100
    private var volume = 0
    private(set) var speed: Float = 1
    private(set) var phase: Phase = .buffering
    private(set) var size = CGSize.zero
    private(set) var duration: Int64 = 0
    private(set) var firstFrame = false
    private(set) var facts: [String: Any] = [:]

    var seeking: Bool {
        switch lifecycle {
        case .running(_, _, _, let inFlightSeek, _):
            return inFlightSeek
        case .idle, .closed:
            return false
        }
    }

    var playing: Bool {
        switch lifecycle {
        case .running(_, _, _, let inFlightSeek, let paused):
            return phase == .playing && !paused && !inFlightSeek
        case .idle, .closed:
            return false
        }
    }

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

    deinit {
        switch lifecycle {
        case .idle, .closed:
            break
        case .running(let handle, let poll, _, _, _):
            poll.cancel()
            let metal = layer
            Task { @MainActor [metal] in
                await Task.detached(priority: .userInitiated) { giligili_mpv_control(handle, 0, 0) }.value
                withExtendedLifetime(metal) {}
            }
        }
    }

    func start(source: GiliGiliVideoSource, server: GiliGiliMediaRelay, base: URL, candidate: Int,
               position: Int64, speed: Float, volume: Float, update: @escaping (PollEvent) -> Void) -> Bool {
        guard case .idle = lifecycle else { return false }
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
        let handle = String(decoding: data, as: UTF8.self).withCString { giligili_mpv_open(Int64(Int(bitPattern: pointer)), $0) }
        guard handle != 0 else { return false }
        let poll = Task { @MainActor [weak self] in
            while !Task.isCancelled {
                guard let self, case .running = self.lifecycle else { break }
                if let event = self.read() { update(event) }
                guard case .running(_, _, _, let inFlightSeek, _) = self.lifecycle else { break }
                try? await Task.sleep(nanoseconds: inFlightSeek || !self.firstFrame ? 16_000_000 :
                    self.playing ? 50_000_000 : 150_000_000)
            }
        }
        lifecycle = .running(handle: handle, poll: poll, seekRevision: 0, inFlightSeek: false, paused: true)
        return true
    }

    private func read() -> PollEvent? {
        guard case .running(let handle, let poll, let seekRevision, _, let paused) = lifecycle else { return nil }
        guard let raw = giligili_mpv_poll(handle) else { return nil }
        defer { giligili_mpv_free(raw) }
        let data = Data(bytes: raw, count: strlen(raw))
        guard let value = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              let rawPhase = value["phase"] as? String,
              let next = Phase(rawValue: rawPhase),
              next != .failed else {
            phase = .failed
            return PollEvent(resized: false)
        }
        guard (value["revision"] as? NSNumber)?.int64Value == seekRevision else { return nil }
        firstFrame = firstFrame || value["frame"] as? Bool == true
        lifecycle = .running(handle: handle, poll: poll, seekRevision: seekRevision, inFlightSeek: false, paused: paused)
        phase = next
        sampledAt = CACurrentMediaTime()
        anchor = (value["position"] as? NSNumber)?.int64Value ?? anchor
        duration = (value["duration"] as? NSNumber)?.int64Value ?? duration
        var didResize = false
        if let dimensions = value["size"] as? [Int], dimensions.count == 2 {
            let nextSize = CGSize(width: dimensions[0], height: dimensions[1])
            didResize = nextSize != size
            size = nextSize
        }
        facts = value.filter { !($0.value is NSNull) }
        return PollEvent(resized: didResize)
    }

    func apply(play: Bool, speed: Float, volume: Float) {
        guard case .running(let handle, let poll, let seekRevision, let inFlightSeek, var paused) = lifecycle else { return }
        let percent = Int((volume * 100).rounded())
        if percent != self.volume {
            self.volume = percent
            giligili_mpv_control(handle, 4, Int64(percent))
        }
        let nextRate = Int((speed * 100).rounded())
        if nextRate != self.rate || paused == play {
            anchor = position
            sampledAt = CACurrentMediaTime()
        }
        if nextRate != self.rate {
            self.speed = speed
            self.rate = nextRate
            giligili_mpv_control(handle, 3, Int64(nextRate))
        }
        if paused == play {
            paused = !play
            lifecycle = .running(handle: handle, poll: poll, seekRevision: seekRevision, inFlightSeek: inFlightSeek, paused: paused)
            giligili_mpv_control(handle, 1, paused ? 1 : 0)
        }
    }

    func seek(_ target: Int64) {
        guard case .running(let handle, let poll, let seekRevision, _, let paused) = lifecycle else { return }
        anchor = target
        lifecycle = .running(handle: handle, poll: poll, seekRevision: seekRevision + 1, inFlightSeek: true, paused: paused)
        giligili_mpv_control(handle, 2, target)
    }

    func close() {
        switch lifecycle {
        case .idle, .closed:
            lifecycle = .closed
            layer.removeFromSuperlayer()
        case .running(let handle, let poll, _, _, _):
            lifecycle = .closed
            poll.cancel()
            layer.removeFromSuperlayer()
            Task { @MainActor [layer] in
                await Task.detached(priority: .userInitiated) { giligili_mpv_control(handle, 0, 0) }.value
                withExtendedLifetime(layer) {}
            }
        }
    }
}
