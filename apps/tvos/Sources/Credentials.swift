import CryptoKit
import Foundation
import Security

private func credentialKey(create: Bool) -> SymmetricKey? {
    var query: [String: Any] = [
        kSecClass as String: kSecClassGenericPassword,
        kSecAttrService as String: Bundle.main.bundleIdentifier ?? "io.github.giligili",
        kSecAttrAccount as String: "accounts.v1",
        kSecReturnData as String: true
    ]
    var result: CFTypeRef?
    let status = SecItemCopyMatching(query as CFDictionary, &result)
    if status == errSecSuccess, let data = result as? Data, data.count == 32 {
        return SymmetricKey(data: data)
    }
    guard create, status == errSecItemNotFound else { return nil }
    let key = SymmetricKey(size: .bits256)
    query.removeValue(forKey: kSecReturnData as String)
    query[kSecAttrAccessible as String] = kSecAttrAccessibleWhenUnlockedThisDeviceOnly
    query[kSecValueData as String] = key.withUnsafeBytes { Data($0) }
    switch SecItemAdd(query as CFDictionary, nil) {
    case errSecSuccess: return key
    case errSecDuplicateItem: return credentialKey(create: false)
    default: return nil
    }
}

@_cdecl("giligili_credential")
func credential(_ seal: Bool, _ context: UnsafePointer<CChar>,
                _ value: UnsafePointer<CChar>) -> UnsafeMutablePointer<CChar>? {
    guard let key = credentialKey(create: seal) else { return nil }
    let aad = Data(String(cString: context).utf8)
    let text = String(cString: value)
    do {
        if seal {
            let box = try AES.GCM.seal(Data(text.utf8), using: key, authenticating: aad)
            guard let data = box.combined else { return nil }
            return strdup("g1:" + data.base64EncodedString())
        }
        guard text.hasPrefix("g1:"), let data = Data(base64Encoded: String(text.dropFirst(3))) else { return nil }
        let box = try AES.GCM.SealedBox(combined: data)
        let clear = try AES.GCM.open(box, using: key, authenticating: aad)
        guard let decoded = String(data: clear, encoding: .utf8) else { return nil }
        return strdup(decoded)
    } catch {
        return nil
    }
}
