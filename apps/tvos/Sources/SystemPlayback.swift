import Foundation

@MainActor
final class PlaybackIdleTimer {
    private struct WeakOwner {
        weak var value: AnyObject?
    }

    private let apply: (Bool) -> Void
    private var owners: [ObjectIdentifier: WeakOwner] = [:]
    private(set) var isDisabled = false

    init(apply: @escaping (Bool) -> Void) {
        self.apply = apply
    }

    func setAwake(_ owner: AnyObject, active: Bool) {
        pruneDeadOwners()
        let key = ObjectIdentifier(owner)
        if active {
            owners[key] = WeakOwner(value: owner)
        } else {
            owners.removeValue(forKey: key)
        }
        sync()
    }

    func prune() {
        pruneDeadOwners()
        sync()
    }

    private func pruneDeadOwners() {
        owners = owners.filter { $0.value.value != nil }
    }

    private func sync() {
        let next = !owners.isEmpty
        guard next != isDisabled else { return }
        isDisabled = next
        apply(next)
    }
}

enum SystemPlaybackPolicy {
    enum PlaybackState: Equatable, Sendable {
        case unknown
        case playing
        case paused
        case stopped
    }

    struct EnabledCommands: Equatable, Sendable {
        let play: Bool
        let pause: Bool
        let toggle: Bool
        let stop: Bool
        let changePosition: Bool
        let changeRate: Bool
        let skipForward: Bool
        let skipBackward: Bool
        let seekForward: Bool
        let seekBackward: Bool
        let nextTrack: Bool
        let previousTrack: Bool
        let skipIntervalSeconds: Double

        static let disabled = EnabledCommands(
            play: false,
            pause: false,
            toggle: false,
            stop: false,
            changePosition: false,
            changeRate: false,
            skipForward: false,
            skipBackward: false,
            seekForward: false,
            seekBackward: false,
            nextTrack: false,
            previousTrack: false,
            skipIntervalSeconds: 10
        )
    }

    struct Snapshot: Equatable, Sendable {
        let title: String
        let durationMs: Int64
        let positionMs: Int64
        let speed: Float
        let playing: Bool
        let buffering: Bool
        let ended: Bool
        let failed: Bool
        let live: Bool
        let seekable: Bool
        let hasPrevious: Bool
        let hasNext: Bool
        let seekTrackKeys: Bool
        let systemMedia: Bool
        let stepMs: Int64
        let foreground: Bool
        let attached: Bool
        let hasSession: Bool
    }

    struct Presentation: Equatable, Sendable {
        let active: Bool
        let title: String
        let durationSeconds: Double?
        let elapsedSeconds: Double
        let playbackRate: Double
        let defaultRate: Double
        let isLive: Bool
        let state: PlaybackState
        let commands: EnabledCommands

        static let inactive = Presentation(
            active: false,
            title: "GiliGili",
            durationSeconds: nil,
            elapsedSeconds: 0,
            playbackRate: 0,
            defaultRate: 1,
            isLive: false,
            state: .stopped,
            commands: .disabled
        )
    }

    enum RemoteCommand: Equatable, Sendable {
        case play
        case pause
        case toggle
        case stop
        case changePosition(seconds: Double)
        case changeRate(Float)
        case skipForward(seconds: Double?)
        case skipBackward(seconds: Double?)
        case seekForward
        case seekBackward
        case nextTrack
        case previousTrack

        var isPlayPauseFamily: Bool {
            switch self {
            case .play, .pause, .toggle: return true
            case .stop, .changePosition, .changeRate, .skipForward, .skipBackward,
                 .seekForward, .seekBackward, .nextTrack, .previousTrack:
                return false
            }
        }
    }

    enum DispatchAction: Equatable, Sendable {
        case command(name: String, value: Double?, externalSeek: Bool)
        case skip(direction: String)
    }

    struct PlayPauseDeduplicator: Equatable, Sendable {
        static let windowSeconds: TimeInterval = 0.25

        private var lastHardwareAt: TimeInterval?
        private var lastRemoteAt: TimeInterval?

        mutating func acceptHardware(now: TimeInterval) -> Bool {
            if let remote = lastRemoteAt, now - remote >= 0, now - remote <= Self.windowSeconds {
                lastRemoteAt = nil
                return false
            }
            lastHardwareAt = now
            return true
        }

        mutating func acceptRemote(now: TimeInterval) -> Bool {
            if let hardware = lastHardwareAt, now - hardware >= 0, now - hardware <= Self.windowSeconds {
                lastHardwareAt = nil
                return false
            }
            lastRemoteAt = now
            return true
        }

        mutating func reset() {
            lastHardwareAt = nil
            lastRemoteAt = nil
        }
    }

    static func sanitizeTitle(_ raw: String?, systemMedia: Bool) -> String {
        guard systemMedia, let raw else { return "GiliGili" }
        let filtered = String(raw.unicodeScalars.filter { $0.value >= 32 && $0.value != 127 })
            .trimmingCharacters(in: .whitespacesAndNewlines)
        guard !filtered.isEmpty else { return "GiliGili" }
        if filtered.count > 2048 {
            return String(filtered.prefix(2048))
        }
        return filtered
    }

    static func evaluate(_ snapshot: Snapshot) -> Presentation {
        guard snapshot.systemMedia && snapshot.foreground && snapshot.attached && snapshot.hasSession else {
            return .inactive
        }
        let title = sanitizeTitle(snapshot.title, systemMedia: snapshot.systemMedia)
        let state: PlaybackState
        if snapshot.failed || snapshot.ended {
            state = .stopped
        } else if snapshot.playing {
            state = .playing
        } else {
            state = .paused
        }
        let canSeek = !snapshot.live && snapshot.seekable
        let canRate = !snapshot.live
        let canNavigate = !snapshot.live && !snapshot.seekTrackKeys
        let nextTrack = (snapshot.seekTrackKeys && canSeek) || (canNavigate && snapshot.hasNext)
        let previousTrack = (snapshot.seekTrackKeys && canSeek) || (canNavigate && snapshot.hasPrevious)
        let stepSeconds = max(1.0, min(60.0, Double(snapshot.stepMs) / 1000.0))
        let commands = EnabledCommands(
            play: true,
            pause: true,
            toggle: true,
            stop: true,
            changePosition: canSeek,
            changeRate: canRate,
            skipForward: canSeek,
            skipBackward: canSeek,
            seekForward: canSeek,
            seekBackward: canSeek,
            nextTrack: nextTrack,
            previousTrack: previousTrack,
            skipIntervalSeconds: stepSeconds
        )
        let durationSeconds: Double? = (!snapshot.live && snapshot.durationMs > 0)
            ? Double(snapshot.durationMs) / 1000.0
            : nil
        let elapsedSeconds = snapshot.live ? 0 : max(0, Double(snapshot.positionMs) / 1000.0)
        let validSpeed = snapshot.speed.isFinite && (0.25...4.0).contains(Double(snapshot.speed))
            ? Double(snapshot.speed)
            : 1.0
        let playbackRate = (state == .playing) ? validSpeed : 0.0
        return Presentation(
            active: true,
            title: title,
            durationSeconds: durationSeconds,
            elapsedSeconds: elapsedSeconds,
            playbackRate: playbackRate,
            defaultRate: validSpeed,
            isLive: snapshot.live,
            state: state,
            commands: commands
        )
    }

    static func shouldPublish(
        previous: Presentation?,
        previousTimestamp: TimeInterval?,
        next: Presentation,
        now: TimeInterval,
        force: Bool
    ) -> Bool {
        if force { return true }
        guard let previous, let previousTimestamp else { return true }
        if previous.active != next.active
            || previous.title != next.title
            || previous.durationSeconds != next.durationSeconds
            || previous.playbackRate != next.playbackRate
            || previous.defaultRate != next.defaultRate
            || previous.isLive != next.isLive
            || previous.state != next.state
            || previous.commands != next.commands {
            return true
        }
        guard next.active && !next.isLive else { return false }
        let elapsed = max(0, now - previousTimestamp)
        let expected = previous.elapsedSeconds + (previous.state == .playing ? elapsed * previous.playbackRate : 0)
        return abs(expected - next.elapsedSeconds) > 1.0
    }

    static func route(_ command: RemoteCommand, snapshot: Snapshot) -> DispatchAction? {
        guard snapshot.systemMedia && snapshot.foreground && snapshot.attached && snapshot.hasSession else {
            return nil
        }
        let canSeek = !snapshot.live && snapshot.seekable
        switch command {
        case .play:
            return .command(name: "play", value: nil, externalSeek: false)
        case .pause:
            return .command(name: "pause", value: nil, externalSeek: false)
        case .toggle:
            return .command(name: "toggle", value: nil, externalSeek: false)
        case .stop:
            return .command(name: "stop", value: nil, externalSeek: false)
        case .changePosition(let seconds):
            guard canSeek && seconds.isFinite && seconds >= 0 else { return nil }
            let targetMs = (seconds * 1000.0).rounded()
            guard targetMs < Double(Int64.max / 2) else { return nil }
            return .command(name: "seek", value: targetMs, externalSeek: true)
        case .changeRate(let rate):
            guard !snapshot.live && rate.isFinite && (0.25...4.0).contains(Double(rate)) else { return nil }
            return .command(name: "rate", value: Double(rate), externalSeek: false)
        case .skipForward(let seconds):
            guard canSeek else { return nil }
            if let seconds, seconds.isFinite, seconds > 0 {
                let targetMs = max(0, Double(snapshot.positionMs) + seconds * 1000.0).rounded()
                guard targetMs < Double(Int64.max / 2) else { return nil }
                return .command(name: "seek", value: targetMs, externalSeek: true)
            }
            return .command(name: "forward", value: nil, externalSeek: true)
        case .skipBackward(let seconds):
            guard canSeek else { return nil }
            if let seconds, seconds.isFinite, seconds > 0 {
                let targetMs = max(0, Double(snapshot.positionMs) - seconds * 1000.0).rounded()
                return .command(name: "seek", value: targetMs, externalSeek: true)
            }
            return .command(name: "rewind", value: nil, externalSeek: true)
        case .seekForward:
            guard canSeek else { return nil }
            return .command(name: "forward", value: nil, externalSeek: true)
        case .seekBackward:
            guard canSeek else { return nil }
            return .command(name: "rewind", value: nil, externalSeek: true)
        case .nextTrack:
            if snapshot.seekTrackKeys {
                return canSeek ? .command(name: "forward", value: nil, externalSeek: true) : nil
            }
            guard !snapshot.live && snapshot.hasNext else { return nil }
            return .skip(direction: "next")
        case .previousTrack:
            if snapshot.seekTrackKeys {
                return canSeek ? .command(name: "rewind", value: nil, externalSeek: true) : nil
            }
            guard !snapshot.live && snapshot.hasPrevious else { return nil }
            return .skip(direction: "previous")
        }
    }
}

@MainActor
final class SystemPlaybackCoordinator {
    typealias Apply = (SystemPlaybackPolicy.Presentation) -> Void
    typealias Handler = (SystemPlaybackPolicy.DispatchAction) -> Void

    private struct ActiveOwner {
        let id: ObjectIdentifier
        weak var value: AnyObject?
        var snapshot: SystemPlaybackPolicy.Snapshot
        let handler: Handler

        var isAlive: Bool { value != nil }
    }

    private let apply: Apply
    private var owner: ActiveOwner?
    private var lastPresentation: SystemPlaybackPolicy.Presentation?
    private var lastPublishedAt: TimeInterval?
    private var deduplicator = SystemPlaybackPolicy.PlayPauseDeduplicator()

    init(apply: @escaping Apply) {
        self.apply = apply
    }

    var isActive: Bool {
        if let owner, !owner.isAlive { return false }
        return lastPresentation?.active == true
    }

    func update(
        owner candidate: AnyObject,
        snapshot: SystemPlaybackPolicy.Snapshot,
        force: Bool,
        now: TimeInterval,
        handler: @escaping Handler
    ) {
        prune()
        let next = SystemPlaybackPolicy.evaluate(snapshot)
        let candidateId = ObjectIdentifier(candidate)
        if !next.active {
            if owner?.id == candidateId {
                deactivateCurrent()
            }
            return
        }
        let ownerChanged = owner?.id != candidateId
        owner = ActiveOwner(id: candidateId, value: candidate, snapshot: snapshot, handler: handler)
        if ownerChanged {
            deduplicator.reset()
        }
        if SystemPlaybackPolicy.shouldPublish(
            previous: lastPresentation,
            previousTimestamp: lastPublishedAt,
            next: next,
            now: now,
            force: force || ownerChanged
        ) {
            lastPresentation = next
            lastPublishedAt = now
            apply(next)
        }
    }

    func deactivate(owner candidate: AnyObject) {
        prune()
        guard owner?.id == ObjectIdentifier(candidate) else { return }
        deactivateCurrent()
    }

    func prune() {
        if let owner, !owner.isAlive {
            deactivateCurrent()
        }
    }

    func acceptHardwarePlayPause(now: TimeInterval) -> Bool {
        prune()
        guard owner != nil, lastPresentation?.active == true else { return true }
        return deduplicator.acceptHardware(now: now)
    }

    @discardableResult
    func handleRemote(_ command: SystemPlaybackPolicy.RemoteCommand, now: TimeInterval) -> Bool {
        prune()
        guard let current = owner, current.isAlive else { return false }
        if command.isPlayPauseFamily && !deduplicator.acceptRemote(now: now) {
            return true
        }
        guard let action = SystemPlaybackPolicy.route(command, snapshot: current.snapshot) else {
            return false
        }
        current.handler(action)
        return true
    }

    private func deactivateCurrent() {
        owner = nil
        deduplicator.reset()
        if lastPresentation != .inactive {
            lastPresentation = .inactive
            lastPublishedAt = nil
            apply(.inactive)
        }
    }
}

#if os(tvOS) || os(iOS)
import UIKit

extension PlaybackIdleTimer {
    static let shared = PlaybackIdleTimer { disabled in
        UIApplication.shared.isIdleTimerDisabled = disabled
    }
}
#endif

#if os(tvOS)
import MediaPlayer

@MainActor
private final class TVSystemPlaybackHost {
    static let shared = TVSystemPlaybackHost()
    private static let supportedRates: [NSNumber] = [0.5, 0.75, 1.0, 1.25, 1.5, 2.0]

    private var installed = false
    private var lastAppliedInterval: Double = -1

    func apply(_ presentation: SystemPlaybackPolicy.Presentation) {
        installIfNeeded()
        let center = MPRemoteCommandCenter.shared()
        let infoCenter = MPNowPlayingInfoCenter.default()
        let commands = presentation.commands

        center.playCommand.isEnabled = commands.play
        center.pauseCommand.isEnabled = commands.pause
        center.togglePlayPauseCommand.isEnabled = commands.toggle
        center.stopCommand.isEnabled = commands.stop
        center.changePlaybackPositionCommand.isEnabled = commands.changePosition
        center.changePlaybackRateCommand.isEnabled = commands.changeRate
        center.changePlaybackRateCommand.supportedPlaybackRates = Self.supportedRates
        center.skipForwardCommand.isEnabled = commands.skipForward
        center.skipBackwardCommand.isEnabled = commands.skipBackward
        if lastAppliedInterval != commands.skipIntervalSeconds {
            lastAppliedInterval = commands.skipIntervalSeconds
            let interval = [NSNumber(value: commands.skipIntervalSeconds)]
            center.skipForwardCommand.preferredIntervals = interval
            center.skipBackwardCommand.preferredIntervals = interval
        }
        center.seekForwardCommand.isEnabled = commands.seekForward
        center.seekBackwardCommand.isEnabled = commands.seekBackward
        center.nextTrackCommand.isEnabled = commands.nextTrack
        center.previousTrackCommand.isEnabled = commands.previousTrack

        guard presentation.active else {
            infoCenter.nowPlayingInfo = nil
            infoCenter.playbackState = .stopped
            return
        }

        var info: [String: Any] = [
            MPMediaItemPropertyTitle: presentation.title,
            MPNowPlayingInfoPropertyElapsedPlaybackTime: presentation.elapsedSeconds,
            MPNowPlayingInfoPropertyPlaybackRate: presentation.playbackRate,
            MPNowPlayingInfoPropertyDefaultPlaybackRate: presentation.defaultRate,
            MPNowPlayingInfoPropertyIsLiveStream: presentation.isLive,
            MPNowPlayingInfoPropertyMediaType: MPNowPlayingInfoMediaType.video.rawValue
        ]
        if let duration = presentation.durationSeconds {
            info[MPMediaItemPropertyPlaybackDuration] = duration
        }
        infoCenter.nowPlayingInfo = info
        switch presentation.state {
        case .unknown: infoCenter.playbackState = .unknown
        case .playing: infoCenter.playbackState = .playing
        case .paused: infoCenter.playbackState = .paused
        case .stopped: infoCenter.playbackState = .stopped
        }
    }

    private func installIfNeeded() {
        guard !installed else { return }
        installed = true
        let center = MPRemoteCommandCenter.shared()
        bind(center.playCommand) { _ in .play }
        bind(center.pauseCommand) { _ in .pause }
        bind(center.togglePlayPauseCommand) { _ in .toggle }
        bind(center.stopCommand) { _ in .stop }
        bind(center.changePlaybackPositionCommand) { event in
            guard let positionEvent = event as? MPChangePlaybackPositionCommandEvent else { return nil }
            return .changePosition(seconds: positionEvent.positionTime)
        }
        bind(center.changePlaybackRateCommand) { event in
            guard let rateEvent = event as? MPChangePlaybackRateCommandEvent else { return nil }
            return .changeRate(rateEvent.playbackRate)
        }
        bind(center.skipForwardCommand) { event in
            let interval = (event as? MPSkipIntervalCommandEvent)?.interval
            return .skipForward(seconds: interval)
        }
        bind(center.skipBackwardCommand) { event in
            let interval = (event as? MPSkipIntervalCommandEvent)?.interval
            return .skipBackward(seconds: interval)
        }
        center.seekForwardCommand.addTarget { event in
            guard let seek = event as? MPSeekCommandEvent else { return .commandFailed }
            if seek.type == .endSeeking { return .success }
            return Self.dispatch(.seekForward)
        }
        center.seekBackwardCommand.addTarget { event in
            guard let seek = event as? MPSeekCommandEvent else { return .commandFailed }
            if seek.type == .endSeeking { return .success }
            return Self.dispatch(.seekBackward)
        }
        bind(center.nextTrackCommand) { _ in .nextTrack }
        bind(center.previousTrackCommand) { _ in .previousTrack }
    }

    private func bind(
        _ command: MPRemoteCommand,
        map: @escaping @Sendable (MPRemoteCommandEvent) -> SystemPlaybackPolicy.RemoteCommand?
    ) {
        command.addTarget { event in
            guard let mapped = map(event) else { return .commandFailed }
            return Self.dispatch(mapped)
        }
    }

    private nonisolated static func dispatch(
        _ command: SystemPlaybackPolicy.RemoteCommand
    ) -> MPRemoteCommandHandlerStatus {
        let now = ProcessInfo.processInfo.systemUptime
        let handled: Bool
        if Thread.isMainThread {
            handled = MainActor.assumeIsolated {
                SystemPlaybackCoordinator.shared.handleRemote(command, now: now)
            }
        } else {
            handled = DispatchQueue.main.sync {
                MainActor.assumeIsolated {
                    SystemPlaybackCoordinator.shared.handleRemote(command, now: now)
                }
            }
        }
        return handled ? .success : .commandFailed
    }
}

extension SystemPlaybackCoordinator {
    static let shared = SystemPlaybackCoordinator { presentation in
        TVSystemPlaybackHost.shared.apply(presentation)
    }
}
#endif
#if os(iOS)
import MediaPlayer
#endif

@MainActor
final class SystemPlayback {
    struct Snapshot {
        let title: String
        let artist: String?
        let id: Int64
        let durationMs: Int64
        let positionMs: Int64
        let playing: Bool
        let rate: Float
        let live: Bool
        let seekable: Bool
        let canGoBack: Bool
        let canAdvance: Bool
        let stepMs: Int64
    }

    #if os(iOS)
    private static weak var owner: SystemPlayback?
    private let command: (String, Any?) -> Void
    private var active = false
    private var targets: [(MPRemoteCommand, Any)] = []
    private var lastTitle: String?
    private var lastID: Int64?
    private var artwork: (id: Int64, image: MPMediaItemArtwork)?

    func setArtwork(_ jpeg: String, id: Int64, refresh: @escaping @MainActor () -> Void) {
        guard jpeg.utf8.count <= 131072 else { return }
        artworkTask?.cancel()
        artworkTask = Task {
            let decoded = await Task.detached(priority: .utility) { () -> UIImage? in
                guard let data = Data(base64Encoded: jpeg), let image = UIImage(data: data),
                      image.size == CGSize(width: 320, height: 320) else { return nil }
                return image.preparingForDisplay()
            }.value
            guard !Task.isCancelled, let decoded else { return }
            artwork = (id, MPMediaItemArtwork(boundsSize: decoded.size) { _ in decoded })
            refresh()
        }
    }

    private var artworkTask: Task<Void, Never>?

    func clearArtwork() {
        artworkTask?.cancel()
        artworkTask = nil
        artwork = nil
    }
    private var lastDuration: Int64 = -1
    private var lastPlaying: Bool?
    private var lastRate: Float = -1
    private var lastPosition: Int64 = 0
    private var lastUpdatedAt: TimeInterval = 0
    private var lastLive = false
    private var lastSeekable = false
    private var lastCanGoBack = false
    private var lastCanAdvance = false
    private var lastStepMs: Int64 = 0

    init(command: @escaping (String, Any?) -> Void) {
        self.command = command
    }

    func setActive(_ next: Bool) {
        if next == active { return }
        if next {
            if let existing = Self.owner, existing !== self {
                existing.deactivateControls()
            }
            Self.owner = self
            active = true
            registerCommands()
        } else {
            deactivateControls()
        }
    }

    private func registerCommands() {
        let center = MPRemoteCommandCenter.shared()
        func bind(_ cmd: MPRemoteCommand, _ handler: @escaping (MPRemoteCommandEvent) -> MPRemoteCommandHandlerStatus) {
            let token = cmd.addTarget(handler: handler)
            targets.append((cmd, token))
        }
        bind(center.playCommand) { [weak self] _ in
            guard let self else { return .commandFailed }
            self.command("play", nil)
            return .success
        }
        bind(center.pauseCommand) { [weak self] _ in
            guard let self else { return .commandFailed }
            self.command("pause", nil)
            return .success
        }
        bind(center.stopCommand) { [weak self] _ in
            guard let self else { return .commandFailed }
            self.command("stop", nil)
            return .success
        }
        bind(center.togglePlayPauseCommand) { [weak self] _ in
            guard let self else { return .commandFailed }
            self.command("toggle", nil)
            return .success
        }
        bind(center.changePlaybackPositionCommand) { [weak self] event in
            guard let self, let positionEvent = event as? MPChangePlaybackPositionCommandEvent else {
                return .commandFailed
            }
            let ms = Int64(max(0, positionEvent.positionTime * 1000).rounded())
            self.command("seek", ms)
            return .success
        }
        bind(center.changePlaybackRateCommand) { [weak self] event in
            guard let self, let rateEvent = event as? MPChangePlaybackRateCommandEvent else {
                return .commandFailed
            }
            self.command("rate", Double(rateEvent.playbackRate))
            return .success
        }
        bind(center.skipForwardCommand) { [weak self] _ in
            guard let self else { return .commandFailed }
            self.command("forward", nil)
            return .success
        }
        bind(center.skipBackwardCommand) { [weak self] _ in
            guard let self else { return .commandFailed }
            self.command("rewind", nil)
            return .success
        }
        bind(center.nextTrackCommand) { [weak self] _ in
            guard let self else { return .commandFailed }
            self.command("next", nil)
            return .success
        }
        bind(center.previousTrackCommand) { [weak self] _ in
            guard let self else { return .commandFailed }
            self.command("previous", nil)
            return .success
        }
    }

    private func deactivateControls() {
        active = false
        for (cmd, token) in targets {
            cmd.removeTarget(token)
            cmd.isEnabled = false
        }
        targets.removeAll()
        if Self.owner === self {
            Self.owner = nil
            let center = MPNowPlayingInfoCenter.default()
            center.nowPlayingInfo = nil
            center.playbackState = .stopped
        }
        lastTitle = nil
        lastDuration = -1
        lastPlaying = nil
        lastRate = -1
    }

    func update(_ snapshot: Snapshot, force: Bool = false) {
        guard active, Self.owner === self else { return }
        let center = MPRemoteCommandCenter.shared()
        let canSeek = !snapshot.live && snapshot.seekable
        center.playCommand.isEnabled = true
        center.pauseCommand.isEnabled = true
        center.stopCommand.isEnabled = true
        center.togglePlayPauseCommand.isEnabled = true
        center.changePlaybackPositionCommand.isEnabled = canSeek
        center.changePlaybackRateCommand.isEnabled = !snapshot.live
        center.changePlaybackRateCommand.supportedPlaybackRates = [0.5, 0.75, 1.0, 1.25, 1.5, 2.0]
        center.skipForwardCommand.isEnabled = canSeek
        center.skipBackwardCommand.isEnabled = canSeek
        let interval = NSNumber(value: max(1.0, Double(snapshot.stepMs) / 1000.0))
        center.skipForwardCommand.preferredIntervals = [interval]
        center.skipBackwardCommand.preferredIntervals = [interval]
        center.nextTrackCommand.isEnabled = snapshot.canAdvance
        center.previousTrackCommand.isEnabled = snapshot.canGoBack

        let now = ProcessInfo.processInfo.systemUptime
        let effectiveRate: Float = snapshot.playing ? snapshot.rate : 0
        let expectedPos = lastPosition + (lastPlaying == true ? Int64((now - lastUpdatedAt) * Double(lastRate) * 1000) : 0)
        let changed = force
            || lastID != snapshot.id
            || lastTitle != snapshot.title
            || lastDuration != snapshot.durationMs
            || lastPlaying != snapshot.playing
            || lastRate != effectiveRate
            || lastLive != snapshot.live
            || lastSeekable != snapshot.seekable
            || lastCanGoBack != snapshot.canGoBack
            || lastCanAdvance != snapshot.canAdvance
            || lastStepMs != snapshot.stepMs
            || abs(expectedPos - snapshot.positionMs) > 1000
        guard changed else { return }

        lastTitle = snapshot.title
        lastID = snapshot.id
        lastDuration = snapshot.durationMs
        lastPlaying = snapshot.playing
        lastRate = effectiveRate
        lastPosition = snapshot.positionMs
        lastUpdatedAt = now
        lastLive = snapshot.live
        lastSeekable = snapshot.seekable
        lastCanGoBack = snapshot.canGoBack
        lastCanAdvance = snapshot.canAdvance
        lastStepMs = snapshot.stepMs

        var info: [String: Any] = [
            MPMediaItemPropertyTitle: snapshot.title.isEmpty ? "GiliGili" : snapshot.title,
            MPNowPlayingInfoPropertyIsLiveStream: snapshot.live,
            MPNowPlayingInfoPropertyPlaybackRate: Double(effectiveRate),
            MPNowPlayingInfoPropertyDefaultPlaybackRate: Double(snapshot.rate)
        ]
        if let artist = snapshot.artist, !artist.isEmpty {
            info[MPMediaItemPropertyArtist] = artist
        }
        if let artwork, artwork.id == snapshot.id {
            info[MPMediaItemPropertyArtwork] = artwork.image
        }
        if !snapshot.live {
            if snapshot.durationMs > 0 {
                info[MPMediaItemPropertyPlaybackDuration] = Double(snapshot.durationMs) / 1000.0
            }
            info[MPNowPlayingInfoPropertyElapsedPlaybackTime] = Double(max(0, snapshot.positionMs)) / 1000.0
        }
        let nowPlaying = MPNowPlayingInfoCenter.default()
        nowPlaying.nowPlayingInfo = info
        nowPlaying.playbackState = snapshot.playing ? .playing : .paused
    }

    func release() {
        clearArtwork()
        deactivateControls()
    }
    #else
    init(command: @escaping (String, Any?) -> Void) { _ = command }
    func setActive(_ next: Bool) { _ = next }
    func update(_ snapshot: Snapshot, force: Bool = false) { _ = (snapshot, force) }
    func release() {}
    #endif
}
