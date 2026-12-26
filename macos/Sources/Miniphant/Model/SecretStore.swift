import Foundation
import MphantFFI
import Security

/// What gives access to a machine: the logins there, equivalent to a shell on
/// it, and the key machines know this Mac by. The login keychain is the only
/// place they are kept.
struct SecretStore {
    /// Named after the bundle, so a copy of the app with another identifier
    /// keeps secrets of its own.
    private let service: String
    /// What Keychain Access shows as the item's name.
    private let label: String

    /// By the machine's id. The service has the name it had when the logins
    /// were pairing links: those of the hub on this Mac still lead there.
    static let logins = SecretStore(
        service: "\(HubInstall.appID).pairing-link", label: "Miniphant login")
    private static let device = SecretStore(
        service: "\(HubInstall.appID).device-key", label: "Miniphant device key")
    /// The only one there.
    private static let deviceKeyID = UUID(uuid: (0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1))

    /// The key of this Mac, made the first time. Throws when the keychain
    /// does not say whether there is one: a new one would cut this Mac off
    /// from every machine that knows it.
    static func deviceKey() throws -> Data {
        if let key = try device.find(deviceKeyID) { return key }
        let key = generateDeviceKey()
        try device.save(key, for: deviceKeyID)
        return key
    }

    struct Failure: LocalizedError {
        let status: OSStatus

        var errorDescription: String? {
            let reason =
                SecCopyErrorMessageString(status, nil) as String?
                ?? "OSStatus \(status)"
            return L10n.now.t(
                "The Keychain could not be used: \(reason)",
                "キーチェーンを使えませんでした: \(reason)")
        }
    }

    func save(_ login: String, for machine: UUID) throws {
        try save(Data(login.utf8), for: machine)
    }

    func text(_ machine: UUID) -> String? {
        (try? find(machine)).flatMap { String(data: $0, encoding: .utf8) }
    }

    func remove(_ machine: UUID) {
        SecItemDelete(query(machine) as CFDictionary)
    }

    private func save(_ secret: Data, for id: UUID) throws {
        var status = SecItemUpdate(
            query(id) as CFDictionary, [kSecValueData: secret] as CFDictionary)
        if status == errSecItemNotFound {
            var item = query(id)
            item[kSecValueData] = secret
            item[kSecAttrLabel] = label
            status = SecItemAdd(item as CFDictionary, nil)
        }
        guard status == errSecSuccess else { throw Failure(status: status) }
    }

    /// `nil` when there is none.
    private func find(_ id: UUID) throws -> Data? {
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

    private func query(_ id: UUID) -> [CFString: Any] {
        [
            kSecClass: kSecClassGenericPassword,
            kSecAttrService: service,
            kSecAttrAccount: id.uuidString,
        ]
    }
}
