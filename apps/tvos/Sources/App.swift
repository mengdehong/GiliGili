import UIKit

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
        window.rootViewController = GiliGiliController()
        self.window = window
        window.makeKeyAndVisible()
    }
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
        default: return nil
        }
    }

    override func sendEvent(_ event: UIEvent) {
        guard let presses = event as? UIPressesEvent,
              let controller = rootViewController as? GiliGiliController,
              !controller.editingText else {
            super.sendEvent(event)
            return
        }
        var handled = false
        for press in presses.allPresses {
            guard let key = action(press, controller) else { continue }
            if press.phase == .began { controller.route(key) }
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
    #endif
    #if targetEnvironment(simulator) && GILIGILI_TESTS
    private var testInput: DispatchSourceFileSystemObject?
    private weak var testField: UITextField?
    #endif
    private let shield = UIView()
    private var accountOpen = false
    var handlesBack = false
    var editingText = false

    #if targetEnvironment(simulator)
    override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        (UIApplication.shared.delegate as? GiliGiliApplication)?.presented()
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
        let directory = FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask)[0]
        host = directory.path.withCString { giligili_install(Unmanaged.passUnretained(view).toOpaque(), $0) }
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
                        if ["up","down","left","right","ok","back","toggle","play","pause","menu","search","rightUp","okUp","cancelKeys"].contains(String(key)) {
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
        #endif
        center.addObserver(self, selector: #selector(beginText(_:)), name: UITextField.textDidBeginEditingNotification, object: nil)
        center.addObserver(self, selector: #selector(endText), name: UITextField.textDidEndEditingNotification, object: nil)
        center.addObserver(self, selector: #selector(backState(_:)), name: .appBackState, object: nil)
        center.addObserver(self, selector: #selector(cancelKeys), name: UIApplication.willResignActiveNotification, object: nil)
    }

    @objc private func privacy(_ note: Notification) {
        if let open = note.object as? Bool { accountOpen = open }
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
