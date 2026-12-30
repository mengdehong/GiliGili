import Foundation

enum IncomingLink {
    private static let allowedHosts: Set<String> = [
        "bilibili.com",
        "www.bilibili.com",
        "m.bilibili.com",
        "t.bilibili.com",
        "space.bilibili.com",
        "live.bilibili.com",
        "b23.tv",
        "bili22.cn",
        "bili23.cn",
        "bili33.cn",
        "bili2233.cn"
    ]

    private static let trimSet = CharacterSet(charactersIn: " \t\r\n()[]{}<>\"'`,;!?。，、；：！？【】（）《》「」『』")

    static func resolve(_ url: URL) -> String? {
        let raw = url.absoluteString
        guard raw.utf8.count <= 8192, !hasDisallowedControl(raw) else { return nil }
        guard let scheme = url.scheme?.lowercased() else { return nil }
        if scheme == "https" {
            return raw
        }
        guard scheme == "giligili" else { return nil }
        guard let components = URLComponents(url: url, resolvingAgainstBaseURL: false) else {
            return "giligili://unsupported"
        }
        let host = components.host?.lowercased() ?? ""
        let payload: String?
        if host == "open" {
            payload = queryValue("url", in: components) ?? queryValue("text", in: components)
        } else if host == "share" {
            payload = queryValue("text", in: components) ?? queryValue("url", in: components)
        } else {
            payload = nil
        }
        guard let payload else { return "giligili://unsupported" }
        let trimmed = payload.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty, trimmed.utf8.count <= 4096, !hasDisallowedControl(trimmed) else {
            return "giligili://unsupported"
        }
        if let extracted = extractSupportedURL(from: trimmed) {
            return extracted
        }
        return "giligili://unsupported"
    }

    static func extractSupportedURL(from text: String) -> String? {
        guard text.utf8.count <= 8192, !hasDisallowedControl(text) else { return nil }
        for part in text.components(separatedBy: .whitespacesAndNewlines) where !part.isEmpty {
            if let found = extractFromToken(part) { return found }
        }
        return nil
    }

    private static func extractFromToken(_ token: String) -> String? {
        if let range = token.range(of: "https://", options: .caseInsensitive) {
            let candidate = String(token[range.lowerBound...]).trimmingCharacters(in: trimSet)
            if let url = canonicalWebURL(candidate) { return url }
        }
        let cleaned = token.trimmingCharacters(in: trimSet)
        if let idURL = identifierURL(cleaned) { return idURL }
        return nil
    }

    private static func canonicalWebURL(_ text: String) -> String? {
        guard let url = URL(string: text),
              url.scheme?.lowercased() == "https",
              url.user == nil, url.password == nil, url.port == nil,
              let host = url.host?.lowercased(),
              allowedHosts.contains(host) else {
            return nil
        }
        return url.absoluteString
    }

    private static func identifierURL(_ token: String) -> String? {
        guard token.count >= 3, token.count <= 32 else { return nil }
        if token.hasPrefix("BV") {
            let suffix = token.dropFirst(2)
            guard suffix.count == 10, suffix.allSatisfy({ $0.isASCII && ($0.isLetter || $0.isNumber) }) else {
                return nil
            }
            return "https://www.bilibili.com/video/\(token)"
        }
        let lower = token.lowercased()
        func numericSuffix(_ prefix: String) -> String? {
            guard lower.hasPrefix(prefix) else { return nil }
            let digits = lower.dropFirst(prefix.count)
            guard !digits.isEmpty, digits.allSatisfy({ $0.isASCII && $0.isNumber }) else { return nil }
            return String(digits)
        }
        if let digits = numericSuffix("av") {
            return "https://www.bilibili.com/video/av\(digits)"
        }
        if let digits = numericSuffix("ep") {
            return "https://www.bilibili.com/bangumi/play/ep\(digits)"
        }
        if let digits = numericSuffix("ss") {
            return "https://www.bilibili.com/bangumi/play/ss\(digits)"
        }
        if let digits = numericSuffix("cv") {
            return "https://www.bilibili.com/read/cv\(digits)"
        }
        return nil
    }

    private static func queryValue(_ name: String, in components: URLComponents) -> String? {
        components.queryItems?.first(where: { $0.name == name })?.value
    }

    private static func hasDisallowedControl(_ text: String) -> Bool {
        text.unicodeScalars.contains { scalar in
            let v = scalar.value
            return (v < 32 && v != 9 && v != 10 && v != 13) || v == 127
        }
    }
}

struct ShareInbox: Sendable {
    private let item: URL

    init(directory: URL) {
        item = directory.appendingPathComponent("incoming-link")
    }

    #if os(iOS)
    static func shared() -> ShareInbox? {
        guard let group = Bundle.main.object(forInfoDictionaryKey: "GiliGiliShareGroup") as? String,
              let directory = FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: group) else { return nil }
        return ShareInbox(directory: directory)
    }
    #endif

    func store(_ link: String) throws {
        guard link.utf8.count <= 4096, IncomingLink.extractSupportedURL(from: link) == link else {
            throw CocoaError(.fileWriteInvalidFileName)
        }
        try Data(link.utf8).write(to: item, options: [.atomic, .completeFileProtection])
        var file = item
        var flags = URLResourceValues()
        flags.isExcludedFromBackup = true
        try? file.setResourceValues(flags)
    }

    func take(after cutoff: Date = .distantPast, now: Date = Date()) -> URL? {
        let claim = item.deletingLastPathComponent().appendingPathComponent(UUID().uuidString)
        let files = FileManager.default
        do {
            try files.moveItem(at: item, to: claim)
            defer { try? files.removeItem(at: claim) }
            let info = try claim.resourceValues(forKeys: [.contentModificationDateKey, .fileSizeKey])
            guard let date = info.contentModificationDate, date > cutoff, (0...600).contains(now.timeIntervalSince(date)),
                  let size = info.fileSize, size <= 4096 else { return nil }
            let link = try String(contentsOf: claim, encoding: .utf8)
            guard IncomingLink.extractSupportedURL(from: link) == link else { return nil }
            return URL(string: link)
        } catch {
            return nil
        }
    }
}
