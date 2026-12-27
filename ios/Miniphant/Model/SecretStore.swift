import Foundation
import Security

/// Where the app keeps what gives access to a machine: its login there, the
/// key machines know this phone by, what makes it one of the user's devices,
/// its SSH keys and passwords. The Keychain is the only place they are stored.
///
/// The services are the phone app's own, not the Mac's (`<bundle id>
/// .pairing-link` there), so nothing moves between the two through a shared
/// Keychain. Items are this device's only, readable after the first unlock
/// (the app reconnects when it comes back from the background), and neither
/// synced to iCloud nor restored from a backup to another phone.
struct SecretStore: Sendable {
    let service: String
    /// What the Keychain shows as the item's name.
    let label: String

    /// By the machine's id.
    static let logins = SecretStore(
        service: "dev.miniphant.ios.pairing-link", label: "Miniphant login")
    /// Under `only`.
    static let device = SecretStore(
        service: "dev.miniphant.ios.device-key", label: "Miniphant device key")
    /// The user's devices as the client core keeps them. Under `only`.
    static let circle = SecretStore(service: "dev.miniphant.ios.circle", label: "Miniphant devices")
    /// By the key's id.
    static let sshKeys = SecretStore(
        service: "dev.miniphant.ios.ssh-key", label: "Miniphant SSH key")
    /// By the machine's id.
    static let passwords = SecretStore(
        service: "dev.miniphant.ios.ssh-password", label: "Miniphant SSH password")

    /// For what there is only one of.
    static let only = UUID(uuid: UUID_NULL)

    struct Failure: LocalizedError {
        let status: OSStatus

        var errorDescription: String? {
            let reason = SecCopyErrorMessageString(status, nil) as String? ?? "\(status)"
            return String(localized: "The Keychain did not accept it: \(reason)")
        }
    }

    func save(_ secret: Data, for id: UUID) throws {
        var status = SecItemUpdate(
            query(id) as CFDictionary, [kSecValueData: secret] as CFDictionary)
        if status == errSecItemNotFound {
            var item = query(id)
            item[kSecValueData] = secret
            item[kSecAttrLabel] = label
            item[kSecAttrAccessible] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
            status = SecItemAdd(item as CFDictionary, nil)
        }
        guard status == errSecSuccess else { throw Failure(status: status) }
    }

    func save(_ secret: String, for id: UUID) throws {
        try save(Data(secret.utf8), for: id)
    }

    func read(_ id: UUID) -> Data? { try? find(id) }

    /// `nil` when there is none; throws when the Keychain does not say.
    func find(_ id: UUID) throws -> Data? {
        var request = query(id)
        request[kSecReturnData] = true
        request[kSecMatchLimit] = kSecMatchLimitOne
        var result: CFTypeRef?
        switch SecItemCopyMatching(request as CFDictionary, &result) {
        case errSecSuccess: return result as? Data
        case errSecItemNotFound: return nil
        case let status: throw Failure(status: status)
        }
    }

    func text(_ id: UUID) -> String? {
        read(id).flatMap { String(data: $0, encoding: .utf8) }
    }

    /// The ids of everything kept here.
    func ids() -> [UUID] {
        var request = query(nil)
        request[kSecReturnAttributes] = true
        request[kSecMatchLimit] = kSecMatchLimitAll
        var result: CFTypeRef?
        guard SecItemCopyMatching(request as CFDictionary, &result) == errSecSuccess,
            let items = result as? [[CFString: Any]]
        else { return [] }
        return items.compactMap { ($0[kSecAttrAccount] as? String).flatMap(UUID.init) }
    }

    func remove(_ id: UUID) {
        SecItemDelete(query(id) as CFDictionary)
    }

    private func query(_ id: UUID?) -> [CFString: Any] {
        var query: [CFString: Any] = [
            kSecClass: kSecClassGenericPassword,
            kSecAttrService: service,
            kSecAttrSynchronizable: false,
        ]
        if let id { query[kSecAttrAccount] = id.uuidString }
        return query
    }
}
