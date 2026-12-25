import Foundation

/// One ISO BMFF track with a flat, front-loaded segment index. Byte offsets
/// are file-relative. No samples are decoded or repackaged in this process.
struct IndexedTrack: Sendable {
    struct Fragment: Sendable {
        let offset: Int64
        let length: Int64
        let ticks: Int64
    }

    static let probeSize = 65536
    let initialization: Data
    let timescale: Int64
    let first: Int64
    let fragments: [Fragment]
    let seconds: Double
    let target: Int
    let peak: Int
    let average: Int

    init(prefix: Data, length: Int64) throws {
        guard (1...Self.probeSize).contains(prefix.count), length >= prefix.count,
              length <= 1 << 40 else { throw GiliGiliMediaFailure.limit }
        var bytes = BoxReader(data: prefix)
        var movieEnd: Int?
        var indexEnd: Int?
        var fileType = false
        for _ in 0..<64 {
            let start = bytes.offset
            let size = try bytes.integer(4)
            let name = try bytes.integer(4)
            let extent = size == 1 ? try bytes.integer(8) : size
            guard extent >= bytes.offset - start, extent <= prefix.count - start else { throw GiliGiliMediaFailure.format }
            let end = start + Int(extent)
            switch name {
            case 0x66747970: // ftyp
                guard !fileType, start == 0 else { throw GiliGiliMediaFailure.format }
                fileType = true
            case 0x6d6f6f76: // moov
                guard fileType, movieEnd == nil else { throw GiliGiliMediaFailure.format }
                movieEnd = end
            case 0x73696478: // sidx
                indexEnd = end
            case 0x66726565, 0x736b6970: break // free, skip
            default: throw GiliGiliMediaFailure.format
            }
            if indexEnd != nil { break }
            bytes.offset = end
        }
        guard let movieEnd, let indexEnd, movieEnd < indexEnd else { throw GiliGiliMediaFailure.format }
        let version = try bytes.integer(1)
        guard version == 0 || version == 1 else { throw GiliGiliMediaFailure.format }
        _ = try bytes.integer(3) // flags
        _ = try bytes.integer(4) // reference ID
        let scale = try bytes.integer(4)
        guard scale > 0 else { throw GiliGiliMediaFailure.format }
        let timeWidth = version == 0 ? 4 : 8
        let presentation = try bytes.integer(timeWidth)
        let firstOffset = try bytes.integer(timeWidth)
        guard firstOffset <= length - Int64(indexEnd) else { throw GiliGiliMediaFailure.format }
        _ = try bytes.integer(2)
        let count = try bytes.integer(2)
        guard (1...4096).contains(count), bytes.offset + Int(count) * 12 == indexEnd else {
            throw GiliGiliMediaFailure.limit
        }
        var entries: [Fragment] = []
        entries.reserveCapacity(Int(count))
        var cursor = Int64(indexEnd) + firstOffset
        let mediaStart = cursor
        var total: Int64 = 0
        var longest: Int64 = 0
        var bitrate = 0.0
        for _ in 0..<count {
            let size = try bytes.integer(4)
            let ticks = try bytes.integer(4)
            _ = try bytes.integer(4) // SAP flags
            // A high reference_type bit designates another index. Following
            // nested tables and unbounded remote offsets isn't supported.
            guard size >= 8, size <= 64 * 1024 * 1024, size <= length - cursor,
                  ticks > 0, ticks <= 60 * scale else { throw GiliGiliMediaFailure.format }
            entries.append(Fragment(offset: cursor, length: size, ticks: ticks))
            total += ticks
            longest = max(longest, ticks)
            cursor += size
            bitrate = max(bitrate, Double(size * 8) * Double(scale) / Double(ticks))
        }
        let duration = Double(total) / Double(scale)
        guard duration >= 0.05, duration <= 48 * 3600, bitrate <= 2_000_000_000 else { throw GiliGiliMediaFailure.limit }
        initialization = Data(prefix.prefix(movieEnd))
        fragments = entries
        seconds = duration
        first = presentation
        timescale = scale
        target = Int((longest + scale - 1) / scale)
        peak = Int(ceil(bitrate))
        average = Int(ceil(Double((cursor - mediaStart) * 8) / duration))
    }

    func playlist(name: String, media: String, target: Int) throws -> Data {
        guard name == "video" || name == "audio", (1...60).contains(target), media.utf8.count <= 80,
              !GiliGiliVideoSource.control(media), !media.contains(":"), !media.contains("?") else {
            throw GiliGiliMediaFailure.invalid
        }
        var body = """
        #EXTM3U
        #EXT-X-VERSION:7
        #EXT-X-PLAYLIST-TYPE:VOD
        #EXT-X-TARGETDURATION:\(target)
        #EXT-X-MEDIA-SEQUENCE:0
        #EXT-X-MAP:URI="\(name)-init.mp4"

        """
        for entry in fragments {
            let duration = (entry.ticks * 1_000_000 + timescale / 2) / timescale
            guard duration > 0 else { throw GiliGiliMediaFailure.format }
            let fraction = String(1_000_000 + duration % 1_000_000).dropFirst()
            body += "#EXTINF:\(duration / 1_000_000).\(fraction),\n"
            body += "#EXT-X-BYTERANGE:\(entry.length)@\(entry.offset)\n\(media)\n"
        }
        body += "#EXT-X-ENDLIST\n"
        guard body.utf8.count <= 512 * 1024 else { throw GiliGiliMediaFailure.limit }
        return Data(body.utf8)
    }
}

struct IndexedVideo: Sendable {
    let files: [String:Data]
    let duration: Double
    init(video: IndexedTrack, videoIndex: Int, audio: IndexedTrack, audioIndex: Int) throws {
        let videoStart = Double(video.first) / Double(video.timescale)
        let audioStart = Double(audio.first) / Double(audio.timescale)
        let startDifference = abs(videoStart - audioStart)
        guard (0..<4).contains(videoIndex), (0..<4).contains(audioIndex), startDifference < 0.5,
              abs(video.seconds - audio.seconds) < 0.5 else { throw GiliGiliMediaFailure.format }
        let target = max(video.target, audio.target)
        duration = min(video.seconds,audio.seconds)
        let master = """
        #EXTM3U
        #EXT-X-VERSION:7
        #EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID="sound",NAME="Audio",DEFAULT=YES,AUTOSELECT=YES,URI="audio.m3u8"
        #EXT-X-STREAM-INF:BANDWIDTH=\(video.peak + audio.peak),AVERAGE-BANDWIDTH=\(video.average + audio.average),AUDIO="sound",CLOSED-CAPTIONS=NONE
        video.m3u8

        """
        files = [
            "master.m3u8": Data(master.utf8),
            "video-init.mp4": video.initialization,
            "audio-init.mp4": audio.initialization,
            "video.m3u8": try video.playlist(name:"video",media:"../video/\(videoIndex).mp4",target:target),
            "audio.m3u8": try audio.playlist(name:"audio",media:"../audio/\(audioIndex).m4a",target:target)
        ]
    }
}

private struct BoxReader {
    let data: Data
    var offset = 0
    mutating func integer(_ width: Int) throws -> Int64 {
        guard width > 0, width <= 8, offset <= data.count - width else { throw GiliGiliMediaFailure.format }
        var n: UInt64 = 0
        for _ in 0..<width {
            n = (n << 8) | UInt64(data[data.startIndex + offset])
            offset += 1
        }
        guard n <= UInt64(Int64.max) else { throw GiliGiliMediaFailure.format }
        return Int64(n)
    }
}

/// Validate the bounds before returning an upstream range to the player.
struct FileBounds: Equatable {
    let first: Int64
    let last: Int64
    let length: Int64

    init?(_ contentRange: String) {
        guard contentRange.hasPrefix("bytes "), contentRange.utf8.count <= 80 else { return nil }
        let parts = contentRange.dropFirst(6).split(separator:"/",omittingEmptySubsequences:false)
        guard parts.count == 2, let length = Int64(parts[1]), length > 0 else { return nil }
        let span = parts[0].split(separator:"-",omittingEmptySubsequences:false)
        guard span.count == 2, let first = Int64(span[0]), let last = Int64(span[1]),
              first >= 0, last >= first, last < length else { return nil }
        self.first = first
        self.last = last
        self.length = length
    }
    func matches(_ requested: String) -> Bool {
        guard requested.hasPrefix("bytes=") else { return false }
        let span = requested.dropFirst(6).split(separator:"-",omittingEmptySubsequences:false)
        guard span.count == 2, Int64(span[0]) == first else { return false }
        if span[1].isEmpty { return true }
        guard let limit = Int64(span[1]), limit >= first else { return false }
        return last == min(length-1,limit)
    }
}
