#if os(iOS)
import ActivityKit
import UIKit

@MainActor
final class DownloadActivityPresenter {
    static let shared = DownloadActivityPresenter()
    private typealias Download = Activity<DownloadAttributes>
    private typealias State = DownloadAttributes.ContentState
    private var activity: Download?
    private var latest: State?
    private var revision = 0
    private var updating = false
    private var dismissed = false
    private var requestFailed = false

    func update(remaining: Int, percent: Int) {
        if remaining == 0 {
            dismissed = false
            requestFailed = false
        }
        latest = remaining > 0 && (0..<100).contains(percent)
            ? State(remaining: remaining, percent: percent) : nil
        reconcile()
    }

    func resume() {
        requestFailed = false
        reconcile()
    }

    private func reconcile() {
        revision &+= 1
        guard !updating else { return }
        updating = true
        Task {
            defer { updating = false }
            while true {
                let current = revision
                await present()
                if current == revision { return }
            }
        }
    }

    private func present() async {
        let existing = Download.activities
        if activity == nil { activity = existing.first }
        for other in existing where other.id != activity?.id {
            await other.end(nil, dismissalPolicy: .immediate)
        }
        guard let latest, ActivityAuthorizationInfo().areActivitiesEnabled else {
            await activity?.end(nil, dismissalPolicy: .immediate)
            activity = nil
            return
        }
        let content = ActivityContent(state: latest, staleDate: Date().addingTimeInterval(300))
        if let current = activity {
            switch current.activityState {
            case .active, .stale:
                if current.content.state != latest || current.activityState == .stale {
                    await current.update(content)
                }
                return
            case .dismissed:
                dismissed = true
                activity = nil
                return
            default:
                activity = nil
            }
        }
        guard !dismissed, !requestFailed, UIApplication.shared.applicationState == .active else { return }
        activity = try? Download.request(attributes: DownloadAttributes(), content: content, pushType: nil)
        requestFailed = activity == nil
    }
}
#endif
