import Foundation
import HubSession
import MphantFFI

/// The phone's part of every hub session: pairing links live in the
/// Keychain, and refusals speak of this phone.
struct PhoneSession: HubSessionDelegate {
    func keep(_ link: String, for machine: UUID) {
        try? PairingStore.save(link, for: machine)
    }

    let notPaired = "This phone is not paired with the machine."
    let noLink = "This machine has no pairing link."
}

extension HubSession {
    /// What a section header or Settings says about the connection, or
    /// `nil` while it is up.
    var stateText: String? {
        switch state {
        case .connected: herdrOnline ? nil : "herdr is not running"
        case .connecting: "connecting"
        case .retrying: "offline"
        case .rejected: "no longer paired"
        case .untrusted: "certificate changed"
        case .linkMissing: "pairing link missing"
        }
    }

    /// Who asks for an approval: the bot's title, or a device paired with
    /// the hub.
    func asker(of approval: Approval) -> String {
        approval.bot.map { bot(named: $0)?.title ?? $0 } ?? "A device"
    }
}
