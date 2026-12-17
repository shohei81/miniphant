import Foundation
import HubSession

/// The Mac's part of every hub session: pairing links live in the keychain.
struct MacSession: HubSessionDelegate {
    func keep(_ link: String, for machine: UUID) {
        try? PairingStore.save(link, for: machine)
    }

    let notPaired = "This device is not paired with the machine."
    let noLink = "this machine has no pairing link"
}
