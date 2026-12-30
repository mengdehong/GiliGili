import UIKit
#if os(iOS)
import BackgroundTasks
#endif

@MainActor
final class BackgroundDownloads {
    static let shared = BackgroundDownloads()
    static let processingIdentifier = "io.github.giligili.ios.downloads"

    private var active = false
    private var waitingForWifi = false
    #if os(iOS)
    private var registered = false
    private var inBackground = false
    private var backgroundTask: UIBackgroundTaskIdentifier = .invalid
    private var activeProcessingTask: BGProcessingTask?
    #endif

    private init() {}

    func register() {
        #if os(iOS)
        guard !registered else { return }
        registered = true
        BGTaskScheduler.shared.register(
            forTaskWithIdentifier: Self.processingIdentifier,
            using: nil
        ) { task in
            guard let processing = task as? BGProcessingTask else {
                task.setTaskCompleted(success: false)
                return
            }
            Task { @MainActor in
                BackgroundDownloads.shared.handleProcessingTask(processing)
            }
        }
        #endif
    }

    func update(active: Bool, waitingForWifi: Bool) {
        self.active = active
        self.waitingForWifi = waitingForWifi
        #if os(iOS)
        if !active {
            finishProcessingTask(success: true)
            BGTaskScheduler.shared.cancel(taskRequestWithIdentifier: Self.processingIdentifier)
            endBackgroundTask()
        } else if inBackground && backgroundTask == .invalid && activeProcessingTask == nil {
            beginBackgroundExecution()
        }
        #endif
    }

    func enterBackground() -> Bool {
        #if os(iOS)
        inBackground = true
        guard active else {
            BGTaskScheduler.shared.cancel(taskRequestWithIdentifier: Self.processingIdentifier)
            return false
        }
        beginBackgroundExecution()
        return true
        #else
        return false
        #endif
    }

    func enterForeground() {
        #if os(iOS)
        inBackground = false
        endBackgroundTask()
        finishProcessingTask(success: true)
        BGTaskScheduler.shared.cancel(taskRequestWithIdentifier: Self.processingIdentifier)
        #endif
    }

    #if os(iOS)
    private func beginBackgroundExecution() {
        endBackgroundTask()
        let taskID = UIApplication.shared.beginBackgroundTask(withName: Self.processingIdentifier) {
            giligili_suspend_background_downloads()
            Task { @MainActor in
                BackgroundDownloads.shared.handleBackgroundExpiration()
            }
        }
        if taskID == .invalid {
            giligili_suspend_background_downloads()
            DownloadActivityPresenter.shared.update(remaining: 0, percent: -1)
            scheduleProcessingTask()
            return
        }
        backgroundTask = taskID
    }

    private func handleBackgroundExpiration() {
        DownloadActivityPresenter.shared.update(remaining: 0, percent: -1)
        if active {
            scheduleProcessingTask()
        }
        endBackgroundTask()
    }

    private func scheduleProcessingTask() {
        guard active else { return }
        let request = BGProcessingTaskRequest(identifier: Self.processingIdentifier)
        request.requiresNetworkConnectivity = true
        request.requiresExternalPower = false
        try? BGTaskScheduler.shared.submit(request)
    }

    private func handleProcessingTask(_ task: BGProcessingTask) {
        activeProcessingTask = task
        task.expirationHandler = {
            giligili_suspend_background_downloads()
            Task { @MainActor in
                BackgroundDownloads.shared.finishProcessingTask(success: false)
            }
        }
        if !active {
            finishProcessingTask(success: true)
        }
    }

    private func endBackgroundTask() {
        guard backgroundTask != .invalid else { return }
        let id = backgroundTask
        backgroundTask = .invalid
        UIApplication.shared.endBackgroundTask(id)
    }

    private func finishProcessingTask(success: Bool) {
        guard let task = activeProcessingTask else { return }
        activeProcessingTask = nil
        task.setTaskCompleted(success: success)
    }
    #endif
}

@_cdecl("giligili_background_download_state")
func setBackgroundDownloadState(_ remaining: UInt32, _ waitingForWifi: Bool, _ percent: Int32) {
    DispatchQueue.main.async {
        BackgroundDownloads.shared.update(active: remaining > 0, waitingForWifi: waitingForWifi)
        #if os(iOS)
        DownloadActivityPresenter.shared.update(remaining: Int(remaining), percent: Int(percent))
        #endif
    }
}
