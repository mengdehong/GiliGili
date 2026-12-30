#if os(iOS)
import UIKit

@MainActor
final class ClipboardSuggestions {
    var enabled = false {
        didSet {
            if enabled { inspect() } else { cancel() }
        }
    }
    private var checked: Int?
    private var revision = 0
    private var suppressed = false
    private var pending: ((String) -> Void)?

    func cancel() {
        revision &+= 1
        pending = nil
    }

    func skip() {
        suppressed = true
        cancel()
    }

    func background() {
        suppressed = false
        cancel()
    }

    func check(_ suggest: @escaping (String) -> Void) {
        guard !suppressed else { return }
        pending = suggest
        inspect()
    }

    private func inspect() {
        guard enabled, let suggest = pending, UIApplication.shared.applicationState == .active else { return }
        pending = nil
        let board = UIPasteboard.general
        let stamp = board.changeCount
        guard stamp != checked, board.hasStrings, board.numberOfItems == 1 else { return }
        checked = stamp
        let current = revision
        board.detectPatterns(for: [\.probableWebURL]) { [weak self] result in
            guard case .success(let patterns) = result, patterns.contains(\.probableWebURL) else { return }
            DispatchQueue.main.async {
                guard let self, self.enabled, self.revision == current, self.checked == stamp,
                      UIApplication.shared.applicationState == .active, stamp == board.changeCount,
                      let text = board.string, stamp == board.changeCount,
                      let link = IncomingLink.extractSupportedURL(from: text) else { return }
                suggest(link)
            }
        }
    }
}

@_cdecl("giligili_clipboard_enabled")
func setClipboardSuggestions(_ parent: UInt, _ enabled: Bool) {
    DispatchQueue.main.async {
        GiliGiliController.find(parent: parent)?.enableClipboard(enabled)
    }
}
#endif
