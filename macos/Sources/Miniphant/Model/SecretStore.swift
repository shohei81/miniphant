import Darwin
import Foundation
import MphantFFI
import Security

/// What gives access to a machine: the logins there, equivalent to a shell on
/// it, the key machines know this Mac by, and the one it speaks with among the
/// user's devices. Files only the user can read, in the app's own folder, as
/// SSH and the hub keep theirs.
struct SecretStore: Sendable {
    /// How the app comes to one machine.
    struct Access: Codable, Equatable {
        var login: String
        /// The key the login belongs to when it is not the app's own: the one
        /// earlier versions kept in the Keychain, brought over with it.
        var key: Data?
    }

    /// The only ones of this copy of the app.
    static let own = SecretStore(folder: HubInstall.support.appending(path: "access"))

    let folder: URL

    /// The key of this Mac, made the first time. Throws when there is one that
    /// cannot be read: a new one would cut this Mac off from every machine
    /// that knows it.
    func deviceKey(orMake make: () -> Data) throws -> Data {
        let file = folder.appending(path: "device-key")
        if let key = try read(file) { return key }
        let key = make()
        try write(key, to: file)
        return key
    }

    /// What the user's devices know of each other, as `Circle` gave it last.
    /// Throws when it cannot be read: starting anew would throw it away.
    func circle() throws -> String? {
        try read(circleFile).map { String(decoding: $0, as: UTF8.self) }
    }

    func saveCircle(_ state: String) throws {
        try write(Data(state.utf8), to: circleFile)
    }

    private var circleFile: URL { folder.appending(path: "circle") }

    func access(to machine: UUID) -> Access? {
        (try? read(file(of: machine))).flatMap { try? JSONDecoder().decode(Access.self, from: $0) }
    }

    func save(_ access: Access, for machine: UUID) throws {
        try write(JSONEncoder().encode(access), to: file(of: machine))
    }

    func remove(_ machine: UUID) {
        try? FileManager.default.removeItem(at: file(of: machine))
    }

    private func file(of machine: UUID) -> URL {
        folder.appending(path: "\(machine.uuidString).json")
    }

    /// `nil` when there is none.
    private func read(_ file: URL) throws -> Data? {
        do {
            return try Data(contentsOf: file)
        } catch CocoaError.fileReadNoSuchFile {
            return nil
        }
    }

    /// Whole or not at all, and never readable by anybody else on the way.
    private func write(_ secret: Data, to file: URL) throws {
        let files = FileManager.default
        try files.createDirectory(at: folder, withIntermediateDirectories: true)
        try files.setAttributes([.posixPermissions: 0o700], ofItemAtPath: folder.path)
        let fresh = folder.appending(path: ".\(file.lastPathComponent).new")
        try? files.removeItem(at: fresh)
        let descriptor = open(fresh.path, O_WRONLY | O_CREAT | O_EXCL, 0o600)
        guard descriptor >= 0 else { throw Self.failure(at: fresh) }
        let handle = FileHandle(fileDescriptor: descriptor, closeOnDealloc: true)
        try handle.write(contentsOf: secret)
        try handle.synchronize()
        try handle.close()
        guard rename(fresh.path, file.path) == 0 else { throw Self.failure(at: file) }
    }

    private static func failure(at file: URL) -> any Error {
        CocoaError(
            .fileWriteUnknown,
            userInfo: [
                NSFilePathErrorKey: file.path,
                NSUnderlyingErrorKey: POSIXError(POSIXErrorCode(rawValue: errno) ?? .EIO),
            ])
    }
}

/// Where versions up to 0.1.7 kept the same. macOS asks for a password when
/// another build than the one that wrote an item reads it, so nothing does
/// before the user wants a login from there. The app had another name then.
enum EarlierKeychain {
    struct Failure: LocalizedError {
        let status: OSStatus

        var isMissing: Bool { status == errSecItemNotFound }

        var errorDescription: String? {
            guard !isMissing else {
                return L10n.now.t(
                    "Connect to this machine again: its login is gone from the Keychain.",
                    "このマシンにもう一度接続してください。ログイン情報がキーチェーンから失われています。")
            }
            let said = SecCopyErrorMessageString(status, nil) as String?
            _ = explainFailure(said: said ?? "OSStatus \(status)")
            return L10n.now.t(
                "Unlock the Keychain and allow Miniphant there, then try again.",
                "キーチェーンのロックを解除してMiniphantに許可してから、もう一度試してください。")
        }
    }

    static func login(of machine: UUID) async throws -> String {
        try await String(decoding: find("pairing-link", account: machine.uuidString), as: UTF8.self)
    }

    static func deviceKey() async throws -> Data {
        try await find("device-key", account: "00000000-0000-0000-0000-000000000001")
    }

    /// Not on the main actor: it returns once the system's question is answered.
    private static func find(_ item: String, account: String) async throws -> Data {
        let request: [CFString: Any] = [
            kSecClass: kSecClassGenericPassword,
            kSecAttrService: "dev.miniphant.app.\(item)",
            kSecAttrAccount: account,
            kSecReturnData: true,
            kSecMatchLimit: kSecMatchLimitOne,
        ]
        var result: CFTypeRef?
        let status = SecItemCopyMatching(request as CFDictionary, &result)
        guard status == errSecSuccess, let secret = result as? Data else {
            throw Failure(status: status)
        }
        return secret
    }
}
