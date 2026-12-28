import CryptoKit
import Foundation
import MphantFFI
import Observation
import UIKit

/// A key this phone signs in to machines with. Its private half stays in the
/// Keychain; only `KeyRing` reads it.
struct SshKey: Identifiable, Equatable {
    let id: UUID
    let name: String
    /// Made here, not brought from elsewhere.
    let made: Bool
    let since: Date
    /// The line for a machine's `authorized_keys`.
    let line: String

    /// As `ssh-keygen -l` shows it.
    var fingerprint: String { Self.fingerprint(of: line) ?? "" }

    /// `SHA256:q3Xh…9vKo`: enough to tell one from another.
    var shortFingerprint: String {
        let whole = fingerprint
        guard whole.count > 19 else { return whole }
        return "\(whole.prefix(11))…\(whole.suffix(4))"
    }

    static func fingerprint(of line: String) -> String? {
        let parts = line.split(separator: " ")
        guard parts.count >= 2, let blob = Data(base64Encoded: String(parts[1])) else { return nil }
        let digest = Data(SHA256.hash(data: blob)).base64EncodedString()
        return "SHA256:" + digest.replacing("=", with: "")
    }
}

/// The phone's SSH keys.
@MainActor
@Observable
final class KeyRing {
    /// The oldest first.
    private(set) var keys: [SshKey] = []

    /// What the Keychain holds of one.
    private struct Kept: Codable {
        var name: String
        var made: Bool
        var since: Date
        var line: String
        var key: String
        var passphrase: String?
    }

    init() {
        keys = SecretStore.sshKeys.ids().compactMap { id in
            Self.kept(id).map {
                SshKey(id: id, name: $0.name, made: $0.made, since: $0.since, line: $0.line)
            }
        }
        .sorted { $0.since < $1.since }
    }

    private static func kept(_ id: UUID) -> Kept? {
        SecretStore.sshKeys.read(id).flatMap { try? JSONDecoder().decode(Kept.self, from: $0) }
    }

    func key(_ id: UUID?) -> SshKey? {
        keys.first { $0.id == id }
    }

    /// Makes a key of this phone's own.
    @discardableResult
    func make(for device: String) throws -> SshKey {
        let key = generateSshKey(device: "miniphant \(device)")
        let count = keys.count { $0.made }
        let name =
            count == 0
            ? String(localized: "This phone’s key")
            : String(localized: "This phone’s key") + " \(count + 1)"
        return try add(name, made: true, key: key, passphrase: nil)
    }

    /// Takes a key made elsewhere. Throws an `SshKeyError` for one that cannot
    /// be used.
    @discardableResult
    func add(named name: String, key: String, passphrase: String?) async throws -> SshKey {
        _ = try await Self.auth(key: key, passphrase: passphrase)
        return try add(name, made: false, key: key, passphrase: passphrase)
    }

    private func add(_ name: String, made: Bool, key: String, passphrase: String?) throws -> SshKey
    {
        let id = UUID()
        let kept = Kept(
            name: name, made: made, since: .now, line: try sshPublicKey(key: key), key: key,
            passphrase: passphrase)
        try SecretStore.sshKeys.save(JSONEncoder().encode(kept), for: id)
        let added = SshKey(id: id, name: name, made: made, since: kept.since, line: kept.line)
        keys.append(added)
        return added
    }

    func remove(_ key: SshKey) {
        SecretStore.sshKeys.remove(key.id)
        keys.removeAll { $0.id == key.id }
    }

    /// What signs in with the key.
    func auth(_ id: UUID) async throws -> SshAuth {
        guard let kept = Self.kept(id) else { throw SshKeyError.NotAKey }
        return try await Self.auth(key: kept.key, passphrase: kept.passphrase)
    }

    /// Away from the main thread: opening a locked key takes a moment.
    private nonisolated static func auth(key: String, passphrase: String?) async throws -> SshAuth {
        try await Task.detached {
            if let passphrase, !passphrase.isEmpty {
                return try SshAuth.lockedKey(key: key, passphrase: passphrase)
            }
            return try SshAuth.key(key: key)
        }.value
    }
}

extension SshError {
    /// Why signing in to `host` came to nothing, in a sentence.
    func sentence(host: String, withPassword: Bool) -> String {
        switch self {
        case .Unreachable:
            String(
                localized:
                    "Check that \(host) is on and that this phone reaches its network, then try again. It did not answer."
            )
        case .SignInRefused:
            withPassword
                ? String(localized: "Check the user and the password: \(host) did not take them.")
                : String(
                    localized:
                        "Add this phone’s line to ~/.ssh/authorized_keys on \(host), or use the password once. It did not take the key."
                )
        case .HungUp:
            String(
                localized:
                    "Let this user sign in over SSH on \(host), then try again: it hung up. On a Mac: System Settings › General › Sharing › Remote Login."
            )
        case .ForwardingOff:
            String(
                localized:
                    "Set AllowTcpForwarding to yes in sshd_config on \(host), then try again. Its hub is reached through SSH."
            )
        case .Failed(let reason): reason
        case .NoHub: String(localized: "Install Miniphant on \(host)?")
        case .HubTooOld: String(localized: "Update Miniphant on \(host)?")
        case .HubStopped:
            String(localized: "Start Miniphant there to go on. The machine itself answers.")
        case .JoinAgain:
            String(localized: "Connect it again: the machine no longer knows this phone.")
        case .HostKeyUnknown, .HostKeyChanged: String(localized: "Its SSH key changed")
        }
    }
}

extension SshKeyError {
    var sentence: String {
        switch self {
        case .NotAKey: String(localized: "Choose the private key: the file without .pub.")
        case .Locked: String(localized: "Enter the passphrase of this key.")
        case .WrongPassphrase:
            String(localized: "Enter the passphrase again. This one did not open the key.")
        case .Unsupported:
            String(
                localized:
                    "On a computer, run “ssh-keygen -p -f <file>”, then import the key again. That writes it in a form this phone reads."
            )
        }
    }
}

/// A shell on a machine over SSH, with or without a hub there: what opens it
/// and its terminal. It ends with its connection.
@MainActor
final class SshShell: Hashable {
    /// Where it is, and what it was opened to run.
    struct Place: Hashable {
        let access: SshAccess
        let line: String?
    }

    nonisolated let access: SshAccess
    let auth: SshAuth
    /// What it was opened to run: it ends once that has worked, and is left to
    /// be read otherwise.
    let line: String?
    let live = LiveTerminal(ending: String(localized: "The connection ended."))

    init(_ access: SshAccess, auth: SshAuth, line: String? = nil) {
        self.access = access
        self.auth = auth
        self.line = line
    }

    /// Opens it, again after it ended.
    func open(colors: TerminalColors) async {
        await live.open { [access, auth] size, listener in
            try await sshTerminal(
                target: access.target, auth: auth, size: size, colors: colors, listener: listener)
        } failed: { [access] error in
            (error as? SshError)?.sentence(host: access.host, withPassword: access.key == nil)
                ?? error.localizedDescription
        }
        guard let line, live.problem == nil else { return }
        live.type(line + " && exit")
        live.press("enter")
    }

    nonisolated static func == (a: SshShell, b: SshShell) -> Bool { a === b }
    nonisolated func hash(into hasher: inout Hasher) { hasher.combine(ObjectIdentifier(self)) }
}

/// How a machine is signed in to over SSH; the secrets are kept apart.
struct SshAccess: Codable, Hashable {
    var host: String
    var port: UInt16 = 22
    var user: String
    /// The key it is known by, once the user said yes to its fingerprint.
    var hostKey: String?
    /// The phone's key that opens it; `nil` when a password does.
    var key: UUID?

    var target: SshTarget { SshTarget(host: host, port: port, user: user, hostKey: hostKey) }
}
