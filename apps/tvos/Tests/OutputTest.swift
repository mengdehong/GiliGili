// Standalone simulator control. No NSH, Rust, relay, network or production player.
import AVFoundation
import UIKit

@main
final class OutputTest: UIResponder, UIApplicationDelegate {
    func application(_ application: UIApplication,
                     configurationForConnecting session: UISceneSession,
                     options: UIScene.ConnectionOptions) -> UISceneConfiguration {
        let configuration = UISceneConfiguration(name: nil, sessionRole: session.role)
        configuration.delegateClass = OutputScene.self
        return configuration
    }
}

private func decodeSound(_ url: URL) async throws -> Int {
    let asset = AVURLAsset(url: url)
    guard let track = try await asset.loadTracks(withMediaType: .audio).first else { return 0 }
    let reader = try AVAssetReader(asset: asset)
    let output = AVAssetReaderTrackOutput(track: track, outputSettings: [
        AVFormatIDKey: kAudioFormatLinearPCM
    ])
    guard reader.canAdd(output) else { return 0 }
    let provider = reader.outputProvider(for: output)
    try reader.start()
    var count = 0
    while try await provider.next() != nil { count += 1 }
    return reader.status == .completed ? count : 0
}

private func activate() async throws {
    let session = AVAudioSession.sharedInstance()
    try session.setCategory(.ambient)
    try session.setActive(true)
    fputs("[output] active rate=\(session.sampleRate) channels=\(session.outputNumberOfChannels)\n", stderr)
}

final class OutputScene: UIResponder, UIWindowSceneDelegate {
    var window: UIWindow?
    private let layer = AVPlayerLayer()
    private var started = false
    private var ended = false
    private var failure: NSError?

    func scene(_ scene: UIScene, willConnectTo session: UISceneSession,
               options connectionOptions: UIScene.ConnectionOptions) {
        guard let scene = scene as? UIWindowScene else { return }
        let window = UIWindow(windowScene: scene)
        let controller = UIViewController()
        window.rootViewController = controller
        self.window = window
        window.makeKeyAndVisible()
        layer.frame = window.bounds
        controller.view.layer.addSublayer(layer)
    }

    func sceneDidBecomeActive(_ scene: UIScene) {
        guard !started else { return }
        started = true
        Task {
            guard let video = Bundle.main.url(forResource: "video", withExtension: "mp4"),
                  let both = Bundle.main.url(forResource: "both", withExtension: "mp4") else {
                fputs("[output] result=missing\n", stderr)
                return
            }
            do {
                let packets = try await decodeSound(both)
                fputs("[output] decoded_pcm_buffers=\(packets)\n", stderr)
                try await activate()
                let first = await run(video, name: "video")
                let second = await run(both, name: "both")
                let ok = packets > 0 && first && second
                fputs("[output] result=\(ok ? "passed" : "failed")\n", stderr)
            } catch {
                fputs("[output] setup_error=\((error as NSError).code) result=failed\n", stderr)
            }
        }
    }

    @objc private func finish(_ note: Notification) { ended = true }
    @objc private func fail(_ note: Notification) {
        failure = note.userInfo?[AVPlayerItemFailedToPlayToEndTimeErrorKey] as? NSError
            ?? NSError(domain: "OutputTest", code: 0)
    }

    private func run(_ url: URL, name: String) async -> Bool {
        let item = AVPlayerItem(url: url)
        let player = AVPlayer(playerItem: item)
        player.isMuted = true
        layer.player = player
        ended = false
        failure = nil
        let center = NotificationCenter.default
        center.addObserver(self, selector: #selector(finish(_:)), name: .AVPlayerItemDidPlayToEndTime, object: item)
        center.addObserver(self, selector: #selector(fail(_:)), name: .AVPlayerItemFailedToPlayToEndTime, object: item)
        defer {
            center.removeObserver(self, name: nil, object: item)
            player.pause()
            layer.player = nil
        }
        player.play()
        for _ in 0..<100 {
            if ended || failure != nil || item.status == .failed { break }
            try? await Task.sleep(for: .milliseconds(100))
        }
        let seconds = item.currentTime().seconds
        let error = failure ?? item.error as NSError?
        let reason = error?.userInfo[NSUnderlyingErrorKey] as? NSError
        let ready = layer.isReadyForDisplay
        fputs("[output] track=\(name) ready=\(ready) seconds=\(seconds) end=\(ended) code=\(error?.code ?? 0) underlying=\(reason?.code ?? 0)\n", stderr)
        return ended && ready && seconds >= 2 && error == nil
    }
}
