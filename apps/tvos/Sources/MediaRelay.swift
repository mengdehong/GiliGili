import Foundation
@preconcurrency import Network

enum GiliGiliMediaFailure: Error { case invalid, network, format, limit }

struct GiliGiliLocalSegment: Equatable, Sendable {
    let url: URL
    let durationMs: Int64
}

enum GiliGiliHdrPreference: Equatable, Sendable {
    case unspecified
    case string(String)
    case flag(Bool)

    var jsonValue: Any? {
        switch self {
        case .unspecified: return nil
        case .string(let s): return s
        case .flag(let b): return b
        }
    }

    var isDisabled: Bool {
        switch self {
        case .string(let s): return s.lowercased() == "off"
        case .flag(let b): return !b
        case .unspecified: return false
        }
    }

    var isExplicitlyEnabled: Bool {
        switch self {
        case .string(let s): return s.lowercased() != "off"
        case .flag(let b): return b
        case .unspecified: return false
        }
    }
}

struct GiliGiliVideoSource: Equatable, Sendable {
    private static let rootLock = NSLock()
    private static var configuredRoot: URL?

    static func configureLocalRoot(_ url: URL) {
        rootLock.lock()
        configuredRoot = url.standardizedFileURL
        rootLock.unlock()
    }

    static func defaultLocalRoot() -> URL {
        rootLock.lock()
        let configured = configuredRoot
        rootLock.unlock()
        if let configured { return configured }
        #if os(iOS)
        return FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
            .appendingPathComponent("giligili", isDirectory: true)
            .standardizedFileURL
        #elseif os(tvOS)
        return FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask)[0]
            .appendingPathComponent("giligili/library/giligili", isDirectory: true)
            .standardizedFileURL
        #else
        return FileManager.default.temporaryDirectory
            .appendingPathComponent("giligili", isDirectory: true)
            .standardizedFileURL
        #endif
    }

    static func localFile(_ raw: String, root: URL) throws -> URL {
        guard !raw.isEmpty, raw.utf8.count <= 16384, !control(raw) else {
            throw GiliGiliMediaFailure.invalid
        }
        let path: String
        if let url = URL(string: raw), let scheme = url.scheme {
            guard scheme.lowercased() == "file",
                  (url.host ?? "").isEmpty,
                  url.query == nil,
                  url.fragment == nil else {
                throw GiliGiliMediaFailure.invalid
            }
            path = url.path
        } else {
            guard !raw.contains("?"), !raw.contains("#") else {
                throw GiliGiliMediaFailure.invalid
            }
            path = raw
        }
        guard path.hasPrefix("/") else { throw GiliGiliMediaFailure.invalid }
        let normalized = URL(fileURLWithPath: path).standardizedFileURL
        let rootNormalized = root.standardizedFileURL
        let prefix = rootNormalized.path.hasSuffix("/") ? rootNormalized.path : rootNormalized.path + "/"
        guard normalized.path.hasPrefix(prefix), normalized.path.count > prefix.count else {
            throw GiliGiliMediaFailure.invalid
        }
        return normalized
    }

    static func verifiedLocalFile(_ url: URL, root: URL) throws -> URL {
        let checked = try localFile(url.absoluteString, root: root)
        let resolvedRoot = root.resolvingSymlinksInPath().standardizedFileURL
        let resolvedFile = checked.resolvingSymlinksInPath().standardizedFileURL
        let prefix = resolvedRoot.path.hasSuffix("/") ? resolvedRoot.path : resolvedRoot.path + "/"
        guard resolvedFile.path.hasPrefix(prefix), resolvedFile.path.count > prefix.count else {
            throw GiliGiliMediaFailure.invalid
        }
        var isDirectory: ObjCBool = false
        guard FileManager.default.fileExists(atPath: resolvedFile.path, isDirectory: &isDirectory),
              !isDirectory.boolValue,
              FileManager.default.isReadableFile(atPath: resolvedFile.path) else {
            throw GiliGiliMediaFailure.invalid
        }
        return resolvedFile
    }

    let id: Int64
    let video: [URL]
    let audio: [URL]
    let segments: [GiliGiliLocalSegment]
    let local: Bool
    let audioOnly: Bool
    let localRoot: URL
    let referer: String
    let userAgent: String
    let title: String
    let artist: String?
    let position: Int64
    let playing: Bool
    let speed: Float
    let muted: Bool
    let pauseOnDisconnect: Bool
    let systemMedia: Bool
    let hasPrevious: Bool
    let hasNext: Bool
    let seekTrackKeys: Bool
    let stepMs: Int64
    let buffer: [String: Int]?
    let volumeGainDb: Double
    let limit: Int64
    let expectedDuration: Double
    let preview: Bool
    let hls: Bool
    let live: Bool
    let hardware: String?
    let superResolution: String?
    let hdr: GiliGiliHdrPreference
    let hdrContent: Bool
    let sourceHeight: Int?
    let sourceFps: Double?
    let videoRange: String?
    let codecs: String?

    var segmentDurationMs: Int64 {
        segments.reduce(0) { $0 + $1.durationMs }
    }

    init(_ value: Any, localRoot: URL? = nil) throws {
        guard let map = value as? [String: Any], let id = Self.number(map["id"]), id >= 0, id.rounded() == id,
              id < Double(Int64.max / 2) else { throw GiliGiliMediaFailure.invalid }
        self.id = Int64(id)
        let resolvedRoot = (localRoot ?? Self.defaultLocalRoot()).standardizedFileURL
        self.localRoot = resolvedRoot
        func urls(_ value: Any?) throws -> [URL] {
            guard let value, !(value is NSNull) else { return [] }
            guard let strings = value as? [String], strings.count <= 4 else { throw GiliGiliMediaFailure.invalid }
            var result: [URL] = []
            for string in strings {
                guard !string.isEmpty, string.utf8.count <= 16384, !Self.control(string) else {
                    throw GiliGiliMediaFailure.invalid
                }
                let parsed: URL
                if let url = URL(string: string), let scheme = url.scheme {
                    let lower = scheme.lowercased()
                    if lower == "file" {
                        parsed = try Self.localFile(string, root: resolvedRoot)
                    } else if lower == "https" {
                        guard url.host != nil, url.user == nil, url.password == nil else {
                            throw GiliGiliMediaFailure.invalid
                        }
                        parsed = url
                    } else {
                        throw GiliGiliMediaFailure.invalid
                    }
                } else {
                    parsed = try Self.localFile(string, root: resolvedRoot)
                }
                if !result.contains(parsed) { result.append(parsed) }
            }
            return result
        }
        func parseSegments(_ value: Any?) throws -> [GiliGiliLocalSegment] {
            guard let value, !(value is NSNull) else { return [] }
            guard let items = value as? [[String: Any]], items.count <= 256 else {
                throw GiliGiliMediaFailure.invalid
            }
            var result: [GiliGiliLocalSegment] = []
            var total: Int64 = 0
            for item in items {
                guard item.keys.allSatisfy({ $0 == "uri" || $0 == "durationMs" }),
                      let uri = item["uri"] as? String,
                      let rawDuration = Self.number(item["durationMs"]),
                      rawDuration > 0, rawDuration.rounded() == rawDuration,
                      rawDuration <= Double(Int64.max / 1000) else {
                    throw GiliGiliMediaFailure.invalid
                }
                let ms = Int64(rawDuration)
                let (nextTotal, overflow) = total.addingReportingOverflow(ms)
                guard !overflow, nextTotal <= Int64.max / 1000 else {
                    throw GiliGiliMediaFailure.invalid
                }
                total = nextTotal
                result.append(GiliGiliLocalSegment(url: try Self.localFile(uri, root: resolvedRoot), durationMs: ms))
            }
            return result
        }
        video = try urls(map["video"])
        audio = try urls(map["audio"])
        segments = try parseSegments(map["segments"])
        let standaloneAudio = video.isEmpty && segments.isEmpty
        if standaloneAudio && audio.isEmpty { throw GiliGiliMediaFailure.invalid }
        if !segments.isEmpty && (!video.isEmpty || !audio.isEmpty) { throw GiliGiliMediaFailure.invalid }
        local = !segments.isEmpty || (standaloneAudio ? audio[0].isFileURL : video[0].isFileURL)
        if standaloneAudio && local && audio.count != 1 { throw GiliGiliMediaFailure.invalid }
        for url in video where url.isFileURL != local { throw GiliGiliMediaFailure.invalid }
        for url in audio where url.isFileURL != local { throw GiliGiliMediaFailure.invalid }
        referer = map["referer"] as? String ?? ""
        userAgent = map["userAgent"] as? String ?? "GiliGili"
        guard referer.utf8.count <= 4096, userAgent.utf8.count <= 512,
              !Self.control(referer), !Self.control(userAgent) else { throw GiliGiliMediaFailure.invalid }
        let start = Self.number(map["positionMs"]) ?? 0
        let end = Self.number(map["limitMs"]) ?? 0
        guard start >= 0, end >= 0, start < Double(Int64.max / 2), end < Double(Int64.max / 2),
              start.rounded() == start, end.rounded() == end else { throw GiliGiliMediaFailure.invalid }
        position = Int64(start)
        limit = Int64(end)
        expectedDuration = max(0, (Self.number(map["expectedMs"]) ?? 0) / 1000)
        preview = map["preview"] as? Bool ?? false
        playing = map["playing"] as? Bool ?? true
        muted = map["muted"] as? Bool ?? false
        pauseOnDisconnect = map["pauseOnDisconnect"] as? Bool ?? true
        systemMedia = map["systemMedia"] as? Bool ?? true
        title = SystemPlaybackPolicy.sanitizeTitle(map["title"] as? String, systemMedia: systemMedia)
        artist = systemMedia ? (map["artist"] as? String).map { String($0.prefix(256)) } : nil
        hasPrevious = map["hasPrevious"] as? Bool ?? false
        hasNext = map["hasNext"] as? Bool ?? false
        seekTrackKeys = map["seekTrackKeys"] as? Bool ?? false
        let step = Self.number(map["skipSeconds"]) ?? 10
        stepMs = (1...60).contains(step) && step.rounded() == step ? Int64(step) * 1000 : 10_000
        let rate = Self.number(map["speed"]) ?? 1
        guard (0.25...4).contains(rate) else { throw GiliGiliMediaFailure.invalid }
        speed = Float(rate)
        let mime = (map["videoMimeType"] as? String ?? map["mimeType"] as? String ?? "").lowercased()
        let audioMime = (map["audioMimeType"] as? String ?? "").lowercased()
        hls = !standaloneAudio && !local && (mime.contains("mpegurl") || video.first?.pathExtension.lowercased() == "m3u8")
        live = map["live"] as? Bool ?? false
        audioOnly = standaloneAudio || (live && map["audioOnly"] as? Bool == true)
        if local {
            guard referer.isEmpty, map["userAgent"] == nil, map["headers"] == nil,
                  !mime.contains("mpegurl"), !audioMime.contains("mpegurl"), !live else {
                throw GiliGiliMediaFailure.invalid
            }
        }
        if standaloneAudio && !local {
            guard map["audioOnly"] as? Bool == true, !live, limit == 0, !preview,
                  audio.allSatisfy({ $0.scheme?.lowercased() == "https" }) else {
                throw GiliGiliMediaFailure.invalid
            }
        }
        volumeGainDb = live ? 0 : min(12, max(-96, Self.number(map["volumeGainDb"]) ?? 0))
        if let options = map["buffer"] as? [String: Any],
           let mib = Self.number(options["mib"]), (8...128).contains(mib), mib.rounded() == mib,
           let seconds = Self.number(options["seconds"]), (3...90).contains(seconds), seconds.rounded() == seconds {
            buffer = ["mib": Int(mib), "seconds": Int(seconds)]
        } else {
            buffer = nil
        }
        func optionString(_ keys: [String]) -> String? {
            for key in keys {
                if let raw = map[key] as? String, !raw.isEmpty, raw.utf8.count <= 64, !Self.control(raw) {
                    return raw
                }
            }
            return nil
        }
        hardware = optionString(["hardware", "hardwareDecode"])
        superResolution = optionString(["superResolution"])
        if let raw = map["hdr"] as? Bool {
            hdr = .flag(raw)
        } else if let raw = map["hdr"] as? String, !raw.isEmpty, raw.utf8.count <= 32, !Self.control(raw) {
            hdr = .string(raw)
        } else {
            hdr = .unspecified
        }
        hdrContent = map["hdrContent"] as? Bool ?? false
        if let height = Self.number(map["sourceHeight"]), height >= 1, height <= 16384, height.rounded() == height {
            sourceHeight = Int(height)
        } else {
            sourceHeight = nil
        }
        if let fps = Self.number(map["sourceFps"]), fps > 0, fps <= 240 {
            sourceFps = fps
        } else {
            sourceFps = nil
        }
        videoRange = optionString(["videoRange", "hdrRange", "dynamicRange"])
        codecs = optionString(["codecs", "videoCodecs"])
        guard !hls || audio.isEmpty else { throw GiliGiliMediaFailure.format }
        guard !live || (hls && !local && !standaloneAudio && limit == 0 && position == 0 && rate == 1) else {
            throw GiliGiliMediaFailure.format
        }
    }

    func sameMedia(_ other: Self) -> Bool {
        id == other.id && video == other.video && audio == other.audio && segments == other.segments
            && local == other.local && audioOnly == other.audioOnly
            && referer == other.referer && userAgent == other.userAgent && limit == other.limit
            && hls == other.hls && live == other.live && preview == other.preview
            && expectedDuration == other.expectedDuration && buffer == other.buffer
            && volumeGainDb == other.volumeGainDb && hardware == other.hardware
            && superResolution == other.superResolution && hdr == other.hdr
            && hdrContent == other.hdrContent && sourceHeight == other.sourceHeight
            && sourceFps == other.sourceFps
    }

    func adjustedVolume(_ volume: Float) -> Float {
        Float(min(1, Double(volume) * pow(10, volumeGainDb / 20)))
    }

    func acceptsDuration(_ seconds: Double) -> Bool {
        guard seconds.isFinite && seconds > 0 else { return false }
        return preview || limit > 0 || expectedDuration == 0 || seconds + max(2, expectedDuration * 0.02) >= expectedDuration
    }

    var indexable: Bool { !local && !live && !hls && !audioOnly && !audio.isEmpty && limit == 0 && !preview }

    static func number(_ value: Any?) -> Double? {
        guard let number = value as? NSNumber, CFGetTypeID(number) != CFBooleanGetTypeID(), number.doubleValue.isFinite else { return nil }
        return number.doubleValue
    }
    static func control(_ text: String) -> Bool { text.unicodeScalars.contains { $0.value < 32 || $0.value == 127 } }
}

/// Only the API-provided origins and HTTPS handoffs inside the media CDN.
/// Never forward a cookie, Authorization header or a client-supplied destination.
struct MediaOrigin: Hashable {
    private let host: String
    private let port: Int

    init?(_ url: URL) {
        guard url.scheme?.lowercased() == "https", url.user == nil, url.password == nil,
              let name = url.host?.lowercased(), !name.isEmpty else { return nil }
        host = name
        port = url.port ?? 443
    }

    private var cdn: Bool {
        host.hasSuffix(".bilivideo.com") || host.hasSuffix(".bilivideo.cn")
    }

    func reachable(from origins: Set<Self>, redirect: Bool = false) -> Bool {
        if origins.contains(self) { return true }
        guard port == 443, origins.contains(where: \.cdn) else { return false }
        if cdn { return true }
        // Two partner CDNs observed in range redirects. These are never
        // accepted as playlist destinations or as new initial sources.
        return redirect && (host.hasSuffix(".nexitech.cn") || host.hasSuffix(".huatongcloud.com"))
    }
}

final class GiliGiliMediaRelay: NSObject, URLSessionDataDelegate, @unchecked Sendable {
    private struct Resource {
        let url: URL
        let manifest: Bool
    }

    private enum RelayState {
        case idle
        case starting(listener: NWListener, session: URLSession, continuation: CheckedContinuation<URL, Error>)
        case running(listener: NWListener, session: URLSession, base: URL)
        case stopped
    }

    private final class IndexProbe {
        let track: String
        let range: String
        var task: URLSessionDataTask?
        var redirects = 0
        var remoteLength: Int64?
        var remaining: Int64?
        var buffer = Data()
        private var continuation: CheckedContinuation<IndexedTrack, Error>?
        private(set) var closed = false

        init(track: String, range: String, continuation: CheckedContinuation<IndexedTrack, Error>) {
            self.track = track
            self.range = range
            self.continuation = continuation
        }

        func finish(with result: Result<IndexedTrack, Error>) {
            guard !closed else { return }
            closed = true
            let done = continuation
            continuation = nil
            done?.resume(with: result)
        }
    }

    private enum ConnectionState {
        case readingHeaders(Data)
        case servingMemory(queue: [Data], sending: Bool)
        case awaitingResponse(task: URLSessionDataTask, manifest: Bool)
        case bufferingManifest(task: URLSessionDataTask, data: Data)
        case streaming(task: URLSessionDataTask, queue: [Data], queuedBytes: Int, sending: Bool, suspended: Bool, remaining: Int64?)
        case draining(queue: [Data], sending: Bool)
        case closed
    }

    private final class ClientConnection {
        let connection: NWConnection
        var state: ConnectionState = .readingHeaders(Data())
        var track = "video"
        var method = "GET"
        var range: String?
        var redirects = 0
        var responseURL: URL?

        init(_ connection: NWConnection) {
            self.connection = connection
        }
    }

    private enum UpstreamOwner {
        case probe(IndexProbe)
        case client(ClientConnection)
    }

    private let source: GiliGiliVideoSource
    private let work = DispatchQueue(label: "giligili.media.relay")
    private let capability = UUID().uuidString
    private var relayState: RelayState = .idle
    private var resources: [String: Resource] = [:]
    private var documents: [String: Data] = [:]
    private lazy var window = PlaylistWindow(capability: capability)
    #if GILIGILI_TESTS
    private var observedPlaylist = false
    #endif
    private var clients: [ObjectIdentifier: ClientConnection] = [:]
    private var tasks: [Int: UpstreamOwner] = [:]
    private let origins: Set<MediaOrigin>

    init(source: GiliGiliVideoSource) {
        self.source = source
        origins = Set((source.video + source.audio).compactMap(MediaOrigin.init))
        super.init()
        for (index, url) in source.video.enumerated() {
            let path = "/\(capability)/video/\(index).\(source.hls ? "m3u8" : "mp4")"
            resources[path] = Resource(url: url, manifest: source.hls)
        }
        for (index, url) in source.audio.enumerated() {
            let path = "/\(capability)/audio/\(index).m4a"
            resources[path] = Resource(url: url, manifest: false)
        }
    }

    #if targetEnvironment(simulator)
    static let benchmarkVideo: URL? = {
        let env = ProcessInfo.processInfo.environment
        guard env["GILIGILI_PERF_WORKER"] == "1", let scene = env["GILIGILI_PERF_SCENE"],
              ["1080p", "4k", "opening"].contains(scene),
              let raw = env["GILIGILI_PERF_VIDEO"], let url = URL(string: raw),
              let port = url.port, (1024...65535).contains(port),
              raw == "http://127.0.0.1:\(port)/video.mp4" else { return nil }
        return url
    }()
    #endif

    func localURL(base: URL, track: String, index: Int) -> URL {
        #if targetEnvironment(simulator)
        if let url = Self.benchmarkVideo, track == "video", source.video.first?.host == "fixture.invalid" {
            return url
        }
        #endif
        let ext = track == "audio" ? "m4a" : source.hls ? "m3u8" : "mp4"
        return base.appendingPathComponent("\(capability)/\(track)/\(index).\(ext)")
    }

    func start() async throws -> URL {
        try await withCheckedThrowingContinuation { continuation in
            self.work.async {
                switch self.relayState {
                case .idle:
                    break
                case .running(_, _, let base):
                    continuation.resume(returning: base)
                    return
                case .starting, .stopped:
                    continuation.resume(throwing: GiliGiliMediaFailure.network)
                    return
                }
                let configuration = URLSessionConfiguration.ephemeral
                configuration.httpCookieStorage = nil
                configuration.urlCredentialStorage = nil
                configuration.urlCache = nil
                configuration.requestCachePolicy = .reloadIgnoringLocalCacheData
                configuration.httpMaximumConnectionsPerHost = 4
                configuration.timeoutIntervalForRequest = 10
                configuration.timeoutIntervalForResource = 86400
                let delegates = OperationQueue()
                delegates.maxConcurrentOperationCount = 1
                delegates.underlyingQueue = self.work
                let session = URLSession(configuration: configuration, delegate: self, delegateQueue: delegates)
                do {
                    let parameters = NWParameters.tcp
                    parameters.requiredLocalEndpoint = .hostPort(host: "127.0.0.1", port: .any)
                    let listener = try NWListener(using: parameters)
                    self.relayState = .starting(listener: listener, session: session, continuation: continuation)
                    let owner = self
                    listener.newConnectionHandler = { [weak owner] connection in owner?.accept(connection) }
                    listener.stateUpdateHandler = { [weak owner, weak listener] state in
                        guard let self = owner, let listener else { return }
                        if case .ready = state {
                            guard case .starting(let activeListener, let activeSession, let ready) = self.relayState,
                                  activeListener === listener else { return }
                            guard let port = listener.port,
                                  let url = URL(string: "http://127.0.0.1:\(port.rawValue)/") else {
                                self.stopOnQueue()
                                return
                            }
                            self.relayState = .running(listener: activeListener, session: activeSession, base: url)
                            ready.resume(returning: url)
                        } else if case .failed = state {
                            self.stopOnQueue()
                        }
                    }
                    listener.start(queue: self.work)
                    self.work.asyncAfter(deadline: .now() + 5) { [weak owner] in
                        guard let self = owner, case .starting = self.relayState else { return }
                        self.stopOnQueue()
                    }
                } catch {
                    self.relayState = .stopped
                    session.invalidateAndCancel()
                    continuation.resume(throwing: GiliGiliMediaFailure.network)
                }
            }
        }
    }

    func stop() { work.async { self.stopOnQueue() } }

    /// Resolve the two indexes independently. Keep the chosen track when only
    /// its partner needs a different CDN. The relay's serial queue owns both
    /// the in-memory playlists and all URLSession callbacks.
    func indexedVOD(base: URL, candidate: Int) async throws -> (URL, Int, Double) {
        guard source.indexable else { throw GiliGiliMediaFailure.format }
        async let picture = index(source.video, track: "video", first: candidate / source.audio.count)
        async let sound = index(source.audio, track: "audio", first: candidate % source.audio.count)
        let (v, a) = try await (picture, sound)
        try Task.checkCancellation()
        let vod = try IndexedVideo(
            video: v.0, videoIndex: v.1, audio: a.0, audioIndex: a.1,
            videoRange: source.videoRange, codecs: source.codecs
        )
        guard source.acceptsDuration(vod.duration) else { throw GiliGiliMediaFailure.format }
        let path = "\(capability)/vod/"
        let selected = v.1 * source.audio.count + a.1
        return try await withCheckedThrowingContinuation { continuation in
            work.async {
                guard case .running = self.relayState else {
                    continuation.resume(throwing: CancellationError())
                    return
                }
                for (name, data) in vod.files { self.documents["/\(path)\(name)"] = data }
                continuation.resume(returning: (base.appendingPathComponent(path + "master.m3u8"), selected, vod.duration))
            }
        }
    }

    private func index(_ urls: [URL], track: String, first: Int) async throws -> (IndexedTrack, Int) {
        for offset in urls.indices {
            try Task.checkCancellation()
            let i = (first + offset) % urls.count
            do {
                let index: IndexedTrack = try await withCheckedThrowingContinuation { continuation in
                    work.async {
                        guard case .running(_, let session, _) = self.relayState else {
                            continuation.resume(throwing: CancellationError())
                            return
                        }
                        let range = "bytes=0-\(IndexedTrack.probeSize - 1)"
                        guard var request = self.upstreamRequest(url: urls[i], method: "GET", range: range, manifest: false) else {
                            continuation.resume(throwing: GiliGiliMediaFailure.invalid)
                            return
                        }
                        request.timeoutInterval = 3
                        let probe = IndexProbe(track: track, range: range, continuation: continuation)
                        let task = session.dataTask(with: request)
                        probe.task = task
                        self.tasks[task.taskIdentifier] = .probe(probe)
                        task.resume()
                    }
                }
                #if GILIGILI_TESTS
                fputs("[giligili] index track=\(track) candidate=\(i) segments=\(index.fragments.count) duration=\(Int(index.seconds * 1000)) init=\(index.initialization.count)\n", stderr)
                #endif
                return (index, i)
            } catch GiliGiliMediaFailure.network { continue }
        }
        throw GiliGiliMediaFailure.network
    }

    private func stopOnQueue() {
        let listenerToCancel: NWListener?
        let sessionToInvalidate: URLSession?
        let pendingStart: CheckedContinuation<URL, Error>?
        switch relayState {
        case .stopped:
            return
        case .idle:
            relayState = .stopped
            listenerToCancel = nil
            sessionToInvalidate = nil
            pendingStart = nil
        case .starting(let listener, let session, let continuation):
            relayState = .stopped
            listenerToCancel = listener
            sessionToInvalidate = session
            pendingStart = continuation
        case .running(let listener, let session, _):
            relayState = .stopped
            listenerToCancel = listener
            sessionToInvalidate = session
            pendingStart = nil
        }
        pendingStart?.resume(throwing: GiliGiliMediaFailure.network)
        listenerToCancel?.cancel()
        for client in Array(clients.values) { closeClient(client) }
        for owner in Array(tasks.values) {
            switch owner {
            case .probe(let probe):
                closeProbe(probe, error: CancellationError())
            case .client(let client):
                closeClient(client)
            }
        }
        tasks.removeAll()
        sessionToInvalidate?.invalidateAndCancel()
        resources.removeAll()
        documents.removeAll()
        window = PlaylistWindow(capability: capability)
    }

    private func accept(_ connection: NWConnection) {
        guard case .running = relayState, clients.count < 6 else { connection.cancel(); return }
        let client = ClientConnection(connection)
        clients[ObjectIdentifier(connection)] = client
        connection.stateUpdateHandler = { [weak self, weak client] state in
            guard let self, let client else { return }
            if case .failed = state {
                self.closeClient(client)
            } else if case .cancelled = state {
                self.closeClient(client)
            }
        }
        connection.start(queue: work)
        receive(client)
        work.asyncAfter(deadline: .now() + 10) { [weak self, weak client] in
            guard let self, let client, case .readingHeaders = client.state else { return }
            self.closeClient(client)
        }
    }

    private func receive(_ client: ClientConnection) {
        client.connection.receive(minimumIncompleteLength: 1, maximumLength: 4096) { [weak self, weak client] data, _, complete, error in
            guard let self, let client, case .readingHeaders(var buffer) = client.state else { return }
            if let data { buffer.append(data) }
            guard buffer.count <= 16384, error == nil else { self.closeClient(client); return }
            if let end = buffer.range(of: Data("\r\n\r\n".utf8)) {
                guard end.upperBound == buffer.endIndex,
                      let header = String(data: buffer, encoding: .utf8) else { self.reject(client, 400); return }
                client.state = .readingHeaders(Data())
                self.handleRequest(client, header: header)
            } else if complete {
                self.closeClient(client)
            } else {
                client.state = .readingHeaders(buffer)
                self.receive(client)
            }
        }
    }

    private func handleRequest(_ client: ClientConnection, header: String) {
        let lines = header.components(separatedBy: "\r\n")
        let first = (lines.first ?? "").split(separator: " ")
        guard first.count == 3, first[2].hasPrefix("HTTP/1."),
              first[0] == "GET" || first[0] == "HEAD" else { reject(client, 404); return }
        let path = String(first[1])
        client.method = String(first[0])
        for line in lines.dropFirst() where !line.isEmpty {
            guard let colon = line.firstIndex(of: ":") else { reject(client, 400); return }
            let key = line[..<colon].lowercased()
            let value = line[line.index(after: colon)...].trimmingCharacters(in: .whitespaces)
            if key == "range" {
                guard client.range == nil, value.utf8.count <= 64,
                      value.range(of: "^bytes=[0-9]+-[0-9]*$", options: .regularExpression) != nil else { reject(client, 416); return }
                client.range = value
            }
        }
        #if GILIGILI_TESTS && targetEnvironment(simulator)
        if ProcessInfo.processInfo.environment["GILIGILI_MPV_TEST"] == "1", let url = resources[path]?.url,
           url.host == "fixture.invalid", let local = Bundle.main.url(forResource: url.lastPathComponent, withExtension: nil),
           let data = try? Data(contentsOf: local, options: .mappedIfSafe) {
            serve(client, bytes: data, type: url.pathExtension == "m4a" ? "audio/mp4" : "video/mp4")
            return
        }
        #endif
        if let data = documents[path] {
            let type = path.hasSuffix(".m3u8") ? "application/vnd.apple.mpegurl" : (path.hasSuffix("audio-init.mp4") ? "audio/mp4" : "video/mp4")
            serve(client, bytes: data, type: type)
            return
        }
        let resource: Resource
        if let original = resources[path] {
            resource = original
        } else if let item = window.resource(path) {
            resource = Resource(url: item.url, manifest: item.manifest)
        } else {
            reject(client, 404)
            return
        }
        client.track = source.audio.contains(resource.url) ? "audio" : "video"
        guard case .running(_, let session, _) = relayState,
              let request = upstreamRequest(url: resource.url, method: client.method, range: client.range, manifest: resource.manifest) else {
            reject(client, 502)
            return
        }
        let task = session.dataTask(with: request)
        client.state = .awaitingResponse(task: task, manifest: resource.manifest)
        tasks[task.taskIdentifier] = .client(client)
        task.resume()
    }

    private func serve(_ client: ClientConnection, bytes: Data, type: String) {
        var first = 0, last = bytes.count - 1
        var header = "HTTP/1.1 200 OK\r\n"
        if let range = client.range {
            let span = range.dropFirst(6).split(separator: "-", omittingEmptySubsequences: false)
            guard !bytes.isEmpty, span.count == 2, let start = Int(span[0]), start >= 0, start <= last else { reject(client, 416); return }
            first = start
            if !span[1].isEmpty {
                guard let end = Int(span[1]), end >= first else { reject(client, 416); return }
                last = min(end, last)
            }
            header = "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes \(first)-\(last)/\(bytes.count)\r\n"
        }
        let length = bytes.isEmpty ? 0 : (last - first + 1)
        header += "Connection: close\r\nCache-Control: no-store\r\nAccept-Ranges: bytes\r\nContent-Type: \(type)\r\nContent-Length: \(length)\r\n\r\n"
        var chunks = [Data(header.utf8)]
        if client.method != "HEAD" && !bytes.isEmpty {
            chunks.append(Data(bytes[first...last]))
        }
        client.state = .servingMemory(queue: chunks, sending: false)
        pump(client)
    }

    private func upstreamRequest(url: URL, method: String, range: String?, manifest: Bool, redirect: Bool = false) -> URLRequest? {
        guard allowed(url, redirect: redirect) else { return nil }
        var request = URLRequest(url: url)
        request.httpMethod = manifest && method == "HEAD" ? "GET" : method
        request.setValue(source.userAgent, forHTTPHeaderField: "User-Agent")
        if !source.referer.isEmpty { request.setValue(source.referer, forHTTPHeaderField: "Referer") }
        if let range, !manifest { request.setValue(range, forHTTPHeaderField: "Range") }
        request.setValue("identity", forHTTPHeaderField: "Accept-Encoding")
        return request
    }

    private func allowed(_ url: URL, redirect: Bool = false) -> Bool {
        guard let origin = MediaOrigin(url) else { return false }
        return origin.reachable(from: origins, redirect: redirect)
    }

    func urlSession(_ session: URLSession, task: URLSessionTask, willPerformHTTPRedirection response: HTTPURLResponse,
                    newRequest request: URLRequest, completionHandler: @escaping (URLRequest?) -> Void) {
        guard let owner = tasks[task.taskIdentifier] else { completionHandler(nil); return }
        switch owner {
        case .probe(let probe):
            #if GILIGILI_TESTS
            if let url = request.url, task.taskIdentifier <= 12 {
                fputs("[giligili] redirect track=\(probe.track) allowed=\(allowed(url, redirect: true))\n", stderr)
            }
            #endif
            guard !probe.closed, probe.redirects < 5, let url = request.url,
                  let next = upstreamRequest(url: url, method: "GET", range: probe.range, manifest: false, redirect: true) else {
                completionHandler(nil)
                return
            }
            probe.redirects += 1
            completionHandler(next)
        case .client(let client):
            #if GILIGILI_TESTS
            if let url = request.url, task.taskIdentifier <= 12 {
                fputs("[giligili] redirect track=\(client.track) allowed=\(allowed(url, redirect: true))\n", stderr)
            }
            #endif
            guard case .awaitingResponse(_, let manifest) = client.state,
                  client.redirects < 5, let url = request.url,
                  let next = upstreamRequest(url: url, method: client.method, range: client.range, manifest: manifest, redirect: true) else {
                completionHandler(nil)
                return
            }
            client.redirects += 1
            completionHandler(next)
        }
    }

    func urlSession(_ session: URLSession, dataTask: URLSessionDataTask, didReceive response: URLResponse,
                    completionHandler: @escaping (URLSession.ResponseDisposition) -> Void) {
        guard let owner = tasks[dataTask.taskIdentifier] else { completionHandler(.cancel); return }
        switch owner {
        case .probe(let probe):
            #if GILIGILI_TESTS
            if dataTask.taskIdentifier <= 12 {
                fputs("[giligili] upstream track=\(probe.track) code=\((response as? HTTPURLResponse)?.statusCode ?? 0) range=true\n", stderr)
            }
            #endif
            guard !probe.closed,
                  let http = response as? HTTPURLResponse,
                  let url = http.url,
                  allowed(url, redirect: probe.redirects > 0),
                  http.statusCode == 206 else {
                closeProbe(probe, error: GiliGiliMediaFailure.network)
                completionHandler(.cancel)
                return
            }
            let contentType = http.value(forHTTPHeaderField: "Content-Type") ?? "application/octet-stream"
            guard !GiliGiliVideoSource.control(contentType),
                  !contentType.lowercased().contains("mpegurl") else {
                closeProbe(probe, error: GiliGiliMediaFailure.network)
                completionHandler(.cancel)
                return
            }
            let contentRange = http.value(forHTTPHeaderField: "Content-Range") ?? ""
            guard let bounds = FileBounds(contentRange),
                  bounds.matches(probe.range),
                  http.expectedContentLength < 0 || http.expectedContentLength == bounds.last - bounds.first + 1 else {
                closeProbe(probe, error: GiliGiliMediaFailure.network)
                completionHandler(.cancel)
                return
            }
            probe.remoteLength = bounds.length
            probe.remaining = bounds.last - bounds.first + 1
            completionHandler(.allow)

        case .client(let client):
            #if GILIGILI_TESTS
            if dataTask.taskIdentifier <= 12 {
                fputs("[giligili] upstream track=\(client.track) code=\((response as? HTTPURLResponse)?.statusCode ?? 0) range=\(client.range != nil)\n", stderr)
            }
            #endif
            guard case .awaitingResponse(let activeTask, let expectedManifest) = client.state,
                  activeTask === dataTask,
                  let http = response as? HTTPURLResponse,
                  let url = http.url,
                  allowed(url, redirect: client.redirects > 0),
                  http.statusCode == 200 || http.statusCode == 206 else {
                reject(client, 502)
                completionHandler(.cancel)
                return
            }
            client.responseURL = url
            let contentType = http.value(forHTTPHeaderField: "Content-Type") ?? "application/octet-stream"
            guard !GiliGiliVideoSource.control(contentType) else {
                reject(client, 502)
                completionHandler(.cancel)
                return
            }
            let isManifest: Bool
            if contentType.lowercased().contains("mpegurl") {
                guard source.hls else { reject(client, 502); completionHandler(.cancel); return }
                isManifest = true
            } else {
                isManifest = expectedManifest
            }
            if isManifest {
                client.state = .bufferingManifest(task: activeTask, data: Data())
                completionHandler(.allow)
                return
            }
            var remaining: Int64?
            if let range = client.range {
                let contentRange = http.value(forHTTPHeaderField: "Content-Range") ?? ""
                guard http.statusCode == 206, let bounds = FileBounds(contentRange), bounds.matches(range),
                      http.expectedContentLength < 0 || http.expectedContentLength == bounds.last - bounds.first + 1 else {
                    reject(client, 502)
                    completionHandler(.cancel)
                    return
                }
                if client.method == "GET" { remaining = bounds.last - bounds.first + 1 }
            }
            var header = "HTTP/1.1 \(http.statusCode) OK\r\nConnection: close\r\nCache-Control: no-store\r\nContent-Type: \(contentType)\r\n"
            for key in ["Content-Length", "Content-Range", "Accept-Ranges"] {
                if let value = http.value(forHTTPHeaderField: key), !GiliGiliVideoSource.control(value) { header += "\(key): \(value)\r\n" }
            }
            let headerData = Data((header + "\r\n").utf8)
            client.state = .streaming(task: activeTask, queue: [headerData], queuedBytes: headerData.count,
                                      sending: false, suspended: false, remaining: remaining)
            pump(client)
            completionHandler(.allow)
        }
    }

    func urlSession(_ session: URLSession, dataTask: URLSessionDataTask, didReceive data: Data) {
        guard let owner = tasks[dataTask.taskIdentifier] else { return }
        switch owner {
        case .probe(let probe):
            guard !probe.closed else { return }
            if let remaining = probe.remaining {
                guard data.count <= remaining else { closeProbe(probe, error: GiliGiliMediaFailure.network); return }
                probe.remaining = remaining - Int64(data.count)
            }
            guard data.count <= IndexedTrack.probeSize - probe.buffer.count else {
                closeProbe(probe, error: GiliGiliMediaFailure.network)
                return
            }
            probe.buffer.append(data)

        case .client(let client):
            switch client.state {
            case .bufferingManifest(let activeTask, var manifestData):
                guard activeTask === dataTask else { return }
                guard manifestData.count + data.count <= 512 * 1024 else { reject(client, 502); return }
                manifestData.append(data)
                client.state = .bufferingManifest(task: activeTask, data: manifestData)

            case .streaming(let activeTask, var queue, var queuedBytes, let sending, var suspended, var remaining):
                guard activeTask === dataTask else { return }
                if let rem = remaining {
                    guard data.count <= rem else { closeClient(client); return }
                    remaining = rem - Int64(data.count)
                }
                guard queuedBytes + data.count <= 2 * 1024 * 1024 else { closeClient(client); return }
                if !suspended && queuedBytes + data.count >= 512 * 1024 {
                    activeTask.suspend()
                    suspended = true
                }
                queue.append(data)
                queuedBytes += data.count
                client.state = .streaming(task: activeTask, queue: queue, queuedBytes: queuedBytes,
                                          sending: sending, suspended: suspended, remaining: remaining)
                pump(client)

            case .readingHeaders, .servingMemory, .awaitingResponse, .draining, .closed:
                return
            }
        }
    }

    func urlSession(_ session: URLSession, task: URLSessionTask, didCompleteWithError error: Error?) {
        guard let owner = tasks.removeValue(forKey: task.taskIdentifier) else { return }
        switch owner {
        case .probe(let probe):
            probe.task = nil
            guard !probe.closed else { return }
            if error != nil {
                #if GILIGILI_TESTS
                if let error { fputs("[giligili] upstream track=\(probe.track) network=\((error as NSError).code)\n", stderr) }
                #endif
                closeProbe(probe, error: GiliGiliMediaFailure.network)
                return
            }
            guard probe.remaining == nil || probe.remaining == 0,
                  let length = probe.remoteLength,
                  probe.buffer.count == min(Int64(IndexedTrack.probeSize), length) else {
                closeProbe(probe, error: GiliGiliMediaFailure.network)
                return
            }
            let prefix = probe.buffer
            probe.buffer.removeAll()
            probe.finish(with: Result { try IndexedTrack(prefix: prefix, length: length) })

        case .client(let client):
            if error != nil {
                #if GILIGILI_TESTS
                if let error { fputs("[giligili] upstream track=\(client.track) network=\((error as NSError).code)\n", stderr) }
                #endif
                closeClient(client)
                return
            }
            switch client.state {
            case .awaitingResponse:
                closeClient(client)
            case .bufferingManifest(_, let manifestData):
                do {
                    let body = try playlist(manifestData, responseURL: client.responseURL)
                    let header = "HTTP/1.1 200 OK\r\nConnection: close\r\nCache-Control: no-store\r\nContent-Type: application/vnd.apple.mpegurl\r\nContent-Length: \(body.count)\r\n\r\n"
                    var chunks = [Data(header.utf8)]
                    if client.method != "HEAD" { chunks.append(body) }
                    client.state = .draining(queue: chunks, sending: false)
                    pump(client)
                } catch {
                    #if GILIGILI_TESTS
                    fputs("[giligili] playlist invalid limit=\((error as? GiliGiliMediaFailure) == .limit)\n", stderr)
                    #endif
                    sendError(client, 502)
                }
            case .streaming(_, let queue, _, let sending, _, let remaining):
                guard remaining == nil || remaining == 0 else { closeClient(client); return }
                client.state = .draining(queue: queue, sending: sending)
                pump(client)
            case .readingHeaders, .servingMemory, .draining, .closed:
                return
            }
        }
    }

    private func playlist(_ manifestData: Data, responseURL: URL?) throws -> Data {
        guard let original = responseURL, case .running(_, _, let base) = relayState else {
            throw GiliGiliMediaFailure.format
        }
        #if GILIGILI_TESTS
        if !observedPlaylist {
            observedPlaylist = true
            let tags = String(data: manifestData, encoding: .utf8) ?? ""
            fputs("[giligili] playlist hls=\(tags.hasPrefix("#EXTM3U")) map=\(tags.contains("#EXT-X-MAP:")) partial=\(tags.contains("#EXT-X-PART:")) ts=\(tags.contains(".ts")) fmp4=\(tags.contains(".m4s"))\n", stderr)
        }
        #endif
        return try window.rewrite(manifestData, original: original, base: base, origins: origins)
    }

    private func dequeueChunk(from queue: inout [Data]) -> Data {
        var first = queue.removeFirst()
        let chunk = Data(first.prefix(64 * 1024))
        first.removeFirst(chunk.count)
        if !first.isEmpty { queue.insert(first, at: 0) }
        return chunk
    }

    private func pump(_ client: ClientConnection) {
        let chunk: Data
        switch client.state {
        case .servingMemory(var queue, let sending):
            guard !sending else { return }
            guard !queue.isEmpty else { closeClient(client); return }
            chunk = dequeueChunk(from: &queue)
            client.state = .servingMemory(queue: queue, sending: true)

        case .streaming(let activeTask, var queue, var queuedBytes, let sending, let suspended, let remaining):
            guard !sending else { return }
            guard !queue.isEmpty else {
                if suspended {
                    client.state = .streaming(task: activeTask, queue: queue, queuedBytes: queuedBytes,
                                              sending: false, suspended: false, remaining: remaining)
                    activeTask.resume()
                }
                return
            }
            chunk = dequeueChunk(from: &queue)
            queuedBytes -= chunk.count
            client.state = .streaming(task: activeTask, queue: queue, queuedBytes: queuedBytes,
                                      sending: true, suspended: suspended, remaining: remaining)

        case .draining(var queue, let sending):
            guard !sending else { return }
            guard !queue.isEmpty else { closeClient(client); return }
            chunk = dequeueChunk(from: &queue)
            client.state = .draining(queue: queue, sending: true)

        case .readingHeaders, .awaitingResponse, .bufferingManifest, .closed:
            return
        }

        client.connection.send(content: chunk, completion: .contentProcessed { [weak self, weak client] error in
            guard let self, let client else { return }
            if error != nil { self.closeClient(client); return }
            switch client.state {
            case .servingMemory(let queue, _):
                client.state = .servingMemory(queue: queue, sending: false)
                self.pump(client)
            case .streaming(let activeTask, let queue, let queuedBytes, _, let suspended, let remaining):
                client.state = .streaming(task: activeTask, queue: queue, queuedBytes: queuedBytes,
                                          sending: false, suspended: suspended, remaining: remaining)
                self.pump(client)
            case .draining(let queue, _):
                client.state = .draining(queue: queue, sending: false)
                self.pump(client)
            case .readingHeaders, .awaitingResponse, .bufferingManifest, .closed:
                return
            }
        })
    }

    private func sendError(_ client: ClientConnection, _ code: Int) {
        #if GILIGILI_TESTS
        fputs("[giligili] relay track=\(client.track) rejected=\(code)\n", stderr)
        #endif
        let response = Data("HTTP/1.1 \(code) Error\r\nConnection: close\r\nContent-Length: 0\r\n\r\n".utf8)
        client.state = .draining(queue: [response], sending: false)
        pump(client)
    }

    private func reject(_ client: ClientConnection, _ code: Int) {
        switch client.state {
        case .readingHeaders:
            sendError(client, code)
        case .awaitingResponse(let activeTask, _), .bufferingManifest(let activeTask, _):
            tasks.removeValue(forKey: activeTask.taskIdentifier)
            activeTask.cancel()
            sendError(client, code)
        case .servingMemory, .streaming, .draining:
            closeClient(client)
        case .closed:
            return
        }
    }

    private func closeProbe(_ probe: IndexProbe, error: Error) {
        if let activeTask = probe.task {
            tasks.removeValue(forKey: activeTask.taskIdentifier)
            activeTask.cancel()
            probe.task = nil
        }
        probe.buffer.removeAll()
        probe.finish(with: .failure(error))
    }

    private func closeClient(_ client: ClientConnection) {
        switch client.state {
        case .closed:
            return
        case .awaitingResponse(let activeTask, _), .bufferingManifest(let activeTask, _),
             .streaming(let activeTask, _, _, _, _, _):
            tasks.removeValue(forKey: activeTask.taskIdentifier)
            activeTask.cancel()
        case .readingHeaders, .servingMemory, .draining:
            break
        }
        client.state = .closed
        clients.removeValue(forKey: ObjectIdentifier(client.connection))
        client.connection.cancel()
    }
}

enum MediaTrack: String { case video, audio }

extension GiliGiliVideoSource {
    /// Preserve the other track when we know which metadata request failed.
    /// If the composition failed, prefer a different origin for both tracks.
    func alternative(to current: Int, failed: MediaTrack?, excluding attempted: Set<Int>) -> Int? {
        if !segments.isEmpty { return nil }
        if audioOnly && !live {
            return audio.indices.first { !attempted.contains($0) }
        }
        let stride = max(audio.count, 1)
        let candidates = (0..<(video.count * stride)).filter { !attempted.contains($0) }
        let preferred = candidates.first { next in
            let sameVideo = current / stride == next / stride
            let sameAudio = current % stride == next % stride
            switch failed {
            case .video: return !sameVideo && sameAudio
            case .audio: return !sameAudio && sameVideo
            case nil: return !sameVideo && !sameAudio
            }
        }
        return preferred ?? candidates.first
    }
}
