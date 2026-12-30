import Metal
import QuartzCore
import UIKit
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

    static let audioDelayMinMs = -2000
    static let audioDelayMaxMs = 2000

    static func clampAudioDelayMs(_ ms: Int) -> Int {
        min(audioDelayMaxMs, max(audioDelayMinMs, ms))
    }

    let layer = CAMetalLayer()
    private var lifecycle: Lifecycle = .idle
    private var sampledAt = CACurrentMediaTime()
    private var anchor: Int64 = 0
    private var rate = 100
    private var volume = 0
    private var audioDelayMs = 0
    private(set) var speed: Float = 1
    private(set) var phase: Phase = .buffering
    private(set) var size = CGSize.zero
    private(set) var duration: Int64 = 0
    private(set) var firstFrame = false
    private(set) var seekable = true
    private(set) var facts: [String: Any] = [:]
    private var audioOnly = false
    private var hdrDisabled = false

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

    var reportedPosition: Int64 { anchor }

    var position: Int64 {
        guard playing else { return anchor }
        let elapsed = min(0.25, max(0, CACurrentMediaTime() - sampledAt))
        return anchor + Int64(elapsed * Double(speed) * 1000)
    }

    init?(audioOnly: Bool = false) {
        self.audioOnly = audioOnly
        if !audioOnly {
            guard let device = MTLCreateSystemDefaultDevice() else { return nil }
            layer.device = device
            layer.isOpaque = true
        }
    }

    private func setEDR(_ enabled: Bool) {
        #if os(iOS)
        if #available(iOS 16.0, *) {
            if layer.wantsExtendedDynamicRangeContent != enabled {
                layer.wantsExtendedDynamicRangeContent = enabled
            }
        }
        #else
        _ = enabled
        #endif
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

    func start(source: GiliGiliVideoSource, server: GiliGiliMediaRelay?, base: URL?, candidate: Int,
               position: Int64, speed: Float, volume: Float, audioDelayMs: Int = 0,
               update: @escaping (PollEvent) -> Void) -> Bool {
        guard case .idle = lifecycle else { return false }
        let count = max(1, source.audio.count)
        anchor = position
        self.speed = speed
        rate = Int((speed * 100).rounded())
        self.volume = Int((volume * 100).rounded())
        self.audioDelayMs = Self.clampAudioDelayMs(audioDelayMs)
        self.audioOnly = source.audioOnly
        self.hdrDisabled = source.hdr.isDisabled
        let wantsEDR = !source.audioOnly && !hdrDisabled && (
            source.hdr.isExplicitlyEnabled
            || source.videoRange?.lowercased() == "pq"
            || source.videoRange?.lowercased() == "hlg"
            || source.videoRange?.lowercased() == "hdr10"
            || source.videoRange?.lowercased() == "dv"
        )
        setEDR(wantsEDR)
        var request: [String: Any] = [
            "live": source.live, "agent": "GiliGili", "referer": "", "audioOnly": source.audioOnly,
            "paused": true, "position": position, "rate": rate, "volume": self.volume,
            "volumeGainDb": source.volumeGainDb, "audioDelayMs": self.audioDelayMs
        ]
        if source.local {
            let root = source.localRoot.resolvingSymlinksInPath().standardizedFileURL
            request["root"] = root.path
            if source.audioOnly {
                guard let first = source.audio.first,
                      let verified = try? GiliGiliVideoSource.verifiedLocalFile(first, root: source.localRoot) else {
                    return false
                }
                request["primary"] = verified.path
            } else if !source.segments.isEmpty {
                var items: [[Any]] = []
                items.reserveCapacity(source.segments.count)
                for segment in source.segments {
                    guard let verified = try? GiliGiliVideoSource.verifiedLocalFile(segment.url, root: source.localRoot) else {
                        return false
                    }
                    items.append([verified.path, segment.durationMs])
                }
                guard let firstPath = items.first?.first as? String else { return false }
                request["primary"] = firstPath
                request["segments"] = items
            } else {
                let videoIndex = candidate / count
                guard source.video.indices.contains(videoIndex),
                      let verifiedVideo = try? GiliGiliVideoSource.verifiedLocalFile(source.video[videoIndex], root: source.localRoot) else {
                    return false
                }
                request["primary"] = verifiedVideo.path
                if !source.audio.isEmpty {
                    let audioIndex = candidate % count
                    guard source.audio.indices.contains(audioIndex),
                          let verifiedAudio = try? GiliGiliVideoSource.verifiedLocalFile(source.audio[audioIndex], root: source.localRoot) else {
                        return false
                    }
                    request["audio"] = verifiedAudio.path
                }
            }
        } else {
            guard let server, let base else { return false }
            if source.audioOnly && !source.live {
                guard source.audio.indices.contains(candidate) else { return false }
                request["primary"] = server.localURL(base: base, track: "audio", index: candidate).absoluteString
            } else {
                request["primary"] = server.localURL(base: base, track: "video", index: candidate / count).absoluteString
                if !source.audio.isEmpty {
                    request["audio"] = server.localURL(base: base, track: "audio", index: candidate % count).absoluteString
                }
            }
        }
        if let buffer = source.buffer { request["buffer"] = buffer }
        if let hardware = source.hardware { request["hardware"] = hardware }
        if let superResolution = source.superResolution {
            request["superResolution"] = superResolution
            if superResolution.lowercased() != "off" {
                let caches = FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask)[0]
                let shaderDir = caches.appendingPathComponent("giligili/shaders", isDirectory: true)
                try? FileManager.default.createDirectory(at: shaderDir, withIntermediateDirectories: true)
                request["shaderDir"] = shaderDir.path
            }
        }
        if let hdrValue = source.hdr.jsonValue { request["hdr"] = hdrValue }
        if source.hdrContent { request["hdrContent"] = true }
        if let sourceHeight = source.sourceHeight { request["sourceHeight"] = sourceHeight }
        if let sourceFps = source.sourceFps { request["sourceFps"] = sourceFps }
        if !source.audioOnly {
            let width = Int(layer.drawableSize.width.rounded())
            let height = Int(layer.drawableSize.height.rounded())
            if width > 0 && height > 0 {
                request["surfaceSize"] = [width, height]
            }
        }
        guard let data = try? JSONSerialization.data(withJSONObject: request) else { return false }
        let layerHandle: Int64
        if source.audioOnly {
            layerHandle = 0
        } else {
            let pointer = Unmanaged.passUnretained(layer).toOpaque()
            layerHandle = Int64(Int(bitPattern: pointer))
        }
        let handle = String(decoding: data, as: UTF8.self).withCString { giligili_mpv_open(layerHandle, $0) }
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
        if let canSeek = value["seekable"] as? Bool { seekable = canSeek }
        var didResize = false
        if let dimensions = value["size"] as? [Int], dimensions.count == 2 {
            let nextSize = CGSize(width: dimensions[0], height: dimensions[1])
            didResize = nextSize != size
            size = nextSize
        }
        facts = value.filter { !($0.value is NSNull) }
        if !audioOnly && !hdrDisabled, let range = facts["range"] as? String {
            let isHdr = range == "pq" || range == "hlg" || range == "dv"
            if isHdr { setEDR(true) }
        }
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

    func setAudioDelay(ms: Int) {
        let clamped = Self.clampAudioDelayMs(ms)
        guard clamped != audioDelayMs else { return }
        audioDelayMs = clamped
        guard case .running(let handle, _, _, _, _) = lifecycle else { return }
        giligili_mpv_control(handle, 5, Int64(clamped))
    }

    func resize(width: Int, height: Int) {
        guard width > 0, height > 0, case .running(let handle, _, _, _, _) = lifecycle else { return }
        let packed = (Int64(width) << 32) | (Int64(height) & 0xffff_ffff)
        giligili_mpv_control(handle, 6, packed)
    }

    #if os(iOS)
    func captureImage(in view: UIView) -> UIImage? {
        guard !audioOnly, firstFrame, !view.bounds.isEmpty else { return nil }
        let format = UIGraphicsImageRendererFormat()
        format.scale = view.traitCollection.displayScale > 0 ? view.traitCollection.displayScale : 1
        format.opaque = true
        let renderer = UIGraphicsImageRenderer(bounds: view.bounds, format: format)
        return renderer.image { context in
            if !view.drawHierarchy(in: view.bounds, afterScreenUpdates: false) {
                layer.render(in: context.cgContext)
            }
        }
    }
    #endif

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
