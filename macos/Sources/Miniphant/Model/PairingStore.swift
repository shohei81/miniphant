import Foundation
import Security

/// Pairing links are credentials equivalent to shell access on their machine.
/// The login keychain is the only place they are stored.
enum PairingStore {
    /// Named after the bundle, so a copy of the app with another identifier
    /// keeps links of its own.
    private static let service = "\(HubInstall.appID).pairing-link"

    struct Failure: LocalizedError {
        let status: OSStatus

        var errorDescription: String? {
            let reason = SecCopyErrorMessageString(status, nil) as String? ?? "error \(status)"
            return "The Keychain did not accept the pairing link: \(reason)"
        }
    }

    static func save(_ link: String, for machine: UUID) throws {
        let data = Data(link.utf8)
        var status = SecItemUpdate(
            query(machine) as CFDictionary, [kSecValueData: data] as CFDictionary)
        if status == errSecItemNotFound {
            var item = query(machine)
            item[kSecValueData] = data
            item[kSecAttrLabel] = "Miniphant pairing link"
            status = SecItemAdd(item as CFDictionary, nil)
        }
        guard status == errSecSuccess else { throw Failure(status: status) }
    }

    static func link(for machine: UUID) -> String? {
        var request = query(machine)
        request[kSecReturnData] = true
        request[kSecMatchLimit] = kSecMatchLimitOne
        var result: CFTypeRef?
        guard SecItemCopyMatching(request as CFDictionary, &result) == errSecSuccess,
            let data = result as? Data
        else { return nil }
        return String(data: data, encoding: .utf8)
    }

    static func remove(for machine: UUID) {
        SecItemDelete(query(machine) as CFDictionary)
    }

    private static func query(_ machine: UUID) -> [CFString: Any] {
        [
            kSecClass: kSecClassGenericPassword,
            kSecAttrService: service,
            kSecAttrAccount: machine.uuidString,
        ]
    }
}
