import UIKit
#if os(iOS)
import WebKit
#endif

@main
final class GiliGiliApplication: UIResponder, UIApplicationDelegate {
    #if targetEnvironment(simulator)
    private let started = DispatchTime.now().uptimeNanoseconds
    func presented() {
        guard ProcessInfo.processInfo.environment["GILIGILI_PERF_WORKER"] == "1" else { return }
        let elapsed = (DispatchTime.now().uptimeNanoseconds - started) / 1000
        fputs("giligili.startup stage=WindowPresented elapsed_us=\(elapsed)\nhome\n", stderr)
    }
    #endif

    func application(
        _ application: UIApplication,
        didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]? = nil
    ) -> Bool {
        BackgroundDownloads.shared.register()
        return true
    }

    func application(_ application: UIApplication,
        configurationForConnecting session: UISceneSession,
        options: UIScene.ConnectionOptions) -> UISceneConfiguration {
        let configuration = UISceneConfiguration(name: nil, sessionRole: session.role)
        configuration.delegateClass = GiliGiliScene.self
        return configuration
    }
}

final class GiliGiliScene: UIResponder, UIWindowSceneDelegate {
    var window: UIWindow?

    func scene(_ scene: UIScene, willConnectTo session: UISceneSession,
               options connectionOptions: UIScene.ConnectionOptions) {
        guard let scene = scene as? UIWindowScene else { return }
        let window = GiliGiliWindow(windowScene: scene)
        let controller = GiliGiliController()
        #if os(iOS)
        for context in connectionOptions.urlContexts {
            controller.receiveIncomingURL(context.url)
        }
        for activity in connectionOptions.userActivities
            where activity.activityType == NSUserActivityTypeBrowsingWeb {
            if let url = activity.webpageURL {
                controller.receiveIncomingURL(url)
            }
        }
        #endif
        window.rootViewController = controller
        self.window = window
        window.makeKeyAndVisible()
    }

    #if os(iOS)
    func sceneDidBecomeActive(_ scene: UIScene) {
        DownloadActivityPresenter.shared.resume()
        (window?.rootViewController as? GiliGiliController)?.consumeSharedLink()
    }

    func scene(_ scene: UIScene, openURLContexts URLContexts: Set<UIOpenURLContext>) {
        guard let controller = window?.rootViewController as? GiliGiliController else { return }
        for context in URLContexts {
            controller.receiveIncomingURL(context.url)
        }
    }

    func scene(_ scene: UIScene, continue userActivity: NSUserActivity) {
        guard userActivity.activityType == NSUserActivityTypeBrowsingWeb,
              let url = userActivity.webpageURL,
              let controller = window?.rootViewController as? GiliGiliController else { return }
        controller.receiveIncomingURL(url)
    }

    func sceneDidEnterBackground(_ scene: UIScene) {
        (window?.rootViewController as? GiliGiliController)?.beginBackgroundGrace()
    }

    func sceneWillEnterForeground(_ scene: UIScene) {
        (window?.rootViewController as? GiliGiliController)?.endBackgroundGrace()
    }

    @available(iOS 26.0, *)
    func windowScene(
        _ windowScene: UIWindowScene,
        didUpdateEffectiveGeometry previousEffectiveGeometry: UIWindowScene.Geometry
    ) {
        (window?.rootViewController as? GiliGiliController)?.updateRotationAvailability()
    }
    #endif
}

final class GiliGiliWindow: UIWindow {
    #if os(iOS)
    private func keyboard(_ key: UIKey) -> String? {
        let flags = key.modifierFlags.intersection([.control, .command, .alternate, .shift])
        let character = key.charactersIgnoringModifiers.lowercased()
        if flags == .alternate {
            if key.keyCode == .keyboardLeftArrow { return "back" }
            if key.keyCode == .keyboardRightArrow { return "shortcut:alt-right" }
            return nil
        }
        if flags == .command || flags == .control {
            switch character {
            case "f", "o", "r", ",", "1", "2", "3", "4", "5":
                return "shortcut:secondary-\(character)"
            case "[", "]": return "shortcut:ctrl-\(character)"
            default: return nil
            }
        }
        let letter = character.count == 1 && "abcdefghijklmnopqrstuvwxyz".contains(character)
        if flags == .shift {
            if key.keyCode == .keyboardRightArrow { return "shortcut:shift-right" }
            if key.keyCode == .keyboardTab { return "shiftTab" }
            if key.keyCode == .keyboardSlash { return "shortcut:shift-/" }
            return letter ? "shortcut:shift-\(character)" : nil
        }
        guard flags.isEmpty else { return nil }
        switch key.keyCode {
        case .keyboardUpArrow: return "up"
        case .keyboardDownArrow: return "down"
        case .keyboardLeftArrow: return "left"
        case .keyboardRightArrow: return "right"
        case .keyboardTab: return "tab"
        case .keyboardEscape: return "back"
        case .keyboardSpacebar: return "toggle"
        case .keyboardReturnOrEnter, .keypadEnter: return "ok"
        default:
            guard letter || (character.count == 1 && "0123456789,.[]".contains(character)) else { return nil }
            return "shortcut:\(character)"
        }
    }
    #endif

    private func action(_ press: UIPress, _ controller: GiliGiliController) -> String? {
        #if os(iOS)
        if let key = press.key { return keyboard(key) }
        #endif
        switch press.type {
        case .upArrow: return "up"
        case .downArrow: return "down"
        case .leftArrow: return "left"
        case .rightArrow: return "right"
        case .select: return "ok"
        case .menu where controller.handlesBack: return "back"
        case .playPause: return "toggle"
        #if os(tvOS)
        case .pageUp: return "pageUp"
        case .pageDown: return "pageDown"
        #endif
        default: return nil
        }
    }

    override func sendEvent(_ event: UIEvent) {
        #if os(iOS)
        guard UIDevice.current.userInterfaceIdiom != .phone else {
            super.sendEvent(event)
            return
        }
        #endif
        guard let presses = event as? UIPressesEvent,
              let controller = rootViewController as? GiliGiliController,
              !controller.editingText else {
            super.sendEvent(event)
            return
        }
        var handled = false
        for press in presses.allPresses {
            guard let key = action(press, controller) else { continue }
            if press.phase == .began {
                #if os(tvOS)
                if press.type == .playPause
                    && !SystemPlaybackCoordinator.shared.acceptHardwarePlayPause(
                        now: ProcessInfo.processInfo.systemUptime
                    ) {
                    handled = true
                    continue
                }
                #endif
                controller.route(key)
            }
            if key == "right" || key == "ok" {
                if press.phase == .ended { controller.route(key == "right" ? "rightUp" : "okUp") }
                if press.phase == .cancelled { controller.route("cancelKeys") }
            }
            handled = true
        }
        if !handled { super.sendEvent(event) }
    }
}

final class GiliGiliController: UIViewController {
    private var host: UnsafeMutableRawPointer?
    #if os(iOS)
    let documents = SettingsDocument()
    private var fullscreen = false
    private var lockedOrientations: UIInterfaceOrientationMask?
    private var overriddenOrientation = false
    private var lastCanRotate: Bool?
    private var inPiP = false
    private var pendingURLs: [URL] = []
    private var lastDirectLink = Date.distantPast
    private let clipboard = ClipboardSuggestions()
    private var backgroundTask: UIBackgroundTaskIdentifier = .invalid
    private var backgroundGraceTimer: Task<Void, Never>?
    #endif
    #if targetEnvironment(simulator) && GILIGILI_TESTS
    private var testInput: DispatchSourceFileSystemObject?
    private weak var testField: UITextField?
    #endif
    private let shield = UIView()
    private var accountOpen = false
    var handlesBack = false
    var editingText = false

    #if os(iOS)
    override var prefersStatusBarHidden: Bool { fullscreen }
    override var prefersHomeIndicatorAutoHidden: Bool { fullscreen }

    override var supportedInterfaceOrientations: UIInterfaceOrientationMask {
        if let locked = lockedOrientations {
            return locked
        }
        return UIDevice.current.userInterfaceIdiom == .pad ? .all : .allButUpsideDown
    }
    #endif

    static func find(parent: UInt) -> GiliGiliController? {
        UIApplication.shared.connectedScenes
            .compactMap { $0 as? UIWindowScene }
            .flatMap { $0.windows }
            .compactMap { $0.rootViewController as? GiliGiliController }
            .first { $0.isViewLoaded && UInt(bitPattern: Unmanaged.passUnretained($0.view).toOpaque()) == parent }
    }

    override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        #if targetEnvironment(simulator)
        (UIApplication.shared.delegate as? GiliGiliApplication)?.presented()
        #endif
        #if os(iOS)
        updateRotationAvailability()
        #endif
    }

    #if os(iOS)
    override func viewDidLayoutSubviews() {
        super.viewDidLayoutSubviews()
        updateRotationAvailability()
    }

    override func viewWillTransition(to size: CGSize, with coordinator: UIViewControllerTransitionCoordinator) {
        super.viewWillTransition(to: size, with: coordinator)
        coordinator.animate(alongsideTransition: nil) { [weak self] _ in
            self?.updateRotationAvailability()
        }
    }
    #endif

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = UIColor(white: 0.12, alpha: 1)
        #if GILIGILI_TESTS && targetEnvironment(simulator)
        if ProcessInfo.processInfo.environment["GILIGILI_MPV_TEST"] == "1" {
            Task { await MpvTest.run(in: view) }
            return
        }
        #endif
        #if targetEnvironment(simulator)
        if GiliGiliMediaRelay.benchmarkVideo != nil {
            Task { await PlaybackBenchmark.run(in: view) }
            return
        }
        #endif
        let files: URL
        let cache: URL
        #if os(iOS)
        let fileManager = FileManager.default
        files = fileManager.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
        cache = fileManager.urls(for: .cachesDirectory, in: .userDomainMask)[0]
        try? fileManager.createDirectory(at: files, withIntermediateDirectories: true)
        var offlineDir = files.appendingPathComponent("giligili/data/offline", isDirectory: true)
        try? fileManager.createDirectory(at: offlineDir, withIntermediateDirectories: true)
        var excluded = URLResourceValues()
        excluded.isExcludedFromBackup = true
        try? offlineDir.setResourceValues(excluded)
        #else
        let caches = FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask)[0]
        files = caches.appendingPathComponent("giligili/library", isDirectory: true)
        cache = caches.appendingPathComponent("giligili/cache", isDirectory: true)
        #endif
        GiliGiliVideoSource.configureLocalRoot(files.appendingPathComponent("giligili", isDirectory: true))
        host = files.path.withCString { filesPtr in
            cache.path.withCString { cachePtr in
                giligili_install(Unmanaged.passUnretained(view).toOpaque(), filesPtr, cachePtr)
            }
        }
        #if os(iOS)
        deliverPendingURLs()
        #endif
        #if os(tvOS)
        for direction: UISwipeGestureRecognizer.Direction in [.left, .right, .up, .down] {
            let gesture = UISwipeGestureRecognizer(target: self, action: #selector(swipe(_:)))
            gesture.direction = direction
            view.addGestureRecognizer(gesture)
        }
        #endif
        #if targetEnvironment(simulator) && GILIGILI_TESTS
        let file = FileManager.default.temporaryDirectory.appendingPathComponent("remote.keys")
        if FileManager.default.createFile(atPath: file.path, contents: nil) {
            let fd = open(file.path, O_EVTONLY)
            if fd >= 0 {
                let inputs = DispatchSource.makeFileSystemObjectSource(fileDescriptor: fd, eventMask: .write, queue: .main)
                inputs.setEventHandler { [weak self] in
                    guard let value = try? String(contentsOf: file, encoding: .utf8), value.count < 128 else { return }
                    if value.hasPrefix("text "), let field = self?.testField, field.isEditing {
                        field.text = String(value.dropFirst(5)).trimmingCharacters(in: .newlines)
                        field.sendActions(for: .editingChanged)
                        _ = field.delegate?.textFieldShouldReturn?(field)
                        return
                    }
                    for key in value.split(whereSeparator: { $0.isWhitespace }) {
                        if key == "okDown" { self?.route("ok") }
                        if key == "rightDown" { self?.route("right") }
                        if ["up","down","left","right","ok","back","toggle","play","pause","previous","next","rewind","forward","pageUp","pageDown","menu","search","rightUp","okUp","cancelKeys"].contains(String(key)) {
                            self?.route(String(key))
                            if key == "right" { self?.route("rightUp") }
                            if key == "ok" { self?.route("okUp") }
                        }
                    }
                }
                inputs.setCancelHandler { close(fd) }
                inputs.resume()
                testInput = inputs
            }
        }
        #endif
        shield.backgroundColor = .black
        shield.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        let center = NotificationCenter.default
        center.addObserver(self, selector: #selector(privacy(_:)), name: .accountPrivacy, object: nil)
        center.addObserver(self, selector: #selector(privacy(_:)), name: UIApplication.willResignActiveNotification, object: nil)
        center.addObserver(self, selector: #selector(privacy(_:)), name: UIApplication.didBecomeActiveNotification, object: nil)
        #if os(iOS)
        center.addObserver(self, selector: #selector(privacy(_:)), name: UIScreen.capturedDidChangeNotification, object: nil)
        center.addObserver(self, selector: #selector(sceneChanged), name: UIScene.didActivateNotification, object: nil)
        #endif
        center.addObserver(self, selector: #selector(beginText(_:)), name: UITextField.textDidBeginEditingNotification, object: nil)
        center.addObserver(self, selector: #selector(endText), name: UITextField.textDidEndEditingNotification, object: nil)
        center.addObserver(self, selector: #selector(backState(_:)), name: .appBackState, object: nil)
        center.addObserver(self, selector: #selector(cancelKeys), name: UIApplication.willResignActiveNotification, object: nil)
    }

    @objc private func privacy(_ note: Notification) {
        if let open = note.object as? Bool {
            accountOpen = open
            #if os(iOS)
            if open {
                clipboard.cancel()
                GiliGiliVideoSurface.stopAllPiP(in: view)
            }
            #endif
        }
        var hide = note.name == UIApplication.willResignActiveNotification || UIApplication.shared.applicationState != .active
        #if os(iOS)
        hide = hide || view.window?.screen.isCaptured == true
        #endif
        if accountOpen && hide {
            shield.frame = view.bounds
            view.addSubview(shield)
        } else {
            shield.removeFromSuperview()
        }
    }

    @objc private func beginText(_ note: Notification) {
        cancelKeys()
        editingText = true
        #if targetEnvironment(simulator) && GILIGILI_TESTS
        testField = note.object as? UITextField
        #endif
    }
    @objc private func endText() { editingText = false }
    @objc private func cancelKeys() { route("cancelKeys") }
    @objc private func backState(_ note: Notification) { handlesBack = note.object as? Bool ?? false }

    #if os(iOS)
    @objc private func sceneChanged() {
        updateRotationAvailability()
    }

    func setPiPActive(_ active: Bool) {
        guard inPiP != active else { return }
        inPiP = active
        if active { clipboard.cancel() }
        if let host {
            giligili_pip_mode(host, active)
        }
        updateRotationAvailability()
    }

    func handlePiPRequest(id: UInt64, active: Bool) {
        if !active {
            GiliGiliVideoSurface.stopAllPiP(in: view)
            giligili_pip_result(id, true)
            return
        }
        guard !accountOpen,
              let surface = GiliGiliVideoSurface.pipCandidate(in: view) else {
            giligili_pip_result(id, false)
            return
        }
        surface.requestPictureInPicture(controller: self) { ok in
            giligili_pip_result(id, ok)
        }
    }

    func receiveIncomingURL(_ url: URL) {
        clipboard.skip()
        lastDirectLink = Date()
        enqueueIncomingURL(url)
    }

    func consumeSharedLink() {
        let cutoff = lastDirectLink
        Task { [weak self] in
            let stored = await Task.detached { ShareInbox.shared()?.take(after: cutoff) }.value
            guard let self, self.lastDirectLink == cutoff else { return }
            if let stored {
                self.clipboard.skip()
                self.enqueueIncomingURL(stored)
            } else if self.view.window?.windowScene?.activationState == .foregroundActive {
                self.checkClipboard()
            }
        }
    }

    func enableClipboard(_ enabled: Bool) {
        clipboard.enabled = enabled
    }

    private func checkClipboard() {
        guard !accountOpen, !inPiP else { return }
        clipboard.check { [weak self] link in
            guard let self, let host = self.host, !self.accountOpen, !self.inPiP,
                  self.view.window?.windowScene?.activationState == .foregroundActive else { return }
            link.withCString { giligili_clipboard_suggestion(host, $0) }
        }
    }

    private func enqueueIncomingURL(_ url: URL) {
        if host != nil {
            deliverIncomingURL(url)
        } else if pendingURLs.count < 8 {
            pendingURLs.append(url)
        }
    }

    private func deliverPendingURLs() {
        guard host != nil, !pendingURLs.isEmpty else { return }
        let queued = pendingURLs
        pendingURLs.removeAll()
        for url in queued {
            deliverIncomingURL(url)
        }
    }

    private func deliverIncomingURL(_ url: URL) {
        guard let host, let resolved = IncomingLink.resolve(url) else { return }
        resolved.withCString { giligili_open_url(host, $0) }
    }

    func beginBackgroundGrace() {
        clipboard.background()
        endBackgroundGrace()
        if BackgroundDownloads.shared.enterBackground() {
            return
        }
        let id = UIApplication.shared.beginBackgroundTask(withName: "giligili.background.grace") { [weak self] in
            Task { @MainActor in
                self?.endBackgroundGrace()
            }
        }
        guard id != .invalid else { return }
        backgroundTask = id
        backgroundGraceTimer = Task { @MainActor [weak self] in
            try? await Task.sleep(nanoseconds: 20_000_000_000)
            guard let self, !Task.isCancelled else { return }
            self.endBackgroundGrace()
        }
    }

    func endBackgroundGrace() {
        BackgroundDownloads.shared.enterForeground()
        backgroundGraceTimer?.cancel()
        backgroundGraceTimer = nil
        if backgroundTask != .invalid {
            let id = backgroundTask
            backgroundTask = .invalid
            UIApplication.shared.endBackgroundTask(id)
        }
    }

    func updateRotationAvailability() {
        guard let host else { return }
        let allowed = canRotateNow()
        if !allowed {
            releaseOrientation()
        }
        if lastCanRotate != allowed {
            lastCanRotate = allowed
            giligili_can_rotate(host, allowed)
        }
    }

    private func isFullScreenScene(_ scene: UIWindowScene) -> Bool {
        let windowSize = view.window?.bounds.size ?? .zero
        let screenSize = scene.screen.bounds.size
        guard windowSize.width > 0, windowSize.height > 0,
              screenSize.width > 0, screenSize.height > 0 else {
            return false
        }
        return abs(windowSize.width - screenSize.width) <= 1.0
            && abs(windowSize.height - screenSize.height) <= 1.0
    }

    private func canRotateNow() -> Bool {
        guard !inPiP, let scene = view.window?.windowScene else { return false }
        let orientation = scene.effectiveGeometry.interfaceOrientation
        guard orientation.isPortrait || orientation.isLandscape else { return false }
        return isFullScreenScene(scene)
    }

    func setFullscreen(_ active: Bool) {
        fullscreen = active
        if !active {
            releaseOrientation()
        }
        setNeedsStatusBarAppearanceUpdate()
        setNeedsUpdateOfHomeIndicatorAutoHidden()
    }

    func handleRotate(_ mode: String) -> Bool {
        if mode == "release" || mode == "unlock" {
            releaseOrientation()
            return true
        }
        if mode == "return_portrait" {
            return returnToPortrait()
        }
        guard fullscreen && canRotateNow(),
              let scene = view.window?.windowScene else {
            return false
        }
        let current = scene.effectiveGeometry.interfaceOrientation
        switch mode {
        case "lock":
            guard let mask = lockMask(for: current) else { return false }
            lockedOrientations = mask
            overriddenOrientation = true
            setNeedsUpdateOfSupportedInterfaceOrientations()
            scene.requestGeometryUpdate(.iOS(interfaceOrientations: mask)) { _ in }
            return true
        case "toggle":
            let target: UIInterfaceOrientationMask = current.isPortrait ? .landscape : .portrait
            applyOrientation(target, in: scene)
            return true
        case "landscape":
            applyOrientation(.landscape, in: scene)
            return true
        case "portrait":
            applyOrientation(.portrait, in: scene)
            return true
        default:
            return false
        }
    }

    private func lockMask(for orientation: UIInterfaceOrientation) -> UIInterfaceOrientationMask? {
        switch orientation {
        case .portrait: return .portrait
        case .portraitUpsideDown:
            return UIDevice.current.userInterfaceIdiom == .pad ? .portraitUpsideDown : .portrait
        case .landscapeLeft: return .landscapeLeft
        case .landscapeRight: return .landscapeRight
        default: return nil
        }
    }

    private func applyOrientation(_ target: UIInterfaceOrientationMask, in scene: UIWindowScene) {
        if lockedOrientations != nil {
            lockedOrientations = target
            setNeedsUpdateOfSupportedInterfaceOrientations()
        }
        overriddenOrientation = true
        scene.requestGeometryUpdate(.iOS(interfaceOrientations: target)) { _ in }
    }

    private func returnToPortrait() -> Bool {
        let hadLock = lockedOrientations != nil
        lockedOrientations = nil
        overriddenOrientation = false
        if hadLock {
            setNeedsUpdateOfSupportedInterfaceOrientations()
        }
        guard canRotateNow(),
              let scene = view.window?.windowScene else {
            return false
        }
        if scene.effectiveGeometry.interfaceOrientation.isLandscape {
            scene.requestGeometryUpdate(.iOS(interfaceOrientations: .portrait)) { _ in }
        }
        return true
    }

    private func releaseOrientation() {
        let hadLock = lockedOrientations != nil
        let hadOverride = overriddenOrientation
        lockedOrientations = nil
        overriddenOrientation = false
        if hadLock {
            setNeedsUpdateOfSupportedInterfaceOrientations()
        }
        if (hadLock || hadOverride),
           let scene = view.window?.windowScene,
           isFullScreenScene(scene),
           let deviceMask = physicalOrientationMask() {
            scene.requestGeometryUpdate(.iOS(interfaceOrientations: deviceMask)) { _ in }
        }
    }

    private func physicalOrientationMask() -> UIInterfaceOrientationMask? {
        switch UIDevice.current.orientation {
        case .portrait: return .portrait
        case .portraitUpsideDown:
            return UIDevice.current.userInterfaceIdiom == .pad ? .portraitUpsideDown : nil
        case .landscapeLeft, .landscapeRight: return .landscape
        default: return nil
        }
    }
    #endif

    @objc private func swipe(_ gesture: UISwipeGestureRecognizer) {
        guard !editingText && gesture.state == .ended else { return }
        switch gesture.direction {
        case .left: route("left")
        case .right: route("right"); route("rightUp")
        case .up: route("up")
        case .down: route("down")
        default: break
        }
    }

    func route(_ key: String) {
        key.withCString { giligili_key(host, $0) }
    }

    deinit {
        #if targetEnvironment(simulator) && GILIGILI_TESTS
        testInput?.cancel()
        #endif
        giligili_close(host)
    }
}

extension Notification.Name {
    static let accountPrivacy = Notification.Name("GiliGiliAccountPrivacy")
    static let appBackState = Notification.Name("GiliGiliBackState")
}

@_cdecl("giligili_back_state")
func setAppBackState(_ active: Bool) {
    DispatchQueue.main.async {
        NotificationCenter.default.post(name: .appBackState, object: active)
    }
}

@_cdecl("giligili_account_privacy")
func setAccountPrivacy(_ active: Bool) {
    DispatchQueue.main.async {
        NotificationCenter.default.post(name: .accountPrivacy, object: active)
    }
}

@_cdecl("giligili_fullscreen")
func setAppFullscreen(_ parent: UInt, _ active: Bool) {
    #if os(iOS)
    DispatchQueue.main.async {
        GiliGiliController.find(parent: parent)?.setFullscreen(active)
    }
    #else
    _ = (parent, active)
    #endif
}

@_cdecl("giligili_rotate_request")
func requestAppRotation(_ id: UInt64, _ parent: UInt, _ bytes: UnsafePointer<UInt8>, _ length: Int) {
    let mode = String(decoding: UnsafeBufferPointer(start: bytes, count: length), as: UTF8.self)
    #if os(iOS)
    DispatchQueue.main.async {
        let ok = GiliGiliController.find(parent: parent)?.handleRotate(mode) ?? false
        giligili_rotate_result(id, ok)
    }
    #else
    _ = (parent, mode)
    giligili_rotate_result(id, false)
    #endif
}

@_cdecl("giligili_pip_request")
func requestAppPiP(_ id: UInt64, _ parent: UInt, _ active: Bool) {
    #if os(iOS)
    DispatchQueue.main.async {
        guard let controller = GiliGiliController.find(parent: parent) else {
            giligili_pip_result(id, false)
            return
        }
        controller.handlePiPRequest(id: id, active: active)
    }
    #else
    _ = (parent, active)
    giligili_pip_result(id, false)
    #endif
}

@_cdecl("giligili_web_session")
func handleWebSession(_ id: UInt64, _ bytes: UnsafePointer<UInt8>, _ length: Int) {
    #if os(iOS)
    let data = Data(bytes: bytes, count: length)
    DispatchQueue.main.async {
        guard let object = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              let action = object["action"] as? String else {
            giligili_web_session_result(id, false)
            return
        }
        let store = WKWebsiteDataStore.default()
        let allTypes = WKWebsiteDataStore.allWebsiteDataTypes()
        if action == "clear" {
            store.removeData(ofTypes: allTypes, modifiedSince: .distantPast) {
                giligili_web_session_result(id, true)
            }
            return
        }
        guard action == "sync",
              let origin = object["origin"] as? String,
              let url = URL(string: origin),
              url.scheme == "https",
              let host = url.host?.lowercased(),
              host == "bilibili.com" || host.hasSuffix(".bilibili.com"),
              let rawCookies = object["cookies"] as? [[String: Any]] else {
            giligili_web_session_result(id, false)
            return
        }
        var parsed: [HTTPCookie] = []
        for entry in rawCookies {
            guard let name = entry["name"] as? String, !name.isEmpty,
                  let value = entry["value"] as? String, !value.isEmpty else {
                continue
            }
            let domain = (entry["domain"] as? String) ?? ".bilibili.com"
            guard domain == ".bilibili.com" || domain == "bilibili.com" else { continue }
            let path = (entry["path"] as? String) ?? "/"
            var props: [HTTPCookiePropertyKey: Any] = [
                .name: name,
                .value: value,
                .domain: domain,
                .path: path,
            ]
            if (entry["secure"] as? Bool) ?? true {
                props[.secure] = "TRUE"
            }
            if (entry["httpOnly"] as? Bool) ?? false {
                props[HTTPCookiePropertyKey("HttpOnly")] = "TRUE"
            }
            if let cookie = HTTPCookie(properties: props) {
                parsed.append(cookie)
            }
        }
        store.removeData(ofTypes: allTypes, modifiedSince: .distantPast) {
            if parsed.isEmpty {
                giligili_web_session_result(id, true)
                return
            }
            let group = DispatchGroup()
            for cookie in parsed {
                group.enter()
                store.httpCookieStore.setCookie(cookie) {
                    group.leave()
                }
            }
            group.notify(queue: .main) {
                giligili_web_session_result(id, true)
            }
        }
    }
    #else
    _ = (bytes, length)
    giligili_web_session_result(id, false)
    #endif
}

@_cdecl("giligili_clear_app_data")
func clearAppData(_ id: UInt64, _ files: UnsafePointer<CChar>, _ cache: UnsafePointer<CChar>) {
    let filesPath = String(cString: files)
    let cachePath = String(cString: cache)
    DispatchQueue.global(qos: .userInitiated).async {
        let credentialsCleared = clearCredentials()
        URLCache.shared.removeAllCachedResponses()
        HTTPCookieStorage.shared.removeCookies(since: .distantPast)
        let manager = FileManager.default
        let cacheURL = URL(fileURLWithPath: cachePath, isDirectory: true)
        if let items = try? manager.contentsOfDirectory(
            at: cacheURL,
            includingPropertiesForKeys: nil
        ) {
            for item in items where item.lastPathComponent != "giligili" {
                try? manager.removeItem(at: item)
            }
        }
        let filesURL = URL(fileURLWithPath: filesPath, isDirectory: true)
        if let items = try? manager.contentsOfDirectory(
            at: filesURL,
            includingPropertiesForKeys: nil
        ) {
            for item in items where item.lastPathComponent != "giligili" {
                try? manager.removeItem(at: item)
            }
        }
        #if os(iOS)
        DispatchQueue.main.async {
            WKWebsiteDataStore.default().removeData(
                ofTypes: WKWebsiteDataStore.allWebsiteDataTypes(),
                modifiedSince: .distantPast
            ) {
                giligili_clear_app_data_result(id, credentialsCleared)
            }
        }
        #else
        giligili_clear_app_data_result(id, credentialsCleared)
        #endif
    }
}
