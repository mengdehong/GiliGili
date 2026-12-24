import Foundation

/// One namespace per AVPlayerItem. Owned by the serial relay queue.
struct PlaylistWindow {
    struct Resource {
        let url: URL
        let manifest: Bool
        var lastSeen: UInt64
    }

    private let prefix: String
    private var paths: [URL: String] = [:]
    private var entries: [String: Resource] = [:]
    private var nextID: UInt64 = 0
    private var revision: UInt64 = 0
    private static let extensions = Set(["m3u8", "m4s", "mp4", "ts", "aac", "m4a", "vtt"])
    private static let uri = try? NSRegularExpression(pattern: "URI=\"([^\"]+)\"")
    private(set) var bytes = 0
    var count: Int { entries.count }

    init(capability: String) { prefix = "/\(capability)/resource/" }

    func resource(_ path: String) -> Resource? { entries[path] }

    private mutating func discardOldest() {
        // Keep identities stable across sliding playlists. Never recycle a local
        // URL for a different segment, even after the original expires.
        let oldest = entries.sorted { $0.value.lastSeen < $1.value.lastSeen }
        for (path, item) in oldest.prefix(max(entries.count / 3, 1)) {
            guard item.lastSeen < revision else { break }
            entries.removeValue(forKey: path)
            paths.removeValue(forKey: item.url)
            bytes -= item.url.absoluteString.utf8.count
        }
    }

    private mutating func route(_ reference: String, original: URL, base: URL, origins: Set<MediaOrigin>) throws -> String {
        guard !reference.isEmpty, reference.utf8.count <= 16384, !GiliGiliVideoSource.control(reference),
              let url = URL(string: reference, relativeTo: original)?.absoluteURL,
              let origin = MediaOrigin(url), origin.reachable(from: origins) else {
            throw GiliGiliMediaFailure.format
        }
        if let path = paths[url] {
            entries[path]?.lastSeen = revision
            return base.appendingPathComponent(String(path.dropFirst())).absoluteString
        }
        let size = url.absoluteString.utf8.count
        guard size <= 16384, entries.count < 4096, bytes + size <= 4 * 1024 * 1024 else {
            throw GiliGiliMediaFailure.limit
        }
        nextID += 1
        let ext = url.pathExtension.lowercased()
        let suffix = Self.extensions.contains(ext) ? ext : "bin"
        let path = "\(prefix)\(nextID).\(suffix)"
        entries[path] = Resource(url: url, manifest: suffix == "m3u8", lastSeen: revision)
        paths[url] = path
        bytes += size
        return base.appendingPathComponent(String(path.dropFirst())).absoluteString
    }

    mutating func rewrite(_ body: Data, original: URL, base: URL, origins: Set<MediaOrigin>) throws -> Data {
        guard body.count <= 512 * 1024, let text = String(data: body, encoding: .utf8),
              text.hasPrefix("#EXTM3U"), let pattern = Self.uri else { throw GiliGiliMediaFailure.format }
        revision += 1
        if entries.count >= 2048 || bytes > 2 * 1024 * 1024 { discardOldest() }
        var result = Data()
        // A CRLF pair is one line break. Foundation's .newlines also separates
        // each byte of CRLF, which can insert an empty URI after EXTINF.
        let lines = text.replacingOccurrences(of: "\r\n", with: "\n").components(separatedBy: "\n")
        guard lines.count <= 16384 else { throw GiliGiliMediaFailure.limit }
        for raw in lines {
            let line = raw.trimmingCharacters(in: .whitespacesAndNewlines)
            guard line.utf8.count <= 32768, !GiliGiliVideoSource.control(line) else { throw GiliGiliMediaFailure.format }
            var rewritten = line
            if line.hasPrefix("#") {
                for match in pattern.matches(in: line, range: NSRange(line.startIndex..., in: line)).reversed() {
                    guard let part = Range(match.range(at: 1), in: line),
                          let target = Range(match.range(at: 1), in: rewritten) else { throw GiliGiliMediaFailure.format }
                    let local = try route(String(line[part]), original: original, base: base, origins: origins)
                    rewritten.replaceSubrange(target, with: local)
                }
            } else if !line.isEmpty {
                rewritten = try route(line, original: original, base: base, origins: origins)
            }
            guard result.count + rewritten.utf8.count < 1024 * 1024 else { throw GiliGiliMediaFailure.limit }
            result.append(contentsOf: rewritten.utf8)
            result.append(10)
        }
        return result
    }
}
