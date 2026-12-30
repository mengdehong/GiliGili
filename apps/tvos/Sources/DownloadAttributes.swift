#if os(iOS)
import ActivityKit

struct DownloadAttributes: ActivityAttributes {
    struct ContentState: Codable, Hashable {
        let remaining: Int
        let percent: Int
    }
}
#endif
