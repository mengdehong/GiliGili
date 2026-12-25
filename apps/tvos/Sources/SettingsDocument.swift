#if os(iOS)
import UIKit

@_cdecl("giligili_export_settings")
func exportSettings(_ parent: UInt, _ bytes: UnsafePointer<UInt8>, _ length: Int) {
    let data = Data(bytes: bytes, count: length)
    DispatchQueue.global(qos: .userInitiated).async {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        let file = folder.appendingPathComponent("giligili-mobile-settings.json")
        do {
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: false)
            try data.write(to: file, options: .atomic)
        } catch {
            try? FileManager.default.removeItem(at: folder)
            giligili_export_result(-1)
            return
        }
        DispatchQueue.main.async {
            let controller = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
                .flatMap { $0.windows }
                .compactMap { $0.rootViewController as? GiliGiliController }
                .first { $0.isViewLoaded && UInt(bitPattern: Unmanaged.passUnretained($0.view).toOpaque()) == parent }
            guard let controller, controller.presentedViewController == nil else {
                SettingsDocument.finish(file, -1)
                return
            }
            controller.documents.present(file, from: controller)
        }
    }
}

final class SettingsDocument: NSObject, UIDocumentPickerDelegate {
    private var pending: URL?

    @MainActor
    func present(_ file: URL, from controller: UIViewController) {
        pending = file
        let picker = UIDocumentPickerViewController(forExporting: [file], asCopy: true)
        picker.delegate = self
        controller.present(picker, animated: true)
    }

    func documentPickerWasCancelled(_ controller: UIDocumentPickerViewController) {
        complete(0)
    }

    func documentPicker(_ controller: UIDocumentPickerViewController, didPickDocumentsAt urls: [URL]) {
        complete(urls.isEmpty ? 0 : 1)
    }

    private func complete(_ result: Int32) {
        if let file = pending {
            pending = nil
            Self.finish(file, result)
        }
    }

    nonisolated static func finish(_ file: URL, _ result: Int32) {
        DispatchQueue.global(qos: .utility).async {
            try? FileManager.default.removeItem(at: file.deletingLastPathComponent())
            giligili_export_result(result)
        }
    }

    deinit {
        if let file = pending { Self.finish(file, 0) }
    }
}
#endif
