import UIKit
@preconcurrency import AVFoundation
import CoreImage
#if os(iOS)
import Photos
#endif
import Foundation

private final class ManagedTask: Sendable {
    private let task: Task<Void, Never>

    init(_ task: Task<Void, Never>) {
        self.task = task
    }

    func cancel() {
        task.cancel()
    }

    deinit {
        task.cancel()
    }
}

private enum FirstFrame: Equatable {
    case pending
    case rendered(ms: Int64)

    var isRendered: Bool {
        switch self {
        case .pending: return false
        case .rendered: return true
        }
    }

    var milliseconds: Int64 {
        switch self {
        case .pending: return -1
        case .rendered(let ms): return ms
        }
    }
}

private enum AVSeekState: Equatable {
    case awaitingReady
    case seeking(revision: Int, target: Int64)
    case idle

    var isPending: Bool {
        switch self {
        case .awaitingReady, .seeking: return true
        case .idle: return false
        }
    }
}

private enum EngineRunState {
    case running(heldSpeed: Float?, stallWatchdog: ManagedTask?)
    case ended

    var isEnded: Bool {
        switch self {
        case .running: return false
        case .ended: return true
        }
    }

    var heldSpeed: Float? {
        switch self {
        case .running(let heldSpeed, _): return heldSpeed
        case .ended: return nil
        }
    }
}

private struct RetryState {
    var candidate = 0
    var retries = 0
    var attempted: Set<Int> = []
    var fallbackComposition = false
    var useAVPlayer = false

    mutating func resetForNewSource() {
        candidate = 0
        retries = 0
        attempted.removeAll()
        fallbackComposition = false
        useAVPlayer = false
    }

    mutating func resetForManualRetry() {
        candidate = 0
        retries = 0
        attempted.removeAll()
    }
}

private final class PreparationSession {
    let token: Int
    let relay: GiliGiliMediaRelay?
    let openedAt: TimeInterval
    var openingTrack: MediaTrack?
    var assets: [AVURLAsset] = []
    var task: ManagedTask?
    var watchdog: ManagedTask?

    init(token: Int, relay: GiliGiliMediaRelay?, openedAt: TimeInterval, openingTrack: MediaTrack?, watchdog: ManagedTask) {
        self.token = token
        self.relay = relay
        self.openedAt = openedAt
        self.openingTrack = openingTrack
        self.watchdog = watchdog
    }
}

private struct RetryBackoffSession {
    let token: Int
    let category: String
    let task: ManagedTask
}

private final class MpvSession {
    let token: Int
    let relay: GiliGiliMediaRelay?
    let mpv: MpvPlayback
    let openedAt: TimeInterval
    var firstFrame: FirstFrame = .pending
    var runState: EngineRunState = .running(heldSpeed: nil, stallWatchdog: nil)
    var watchdog: ManagedTask?

    init(token: Int, relay: GiliGiliMediaRelay?, mpv: MpvPlayback, openedAt: TimeInterval, watchdog: ManagedTask?) {
        self.token = token
        self.relay = relay
        self.mpv = mpv
        self.openedAt = openedAt
        self.watchdog = watchdog
    }
}

private final class AVPlayerSession {
    let token: Int
    let relay: GiliGiliMediaRelay?
    let player: AVPlayer
    let videoOutput: AVPlayerItemVideoOutput?
    let openedAt: TimeInterval
    let indexedDuration: Double?
    var assets: [AVURLAsset]
    var firstFrame: FirstFrame = .pending
    var seek: AVSeekState = .awaitingReady
    var runState: EngineRunState = .running(heldSpeed: nil, stallWatchdog: nil)
    var watchdog: ManagedTask?
    var displayMatchTask: ManagedTask?
    var progress: Any?
    var observations: [NSKeyValueObservation] = []
    var itemNotifications: [NSObjectProtocol] = []

    init(token: Int, relay: GiliGiliMediaRelay?, player: AVPlayer, videoOutput: AVPlayerItemVideoOutput?,
         assets: [AVURLAsset], openedAt: TimeInterval, indexedDuration: Double?, watchdog: ManagedTask?) {
        self.token = token
        self.relay = relay
        self.player = player
        self.videoOutput = videoOutput
        self.assets = assets
        self.openedAt = openedAt
        self.indexedDuration = indexedDuration
        self.watchdog = watchdog
    }
}

private enum EngineSession {
    case mpv(MpvSession)
    case avPlayer(AVPlayerSession)

    var token: Int {
        switch self {
        case .mpv(let session): return session.token
        case .avPlayer(let session): return session.token
        }
    }

    var isEnded: Bool {
        switch self {
        case .mpv(let session): return session.runState.isEnded
        case .avPlayer(let session): return session.runState.isEnded
        }
    }
}

private enum PlaybackState {
    case idle
    case preparing(PreparationSession)
    case retryBackoff(RetryBackoffSession)
    case active(EngineSession)
    case failed(category: String, message: String)
    case disposed
}

@MainActor
final class GiliGiliVideoSurface: UIView {
    private struct WeakSurface {
        weak var value: GiliGiliVideoSurface?
    }

    private static var registry: [WeakSurface] = []

    static func pipCandidate(in root: UIView) -> GiliGiliVideoSurface? {
        registry.removeAll { $0.value == nil }
        return registry.compactMap(\.value).last { $0.isDescendant(of: root) && $0.isPipEligible }
    }

    static func stopAllPiP(in root: UIView) {
        registry.removeAll { $0.value == nil }
        for surface in registry.compactMap(\.value) where surface.isDescendant(of: root) {
            surface.stopPictureInPicture()
        }
    }

    private let videoLayer = AVPlayerLayer(player: nil)
    private var pictureFit: UInt32 = 0
    private var pictureTransform = CGAffineTransform.identity
    private let emitEvent: (String, [String: Any]) -> Void
    private var source: GiliGiliVideoSource?
    private let overlay = GiliGiliVideoOverlay(frame: .zero)
    private let displayMatch = GiliGiliDisplayMatch()
    private var showDanmaku = true
    private var showSubtitles = true
    private var notifications: [NSObjectProtocol] = []
    private var state: PlaybackState = .idle
    private var retry = RetryState()
    private var generation = 0
    private var seekRevision = 0
    private var externalSeekRevision: UInt64 = 0
    private var pausedLive = false
    private var position: Int64 = 0
    private var duration: Int64 = 0
    private var desiredPlaying = false
    #if GILIGILI_TESTS
    private var loggedAnimating = false
    #endif
    private var speed: Float = 1
    private var volume: Float = 1
    private var audioDelayMs = 0
    private var muted = false
    private var foreground = UIApplication.shared.applicationState == .active
    private var audioReady = false
    private var backgroundAudioActive = false
    private var systemPlayback: SystemPlayback?
    private var backgroundPauseTimer: ManagedTask?
    private let pip = PlayerPictureInPicture()
    private weak var pipHostController: GiliGiliController?
    private var pendingPipHandoff: ((Bool) -> Void)?
    private var pipHandoffTimeout: ManagedTask?
    private lazy var windowLight = WindowLight { [weak self] level, external in
        self?.handleSystemBrightness(level: level, external: external)
    }
    private var requestedLight: Int = 0

    private var allowsPlayback: Bool {
        foreground || backgroundAudioActive || pip.isActive || pip.isStarting
    }

    private var displayScreen: UIScreen? {
        #if os(iOS)
        return window?.windowScene?.screen
        #else
        return nil
        #endif
    }

    private var isCurrentlyPlaying: Bool {
        switch state {
        case .active(.mpv(let session)):
            return !session.runState.isEnded && session.mpv.playing
        case .active(.avPlayer(let session)):
            return !session.runState.isEnded && session.player.timeControlStatus == .playing
        case .idle, .preparing, .retryBackoff, .failed, .disposed:
            return false
        }
    }

    private var isPipEligible: Bool {
        guard !isDisposed, window != nil, !isHidden,
              let source, !source.audioOnly, hasPlayer else { return false }
        return desiredPlaying || isCurrentlyPlaying
    }

    private var isDisposed: Bool {
        switch state {
        case .disposed: return true
        case .idle, .preparing, .retryBackoff, .active, .failed: return false
        }
    }

    private var hasPlayer: Bool {
        switch state {
        case .active: return true
        case .idle, .preparing, .retryBackoff, .failed, .disposed: return false
        }
    }

    init(emit: @escaping (String, [String: Any]) -> Void) {
        emitEvent = emit
        super.init(frame: .zero)
        backgroundColor = .black
        clipsToBounds = true
        videoLayer.videoGravity = .resize
        layer.addSublayer(videoLayer)
        addSubview(overlay)
        overlay.captionBounds = { [weak self] in self?.emitEvent("captionBounds", $0) }
        Self.registry.append(WeakSurface(value: self))
        let center = NotificationCenter.default
        notifications.append(center.addObserver(forName: UIApplication.willResignActiveNotification, object: nil, queue: .main) { [weak self] _ in
            Task { @MainActor in self?.suspend() }
        })
        notifications.append(center.addObserver(forName: UIApplication.didEnterBackgroundNotification, object: nil, queue: .main) { [weak self] _ in
            Task { @MainActor in self?.suspend() }
        })
        notifications.append(center.addObserver(forName: UIApplication.didBecomeActiveNotification, object: nil, queue: .main) { [weak self] _ in
            Task { @MainActor in
                guard let self, !self.isDisposed else { return }
                self.foreground = true
                self.backgroundPauseTimer = nil
                self.windowLight.attach(to: self.displayScreen)
                self.applyWindowBrightness()
                if self.hasPlayer {
                    self.updateOverlay()
                    self.applyPlayback()
                    self.updateSystemPlayback(force: true)
                    self.emitStatus()
                } else {
                    self.open()
                }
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
                    guard let self, !self.isDisposed, self.source?.pauseOnDisconnect == true else { return }
                    self.pause()
                }
            }
        })
        notifications.append(center.addObserver(forName: AVAudioSession.mediaServicesWereResetNotification, object: nil, queue: .main) { [weak self] _ in
            Task { @MainActor in
                guard let self, !self.isDisposed else { return }
                self.desiredPlaying = false
                self.releasePlaybackPreservingFailure()
                self.open()
            }
        })
        notifications.append(center.addObserver(forName: UIApplication.didReceiveMemoryWarningNotification, object: nil, queue: .main) { [weak self] _ in
            Task { @MainActor in
                guard let self, !self.isDisposed else { return }
                self.reportFailure("memory", "内存不足，播放已暂停，请重试。")
            }
        })
    }

    required init?(coder: NSCoder) { nil }

    deinit {
        for observer in notifications { NotificationCenter.default.removeObserver(observer) }
        switch state {
        case .idle, .failed, .disposed:
            break
        case .retryBackoff(let backoff):
            backoff.task.cancel()
        case .preparing(let prep):
            prep.task?.cancel()
            prep.watchdog?.cancel()
            for asset in prep.assets { asset.cancelLoading() }
            prep.relay?.stop()
        case .active(.mpv(let session)):
            session.watchdog?.cancel()
            if case .running(_, let stallWatchdog) = session.runState { stallWatchdog?.cancel() }
            let mpv = session.mpv
            Task { @MainActor in mpv.close() }
            session.relay?.stop()
        case .active(.avPlayer(let session)):
            session.watchdog?.cancel()
            session.displayMatchTask?.cancel()
            if case .running(_, let stallWatchdog) = session.runState { stallWatchdog?.cancel() }
            if let progress = session.progress { session.player.removeTimeObserver(progress) }
            for observer in session.itemNotifications { NotificationCenter.default.removeObserver(observer) }
            for asset in session.assets { asset.cancelLoading() }
            session.relay?.stop()
        }
        #if os(tvOS) || os(iOS)
        Task { @MainActor in
            PlaybackIdleTimer.shared.prune()
            #if os(tvOS)
            SystemPlaybackCoordinator.shared.prune()
            #endif
        }
        #endif
    }

    override func didMoveToWindow() {
        super.didMoveToWindow()
        if window == nil {
            pausedLive = false
            displayMatch.clear()
            windowLight.restore()
            windowLight.attach(to: nil)
            if !backgroundAudioActive && !pip.isActive && !pip.isStarting {
                releasePlaybackPreservingFailure()
            }
            updateHostState(forceSystemMedia: true)
        } else {
            windowLight.attach(to: displayScreen)
            applyWindowBrightness()
            open()
            displayMatch.reattach(to: window)
            updateOverlay()
            updateHostState(forceSystemMedia: true)
        }
    }

    override var isHidden: Bool {
        didSet {
            updateOverlay()
            if isHidden {
                displayMatch.clear()
            } else {
                refreshDisplayMatch()
            }
            updateHostState()
        }
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        let scale = max(1, traitCollection.displayScale)
        func pixels(_ n: CGFloat) -> UInt32 {
            guard n.isFinite, n > 0, n <= 32768 else { return 0 }
            return UInt32(n.rounded())
        }
        let sourceSize: CGSize
        switch state {
        case .active(.mpv(let session)):
            let size = session.mpv.size
            sourceSize = size == .zero ? CGSize(width: 16, height: 9) : size
        case .active(.avPlayer(let session)):
            sourceSize = session.player.currentItem?.presentationSize ?? .zero
        case .idle, .preparing, .retryBackoff, .failed, .disposed:
            sourceSize = .zero
        }
        let activeTransform = pip.isActive ? .identity : pictureTransform
        let swapsAxes = activeTransform.a == 0
        let size = giligili_picture_size(pictureFit, pixels(bounds.width * scale), pixels(bounds.height * scale),
                                    pixels(swapsAxes ? sourceSize.height : sourceSize.width),
                                    pixels(swapsAxes ? sourceSize.width : sourceSize.height))
        let width = CGFloat(size >> 32) / scale
        let height = CGFloat(size & 0xffff_ffff) / scale
        let rect = CGRect(x: bounds.midX - width / 2, y: bounds.midY - height / 2, width: width, height: height)
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        videoLayer.bounds = CGRect(x: 0, y: 0, width: swapsAxes ? height : width, height: swapsAxes ? width : height)
        videoLayer.position = CGPoint(x: rect.midX, y: rect.midY)
        videoLayer.setAffineTransform(activeTransform)
        if case .active(.mpv(let session)) = state {
            let metal = session.mpv.layer
            metal.bounds = videoLayer.bounds
            metal.position = videoLayer.position
            metal.setAffineTransform(activeTransform)
            metal.contentsScale = scale
            let drawable = CGSize(width: max(1, (metal.bounds.width * scale).rounded()),
                                  height: max(1, (metal.bounds.height * scale).rounded()))
            if metal.drawableSize != drawable {
                metal.drawableSize = drawable
                session.mpv.resize(width: Int(drawable.width), height: Int(drawable.height))
            }
        }
        let visible = bounds.intersection(rect)
        if visible.isEmpty || visible.isNull {
            overlay.frame = .zero
        } else {
            overlay.frame = bounds
            overlay.setViewport(visible.offsetBy(dx: -bounds.minX, dy: -bounds.minY),
                                crop: CGRect(x: (visible.minX - rect.minX) / width, y: (visible.minY - rect.minY) / height,
                                             width: visible.width / width, height: visible.height / height),
                                transform: activeTransform)
        }
        CATransaction.commit()
        updateOverlay()
    }

    private func updateOverlay() {
        overlay.setActive(foreground && window != nil && !isHidden && hasPlayer && !pip.isActive && source?.audioOnly != true)
    }

    private func handleSystemBrightness(level: Int, external: Bool) {
        if external && requestedLight > 0 {
            requestedLight = 0
            windowLight.restore()
            var payload: [String: Any] = [:]
            if level > 0 { payload["level"] = level }
            emitEvent("systemBrightness", payload)
        }
        emitStatus()
    }

    private func applyWindowBrightness() {
        guard !isDisposed, foreground, window != nil, !pip.isActive,
              source?.audioOnly != true,
              requestedLight > 0 else {
            windowLight.restore()
            return
        }
        windowLight.apply(screen: displayScreen, percent: requestedLight)
    }

    private func orientation(_ value: Any?) -> CGAffineTransform {
        guard let m = value as? [NSNumber], m.count == 4 else { return .identity }
        let a = CGFloat(m[0].doubleValue), b = CGFloat(m[1].doubleValue)
        let c = CGFloat(m[2].doubleValue), d = CGFloat(m[3].doubleValue)
        guard [a, b, c, d].allSatisfy({ $0 == 0 || abs($0) == 1 }),
              a * a + b * b == 1, c * c + d * d == 1, a * c + b * d == 0 else { return .identity }
        return CGAffineTransform(a: a, b: b, c: c, d: d, tx: 0, ty: 0)
    }

    func setProp(_ name: String, value: Any?) {
        guard !isDisposed else { return }
        switch name {
        case "volume":
            setVolume(value)
            return
        case "audioDelayMs":
            setAudioDelay(value)
            return
        case "windowBrightness":
            let raw = GiliGiliVideoSource.number(value) ?? 0
            requestedLight = max(0, min(100, Int(raw.rounded())))
            applyWindowBrightness()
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
            #if os(iOS)
            systemPlayback?.clearArtwork()
            #endif
            pausedLive = false
            cancelPendingPiPHandoff()
            stopPictureInPicture()
            backgroundAudioActive = false
            backgroundPauseTimer = nil
            audioReady = false
            transition(to: .idle)
            source = nil
            windowLight.restore()
            systemPlayback?.setActive(false)
            overlay.setSessionID(-1)
            updateHostState(forceSystemMedia: true)
            return
        }
        do {
            let next = try GiliGiliVideoSource(value)
            if source?.sameMedia(next) == true {
                let muteChanged = source?.muted != next.muted
                source = next
                if muteChanged && muted != next.muted { muted = next.muted; applyPlayback() }
                updateSystemPlayback(force: true)
                emitStatus()
                updateHostState(forceSystemMedia: true)
                return
            }
            pausedLive = false
            cancelPendingPiPHandoff()
            stopPictureInPicture()
            backgroundAudioActive = false
            backgroundPauseTimer = nil
            audioReady = false
            transition(to: .idle)
            #if os(iOS)
            systemPlayback?.clearArtwork()
            #endif
            source = next
            overlay.setSessionID(next.id)
            retry.resetForNewSource()
            position = next.limit > 0 && next.position >= next.limit ? 0 : next.position
            duration = next.segmentDurationMs
            speed = next.speed
            muted = next.muted
            desiredPlaying = next.playing && allowsPlayback
            applyWindowBrightness()
            open()
        } catch {
            pausedLive = false
            cancelPendingPiPHandoff()
            stopPictureInPicture()
            backgroundAudioActive = false
            backgroundPauseTimer = nil
            audioReady = false
            transition(to: .idle)
            source = nil
            windowLight.restore()
            systemPlayback?.setActive(false)
            overlay.setSessionID(-1)
            updateHostState(forceSystemMedia: true)
            var status = emptyStatus(id: (value as? [String: Any])?["id"] as? NSNumber ?? 0)
            status["phase"] = "error"
            status["errorCategory"] = "invalid_source"
            status["error"] = "播放地址或参数无效，请重新打开视频。"
            emitEvent("status", status)
        }
    }

    func command(_ name: String, value: Any?) {
        guard !isDisposed, let source else { return }
        if source.live && ["seek", "forward", "rewind", "rate", "hold"].contains(name) { return }
        switch name {
        #if os(iOS)
        case "mediaArtwork":
            guard source.systemMedia, let payload = value as? [String: Any],
                  (payload["id"] as? NSNumber)?.int64Value == source.id,
                  let jpeg = payload["jpeg"] as? String else { return }
            ensureSystemPlayback()
            systemPlayback?.setArtwork(jpeg, id: source.id) { [weak self] in
                self?.updateSystemPlayback(force: true)
            }
        #endif
        case "backgroundAudio":
            guard let id = GiliGiliVideoSource.number(value), Int64(id) == source.id else { return }
            toggleBackgroundAudio(for: source)
        case "previous", "next":
            guard !source.live, foreground, window != nil, !pip.isActive,
                  name == "next" ? source.hasNext : source.hasPrevious else { return }
            emitEvent("skip", ["id": source.id, "direction": name])
        case "statistics":
            if let request = value as? NSNumber { statistics(request) }
        case "captureFrame":
            captureFrame(value)
        case "play":
            pausedLive = false
            backgroundPauseTimer = nil
            desiredPlaying = allowsPlayback
            switch state {
            case .idle:
                open()
            case .retryBackoff:
                transition(to: .idle)
                open()
            case .failed:
                retry.resetForManualRetry()
                transition(to: .idle)
                open()
            case .preparing:
                emitStatus()
            case .active(let engine):
                if engine.isEnded {
                    if source.live {
                        transition(to: .idle)
                        open()
                    } else {
                        seek(0)
                        applyPlayback()
                    }
                } else {
                    applyPlayback()
                }
            case .disposed:
                return
            }
            updateHostState(forceSystemMedia: true)
        case "pause": pause()
        case "toggle": command(desiredPlaying ? "pause" : "play", value: nil)
        case "stop":
            pausedLive = false
            cancelPendingPiPHandoff()
            stopPictureInPicture()
            backgroundAudioActive = false
            backgroundPauseTimer = nil
            desiredPlaying = false
            releasePlaybackPreservingFailure()
            updateSystemPlayback(force: true)
            emitStatus()
            updateHostState(forceSystemMedia: true)
        case "seek": if let n = GiliGiliVideoSource.number(value), n >= 0 { seek(Int64(min(n, Double(Int64.max / 2)))) }
        case "forward": seek(currentPosition() + source.stepMs)
        case "rewind": seek(max(0, currentPosition() - source.stepMs))
        case "rate":
            if let n = GiliGiliVideoSource.number(value), (0.25...4).contains(n) {
                clearHeldSpeed()
                speed = Float(n)
                applyPlayback()
                emitStatus()
                updateHostState(forceSystemMedia: true)
            }
        case "hold":
            guard let n = GiliGiliVideoSource.number(value) else { return }
            switch state {
            case .active(.mpv(let session)):
                guard case .running(let currentHeld, let stall) = session.runState else { return }
                if n == 0 {
                    guard currentHeld != nil else { return }
                    session.runState = .running(heldSpeed: nil, stallWatchdog: stall)
                } else {
                    guard (0.25...4).contains(n), desiredPlaying, allowsPlayback, session.mpv.playing else { return }
                    session.runState = .running(heldSpeed: Float(n), stallWatchdog: stall)
                }
                applyPlayback()
                emitStatus()
            case .active(.avPlayer(let session)):
                guard case .running(let currentHeld, let stall) = session.runState else { return }
                let nextHeld: Float?
                if n == 0 {
                    guard currentHeld != nil else { return }
                    nextHeld = nil
                } else {
                    guard (0.25...4).contains(n), desiredPlaying, allowsPlayback, !session.seek.isPending,
                          session.player.timeControlStatus == .playing else { return }
                    nextHeld = Float(n)
                }
                session.runState = .running(heldSpeed: nextHeld, stallWatchdog: stall)
                if desiredPlaying, allowsPlayback, !session.seek.isPending, session.player.timeControlStatus != .paused {
                    session.player.rate = nextHeld ?? speed
                }
                emitStatus()
            case .idle, .preparing, .retryBackoff, .failed, .disposed:
                return
            }
        case "volume": setVolume(value)
        case "audioDelayMs": setAudioDelay(value)
        case "mute": muted = value as? Bool ?? true; applyPlayback(); emitStatus()
        default: break
        }
    }

    func dispose() {
        guard !isDisposed else { return }
        pausedLive = false
        cancelPendingPiPHandoff()
        pip.invalidate()
        pipHostController = nil
        backgroundAudioActive = false
        backgroundPauseTimer = nil
        windowLight.dispose()
        systemPlayback?.release()
        systemPlayback = nil
        transition(to: .disposed)
        overlay.dispose()
        for observer in notifications { NotificationCenter.default.removeObserver(observer) }
        notifications.removeAll()
        Self.registry.removeAll { $0.value == nil || $0.value === self }
        source = nil
        updateHostState(forceSystemMedia: true)
    }

    func requestPictureInPicture(controller: GiliGiliController, completion: @escaping (Bool) -> Void) {
        guard PlayerPictureInPicture.isSupported, isPipEligible, source != nil else {
            completion(false)
            return
        }
        if pip.isActive {
            completion(true)
            return
        }
        pipHostController = controller
        windowLight.restore()
        pip.onModeChanged = { [weak self, weak controller] active in
            guard let self else { return }
            #if os(iOS)
            controller?.setPiPActive(active)
            #else
            _ = (controller, active)
            #endif
            self.setNeedsLayout()
            self.updateOverlay()
            self.applyWindowBrightness()
            self.updateSystemPlayback(force: true)
            self.emitStatus()
        }
        pip.onStopped = { [weak self] restored in
            guard let self, !self.isDisposed else { return }
            if !self.foreground && !self.backgroundAudioActive && !restored {
                self.desiredPlaying = false
                self.releasePlaybackPreservingFailure()
                self.emitStatus()
            } else {
                self.updateOverlay()
                self.applyWindowBrightness()
                self.applyPlayback()
                self.emitStatus()
            }
        }
        switch state {
        case .active(.avPlayer):
            _ = updateAudio()
            pip.start(playerLayer: videoLayer, completion: completion)
        case .active(.mpv):
            cancelPendingPiPHandoff()
            position = currentPosition()
            desiredPlaying = true
            pendingPipHandoff = completion
            pipHandoffTimeout = ManagedTask(Task { @MainActor [weak self] in
                try? await Task.sleep(nanoseconds: 5_000_000_000)
                guard let self, !Task.isCancelled else { return }
                self.cancelPendingPiPHandoff()
            })
            retry.useAVPlayer = true
            transition(to: .idle)
            open()
        case .idle, .preparing, .retryBackoff, .failed, .disposed:
            completion(false)
        }
    }

    func stopPictureInPicture() {
        cancelPendingPiPHandoff()
        pip.stop()
    }

    private func cancelPendingPiPHandoff() {
        pipHandoffTimeout = nil
        if let done = pendingPipHandoff {
            pendingPipHandoff = nil
            done(false)
        }
    }

    private func continuePendingPiPHandoffIfReady() {
        guard let done = pendingPipHandoff,
              case .active(.avPlayer(let session)) = state,
              session.player.currentItem?.status == .readyToPlay,
              !session.seek.isPending else { return }
        pendingPipHandoff = nil
        pipHandoffTimeout = nil
        _ = updateAudio()
        pip.start(playerLayer: videoLayer, completion: done)
    }

    private func toggleBackgroundAudio(for source: GiliGiliVideoSource) {
        #if os(iOS)
        guard source.audioOnly, foreground, window != nil else {
            emitEvent("backgroundUnavailable", ["id": source.id])
            return
        }
        if backgroundAudioActive {
            guard source.live else { return }
            backgroundAudioActive = false
            backgroundPauseTimer = nil
            updateAudio()
            updateSystemPlayback(force: true)
            emitStatus()
            return
        }
        guard hasPlayer, isCurrentlyPlaying else {
            emitEvent("backgroundUnavailable", ["id": source.id])
            return
        }
        backgroundAudioActive = true
        backgroundPauseTimer = nil
        _ = updateAudio()
        updateSystemPlayback(force: true)
        emitStatus()
        #else
        emitEvent("backgroundUnavailable", ["id": source.id])
        #endif
    }

    private func scheduleBackgroundPauseGraceIfNeeded() {
        guard backgroundAudioActive, !foreground, !desiredPlaying else {
            backgroundPauseTimer = nil
            return
        }
        backgroundPauseTimer = ManagedTask(Task { @MainActor [weak self] in
            try? await Task.sleep(nanoseconds: 60_000_000_000)
            guard let self, !Task.isCancelled, self.backgroundAudioActive, !self.foreground, !self.desiredPlaying else {
                return
            }
            self.backgroundAudioActive = false
            self.releasePlaybackPreservingFailure()
            self.updateSystemPlayback(force: true)
            self.emitStatus()
        })
    }

    private func suspend() {
        guard !isDisposed else { return }
        pausedLive = false
        windowLight.restore()
        foreground = false
        if backgroundAudioActive || pip.isActive || pip.isStarting {
            updateOverlay()
            updateSystemPlayback(force: false)
            scheduleBackgroundPauseGraceIfNeeded()
            emitStatus()
            return
        }
        cancelPendingPiPHandoff()
        desiredPlaying = false
        releasePlaybackPreservingFailure()
        emitStatus()
        updateHostState(forceSystemMedia: true)
    }

    private func pause() {
        guard !isDisposed else { return }
        clearHeldSpeed()
        desiredPlaying = false
        if source?.live == true {
            pausedLive = foreground && window != nil
            releasePlaybackPreservingFailure()
            updateSystemPlayback(force: true)
            emitStatus()
            updateHostState(forceSystemMedia: true)
            return
        }
        switch state {
        case .active(.mpv):
            applyPlayback()
            scheduleBackgroundPauseGraceIfNeeded()
            emitStatus()
        case .active(.avPlayer(let session)):
            session.player.pause()
            updateAudio()
            updateProgress()
            updateSystemPlayback(force: true)
            scheduleBackgroundPauseGraceIfNeeded()
            emitStatus()
        case .idle, .preparing, .retryBackoff, .failed:
            updateAudio()
            updateSystemPlayback(force: true)
            emitStatus()
        case .disposed:
            return
        }
        updateHostState(forceSystemMedia: true)
    }

    private func clearHeldSpeed() {
        switch state {
        case .active(.mpv(let session)):
            if case .running(_, let stall) = session.runState {
                session.runState = .running(heldSpeed: nil, stallWatchdog: stall)
            }
        case .active(.avPlayer(let session)):
            if case .running(_, let stall) = session.runState {
                session.runState = .running(heldSpeed: nil, stallWatchdog: stall)
            }
        case .idle, .preparing, .retryBackoff, .failed, .disposed:
            break
        }
    }

    private func currentPreparation(token: Int) -> PreparationSession? {
        guard generation == token, case .preparing(let prep) = state, prep.token == token else { return nil }
        return prep
    }

    private func currentAVPlayer(token: Int) -> AVPlayerSession? {
        guard generation == token, case .active(.avPlayer(let session)) = state, session.token == token else { return nil }
        return session
    }

    private func open() {
        guard case .idle = state, allowsPlayback, (window != nil || backgroundAudioActive), let source else { return }
        if source.live && !desiredPlaying { emitStatus(); return }
        pausedLive = false
        generation += 1
        let token = generation
        let selected = retry.candidate
        retry.attempted.insert(selected)
        let openedAt = ProcessInfo.processInfo.systemUptime
        let server: GiliGiliMediaRelay? = source.local ? nil : GiliGiliMediaRelay(source: source)
        let watchdog = ManagedTask(Task { @MainActor [weak self] in
            try? await Task.sleep(nanoseconds: 10_000_000_000)
            guard let self, !Task.isCancelled else { return }
            self.handleStartupTimeout(token: token)
        })
        let prep = PreparationSession(token: token, relay: server, openedAt: openedAt,
                                      openingTrack: source.audioOnly ? .audio : .video, watchdog: watchdog)
        state = .preparing(prep)
        prep.task = ManagedTask(Task { @MainActor [weak self] in
            do {
                let base: URL?
                if let server {
                    base = try await server.start()
                    try Task.checkCancellation()
                    guard let self, self.currentPreparation(token: token) != nil else {
                        server.stop()
                        return
                    }
                    _ = self
                } else {
                    base = nil
                }
                guard let self, let current = self.currentPreparation(token: token) else {
                    server?.stop()
                    return
                }
                if !self.retry.useAVPlayer && source.limit == 0 && !source.preview,
                   let mpv = MpvPlayback(audioOnly: source.audioOnly) {
                    self.activateMpv(from: current, mpv: mpv, source: source, base: base, selected: selected)
                    return
                }
                if source.local {
                    let item = try await self.buildLocalAVItem(for: source, prep: current, token: token, selected: selected)
                    try Task.checkCancellation()
                    guard self.currentPreparation(token: token) != nil else { return }
                    self.installAVPlayer(from: current, item: item, indexedDuration: nil)
                    return
                }
                guard let server, let base else { throw GiliGiliMediaFailure.network }
                if source.audioOnly && !source.live {
                    guard source.audio.indices.contains(selected) else { throw GiliGiliMediaFailure.invalid }
                    let audioURL = server.localURL(base: base, track: "audio", index: selected)
                    let audioAsset = AVURLAsset(url: audioURL)
                    current.assets = [audioAsset]
                    self.installAVPlayer(from: current, item: AVPlayerItem(asset: audioAsset), indexedDuration: nil)
                    return
                }
                if source.indexable && !self.retry.fallbackComposition {
                    do {
                        let (playlist, actual, duration) = try await server.indexedVOD(base: base, candidate: selected)
                        try Task.checkCancellation()
                        guard self.currentPreparation(token: token) != nil else {
                            server.stop()
                            return
                        }
                        self.retry.candidate = actual
                        self.retry.attempted.insert(actual)
                        current.openingTrack = nil
                        #if GILIGILI_TESTS
                        fputs("[giligili] indexed candidate=\(actual) duration=\(Int(duration * 1000))\n", stderr)
                        #endif
                        #if GILIGILI_TESTS && targetEnvironment(simulator)
                        if source.muted && ProcessInfo.processInfo.environment["GILIGILI_VIDEO_ONLY"] == "1" {
                            fputs("[giligili] simulator diagnostic: video-only VOD\n", stderr)
                            let video = playlist.deletingLastPathComponent().appendingPathComponent("video.m3u8")
                            self.installAVPlayer(from: current, item: AVPlayerItem(url: video), indexedDuration: duration)
                            return
                        }
                        #endif
                        self.installAVPlayer(from: current, item: AVPlayerItem(url: playlist), indexedDuration: duration)
                        return
                    } catch is CancellationError {
                        throw CancellationError()
                    } catch {
                        try Task.checkCancellation()
                        guard self.currentPreparation(token: token) != nil else {
                            server.stop()
                            return
                        }
                        #if GILIGILI_TESTS
                        fputs("[giligili] composition fallback=\(error as? GiliGiliMediaFailure == .network ? "network" : "index")\n", stderr)
                        #endif
                    }
                }
                let audioCount = max(1, source.audio.count)
                let videoURL = server.localURL(base: base, track: "video", index: selected / audioCount)
                let videoAsset = AVURLAsset(url: videoURL)
                current.assets = [videoAsset]
                let item: AVPlayerItem
                if source.audio.isEmpty {
                    item = AVPlayerItem(asset: videoAsset)
                } else {
                    let audioURL = server.localURL(base: base, track: "audio", index: selected % audioCount)
                    let audioAsset = AVURLAsset(url: audioURL)
                    current.assets.append(audioAsset)
                    item = try await self.composeSplitTracks(videoAsset: videoAsset, audioAsset: audioAsset,
                                                             source: source, prep: current, token: token)
                }
                try Task.checkCancellation()
                guard self.currentPreparation(token: token) != nil else {
                    server.stop()
                    return
                }
                self.installAVPlayer(from: current, item: item, indexedDuration: nil)
            } catch is CancellationError {
                server?.stop()
            } catch {
                guard let self, self.currentPreparation(token: token) != nil else {
                    server?.stop()
                    return
                }
                self.failed(category: error is GiliGiliMediaFailure ? "format" : "network")
            }
        })
        emitStatus()
    }

    private func buildLocalAVItem(for source: GiliGiliVideoSource, prep: PreparationSession,
                                  token: Int, selected: Int) async throws -> AVPlayerItem {
        if source.audioOnly {
            guard let raw = source.audio.first else { throw GiliGiliMediaFailure.invalid }
            let verified = try GiliGiliVideoSource.verifiedLocalFile(raw, root: source.localRoot)
            let asset = AVURLAsset(url: verified)
            prep.assets = [asset]
            return AVPlayerItem(asset: asset)
        }
        if !source.segments.isEmpty {
            var segmentInputs: [GiliGiliSegmentTrack] = []
            segmentInputs.reserveCapacity(source.segments.count)
            for segment in source.segments {
                try Task.checkCancellation()
                let verified = try GiliGiliVideoSource.verifiedLocalFile(segment.url, root: source.localRoot)
                let asset = AVURLAsset(url: verified)
                prep.assets.append(asset)
                guard let video = try await asset.loadTracks(withMediaType: .video).first else {
                    throw GiliGiliMediaFailure.format
                }
                let videoRange = try await video.load(.timeRange)
                let transform = try await video.load(.preferredTransform)
                let audio = try await asset.loadTracks(withMediaType: .audio).first
                let audioRange = audio != nil ? try await audio!.load(.timeRange) : nil
                try Task.checkCancellation()
                guard currentPreparation(token: token) != nil else { throw CancellationError() }
                segmentInputs.append(GiliGiliSegmentTrack(video: video, videoRange: videoRange,
                                                         audio: audio, audioRange: audioRange, transform: transform))
            }
            let input = GiliGiliSegmentCompositionInput(segments: segmentInputs)
            let building = Task.detached(priority: .userInitiated) { try input.build() }
            let composition = try await withTaskCancellationHandler(operation: {
                try await building.value
            }, onCancel: { building.cancel() })
            try Task.checkCancellation()
            return AVPlayerItem(asset: composition.asset)
        }
        let audioCount = max(1, source.audio.count)
        let videoIndex = selected / audioCount
        guard source.video.indices.contains(videoIndex) else { throw GiliGiliMediaFailure.invalid }
        let verifiedVideo = try GiliGiliVideoSource.verifiedLocalFile(source.video[videoIndex], root: source.localRoot)
        let videoAsset = AVURLAsset(url: verifiedVideo)
        prep.assets = [videoAsset]
        if source.audio.isEmpty {
            return AVPlayerItem(asset: videoAsset)
        }
        let audioIndex = selected % audioCount
        guard source.audio.indices.contains(audioIndex) else { throw GiliGiliMediaFailure.invalid }
        let verifiedAudio = try GiliGiliVideoSource.verifiedLocalFile(source.audio[audioIndex], root: source.localRoot)
        let audioAsset = AVURLAsset(url: verifiedAudio)
        prep.assets.append(audioAsset)
        return try await composeSplitTracks(videoAsset: videoAsset, audioAsset: audioAsset,
                                            source: source, prep: prep, token: token)
    }

    private func composeSplitTracks(videoAsset: AVURLAsset, audioAsset: AVURLAsset,
                                    source: GiliGiliVideoSource, prep: PreparationSession,
                                    token: Int) async throws -> AVPlayerItem {
        async let pendingAudio = audioAsset.loadTracks(withMediaType: .audio)
        guard let video = try await videoAsset.loadTracks(withMediaType: .video).first else {
            throw GiliGiliMediaFailure.format
        }
        let videoRange = try await video.load(.timeRange)
        let transform = try await video.load(.preferredTransform)
        try Task.checkCancellation()
        guard currentPreparation(token: token) != nil else { throw CancellationError() }
        prep.openingTrack = .audio
        guard let audio = try await pendingAudio.first else { throw GiliGiliMediaFailure.format }
        let audioRange = try await audio.load(.timeRange)
        try Task.checkCancellation()
        guard currentPreparation(token: token) != nil else { throw CancellationError() }
        prep.openingTrack = nil
        let origin = CMTimeMinimum(videoRange.start, audioRange.start)
        let end = CMTimeMinimum(CMTimeRangeGetEnd(videoRange), CMTimeRangeGetEnd(audioRange))
        let length = CMTimeSubtract(end, origin).seconds
        let mismatch = abs(videoRange.duration.seconds - audioRange.duration.seconds)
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
        return AVPlayerItem(asset: composition.asset)
    }

    private func handleStartupTimeout(token: Int) {
        guard generation == token else { return }
        switch state {
        case .preparing(let prep):
            guard prep.token == token else { return }
            failed(category: "timeout")
        case .active(.mpv(let session)):
            guard session.token == token else { return }
            #if GILIGILI_TESTS
            fputs("[giligili] mpv startup timeout\n", stderr)
            #endif
            retryWithAVPlayer()
        case .active(.avPlayer(let session)):
            guard session.token == token else { return }
            if session.player.currentItem?.status != .readyToPlay || (!session.firstFrame.isRendered && !audioReady && desiredPlaying) {
                failed(category: "timeout")
            }
        case .idle, .retryBackoff, .failed, .disposed:
            return
        }
    }

    private func activateMpv(from prep: PreparationSession, mpv: MpvPlayback, source: GiliGiliVideoSource,
                             base: URL?, selected: Int) {
        let token = prep.token
        let watchdog = prep.watchdog
        prep.watchdog = nil
        prep.task = nil
        let session = MpvSession(token: token, relay: prep.relay, mpv: mpv, openedAt: prep.openedAt, watchdog: watchdog)
        state = .active(.mpv(session))
        if !source.audioOnly {
            layer.insertSublayer(mpv.layer, above: videoLayer)
            setNeedsLayout()
            layoutIfNeeded()
            overlay.attach(nil, mpv: mpv)
        }
        updateOverlay()
        let started = mpv.start(source: source, server: prep.relay, base: base, candidate: selected,
                                position: position, speed: speed, volume: muted ? 0 : volume,
                                audioDelayMs: audioDelayMs) { [weak self] event in
            guard let self else { return }
            self.receivePlayback(token: token, event: event)
        }
        guard started else { retryWithAVPlayer(); return }
        ensureSystemPlayback()
        applyPlayback()
        updateSystemPlayback(force: true)
        emitStatus()
    }

    private func captureFrame(_ value: Any?) {
        guard let source else { return }
        if let dict = value as? [String: Any], let id = GiliGiliVideoSource.number(dict["id"]), Int64(id) != source.id {
            return
        }
        #if os(iOS)
        guard !source.audioOnly, foreground, window != nil else {
            emitEvent("screenshot", ["id": source.id, "ok": false, "message": "当前画面不可截图"])
            return
        }
        let image: UIImage?
        switch state {
        case .active(.avPlayer(let session)):
            image = captureAVPlayerImage(session: session)
        case .active(.mpv(let session)):
            image = session.mpv.captureImage(in: self)
        case .idle, .preparing, .retryBackoff, .failed, .disposed:
            image = nil
        }
        guard let image else {
            emitEvent("screenshot", ["id": source.id, "ok": false, "message": "当前画面暂未就绪"])
            return
        }
        let sessionId = source.id
        let title = (value as? [String: Any])?["title"] as? String ?? ""
        saveScreenshotImage(image, title: title, sessionId: sessionId)
        #else
        emitEvent("screenshot", ["id": source.id, "ok": false, "message": "当前设备不支持截图"])
        #endif
    }

    #if os(iOS)
    private func captureAVPlayerImage(session: AVPlayerSession) -> UIImage? {
        if let output = session.videoOutput, let item = session.player.currentItem {
            let time = item.currentTime()
            if let buffer = output.copyPixelBuffer(forItemTime: time, itemTimeForDisplay: nil) {
                let ci = CIImage(cvPixelBuffer: buffer)
                let context = CIContext()
                if let cg = context.createCGImage(ci, from: ci.extent) {
                    return UIImage(cgImage: cg)
                }
            }
        }
        guard !bounds.isEmpty else { return nil }
        let renderer = UIGraphicsImageRenderer(bounds: bounds)
        return renderer.image { ctx in
            if !drawHierarchy(in: bounds, afterScreenUpdates: false) {
                layer.render(in: ctx.cgContext)
            }
        }
    }

    private func saveScreenshotImage(_ image: UIImage, title: String, sessionId: Int64) {
        let saveFallback: @Sendable () -> (Bool, String) = {
            guard let data = image.pngData(),
                  let docs = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask).first else {
                return (false, "无法导出截图")
            }
            let dir = docs.appendingPathComponent("Screenshots", isDirectory: true)
            try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
            let safe = title.replacingOccurrences(of: "[^\\w\\u{4e00}-\\u{9fff}-]+", with: "_", options: .regularExpression)
            let prefix = safe.isEmpty ? "GiliGili" : String(safe.prefix(32))
            let stamp = Int(Date().timeIntervalSince1970)
            let file = dir.appendingPathComponent("\(prefix)_\(stamp).png")
            do {
                try data.write(to: file, options: .atomic)
                return (true, "截图已保存到应用文档")
            } catch {
                return (false, "保存截图失败")
            }
        }
        let finish: @Sendable (Bool) -> Void = { [weak self] savedToAlbum in
            Task { @MainActor [weak self] in
                guard self?.isDisposed == false else { return }
                let result = savedToAlbum
                    ? (true, "截图已保存到相册")
                    : await Task.detached(priority: .utility, operation: saveFallback).value
                guard let self, !self.isDisposed else { return }
                self.emitEvent("screenshot", ["id": sessionId, "ok": result.0, "message": result.1])
            }
        }
        PHPhotoLibrary.requestAuthorization(for: .addOnly) { status in
            if status == .authorized || status == .limited {
                PHPhotoLibrary.shared().performChanges({
                    PHAssetChangeRequest.creationRequestForAsset(from: image)
                }) { success, _ in
                    finish(success)
                }
            } else {
                finish(false)
            }
        }
    }
    #endif

    private func installAVPlayer(from prep: PreparationSession, item: AVPlayerItem, indexedDuration: Double?) {
        guard let source else { return }
        let token = prep.token
        let watchdog = prep.watchdog
        prep.watchdog = nil
        let assets = prep.assets
        prep.assets.removeAll()
        prep.task = nil
        if source.limit > 0 { item.forwardPlaybackEndTime = CMTime(value: source.limit, timescale: 1000) }
        item.preferredForwardBufferDuration = Double(source.buffer?["seconds"] ?? 8)
        let videoOutput: AVPlayerItemVideoOutput?
        if source.audioOnly {
            videoOutput = nil
        } else {
            let output = AVPlayerItemVideoOutput(pixelBufferAttributes: [
                kCVPixelBufferPixelFormatTypeKey as String: kCVPixelFormatType_32BGRA
            ])
            item.add(output)
            videoOutput = output
        }
        let player = AVPlayer(playerItem: item)
        player.automaticallyWaitsToMinimizeStalling = true
        player.allowsExternalPlayback = false
        let session = AVPlayerSession(token: token, relay: prep.relay, player: player, videoOutput: videoOutput,
                                      assets: assets, openedAt: prep.openedAt, indexedDuration: indexedDuration, watchdog: watchdog)
        state = .active(.avPlayer(session))
        videoLayer.player = source.audioOnly ? nil : player
        if !source.audioOnly {
            overlay.attach(player)
        }
        updateOverlay()
        ensureSystemPlayback()
        session.observations.append(item.observe(\.status, options: [.initial, .new]) { [weak self] item, _ in
            Task { @MainActor in
                guard let self, let active = self.currentAVPlayer(token: token) else { return }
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
                    self.refreshAVPlayerDisplayMatch(session: active, item: item)
                    if source.audioOnly {
                        self.audioReady = true
                        active.watchdog?.cancel()
                        active.watchdog = nil
                    }
                    if case .awaitingReady = active.seek {
                        if source.live {
                            active.seek = .idle
                            self.applyPlayback()
                            self.latchAVPlayerFirstFrameIfReady()
                            self.continuePendingPiPHandoffIfReady()
                        } else {
                            self.duration = self.milliseconds(item.duration)
                            if let expected = active.indexedDuration,
                               self.duration > 0 && abs(expected * 1000 - Double(self.duration)) > 1000 {
                                self.failed(category: "duration")
                                return
                            }
                            self.seek(self.position)
                        }
                    } else {
                        self.continuePendingPiPHandoffIfReady()
                    }
                }
                self.updateSystemPlayback(force: false)
                self.emitStatus()
            }
        })
        session.observations.append(item.observe(\.duration, options: [.new]) { [weak self] item, _ in
            let value = item.duration
            Task { @MainActor in
                guard let self, self.currentAVPlayer(token: token) != nil else { return }
                let known = self.milliseconds(value)
                if known > 0 {
                    self.duration = known
                    self.updateSystemPlayback(force: false)
                    self.emitStatus()
                }
            }
        })
        session.observations.append(item.observe(\.presentationSize, options: [.new]) { [weak self] _, _ in
            Task { @MainActor in
                guard let self, self.currentAVPlayer(token: token) != nil else { return }
                self.setNeedsLayout()
                self.latchAVPlayerFirstFrameIfReady()
                self.emitStatus()
            }
        })
        session.observations.append(player.observe(\.timeControlStatus, options: [.new]) { [weak self] _, _ in
            Task { @MainActor in
                guard let self, self.currentAVPlayer(token: token) != nil else { return }
                self.updateProgress()
                self.latchAVPlayerFirstFrameIfReady()
                self.updateSystemPlayback(force: false)
                self.emitStatus()
            }
        })
        session.observations.append(videoLayer.observe(\.isReadyForDisplay, options: [.initial, .new]) { [weak self] layer, _ in
            let ready = layer.isReadyForDisplay
            Task { @MainActor in
                guard let self, self.currentAVPlayer(token: token) != nil, ready else { return }
                self.setNeedsLayout()
                self.latchAVPlayerFirstFrameIfReady()
                self.continuePendingPiPHandoffIfReady()
                self.emitStatus()
            }
        })
        session.itemNotifications.append(NotificationCenter.default.addObserver(forName: .AVPlayerItemDidPlayToEndTime, object: item, queue: .main) { [weak self] _ in
            Task { @MainActor in
                guard let self, let active = self.currentAVPlayer(token: token) else { return }
                active.runState = .ended
                self.desiredPlaying = false
                if self.backgroundAudioActive {
                    self.backgroundAudioActive = false
                    self.backgroundPauseTimer = nil
                }
                self.updateAudio()
                self.updateProgress()
                self.updateSystemPlayback(force: true)
                self.emitStatus()
            }
        })
        session.itemNotifications.append(NotificationCenter.default.addObserver(forName: .AVPlayerItemFailedToPlayToEndTime, object: item, queue: .main) { [weak self] note in
            let rawError = note.userInfo?[AVPlayerItemFailedToPlayToEndTimeErrorKey] as? Error
            let category = GiliGiliVideoSurface.classifyPlaybackError(rawError)
            #if GILIGILI_TESTS
            let error = rawError as NSError?
            let cause = error?.userInfo[NSUnderlyingErrorKey] as? NSError
            let status = (note.object as? AVPlayerItem)?.errorLog()?.events.last?.errorStatusCode
            fputs("[giligili] play failed posix=\(error?.domain == NSPOSIXErrorDomain) code=\(error?.code ?? 0) underlying=\(cause?.code ?? 0) status=\(status ?? 0) category=\(category)\n", stderr)
            #endif
            Task { @MainActor in
                guard let self, self.currentAVPlayer(token: token) != nil else { return }
                self.failed(category: category)
            }
        })
        applyPlayback()
        refreshAVPlayerDisplayMatch(session: session, item: item)
        latchAVPlayerFirstFrameIfReady()
        updateSystemPlayback(force: true)
        emitStatus()
    }

    private func refreshAVPlayerDisplayMatch(session: AVPlayerSession, item: AVPlayerItem) {
        #if os(tvOS)
        let token = session.token
        let asset = item.asset
        session.displayMatchTask?.cancel()
        session.displayMatchTask = ManagedTask(Task { @MainActor [weak self] in
            let criteria = await GiliGiliDisplayMatch.resolveCriteria(for: asset)
            guard !Task.isCancelled, let self,
                  self.currentAVPlayer(token: token) != nil,
                  self.foreground, !self.isHidden else { return }
            self.displayMatch.applyAssetCriteria(criteria, in: self.window)
        })
        #else
        _ = (session, item)
        #endif
    }

    private func refreshDisplayMatch() {
        guard foreground, !isHidden, let window else {
            displayMatch.clear()
            return
        }
        switch state {
        case .active(.mpv(let session)):
            displayMatch.updateMpv(facts: session.mpv.facts, in: window)
        case .active(.avPlayer(let session)):
            displayMatch.reattach(to: window)
            if let item = session.player.currentItem {
                refreshAVPlayerDisplayMatch(session: session, item: item)
            }
        case .idle, .preparing, .retryBackoff, .failed, .disposed:
            displayMatch.clear()
        }
    }

    private func latchAVPlayerFirstFrameIfReady() {
        guard case .active(.avPlayer(let session)) = state,
              case .pending = session.firstFrame,
              !session.seek.isPending,
              videoLayer.isReadyForDisplay else { return }
        let size = session.player.currentItem?.presentationSize ?? .zero
        guard size.width.isFinite, size.height.isFinite, size.width > 0, size.height > 0 else { return }
        let elapsed = max(0, Int64((ProcessInfo.processInfo.systemUptime - session.openedAt) * 1000))
        session.firstFrame = .rendered(ms: elapsed)
        if session.player.currentItem?.status == .readyToPlay {
            session.watchdog?.cancel()
            session.watchdog = nil
        }
    }

    private func receivePlayback(token: Int, event: MpvPlayback.PollEvent) {
        guard case .active(.mpv(let session)) = state,
              session.token == token,
              generation == token,
              let source else { return }
        let mpv = session.mpv
        if mpv.phase == .failed || (!source.live && mpv.duration > 0 && !source.acceptsDuration(Double(mpv.duration) / 1000)) {
            retryWithAVPlayer()
            return
        }
        if mpv.firstFrame, case .pending = session.firstFrame {
            let elapsed = max(0, Int64((ProcessInfo.processInfo.systemUptime - session.openedAt) * 1000))
            session.firstFrame = .rendered(ms: elapsed)
            session.watchdog?.cancel()
            session.watchdog = nil
        }
        if source.audioOnly && (mpv.phase == .playing || mpv.phase == .paused) && !audioReady {
            audioReady = true
            session.watchdog?.cancel()
            session.watchdog = nil
        }
        if mpv.duration > 0 { duration = mpv.duration }
        let isBuffering: Bool
        switch mpv.phase {
        case .ended:
            session.runState = .ended
            desiredPlaying = false
            if backgroundAudioActive {
                backgroundAudioActive = false
                backgroundPauseTimer = nil
            }
            updateAudio()
            isBuffering = false
        case .buffering:
            isBuffering = true
        case .playing, .paused:
            isBuffering = false
        case .failed:
            retryWithAVPlayer()
            return
        }
        updateStallWatchdog(waiting: !session.runState.isEnded && isBuffering && (session.firstFrame.isRendered || audioReady))
        if foreground && !isHidden {
            displayMatch.updateMpv(facts: mpv.facts, in: window)
        }
        if event.resized { setNeedsLayout() }
        overlay.clockChanged()
        updateSystemPlayback(force: false)
        emitStatus()
    }

    private func retryWithAVPlayer() {
        retry.useAVPlayer = true
        transition(to: .idle)
        open()
    }

    private func seek(_ requested: Int64) {
        var target = max(0, requested)
        if let source, source.limit > 0 { target = min(target, source.limit) }
        if duration > 0 { target = min(target, duration) }
        position = target
        switch state {
        case .active(.mpv(let session)):
            if case .ended = session.runState {
                session.runState = .running(heldSpeed: nil, stallWatchdog: nil)
            }
            session.mpv.seek(target)
            overlay.clockChanged()
            emitStatus()
        case .active(.avPlayer(let session)):
            if case .ended = session.runState {
                session.runState = .running(heldSpeed: nil, stallWatchdog: nil)
            }
            switch session.seek {
            case .awaitingReady:
                if session.player.currentItem?.status == .readyToPlay {
                    startAVSeek(session: session, target: target)
                } else {
                    emitStatus()
                }
            case .seeking, .idle:
                startAVSeek(session: session, target: target)
            }
        case .idle, .preparing, .retryBackoff, .failed:
            emitStatus()
        case .disposed:
            return
        }
        updateHostState(forceSystemMedia: true)
    }

    private func startAVSeek(session: AVPlayerSession, target: Int64) {
        let token = session.token
        seekRevision += 1
        let revision = seekRevision
        session.seek = .seeking(revision: revision, target: target)
        session.player.seek(
            to: CMTime(value: target, timescale: 1000),
            toleranceBefore: .zero,
            toleranceAfter: CMTime(value: 50, timescale: 1000)
        ) { [weak self] _ in
            Task { @MainActor in
                guard let self else { return }
                self.completeAVSeek(token: token, revision: revision)
            }
        }
    }

    private func completeAVSeek(token: Int, revision: Int) {
        guard case .active(.avPlayer(let session)) = state,
              session.token == token,
              generation == token,
              case .seeking(let activeRevision, _) = session.seek,
              activeRevision == revision else { return }
        session.seek = .idle
        applyPlayback()
        latchAVPlayerFirstFrameIfReady()
        continuePendingPiPHandoffIfReady()
        updateSystemPlayback(force: true)
        emitStatus()
    }

    private func setVolume(_ value: Any?) {
        guard let n = GiliGiliVideoSource.number(value), n.isFinite else { return }
        let next = Float(min(1, max(0, n)))
        guard next != volume else { return }
        let edge = (volume == 0) != (next == 0)
        volume = next
        switch state {
        case .active(.mpv):
            applyPlayback()
            emitStatus()
        case .active(.avPlayer(let session)):
            session.player.volume = source?.adjustedVolume(volume) ?? volume
            session.player.isMuted = muted || volume == 0
            if edge && !muted { applyPlayback(); emitStatus() }
        case .idle, .preparing, .retryBackoff, .failed, .disposed:
            return
        }
    }

    static func parseAudioDelayMs(_ value: Any?) -> Int {
        guard let n = GiliGiliVideoSource.number(value) else { return 0 }
        let clamped = min(Double(MpvPlayback.audioDelayMaxMs), max(Double(MpvPlayback.audioDelayMinMs), n.rounded()))
        return MpvPlayback.clampAudioDelayMs(Int(clamped))
    }

    private func setAudioDelay(_ value: Any?) {
        let next = Self.parseAudioDelayMs(value)
        guard next != audioDelayMs else { return }
        audioDelayMs = next
        if case .active(.mpv(let session)) = state {
            session.mpv.setAudioDelay(ms: audioDelayMs)
        }
    }

    private nonisolated static func classifyPlaybackError(_ error: Error?) -> String {
        if (error as? AVError)?.code == .decoderNotFound { return "decoder" }
        if PlaybackAudio.isAudioOutputError(error as NSError?) { return "audio_output" }
        return "playback"
    }

    private func applyPlayback() {
        switch state {
        case .active(.mpv(let session)):
            let ready = updateAudio()
            let shouldPlay = desiredPlaying && allowsPlayback && !session.runState.isEnded
                && (ready || PlaybackAudio.shared.isActive(for: self))
            session.mpv.apply(
                play: shouldPlay,
                speed: session.runState.heldSpeed ?? speed,
                volume: muted ? 0 : volume
            )
            overlay.clockChanged()
            updateSystemPlayback(force: false)
        case .active(.avPlayer(let session)):
            session.player.volume = source?.adjustedVolume(volume) ?? volume
            session.player.isMuted = muted || volume == 0
            let ready = updateAudio()
            let canPlay = desiredPlaying && allowsPlayback && !session.runState.isEnded && !session.seek.isPending
            if ready && canPlay {
                session.player.playImmediately(atRate: session.runState.heldSpeed ?? speed)
            } else if !(canPlay && PlaybackAudio.shared.isActive(for: self)) {
                session.player.pause()
            }
            updateProgress()
            updateSystemPlayback(force: false)
        case .idle, .preparing, .retryBackoff, .failed, .disposed:
            return
        }
    }

    private func ensureSystemPlayback() {
        guard systemPlayback == nil else { return }
        systemPlayback = SystemPlayback { [weak self] name, args in
            guard let self, !self.isDisposed, let source = self.source, self.allowsPlayback else { return }
            guard source.systemMedia || self.backgroundAudioActive else { return }
            var resolved = name
            if source.seekTrackKeys && (name == "previous" || name == "next") {
                if source.live || !self.currentSeekable() { return }
                resolved = name == "next" ? "forward" : "rewind"
            }
            if resolved == "seek" || resolved == "forward" || resolved == "rewind" {
                self.externalSeekRevision &+= 1
            }
            self.command(resolved, value: args)
        }
    }

    private func currentSeekable() -> Bool {
        switch state {
        case .active(.mpv(let session)):
            return session.mpv.seekable
        case .active(.avPlayer(let session)):
            guard let ranges = session.player.currentItem?.seekableTimeRanges else { return false }
            return !ranges.isEmpty
        case .idle, .preparing, .retryBackoff, .failed, .disposed:
            return false
        }
    }

    private func updateSystemPlayback(force: Bool) {
        guard let systemPlayback else { return }
        guard let source, hasPlayer, (source.systemMedia || backgroundAudioActive) else {
            systemPlayback.setActive(false)
            return
        }
        systemPlayback.setActive(true)
        let seekable = currentSeekable()
        let seekKeys = source.seekTrackKeys && !source.live && seekable
        let skip = !source.seekTrackKeys && foreground && !pip.isActive && !source.live
        let baseDuration = duration > 0 ? duration : source.segmentDurationMs
        let known = source.limit > 0 ? min(baseDuration, source.limit) : baseDuration
        let currentRate: Float
        switch state {
        case .active(.mpv(let session)): currentRate = session.mpv.speed
        case .active(.avPlayer(let session)): currentRate = isCurrentlyPlaying ? session.player.rate : speed
        case .idle, .preparing, .retryBackoff, .failed, .disposed: currentRate = speed
        }
        systemPlayback.update(
            SystemPlayback.Snapshot(
                title: source.title,
                artist: source.artist,
                id: source.id,
                durationMs: source.live ? 0 : known,
                positionMs: source.live ? 0 : currentPosition(),
                playing: isCurrentlyPlaying,
                rate: currentRate > 0 ? currentRate : speed,
                live: source.live,
                seekable: seekable,
                canGoBack: seekKeys || (skip && source.hasPrevious),
                canAdvance: seekKeys || (skip && source.hasNext),
                stepMs: source.stepMs
            ),
            force: force
        )
    }

    private func isActive(token: Int) -> Bool {
        guard generation == token else { return false }
        switch state {
        case .active(let engine): return engine.token == token
        case .idle, .preparing, .retryBackoff, .failed, .disposed: return false
        }
    }

    @discardableResult
    private func updateAudio() -> Bool {
        let audio = PlaybackAudio.shared
        let token: Int
        switch state {
        case .active(let engine) where !engine.isEnded:
            token = engine.token
        case .active, .idle, .preparing, .retryBackoff, .failed, .disposed:
            audio.deactivate(self)
            return false
        }
        guard desiredPlaying, allowsPlayback else {
            if !backgroundAudioActive && !pip.isActive && !pip.isStarting {
                audio.deactivate(self)
            }
            return false
        }
        let mixing = (muted || volume == 0) && !backgroundAudioActive && !pip.isActive && !pip.isStarting && source?.audioOnly != true
        return audio.activate(self, mixing: mixing) { [weak self] ready in
            guard let self, self.isActive(token: token) else { return }
            if ready {
                self.applyPlayback()
                self.emitStatus()
            } else {
                self.reportFailure("audio_session", "无法启用音频输出，请检查声音设备后重试。")
            }
        }
    }

    private func nextRunState(_ current: EngineRunState, token: Int, waiting: Bool) -> EngineRunState {
        guard case .running(let heldSpeed, let existing) = current else { return current }
        if waiting && desiredPlaying && allowsPlayback {
            if existing != nil { return current }
            let before = currentPosition()
            let task = ManagedTask(Task { @MainActor [weak self] in
                try? await Task.sleep(nanoseconds: 20_000_000_000)
                guard let self, !Task.isCancelled else { return }
                self.handleStallTimeout(token: token, before: before)
            })
            return .running(heldSpeed: heldSpeed, stallWatchdog: task)
        }
        return existing == nil ? current : .running(heldSpeed: heldSpeed, stallWatchdog: nil)
    }

    private func updateStallWatchdog(waiting: Bool) {
        switch state {
        case .active(.mpv(let session)):
            session.runState = nextRunState(session.runState, token: session.token, waiting: waiting)
        case .active(.avPlayer(let session)):
            session.runState = nextRunState(session.runState, token: session.token, waiting: waiting)
        case .idle, .preparing, .retryBackoff, .failed, .disposed:
            return
        }
    }

    private func handleStallTimeout(token: Int, before: Int64) {
        guard generation == token else { return }
        switch state {
        case .active(.mpv(let session)):
            guard session.token == token, case .running(let heldSpeed, _) = session.runState else { return }
            session.runState = .running(heldSpeed: heldSpeed, stallWatchdog: nil)
            guard desiredPlaying, currentPosition() <= before + 250 else { return }
            if session.mpv.phase == .buffering { retryWithAVPlayer() }
        case .active(.avPlayer(let session)):
            guard session.token == token, case .running(let heldSpeed, _) = session.runState else { return }
            session.runState = .running(heldSpeed: heldSpeed, stallWatchdog: nil)
            guard desiredPlaying, currentPosition() <= before + 250 else { return }
            if session.player.timeControlStatus == .waitingToPlayAtSpecifiedRate {
                failed(category: "timeout")
            }
        case .idle, .preparing, .retryBackoff, .failed, .disposed:
            return
        }
    }

    private func updateProgress() {
        guard case .active(.avPlayer(let session)) = state else { return }
        let token = session.token
        let waiting = !session.runState.isEnded && session.player.timeControlStatus == .waitingToPlayAtSpecifiedRate
        updateStallWatchdog(waiting: waiting)
        if source?.live != true && !session.runState.isEnded && session.player.timeControlStatus == .playing && allowsPlayback && session.progress == nil {
            session.progress = session.player.addPeriodicTimeObserver(forInterval: CMTime(value: 500, timescale: 1000), queue: .main) { [weak self] _ in
                Task { @MainActor in
                    guard let self, let active = self.currentAVPlayer(token: token) else { return }
                    if let source = self.source, source.limit > 0, self.currentPosition() >= source.limit {
                        active.runState = .ended
                        self.desiredPlaying = false
                        active.player.pause()
                        self.updateAudio()
                        self.updateProgress()
                    }
                    self.latchAVPlayerFirstFrameIfReady()
                    self.updateSystemPlayback(force: false)
                    self.emitStatus()
                }
            }
        } else if session.runState.isEnded || session.player.timeControlStatus != .playing || !allowsPlayback {
            if let progress = session.progress {
                session.player.removeTimeObserver(progress)
                session.progress = nil
            }
        }
    }

    private func failed(category: String) {
        guard let source else { return }
        let play = desiredPlaying
        let failedTrack: MediaTrack?
        let retryComposition: Bool
        switch state {
        case .preparing(let prep):
            failedTrack = prep.openingTrack
            retryComposition = false
        case .active(.avPlayer(let session)):
            failedTrack = nil
            retryComposition = session.indexedDuration != nil && !session.firstFrame.isRendered && !retry.fallbackComposition
        case .active(.mpv), .idle, .retryBackoff, .failed, .disposed:
            failedTrack = nil
            retryComposition = false
        }
        #if GILIGILI_TESTS
        fputs("[giligili] attempt=\(retry.candidate) track=\(failedTrack?.rawValue ?? "combined") category=\(category)\n", stderr)
        #endif
        if category == "audio_output" {
            reportFailure(category, "音频输出设备暂不可用，请检查输出设备后重试。")
            return
        }
        if retryComposition { retry.fallbackComposition = true }
        let alternative = retryComposition
            ? retry.candidate
            : source.alternative(to: retry.candidate, failed: failedTrack, excluding: retry.attempted)
        if allowsPlayback && (window != nil || backgroundAudioActive) && retry.retries < 3, let next = alternative {
            teardownCurrentState()
            generation += 1
            let token = generation
            retry.candidate = next
            retry.retries += 1
            desiredPlaying = play
            let delay = UInt64(250_000_000) << (retry.retries - 1)
            let task = ManagedTask(Task { @MainActor [weak self] in
                try? await Task.sleep(nanoseconds: delay)
                guard let self, !Task.isCancelled else { return }
                self.finishRetryBackoff(token: token)
            })
            state = .retryBackoff(RetryBackoffSession(token: token, category: category, task: task))
            updateOverlay()
            emitStatus()
        } else {
            reportFailure(category, category == "decoder" ? "设备不支持此编码，请切换画质。" : "播放失败，请重试或切换画质。")
        }
    }

    private func finishRetryBackoff(token: Int) {
        guard case .retryBackoff(let backoff) = state, backoff.token == token, generation == token else { return }
        state = .idle
        open()
    }

    private func reportFailure(_ category: String, _ message: String) {
        pausedLive = false
        cancelPendingPiPHandoff()
        stopPictureInPicture()
        backgroundAudioActive = false
        backgroundPauseTimer = nil
        desiredPlaying = false
        transition(to: .failed(category: category, message: message))
        systemPlayback?.setActive(false)
        emitStatus()
        updateHostState(forceSystemMedia: true)
    }

    private func releasePlaybackPreservingFailure() {
        switch state {
        case .failed, .disposed:
            return
        case .idle, .preparing, .retryBackoff, .active:
            transition(to: .idle)
        }
    }

    private func transition(to next: PlaybackState) {
        teardownCurrentState()
        generation += 1
        state = next
        updateOverlay()
        updateHostState()
    }

    private func teardownCurrentState() {
        displayMatch.clear()
        audioReady = false
        switch state {
        case .idle, .failed, .disposed:
            break
        case .retryBackoff(let backoff):
            backoff.task.cancel()
        case .preparing(let prep):
            prep.task?.cancel()
            prep.task = nil
            prep.watchdog?.cancel()
            prep.watchdog = nil
            for asset in prep.assets { asset.cancelLoading() }
            prep.assets.removeAll()
            prep.relay?.stop()
        case .active(.mpv(let session)):
            position = currentPosition()
            session.watchdog?.cancel()
            session.watchdog = nil
            session.runState = .ended
            session.mpv.close()
            overlay.setActive(false)
            overlay.attach(nil)
            session.relay?.stop()
            PlaybackAudio.shared.deactivate(self)
        case .active(.avPlayer(let session)):
            if !session.seek.isPending { position = currentPosition() }
            let known = milliseconds(session.player.currentItem?.duration ?? .zero)
            if known > 0 { duration = known }
            session.watchdog?.cancel()
            session.watchdog = nil
            session.displayMatchTask?.cancel()
            session.displayMatchTask = nil
            session.runState = .ended
            if let progress = session.progress {
                session.player.removeTimeObserver(progress)
                session.progress = nil
            }
            session.observations.removeAll()
            overlay.setActive(false)
            overlay.attach(nil)
            session.player.pause()
            session.player.replaceCurrentItem(with: nil)
            videoLayer.player = nil
            for asset in session.assets { asset.cancelLoading() }
            session.assets.removeAll()
            session.relay?.stop()
            PlaybackAudio.shared.deactivate(self)
            for observer in session.itemNotifications {
                NotificationCenter.default.removeObserver(observer)
            }
            session.itemNotifications.removeAll()
        }
        if pendingPipHandoff == nil {
            systemPlayback?.setActive(false)
        }
    }

    private func currentPosition() -> Int64 {
        switch state {
        case .active(.mpv(let session)):
            return session.mpv.position
        case .active(.avPlayer(let session)):
            switch session.seek {
            case .awaitingReady:
                return position
            case .seeking(_, let target):
                return target
            case .idle:
                return milliseconds(session.player.currentTime())
            }
        case .idle, .preparing, .retryBackoff, .failed, .disposed:
            return position
        }
    }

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
        var data: [String: Any] = [
            "request": request, "id": source.id, "candidate": retry.candidate, "retries": retry.retries
        ]
        switch state {
        case .active(.mpv(let session)):
            if case .rendered(let ms) = session.firstFrame { data["firstFrameMs"] = ms }
            let size = session.mpv.size
            if size.width.isFinite, size.height.isFinite, size.width > 0, size.height > 0 {
                data["videoOutput"] = "metal"
                data["width"] = Int(min(size.width, 65536))
                data["height"] = Int(min(size.height, 65536))
            }
            for field in ["decoder", "videoCodec", "audioCodec", "sourceFps", "primaries", "range", "channels",
                          "sampleRate", "videoBitrate", "audioBitrate", "bitDepth", "bufferMs", "droppedFrames"] {
                data[field] = session.mpv.facts[field]
            }
            data["engine"] = "mpv"
        case .active(.avPlayer(let session)):
            if case .rendered(let ms) = session.firstFrame { data["firstFrameMs"] = ms }
            let item = session.player.currentItem
            let size = item?.presentationSize ?? .zero
            if size.width.isFinite, size.height.isFinite, size.width > 0, size.height > 0 {
                data["videoOutput"] = "playerLayer"
                data["width"] = Int(min(size.width, 65536))
                data["height"] = Int(min(size.height, 65536))
            }
            let current = currentPosition()
            if let end = bufferedThrough(item, position: current) { data["bufferMs"] = end - current }
            if let dropped = droppedFrames(item) { data["droppedFrames"] = dropped }
        case .idle, .preparing, .retryBackoff, .failed, .disposed:
            break
        }
        emitEvent("statistics", data)
    }

    private func statusPayload(for source: GiliGiliVideoSource) -> [String: Any]? {
        var data = emptyStatus(id: NSNumber(value: source.id))
        let baseDuration = duration > 0 ? duration : source.segmentDurationMs
        let known = source.limit > 0 ? min(baseDuration, source.limit) : baseDuration
        let current = currentPosition()
        let size: CGSize
        let firstFrame: FirstFrame
        let released: Bool
        let isPlaying: Bool
        let errorCategory: String
        switch state {
        case .disposed:
            return nil
        case .idle:
            data["phase"] = source.live && !desiredPlaying ? "paused" : "loading"
            isPlaying = false
            released = true
            size = .zero
            firstFrame = .pending
            errorCategory = ""
        case .preparing:
            data["phase"] = "loading"
            isPlaying = false
            released = false
            size = .zero
            firstFrame = .pending
            errorCategory = ""
        case .retryBackoff(let backoff):
            data["phase"] = "loading"
            isPlaying = false
            released = false
            size = .zero
            firstFrame = .pending
            errorCategory = backoff.category
        case .active(.mpv(let session)):
            let mpv = session.mpv
            let ended = session.runState.isEnded
            isPlaying = !ended && mpv.playing
            released = false
            size = mpv.size
            firstFrame = session.firstFrame
            errorCategory = ""
            data["engine"] = "mpv"
            data["decoder"] = mpv.facts["decoder"]
            data["droppedFrames"] = mpv.facts["droppedFrames"]
            data["speed"] = Double(mpv.speed)
            data["bufferedMs"] = (mpv.facts["bufferEnd"] as? NSNumber)?.int64Value ?? 0
            if ended {
                data["phase"] = "ended"
            } else if !firstFrame.isRendered && !audioReady {
                data["phase"] = "loading"
            } else if mpv.seeking {
                data["phase"] = "buffering"
            } else {
                switch mpv.phase {
                case .buffering: data["phase"] = "buffering"
                case .playing, .paused: data["phase"] = "ready"
                case .ended: data["phase"] = "ended"
                case .failed: data["phase"] = "loading"
                }
            }
        case .active(.avPlayer(let session)):
            let item = session.player.currentItem
            let ended = session.runState.isEnded
            isPlaying = !ended && session.player.timeControlStatus == .playing
            released = false
            size = item?.presentationSize ?? .zero
            firstFrame = session.firstFrame
            errorCategory = ""
            if isPlaying { data["speed"] = Double(session.player.rate) }
            data["bufferedMs"] = bufferedThrough(item, position: current) ?? 0
            if let dropped = droppedFrames(item) { data["droppedFrames"] = dropped }
            data["phase"] = ended ? "ended" :
                item?.status == .readyToPlay ? (session.player.timeControlStatus == .waitingToPlayAtSpecifiedRate ? "buffering" : "ready") : "loading"
        case .failed(let category, let message):
            data["phase"] = "error"
            data["error"] = message
            isPlaying = false
            released = true
            size = .zero
            firstFrame = .pending
            errorCategory = category
        }
        data["requested"] = desiredPlaying
        data["playing"] = isPlaying
        data["muted"] = muted || volume == 0
        #if os(iOS)
        if windowLight.systemLight > 0 && !source.audioOnly && foreground && window != nil && !pip.isActive {
            data["systemLight"] = windowLight.systemLight
        }
        #endif
        data["externalSeekRevision"] = externalSeekRevision
        data["positionMs"] = known > 0 ? min(known, current) : current
        data["durationMs"] = known
        data["segmentCount"] = source.segments.count
        data["width"] = size.width.isFinite && size.width > 0 ? Int(min(size.width, 65536)) : 0
        data["height"] = size.height.isFinite && size.height > 0 ? Int(min(size.height, 65536)) : 0
        data["firstFrame"] = firstFrame.isRendered
        data["audioReady"] = audioReady
        data["backgroundAudio"] = backgroundAudioActive
        data["firstFrameMs"] = firstFrame.milliseconds
        data["foreground"] = foreground
        data["released"] = released
        data["candidate"] = retry.candidate
        data["retries"] = retry.retries
        data["overlayAnimating"] = overlay.isAnimating
        data["overlayLayers"] = overlay.visibleLayerCount
        data["errorCategory"] = errorCategory
        return data
    }

    private func emitStatus() {
        updateHostState()
        guard let source, let data = statusPayload(for: source) else { return }
        #if GILIGILI_TESTS
        let animating = overlay.isAnimating
        if animating != loggedAnimating {
            loggedAnimating = animating
            fputs("[giligili] overlay animating=\(animating) layers=\(overlay.visibleLayerCount)\n", stderr)
        }
        #endif
        emitEvent("status", data)
    }

    private func updateHostState(forceSystemMedia: Bool = false) {
        let attached = window != nil
        let visible = foreground && attached && !isHidden
        #if os(tvOS) || os(iOS)
        PlaybackIdleTimer.shared.setAwake(
            self,
            active: visible && isCurrentlyPlaying && source?.audioOnly != true
        )
        #endif
        #if os(tvOS)
        let activelyPlaying = isCurrentlyPlaying
        let buffering: Bool
        let ended: Bool
        let failed: Bool
        let hasSession: Bool
        let seekable: Bool
        let activeRate: Float
        switch state {
        case .active(.mpv(let session)):
            ended = session.runState.isEnded
            buffering = !ended && (session.mpv.phase == .buffering || session.mpv.seeking)
            failed = false
            hasSession = true
            seekable = !(source?.live ?? true)
            activeRate = session.mpv.speed
        case .active(.avPlayer(let session)):
            ended = session.runState.isEnded
            buffering = !ended && session.player.timeControlStatus == .waitingToPlayAtSpecifiedRate
            failed = false
            hasSession = true
            let item = session.player.currentItem
            let hasSeekRanges = !(item?.seekableTimeRanges.isEmpty ?? true)
            seekable = !(source?.live ?? true) && item?.status == .readyToPlay && (hasSeekRanges || duration > 0)
            activeRate = activelyPlaying ? session.player.rate : speed
        case .preparing:
            ended = false
            buffering = true
            failed = false
            hasSession = true
            seekable = false
            activeRate = speed
        case .idle:
            ended = false
            buffering = false
            failed = false
            hasSession = pausedLive && source?.live == true
            seekable = false
            activeRate = speed
        case .retryBackoff:
            ended = false
            buffering = true
            failed = false
            hasSession = false
            seekable = false
            activeRate = speed
        case .failed:
            ended = false
            buffering = false
            failed = true
            hasSession = false
            seekable = false
            activeRate = speed
        case .disposed:
            ended = false
            buffering = false
            failed = false
            hasSession = false
            seekable = false
            activeRate = speed
        }
        guard !isDisposed, let source, foreground, attached else {
            SystemPlaybackCoordinator.shared.deactivate(owner: self)
            return
        }
        let knownDuration = source.limit > 0 ? min(duration, source.limit) : duration
        let currentPos = currentPosition()
        let snapshot = SystemPlaybackPolicy.Snapshot(
            title: source.title,
            durationMs: knownDuration,
            positionMs: knownDuration > 0 ? min(knownDuration, currentPos) : currentPos,
            speed: activeRate,
            playing: activelyPlaying,
            buffering: buffering,
            ended: ended,
            failed: failed,
            live: source.live,
            seekable: seekable,
            hasPrevious: source.hasPrevious,
            hasNext: source.hasNext,
            seekTrackKeys: source.seekTrackKeys,
            systemMedia: source.systemMedia,
            stepMs: source.stepMs,
            foreground: foreground,
            attached: attached,
            hasSession: hasSession
        )
        SystemPlaybackCoordinator.shared.update(
            owner: self,
            snapshot: snapshot,
            force: forceSystemMedia,
            now: ProcessInfo.processInfo.systemUptime
        ) { [weak self] action in
            self?.handleSystemAction(action)
        }
        #else
        _ = forceSystemMedia
        #endif
    }

    #if os(tvOS)
    private func handleSystemAction(_ action: SystemPlaybackPolicy.DispatchAction) {
        switch action {
        case .command(let name, let value, let externalSeek):
            if externalSeek {
                externalSeekRevision &+= 1
            }
            command(name, value: value.map(NSNumber.init(value:)))
            if externalSeek {
                updateHostState(forceSystemMedia: true)
            }
        case .skip(let direction):
            command(direction, value: nil)
        }
    }
    #endif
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

private struct GiliGiliSegmentTrack: @unchecked Sendable {
    let video: AVAssetTrack
    let videoRange: CMTimeRange
    let audio: AVAssetTrack?
    let audioRange: CMTimeRange?
    let transform: CGAffineTransform
}

private struct GiliGiliSegmentCompositionInput: @unchecked Sendable {
    let segments: [GiliGiliSegmentTrack]

    func build() throws -> GiliGiliComposedAsset {
        try Task.checkCancellation()
        guard let first = segments.first else { throw GiliGiliMediaFailure.format }
        let composition = AVMutableComposition()
        guard let picture = composition.addMutableTrack(withMediaType: .video, preferredTrackID: kCMPersistentTrackID_Invalid) else {
            throw GiliGiliMediaFailure.format
        }
        let sound = segments.contains(where: { $0.audio != nil })
            ? composition.addMutableTrack(withMediaType: .audio, preferredTrackID: kCMPersistentTrackID_Invalid)
            : nil
        var cursor = CMTime.zero
        for segment in segments {
            try Task.checkCancellation()
            let duration = segment.videoRange.duration
            guard duration.isValid, duration.seconds.isFinite, duration.seconds > 0 else {
                throw GiliGiliMediaFailure.format
            }
            try picture.insertTimeRange(CMTimeRange(start: segment.videoRange.start, duration: duration),
                                        of: segment.video, at: cursor)
            if let sound, let audio = segment.audio, let audioRange = segment.audioRange {
                let audioDuration = CMTimeMinimum(duration, audioRange.duration)
                if audioDuration.seconds.isFinite && audioDuration.seconds > 0 {
                    try sound.insertTimeRange(CMTimeRange(start: audioRange.start, duration: audioDuration),
                                              of: audio, at: cursor)
                }
            }
            cursor = CMTimeAdd(cursor, duration)
        }
        picture.preferredTransform = first.transform
        try Task.checkCancellation()
        guard let asset = composition.copy() as? AVComposition else { throw GiliGiliMediaFailure.format }
        return GiliGiliComposedAsset(asset: asset)
    }
}
