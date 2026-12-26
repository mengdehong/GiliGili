import Foundation

@main
struct MediaTests {
    @MainActor
    static func main() async throws {
        testAudioHandoff()
        let source = try GiliGiliVideoSource([
            "id": 2, "positionMs": 1234, "muted": true, "speed": 1.5,
            "video": ["https://video.bilivideo.com/a", "https://another.bilivideo.com/a"],
            "audio": ["https://audio.bilivideo.com/b", "https://another.bilivideo.com/b"]
        ])
        precondition(source.position == 1234 && source.muted && source.speed == 1.5)
        precondition(source.indexable && source.acceptsDuration(0.1) && !source.acceptsDuration(.nan))
        let params: [String: Any] = ["id": 5, "expectedMs": 294000,
                                     "video": ["https://media.invalid/a"], "audio": ["https://media.invalid/b"]]
        let ordinary = try GiliGiliVideoSource(params)
        precondition(ordinary.buffer == nil && ordinary.adjustedVolume(0.5) == 0.5)
        var tuned = params
        tuned["buffer"] = ["mib": 64, "seconds": 30]
        tuned["volumeGainDb"] = -6
        let balanced = try GiliGiliVideoSource(tuned)
        precondition(!ordinary.sameMedia(balanced) && balanced.buffer?["seconds"] == 30)
        precondition(abs(balanced.adjustedVolume(0.5) - 0.25059) < 0.001)
        tuned["buffer"] = ["mib": 512, "seconds": 0]
        tuned["volumeGainDb"] = 6
        let limited = try GiliGiliVideoSource(tuned)
        precondition(limited.buffer == nil && limited.adjustedVolume(1) == 1 && limited.adjustedVolume(0) == 0)
        precondition(!ordinary.acceptsDuration(80) && ordinary.acceptsDuration(293.9))
        for change: [String: Any] in [["preview": true], ["limitMs": 5000]] {
            let preview = try GiliGiliVideoSource(params.merging(change) { _, next in next })
            precondition(!ordinary.sameMedia(preview) && !preview.indexable && preview.acceptsDuration(5))
        }
        precondition(source.alternative(to: 0, failed: .video, excluding: [0]) == 2)
        precondition(source.alternative(to: 0, failed: .audio, excluding: [0]) == 1)
        precondition(source.alternative(to: 0, failed: nil, excluding: [0]) == 3)
        precondition(source.alternative(to: 2, failed: .audio, excluding: [0, 1, 2]) == 3)
        precondition(source.alternative(to: 3, failed: nil, excluding: [0, 1, 2, 3]) == nil)
        let hls: [String: Any] = ["id": 3, "live": true, "video": ["https://media.invalid/stream.m3u8"]]
        let stream = try GiliGiliVideoSource(hls)
        precondition(stream.hls && stream.live)
        for invalid in [["video": ["https://media.invalid/stream.flv"]] as [String: Any],
                        ["positionMs": 100], ["limitMs": 2000], ["speed": 2], ["audio": ["https://media.invalid/a"]]] {
            precondition((try? GiliGiliVideoSource(hls.merging(invalid) { _, v in v })) == nil)
        }
        let origins = Set(source.video.compactMap(MediaOrigin.init))
        func accepted(_ value: String, redirect: Bool = true) -> Bool {
            guard let url = URL(string: value), let origin = MediaOrigin(url) else { return false }
            return origin.reachable(from: origins, redirect: redirect)
        }
        precondition(accepted("https://video.bilivideo.com/a"))
        precondition(accepted("https://cdn.bilivideo.cn/b"))
        precondition(accepted("https://edge.nexitech.cn/video"))
        precondition(accepted("https://edge.huatongcloud.com/video"))
        precondition(!accepted("https://edge.nexitech.cn/video", redirect: false))
        for value in ["http://video.bilivideo.com/a", "https://user@video.bilivideo.com/",
                      "https://edge.nexitech.cn:8080/", "https://edge.nexitech.cn.evil.invalid/abc",
                      "https://notbilivideo.cn/a", "https://127.0.0.1/a", "file:///video"] {
            precondition(!accepted(value))
        }
        try testPlaylist(origins: origins)
        try testIndexes()
        let relay = GiliGiliMediaRelay(source: source)
        let base = try await relay.start()
        let url = relay.localURL(base: base, track: "video", index: 0)
        // Both requests must be refused entirely inside the loopback relay.
        var range = URLRequest(url: url)
        range.setValue("bytes=0-3,6-7", forHTTPHeaderField: "Range")
        try await expect(range, status: 416)
        try await expect(URLRequest(url: base.appendingPathComponent("video/0.mp4")), status: 404)
        relay.stop()
        relay.stop()
        var startAfterStopFailed = false
        do {
            _ = try await relay.start()
        } catch GiliGiliMediaFailure.network {
            startAfterStopFailed = true
        }
        precondition(startAfterStopFailed)
        print("Media policy, split tracks, indexes, durations, ranges and unregistered routes passed")
    }

    private static func testPlaylist(origins: Set<MediaOrigin>) throws {
        let original = URL(string: "https://video.bilivideo.com/media/stream.m3u8")!
        let base = URL(string: "http://127.0.0.1:12345/")!
        var window = PlaylistWindow(capability: "test")
        let input = "#EXTM3U\r\n#EXT-X-MAP:URI=\"init.mp4\"\r\n#EXTINF:4,\r\nseg.m4s?a=1%2F2\r\n"
        func render(_ text: String) throws -> String {
            let bytes = try window.rewrite(Data(text.utf8), original: original, base: base, origins: origins)
            return String(decoding: bytes, as: UTF8.self)
        }
        let first = try render(input)
        let second = try render(input)
        precondition(first == second && window.count == 2)
        precondition(first.contains("#EXT-X-MAP:URI=\"http://127.0.0.1:12345/test/resource/1.mp4\""))
        precondition(first.contains("#EXTINF:4,\nhttp://127.0.0.1:12345/test/resource/2.m4s"))
        precondition(!first.contains("bilivideo.com") && !first.contains("a=1%2F2"))
        precondition(window.resource("/test/resource/2.m4s")?.url.query == "a=1%2F2")
        for link in ["http://video.bilivideo.com/a", "https://untrusted.invalid/x",
                     "https://edge.nexitech.cn/x", "https://user@video.bilivideo.com/x", "file:///var/a"] {
            precondition((try? render("#EXTM3U\n\(link)\n")) == nil)
            precondition((try? render("#EXTM3U\n#EXT-X-MAP:URI=\"\(link)\"\n")) == nil)
        }
        precondition((try? render("<html>")) == nil)
        for i in 0..<6000 {
            _ = try render("#EXTM3U\n#EXT-X-MAP:URI=\"init.mp4\"\nseg-\(i).ts\n")
        }
        precondition(window.count <= 2048 && window.bytes < 4 * 1024 * 1024)
        precondition(window.resource("/test/resource/2.m4s") == nil)
        precondition(window.resource("/test/resource/1.mp4") != nil)
    }

    private static func testIndexes() throws {
        func number(_ value: UInt64, _ width: Int = 4) -> Data {
            Data((0..<width).reversed().map { UInt8(truncatingIfNeeded: value >> ($0 * 8)) })
        }
        func box(_ name: String, _ data: Data) -> Data {
            number(UInt64(8+data.count)) + Data(name.utf8) + data
        }
        let initData = box("ftyp",Data("iso6".utf8)) + box("moov", Data("mvex".utf8))
        func sample(version: UInt64 = 0, scale: UInt64 = 1000, offset: UInt64 = 8,
                    size: UInt64 = 240, tick: UInt64 = 1505) -> Data {
            let width = version == 0 ? 4 : 8
            var body = number(version, 1) + number(0, 3) + number(1) + number(scale)
            body.append(number(0,width))
            body.append(number(offset,width))
            body.append(number(2))
            body.append(number(size) + number(tick) + number(0x90000000))
            body.append(number(80) + number(250) + number(0x90000000))
            return initData + box("sidx",body)
        }
        let prefix = sample()
        let video = try IndexedTrack(prefix: prefix, length: 500)
        let audio = try IndexedTrack(prefix: sample(version:1), length: 500)
        precondition(video.fragments.count == 2 && video.initialization == initData)
        precondition(video.fragments.first?.offset == Int64(prefix.count) + 8)
        precondition(video.fragments.last?.offset == Int64(prefix.count) + 8 + 240)
        precondition(audio.fragments.first?.offset == Int64(prefix.count) + 16)
        precondition(video.seconds == 1.755 && video.target == 2)
        let index = try IndexedVideo(video:video,videoIndex:2,audio:audio,audioIndex:1)
        let playlist = String(decoding:index.files["video.m3u8"]!,as:UTF8.self)
        precondition(playlist.contains("#EXTINF:1.505000,") && playlist.contains("#EXT-X-BYTERANGE:240@88"))
        precondition(playlist.hasSuffix("#EXT-X-ENDLIST\n") && playlist.contains("../video/2.mp4"))
        precondition(index.files.count == 5 && index.files["audio-init.mp4"] == initData)
        let sound = String(decoding: index.files["audio.m3u8"]!, as: UTF8.self)
        let master = String(decoding: index.files["master.m3u8"]!, as: UTF8.self)
        precondition(!master.contains("://") && master.contains("audio.m3u8") && master.contains("video.m3u8"))
        precondition(sound.contains("#EXT-X-TARGETDURATION:2") && sound.contains("audio-init.mp4"))
        precondition(sound.contains("#EXT-X-BYTERANGE:240@96") && sound.contains("../audio/1.m4a"))
        precondition((try? IndexedVideo(video: video, videoIndex: -1, audio: audio, audioIndex: 0)) == nil)
        precondition((try? IndexedTrack(prefix: prefix, length: .max)) == nil)
        precondition((try? IndexedTrack(prefix: Data(repeating: 0, count: 65537), length: 70000)) == nil)
        precondition((try? video.playlist(name: "audio", media: "bad\nname", target: 2)) == nil)
        precondition((try? video.playlist(name: "unknown", media: "local", target: 2)) == nil)
        precondition(FileBounds("bytes 1-40/41")?.matches("bytes=1-61")==true)
        precondition(FileBounds("bytes 1-40/41")?.matches("bytes=0-40")==false)
        precondition(FileBounds("bytes 1-40/41")?.matches("bytes=1-29")==false)
        precondition(FileBounds("bytes 1-40/41")?.matches("bytes=1-")==true)
        for v in ["bytes -1-2/4","bytes 0-3/3","bytes 3-0/4","bytes 0-4/*"] {
            precondition(FileBounds(v) == nil)
        }
        for bad in [sample(version:2),sample(scale:0),sample(version:1,offset:.max),
                    sample(size:0x80000080),sample(size:999),sample(tick:0),Data()] {
            precondition((try? IndexedTrack(prefix:bad,length:500))==nil)
        }
        for count in 0..<prefix.count {
            precondition((try? IndexedTrack(prefix:Data(prefix.prefix(count)),length:500))==nil)
        }
        let uneven = try IndexedTrack(prefix:sample(tick:3500),length:500)
        precondition((try? IndexedVideo(video:video,videoIndex:0,audio:uneven,audioIndex:0))==nil)
    }

    @MainActor
    private static func testAudioHandoff() {
        let a = NSObject()
        let b = NSObject()
        var changes: [PlaybackAudio.Mode?] = []
        var completions: [PlaybackAudio.Completed] = []
        let session = PlaybackAudio { _, mode, done in
            changes.append(mode)
            completions.append(done)
        }
        var results: [Bool] = []
        func request(_ owner: NSObject, muted: Bool) -> Bool {
            session.activate(owner, mixing: muted) { results.append($0) }
        }
        // A pending activation must not undo a user pause.
        precondition(!request(a, muted: true))
        session.deactivate(a)
        completions.removeFirst()(true)
        precondition(changes == [.ambient, nil] && results.isEmpty)
        // While releasing, transfer ownership and change mute twice.
        precondition(!request(a, muted: false))
        precondition(!request(b, muted: true))
        precondition(!request(b, muted: false))
        session.deactivate(a)
        precondition(completions.count == 1)
        completions.removeFirst()(true)
        precondition(changes == [.ambient, nil, .movie])
        completions.removeFirst()(true)
        precondition(request(b, muted: false) && results == [true] && completions.isEmpty)
        precondition(session.isActive(for: b) && !session.isActive(for: a))
        // Switching category while active keeps the session active for the current owner.
        precondition(!request(b, muted: true))
        precondition(session.isActive(for: b))
        // Superseded errors stay local, current errors are actionable once.
        precondition(!request(b, muted: false))
        completions.removeFirst()(false)
        precondition(changes.last == .movie && results == [true])
        completions.removeFirst()(false)
        precondition(results == [true, false] && completions.isEmpty)
        precondition(!session.isActive(for: b))
        precondition(!request(b, muted: false))
        completions.removeFirst()(true)
        precondition(results == [true, false, true])

        var sameModeChanges: [PlaybackAudio.Mode?] = []
        var sameModeCompletions: [PlaybackAudio.Completed] = []
        let handoff = PlaybackAudio { _, mode, done in
            sameModeChanges.append(mode)
            sameModeCompletions.append(done)
        }
        var ownerAResults: [Bool] = []
        var ownerBResults: [Bool] = []
        precondition(!handoff.activate(a, mixing: false) { ownerAResults.append($0) })
        precondition(!handoff.activate(b, mixing: false) { ownerBResults.append($0) })
        precondition(sameModeCompletions.count == 1)
        sameModeCompletions.removeFirst()(false)
        precondition(ownerAResults.isEmpty && ownerBResults.isEmpty)
        precondition(sameModeChanges == [.movie, .movie] && sameModeCompletions.count == 1)
        sameModeCompletions.removeFirst()(true)
        precondition(ownerBResults == [true] && handoff.isActive(for: b) && !handoff.isActive(for: a))
        precondition(handoff.activate(a, mixing: false) { ownerAResults.append($0) })
        precondition(handoff.isActive(for: a) && !handoff.isActive(for: b))
        handoff.deactivate(a)
        sameModeCompletions.removeFirst()(true)
        precondition(sameModeChanges == [.movie, .movie, nil])

        var releasedChanges: [PlaybackAudio.Mode?] = []
        var releasedCompletions: [PlaybackAudio.Completed] = []
        let transient = PlaybackAudio { _, mode, done in
            releasedChanges.append(mode)
            releasedCompletions.append(done)
        }
        var transientResults: [Bool] = []
        do {
            let temp = NSObject()
            precondition(!transient.activate(temp, mixing: false) { transientResults.append($0) })
        }
        releasedCompletions.removeFirst()(true)
        precondition(transientResults.isEmpty && releasedChanges == [.movie, nil])
        releasedCompletions.removeFirst()(true)
        precondition(releasedCompletions.isEmpty)

        // CoreAudio HAL POSIX 35 and AudioQueue startup errors classify as audio_output.
        let posix35 = NSError(domain: NSPOSIXErrorDomain, code: 35, userInfo: nil)
        let wrappedPosix35 = NSError(domain: "AVFoundationErrorDomain", code: -11800,
                                     userInfo: [NSUnderlyingErrorKey: posix35])
        let wrappedOsStatus35 = NSError(domain: "AVFoundationErrorDomain", code: -11800,
                                        userInfo: [NSUnderlyingErrorKey: NSError(domain: NSOSStatusErrorDomain, code: 35, userInfo: nil)])
        let audioQueueErr = NSError(domain: "AVFoundationErrorDomain", code: -11800,
                                    userInfo: [NSUnderlyingErrorKey: NSError(domain: NSOSStatusErrorDomain, code: -66681, userInfo: nil)])
        let urlErr = NSError(domain: NSURLErrorDomain, code: -1200,
                             userInfo: [NSUnderlyingErrorKey: posix35])
        let otherErr = NSError(domain: "AVFoundationErrorDomain", code: -11800, userInfo: nil)
        precondition(PlaybackAudio.isAudioOutputError(posix35))
        precondition(PlaybackAudio.isAudioOutputError(wrappedPosix35))
        precondition(PlaybackAudio.isAudioOutputError(wrappedOsStatus35))
        precondition(PlaybackAudio.isAudioOutputError(audioQueueErr))
        precondition(!PlaybackAudio.isAudioOutputError(urlErr))
        precondition(!PlaybackAudio.isAudioOutputError(otherErr))
        precondition(!PlaybackAudio.isAudioOutputError(nil))
    }

    private static func expect(_ request: URLRequest, status: Int) async throws {
        let session = URLSession(configuration: .ephemeral)
        defer { session.invalidateAndCancel() }
        let (data, response) = try await session.data(for: request)
        precondition((response as? HTTPURLResponse)?.statusCode == status && data.isEmpty)
    }
}
