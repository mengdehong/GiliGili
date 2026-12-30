import UIKit

@MainActor
final class WindowLight {
    #if os(iOS)
    private static var owners: [ObjectIdentifier: WindowLight] = [:]
    private weak var screen: UIScreen?
    private var screenId: ObjectIdentifier?
    private weak var observedScreen: UIScreen?
    private var previous: CGFloat = 0
    private var applied: CGFloat = -1
    private var lastSystemBrightness: CGFloat = -1
    private var observer: NSObjectProtocol?
    private(set) var systemLight: Int = 0
    private let onSystemLightChanged: (Int, Bool) -> Void

    init(onSystemLightChanged: @escaping (Int, Bool) -> Void) {
        self.onSystemLightChanged = onSystemLightChanged
    }

    static func percent(from brightness: CGFloat) -> Int {
        guard brightness.isFinite && brightness >= 0 else { return 0 }
        return max(5, min(100, Int((brightness * 100).rounded())))
    }

    func attach(to target: UIScreen?) {
        if observedScreen === target {
            refreshSystemLight(from: target)
            return
        }
        if let observer {
            NotificationCenter.default.removeObserver(observer)
            self.observer = nil
        }
        observedScreen = target
        lastSystemBrightness = -1
        guard let target else { return }
        let current = target.brightness
        lastSystemBrightness = current
        let level = Self.percent(from: current)
        if level > 0 && level != systemLight {
            systemLight = level
            onSystemLightChanged(level, false)
        }
        observer = NotificationCenter.default.addObserver(
            forName: UIScreen.brightnessDidChangeNotification,
            object: target,
            queue: .main
        ) { [weak self, weak target] _ in
            Task { @MainActor in
                guard let self, let target else { return }
                self.handleExternalBrightnessChange(target)
            }
        }
    }

    func refreshSystemLight(from target: UIScreen?) {
        guard let target else { return }
        let current = target.brightness
        if let id = screenId, Self.owners[id] === self {
            if abs(current - applied) < 0.015 {
                let level = Self.percent(from: previous)
                if level > 0 && level != systemLight {
                    systemLight = level
                    onSystemLightChanged(level, false)
                }
                return
            }
            Self.owners.removeValue(forKey: id)
            screen = nil
            screenId = nil
            applied = -1
            previous = current
            lastSystemBrightness = current
            let level = Self.percent(from: current)
            if level > 0 { systemLight = level }
            onSystemLightChanged(systemLight, true)
            return
        }
        let external = lastSystemBrightness >= 0 && abs(current - lastSystemBrightness) >= 0.015
        lastSystemBrightness = current
        let level = Self.percent(from: current)
        let levelChanged = level > 0 && level != systemLight
        if levelChanged { systemLight = level }
        if external {
            onSystemLightChanged(systemLight, true)
        } else if levelChanged {
            onSystemLightChanged(systemLight, false)
        }
    }

    private func handleExternalBrightnessChange(_ target: UIScreen) {
        let current = target.brightness
        if let id = screenId, Self.owners[id] === self {
            if abs(current - applied) < 0.015 { return }
            Self.owners.removeValue(forKey: id)
            screen = nil
            screenId = nil
            applied = -1
            previous = current
            lastSystemBrightness = current
            let level = Self.percent(from: current)
            if level > 0 { systemLight = level }
            onSystemLightChanged(systemLight, true)
            return
        }
        if lastSystemBrightness >= 0 && abs(current - lastSystemBrightness) < 0.015 { return }
        let external = lastSystemBrightness >= 0
        lastSystemBrightness = current
        let level = Self.percent(from: current)
        let levelChanged = level > 0 && level != systemLight
        if levelChanged { systemLight = level }
        if external {
            onSystemLightChanged(systemLight, true)
        } else if levelChanged {
            onSystemLightChanged(systemLight, false)
        }
    }

    func apply(screen target: UIScreen?, percent: Int) {
        guard let target, percent > 0 else {
            restore()
            return
        }
        let targetId = ObjectIdentifier(target)
        if let existingId = screenId, existingId != targetId {
            restore()
        }
        let currentBrightness = target.brightness
        if Self.owners[targetId] !== self {
            if let prior = Self.owners[targetId], abs(prior.applied - currentBrightness) < 0.015 {
                previous = prior.previous
            } else {
                previous = currentBrightness
            }
            lastSystemBrightness = previous
            Self.owners[targetId] = self
            screen = target
            screenId = targetId
        } else if abs(currentBrightness - applied) >= 0.015 {
            previous = currentBrightness
            lastSystemBrightness = currentBrightness
        }
        let clamped = max(5, min(100, percent))
        let nextValue = CGFloat(clamped) / 100.0
        applied = nextValue
        if abs(target.brightness - nextValue) >= 0.005 {
            target.brightness = nextValue
        }
    }

    func restore() {
        guard let id = screenId else { return }
        let target = screen
        screen = nil
        screenId = nil
        guard Self.owners[id] === self else {
            applied = -1
            return
        }
        Self.owners.removeValue(forKey: id)
        if let target {
            if abs(target.brightness - applied) < 0.015 {
                lastSystemBrightness = previous
                if abs(previous - applied) >= 0.005 {
                    target.brightness = previous
                }
            } else {
                lastSystemBrightness = target.brightness
            }
        }
        applied = -1
        if target != nil {
            let level = Self.percent(from: lastSystemBrightness)
            if level > 0 && level != systemLight {
                systemLight = level
                onSystemLightChanged(level, false)
            }
        }
    }

    func dispose() {
        restore()
        if let observer {
            NotificationCenter.default.removeObserver(observer)
            self.observer = nil
        }
        observedScreen = nil
        lastSystemBrightness = -1
    }
    #else
    private(set) var systemLight: Int = 0
    init(onSystemLightChanged: @escaping (Int, Bool) -> Void) { _ = onSystemLightChanged }
    func attach(to target: UIScreen?) { _ = target }
    func refreshSystemLight(from target: UIScreen?) { _ = target }
    func apply(screen target: UIScreen?, percent: Int) { _ = (target, percent) }
    func restore() {}
    func dispose() {}
    #endif
}
