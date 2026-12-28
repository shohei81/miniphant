import Foundation
import HubSession
import MphantFFI

/// The phone's part of every hub session: logins live in the
/// Keychain, and refusals speak of this phone.
struct PhoneSession: HubSessionDelegate {
    let devices: UserDevices

    func keep(_ login: String, for machine: UUID) {
        try? SecretStore.logins.save(login, for: machine)
    }

    func dialled(_ hub: Hub) { devices.attach(hub) }

    var notPaired: String { String(localized: "Connect the machine again on its page.") }
    var noLogin: String {
        String(localized: "Connect it again with a new code. Its login is not on this phone.")
    }
}

/// Whether a machine did not answer at all, for which iOS may be the reason.
func isUnreached(_ error: any Error) -> Bool {
    switch error {
    case EnrollError.Unreachable, SshError.Unreachable: true
    default: false
    }
}

extension Away {
    /// That it is tried again, and what helps. What was said is in the
    /// connection log.
    var reconnecting: LocalizedStringResource {
        switch self {
        case .silent: "Reconnecting: waiting for its answer"
        case .noHub: "Reconnecting: install Miniphant there again"
        case .forwardingOff:
            "Reconnecting: set AllowTcpForwarding to yes in sshd_config there"
        case .hungUp: "Reconnecting: let your user sign in over SSH there"
        case .other: "Reconnecting…"
        }
    }
}

extension HubSession {
    /// What the connection is, in a word or two.
    var stateText: String {
        switch state {
        case .connected: String(localized: "Connected")
        case .connecting: String(localized: "Connecting…")
        case .retrying: String(localized: "Reconnecting…")
        case .outdated: String(localized: "Update Miniphant there")
        case .untrusted: String(localized: "Certificate changed")
        case .rejected, .loginOutdated, .loginMissing: String(localized: "Connect it again")
        case .hubStopped: String(localized: "Miniphant is stopped")
        case .hostKeyChanged: String(localized: "Its SSH key changed")
        // The last two are of computers, which use the system's ssh.
        case .signInRefused, .needsPerson, .hostRefused: String(localized: "Sign in again")
        }
    }

    /// How it is reached now, in a word or two; `nil` while it is not.
    var routeText: String? { route.map(\.name) }

    /// The same for the connection log, with the reason where there is one.
    var logText: String {
        switch state {
        case .retrying(let reason, _), .untrusted(let reason): "\(stateText): \(reason)"
        case .connected: [stateText, routeText].compactMap { $0 }.joined(separator: " · ")
        default: stateText
        }
    }

    /// What the user has to do something about, in a sentence.
    var trouble: String? {
        switch state {
        case .connected, .connecting, .retrying: nil
        case .hubStopped:
            String(localized: "Start Miniphant there to go on. The machine itself answers.")
        case .outdated:
            String(localized: "Update Miniphant on the machine. Its sessions go on.")
        case .rejected:
            String(localized: "Connect it again: the machine no longer knows this phone.")
        case .untrusted: OtherMachine().errorDescription
        case .loginOutdated:
            String(
                localized:
                    "Update Miniphant there, then connect it again with a new code. Machines are found in a new way now."
            )
        case .loginMissing:
            String(localized: "Connect it again with a new code. Its login is not on this phone.")
        case .hostKeyChanged:
            String(
                localized:
                    "It shows another key than before. It was set up anew, or something else answers in its place. Nothing was sent to it."
            )
        case .signInRefused, .needsPerson, .hostRefused:
            String(
                localized:
                    "Sign in to the machine again. It did not take the key or the password.")
        }
    }

    /// Whether it has to be connected again by hand: nothing more is tried.
    var needsConnecting: Bool { isStopped }
}

extension MphantFFI.Route {
    var name: String {
        switch self {
        case .local, .peer(tailscale: false): String(localized: "On the same network")
        case .peer(tailscale: true): String(localized: "Over Tailscale")
        case .ssh: "SSH"
        }
    }
}

/// Whether the app shows its Japanese strings: the shared rules bring their
/// own words in both languages.
let speaksJapanese = Bundle.main.preferredLocalizations.first?.hasPrefix("ja") == true
