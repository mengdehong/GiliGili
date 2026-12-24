import Foundation
@preconcurrency import Network

enum GiliGiliMediaFailure: Error { case invalid, network, format, limit }

struct GiliGiliVideoSource: Equatable, Sendable {
    let id: Int64
    let video: [URL]
    let audio: [URL]
    let referer: String
    let userAgent: String
    let position: Int64
    let playing: Bool
    let speed: Float
    let muted: Bool
    let pauseOnDisconnect: Bool
    let stepMs: Int64
    let buffer: [String: Int]?
    let volumeGainDb: Double
    let limit: Int64
    let expectedDuration: Double
    let preview: Bool
    let hls: Bool
    let live: Bool

    init(_ value: Any) throws {
        guard let map = value as? [String: Any], let id = Self.number(map["id"]), id >= 0, id.rounded() == id,
              id < Double(Int64.max / 2) else { throw GiliGiliMediaFailure.invalid }
        self.id = Int64(id)
        func urls(_ value: Any?) throws -> [URL] {
            guard let value, !(value is NSNull) else { return [] }
            guard let strings = value as? [String], strings.count <= 4 else { throw GiliGiliMediaFailure.invalid }
            var result: [URL] = []
            for string in strings {
                guard string.utf8.count <= 16384, !Self.control(string), let url = URL(string: string),
                      url.scheme?.lowercased() == "https", url.host != nil, url.user == nil, url.password == nil else { throw GiliGiliMediaFailure.invalid }
                if !result.contains(url) { result.append(url) }
            }
            return result
        }
        video = try urls(map["video"])
        audio = try urls(map["audio"])
        guard !video.isEmpty, (map["segments"] as? [Any] ?? []).isEmpty else { throw GiliGiliMediaFailure.invalid }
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
        let step = Self.number(map["skipSeconds"]) ?? 10
        stepMs = (1...60).contains(step) && step.rounded() == step ? Int64(step) * 1000 : 10_000
        let rate = Self.number(map["speed"]) ?? 1
        guard (0.25...4).contains(rate) else { throw GiliGiliMediaFailure.invalid }
        speed = Float(rate)
        let mime = (map["videoMimeType"] as? String ?? map["mimeType"] as? String ?? "").lowercased()
        hls = mime.contains("mpegurl") || video[0].pathExtension.lowercased() == "m3u8"
        live = map["live"] as? Bool ?? false
        volumeGainDb = live ? 0 : min(12, max(-96, Self.number(map["volumeGainDb"]) ?? 0))
        if let options = map["buffer"] as? [String: Any],
           let mib = Self.number(options["mib"]), (8...128).contains(mib), mib.rounded() == mib,
           let seconds = Self.number(options["seconds"]), (3...90).contains(seconds), seconds.rounded() == seconds {
            buffer = ["mib": Int(mib), "seconds": Int(seconds)]
        } else {
            buffer = nil
        }
        guard !hls || audio.isEmpty else { throw GiliGiliMediaFailure.format }
        guard !live || (hls && limit == 0 && position == 0 && rate == 1) else { throw GiliGiliMediaFailure.format }
    }

    func sameMedia(_ other: Self) -> Bool {
        id == other.id && video == other.video && audio == other.audio && referer == other.referer
            && userAgent == other.userAgent && limit == other.limit && hls == other.hls && live == other.live
            && preview == other.preview && expectedDuration == other.expectedDuration
            && buffer == other.buffer && volumeGainDb == other.volumeGainDb
    }

    func adjustedVolume(_ volume: Float) -> Float {
        Float(min(1, Double(volume) * pow(10, volumeGainDb / 20)))
    }

    func acceptsDuration(_ seconds: Double) -> Bool {
        guard seconds.isFinite && seconds > 0 else { return false }
        // Metadata rounds part durations to whole seconds. A source's own
        // preview limit remains authoritative for restricted content.
        return preview || limit > 0 || expectedDuration == 0 || seconds + max(2, expectedDuration * 0.02) >= expectedDuration
    }

    var indexable: Bool { !live && !hls && !audio.isEmpty && limit == 0 && !preview }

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
    private final class Peer {
        let connection: NWConnection?
        var inspection: CheckedContinuation<IndexedTrack, Error>?
        var remoteLength: Int64?
        var request = Data()
        var resource: Resource?
        var task: URLSessionDataTask?
        var track = "video"
        var method = "GET"
        var range: String?
        var redirects = 0
        var manifest = false
        var manifestData = Data()
        var responseURL: URL?
        var queue: [Data] = []
        var queuedBytes = 0
        var sending = false
        var suspended = false
        var complete = false
        var closed = false
        var remaining: Int64?
        init(_ connection: NWConnection?) { self.connection = connection }
    }
    private let source: GiliGiliVideoSource
    private let work = DispatchQueue(label: "giligili.media.relay")
    private let capability = UUID().uuidString
    private var listener: NWListener?
    private var session: URLSession?
    private var ready: CheckedContinuation<URL, Error>?
    private var base: URL?
    private var resources: [String: Resource] = [:]
    private var documents: [String:Data] = [:]
    private lazy var window = PlaylistWindow(capability: capability)
    #if GILIGILI_TESTS
    private var observedPlaylist = false
    #endif
    private var peers: [ObjectIdentifier: Peer] = [:]
    private var tasks: [Int: Peer] = [:]
    private var stopped = false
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

    func localURL(base: URL, track: String, index: Int) -> URL {
        let ext = track == "audio" ? "m4a" : source.hls ? "m3u8" : "mp4"
        return base.appendingPathComponent("\(capability)/\(track)/\(index).\(ext)")
    }

    func start() async throws -> URL {
        try await withCheckedThrowingContinuation { continuation in
            self.work.async {
                guard !self.stopped else { continuation.resume(throwing: GiliGiliMediaFailure.network); return }
                self.ready = continuation
                do {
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
                    self.session = URLSession(configuration: configuration, delegate: self, delegateQueue: delegates)
                    let parameters = NWParameters.tcp
                    parameters.requiredLocalEndpoint = .hostPort(host: "127.0.0.1", port: .any)
                    let listener = try NWListener(using: parameters)
                    self.listener = listener
                    let owner = self
                    listener.newConnectionHandler = { [weak owner] connection in owner?.accept(connection) }
                    listener.stateUpdateHandler = { [weak owner, weak listener] state in
                        guard let self = owner, let listener, !self.stopped else { return }
                        switch state {
                        case .ready:
                            guard let port = listener.port,
                                  let url = URL(string: "http://127.0.0.1:\(port.rawValue)/") else { self.stopOnQueue(); return }
                            self.base = url
                            self.ready?.resume(returning: url)
                            self.ready = nil
                        case .failed: self.stopOnQueue()
                        default: break
                        }
                    }
                    listener.start(queue: self.work)
                    self.work.asyncAfter(deadline: .now() + 5) { [weak owner] in
                        guard let self = owner, self.ready != nil else { return }
                        self.stopOnQueue()
                    }
                } catch { self.stopOnQueue() }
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
        let (v,a) = try await (picture,sound)
        try Task.checkCancellation()
        let vod = try IndexedVideo(video:v.0,videoIndex:v.1,audio:a.0,audioIndex:a.1)
        guard source.acceptsDuration(vod.duration) else { throw GiliGiliMediaFailure.format }
        let path = "\(capability)/vod/"
        let selected = v.1 * source.audio.count + a.1
        return try await withCheckedThrowingContinuation { continuation in
            work.async {
                guard !self.stopped else { continuation.resume(throwing: CancellationError()); return }
                for (name,data) in vod.files { self.documents["/\(path)\(name)"] = data }
                continuation.resume(returning: (base.appendingPathComponent(path+"master.m3u8"),selected,vod.duration))
            }
        }
    }

    private func index(_ urls: [URL], track: String, first: Int) async throws -> (IndexedTrack,Int) {
        for offset in urls.indices {
            try Task.checkCancellation()
            let i = (first + offset) % urls.count
            do {
                let index: IndexedTrack = try await withCheckedThrowingContinuation { continuation in
                    work.async {
                        guard !self.stopped, let session = self.session else {
                            continuation.resume(throwing: CancellationError()); return
                        }
                        let peer = Peer(nil)
                        peer.track = track
                        peer.range = "bytes=0-\(IndexedTrack.probeSize-1)"
                        guard var request = self.upstream(peer,url:urls[i]) else {
                            continuation.resume(throwing: GiliGiliMediaFailure.invalid); return
                        }
                        request.timeoutInterval = 3
                        peer.inspection = continuation
                        let task = session.dataTask(with:request)
                        peer.task = task
                        self.tasks[task.taskIdentifier] = peer
                        task.resume()
                    }
                }
                #if GILIGILI_TESTS
                fputs("[giligili] index track=\(track) candidate=\(i) segments=\(index.fragments.count) duration=\(Int(index.seconds*1000)) init=\(index.initialization.count)\n",stderr)
                #endif
                return (index,i)
            } catch GiliGiliMediaFailure.network { continue }
        }
        throw GiliGiliMediaFailure.network
    }

    private func stopOnQueue() {
        guard !stopped else { return }
        stopped = true
        ready?.resume(throwing: GiliGiliMediaFailure.network)
        ready = nil
        listener?.cancel()
        listener = nil
        for peer in Array(peers.values) { close(peer) }
        for peer in Array(tasks.values) { close(peer) }
        session?.invalidateAndCancel()
        session = nil
        resources.removeAll()
        documents.removeAll()
        window = PlaylistWindow(capability: capability)
    }

    private func accept(_ connection: NWConnection) {
        guard !stopped, peers.count < 6 else { connection.cancel(); return }
        let peer = Peer(connection)
        peers[ObjectIdentifier(connection)] = peer
        connection.stateUpdateHandler = { [weak self, weak peer] state in
            guard let self, let peer else { return }
            if case .failed = state { self.close(peer) }
            if case .cancelled = state { self.close(peer) }
        }
        connection.start(queue: work)
        receive(peer)
        work.asyncAfter(deadline: .now() + 10) { [weak self, weak peer] in
            guard let self, let peer, peer.task == nil else { return }
            self.close(peer)
        }
    }

    private func receive(_ peer: Peer) {
        peer.connection?.receive(minimumIncompleteLength: 1, maximumLength: 4096) { [weak self, weak peer] data, _, complete, error in
            guard let self, let peer, !peer.closed else { return }
            if let data { peer.request.append(data) }
            guard peer.request.count <= 16384, error == nil else { self.close(peer); return }
            if let end = peer.request.range(of: Data("\r\n\r\n".utf8)) {
                guard end.upperBound == peer.request.endIndex,
                      let header = String(data: peer.request, encoding: .utf8) else { self.reject(peer, 400); return }
                peer.request.removeAll()
                self.request(peer, header: header)
            } else if complete { self.close(peer) }
            else { self.receive(peer) }
        }
    }

    private func request(_ peer: Peer, header: String) {
        let lines = header.components(separatedBy: "\r\n")
        let first = (lines.first ?? "").split(separator: " ")
        guard first.count == 3, first[2].hasPrefix("HTTP/1."),
              first[0] == "GET" || first[0] == "HEAD" else { reject(peer, 404); return }
        let path = String(first[1])
        peer.method = String(first[0])
        for line in lines.dropFirst() where !line.isEmpty {
            guard let colon = line.firstIndex(of: ":") else { reject(peer, 400); return }
            let key = line[..<colon].lowercased()
            let value = line[line.index(after: colon)...].trimmingCharacters(in: .whitespaces)
            if key == "range" {
                guard peer.range == nil, value.utf8.count <= 64,
                      value.range(of: "^bytes=[0-9]+-[0-9]*$", options: .regularExpression) != nil else { reject(peer, 416); return }
                peer.range = value
            }
        }
        #if GILIGILI_TESTS && targetEnvironment(simulator)
        if ProcessInfo.processInfo.environment["GILIGILI_MPV_TEST"] == "1", let url = resources[path]?.url,
           url.host == "fixture.invalid", let local = Bundle.main.url(forResource: url.lastPathComponent, withExtension: nil),
           let data = try? Data(contentsOf: local, options: .mappedIfSafe) {
            serve(peer, bytes: data, type: url.pathExtension == "m4a" ? "audio/mp4" : "video/mp4")
            return
        }
        #endif
        if let data = documents[path] {
            let type = path.hasSuffix(".m3u8") ? "application/vnd.apple.mpegurl" : (path.hasSuffix("audio-init.mp4") ? "audio/mp4" : "video/mp4")
            serve(peer, bytes:data, type:type)
            return
        }
        let resource: Resource
        if let original = resources[path] {
            resource = original
        } else if let item = window.resource(path) {
            resource = Resource(url: item.url, manifest: item.manifest)
        } else { reject(peer, 404); return }
        peer.resource = resource
        peer.track = source.audio.contains(resource.url) ? "audio" : "video"
        peer.manifest = resource.manifest
        guard let request = upstream(peer, url: resource.url), let session else { reject(peer, 502); return }
        let task = session.dataTask(with: request)
        peer.task = task
        tasks[task.taskIdentifier] = peer
        task.resume()
    }

    private func serve(_ peer: Peer, bytes: Data, type: String) {
        var first = 0, last = bytes.count - 1
        var header = "HTTP/1.1 200 OK\r\n"
        if let range = peer.range {
            let span = range.dropFirst(6).split(separator:"-",omittingEmptySubsequences:false)
            guard span.count == 2, let start = Int(span[0]), start >= 0, start <= last else { reject(peer,416); return }
            first = start
            if !span[1].isEmpty {
                guard let end = Int(span[1]), end >= first else { reject(peer,416); return }
                last = min(end,last)
            }
            header = "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes \(first)-\(last)/\(bytes.count)\r\n"
        }
        header += "Connection: close\r\nCache-Control: no-store\r\nAccept-Ranges: bytes\r\nContent-Type: \(type)\r\nContent-Length: \(last-first+1)\r\n\r\n"
        enqueue(peer,data:Data(header.utf8))
        if peer.method != "HEAD" { enqueue(peer,data:Data(bytes[first...last])) }
        peer.complete = true
        pump(peer)
    }

    private func upstream(_ peer: Peer, url: URL, redirect: Bool = false) -> URLRequest? {
        guard allowed(url, redirect: redirect) else { return nil }
        var request = URLRequest(url: url)
        request.httpMethod = peer.manifest && peer.method == "HEAD" ? "GET" : peer.method
        request.setValue(source.userAgent, forHTTPHeaderField: "User-Agent")
        if !source.referer.isEmpty { request.setValue(source.referer, forHTTPHeaderField: "Referer") }
        if let range = peer.range, !peer.manifest { request.setValue(range, forHTTPHeaderField: "Range") }
        request.setValue("identity", forHTTPHeaderField: "Accept-Encoding")
        return request
    }

    private func allowed(_ url: URL, redirect: Bool = false) -> Bool {
        guard let origin = MediaOrigin(url) else { return false }
        return origin.reachable(from: origins, redirect: redirect)
    }

    func urlSession(_ session: URLSession, task: URLSessionTask, willPerformHTTPRedirection response: HTTPURLResponse,
                    newRequest request: URLRequest, completionHandler: @escaping (URLRequest?) -> Void) {
        #if GILIGILI_TESTS
        if let url = request.url, let peer = tasks[task.taskIdentifier], task.taskIdentifier <= 12 {
            fputs("[giligili] redirect track=\(peer.track) allowed=\(allowed(url, redirect: true))\n", stderr)
        }
        #endif
        guard let peer = tasks[task.taskIdentifier], peer.redirects < 5, let url = request.url,
              let next = upstream(peer, url: url, redirect: true) else { completionHandler(nil); return }
        peer.redirects += 1
        completionHandler(next)
    }

    func urlSession(_ session: URLSession, dataTask: URLSessionDataTask, didReceive response: URLResponse,
                    completionHandler: @escaping (URLSession.ResponseDisposition) -> Void) {
        #if GILIGILI_TESTS
        if let peer = tasks[dataTask.taskIdentifier], dataTask.taskIdentifier <= 12 {
            fputs("[giligili] upstream track=\(peer.track) code=\((response as? HTTPURLResponse)?.statusCode ?? 0) range=\(peer.range != nil)\n", stderr)
        }
        #endif
        guard let peer = tasks[dataTask.taskIdentifier], !peer.closed,
              let response = response as? HTTPURLResponse, let url = response.url, allowed(url, redirect: peer.redirects > 0),
              response.statusCode == 200 || response.statusCode == 206 else {
            if let peer = tasks[dataTask.taskIdentifier] { reject(peer, 502) }
            completionHandler(.cancel)
            return
        }
        peer.responseURL = url
        let contentType = response.value(forHTTPHeaderField: "Content-Type") ?? "application/octet-stream"
        if contentType.lowercased().contains("mpegurl") {
            guard source.hls else { reject(peer, 502); completionHandler(.cancel); return }
            peer.manifest = true
        }
        guard !GiliGiliVideoSource.control(contentType) else { reject(peer, 502); completionHandler(.cancel); return }
        if peer.inspection != nil && peer.manifest {
            close(peer); completionHandler(.cancel); return
        }
        if !peer.manifest, let range = peer.range {
            let contentRange = response.value(forHTTPHeaderField: "Content-Range") ?? ""
            guard response.statusCode == 206, let bounds = FileBounds(contentRange), bounds.matches(range),
                  response.expectedContentLength < 0 || response.expectedContentLength == bounds.last - bounds.first + 1 else {
                reject(peer, 502); completionHandler(.cancel); return
            }
            peer.remoteLength = bounds.length
            if peer.method == "GET" { peer.remaining = bounds.last - bounds.first + 1 }
        }
        if peer.manifest || peer.inspection != nil { completionHandler(.allow); return }
        var header = "HTTP/1.1 \(response.statusCode) OK\r\nConnection: close\r\nCache-Control: no-store\r\nContent-Type: \(contentType)\r\n"
        for key in ["Content-Length", "Content-Range", "Accept-Ranges"] {
            if let value = response.value(forHTTPHeaderField: key), !GiliGiliVideoSource.control(value) { header += "\(key): \(value)\r\n" }
        }
        enqueue(peer, data: Data((header + "\r\n").utf8))
        completionHandler(.allow)
    }

    func urlSession(_ session: URLSession, dataTask: URLSessionDataTask, didReceive data: Data) {
        guard let peer = tasks[dataTask.taskIdentifier], !peer.closed else { return }
        if let remaining = peer.remaining {
            guard data.count <= remaining else { close(peer); return }
            peer.remaining = remaining - Int64(data.count)
        }
        if peer.inspection != nil {
            guard data.count <= IndexedTrack.probeSize - peer.manifestData.count else { close(peer); return }
            peer.manifestData.append(data)
        } else if peer.manifest {
            guard peer.manifestData.count + data.count <= 512 * 1024 else { reject(peer, 502); return }
            peer.manifestData.append(data)
        } else {
            guard peer.queuedBytes + data.count <= 2 * 1024 * 1024 else { close(peer); return }
            if !peer.suspended && peer.queuedBytes + data.count >= 512 * 1024 {
                dataTask.suspend()
                peer.suspended = true
            }
            enqueue(peer, data: data)
        }
    }

    func urlSession(_ session: URLSession, task: URLSessionTask, didCompleteWithError error: Error?) {
        guard let peer = tasks[task.taskIdentifier], !peer.closed else { return }
        if let error {
            #if GILIGILI_TESTS
            fputs("[giligili] upstream track=\(peer.track) network=\((error as NSError).code)\n", stderr)
            #endif
            close(peer)
            return
        }
        guard peer.remaining == nil || peer.remaining == 0 else { close(peer); return }
        if let done = peer.inspection {
            peer.inspection = nil
            defer { close(peer) }
            guard let length = peer.remoteLength, peer.manifestData.count == min(Int64(IndexedTrack.probeSize),length) else {
                done.resume(throwing:GiliGiliMediaFailure.network)
                return
            }
            done.resume(with:Result { try IndexedTrack(prefix:peer.manifestData,length:length) })
            return
        }
        if peer.manifest {
            do {
                let body = try playlist(peer)
                let header = "HTTP/1.1 200 OK\r\nConnection: close\r\nCache-Control: no-store\r\nContent-Type: application/vnd.apple.mpegurl\r\nContent-Length: \(body.count)\r\n\r\n"
                enqueue(peer, data: Data(header.utf8))
                if peer.method != "HEAD" { enqueue(peer, data: body) }
            } catch {
                #if GILIGILI_TESTS
                fputs("[giligili] playlist invalid limit=\((error as? GiliGiliMediaFailure) == .limit)\n", stderr)
                #endif
                reject(peer, 502)
                return
            }
        }
        peer.complete = true
        pump(peer)
    }

    private func playlist(_ peer: Peer) throws -> Data {
        guard let original = peer.responseURL, let base else { throw GiliGiliMediaFailure.format }
        #if GILIGILI_TESTS
        if !observedPlaylist {
            observedPlaylist = true
            let tags = String(data: peer.manifestData, encoding: .utf8) ?? ""
            fputs("[giligili] playlist hls=\(tags.hasPrefix("#EXTM3U")) map=\(tags.contains("#EXT-X-MAP:")) partial=\(tags.contains("#EXT-X-PART:")) ts=\(tags.contains(".ts")) fmp4=\(tags.contains(".m4s"))\n", stderr)
        }
        #endif
        return try window.rewrite(peer.manifestData, original: original, base: base, origins: origins)
    }

    private func enqueue(_ peer: Peer, data: Data) {
        guard !peer.closed else { return }
        peer.queue.append(data)
        peer.queuedBytes += data.count
        pump(peer)
    }

    private func pump(_ peer: Peer) {
        guard !peer.closed, !peer.sending else { return }
        guard !peer.queue.isEmpty else {
            if peer.complete { close(peer) }
            else if peer.suspended { peer.suspended = false; peer.task?.resume() }
            return
        }
        var first = peer.queue.removeFirst()
        let chunk = Data(first.prefix(64 * 1024))
        first.removeFirst(chunk.count)
        if !first.isEmpty { peer.queue.insert(first, at: 0) }
        peer.queuedBytes -= chunk.count
        peer.sending = true
        peer.connection?.send(content: chunk, completion: .contentProcessed { [weak self, weak peer] error in
            guard let self, let peer, !peer.closed else { return }
            peer.sending = false
            if error != nil { self.close(peer) } else { self.pump(peer) }
        })
    }

    private func reject(_ peer: Peer, _ code: Int) {
        guard !peer.closed else { return }
        if peer.inspection != nil { close(peer); return }
        if let task = peer.task { tasks.removeValue(forKey: task.taskIdentifier); task.cancel(); peer.task = nil }
        #if GILIGILI_TESTS
        fputs("[giligili] relay track=\(peer.track) rejected=\(code)\n", stderr)
        #endif
        peer.complete = true
        peer.queue.removeAll()
        peer.queuedBytes = 0
        enqueue(peer, data: Data("HTTP/1.1 \(code) Error\r\nConnection: close\r\nContent-Length: 0\r\n\r\n".utf8))
    }

    private func close(_ peer: Peer) {
        guard !peer.closed else { return }
        peer.closed = true
        peer.inspection?.resume(throwing: stopped ? CancellationError() : GiliGiliMediaFailure.network)
        peer.inspection = nil
        if let task = peer.task { tasks.removeValue(forKey: task.taskIdentifier); task.cancel() }
        peer.task = nil
        peer.queue.removeAll()
        peer.manifestData.removeAll()
        if let connection = peer.connection {
            peers.removeValue(forKey: ObjectIdentifier(connection))
            connection.cancel()
        }
    }
}

enum MediaTrack: String { case video, audio }

extension GiliGiliVideoSource {
    /// Preserve the other track when we know which metadata request failed.
    /// If the composition failed, prefer a different origin for both tracks.
    func alternative(to current: Int, failed: MediaTrack?, excluding attempted: Set<Int>) -> Int? {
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
