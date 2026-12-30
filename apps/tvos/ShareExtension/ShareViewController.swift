import UIKit
import UniformTypeIdentifiers

@objc(GiliGiliShareViewController)
final class GiliGiliShareViewController: UIViewController {
    private var handled = false

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = .clear
    }

    override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        guard !handled else { return }
        handled = true
        Task { @MainActor in
            await processShare()
        }
    }

    private func processShare() async {
        guard let items = extensionContext?.inputItems as? [NSExtensionItem] else {
            finish()
            return
        }
        let providers = items.compactMap(\.attachments).flatMap { $0 }
        let url = await extractURL(from: providers)
        var link = url.flatMap { IncomingLink.extractSupportedURL(from: $0.absoluteString) }
        if link == nil, let text = await extractText(from: providers) {
            link = IncomingLink.extractSupportedURL(from: text)
        }
        guard let link else {
            feedback("未识别到支持的哔哩哔哩链接")
            return
        }
        let stored = await Task.detached {
            guard let inbox = ShareInbox.shared() else { return false }
            do {
                try inbox.store(link)
                return true
            } catch {
                return false
            }
        }.value
        if stored {
            feedback("已暂存链接，10 分钟内回到 GiliGili 即可打开")
        } else {
            feedback("当前安装无法共享数据，可复制链接后在 GiliGili 搜索页粘贴", copy: link)
        }
    }

    private func feedback(_ message: String, copy: String? = nil) {
        let alert = UIAlertController(title: "GiliGili", message: message, preferredStyle: .alert)
        if let copy {
            alert.addAction(UIAlertAction(title: "复制链接", style: .default) { [weak self] _ in
                UIPasteboard.general.string = copy
                self?.finish()
            })
        }
        alert.addAction(UIAlertAction(title: copy == nil ? "完成" : "取消", style: .cancel) { [weak self] _ in
            self?.finish()
        })
        present(alert, animated: true)
    }

    private func extractURL(from providers: [NSItemProvider]) async -> URL? {
        let typeId = UTType.url.identifier
        for provider in providers where provider.hasItemConformingToTypeIdentifier(typeId) {
            if let item = await loadItem(from: provider, typeIdentifier: typeId) {
                if let url = item as? URL, isWebURL(url) { return url }
                if let text = item as? String, let url = URL(string: text.trimmingCharacters(in: .whitespacesAndNewlines)), isWebURL(url) {
                    return url
                }
            }
        }
        return nil
    }

    private func extractText(from providers: [NSItemProvider]) async -> String? {
        let typeId = UTType.plainText.identifier
        for provider in providers where provider.hasItemConformingToTypeIdentifier(typeId) {
            if let item = await loadItem(from: provider, typeIdentifier: typeId) {
                let raw: String?
                if let text = item as? String {
                    raw = text
                } else if let data = item as? Data {
                    raw = String(data: data, encoding: .utf8)
                } else {
                    raw = nil
                }
                if let trimmed = raw?.trimmingCharacters(in: .whitespacesAndNewlines), !trimmed.isEmpty {
                    return String(trimmed.prefix(4096))
                }
            }
        }
        return nil
    }

    private func loadItem(from provider: NSItemProvider, typeIdentifier: String) async -> NSSecureCoding? {
        await withCheckedContinuation { continuation in
            provider.loadItem(forTypeIdentifier: typeIdentifier, options: nil) { item, _ in
                continuation.resume(returning: item)
            }
        }
    }

    private func isWebURL(_ url: URL) -> Bool {
        guard let scheme = url.scheme?.lowercased(), scheme == "https" || scheme == "http" else { return false }
        return url.host != nil
    }

    private func finish() {
        extensionContext?.completeRequest(returningItems: nil)
    }
}
