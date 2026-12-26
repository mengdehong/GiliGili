#if targetEnvironment(simulator)
import UIKit

#if GILIGILI_TESTS

@MainActor
enum MpvTest {
    static func run(in parent: UIView) async {
        var state: [String: Any] = [:]
        var stats: [String: Any] = [:]
        let surface = GiliGiliVideoSurface { name, value in
            if name == "status" { state = value }
            if name == "statistics" { stats = value }
        }
        surface.frame = parent.bounds
        surface.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        parent.addSubview(surface)
        defer { surface.dispose(); surface.removeFromSuperview() }
        func position() -> Int64 { state["positionMs"] as? Int64 ?? -1 }
        func check(_ label: String, _ ready: () -> Bool) async -> Bool {
            for _ in 0..<240 {
                if ready(), state["engine"] as? String == "mpv" {
                    fputs("[mpv-test] \(label) position=\(position())\n", stderr)
                    return true
                }
                if state["phase"] as? String == "error" { break }
                try? await Task.sleep(nanoseconds: 50_000_000)
            }
            fputs("[mpv-test] failed=\(label) phase=\(state["phase"] ?? "-") engine=\(state["engine"] ?? "-") position=\(position())\n", stderr)
            return false
        }
        for _ in 0..<100 where UIApplication.shared.applicationState != .active {
            try? await Task.sleep(nanoseconds: 50_000_000)
        }
        let origin = "https://fixture.invalid/"
        surface.setProp("source", value: ["id": 1, "playing": true, "muted": true,
            "video": [origin + "video.mp4"], "audio": [origin + "audio.m4a"]] as [String: Any])
        surface.setProp("overlay", value: #"{"id":1,"danmaku":[{"timeMs":150,"text":"弹幕播放验证","mode":"scroll"}],"subtitles":[{"startMs":0,"endMs":4000,"text":"字幕播放验证"}]}"#)
        guard await check("split", { state["firstFrame"] as? Bool == true && position() > 400 && state["overlayAnimating"] as? Bool == true && (state["overlayLayers"] as? Int ?? 0) >= 2 }) else { return }
        surface.command("statistics", value: 1)
        guard stats["audioCodec"] as? String == "aac", stats["videoCodec"] as? String == "h264",
              let first = stats["firstFrameMs"] else {
            fputs("[mpv-test] failed=tracks\n", stderr)
            return
        }
        fputs("[mpv-test] firstFrameMs=\(first) decoder=\(stats["decoder"] ?? "software")\n", stderr)
        try? await Task.sleep(nanoseconds: 1_000_000_000)
        surface.command("pause", value: nil)
        surface.command("seek", value: 2000)
        surface.command("seek", value: 5500)
        guard await check("seek", { state["playing"] as? Bool == false && state["phase"] as? String == "ready" && abs(position() - 5500) < 180 }) else { return }
        surface.command("rate", value: 1.5)
        surface.command("play", value: nil)
        guard await check("rate", { position() > 6300 && state["speed"] as? Double == 1.5 }) else { return }
        surface.setProp("source", value: ["id": 2, "playing": true, "muted": true, "video": [origin + "video.mp4"]] as [String: Any])
        guard await check("replace", { state["id"] as? NSNumber == 2 && position() > 300 && position() < 3000 }) else { return }
        NotificationCenter.default.post(name: UIApplication.didEnterBackgroundNotification, object: nil)
        for _ in 0..<40 where state["released"] as? Bool != true {
            try? await Task.sleep(nanoseconds: 50_000_000)
        }
        guard state["released"] as? Bool == true, state["foreground"] as? Bool == false else {
            fputs("[mpv-test] failed=suspend\n", stderr)
            return
        }
        let saved = position()
        NotificationCenter.default.post(name: UIApplication.didBecomeActiveNotification, object: nil)
        guard await check("restore", { state["firstFrame"] as? Bool == true && state["playing"] as? Bool == false && abs(position() - saved) < 200 }) else { return }
        surface.command("play", value: nil)
        guard await check("resume", { position() > saved + 300 }) else { return }
        surface.command("stop", value: nil)
        guard state["released"] as? Bool == true else { return }
        fputs("[mpv-test] passed\n", stderr)
    }
}
#endif

@MainActor
enum PlaybackBenchmark {
    static func run(in parent: UIView) async {
        for _ in 0..<100 where UIApplication.shared.applicationState != .active {
            try? await Task.sleep(nanoseconds: 50_000_000)
        }
        guard UIApplication.shared.applicationState == .active, parent.window != nil else {
            fputs("playback stopped\n", stderr)
            return
        }
        var rendered = false
        var playing = false
        let surface = GiliGiliVideoSurface { name, value in
            guard name == "status" else { return }
            if !rendered, value["firstFrame"] as? Bool == true, let latency = value["firstFrameMs"] {
                rendered = true
                fputs("[mpv-test] firstFrameMs=\(latency)\n", stderr)
            }
            if !playing, rendered, value["playing"] as? Bool == true, (value["positionMs"] as? Int64 ?? 0) > 0 {
                playing = true
                fputs("playing 1.0\n", stderr)
            }
            if let phase = value["phase"] as? String, phase == "error" || phase == "ended" {
                fputs("playback stopped\n", stderr)
            }
        }
        surface.frame = parent.bounds
        surface.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        parent.addSubview(surface)
        surface.setProp("source", value: ["id": 1, "playing": true, "muted": true,
            "video": ["https://fixture.invalid/video.mp4"]] as [String: Any])
    }
}
#endif
