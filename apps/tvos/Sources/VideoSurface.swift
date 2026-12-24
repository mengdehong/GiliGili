import UIKit
@preconcurrency import AVFoundation
import Foundation

@MainActor
final class GiliGiliVideoSurface: UIView {
    private let videoLayer = AVPlayerLayer(player: nil)
    private var pictureFit: UInt32 = 0
    private var pictureTransform = CGAffineTransform.identity
    private let emitEvent: (String, [String: Any]) -> Void
    private var source: GiliGiliVideoSource?
    private var player: AVPlayer?
    private var mpv: MpvPlayback?
    private var useAVPlayer = false
    private var hasPlayer: Bool { mpv != nil || player != nil }
    private var playing: Bool { mpv?.playing ?? (player?.timeControlStatus == .playing) }
    private let overlay = GiliGiliVideoOverlay(frame: .zero)
    private var showDanmaku = true
    private var showSubtitles = true
    private var relay: GiliGiliMediaRelay?
    private var assets: [AVURLAsset] = []
    private var preparation: Task<Void, Never>?
    private var observations: [NSKeyValueObservation] = []
    private var notifications: [NSObjectProtocol] = []
    private var itemNotifications: [NSObjectProtocol] = []
    private var watchdog: Task<Void, Never>?
    private var stallWatchdog: Task<Void, Never>?
    private var seekRevision = 0
    private var pendingSeek = false
    private var progress: Any?
    private var generation = 0
    private var candidate = 0
    private var retries = 0
    private var openingTrack: MediaTrack?
    private var indexedDuration: Double?
    private var fallbackComposition = false
    private var attempted: Set<Int> = []
    private var position: Int64 = 0
    private var duration: Int64 = 0
    private var desiredPlaying = false
    private var ended = false
    #if GILIGILI_TESTS
    private var loggedAnimating = false
    #endif
    private var firstFrame = false
    private var firstFrameMs: Int64 = -1
    private var openedAt: TimeInterval = 0
    private var speed: Float = 1
    private var heldSpeed: Float?
    private var volume: Float = 1
    private var muted = false
    private var disposed = false
    private var foreground = UIApplication.shared.applicationState == .active
    private var failure: String?
    private var errorCategory = ""

    init(emit: @escaping (String, [String: Any]) -> Void) {
        emitEvent = emit
        super.init(frame: .zero)
        backgroundColor = .black
        clipsToBounds = true
        videoLayer.videoGravity = .resize
        layer.addSublayer(videoLayer)
        addSubview(overlay)
        overlay.captionBounds = { [weak self] in self?.emitEvent("captionBounds", $0) }
        let center = NotificationCenter.default
        notifications.append(center.addObserver(forName: UIApplication.willResignActiveNotification, object: nil, queue: .main) { [weak self] _ in
            Task { @MainActor in self?.suspend() }
        })
        notifications.append(center.addObserver(forName: UIApplication.didEnterBackgroundNotification, object: nil, queue: .main) { [weak self] _ in
            Task { @MainActor in self?.suspend() }
        })
        notifications.append(center.addObserver(forName: UIApplication.didBecomeActiveNotification, object: nil, queue: .main) { [weak self] _ in
            Task { @MainActor in
                guard let self, !self.disposed else { return }
                self.foreground = true
                self.open()
            }
        })
        notifications.append(center.addObserver(forName: AVAudioSession.interruptionNotification, object: nil, queue: .main) { [weak self] note in
            let began = (note.userInfo?[AVAudioSessionInterruptionTypeKey] as? NSNumber)?.uintValue == AVAudioSession.InterruptionType.began.rawValue
            if began { Task { @MainActor in self?.pause() } }
        })
        notifications.append(center.addObserver(forName: AVAudioSession.routeChangeNotification, object: nil, queue: .main) { [weak self] note in
            let lost = (note.userInfo?[AVAudioSessionRouteChangeReasonKey] as? NSNumber)?.uintValue == AVAudioSession.RouteChangeReason.oldDeviceUnavailable.rawValue
            if lost {
                Task { @MainActor in
                    guard let self, self.source?.pauseOnDisconnect == true else { return }
                    self.pause()
                }
            }
        })
        notifications.append(center.addObserver(forName: AVAudioSession.mediaServicesWereResetNotification, object: nil, queue: .main) { [weak self] _ in
            Task { @MainActor in
                guard let self, !self.disposed else { return }
                self.desiredPlaying = false
                self.releasePlayback()
                self.open()
            }
        })
        notifications.append(center.addObserver(forName: UIApplication.didReceiveMemoryWarningNotification, object: nil, queue: .main) { [weak self] _ in
            Task { @MainActor in
                guard let self, !self.disposed else { return }
                self.desiredPlaying = false
                self.releasePlayback()
                self.reportFailure("memory", "内存不足，播放已暂停，请重试。")
            }
        })
    }

    required init?(coder: NSCoder) { nil }

    deinit {
        for observer in notifications + itemNotifications { NotificationCenter.default.removeObserver(observer) }
        if let mpv { Task { @MainActor in mpv.close() } }
        preparation?.cancel()
        watchdog?.cancel()
        stallWatchdog?.cancel()
        relay?.stop()
    }

    override func didMoveToWindow() {
        super.didMoveToWindow()
        if window == nil { releasePlayback() } else { open(); updateOverlay() }
    }

    override var isHidden: Bool { didSet { updateOverlay() } }

    override func layoutSubviews() {
        super.layoutSubviews()
        let scale = max(1, traitCollection.displayScale)
        func pixels(_ n: CGFloat) -> UInt32 {
            guard n.isFinite, n > 0, n <= 32768 else { return 0 }
            return UInt32(n.rounded())
        }
        var sourceSize = mpv?.size ?? player?.currentItem?.presentationSize ?? .zero
        if mpv != nil && sourceSize == .zero { sourceSize = CGSize(width: 16, height: 9) }
        let swapsAxes = pictureTransform.a == 0
        let size = giligili_picture_size(pictureFit, pixels(bounds.width * scale), pixels(bounds.height * scale),
                                    pixels(swapsAxes ? sourceSize.height : sourceSize.width),
                                    pixels(swapsAxes ? sourceSize.width : sourceSize.height))
        let width = CGFloat(size >> 32) / scale
        let height = CGFloat(size & 0xffff_ffff) / scale
        let rect = CGRect(x: bounds.midX - width / 2, y: bounds.midY - height / 2, width: width, height: height)
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        // The frame of a transformed layer is derived. Give AVPlayer the
        // pre-rotation dimensions and transform around its center.
        videoLayer.bounds = CGRect(x: 0, y: 0, width: swapsAxes ? height : width, height: swapsAxes ? width : height)
        videoLayer.position = CGPoint(x: rect.midX, y: rect.midY)
        videoLayer.setAffineTransform(pictureTransform)
        if let metal = mpv?.layer {
            metal.bounds = videoLayer.bounds
            metal.position = videoLayer.position
            metal.setAffineTransform(pictureTransform)
            metal.contentsScale = scale
            let drawable = CGSize(width: max(1, (metal.bounds.width * scale).rounded()),
                                  height: max(1, (metal.bounds.height * scale).rounded()))
            if metal.drawableSize != drawable { metal.drawableSize = drawable }
        }
        let visible = bounds.intersection(rect)
        if visible.isEmpty || visible.isNull {
            overlay.frame = .zero
        } else {
            overlay.frame = visible
            overlay.setViewport(CGRect(x: (visible.minX - rect.minX) / width, y: (visible.minY - rect.minY) / height,
                                       width: visible.width / width, height: visible.height / height),
                                transform: pictureTransform)
        }
        CATransaction.commit()
        updateOverlay()
    }

    private func updateOverlay() { overlay.setActive(foreground && window != nil && !isHidden && hasPlayer) }

    private func orientation(_ value: Any?) -> CGAffineTransform {
        guard let m = value as? [NSNumber], m.count == 4 else { return .identity }
        let a = CGFloat(m[0].doubleValue), b = CGFloat(m[1].doubleValue)
        let c = CGFloat(m[2].doubleValue), d = CGFloat(m[3].doubleValue)
        guard [a, b, c, d].allSatisfy({ $0 == 0 || abs($0) == 1 }),
              a * a + b * b == 1, c * c + d * d == 1, a * c + b * d == 0 else { return .identity }
        return CGAffineTransform(a: a, b: b, c: c, d: d, tx: 0, ty: 0)
    }

    func setProp(_ name: String, value: Any?) {
        guard !disposed else { return }
        switch name {
        case "volume":
            setVolume(value)
            return
        case "pictureTransform":
            let transform = orientation(value)
            if pictureTransform != transform {
                pictureTransform = transform
                setNeedsLayout()
            }
            return
        case "pictureFit":
            let fit = (value as? NSNumber)?.uint32Value ?? 0
            if fit != pictureFit {
                pictureFit = fit
                setNeedsLayout()
            }
            return
        case "overlay": overlay.setTimeline(value as? String ?? ""); return
        case "subjects": overlay.setSubjects((value as? NSNumber)?.int64Value ?? 0); return
        case "danmaku": showDanmaku = value as? Bool ?? true; overlay.setEnabled(danmaku: showDanmaku, subtitles: showSubtitles); return
        case "subtitles": showSubtitles = value as? Bool ?? true; overlay.setEnabled(danmaku: showDanmaku, subtitles: showSubtitles); return
        case "captionLayout":
            if let props = value as? [String: Any] {
                overlay.setCaptionLayout(position: props["position"] as? String ?? "bottom",
                                         top: CGFloat((props["top"] as? NSNumber)?.doubleValue ?? 0),
                                         bottom: CGFloat((props["bottom"] as? NSNumber)?.doubleValue ?? 0),
                                         custom: GiliGiliVideoSource.number(props["custom"]).map { CGFloat($0) },
                                         draggable: props["draggable"] as? Bool ?? false)
            }
            return
        case "source": break
        default: return
        }
        guard let value, !(value is NSNull) else {
            releasePlayback()
            source = nil
            overlay.setSessionID(-1)
            return
        }
        do {
            let next = try GiliGiliVideoSource(value)
            if source?.sameMedia(next) == true {
                let muteChanged = source?.muted != next.muted
                source = next
                if muteChanged && muted != next.muted { muted = next.muted; applyPlayback(); status() }
                return
            }
            releasePlayback()
            source = next
            overlay.setSessionID(next.id)
            candidate = 0
            retries = 0
            attempted.removeAll()
            fallbackComposition = false
            useAVPlayer = false
            position = next.limit > 0 && next.position >= next.limit ? 0 : next.position
            duration = 0
            speed = next.speed
            muted = next.muted
            desiredPlaying = next.playing && foreground
            failure = nil
            errorCategory = ""
            ended = false
            firstFrame = false
            firstFrameMs = -1
            open()
        } catch {
            releasePlayback()
            source = nil
            overlay.setSessionID(-1)
            var status = emptyStatus(id: (value as? [String: Any])?["id"] as? NSNumber ?? 0)
            status["phase"] = "error"
            status["errorCategory"] = "invalid_source"
            status["error"] = "播放地址或参数无效，请重新打开视频。"
            emitEvent("status", status)
        }
    }

    func command(_ name: String, value: Any?) {
        guard !disposed, let source else { return }
        if source.live && ["seek", "forward", "rewind", "rate", "hold"].contains(name) { return }
        switch name {
        case "statistics":
            if let request = value as? NSNumber { statistics(request) }
        case "play":
            desiredPlaying = foreground
            if failure != nil { failure = nil; errorCategory = ""; candidate = 0; retries = 0; attempted.removeAll() }
            if ended {
                ended = false
                if source.live { releasePlayback() } else { seek(0) }
            }
            open()
            applyPlayback()
        case "pause": pause()
        case "toggle": command(desiredPlaying ? "pause" : "play", value: nil)
        case "stop": desiredPlaying = false; releasePlayback(); status()
        case "seek": if let n = GiliGiliVideoSource.number(value), n >= 0 { seek(Int64(min(n, Double(Int64.max / 2)))) }
        case "forward": seek(currentPosition() + source.stepMs)
        case "rewind": seek(max(0, currentPosition() - source.stepMs))
        case "rate":
            if let n = GiliGiliVideoSource.number(value), (0.25...4).contains(n) {
                heldSpeed = nil
                speed = Float(n)
                applyPlayback()
                status()
            }
        case "hold":
            guard let n = GiliGiliVideoSource.number(value) else { return }
            if n == 0 {
                guard heldSpeed != nil else { return }
                heldSpeed = nil
            } else {
                guard (0.25...4).contains(n), desiredPlaying, foreground, !ended, !pendingSeek,
                      playing else { return }
                heldSpeed = Float(n)
            }
            if mpv != nil { applyPlayback() }
            else if desiredPlaying, foreground, !ended, !pendingSeek, player?.timeControlStatus != .paused {
                player?.rate = heldSpeed ?? speed
            }
            status()
        case "volume": setVolume(value)
        case "mute": muted = value as? Bool ?? true; applyPlayback(); status()
        default: break
        }
    }

    func dispose() {
        guard !disposed else { return }
        disposed = true
        releasePlayback()
        overlay.dispose()
        for observer in notifications { NotificationCenter.default.removeObserver(observer) }
        notifications.removeAll()
        source = nil
    }

    private func suspend() {
        guard !disposed else { return }
        foreground = false
        desiredPlaying = false
        releasePlayback()
        status()
    }

    private func pause() {
        heldSpeed = nil
        desiredPlaying = false
        if source?.live == true { releasePlayback(); status(); return }
        if mpv != nil { applyPlayback(); status(); return }
        player?.pause()
        updateAudio()
        updateProgress()
        status()
    }

    private func open() {
        guard !disposed, foreground, window != nil, let source, !hasPlayer, preparation == nil, failure == nil else { return }
        if source.live && !desiredPlaying { status(); return }
        generation += 1
        let token = generation
        let selected = candidate
        indexedDuration = nil
        attempted.insert(selected)
        firstFrame = false
        firstFrameMs = -1
        ended = false
        openedAt = ProcessInfo.processInfo.systemUptime
        openingTrack = .video
        let server = GiliGiliMediaRelay(source: source)
        relay = server
        watchdog = Task { @MainActor [weak self] in
            try? await Task.sleep(nanoseconds: 10_000_000_000)
            guard let self, !Task.isCancelled, self.generation == token, !self.disposed else { return }
            if self.mpv != nil {
                #if GILIGILI_TESTS
                fputs("[giligili] mpv startup timeout\n", stderr)
                #endif
                self.retryWithAVPlayer()
                return
            }
            if self.player?.currentItem?.status != .readyToPlay || (!self.firstFrame && self.desiredPlaying) {
                self.failed(category: "timeout")
            }
        }
        preparation = Task { @MainActor [weak self] in
            do {
                let base = try await server.start()
                try Task.checkCancellation()
                guard let self, self.generation == token, !self.disposed else { server.stop(); return }
                if !self.useAVPlayer && source.limit == 0 && !source.preview, let mpv = MpvPlayback() {
                    self.preparation = nil
                    self.mpv = mpv
                    self.layer.insertSublayer(mpv.layer, above: self.videoLayer)
                    self.setNeedsLayout()
                    self.layoutIfNeeded()
                    self.overlay.attach(nil, mpv: mpv)
                    self.updateOverlay()
                    let started = mpv.start(source: source, server: server, base: base, candidate: selected,
                                            position: self.position, speed: self.speed, volume: self.muted ? 0 : self.volume) { [weak self] in
                        guard let self, self.generation == token, !self.disposed else { return }
                        self.receivePlayback()
                    }
                    guard started else { self.retryWithAVPlayer(); return }
                    self.applyPlayback()
                    self.status()
                    return
                }
                if source.indexable && !self.fallbackComposition {
                    do {
                        let (playlist, actual, duration) = try await server.indexedVOD(base:base,candidate:selected)
                        try Task.checkCancellation()
                        guard self.generation == token, !self.disposed else { server.stop(); return }
                        self.indexedDuration = duration
                        self.candidate = actual
                        self.attempted.insert(actual)
                        self.openingTrack = nil
                        self.preparation = nil
                        #if GILIGILI_TESTS
                        fputs("[giligili] indexed candidate=\(actual) duration=\(Int(duration*1000))\n",stderr)
                        #endif
                        #if GILIGILI_TESTS && targetEnvironment(simulator)
                        // Isolate display and input tests from a headless Mac
                        // with an unavailable audio device. Never retry into
                        // this mode from a failed playback.
                        if source.muted && ProcessInfo.processInfo.environment["GILIGILI_VIDEO_ONLY"] == "1" {
                            fputs("[giligili] simulator diagnostic: video-only VOD\n", stderr)
                            let video = playlist.deletingLastPathComponent().appendingPathComponent("video.m3u8")
                            self.install(item: AVPlayerItem(url: video), token: token)
                            return
                        }
                        #endif
                        self.install(item: AVPlayerItem(url:playlist), token:token)
                        return
                    } catch is CancellationError {
                        throw CancellationError()
                    } catch {
                        try Task.checkCancellation()
                        guard self.generation == token, !self.disposed else { server.stop(); return }
                        #if GILIGILI_TESTS
                        fputs("[giligili] composition fallback=\(error as? GiliGiliMediaFailure == .network ? "network" : "index")\n",stderr)
                        #endif
                    }
                }
                let audioCount = max(1, source.audio.count)
                let videoURL = server.localURL(base: base, track: "video", index: selected / audioCount)
                let videoAsset = AVURLAsset(url: videoURL)
                self.assets = [videoAsset]
                let item: AVPlayerItem
                if source.audio.isEmpty {
                    item = AVPlayerItem(asset: videoAsset)
                } else {
                    let audioURL = server.localURL(base: base, track: "audio", index: selected % audioCount)
                    let audioAsset = AVURLAsset(url: audioURL)
                    self.assets.append(audioAsset)
                    async let pendingAudio = audioAsset.loadTracks(withMediaType: .audio)
                    guard let video = try await videoAsset.loadTracks(withMediaType: .video).first else {
                        throw GiliGiliMediaFailure.format
                    }
                    let videoRange = try await video.load(.timeRange)
                    let transform = try await video.load(.preferredTransform)
                    try Task.checkCancellation()
                    guard self.generation == token, !self.disposed else { server.stop(); return }
                    self.openingTrack = .audio
                    guard let audio = try await pendingAudio.first else { throw GiliGiliMediaFailure.format }
                    let audioRange = try await audio.load(.timeRange)
                    try Task.checkCancellation()
                    guard self.generation == token, !self.disposed else { server.stop(); return }
                    self.openingTrack = nil
                    let origin = CMTimeMinimum(videoRange.start, audioRange.start)
                    let end = CMTimeMinimum(CMTimeRangeGetEnd(videoRange), CMTimeRangeGetEnd(audioRange))
                    let length = CMTimeSubtract(end, origin).seconds
                    let mismatch = abs(videoRange.duration.seconds-audioRange.duration.seconds)
                    guard length.isFinite, length > 0,
                          mismatch.isFinite, mismatch <= max(1, length * 0.01),
                          source.acceptsDuration(length),
                          CMTimeSubtract(end, videoRange.start).seconds > 0,
                          CMTimeSubtract(end, audioRange.start).seconds > 0 else { throw GiliGiliMediaFailure.format }
                    let input = GiliGiliCompositionInput(video: video, audio: audio, videoRange: videoRange,
                                                    audioRange: audioRange, origin: origin, end: end, transform: transform)
                    let building = Task.detached(priority: .userInitiated) { try input.build() }
                    let composition = try await withTaskCancellationHandler(operation: {
                        try await building.value
                    }, onCancel: { building.cancel() })
                    try Task.checkCancellation()
                    item = AVPlayerItem(asset: composition.asset)
                }
                try Task.checkCancellation()
                guard self.generation == token, !self.disposed else { server.stop(); return }
                self.preparation = nil
                self.install(item: item, token: token)
            } catch is CancellationError {
                server.stop()
            } catch {
                guard let self, self.generation == token, !self.disposed else { server.stop(); return }
                self.preparation = nil
                self.failed(category: error is GiliGiliMediaFailure ? "format" : "network")
            }
        }
        status()
    }

    private func install(item: AVPlayerItem, token: Int) {
        guard let source else { return }
        if source.limit > 0 { item.forwardPlaybackEndTime = CMTime(value: source.limit, timescale: 1000) }
        item.preferredForwardBufferDuration = Double(source.buffer?["seconds"] ?? 8)
        let player = AVPlayer(playerItem: item)
        player.automaticallyWaitsToMinimizeStalling = true
        player.allowsExternalPlayback = false
        self.player = player
        pendingSeek = true
        videoLayer.player = player
        overlay.attach(player)
        updateOverlay()
        observations.append(item.observe(\.status, options: [.initial, .new]) { [weak self] item, _ in
            Task { @MainActor in
                guard let self, self.generation == token, !self.disposed else { return }
                if item.status == .failed {
                    let category = GiliGiliVideoSurface.classifyPlaybackError(item.error)
                    #if GILIGILI_TESTS
                    let code = (item.error as NSError?)?.code ?? 0
                    let underlying = ((item.error as NSError?)?.userInfo[NSUnderlyingErrorKey] as? NSError)?.code ?? 0
                    let status = item.errorLog()?.events.last?.errorStatusCode ?? 0
                    fputs("[giligili] item failed code=\(code) underlying=\(underlying) status=\(status) category=\(category)\n", stderr)
                    #endif
                    self.failed(category: category)
                    return
                }
                if item.status == .readyToPlay {
                    if source.live {
                        self.pendingSeek = false
                        self.applyPlayback()
                    } else {
                        self.duration = self.milliseconds(item.duration)
                        if let expected = self.indexedDuration,
                           self.duration > 0 && abs(expected * 1000 - Double(self.duration)) > 1000 {
                            self.failed(category: "duration")
                            return
                        }
                        self.seek(self.position)
                    }
                }
                self.status()
            }
        })
        observations.append(item.observe(\.duration, options: [.new]) { [weak self] item, _ in
            let value = item.duration
            Task { @MainActor in
                guard let self, self.generation == token, !self.disposed else { return }
                let known = self.milliseconds(value)
                if known > 0 { self.duration = known; self.status() }
            }
        })
        observations.append(item.observe(\.presentationSize, options: [.new]) { [weak self] _, _ in
            Task { @MainActor in
                guard let self, self.generation == token, !self.disposed else { return }
                self.setNeedsLayout()
                self.status()
            }
        })
        observations.append(player.observe(\.timeControlStatus, options: [.new]) { [weak self] _, _ in
            Task { @MainActor in
                guard let self, self.generation == token, !self.disposed else { return }
                self.updateProgress()
                self.status()
            }
        })
        observations.append(videoLayer.observe(\.isReadyForDisplay, options: [.initial, .new]) { [weak self] layer, _ in
            let ready = layer.isReadyForDisplay
            Task { @MainActor in
                guard let self, self.generation == token, !self.disposed, ready else { return }
                self.setNeedsLayout()
                self.status()
            }
        })
        itemNotifications.append(NotificationCenter.default.addObserver(forName: .AVPlayerItemDidPlayToEndTime, object: item, queue: .main) { [weak self] _ in
            Task { @MainActor in
                guard let self, self.generation == token, !self.disposed else { return }
                self.ended = true
                self.desiredPlaying = false
                self.updateAudio()
                self.updateProgress()
                self.status()
            }
        })
        itemNotifications.append(NotificationCenter.default.addObserver(forName: .AVPlayerItemFailedToPlayToEndTime, object: item, queue: .main) { [weak self] note in
            let rawError = note.userInfo?[AVPlayerItemFailedToPlayToEndTimeErrorKey] as? Error
            let category = GiliGiliVideoSurface.classifyPlaybackError(rawError)
            #if GILIGILI_TESTS
            // A post-ready error need not change AVPlayerItem.status. Only
            // diagnostic codes are safe to log, never URLs or userInfo.
            let error = rawError as NSError?
            let cause = error?.userInfo[NSUnderlyingErrorKey] as? NSError
            let status = (note.object as? AVPlayerItem)?.errorLog()?.events.last?.errorStatusCode
            fputs("[giligili] play failed posix=\(error?.domain == NSPOSIXErrorDomain) code=\(error?.code ?? 0) underlying=\(cause?.code ?? 0) status=\(status ?? 0) category=\(category)\n", stderr)
            #endif
            Task { @MainActor in
                guard let self, self.generation == token, !self.disposed else { return }
                self.failed(category: category)
            }
        })
        applyPlayback()
        status()
    }

    private func receivePlayback() {
        guard let mpv, let source else { return }
        if mpv.phase == "failed" || (!source.live && mpv.duration > 0 && !source.acceptsDuration(Double(mpv.duration) / 1000)) {
            retryWithAVPlayer()
            return
        }
        if mpv.firstFrame && !firstFrame {
            firstFrame = true
            firstFrameMs = Int64((ProcessInfo.processInfo.systemUptime - openedAt) * 1000)
            watchdog?.cancel()
            watchdog = nil
        }
        if mpv.duration > 0 { duration = mpv.duration }
        pendingSeek = mpv.seeking
        if mpv.phase == "ended" {
            ended = true
            desiredPlaying = false
            updateAudio()
        }
        updateStallWatchdog(waiting: mpv.phase == "buffering" && firstFrame)
        if mpv.resized { setNeedsLayout() }
        overlay.clockChanged()
        status()
    }

    private func retryWithAVPlayer() {
        useAVPlayer = true
        releasePlayback()
        open()
    }

    private func seek(_ requested: Int64) {
        var target = max(0, requested)
        if let source, source.limit > 0 { target = min(target, source.limit) }
        if duration > 0 { target = min(target, duration) }
        position = target
        ended = false
        if let mpv {
            pendingSeek = true
            mpv.seek(target)
            status()
            return
        }
        guard let player else { status(); return }
        let token = generation
        seekRevision += 1
        let revision = seekRevision
        pendingSeek = true
        player.seek(to: CMTime(value: target, timescale: 1000), toleranceBefore: .zero, toleranceAfter: CMTime(value: 50, timescale: 1000)) { [weak self] finished in
            Task { @MainActor in
                guard let self, self.generation == token, self.seekRevision == revision, !self.disposed, finished else { return }
                self.pendingSeek = false
                self.applyPlayback()
                self.status()
            }
        }
    }

    private func setVolume(_ value: Any?) {
        guard let n = GiliGiliVideoSource.number(value), n.isFinite else { return }
        let next = Float(min(1, max(0, n)))
        guard next != volume else { return }
        let edge = (volume == 0) != (next == 0)
        volume = next
        if mpv != nil { applyPlayback(); status(); return }
        guard let player else { return }
        player.volume = source?.adjustedVolume(volume) ?? volume
        player.isMuted = muted || volume == 0
        if edge && !muted { applyPlayback(); status() }
    }

    private nonisolated static func classifyPlaybackError(_ error: Error?) -> String {
        if (error as? AVError)?.code == .decoderNotFound { return "decoder" }
        if PlaybackAudio.isAudioOutputError(error as NSError?) { return "audio_output" }
        return "playback"
    }

    private func applyPlayback() {
        if let mpv {
            let ready = updateAudio()
            mpv.apply(play: desiredPlaying && foreground && !ended && (ready || PlaybackAudio.shared.isActive(for: self)),
                      speed: heldSpeed ?? speed, volume: muted ? 0 : volume)
            overlay.clockChanged()
            return
        }
        guard let player else { return }
        player.volume = source?.adjustedVolume(volume) ?? volume
        player.isMuted = muted || volume == 0
        let ready = updateAudio()
        if ready && desiredPlaying && foreground && !ended && !pendingSeek {
            player.playImmediately(atRate: heldSpeed ?? speed)
        } else if !(desiredPlaying && foreground && !ended && !pendingSeek && PlaybackAudio.shared.isActive(for: self)) {
            player.pause()
        }
        updateProgress()
    }

    @discardableResult
    private func updateAudio() -> Bool {
        let audio = PlaybackAudio.shared
        guard desiredPlaying, foreground, !ended, hasPlayer else {
            audio.deactivate(self)
            return false
        }
        let token = generation
        return audio.activate(self, mixing: muted || volume == 0) { [weak self] ready in
            guard let self, self.generation == token, !self.disposed else { return }
            if ready {
                self.applyPlayback()
                self.status()
            } else {
                self.releasePlayback()
                self.reportFailure("audio_session", "无法启用音频输出，请检查声音设备后重试。")
            }
        }
    }

    private func updateStallWatchdog(waiting: Bool) {
        if waiting && desiredPlaying && foreground {
            if stallWatchdog == nil {
                let token = generation
                let before = currentPosition()
                stallWatchdog = Task { @MainActor [weak self] in
                    try? await Task.sleep(nanoseconds: 20_000_000_000)
                    guard let self, !Task.isCancelled, self.generation == token, !self.disposed else { return }
                    self.stallWatchdog = nil
                    guard self.desiredPlaying, self.currentPosition() <= before + 250 else { return }
                    if self.mpv?.phase == "buffering" { self.retryWithAVPlayer() }
                    else if self.player?.timeControlStatus == .waitingToPlayAtSpecifiedRate { self.failed(category: "timeout") }
                }
            }
        } else { stallWatchdog?.cancel(); stallWatchdog = nil }
    }

    private func updateProgress() {
        guard let player else { return }
        updateStallWatchdog(waiting: player.timeControlStatus == .waitingToPlayAtSpecifiedRate)
        if source?.live != true && player.timeControlStatus == .playing && foreground && progress == nil {
            progress = player.addPeriodicTimeObserver(forInterval: CMTime(value: 500, timescale: 1000), queue: .main) { [weak self] _ in
                Task { @MainActor in
                    guard let self, !self.disposed else { return }
                    if let source = self.source, source.limit > 0, self.currentPosition() >= source.limit {
                        self.ended = true
                        self.desiredPlaying = false
                        self.player?.pause()
                        self.updateAudio()
                        self.updateProgress()
                    }
                    self.status()
                }
            }
        } else if player.timeControlStatus != .playing || !foreground {
            if let progress { player.removeTimeObserver(progress); self.progress = nil }
        }
    }

    private func failed(category: String) {
        guard let source else { return }
        let play = desiredPlaying
        let retryComposition = indexedDuration != nil && !firstFrame && !fallbackComposition
        #if GILIGILI_TESTS
        fputs("[giligili] attempt=\(candidate) track=\(openingTrack?.rawValue ?? "combined") category=\(category)\n", stderr)
        #endif
        releasePlayback()
        errorCategory = category
        if category == "audio_output" {
            reportFailure(category, "音频输出设备暂不可用，请检查输出设备后重试。")
            return
        }
        if retryComposition { fallbackComposition = true }
        let alternative = retryComposition ? candidate : source.alternative(to:candidate, failed:openingTrack, excluding:attempted)
        if foreground && window != nil && retries < 3, let next = alternative {
            candidate = next
            retries += 1
            desiredPlaying = play
            let token = generation
            let delay = UInt64(250_000_000) << (retries - 1)
            preparation = Task { @MainActor [weak self] in
                try? await Task.sleep(nanoseconds: delay)
                guard let self, !Task.isCancelled, self.generation == token, !self.disposed else { return }
                self.preparation = nil
                self.open()
            }
            status()
        } else {
            reportFailure(category, category == "decoder" ? "设备不支持此编码，请切换画质。" : "播放失败，请重试或切换画质。")
        }
    }

    private func reportFailure(_ category: String, _ message: String) {
        failure = message
        errorCategory = category
        desiredPlaying = false
        status()
    }

    private func releasePlayback() {
        heldSpeed = nil
        generation += 1
        preparation?.cancel()
        preparation = nil
        watchdog?.cancel()
        watchdog = nil
        stallWatchdog?.cancel()
        stallWatchdog = nil
        if let mpv {
            position = currentPosition()
            mpv.close()
            self.mpv = nil
        }
        if let player {
            if !pendingSeek { position = currentPosition() }
            let known = milliseconds(player.currentItem?.duration ?? .zero)
            if known > 0 { duration = known }
        }
        pendingSeek = false
        if let progress, let player { player.removeTimeObserver(progress) }
        progress = nil
        observations.removeAll()
        overlay.setActive(false)
        overlay.attach(nil)
        player?.pause()
        player?.replaceCurrentItem(with: nil)
        videoLayer.player = nil
        player = nil
        for asset in assets { asset.cancelLoading() }
        assets.removeAll()
        relay?.stop()
        relay = nil
        PlaybackAudio.shared.deactivate(self)
        for observer in itemNotifications { NotificationCenter.default.removeObserver(observer) }
        itemNotifications.removeAll()
    }

    private func currentPosition() -> Int64 { pendingSeek ? position : mpv?.position ?? player.map { milliseconds($0.currentTime()) } ?? position }
    private func milliseconds(_ time: CMTime) -> Int64 {
        let value = time.seconds * 1000
        return value.isFinite && value > 0 ? Int64(min(value, Double(Int64.max / 2))) : 0
    }

    private func emptyStatus(id: NSNumber) -> [String: Any] {
        ["id": id, "phase": "loading", "playing": false, "positionMs": 0, "durationMs": 0,
         "bufferedMs": 0, "speed": Double(speed), "width": 0, "height": 0, "firstFrame": false]
    }

    // Report the range containing the playhead. A later range after
    // a seek can have a gap before it and must not inflate this value.
    private func bufferedThrough(_ item: AVPlayerItem?, position: Int64) -> Int64? {
        guard let ranges = item?.loadedTimeRanges, !ranges.isEmpty else { return nil }
        var end = position
        for value in ranges {
            let range = value.timeRangeValue
            let start = milliseconds(range.start)
            let limit = milliseconds(CMTimeRangeGetEnd(range))
            if start <= end && limit > end { end = limit }
        }
        return end
    }

    private func droppedFrames(_ item: AVPlayerItem?) -> Int? {
        guard let entries = item?.accessLog()?.events, !entries.isEmpty else { return nil }
        var total = 0
        for entry in entries {
            let n = entry.numberOfDroppedVideoFrames
            guard n >= 0, n <= Int.max - total else { return nil }
            total += n
        }
        return total
    }

    private func statistics(_ request: NSNumber) {
        guard let source, foreground, window != nil else { return }
        let item = player?.currentItem
        var data: [String: Any] = [
            "request": request, "id": source.id, "candidate": candidate, "retries": retries
        ]
        if firstFrame && firstFrameMs >= 0 { data["firstFrameMs"] = firstFrameMs }
        let size = mpv?.size ?? item?.presentationSize ?? .zero
        if size.width.isFinite, size.height.isFinite, size.width > 0, size.height > 0 {
            data["videoOutput"] = mpv == nil ? "playerLayer" : "metal"
            data["width"] = Int(min(size.width, 65536))
            data["height"] = Int(min(size.height, 65536))
        }
        let position = currentPosition()
        if let end = bufferedThrough(item, position: position) { data["bufferMs"] = end - position }
        if let dropped = droppedFrames(item) { data["droppedFrames"] = dropped }
        if let mpv {
            for field in ["decoder", "videoCodec", "audioCodec", "sourceFps", "primaries", "range", "channels",
                          "sampleRate", "videoBitrate", "audioBitrate", "bitDepth", "bufferMs", "droppedFrames"] {
                data[field] = mpv.facts[field]
            }
            data["engine"] = "mpv"
        }
        emitEvent("statistics", data)
    }

    private func status() {
        guard !disposed, let source else { return }
        #if GILIGILI_TESTS
        let animating = overlay.isAnimating
        if animating != loggedAnimating {
            loggedAnimating = animating
            fputs("[giligili] overlay animating=\(animating) layers=\(overlay.visibleLayerCount)\n", stderr)
        }
        #endif
        var data = emptyStatus(id: NSNumber(value: source.id))
        let item = player?.currentItem
        let playing = !ended && self.playing
        data["phase"] = failure != nil ? "error" : ended ? "ended" :
            item?.status == .readyToPlay ? (player?.timeControlStatus == .waitingToPlayAtSpecifiedRate ? "buffering" : "ready") : "loading"
        if let mpv {
            data["engine"] = "mpv"
            data["decoder"] = mpv.facts["decoder"]
            data["droppedFrames"] = mpv.facts["droppedFrames"]
            data["speed"] = Double(mpv.speed)
            data["phase"] = ended ? "ended" : !firstFrame ? "loading" :
                mpv.seeking || mpv.phase == "buffering" ? "buffering" : "ready"
        }
        if source.live && failure == nil && !ended && !desiredPlaying && !hasPlayer { data["phase"] = "paused" }
        data["requested"] = desiredPlaying
        data["playing"] = playing
        if playing, let player { data["speed"] = Double(player.rate) }
        data["muted"] = muted || volume == 0
        let known = source.limit > 0 ? min(duration, source.limit) : duration
        let current = currentPosition()
        data["positionMs"] = known > 0 ? min(known, current) : current
        data["durationMs"] = known
        data["bufferedMs"] = (mpv?.facts["bufferEnd"] as? NSNumber)?.int64Value ?? bufferedThrough(item, position: current) ?? 0
        let size = mpv?.size ?? item?.presentationSize ?? .zero
        if mpv == nil, !firstFrame, !pendingSeek, videoLayer.isReadyForDisplay, size.width > 0, size.height > 0 {
            firstFrame = true
            firstFrameMs = Int64((ProcessInfo.processInfo.systemUptime - openedAt) * 1000)
        }
        data["width"] = size.width.isFinite && size.width > 0 ? Int(min(size.width, 65536)) : 0
        data["height"] = size.height.isFinite && size.height > 0 ? Int(min(size.height, 65536)) : 0
        data["firstFrame"] = firstFrame
        data["firstFrameMs"] = firstFrameMs
        data["foreground"] = foreground
        data["released"] = !hasPlayer && preparation == nil
        data["candidate"] = candidate
        data["retries"] = retries
        data["overlayAnimating"] = overlay.isAnimating
        data["overlayLayers"] = overlay.visibleLayerCount
        data["errorCategory"] = errorCategory
        if let dropped = droppedFrames(item) { data["droppedFrames"] = dropped }
        if let failure { data["error"] = failure }
        emitEvent("status", data)
    }
}

private struct GiliGiliComposedAsset: @unchecked Sendable {
    let asset: AVComposition
}

private struct GiliGiliCompositionInput: @unchecked Sendable {
    let video: AVAssetTrack
    let audio: AVAssetTrack
    let videoRange: CMTimeRange
    let audioRange: CMTimeRange
    let origin: CMTime
    let end: CMTime
    let transform: CGAffineTransform

    func build() throws -> GiliGiliComposedAsset {
        try Task.checkCancellation()
        let composition = AVMutableComposition()
        guard let picture = composition.addMutableTrack(withMediaType: .video, preferredTrackID: kCMPersistentTrackID_Invalid),
              let sound = composition.addMutableTrack(withMediaType: .audio, preferredTrackID: kCMPersistentTrackID_Invalid) else { throw GiliGiliMediaFailure.format }
        try picture.insertTimeRange(CMTimeRange(start: videoRange.start, duration: CMTimeSubtract(end, videoRange.start)),
                                    of: video, at: CMTimeSubtract(videoRange.start, origin))
        try Task.checkCancellation()
        try sound.insertTimeRange(CMTimeRange(start: audioRange.start, duration: CMTimeSubtract(end, audioRange.start)),
                                  of: audio, at: CMTimeSubtract(audioRange.start, origin))
        picture.preferredTransform = transform
        try Task.checkCancellation()
        guard let asset = composition.copy() as? AVComposition else { throw GiliGiliMediaFailure.format }
        return GiliGiliComposedAsset(asset: asset)
    }
}
