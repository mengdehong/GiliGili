import Foundation

@MainActor
final class PlaybackAudio {
    enum Mode: Sendable { case ambient, movie }
    typealias Completed = @MainActor @Sendable (Bool) -> Void
    typealias Transition = (Mode?, Mode?, @escaping Completed) -> Void

    private struct WeakOwner {
        let id: ObjectIdentifier
        weak var value: AnyObject?

        init(_ object: AnyObject) {
            id = ObjectIdentifier(object)
            value = object
        }

        var isAlive: Bool { value != nil }
    }

    private struct ActiveSession {
        let owner: WeakOwner
        let mode: Mode
    }

    private struct DesiredActivation {
        let owner: WeakOwner
        let mode: Mode
        let requestId: UInt64
        let ready: (Bool) -> Void
    }

    private enum PendingIntent {
        case activate(DesiredActivation)
        case deactivate
    }

    private enum InFlightTransition {
        case activate(DesiredActivation)
        case deactivate(requestId: UInt64)

        var requestId: UInt64 {
            switch self {
            case .activate(let request): return request.requestId
            case .deactivate(let id): return id
            }
        }
    }

    private enum SessionState {
        case inactive
        case active(ActiveSession)
        case transitioning(current: ActiveSession?, inFlight: InFlightTransition, pending: PendingIntent?)
    }

    private let transition: Transition
    private var state: SessionState = .inactive
    private var nextId: UInt64 = 0

    init(transition: @escaping Transition) {
        self.transition = transition
    }

    func isActive(for owner: AnyObject) -> Bool {
        let ownerId = ObjectIdentifier(owner)
        switch state {
        case .inactive:
            return false
        case .active(let session):
            return session.owner.id == ownerId && session.owner.isAlive
        case .transitioning(let current, _, _):
            guard let current else { return false }
            return current.owner.id == ownerId && current.owner.isAlive
        }
    }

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

    func activate(_ owner: AnyObject, mixing: Bool, ready: @escaping (Bool) -> Void) -> Bool {
        let mode: Mode = mixing ? .ambient : .movie
        let weakOwner = WeakOwner(owner)
        switch state {
        case .inactive:
            let request = DesiredActivation(owner: weakOwner, mode: mode, requestId: allocateRequestId(), ready: ready)
            startActivation(request, previousMode: nil, current: nil)
            return false
        case .active(let session):
            if session.mode == mode {
                state = .active(ActiveSession(owner: weakOwner, mode: mode))
                return true
            }
            let retainedCurrent: ActiveSession? = session.owner.id == weakOwner.id && session.owner.isAlive ? session : nil
            let request = DesiredActivation(owner: weakOwner, mode: mode, requestId: allocateRequestId(), ready: ready)
            startActivation(request, previousMode: session.mode, current: retainedCurrent)
            return false
        case .transitioning(let current, let inFlight, _):
            let retainedCurrent: ActiveSession?
            if let current, current.owner.id == weakOwner.id && current.owner.isAlive {
                retainedCurrent = current
            } else {
                retainedCurrent = nil
            }
            let request = DesiredActivation(owner: weakOwner, mode: mode, requestId: allocateRequestId(), ready: ready)
            state = .transitioning(current: retainedCurrent, inFlight: inFlight, pending: .activate(request))
            return false
        }
    }

    func deactivate(_ owner: AnyObject) {
        let ownerId = ObjectIdentifier(owner)
        switch state {
        case .inactive:
            return
        case .active(let session):
            guard session.owner.id == ownerId || !session.owner.isAlive else { return }
            startDeactivation(previousMode: session.mode)
        case .transitioning(let current, let inFlight, let pending):
            switch pending {
            case .activate(let queued):
                guard queued.owner.id == ownerId || !queued.owner.isAlive else { return }
                let nextCurrent = current?.owner.id == ownerId ? nil : current
                state = .transitioning(current: nextCurrent, inFlight: inFlight, pending: .deactivate)
            case .deactivate:
                return
            case nil:
                switch inFlight {
                case .activate(let activeRequest):
                    guard activeRequest.owner.id == ownerId || !activeRequest.owner.isAlive else { return }
                    let nextCurrent = current?.owner.id == ownerId ? nil : current
                    state = .transitioning(current: nextCurrent, inFlight: inFlight, pending: .deactivate)
                case .deactivate:
                    return
                }
            }
        }
    }

    private func allocateRequestId() -> UInt64 {
        nextId &+= 1
        return nextId
    }

    private func startActivation(_ request: DesiredActivation, previousMode: Mode?, current: ActiveSession?) {
        let requestId = request.requestId
        state = .transitioning(current: current, inFlight: .activate(request), pending: nil)
        transition(previousMode, request.mode) { [weak self] success in
            self?.finishTransition(requestId: requestId, success: success)
        }
    }

    private func startDeactivation(previousMode: Mode) {
        let requestId = allocateRequestId()
        state = .transitioning(current: nil, inFlight: .deactivate(requestId: requestId), pending: nil)
        transition(previousMode, nil) { [weak self] success in
            self?.finishTransition(requestId: requestId, success: success)
        }
    }

    private func finishTransition(requestId: UInt64, success: Bool) {
        guard case .transitioning(_, let inFlight, let pending) = state,
              inFlight.requestId == requestId else { return }
        let achievedMode: Mode?
        switch inFlight {
        case .activate(let request):
            achievedMode = success ? request.mode : nil
        case .deactivate:
            achievedMode = nil
        }

        switch pending {
        case .activate(let queued):
            guard queued.owner.isAlive else {
                if let achievedMode {
                    startDeactivation(previousMode: achievedMode)
                } else {
                    state = .inactive
                }
                return
            }
            if let achievedMode, achievedMode == queued.mode {
                state = .active(ActiveSession(owner: queued.owner, mode: achievedMode))
                queued.ready(true)
            } else {
                startActivation(queued, previousMode: achievedMode, current: nil)
            }
        case .deactivate:
            if let achievedMode {
                startDeactivation(previousMode: achievedMode)
            } else {
                state = .inactive
            }
        case nil:
            switch inFlight {
            case .activate(let request):
                if success {
                    if request.owner.isAlive {
                        state = .active(ActiveSession(owner: request.owner, mode: request.mode))
                        request.ready(true)
                    } else {
                        startDeactivation(previousMode: request.mode)
                    }
                } else {
                    state = .inactive
                    if request.owner.isAlive {
                        request.ready(false)
                    }
                }
            case .deactivate:
                state = .inactive
            }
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
