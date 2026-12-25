import Foundation

/// AVAudioSession is process-wide. Keep at most one transition in flight
/// and the last requested mode. Completions from a removed player must
/// neither restart it nor deactivate the one that replaced it.
@MainActor
final class PlaybackAudio {
    enum Mode: Sendable { case ambient, movie }
    typealias Completed = @MainActor @Sendable (Bool) -> Void
    typealias Transition = (Mode?, Mode?, @escaping Completed) -> Void

    private let transition: Transition
    private var active: Mode?
    private var desired: Mode?
    private weak var owner: AnyObject?
    private var prepared: ((Bool) -> Void)?
    private var changing = false

    init(transition: @escaping Transition) {
        self.transition = transition
    }

    /// True when the audio session is already active for `owner` (including
    /// while switching between `.ambient` and `.movie` without deactivating).
    func isActive(for owner: AnyObject) -> Bool {
        self.owner === owner && active != nil
    }

    /// Classifies CoreAudio HAL POSIX 35 (`EAGAIN`) and AudioQueue output
    /// startup failures so playback skips futile CDN/composition retries.
    nonisolated static func isAudioOutputError(_ error: NSError?) -> Bool {
        guard let root = error, root.domain != NSURLErrorDomain else { return false }
        var current: NSError? = root
        for _ in 0..<8 {
            guard let item = current else { break }
            if item.domain == NSPOSIXErrorDomain && item.code == 35 {
                return true
            }
            if item.domain == NSOSStatusErrorDomain
                && (item.code == 35
                    || (-66686 ... -66660).contains(item.code)
                    || item.code == 1937010544
                    || item.code == 560227702) {
                return true
            }
            current = item.userInfo[NSUnderlyingErrorKey] as? NSError
        }
        return false
    }

    /// A true return value means playback can start now. Otherwise only
    /// the most recent requester receives a completion on the main actor.
    func activate(_ owner: AnyObject, mixing: Bool, ready: @escaping (Bool) -> Void) -> Bool {
        self.owner = owner
        desired = mixing ? .ambient : .movie
        if !changing && desired == active {
            prepared = nil
            return true
        }
        prepared = ready
        advance()
        return false
    }

    func deactivate(_ owner: AnyObject) {
        guard self.owner === owner else { return }
        self.owner = nil
        desired = nil
        prepared = nil
        advance()
    }

    private func advance() {
        guard !changing else { return }
        if active == desired {
            let ready = prepared
            prepared = nil
            ready?(true)
            return
        }
        let next = desired
        changing = true
        transition(active, next) { [weak self] success in
            guard let self else { return }
            self.changing = false
            self.active = success ? next : nil
            if !success && self.desired == next {
                let failed = self.prepared
                self.prepared = nil
                self.desired = nil
                self.owner = nil
                failed?(false)
                return
            }
            self.advance()
        }
    }
}

#if os(tvOS) || os(iOS)
import AVFAudio
import Dispatch

extension PlaybackAudio {
    static let shared = PlaybackAudio { previous, next, done in
        DispatchQueue.global(qos: .userInitiated).async {
            let session = AVAudioSession.sharedInstance()
            guard let next else {
                if previous != nil {
                    try? session.setActive(false, options: .notifyOthersOnDeactivation)
                }
                DispatchQueue.main.async { done(true) }
                return
            }
            do {
                switch next {
                case .ambient: try session.setCategory(.ambient, mode: .default)
                case .movie: try session.setCategory(.playback, mode: .moviePlayback)
                }
                try session.setActive(true)
                DispatchQueue.main.async { done(true) }
            } catch {
                DispatchQueue.main.async { done(false) }
            }
        }
    }
}
#endif
